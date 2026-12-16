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
mod content_packs;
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
mod rarities;
mod rules;
mod sessions;
mod society;
mod sql;
mod states;
mod stats;
mod trade;
mod users;
mod world;

pub use ambiance::{MusicUsage, NewMusic, StoredMusic};
pub use assets::{NewImage, StoredImage};
pub use backup::{BackupProblem, backup_before_upgrade};
pub use characters::OwnedCharacter;
pub use chronicle::{EffectProblem, EventRefusal, SimulationTurn};
pub use content_packs::PackError;
pub use dice::{NewRoll, RollViewer};
pub use history::{CHANGE_TEXT_MAX_CHARS, NewChange};
pub use journal::{JournalReader, NewJournalEntry};
pub use members::PlayerCampaign;
pub use packs::CAMPAIGN_PACKS_MAX;
pub use sql::Backend;
pub use stats::StatUsage;
pub use trade::{Receipt, TradeError, TradeResult, Trader};
pub use users::{DEFAULT_GM_NAME, LOGIN_CODE_LIFETIME};

use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use sqlx::any::{AnyConnectOptions, AnyPoolOptions};
use sqlx::migrate::{MigrateError, Migrator};
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection, SqliteJournalMode, SqliteSynchronous};
use sqlx::{AnyConnection, AnyPool, ConnectOptions, Connection, Executor};

/// Migrations du schéma SQLite, embarquées dans le programme.
static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// Migrations du schéma PostgreSQL. Le premier fichier porte le numéro de la
/// dernière migration SQLite qu'il reprend : les suivantes avancent ensemble.
static POSTGRES_MIGRATOR: Migrator = sqlx::migrate!("./migrations-postgres");

/// Variable d'environnement qui fait tourner les tests sur PostgreSQL : chaque
/// [`Database::in_memory`] y crée alors un schéma neuf. Réservée à une base de
/// test jetable.
pub const TEST_POSTGRES_URL: &str = "JDR_TEST_POSTGRES_URL";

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
    pool: AnyPool,
    backend: Backend,
}

impl Database {
    /// Ouvre (ou crée) la base SQLite stockée dans le fichier donné et met le
    /// schéma à jour.
    ///
    /// Plusieurs ouvertures simultanées du même fichier, même neuf, sont sans
    /// risque : chacune attend son tour pour le préparer.
    pub async fn open(path: &Path) -> DbResult<Self> {
        sqlx::any::install_default_drivers();
        let options = tuned(
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true),
        );
        prepare(&options, &MIGRATOR).await?;
        let pool = sqlite_pool(sqlite_file_options(path)?, 8, true).await?;
        Ok(Self {
            pool,
            backend: Backend::Sqlite,
        })
    }

    /// Se connecte à une base PostgreSQL (`postgres://utilisateur:mot-de-passe@hôte/base`)
    /// et met le schéma à jour.
    ///
    /// Plusieurs serveurs qui démarrent ensemble sur la même base sont sans
    /// risque : la mise à jour du schéma est protégée par un verrou.
    pub async fn connect(url: &str) -> DbResult<Self> {
        sqlx::any::install_default_drivers();
        let options = AnyConnectOptions::from_str(url)?;
        Self::connect_postgres(options, 16).await
    }

    async fn connect_postgres(options: AnyConnectOptions, max_connections: u32) -> DbResult<Self> {
        let pool = AnyPoolOptions::new()
            .max_connections(max_connections)
            .min_connections(0)
            .acquire_timeout(Duration::from_secs(30))
            .connect_with(options)
            .await?;
        if !pool
            .acquire()
            .await?
            .backend_name()
            .eq_ignore_ascii_case("PostgreSQL")
        {
            return Err(DbError::Sqlx(sqlx::Error::Configuration(
                "l'adresse doit désigner une base PostgreSQL (postgres://…)".into(),
            )));
        }
        POSTGRES_MIGRATOR.run(&pool).await?;
        tracing::debug!("schéma PostgreSQL à jour");
        Ok(Self {
            pool,
            backend: Backend::Postgres,
        })
    }

    /// Base vide détruite à la fermeture. Destinée aux tests.
    ///
    /// SQLite en mémoire, ou un schéma neuf dans la base PostgreSQL désignée par
    /// [`TEST_POSTGRES_URL`] si cette variable est définie.
    pub async fn in_memory() -> DbResult<Self> {
        sqlx::any::install_default_drivers();
        if let Ok(url) = std::env::var(TEST_POSTGRES_URL) {
            return Self::postgres_scratch(&url).await;
        }
        let options = AnyConnectOptions::from_str("sqlite::memory:")?;
        // Une base en mémoire n'existe que dans sa connexion : on n'en ouvre
        // qu'une, et c'est elle qui reçoit le schéma.
        let pool = sqlite_pool(options, 1, false).await?;
        MIGRATOR.run(&pool).await?;
        Ok(Self {
            pool,
            backend: Backend::Sqlite,
        })
    }

    /// Schéma PostgreSQL neuf, propre à un test.
    async fn postgres_scratch(url: &str) -> DbResult<Self> {
        let options = AnyConnectOptions::from_str(&Self::test_schema(url).await?)?;
        // Peu de connexions : les tests tournent par centaines en parallèle.
        Self::connect_postgres(options, 2).await
    }

    /// Crée un schéma vide dans la base PostgreSQL `url` et rend l'adresse qui
    /// y mène. Destiné aux tests : chacun travaille ainsi dans sa propre base.
    pub async fn test_schema(url: &str) -> DbResult<String> {
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        sqlx::any::install_default_drivers();
        let schema = format!(
            "jdr_test_{}_{}_{}",
            std::process::id(),
            COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            rand::random_range(0..1_000_000u32)
        );
        let mut options = AnyConnectOptions::from_str(url)?;
        let mut conn = AnyConnection::connect_with(&options).await?;
        sql::query(&format!("CREATE SCHEMA {schema}"))
            .execute(&mut conn)
            .await?;
        conn.close().await?;
        options
            .database_url
            .query_pairs_mut()
            .append_pair("options", &format!("-c search_path={schema}"));
        Ok(options.database_url.to_string())
    }

    /// Moteur de cette base.
    pub fn backend(&self) -> Backend {
        self.backend
    }

    /// Transaction destinée à lire puis écrire : sous SQLite, elle prend le
    /// verrou d'écriture dès le début, pour que deux transactions ne lisent pas
    /// le même état avant d'écrire. Sous PostgreSQL, la lecture doit verrouiller
    /// ses lignes elle-même (`FOR UPDATE`).
    pub(crate) async fn begin_write(
        &self,
    ) -> Result<sqlx::Transaction<'static, sqlx::Any>, sqlx::Error> {
        match self.backend {
            Backend::Sqlite => self.pool.begin_with("BEGIN IMMEDIATE").await,
            Backend::Postgres => self.pool.begin().await,
        }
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

/// Outils réservés aux tests (de cette crate et du serveur).
#[doc(hidden)]
pub mod testing {
    use std::borrow::Cow;
    use std::path::Path;

    use sqlx::migrate::Migrator;
    use sqlx::sqlite::SqliteConnectOptions;

    use crate::{DbResult, MIGRATOR, prepare, tuned};

    /// Crée une base SQLite au schéma d'une version antérieure du programme :
    /// seules les `migrations` premières migrations y sont appliquées.
    pub async fn create_older_database(path: &Path, migrations: usize) -> DbResult<()> {
        let older = Migrator {
            migrations: Cow::Owned(MIGRATOR.migrations[..migrations].to_vec()),
            ignore_missing: MIGRATOR.ignore_missing,
            locking: MIGRATOR.locking,
            no_tx: MIGRATOR.no_tx,
            table_name: MIGRATOR.table_name.clone(),
            create_schemas: MIGRATOR.create_schemas.clone(),
        };
        let options = tuned(
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true),
        );
        prepare(&options, &older).await
    }

    /// Nombre de migrations que connaît ce programme.
    pub fn migration_count() -> usize {
        MIGRATOR.migrations.len()
    }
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

/// Options du pilote commun pour un fichier SQLite existant.
///
/// sqlx ne sait pas toujours écrire l'adresse d'un chemin Windows
/// (`C:\…`) : on l'écrit ici, chemin encodé en entier.
pub(crate) fn sqlite_file_options(path: &Path) -> DbResult<AnyConnectOptions> {
    let text = path.to_str().ok_or_else(|| DbError::Corrupt {
        context: "chemin de la base",
        detail: format!("chemin non représentable en UTF-8 : {}", path.display()),
    })?;
    let mut encoded = String::with_capacity(text.len() * 2);
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~/".contains(&byte) {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    Ok(AnyConnectOptions::from_str(&format!(
        "sqlite:{encoded}?mode=rw"
    ))?)
}

/// Pool de connexions SQLite. Les clés étrangères et le délai d'attente d'un
/// verrou sont ceux de sqlx par défaut (activées, 5 s) ; le mode WAL est déjà
/// inscrit dans le fichier par [`prepare`].
async fn sqlite_pool(
    options: AnyConnectOptions,
    max_connections: u32,
    file: bool,
) -> DbResult<AnyPool> {
    let pool = AnyPoolOptions::new()
        .max_connections(max_connections)
        // Pas de connexion minimale : le pool en ouvrirait une dans une tâche
        // de fond, parfois en même temps que la première.
        .min_connections(0)
        // Une connexion ouverte le reste : la base en mémoire ne vit que dans
        // la sienne.
        .idle_timeout(None)
        .max_lifetime(None)
        .after_connect(move |conn, _| {
            Box::pin(async move {
                if file {
                    conn.execute("PRAGMA synchronous = NORMAL").await?;
                }
                Ok(())
            })
        })
        .connect_with(options)
        .await?;
    Ok(pool)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sous PostgreSQL, toute clé étrangère doit être `DEFERRABLE` : la
    /// restauration d'une sauvegarde copie les tables par ordre alphabétique
    /// et ne vérifie les liens qu'à la fin. (La migration 0019 l'avait
    /// oublié une fois ; la 0020 le rattrape.)
    #[test]
    fn postgres_foreign_keys_are_deferrable() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations-postgres");
        let mut checked = 0;
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(&path).unwrap();
            for line in text.lines().filter(|line| line.contains("REFERENCES")) {
                checked += 1;
                let fixed_later = name.starts_with("0019_")
                    && line.contains("campaign_id TEXT NOT NULL REFERENCES campaigns");
                assert!(
                    line.contains("DEFERRABLE") || fixed_later,
                    "{name} : clé étrangère non DEFERRABLE : {line}"
                );
            }
        }
        assert!(checked > 100, "{checked} clés étrangères seulement");
    }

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
