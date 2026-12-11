//! Binaire `jdr-server` : lance le serveur JDR Tool en ligne de commande.

use std::io::{BufRead, IsTerminal};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use jdr_server::ServerConfig;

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

    /// Connexion du MJ sans mot de passe depuis cette machine. Par défaut :
    /// activée si le serveur n'écoute que localement. À laisser désactivée
    /// derrière un relais inverse (nginx, Caddy…) installé sur la même machine.
    #[arg(long, env = "JDR_LOCAL_GM_LOGIN")]
    local_gm_login: Option<bool>,

    /// Adresse sur laquelle s'ouvre le partage sur le réseau, quand le MJ
    /// l'active depuis ses réglages : toutes les cartes réseau par défaut
    /// (`0.0.0.0`), ou une seule (l'adresse Hamachi de cette machine, par
    /// exemple).
    #[arg(long, env = "JDR_SHARE_IP", default_value_t = jdr_server::SHARE_ON_ALL_INTERFACES)]
    share_ip: IpAddr,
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

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,tower_http=warn".into()),
        )
        .init();

    let cli = Cli::parse();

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
        local_gm_login: cli
            .local_gm_login
            .unwrap_or_else(|| cli.bind.ip().is_loopback()),
        share_ip: cli.share_ip,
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

    if let Err(error) = tokio::signal::ctrl_c().await {
        tracing::error!(%error, "impossible d'attendre Ctrl+C");
    }
    println!("Arrêt en cours…");
    server.stop().await;
    ExitCode::SUCCESS
}
