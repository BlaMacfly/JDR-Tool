//! Serveur de JDR Tool.
//!
//! La même bibliothèque sert dans les trois modes de fonctionnement :
//! * **local** : l'application native (bureau, Android) démarre ce serveur sur
//!   `127.0.0.1` et affiche son interface dans une fenêtre ;
//! * **hébergé par le MJ** et **serveur distant** : le binaire `jdr-server`
//!   l'expose sur le réseau ; l'application de bureau peut aussi se partager
//!   sur le réseau local par une seconde écoute (module [`network`]).
//!
//! L'interface est donc toujours un client HTTP du serveur, quelle que soit la
//! plateforme : il n'existe qu'un seul chemin d'accès aux données, et c'est le
//! serveur qui valide tout — y compris qui a le droit de faire quoi.

pub mod admin;
mod api;
pub mod auth;
pub mod backups;
mod error;
mod guard;
mod images;
pub mod network;
pub mod packs;
pub mod realtime;
pub mod remote;
pub mod servers;
pub mod tls;
mod web;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use backups::Backups;
use jdr_core::ChangeAction;
use jdr_db::{Database, NewChange};
use network::Network;
use packs::Packs;
use remote::Remote;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tower_http::trace::TraceLayer;

pub use error::AppError;
pub use guard::HostPolicy;
pub use tls::{Acme, Tls};

/// Nom du fichier SQLite dans le dossier de données.
pub(crate) const DATABASE_FILE: &str = "jdr-tool.db";

/// Délai laissé aux requêtes en cours pour se terminer à l'arrêt.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(3);

/// État partagé par tous les gestionnaires de requêtes.
#[derive(Debug, Clone)]
pub struct AppState {
    pub db: Database,
    /// Autorise le MJ à se connecter sans mot de passe depuis la machine qui
    /// exécute le serveur (voir [`ServerConfig::local_gm_login`]).
    pub local_gm_login: bool,
    pub backups: Arc<Backups>,
    pub network: Arc<Network>,
    /// Connexion à distance sans redirection de port.
    pub remote: Arc<Remote>,
    /// Packs de ressources.
    pub packs: Arc<Packs>,
    /// Canaux temps réel des campagnes.
    pub live: Arc<realtime::Hub>,
    pub(crate) limits: auth::Limits,
}

impl AppState {
    pub fn new(
        db: Database,
        local_gm_login: bool,
        backups: Backups,
        network: Network,
        remote: Remote,
        packs: Packs,
    ) -> Self {
        Self {
            db,
            local_gm_login,
            backups: Arc::new(backups),
            network: Arc::new(network),
            remote: Arc::new(remote),
            packs: Arc::new(packs),
            live: Arc::default(),
            limits: auth::Limits::default(),
        }
    }

    /// Inscrit un changement dans l'historique.
    ///
    /// L'entrée est écrite juste après le changement, hors de sa transaction :
    /// si elle ne peut pas l'être (disque plein…), le changement reste fait et
    /// l'échec est journalisé plutôt que renvoyé au client.
    pub(crate) async fn record(&self, change: NewChange<'_>) {
        if let Err(error) = self.db.record_change(&change).await {
            tracing::error!(%error, action = change.action.as_str(), "historique : écriture impossible");
        }
    }
}

/// Paramètres de démarrage du serveur.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    /// Adresse d'écoute. Le port `0` laisse le système en choisir un libre.
    pub bind: SocketAddr,
    /// Dossier où sont stockées la base de données SQLite, les sauvegardes et
    /// les réglages.
    pub data_dir: PathBuf,
    /// Base PostgreSQL (`postgres://utilisateur:mot-de-passe@hôte/base`) à la
    /// place du fichier SQLite du dossier de données. Pour un serveur installé
    /// sur une machine distante ; `None` pour l'usage local.
    pub database_url: Option<String>,
    /// Le MJ peut se connecter sans mot de passe depuis la machine qui exécute
    /// le serveur. Vrai pour l'application de bureau ; faux par défaut pour le
    /// serveur en ligne de commande, qu'un relais inverse (nginx, Caddy…) ou un
    /// tunnel installé sur la même machine rendrait accessible à tous. Sans
    /// effet quand l'écoute est ouverte au réseau (voir [`router`]).
    pub local_gm_login: bool,
    /// Adresse sur laquelle s'ouvre le partage sur le réseau (module
    /// [`network`]) : [`SHARE_ON_ALL_INTERFACES`] en temps normal. Les tests
    /// utilisent la machine locale, pour ne rien ouvrir au réseau.
    pub share_ip: IpAddr,
    /// Chiffrement des échanges (HTTPS) sur l'adresse d'écoute.
    pub tls: Tls,
    /// Écoute HTTP supplémentaire qui renvoie vers l'adresse HTTPS
    /// (`0.0.0.0:80`, en général). Demande [`ServerConfig::tls`].
    pub redirect_http: Option<SocketAddr>,
}

/// Ouvre la base du serveur : PostgreSQL si une adresse est donnée, sinon le
/// fichier SQLite du dossier de données.
///
/// Quand une nouvelle version du programme va mettre à jour le schéma d'un
/// fichier SQLite, une copie en est d'abord rangée parmi les sauvegardes
/// (« avant mise à jour ») ; si elle échoue, la base n'est pas touchée et
/// l'ouverture échoue.
pub async fn open_database(
    data_dir: &std::path::Path,
    database_url: Option<&str>,
) -> Result<Database, jdr_db::DbError> {
    match database_url {
        Some(url) => {
            let db = Database::connect(url).await?;
            tracing::info!("base de données : PostgreSQL");
            Ok(db)
        }
        None => {
            let path = data_dir.join(DATABASE_FILE);
            let name =
                backups::file_name(chrono::Utc::now(), jdr_shared::BackupKind::BeforeUpgrade);
            let copy = data_dir.join(backups::BACKUP_DIR).join(&name);
            let copied = jdr_db::backup_before_upgrade(&path, &copy)
                .await
                .inspect_err(|error| {
                    tracing::error!(
                        %error,
                        "sauvegarde avant mise à jour de la base impossible : base laissée telle quelle"
                    );
                })?;
            let db = Database::open(&path).await?;
            if copied {
                tracing::info!(%name, "base mise à jour ; état précédent sauvegardé");
                let change = NewChange::on_server(None, ChangeAction::BackupCreated, &name)
                    .with_detail(jdr_shared::BackupKind::BeforeUpgrade.label());
                if let Err(error) = db.record_change(&change).await {
                    tracing::error!(%error, "historique : écriture impossible");
                }
            }
            Ok(db)
        }
    }
}

/// Partage ouvert sur toutes les cartes réseau.
pub const SHARE_ON_ALL_INTERFACES: IpAddr = IpAddr::V4(Ipv4Addr::UNSPECIFIED);

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("impossible d'écouter sur {addr} : {source}")]
    Bind {
        addr: SocketAddr,
        source: std::io::Error,
    },
    #[error("impossible de préparer le dossier de données {path} : {source}")]
    DataDir {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("impossible d'ouvrir la base de données : {0}")]
    Database(#[from] jdr_db::DbError),
    #[error("HTTPS : {0}")]
    Tls(#[from] tls::TlsError),
    #[error("la redirection vers HTTPS demande que HTTPS soit activé")]
    RedirectWithoutHttps,
}

/// Une écoute servie en tâche de fond, que l'on peut arrêter.
#[derive(Debug)]
pub(crate) struct Serving {
    shutdown: oneshot::Sender<()>,
    task: JoinHandle<()>,
}

impl Serving {
    pub(crate) fn spawn(listener: TcpListener, app: Router) -> Self {
        let app = app.into_make_service_with_connect_info::<SocketAddr>();
        let (shutdown, shutdown_signal) = oneshot::channel::<()>();
        let task = tokio::spawn(async move {
            let served = axum::serve(listener, app)
                .with_graceful_shutdown(async move {
                    let _ = shutdown_signal.await;
                })
                .await;
            if let Err(error) = served {
                tracing::error!(%error, "le serveur s'est arrêté sur une erreur");
            }
        });
        Self { shutdown, task }
    }

    /// Comme [`Serving::spawn`], en HTTPS.
    pub(crate) fn spawn_https(
        listener: TcpListener,
        app: Router,
        encryption: tls::Encryption,
    ) -> std::io::Result<Self> {
        let (shutdown, shutdown_signal) = oneshot::channel::<()>();
        let served = tls::serve(listener, app, encryption, shutdown_signal)?;
        let task = tokio::spawn(async move {
            if let Err(error) = served.await {
                tracing::error!(%error, "le serveur s'est arrêté sur une erreur");
            }
        });
        Ok(Self { shutdown, task })
    }

    /// Cesse d'accepter des connexions et laisse [`SHUTDOWN_GRACE`] aux
    /// requêtes en cours ; passé ce délai (connexion laissée ouverte par un
    /// client, par exemple) elles sont interrompues, pour que la fermeture ne
    /// reste pas bloquée.
    pub(crate) async fn stop(mut self) {
        let _ = self.shutdown.send(());
        match tokio::time::timeout(SHUTDOWN_GRACE, &mut self.task).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                tracing::error!(%error, "la tâche du serveur s'est terminée anormalement");
            }
            Err(_) => {
                tracing::warn!("des connexions sont restées ouvertes : arrêt forcé");
                self.task.abort();
                let _ = self.task.await;
            }
        }
    }
}

/// Serveur en cours d'exécution.
#[derive(Debug)]
pub struct RunningServer {
    addr: SocketAddr,
    url: String,
    serving: Serving,
    redirect: Option<(SocketAddr, Serving)>,
    tls_upkeep: Option<JoinHandle<()>>,
    automatic_backups: JoinHandle<()>,
    automatic_simulation: JoinHandle<()>,
    db: Database,
    backups: Arc<Backups>,
    network: Arc<Network>,
    remote: Arc<Remote>,
}

impl RunningServer {
    /// Adresse réellement écoutée (utile quand le port demandé était `0`).
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Adresse réellement écoutée par la redirection vers HTTPS, s'il y en a
    /// une.
    pub fn redirect_addr(&self) -> Option<SocketAddr> {
        self.redirect.as_ref().map(|(addr, _)| *addr)
    }

    /// Adresse à ouvrir dans un navigateur ou une fenêtre.
    pub fn url(&self) -> String {
        self.url.clone()
    }

    /// État du partage sur le réseau.
    pub async fn network_status(&self) -> jdr_shared::NetworkStatus {
        self.network.status().await
    }

    /// Arrête le serveur (et son partage sur le réseau), fait une sauvegarde
    /// automatique si des changements ont eu lieu depuis la dernière, puis
    /// ferme la base de données.
    ///
    /// Les requêtes en cours ont [`SHUTDOWN_GRACE`] pour se terminer.
    pub async fn stop(self) {
        self.automatic_backups.abort();
        self.automatic_simulation.abort();
        if let Some(upkeep) = &self.tls_upkeep {
            upkeep.abort();
        }
        self.network.shutdown().await;
        self.remote.shutdown().await;
        if let Some((_, redirect)) = self.redirect {
            redirect.stop().await;
        }
        self.serving.stop().await;
        backups::run_automatic(&self.db, &self.backups, Duration::ZERO).await;
        self.db.close().await;
    }
}

/// Dossier de données par défaut de la plateforme
/// (`%APPDATA%\JDR Tool\data` sous Windows, `~/.local/share/jdrtool` sous Linux).
///
/// Sous Android, le dossier est fourni par le système à l'application : voir
/// `apps/native`.
#[cfg(not(target_os = "android"))]
pub fn default_data_dir() -> Option<PathBuf> {
    directories::ProjectDirs::from("", "", "JDR Tool").map(|dirs| dirs.data_dir().to_path_buf())
}

/// Construit le routeur complet : API, interface web et garde-fous.
///
/// Les gestionnaires lisent l'adresse de l'appelant : le routeur doit être
/// servi avec `into_make_service_with_connect_info::<SocketAddr>()`.
///
/// Une écoute ouverte au réseau ([`HostPolicy::Any`] : partage sur le réseau,
/// tunnel des joueurs à distance, serveur installé) n'accepte jamais la
/// connexion du MJ sans mot de passe. Un relais installé sur la même machine
/// (nginx, tunnel SSH, ngrok…) y ferait sinon passer n'importe quelle requête
/// d'Internet pour une requête locale : rien ne les distingue.
pub fn router(mut state: AppState, policy: HostPolicy) -> Router {
    if policy == HostPolicy::Any {
        state.local_gm_login = false;
    }
    web::precompress_in_background();
    Router::new()
        .nest("/api", api::router())
        .fallback(web::serve)
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            realtime::announce_changes,
        ))
        .layer(axum::middleware::from_fn_with_state(
            policy,
            guard::check_origin,
        ))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

/// Routeur pour une écoute locale (celui que l'application native utilise).
pub fn local_router(state: AppState) -> Router {
    router(state, HostPolicy::LoopbackOnly)
}

/// Écoute sur l'adresse demandée, ouvre la base et sert les requêtes en tâche
/// de fond.
pub async fn start(config: ServerConfig) -> Result<RunningServer, StartError> {
    let is_local = config.bind.ip().is_loopback();

    // On réserve le port avant de toucher aux données : si l'adresse est déjà
    // prise, rien n'a été créé ni ouvert.
    let bind_error = |source| StartError::Bind {
        addr: config.bind,
        source,
    };
    let listener = TcpListener::bind(config.bind).await.map_err(bind_error)?;
    let addr = listener.local_addr().map_err(bind_error)?;
    if config.redirect_http.is_some() && !config.tls.is_enabled() {
        return Err(StartError::RedirectWithoutHttps);
    }
    let redirect_listener = match config.redirect_http {
        Some(redirect) => {
            Some(
                TcpListener::bind(redirect)
                    .await
                    .map_err(|source| StartError::Bind {
                        addr: redirect,
                        source,
                    })?,
            )
        }
        None => None,
    };

    std::fs::create_dir_all(&config.data_dir).map_err(|source| StartError::DataDir {
        path: config.data_dir.clone(),
        source,
    })?;
    let https = tls::prepare(&config.tls, &config.data_dir)?;
    let url = match &https {
        None => format!("http://{addr}"),
        Some(https) => match https.domains.first() {
            Some(domain) => tls::https_url(domain, addr.port()),
            None => tls::https_url(&addr.ip().to_string(), addr.port()),
        },
    };
    if matches!(config.tls, Tls::Acme(_)) && addr.port() != 443 {
        tracing::warn!(
            "certificat automatique : l'autorité vérifie le domaine sur le port 443, qui doit \
             mener à ce serveur (écoute sur le port {})",
            addr.port()
        );
    }
    let db = open_database(&config.data_dir, config.database_url.as_deref()).await?;
    let gm = db.ensure_gm_account().await?;
    let purged = db.purge_expired_sessions().await?;
    if purged > 0 {
        tracing::info!(purged, "sessions expirées supprimées");
    }

    let policy = if is_local {
        HostPolicy::LoopbackOnly
    } else {
        if config.local_gm_login {
            tracing::warn!(
                "connexion du MJ sans mot de passe ignorée : le serveur est ouvert au \
                 réseau. Définissez un mot de passe : jdr-server set-gm-password"
            );
        }
        if https.is_none() {
            tracing::warn!(
                "écoute sur {addr}, accessible depuis le réseau. Les échanges ne sont pas \
                 chiffrés : pour un accès par Internet, activez HTTPS (--acme-domain ou \
                 --tls-cert) ou placez le serveur derrière un relais HTTPS."
            );
        }
        HostPolicy::Any
    };
    if (!is_local || !config.local_gm_login) && db.password_hash(gm.id).await?.is_none() {
        tracing::warn!(
            "le MJ n'a pas de mot de passe et ne peut donc pas se connecter. \
             Définissez-en un : jdr-server set-gm-password"
        );
    }
    let backups = Backups::new(config.data_dir.join(backups::BACKUP_DIR));
    backups.clean_up();
    let network = Network::new(
        config.data_dir.join(network::SETTINGS_FILE),
        addr,
        config.share_ip,
    );
    let remote = Remote::new(config.data_dir.clone(), url.clone());
    let packs = Packs::new(config.data_dir.join(packs::PACKS_DIR));
    let state = AppState::new(
        db.clone(),
        config.local_gm_login,
        backups,
        network,
        remote,
        packs,
    );
    let backups = state.backups.clone();
    let automatic_backups = tokio::spawn({
        let db = db.clone();
        let backups = backups.clone();
        async move {
            // Premier passage immédiat : rattrape une fermeture sans sauvegarde.
            let mut ticker = tokio::time::interval(backups::AUTOMATIC_CHECK_EVERY);
            loop {
                ticker.tick().await;
                backups::run_automatic(&db, &backups, backups::AUTOMATIC_EVERY).await;
            }
        }
    });
    let automatic_simulation = tokio::spawn({
        let state = state.clone();
        async move {
            let mut ticker = tokio::time::interval(api::chronicle::SIMULATION_CHECK_EVERY);
            loop {
                ticker.tick().await;
                api::chronicle::run_due_simulations(&state).await;
            }
        }
    });
    state.network.resume(&state).await;
    state.remote.resume(&state).await;
    let network = state.network.clone();
    let remote = state.remote.clone();
    let app = router(state, policy);
    let (serving, tls_upkeep, domains) = match https {
        None => (Serving::spawn(listener, app), None, Vec::new()),
        Some(https) => (
            Serving::spawn_https(listener, app, https.encryption).map_err(bind_error)?,
            Some(https.upkeep),
            https.domains,
        ),
    };
    let redirect = match redirect_listener {
        Some(listener) => {
            let redirect_addr = listener.local_addr().map_err(bind_error)?;
            let router = tls::redirect_router(addr.port(), domains);
            Some((redirect_addr, Serving::spawn(listener, router)))
        }
        None => None,
    };

    match &redirect {
        Some((redirect_addr, _)) => tracing::info!(
            "JDR Tool écoute sur {url} (HTTPS) ; HTTP renvoyé vers HTTPS sur {redirect_addr}"
        ),
        None if tls_upkeep.is_some() => tracing::info!("JDR Tool écoute sur {url} (HTTPS)"),
        None => tracing::info!("JDR Tool écoute sur {url}"),
    }
    Ok(RunningServer {
        addr,
        url,
        serving,
        redirect,
        tls_upkeep,
        automatic_backups,
        automatic_simulation,
        db,
        backups,
        network,
        remote,
    })
}
