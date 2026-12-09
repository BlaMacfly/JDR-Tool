//! Serveur de JDR Tool.
//!
//! La même bibliothèque sert dans les trois modes de fonctionnement :
//! * **local** : l'application native (bureau, Android) démarre ce serveur sur
//!   `127.0.0.1` et affiche son interface dans une fenêtre ;
//! * **hébergé par le MJ** et **serveur distant** : le binaire `jdr-server`
//!   l'expose sur le réseau.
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
mod web;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use backups::Backups;
use jdr_db::{Database, NewChange};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tower_http::trace::TraceLayer;

pub use error::AppError;
pub use guard::HostPolicy;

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
    pub(crate) limits: auth::Limits,
}

impl AppState {
    pub fn new(db: Database, local_gm_login: bool, backups: Backups) -> Self {
        Self {
            db,
            local_gm_login,
            backups: Arc::new(backups),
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
    /// Dossier où sont stockées la base de données et les fichiers importés.
    pub data_dir: PathBuf,
    /// Le MJ peut se connecter sans mot de passe depuis la machine qui exécute
    /// le serveur. Vrai pour l'application de bureau ; à désactiver pour un
    /// serveur placé derrière un relais inverse (nginx, Caddy…) installé sur la
    /// même machine, où toutes les requêtes paraissent locales.
    pub local_gm_login: bool,
}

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
}

/// Serveur en cours d'exécution.
#[derive(Debug)]
pub struct RunningServer {
    addr: SocketAddr,
    shutdown: oneshot::Sender<()>,
    task: JoinHandle<()>,
    automatic_backups: JoinHandle<()>,
    db: Database,
    backups: Arc<Backups>,
}

impl RunningServer {
    /// Adresse réellement écoutée (utile quand le port demandé était `0`).
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Adresse à ouvrir dans un navigateur ou une fenêtre.
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Arrête le serveur, fait une sauvegarde automatique si des changements ont
    /// eu lieu depuis la dernière, puis ferme la base de données.
    ///
    /// Les requêtes en cours ont [`SHUTDOWN_GRACE`] pour se terminer ; passé ce
    /// délai (connexion laissée ouverte par un client, par exemple) elles sont
    /// interrompues, pour que la fermeture de l'application ne reste pas bloquée.
    pub async fn stop(mut self) {
        self.automatic_backups.abort();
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
pub fn router(state: AppState, policy: HostPolicy) -> Router {
    Router::new()
        .nest("/api", api::router())
        .fallback(web::serve)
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

    std::fs::create_dir_all(&config.data_dir).map_err(|source| StartError::DataDir {
        path: config.data_dir.clone(),
        source,
    })?;
    let db = Database::open(&config.data_dir.join(DATABASE_FILE)).await?;
    let gm = db.ensure_gm_account().await?;
    let purged = db.purge_expired_sessions().await?;
    if purged > 0 {
        tracing::info!(purged, "sessions expirées supprimées");
    }

    let policy = if is_local {
        HostPolicy::LoopbackOnly
    } else {
        tracing::warn!(
            "écoute sur {addr}, accessible depuis le réseau. Les échanges ne sont pas \
             chiffrés : pour un accès par Internet, placez le serveur derrière un relais \
             HTTPS."
        );
        if db.password_hash(gm.id).await?.is_none() {
            tracing::warn!(
                "le MJ n'a pas de mot de passe : il ne peut se connecter que depuis cette \
                 machine. Pour administrer à distance : jdr-server set-gm-password"
            );
        }
        HostPolicy::Any
    };
    let backups = Backups::new(config.data_dir.join(backups::BACKUP_DIR));
    backups.clean_up();
    let state = AppState::new(db.clone(), config.local_gm_login, backups);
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
    let app = router(state, policy).into_make_service_with_connect_info::<SocketAddr>();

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

    tracing::info!("JDR Tool écoute sur http://{addr}");
    Ok(RunningServer {
        addr,
        shutdown,
        task,
        automatic_backups,
        db,
        backups,
    })
}
