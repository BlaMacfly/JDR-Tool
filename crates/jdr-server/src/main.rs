//! Binaire `jdr-server` : lance le serveur JDR Tool en ligne de commande.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use jdr_server::ServerConfig;

/// Serveur JDR Tool : API et interface web.
#[derive(Debug, Parser)]
#[command(version, about)]
struct Args {
    /// Adresse d'écoute.
    #[arg(long, env = "JDR_BIND", default_value = "127.0.0.1:7878")]
    bind: SocketAddr,

    /// Dossier de données (base SQLite). Par défaut : dossier de données de
    /// l'utilisateur, partagé avec l'application de bureau.
    #[arg(long, env = "JDR_DATA_DIR")]
    data_dir: Option<PathBuf>,

    /// Autorise l'écoute sur une adresse non locale alors que l'authentification
    /// n'existe pas encore : toute personne atteignant le serveur aura les
    /// droits du MJ. À réserver à un réseau de confiance.
    #[arg(long)]
    unsafe_allow_remote: bool,
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,tower_http=warn".into()),
        )
        .init();

    let args = Args::parse();

    let Some(data_dir) = args.data_dir.or_else(jdr_server::default_data_dir) else {
        eprintln!("Impossible de déterminer le dossier de données : précisez --data-dir.");
        return ExitCode::FAILURE;
    };
    tracing::info!("dossier de données : {}", data_dir.display());

    let server = match jdr_server::start(ServerConfig {
        bind: args.bind,
        data_dir,
        allow_remote: args.unsafe_allow_remote,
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
    println!("Ctrl+C pour arrêter.");

    if let Err(error) = tokio::signal::ctrl_c().await {
        tracing::error!(%error, "impossible d'attendre Ctrl+C");
    }
    println!("Arrêt en cours…");
    server.stop().await;
    ExitCode::SUCCESS
}
