//! Sauvegarde à chaud et restauration de la base.
//!
//! * **Sauvegarde** : `VACUUM INTO` écrit une copie cohérente et compacte de la
//!   base pendant qu'elle sert ; les écritures en cours attendent la fin de la
//!   copie, les lectures continuent.
//! * **Restauration** : la sauvegarde est d'abord recopiée à part, vérifiée et
//!   mise au schéma actuel ; son contenu remplace ensuite celui de la base, table
//!   par table, dans **une seule transaction** : en cas d'échec rien ne change,
//!   et le serveur n'a pas à s'arrêter.
//!
//! Une sauvegarde est toujours un fichier SQLite, quel que soit le moteur de la
//! base. Sous PostgreSQL, la sauvegarde recopie chaque table dans un fichier
//! SQLite neuf, lu dans un instantané cohérent de la base ; la restauration fait
//! le chemin inverse. Une sauvegarde d'une installation locale se restaure donc
//! aussi sur un serveur PostgreSQL.

use std::path::{Path, PathBuf};

use futures_util::TryStreamExt;
use sqlx::any::{AnyRow, AnyTypeInfoKind};
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{AnyConnection, ConnectOptions, Connection, Row, ValueRef};

use crate::sql::{self, Backend, Flag};
use crate::{
    Database, DbError, DbResult, MIGRATOR, connect_alone, prepare, sqlite_file_options, tuned,
};

/// Tables gardées telles quelles lors d'une restauration : les connexions en
/// cours. Seules celles des personnes présentes dans la sauvegarde survivent.
const KEPT_ON_RESTORE: [&str; 2] = ["auth_sessions", "login_codes"];

/// Raison pour laquelle un fichier ne peut pas être restauré.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BackupProblem {
    #[error("ce fichier n'est pas une base de données SQLite lisible")]
    Unreadable,
    #[error("ce fichier n'est pas une sauvegarde de JDR Tool")]
    NotJdrTool,
    #[error("la base de ce fichier est endommagée")]
    Damaged,
    #[error("cette sauvegarde vient d'une version plus récente de JDR Tool")]
    TooRecent,
}

/// Copie la base SQLite `path` dans `destination` si son schéma sera mis à
/// jour à sa prochaine ouverture (nouvelle version du programme), pour pouvoir
/// revenir en arrière : une version plus ancienne du programme ne sait pas
/// ouvrir une base mise à jour par une plus récente.
///
/// Renvoie `false`, sans rien écrire, si le fichier n'existe pas encore, n'a
/// pas été créé par JDR Tool, ou si son schéma est déjà à jour. La copie, par
/// `VACUUM INTO`, est cohérente même après un arrêt brutal (journal WAL
/// compris) ; elle garde le schéma d'origine, et la restauration la met à
/// jour comme toute sauvegarde ancienne.
pub async fn backup_before_upgrade(path: &Path, destination: &Path) -> DbResult<bool> {
    if !path.exists() {
        return Ok(false);
    }
    let mut connection = connect_alone(&tuned(SqliteConnectOptions::new().filename(path))).await?;
    let pending = pending_migrations(&mut connection).await;
    let copied = match pending {
        Ok(0) => Ok(false),
        Ok(_) => {
            if let Some(parent) = destination.parent() {
                std::fs::create_dir_all(parent).map_err(|source| DbError::Corrupt {
                    context: "dossier des sauvegardes",
                    detail: source.to_string(),
                })?;
            }
            sqlx::query("VACUUM INTO ?")
                .bind(path_text(destination)?)
                .execute(&mut connection)
                .await
                .map(|_| true)
                .map_err(DbError::from)
        }
        Err(error) => Err(error),
    };
    connection.close().await?;
    copied
}

/// Nombre de migrations connues de ce programme et pas encore appliquées ;
/// zéro pour un fichier qui n'a pas été créé par JDR Tool (rien à protéger).
async fn pending_migrations(connection: &mut sqlx::SqliteConnection) -> DbResult<usize> {
    let created_by_us: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' \
         AND name = '_sqlx_migrations')",
    )
    .fetch_one(&mut *connection)
    .await?;
    if !created_by_us {
        return Ok(0);
    }
    let applied: Vec<i64> =
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success")
            .fetch_all(&mut *connection)
            .await?;
    Ok(MIGRATOR
        .iter()
        .filter(|migration| {
            !migration.migration_type.is_down_migration() && !applied.contains(&migration.version)
        })
        .count())
}

/// Échappe un nom de table ou de colonne pour l'insérer dans une requête.
fn quoted(identifier: &str) -> String {
    format!("\"{}\"", identifier.replace('"', "\"\""))
}

fn path_text(path: &Path) -> DbResult<&str> {
    path.to_str().ok_or_else(|| DbError::Corrupt {
        context: "chemin de sauvegarde",
        detail: format!("chemin non représentable en UTF-8 : {}", path.display()),
    })
}

/// Fichiers annexes de SQLite à côté d'une base.
fn sidecars(path: &Path) -> [PathBuf; 2] {
    let with = |suffix: &str| {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    };
    [with("-wal"), with("-shm")]
}

/// Supprime une base de travail et ses fichiers annexes.
fn remove_database_file(path: &Path) {
    for file in std::iter::once(path.to_path_buf()).chain(sidecars(path)) {
        let _ = std::fs::remove_file(file);
    }
}

/// Vérifie qu'un fichier est une base de JDR Tool intègre, dont le schéma n'est
/// pas plus récent que celui de ce programme.
async fn check_backup_file(path: &Path) -> DbResult<Result<(), BackupProblem>> {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(false)
        .read_only(true)
        // Le fichier n'est pas modifié pendant la lecture : pas de verrou ni de
        // fichier annexe à créer, même pour une base en mode WAL.
        .immutable(true);
    let Ok(mut conn) = options.connect().await else {
        return Ok(Err(BackupProblem::Unreadable));
    };
    let verdict = async {
        let Ok(check) = sqlx::query_scalar::<_, String>("PRAGMA quick_check")
            .fetch_one(&mut conn)
            .await
        else {
            return Err(BackupProblem::Unreadable);
        };
        if check != "ok" {
            return Err(BackupProblem::Damaged);
        }
        let has_migrations: Option<i64> = sqlx::query_scalar(
            "SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = '_sqlx_migrations'",
        )
        .fetch_optional(&mut conn)
        .await
        .map_err(|_| BackupProblem::Unreadable)?;
        if has_migrations.is_none() {
            return Err(BackupProblem::NotJdrTool);
        }
        let applied: Vec<(i64, Vec<u8>)> =
            sqlx::query_as("SELECT version, checksum FROM _sqlx_migrations WHERE success")
                .fetch_all(&mut conn)
                .await
                .map_err(|_| BackupProblem::NotJdrTool)?;
        if applied.is_empty() {
            return Err(BackupProblem::NotJdrTool);
        }
        let latest = MIGRATOR.iter().map(|m| m.version).max().unwrap_or(0);
        if applied.iter().any(|(version, _)| *version > latest) {
            return Err(BackupProblem::TooRecent);
        }
        // Chaque étape appliquée doit être exactement l'une des nôtres : sinon
        // la base vient d'une autre application.
        let ours = applied.iter().all(|(version, checksum)| {
            MIGRATOR
                .iter()
                .any(|m| m.version == *version && m.checksum.as_ref() == checksum.as_slice())
        });
        if !ours {
            return Err(BackupProblem::NotJdrTool);
        }
        Ok(())
    }
    .await;
    let _ = conn.close().await;
    Ok(verdict)
}

impl Database {
    /// Écrit une copie cohérente de la base dans `path`, qui ne doit pas exister.
    pub async fn backup_into(&self, path: &Path) -> DbResult<()> {
        if self.backend == Backend::Postgres {
            return self.backup_postgres_into(path).await;
        }
        sql::query("VACUUM INTO ?")
            .bind(path_text(path)?)
            .execute(&self.pool)
            .await?;
        // Une base ouverte en mémoire écrit sa copie en mémoire elle aussi,
        // sans erreur : une sauvegarde n'est réussie que si le fichier existe.
        match std::fs::metadata(path) {
            Ok(metadata) if metadata.len() > 0 => Ok(()),
            Ok(_) => Err(DbError::Io(std::io::Error::other(
                "la copie de la base est vide",
            ))),
            Err(error) => Err(DbError::Io(error)),
        }
    }

    /// Vérifie qu'un fichier de sauvegarde peut être restauré, sans le modifier.
    pub async fn check_backup(path: &Path) -> DbResult<Result<(), BackupProblem>> {
        check_backup_file(path).await
    }

    /// Remplace tout le contenu de la base par celui de la sauvegarde `path`.
    ///
    /// `scratch` est un fichier de travail (dans le même dossier, de
    /// préférence) : la sauvegarde y est recopiée puis mise au schéma actuel,
    /// sans toucher à l'original. Il est supprimé à la fin.
    ///
    /// Les connexions en cours (`auth_sessions`, `login_codes`) sont gardées
    /// pour les personnes qui figurent dans la sauvegarde ; les autres sont
    /// supprimées.
    pub async fn restore_from(
        &self,
        path: &Path,
        scratch: &Path,
    ) -> DbResult<Result<(), BackupProblem>> {
        if let Err(problem) = check_backup_file(path).await? {
            return Ok(Err(problem));
        }

        remove_database_file(scratch);
        let copied = std::fs::copy(path, scratch).map(|_| ());
        let result = match copied {
            Ok(()) if self.backend == Backend::Postgres => self.restore_postgres(scratch).await,
            Ok(()) => self.restore_copy(scratch).await,
            Err(error) => Err(DbError::Io(error)),
        };
        remove_database_file(scratch);
        result.map(Ok)
    }

    async fn restore_copy(&self, scratch: &Path) -> DbResult<()> {
        // Mise au schéma actuel de la copie (celui de la base l'est déjà).
        let options = tuned(SqliteConnectOptions::new().filename(scratch));
        prepare(&options, &MIGRATOR).await?;

        let mut conn = self.pool.acquire().await?;
        sql::query("ATTACH DATABASE ? AS restored")
            .bind(path_text(scratch)?)
            .execute(&mut *conn)
            .await?;
        let copied = copy_attached(&mut conn).await;
        let detached = sql::query("DETACH DATABASE restored")
            .execute(&mut *conn)
            .await;
        if detached.is_err() {
            // Une connexion restée liée au fichier de travail ne doit pas
            // retourner dans le pool.
            conn.close_on_drop();
        }
        copied?;
        detached?;
        Ok(())
    }
}

/// Copie le contenu de la base attachée `restored` dans la base principale.
async fn copy_attached(conn: &mut AnyConnection) -> DbResult<()> {
    let tables: Vec<String> = sql::query_scalar(
        "SELECT name FROM main.sqlite_schema \
         WHERE type = 'table' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' \
         AND name <> '_sqlx_migrations' ORDER BY name",
    )
    .fetch_all(&mut *conn)
    .await?;

    let mut tx = conn.begin_with("BEGIN IMMEDIATE").await?;
    // Les clés étrangères ne sont vérifiées qu'à la validation : l'ordre des
    // copies n'a pas d'importance, et un contenu incohérent fait tout échouer.
    sql::query("PRAGMA defer_foreign_keys = ON")
        .execute(&mut *tx)
        .await?;

    // Les connexions en cours sont mises de côté : effacer les personnes les
    // effacerait en cascade.
    for table in KEPT_ON_RESTORE {
        sql::query(&format!(
            "CREATE TEMP TABLE {} AS SELECT * FROM main.{}",
            quoted(&format!("kept_{table}")),
            quoted(table)
        ))
        .execute(&mut *tx)
        .await?;
    }

    for table in &tables {
        sql::query(&format!("DELETE FROM main.{}", quoted(table)))
            .execute(&mut *tx)
            .await?;
    }

    // Les connexions gardées en dernier : elles ne survivent que pour les
    // personnes déjà recopiées.
    let (kept, restored): (Vec<&String>, Vec<&String>) = tables
        .iter()
        .partition(|table| KEPT_ON_RESTORE.contains(&table.as_str()));
    for table in restored.into_iter().chain(kept) {
        let columns: Vec<String> =
            sql::query_scalar("SELECT name FROM pragma_table_info(?1, 'main') ORDER BY cid")
                .bind(table)
                .fetch_all(&mut *tx)
                .await?;
        let columns = columns
            .iter()
            .map(|column| quoted(column))
            .collect::<Vec<_>>()
            .join(", ");
        let source = if KEPT_ON_RESTORE.contains(&table.as_str()) {
            // Connexions en cours, pour les personnes que la sauvegarde connaît.
            format!(
                "temp.{} WHERE user_id IN (SELECT id FROM main.users)",
                quoted(&format!("kept_{table}"))
            )
        } else {
            format!("restored.{}", quoted(table))
        };
        sql::query(&format!(
            "INSERT INTO main.{} ({columns}) SELECT {columns} FROM {source}",
            quoted(table)
        ))
        .execute(&mut *tx)
        .await?;
    }

    for table in KEPT_ON_RESTORE {
        sql::query(&format!(
            "DROP TABLE temp.{}",
            quoted(&format!("kept_{table}"))
        ))
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;
    Ok(())
}

/// Une valeur lue dans une table, quel que soit le moteur.
enum Cell {
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

/// Type d'une colonne de la table où l'on écrit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Column {
    /// SQLite : la valeur garde son type ; un booléen devient 0/1.
    Untyped,
    Bool,
    Int,
    Real,
    Text,
    Blob,
}

impl Column {
    /// Type PostgreSQL tel que l'écrit `information_schema.columns.data_type`.
    fn postgres(data_type: &str) -> DbResult<Self> {
        Ok(match data_type {
            "boolean" => Self::Bool,
            "smallint" | "integer" | "bigint" => Self::Int,
            "real" | "double precision" => Self::Real,
            "text" | "character varying" => Self::Text,
            "bytea" => Self::Blob,
            other => {
                return Err(DbError::Corrupt {
                    context: "copie de table",
                    detail: format!("type de colonne inattendu : {other}"),
                });
            }
        })
    }
}

fn read_cell(row: &AnyRow, index: usize) -> DbResult<Cell> {
    let raw = row.try_get_raw(index)?;
    if raw.is_null() {
        return Ok(Cell::Null);
    }
    Ok(match raw.type_info().kind() {
        AnyTypeInfoKind::Bool => Cell::Bool(row.try_get(index)?),
        kind if kind.is_integer() => Cell::Int(row.try_get(index)?),
        AnyTypeInfoKind::Real | AnyTypeInfoKind::Double => Cell::Real(row.try_get(index)?),
        AnyTypeInfoKind::Blob => Cell::Blob(row.try_get(index)?),
        _ => Cell::Text(row.try_get(index)?),
    })
}

/// Lie `cell` au paramètre suivant, converti au type de la colonne visée.
fn bind_cell<'q>(
    query: sqlx::query::Query<'q, sqlx::Any, sqlx::any::AnyArguments>,
    cell: Cell,
    column: Column,
) -> DbResult<sqlx::query::Query<'q, sqlx::Any, sqlx::any::AnyArguments>> {
    let mismatch = || DbError::Corrupt {
        context: "copie de table",
        detail: format!("valeur incompatible avec une colonne {column:?}"),
    };
    Ok(match (column, cell) {
        (Column::Untyped, Cell::Null) => query.bind(None::<String>),
        (Column::Untyped | Column::Int, Cell::Bool(b)) => query.bind(i64::from(b)),
        (Column::Untyped | Column::Int, Cell::Int(n)) => query.bind(n),
        (Column::Untyped | Column::Real, Cell::Real(x)) => query.bind(x),
        (Column::Untyped | Column::Text, Cell::Text(t)) => query.bind(t),
        (Column::Untyped | Column::Blob, Cell::Blob(b)) => query.bind(b),
        (Column::Bool, Cell::Null) => query.bind(None::<bool>),
        (Column::Int, Cell::Null) => query.bind(None::<i64>),
        (Column::Real, Cell::Null) => query.bind(None::<f64>),
        (Column::Text, Cell::Null) => query.bind(None::<String>),
        (Column::Blob, Cell::Null) => query.bind(None::<Vec<u8>>),
        (Column::Bool, Cell::Bool(b)) => query.bind(b),
        (Column::Bool, Cell::Int(n)) => query.bind(Flag(n != 0).0),
        (Column::Real, Cell::Int(n)) => query.bind(n as f64),
        _ => return Err(mismatch()),
    })
}

/// Tables de JDR Tool, d'après le schéma d'une base SQLite.
async fn sqlite_tables(conn: &mut AnyConnection) -> DbResult<Vec<String>> {
    Ok(sql::query_scalar(
        "SELECT name FROM sqlite_schema \
         WHERE type = 'table' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' \
         AND name <> '_sqlx_migrations' ORDER BY name",
    )
    .fetch_all(&mut *conn)
    .await?)
}

async fn sqlite_columns(conn: &mut AnyConnection, table: &str) -> DbResult<Vec<String>> {
    Ok(
        sql::query_scalar("SELECT name FROM pragma_table_info(?1) ORDER BY cid")
            .bind(table.to_owned())
            .fetch_all(&mut *conn)
            .await?,
    )
}

/// Recopie les lignes d'une table d'une connexion à l'autre.
async fn copy_rows(
    from: &mut AnyConnection,
    to: &mut AnyConnection,
    table: &str,
    columns: &[(String, Column)],
) -> DbResult<()> {
    let names = columns
        .iter()
        .map(|(name, _)| quoted(name))
        .collect::<Vec<_>>()
        .join(", ");
    let slots = (1..=columns.len())
        .map(|n| format!("${n}"))
        .collect::<Vec<_>>()
        .join(", ");
    let insert = format!("INSERT INTO {} ({names}) VALUES ({slots})", quoted(table));
    let select = format!("SELECT {names} FROM {}", quoted(table));
    let mut rows = sql::query(&select).fetch(&mut *from);
    while let Some(row) = rows.try_next().await? {
        let mut query = sql::query(&insert);
        for (index, (_, column)) in columns.iter().enumerate() {
            query = bind_cell(query, read_cell(&row, index)?, *column)?;
        }
        query.execute(&mut *to).await?;
    }
    Ok(())
}

/// Connexion directe à un fichier SQLite, par le pilote commun.
async fn sqlite_file(path: &Path) -> DbResult<AnyConnection> {
    Ok(AnyConnection::connect_with(&sqlite_file_options(path)?).await?)
}

impl Database {
    /// Sauvegarde d'une base PostgreSQL : un fichier SQLite neuf, au schéma
    /// actuel, qui reçoit le contenu de chaque table lu dans un même instantané.
    async fn backup_postgres_into(&self, path: &Path) -> DbResult<()> {
        if path.exists() {
            return Err(DbError::Io(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!("{} existe déjà", path.display()),
            )));
        }
        let written = async {
            let options = tuned(
                SqliteConnectOptions::new()
                    .filename(path)
                    .create_if_missing(true),
            );
            prepare(&options, &MIGRATOR).await?;

            let mut target = sqlite_file(path).await?;
            let copied = async {
                // Chaque ligne vient d'une base cohérente : l'ordre des copies
                // n'importe pas.
                sql::query("PRAGMA foreign_keys = OFF")
                    .execute(&mut target)
                    .await?;
                let tables = sqlite_tables(&mut target).await?;
                let mut source = self
                    .pool
                    .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
                    .await?;
                let mut tx = target.begin().await?;
                for table in &tables {
                    let columns = sqlite_columns(&mut tx, table).await?;
                    let columns: Vec<_> = columns
                        .into_iter()
                        .map(|name| (name, Column::Untyped))
                        .collect();
                    copy_rows(&mut source, &mut tx, table, &columns).await?;
                }
                tx.commit().await?;
                source.commit().await?;
                DbResult::Ok(())
            }
            .await;
            let _ = target.close().await;
            copied
        }
        .await;
        if written.is_err() {
            remove_database_file(path);
        }
        written
    }

    /// Restauration dans une base PostgreSQL depuis la copie de travail, déjà
    /// vérifiée et mise au schéma actuel.
    async fn restore_postgres(&self, scratch: &Path) -> DbResult<()> {
        let options = tuned(SqliteConnectOptions::new().filename(scratch));
        prepare(&options, &MIGRATOR).await?;
        let mut source = sqlite_file(scratch).await?;
        let copied = self.copy_into_postgres(&mut source).await;
        let _ = source.close().await;
        copied
    }

    async fn copy_into_postgres(&self, source: &mut AnyConnection) -> DbResult<()> {
        let tables = sqlite_tables(source).await?;
        let mut tx = self.pool.begin().await?;
        // Les clés étrangères ne sont vérifiées qu'à la validation : l'ordre des
        // copies n'a pas d'importance, et un contenu incohérent fait tout échouer.
        sql::query("SET CONSTRAINTS ALL DEFERRED")
            .execute(&mut *tx)
            .await?;
        // Les connexions en cours sont mises de côté avant de tout vider.
        for table in KEPT_ON_RESTORE {
            sql::query(&format!(
                "CREATE TEMP TABLE {} ON COMMIT DROP AS SELECT * FROM {}",
                quoted(&format!("kept_{table}")),
                quoted(table)
            ))
            .execute(&mut *tx)
            .await?;
        }
        let all = tables
            .iter()
            .map(|t| quoted(t))
            .collect::<Vec<_>>()
            .join(", ");
        sql::query(&format!("TRUNCATE {all}"))
            .execute(&mut *tx)
            .await?;

        for table in &tables {
            let names = sqlite_columns(source, table).await?;
            let types: Vec<(String, String)> = sql::query_as(
                "SELECT CAST(column_name AS TEXT), CAST(data_type AS TEXT) \
                 FROM information_schema.columns \
                 WHERE table_schema = current_schema() AND table_name = ?1",
            )
            .bind(table.clone())
            .fetch_all(&mut *tx)
            .await?;
            let mut columns = Vec::with_capacity(names.len());
            for name in names {
                let data_type = types
                    .iter()
                    .find(|(column, _)| *column == name)
                    .map(|(_, data_type)| data_type.as_str())
                    .ok_or_else(|| DbError::Corrupt {
                        context: "copie de table",
                        detail: format!("colonne {table}.{name} absente de PostgreSQL"),
                    })?;
                columns.push((name, Column::postgres(data_type)?));
            }
            if KEPT_ON_RESTORE.contains(&table.as_str()) {
                continue;
            }
            copy_rows(source, &mut tx, table, &columns).await?;
        }

        // Les connexions gardées en dernier : elles ne survivent que pour les
        // personnes que la sauvegarde connaît.
        for table in KEPT_ON_RESTORE {
            sql::query(&format!(
                "INSERT INTO {} SELECT * FROM {} WHERE user_id IN (SELECT id FROM users)",
                quoted(table),
                quoted(&format!("kept_{table}"))
            ))
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_are_quoted() {
        assert_eq!(quoted("campaigns"), "\"campaigns\"");
        assert_eq!(quoted("a\"b"), "\"a\"\"b\"");
    }

    #[test]
    fn sidecar_files_sit_next_to_the_database() {
        let [wal, shm] = sidecars(Path::new("dossier/base.db"));
        assert_eq!(wal, Path::new("dossier/base.db-wal"));
        assert_eq!(shm, Path::new("dossier/base.db-shm"));
    }
}
