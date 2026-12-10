//! Persistance de JDR Tool.
//!
//! Seule cette crate connaît SQL. Le reste de l'application manipule les types
//! de `jdr-core` et passe par les méthodes de [`Database`].
//!
//! Le moteur pris en charge aujourd'hui est SQLite (mode local et petites
//! campagnes). Le schéma n'emploie que du SQL commun à PostgreSQL, dont la prise
//! en charge est prévue avec le mode serveur distant (voir `docs/DATABASE.md`).

mod abilities;
mod ambiance;
mod assets;
mod backup;
mod campaigns;
mod characters;
mod chronicle;
mod convert;
mod dice;
mod export;
mod export_society;
mod history;
mod inventory;
mod journal;
mod magic;
mod maps;
mod members;
mod notifications;
mod packs;
mod rules;
mod sessions;
mod society;
mod states;
mod stats;
mod users;
mod world;

pub use assets::{NewImage, StoredImage};
pub use backup::BackupProblem;
pub use characters::OwnedCharacter;
pub use chronicle::{EffectProblem, EventRefusal, SimulationTurn};
pub use dice::{NewRoll, RollViewer};
pub use history::{CHANGE_TEXT_MAX_CHARS, NewChange};
pub use journal::{JournalReader, NewJournalEntry};
pub use members::PlayerCampaign;
pub use packs::CAMPAIGN_PACKS_MAX;
pub use stats::StatUsage;
pub use users::{DEFAULT_GM_NAME, LOGIN_CODE_LIFETIME};

use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use sqlx::migrate::{MigrateError, Migrator};
use sqlx::sqlite::{
    SqliteConnectOptions, SqliteConnection, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous,
};
use sqlx::{ConnectOptions, Connection, SqlitePool};

/// Migrations du schéma, embarquées dans le programme.
static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// Erreur d'accès aux données.
#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("ressource introuvable")]
    NotFound,
    #[error("impossible de générer un code d'accès unique")]
    AccessCodeExhausted,
    /// L'opération contredit l'état actuel des données (une autre séance est
    /// déjà commencée, par exemple).
    #[error("opération contraire à l'état actuel des données")]
    Conflict,
    #[error("donnée illisible en base ({context}) : {detail}")]
    Corrupt {
        context: &'static str,
        detail: String,
    },
    #[error("erreur de base de données : {0}")]
    Sqlx(#[from] sqlx::Error),
    #[error("erreur d'accès à un fichier : {0}")]
    Io(#[from] std::io::Error),
    #[error("échec de la migration du schéma : {0}")]
    Migrate(#[from] MigrateError),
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
    ///
    /// Plusieurs ouvertures simultanées du même fichier, même neuf, sont sans
    /// risque : chacune attend son tour pour le préparer.
    pub async fn open(path: &Path) -> DbResult<Self> {
        let options = tuned(
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true),
        );
        prepare(&options, &MIGRATOR).await?;
        let pool = pool(options, 8).await?;
        Ok(Self { pool })
    }

    /// Base en mémoire, détruite à la fermeture. Destinée aux tests.
    pub async fn in_memory() -> DbResult<Self> {
        let options = tuned(SqliteConnectOptions::from_str("sqlite::memory:")?);
        // Une base en mémoire n'existe que dans sa connexion : on n'en ouvre
        // qu'une, et c'est elle qui reçoit le schéma.
        let pool = pool(options, 1).await?;
        MIGRATOR.run(&pool).await?;
        Ok(Self { pool })
    }

    /// Ferme proprement les connexions (vide le journal WAL dans le fichier).
    pub async fn close(&self) {
        self.pool.close().await;
    }
}

/// Réglages communs à toutes les connexions.
fn tuned(options: SqliteConnectOptions) -> SqliteConnectOptions {
    options
        .foreign_keys(true)
        // WAL + synchronous=NORMAL : lectures concurrentes et écritures
        // durables sans risque de corruption en cas de coupure.
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .busy_timeout(Duration::from_secs(5))
}

/// Prépare le fichier de la base avec une connexion seule, avant que le pool
/// existe : création, passage en mode WAL, mise à jour du schéma.
///
/// Passer une base neuve en mode WAL demande un verrou exclusif que SQLite
/// n'attend pas : deux connexions qui s'ouvrent en même temps sur une base
/// neuve se gênent, et l'une échoue avec « database is locked ». Une fois le
/// mode WAL inscrit dans le fichier, les connexions du pool peuvent s'ouvrir
/// ensemble sans risque.
async fn prepare(options: &SqliteConnectOptions, migrator: &Migrator) -> DbResult<()> {
    let mut connection = connect_alone(options).await?;

    // Toutes les migrations passent dans une seule transaction : une mise à
    // jour qui échoue en route ne laisse rien derrière elle. Le verrou
    // d'écriture est pris d'emblée : si un autre programme prépare la même base
    // au même moment, celui-ci attend son tour, puis trouve le schéma déjà à
    // jour au lieu de rejouer les mêmes migrations.
    let mut transaction = connection.begin_with("BEGIN IMMEDIATE").await?;
    // `run_direct` est ce que fait `Migrator::run` une fois la connexion
    // obtenue. sqlx le fournit pour les appels sur une connexion précise, où
    // `run` bute sur une limite du compilateur (« implementation of `Acquire`
    // is not general enough »).
    migrator.run_direct(None, &mut *transaction, false).await?;
    transaction.commit().await?;
    tracing::debug!("schéma de la base à jour");

    connection.close().await?;
    Ok(())
}

/// Ouvre une connexion isolée, en insistant tant que la base est verrouillée
/// par une autre connexion occupée à la passer en mode WAL.
async fn connect_alone(options: &SqliteConnectOptions) -> Result<SqliteConnection, sqlx::Error> {
    // Le passage en mode WAL est l'affaire d'un instant : une à deux secondes
    // de tentatives suffisent largement. L'attente varie au hasard pour que
    // deux programmes lancés ensemble ne se gênent pas à chaque tentative.
    for _ in 0..60 {
        match options.connect().await {
            Err(error) if is_busy(&error) => {
                let pause = Duration::from_millis(rand::random_range(10..40));
                tokio::time::sleep(pause).await;
            }
            result => return result,
        }
    }
    options.connect().await
}

/// Vrai si SQLite a refusé l'opération parce que la base est verrouillée.
fn is_busy(error: &sqlx::Error) -> bool {
    // SQLITE_BUSY vaut 5 ; ses variantes le gardent dans l'octet de poids faible.
    error
        .as_database_error()
        .and_then(|error| error.code())
        .and_then(|code| code.parse::<i32>().ok())
        .is_some_and(|code| code & 0xFF == 5)
}

async fn pool(options: SqliteConnectOptions, max_connections: u32) -> DbResult<SqlitePool> {
    let pool = SqlitePoolOptions::new()
        .max_connections(max_connections)
        // Pas de connexion minimale : le pool en ouvrirait une dans une tâche
        // de fond, parfois en même temps que la première.
        .min_connections(0)
        // Une connexion ouverte le reste : la base en mémoire ne vit que dans
        // la sienne.
        .idle_timeout(None)
        .max_lifetime(None)
        .connect_with(options)
        .await?;
    Ok(pool)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file_options(path: &Path) -> SqliteConnectOptions {
        tuned(
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true),
        )
    }

    /// Le mode WAL est inscrit dans le fichier dès la préparation : c'est ce
    /// qui permet aux connexions suivantes de s'ouvrir ensemble.
    #[tokio::test]
    async fn the_journal_mode_is_stored_in_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("essai.db");
        prepare(&file_options(&path), &MIGRATOR).await.unwrap();

        // Une connexion qui ne règle rien trouve la base déjà en mode WAL.
        let mut plain = SqliteConnectOptions::new()
            .filename(&path)
            .connect()
            .await
            .unwrap();
        let mode: String = sqlx::query_scalar("PRAGMA journal_mode")
            .fetch_one(&mut plain)
            .await
            .unwrap();
        assert_eq!(mode, "wal");
    }

    /// Une mise à jour du schéma qui échoue en route ne laisse rien derrière
    /// elle : ni la migration fautive, ni celles qui la précédaient.
    #[tokio::test]
    async fn a_failed_schema_update_leaves_the_database_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let migrations = dir.path().join("migrations");
        std::fs::create_dir(&migrations).unwrap();
        std::fs::write(
            migrations.join("0001_bonne.sql"),
            "CREATE TABLE bonne (id INTEGER PRIMARY KEY);",
        )
        .unwrap();
        std::fs::write(
            migrations.join("0002_fautive.sql"),
            "CREATE TABLE autre (id INTEGER PRIMARY KEY); CREATE TABLE bonne (id INTEGER);",
        )
        .unwrap();
        let migrator = Migrator::new(migrations.as_path()).await.unwrap();

        let options = file_options(&dir.path().join("essai.db"));
        let error = prepare(&options, &migrator).await.unwrap_err();
        assert!(matches!(error, DbError::Migrate(_)), "{error}");

        let mut connection = options.connect().await.unwrap();
        let tables: Vec<String> =
            sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type = 'table'")
                .fetch_all(&mut connection)
                .await
                .unwrap();
        assert!(tables.is_empty(), "tables restées en base : {tables:?}");
    }
}
