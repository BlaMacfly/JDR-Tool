//! Persistance de JDR Tool.
//!
//! Seule cette crate connaît SQL. Le reste de l'application manipule les types
//! de `jdr-core` et passe par les méthodes de [`Database`].
//!
//! Le moteur pris en charge aujourd'hui est SQLite (mode local et petites
//! campagnes). Le schéma n'emploie que du SQL commun à PostgreSQL, dont la prise
//! en charge est prévue avec le mode serveur distant (voir `docs/DATABASE.md`).

mod campaigns;

use std::path::Path;
use std::str::FromStr;

use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};

/// Erreur d'accès aux données.
#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("ressource introuvable")]
    NotFound,
    #[error("impossible de générer un code d'accès unique")]
    AccessCodeExhausted,
    #[error("donnée illisible en base ({context}) : {detail}")]
    Corrupt {
        context: &'static str,
        detail: String,
    },
    #[error("erreur de base de données : {0}")]
    Sqlx(#[from] sqlx::Error),
    #[error("échec de la migration du schéma : {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
}

pub type DbResult<T> = Result<T, DbError>;

/// Point d'accès à la base de données. Peu coûteux à cloner.
#[derive(Debug, Clone)]
pub struct Database {
    pool: SqlitePool,
}

impl Database {
    /// Ouvre (ou crée) la base stockée dans le fichier donné et met le schéma à
    /// jour.
    pub async fn open(path: &Path) -> DbResult<Self> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true);
        Self::connect(options, 8).await
    }

    /// Base en mémoire, détruite à la fermeture. Destinée aux tests.
    pub async fn in_memory() -> DbResult<Self> {
        let options = SqliteConnectOptions::from_str("sqlite::memory:")?;
        // Une base en mémoire n'existe que dans sa connexion : on n'en ouvre qu'une.
        Self::connect(options, 1).await
    }

    async fn connect(options: SqliteConnectOptions, max_connections: u32) -> DbResult<Self> {
        let options = options
            .foreign_keys(true)
            // WAL + synchronous=NORMAL : lectures concurrentes et écritures
            // durables sans risque de corruption en cas de coupure.
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .busy_timeout(std::time::Duration::from_secs(5));

        let pool = SqlitePoolOptions::new()
            .max_connections(max_connections)
            // Indispensable pour la base en mémoire, sans effet gênant sinon.
            .min_connections(1)
            .idle_timeout(None)
            .max_lifetime(None)
            .connect_with(options)
            .await?;

        sqlx::migrate!("./migrations").run(&pool).await?;
        tracing::debug!("schéma de la base à jour");

        Ok(Self { pool })
    }

    /// Ferme proprement les connexions (vide le journal WAL dans le fichier).
    pub async fn close(&self) {
        self.pool.close().await;
    }
}
