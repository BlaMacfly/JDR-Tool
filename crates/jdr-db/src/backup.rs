//! Sauvegarde à chaud et restauration de la base.
//!
//! * **Sauvegarde** : `VACUUM INTO` écrit une copie cohérente et compacte de la
//!   base pendant qu'elle sert ; les écritures en cours attendent la fin de la
//!   copie, les lectures continuent.
//! * **Restauration** : la sauvegarde est d'abord recopiée à part, vérifiée et
//!   mise au schéma actuel ; son contenu remplace ensuite celui de la base, table
//!   par table, dans **une seule transaction** : en cas d'échec rien ne change,
//!   et le serveur n'a pas à s'arrêter.

use std::path::{Path, PathBuf};

use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{AssertSqlSafe, ConnectOptions, Connection, SqliteConnection};

use crate::{Database, DbError, DbResult, MIGRATOR, prepare, tuned};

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
        sqlx::query("VACUUM INTO ?")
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
        sqlx::query("ATTACH DATABASE ? AS restored")
            .bind(path_text(scratch)?)
            .execute(&mut *conn)
            .await?;
        let copied = copy_attached(&mut conn).await;
        let detached = sqlx::query("DETACH DATABASE restored")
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
async fn copy_attached(conn: &mut SqliteConnection) -> DbResult<()> {
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM main.sqlite_schema \
         WHERE type = 'table' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' \
         AND name <> '_sqlx_migrations' ORDER BY name",
    )
    .fetch_all(&mut *conn)
    .await?;

    let mut tx = conn.begin_with("BEGIN IMMEDIATE").await?;
    // Les clés étrangères ne sont vérifiées qu'à la validation : l'ordre des
    // copies n'a pas d'importance, et un contenu incohérent fait tout échouer.
    sqlx::query("PRAGMA defer_foreign_keys = ON")
        .execute(&mut *tx)
        .await?;

    // Les connexions en cours sont mises de côté : effacer les personnes les
    // effacerait en cascade.
    for table in KEPT_ON_RESTORE {
        sqlx::query(AssertSqlSafe(format!(
            "CREATE TEMP TABLE {} AS SELECT * FROM main.{}",
            quoted(&format!("kept_{table}")),
            quoted(table)
        )))
        .execute(&mut *tx)
        .await?;
    }

    for table in &tables {
        sqlx::query(AssertSqlSafe(format!("DELETE FROM main.{}", quoted(table))))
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
            sqlx::query_scalar("SELECT name FROM pragma_table_info(?1, 'main') ORDER BY cid")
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
        sqlx::query(AssertSqlSafe(format!(
            "INSERT INTO main.{} ({columns}) SELECT {columns} FROM {source}",
            quoted(table)
        )))
        .execute(&mut *tx)
        .await?;
    }

    for table in KEPT_ON_RESTORE {
        sqlx::query(AssertSqlSafe(format!(
            "DROP TABLE temp.{}",
            quoted(&format!("kept_{table}"))
        )))
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;
    Ok(())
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
