//! Sauvegardes de la base : dossier, noms de fichiers, conservation et règle
//! des sauvegardes automatiques.
//!
//! Chaque sauvegarde est un fichier SQLite complet (images comprises) rangé
//! dans le dossier `sauvegardes` du dossier de données. Son nom porte sa date
//! (UTC) et son origine : `jdr-tool-20261209-143000-000-manuelle.db`. Un fichier
//! de ce nom déposé à la main dans le dossier (venu d'une autre machine, par
//! exemple) apparaît dans la liste et peut être restauré.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, NaiveTime, TimeDelta, Utc};
use jdr_core::ChangeAction;
use jdr_db::{BackupProblem, Database, DbError, NewChange};
use jdr_shared::{BackupInfo, BackupKind};
use tokio::sync::Mutex;

/// Nom du dossier des sauvegardes, dans le dossier de données.
pub const BACKUP_DIR: &str = "sauvegardes";
/// Écart minimal entre deux sauvegardes automatiques pendant que le serveur
/// tourne.
pub const AUTOMATIC_EVERY: Duration = Duration::from_secs(6 * 3600);
/// Fréquence à laquelle le serveur se demande si une sauvegarde automatique est
/// due.
pub const AUTOMATIC_CHECK_EVERY: Duration = Duration::from_secs(15 * 60);
/// Nombre de sauvegardes automatiques gardées ; les plus anciennes sont
/// effacées. Les sauvegardes manuelles et d'avant restauration restent jusqu'à
/// ce que le MJ les supprime.
pub const AUTOMATIC_KEPT: usize = 10;

const PREFIX: &str = "jdr-tool-";
const SUFFIX: &str = ".db";
/// Fichier de travail d'une restauration (ignoré par la liste).
const SCRATCH: &str = ".restauration-en-cours.db";
/// Longueur de la date dans un nom : `AAAAMMJJ-HHMMSS-mmm`.
const STAMP_LEN: usize = 19;

#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error("sauvegarde introuvable")]
    NotFound,
    #[error("{0}")]
    Unsuitable(BackupProblem),
    #[error(transparent)]
    Database(#[from] DbError),
    #[error("erreur d'accès au dossier des sauvegardes : {0}")]
    Io(#[from] io::Error),
}

/// Le dossier des sauvegardes. Les opérations qui le modifient passent l'une
/// après l'autre.
#[derive(Debug)]
pub struct Backups {
    dir: PathBuf,
    lock: Mutex<()>,
}

/// Nom de fichier d'une sauvegarde.
pub(crate) fn file_name(created_at: DateTime<Utc>, kind: BackupKind) -> String {
    format!(
        "{PREFIX}{}-{}{SUFFIX}",
        created_at.format("%Y%m%d-%H%M%S-%3f"),
        kind.code()
    )
}

/// Date et origine d'une sauvegarde d'après son nom ; `None` pour tout autre
/// nom (y compris ceux qui tenteraient de sortir du dossier).
pub fn parse_name(name: &str) -> Option<(DateTime<Utc>, BackupKind)> {
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
    {
        return None;
    }
    let rest = name.strip_prefix(PREFIX)?.strip_suffix(SUFFIX)?;
    if rest.len() <= STAMP_LEN + 1 {
        return None;
    }
    let (stamp, kind) = rest.split_at(STAMP_LEN);
    let kind = BackupKind::from_code(kind.strip_prefix('-')?)?;
    let date = NaiveDate::parse_from_str(stamp.get(..8)?, "%Y%m%d").ok()?;
    if stamp.as_bytes().get(8) != Some(&b'-') || stamp.as_bytes().get(15) != Some(&b'-') {
        return None;
    }
    let time = NaiveTime::parse_from_str(stamp.get(9..15)?, "%H%M%S").ok()?;
    let millis: u32 = stamp.get(16..)?.parse().ok()?;
    let created_at = date
        .and_time(time)
        .and_utc()
        .checked_add_signed(TimeDelta::milliseconds(i64::from(millis)))?;
    Some((created_at, kind))
}

impl Backups {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            lock: Mutex::new(()),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Efface le fichier de travail d'une restauration interrompue.
    pub fn clean_up(&self) {
        let scratch = self.dir.join(SCRATCH);
        for suffix in ["", "-wal", "-shm"] {
            let mut path = scratch.clone().into_os_string();
            path.push(suffix);
            let _ = std::fs::remove_file(path);
        }
    }

    /// Les sauvegardes, de la plus récente à la plus ancienne.
    pub async fn list(&self) -> io::Result<Vec<BackupInfo>> {
        let mut entries = match tokio::fs::read_dir(&self.dir).await {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut backups = Vec::new();
        while let Some(entry) = entries.next_entry().await? {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let Some((created_at, kind)) = parse_name(&name) else {
                continue;
            };
            let metadata = entry.metadata().await?;
            if !metadata.is_file() {
                continue;
            }
            backups.push(BackupInfo {
                name,
                kind,
                created_at,
                byte_size: metadata.len(),
            });
        }
        backups.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| b.name.cmp(&a.name))
        });
        Ok(backups)
    }

    /// Chemin d'une sauvegarde existante, d'après son nom.
    pub async fn path_of(&self, name: &str) -> Result<PathBuf, BackupError> {
        parse_name(name).ok_or(BackupError::NotFound)?;
        let path = self.dir.join(name);
        match tokio::fs::metadata(&path).await {
            Ok(metadata) if metadata.is_file() => Ok(path),
            Ok(_) => Err(BackupError::NotFound),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Err(BackupError::NotFound),
            Err(error) => Err(error.into()),
        }
    }

    /// Crée une sauvegarde.
    pub async fn create(&self, db: &Database, kind: BackupKind) -> Result<BackupInfo, BackupError> {
        let _guard = self.lock.lock().await;
        self.create_locked(db, kind).await
    }

    async fn create_locked(
        &self,
        db: &Database,
        kind: BackupKind,
    ) -> Result<BackupInfo, BackupError> {
        tokio::fs::create_dir_all(&self.dir).await?;
        // Deux sauvegardes dans la même milliseconde : la seconde prend la
        // suivante.
        let mut created_at = Utc::now();
        let mut name = file_name(created_at, kind);
        while tokio::fs::try_exists(self.dir.join(&name)).await? {
            created_at += TimeDelta::milliseconds(1);
            name = file_name(created_at, kind);
        }
        let path = self.dir.join(&name);
        if let Err(error) = db.backup_into(&path).await {
            let _ = tokio::fs::remove_file(&path).await;
            return Err(error.into());
        }
        let byte_size = tokio::fs::metadata(&path).await?.len();
        let (created_at, kind) = parse_name(&name).expect("nom produit par file_name");
        if kind == BackupKind::Automatic {
            self.prune_automatic().await?;
        }
        Ok(BackupInfo {
            name,
            kind,
            created_at,
            byte_size,
        })
    }

    /// N'en garde que les [`AUTOMATIC_KEPT`] sauvegardes automatiques les plus
    /// récentes.
    async fn prune_automatic(&self) -> io::Result<()> {
        let automatic = self
            .list()
            .await?
            .into_iter()
            .filter(|backup| backup.kind == BackupKind::Automatic)
            .skip(AUTOMATIC_KEPT);
        for backup in automatic {
            tokio::fs::remove_file(self.dir.join(&backup.name)).await?;
            tracing::info!(name = %backup.name, "ancienne sauvegarde automatique effacée");
        }
        Ok(())
    }

    /// Supprime une sauvegarde.
    pub async fn delete(&self, name: &str) -> Result<BackupInfo, BackupError> {
        let _guard = self.lock.lock().await;
        let path = self.path_of(name).await?;
        let info = self
            .list()
            .await?
            .into_iter()
            .find(|backup| backup.name == name)
            .ok_or(BackupError::NotFound)?;
        tokio::fs::remove_file(path).await?;
        Ok(info)
    }

    /// Restaure une sauvegarde, après en avoir fait une de l'état actuel :
    /// la restauration peut ainsi être annulée. Renvoie cette dernière.
    pub async fn restore(&self, db: &Database, name: &str) -> Result<BackupInfo, BackupError> {
        let _guard = self.lock.lock().await;
        let path = self.path_of(name).await?;
        // Un fichier inutilisable est refusé avant toute écriture.
        Database::check_backup(&path)
            .await?
            .map_err(BackupError::Unsuitable)?;
        let safety = self.create_locked(db, BackupKind::BeforeRestore).await?;
        db.restore_from(&path, &self.dir.join(SCRATCH))
            .await?
            .map_err(BackupError::Unsuitable)?;
        Ok(safety)
    }

    /// Crée une sauvegarde automatique si elle est due :
    /// * aucune sauvegarde n'existe encore et le serveur a des campagnes ;
    /// * ou des changements ont eu lieu depuis la dernière sauvegarde, faite il
    ///   y a au moins `min_age`.
    pub async fn automatic_if_due(
        &self,
        db: &Database,
        min_age: Duration,
    ) -> Result<Option<BackupInfo>, BackupError> {
        let _guard = self.lock.lock().await;
        let last_backup = self.list().await?.first().map(|backup| backup.created_at);
        let due = match last_backup {
            None => db.has_campaigns().await?,
            Some(last_backup) => {
                let changed = db
                    .last_change_at()
                    .await?
                    .is_some_and(|change| change > last_backup);
                let old_enough = Utc::now()
                    .signed_duration_since(last_backup)
                    .to_std()
                    .is_ok_and(|age| age >= min_age);
                changed && old_enough
            }
        };
        if !due {
            return Ok(None);
        }
        self.create_locked(db, BackupKind::Automatic)
            .await
            .map(Some)
    }
}

/// Fait une sauvegarde automatique si elle est due, et l'inscrit dans
/// l'historique du serveur. Les échecs sont journalisés.
pub async fn run_automatic(db: &Database, backups: &Backups, min_age: Duration) {
    match backups.automatic_if_due(db, min_age).await {
        Ok(Some(backup)) => {
            tracing::info!(name = %backup.name, "sauvegarde automatique créée");
            let change = NewChange::on_server(None, ChangeAction::BackupCreated, &backup.name)
                .with_detail(BackupKind::Automatic.label());
            if let Err(error) = db.record_change(&change).await {
                tracing::error!(%error, "historique : écriture impossible");
            }
        }
        Ok(None) => {}
        Err(error) => tracing::error!(%error, "échec de la sauvegarde automatique"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn names_carry_the_date_and_kind() {
        let date =
            Utc.with_ymd_and_hms(2026, 12, 9, 14, 30, 5).unwrap() + TimeDelta::milliseconds(42);
        for kind in BackupKind::ALL {
            let name = file_name(date, kind);
            assert_eq!(parse_name(&name), Some((date, kind)), "{name}");
        }
        assert_eq!(
            file_name(date, BackupKind::Manual),
            "jdr-tool-20261209-143005-042-manuelle.db"
        );
    }

    #[test]
    fn other_names_are_ignored() {
        for name in [
            "jdr-tool.db",
            ".restauration-en-cours.db",
            "jdr-tool-20261209-143005-042-inconnue.db",
            "jdr-tool-20261309-143005-042-manuelle.db",
            "jdr-tool-20261209-143005-042-manuelle.db-wal",
            "../jdr-tool-20261209-143005-042-manuelle.db",
            "jdr-tool-20261209-143005-042-manuelle.db/x",
            "jdr-tool-20261209-143005-04-manuelle.db",
        ] {
            assert_eq!(parse_name(name), None, "{name}");
        }
    }
}
