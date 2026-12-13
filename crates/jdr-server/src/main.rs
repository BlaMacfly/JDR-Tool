//! Binaire `jdr-server` : lance le serveur JDR Tool en ligne de commande.

use std::io::{BufRead, IsTerminal};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use jdr_server::{Acme, ServerConfig, Tls};

/// Serveur JDR Tool : API et interface web.
#[derive(Debug, Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,

    /// Adresse d'écoute. `127.0.0.1:7878` (par défaut) n'accepte que cette
    /// machine ; `0.0.0.0:7878` ouvre le serveur au réseau.
    #[arg(long, env = "JDR_BIND", default_value = "127.0.0.1:7878")]
    bind: SocketAddr,

    /// Dossier de données (base SQLite, fichiers importés). Par défaut : dossier
    /// de données de l'utilisateur, partagé avec l'application de bureau.
    #[arg(long, env = "JDR_DATA_DIR", global = true)]
    data_dir: Option<PathBuf>,

    /// Base PostgreSQL à employer à la place du fichier SQLite du dossier de
    /// données : `postgres://utilisateur:mot-de-passe@hôte:5432/base`. Pour un
    /// serveur installé sur une machine distante. Le dossier de données garde
    /// les sauvegardes et les réglages.
    #[arg(long, env = "JDR_DATABASE_URL", global = true, hide_env_values = true)]
    database_url: Option<String>,

    /// Connexion du MJ sans mot de passe depuis cette machine, pour un usage
    /// personnel du serveur. Désactivée par défaut : derrière un relais inverse
    /// (nginx, Caddy…) ou un tunnel installé sur la même machine, toute requête
    /// d'Internet passerait pour locale. Jamais accordée quand le serveur est
    /// ouvert au réseau.
    #[arg(long, env = "JDR_LOCAL_GM_LOGIN")]
    local_gm_login: Option<bool>,

    /// Adresse sur laquelle s'ouvre le partage sur le réseau, quand le MJ
    /// l'active depuis ses réglages : toutes les cartes réseau par défaut
    /// (`0.0.0.0`), ou une seule (l'adresse Hamachi de cette machine, par
    /// exemple).
    #[arg(long, env = "JDR_SHARE_IP", default_value_t = jdr_server::SHARE_ON_ALL_INTERFACES)]
    share_ip: IpAddr,

    /// HTTPS avec un certificat fourni : fichier PEM du certificat suivi des
    /// certificats intermédiaires (`fullchain.pem` de certbot). Relu quand il
    /// change, sans redémarrer.
    #[arg(
        long,
        env = "JDR_TLS_CERT",
        requires = "tls_key",
        conflicts_with = "acme_domain",
        help_heading = "HTTPS"
    )]
    tls_cert: Option<PathBuf>,

    /// Clé privée du certificat (fichier PEM, `privkey.pem` de certbot).
    #[arg(
        long,
        env = "JDR_TLS_KEY",
        requires = "tls_cert",
        help_heading = "HTTPS"
    )]
    tls_key: Option<PathBuf>,

    /// HTTPS avec un certificat obtenu et renouvelé automatiquement auprès de
    /// Let's Encrypt, pour ce nom de domaine (répétable, ou séparés par des
    /// virgules). Le domaine doit mener à cette machine et le port 443 être
    /// ouvert : écoutez sur `0.0.0.0:443`.
    #[arg(
        long,
        env = "JDR_ACME_DOMAIN",
        value_delimiter = ',',
        help_heading = "HTTPS"
    )]
    acme_domain: Vec<String>,

    /// Adresse électronique transmise à Let's Encrypt, qui prévient en cas de
    /// problème de renouvellement. Facultative.
    #[arg(
        long,
        env = "JDR_ACME_EMAIL",
        requires = "acme_domain",
        help_heading = "HTTPS"
    )]
    acme_email: Option<String>,

    /// Emploie l'annuaire d'essai de Let's Encrypt (certificat non reconnu par
    /// les navigateurs) : pour vérifier une installation sans risquer les
    /// limites de l'annuaire réel.
    #[arg(
        long,
        env = "JDR_ACME_STAGING",
        requires = "acme_domain",
        help_heading = "HTTPS"
    )]
    acme_staging: bool,

    /// Annuaire ACME autre que Let's Encrypt (autorité interne).
    #[arg(
        long,
        env = "JDR_ACME_DIRECTORY",
        requires = "acme_domain",
        conflicts_with = "acme_staging",
        help_heading = "HTTPS"
    )]
    acme_directory: Option<String>,

    /// Certificat racine (PEM) de cet annuaire, s'il n'est pas reconnu
    /// publiquement.
    #[arg(
        long,
        env = "JDR_ACME_DIRECTORY_CA",
        requires = "acme_directory",
        help_heading = "HTTPS"
    )]
    acme_directory_ca: Option<PathBuf>,

    /// Écoute HTTP supplémentaire qui renvoie vers HTTPS (`0.0.0.0:80`).
    #[arg(long, env = "JDR_HTTP_REDIRECT", help_heading = "HTTPS")]
    http_redirect: Option<SocketAddr>,
}

impl Cli {
    fn tls(&self) -> Tls {
        if let (Some(certificate), Some(key)) = (&self.tls_cert, &self.tls_key) {
            return Tls::Files {
                certificate: certificate.clone(),
                key: key.clone(),
            };
        }
        if self.acme_domain.is_empty() {
            return Tls::None;
        }
        let directory = match (&self.acme_directory, self.acme_staging) {
            (Some(directory), _) => directory.clone(),
            (None, true) => jdr_server::tls::LETS_ENCRYPT_STAGING.to_owned(),
            (None, false) => jdr_server::tls::LETS_ENCRYPT.to_owned(),
        };
        Tls::Acme(Acme {
            domains: self.acme_domain.clone(),
            contact: self.acme_email.clone(),
            directory,
            directory_ca: self.acme_directory_ca.clone(),
        })
    }
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Définit le mot de passe du MJ, nécessaire pour administrer depuis un
    /// autre appareil. Il est demandé au clavier, ou lu sur l'entrée standard
    /// quand elle n'est pas un terminal.
    SetGmPassword,
    /// Supprime le mot de passe du MJ : il ne pourra plus se connecter que
    /// depuis la machine qui exécute le serveur.
    ClearGmPassword,
}

/// Lit le nouveau mot de passe : deux fois au clavier, sans écho, ou une ligne
/// de l'entrée standard (scripts, conteneurs).
fn read_new_password() -> Result<String, String> {
    if std::io::stdin().is_terminal() {
        let first = rpassword::prompt_password("Nouveau mot de passe du MJ : ")
            .map_err(|error| format!("lecture impossible : {error}"))?;
        let second = rpassword::prompt_password("Confirmez-le : ")
            .map_err(|error| format!("lecture impossible : {error}"))?;
        if first != second {
            return Err("les deux saisies diffèrent.".into());
        }
        Ok(first)
    } else {
        let mut line = String::new();
        std::io::stdin()
            .lock()
            .read_line(&mut line)
            .map_err(|error| format!("lecture impossible : {error}"))?;
        Ok(line.trim_end_matches(['\r', '\n']).to_owned())
    }
}

/// Attend une demande d'arrêt : Ctrl+C, ou sous Unix le signal `SIGTERM`
/// qu'envoient systemd, Docker ou `kill` (sans quoi le serveur serait
/// interrompu sans faire sa sauvegarde de fermeture).
async fn stop_requested() {
    let ctrl_c = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::error!(%error, "impossible d'attendre Ctrl+C");
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut terminate) => {
                tokio::select! {
                    () = ctrl_c => {}
                    _ = terminate.recv() => {}
                }
            }
            Err(error) => {
                tracing::error!(%error, "impossible d'attendre SIGTERM");
                ctrl_c.await;
            }
        }
    }
    #[cfg(not(unix))]
    ctrl_c.await;
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,tower_http=warn".into()),
        )
        .init();

    let cli = Cli::parse();
    let tls = cli.tls();

    let Some(data_dir) = cli.data_dir.or_else(jdr_server::default_data_dir) else {
        eprintln!("Impossible de déterminer le dossier de données : précisez --data-dir.");
        return ExitCode::FAILURE;
    };
    tracing::info!("dossier de données : {}", data_dir.display());

    match cli.command {
        Some(Command::SetGmPassword) => {
            let password = match read_new_password() {
                Ok(password) => password,
                Err(error) => {
                    eprintln!("Mot de passe non modifié : {error}");
                    return ExitCode::FAILURE;
                }
            };
            return match jdr_server::admin::set_gm_password(
                &data_dir,
                cli.database_url.as_deref(),
                Some(&password),
            )
            .await
            {
                Ok(()) => {
                    println!(
                        "Mot de passe du MJ enregistré. Les sessions du MJ ouvertes sur \
                         d'autres appareils sont fermées."
                    );
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("Mot de passe non modifié : {error}");
                    ExitCode::FAILURE
                }
            };
        }
        Some(Command::ClearGmPassword) => {
            return match jdr_server::admin::set_gm_password(
                &data_dir,
                cli.database_url.as_deref(),
                None,
            )
            .await
            {
                Ok(()) => {
                    println!("Mot de passe du MJ supprimé.");
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("Échec : {error}");
                    ExitCode::FAILURE
                }
            };
        }
        None => {}
    }

    let server = match jdr_server::start(ServerConfig {
        bind: cli.bind,
        data_dir,
        database_url: cli.database_url,
        local_gm_login: cli.local_gm_login.unwrap_or(false),
        share_ip: cli.share_ip,
        tls,
        redirect_http: cli.http_redirect,
    })
    .await
    {
        Ok(server) => server,
        Err(error) => {
            eprintln!("Démarrage impossible : {error}");
            return ExitCode::FAILURE;
        }
    };

    println!("JDR Tool est prêt : {}", server.url());
    let network = server.network_status().await;
    match network.mode {
        jdr_shared::NetworkMode::Shared => {
            println!("Partagé sur le réseau (port {}) :", network.port);
            for address in &network.addresses {
                if address.interface.is_empty() {
                    println!("  {} ({})", address.url, address.label);
                } else {
                    println!(
                        "  {} ({}, {})",
                        address.url, address.label, address.interface
                    );
                }
            }
        }
        jdr_shared::NetworkMode::Local => {
            if let Some(problem) = &network.problem {
                println!("Partage sur le réseau impossible : {problem}");
            }
        }
        jdr_shared::NetworkMode::Exposed => {}
    }
    println!("Ctrl+C pour arrêter.");

    stop_requested().await;
    println!("Arrêt en cours…");
    server.stop().await;
    ExitCode::SUCCESS
}
