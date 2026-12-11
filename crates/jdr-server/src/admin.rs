//! Opérations d'administration lancées en ligne de commande
//! (`jdr-server set-gm-password`…), sans passer par l'interface.
//!
//! Elles servent surtout sur un serveur distant, où personne n'est assis
//! devant la machine pour profiter de la connexion locale du MJ.

use std::path::Path;

use jdr_core::ValidationErrors;
use jdr_core::user::check_new_password;
use jdr_db::{Database, DbError};

use crate::auth::hash_password_blocking;
use crate::error::AppError;

#[derive(Debug, thiserror::Error)]
pub enum AdminError {
    #[error("mot de passe refusé : {0}")]
    Invalid(ValidationErrors),
    #[error("impossible de préparer le dossier de données {path} : {source}")]
    DataDir {
        path: String,
        source: std::io::Error,
    },
    #[error("base de données : {0}")]
    Database(#[from] DbError),
    #[error("{0}")]
    Internal(String),
}

async fn open(data_dir: &Path, database_url: Option<&str>) -> Result<Database, AdminError> {
    std::fs::create_dir_all(data_dir).map_err(|source| AdminError::DataDir {
        path: data_dir.display().to_string(),
        source,
    })?;
    Ok(crate::open_database(data_dir, database_url).await?)
}

/// Définit (avec `Some`) ou supprime (avec `None`) le mot de passe du MJ.
///
/// Toutes les sessions du MJ sont fermées : si le mot de passe a été changé
/// parce qu'il avait fuité, plus personne n'en profite.
///
/// `database_url` : base PostgreSQL du serveur, s'il en emploie une (voir
/// [`ServerConfig::database_url`](crate::ServerConfig::database_url)).
pub async fn set_gm_password(
    data_dir: &Path,
    database_url: Option<&str>,
    password: Option<&str>,
) -> Result<(), AdminError> {
    let hash = match password {
        Some(password) => {
            check_new_password("password", password).map_err(AdminError::Invalid)?;
            let password = password.to_owned();
            let hash = tokio::task::spawn_blocking(move || hash_password_blocking(&password))
                .await
                .map_err(|error| AdminError::Internal(error.to_string()))?
                .map_err(|error| match error {
                    AppError::Internal(detail) => AdminError::Internal(detail),
                    other => AdminError::Internal(other.to_string()),
                })?;
            Some(hash)
        }
        None => None,
    };

    let db = open(data_dir, database_url).await?;
    let result = async {
        let gm = db.ensure_gm_account().await?;
        db.set_password_hash(gm.id, hash.as_deref()).await?;
        db.delete_user_sessions(gm.id, None).await?;
        Ok(())
    }
    .await;
    db.close().await;
    result
}
