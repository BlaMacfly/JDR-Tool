//! Erreurs de l'API et leur traduction en réponses HTTP.

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use jdr_core::ValidationErrors;
use jdr_db::DbError;
use jdr_shared::{ApiError, ErrorCode};

/// Erreur renvoyée par un gestionnaire de requête.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{0}")]
    BadRequest(String),
    #[error("{0}")]
    Validation(#[from] ValidationErrors),
    #[error("{0}")]
    NotFound(&'static str),
    #[error("{0}")]
    Forbidden(&'static str),
    #[error(transparent)]
    Database(DbError),
}

impl AppError {
    /// Traduit une erreur de base en précisant quelle ressource était visée.
    pub fn from_db(error: DbError, missing: &'static str) -> Self {
        match error {
            DbError::NotFound => Self::NotFound(missing),
            other => Self::Database(other),
        }
    }
}

impl From<JsonRejection> for AppError {
    fn from(rejection: JsonRejection) -> Self {
        Self::BadRequest(format!("Requête illisible : {}", rejection.body_text()))
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, body) = match self {
            Self::BadRequest(message) => (
                StatusCode::BAD_REQUEST,
                ApiError {
                    code: ErrorCode::BadRequest,
                    message,
                    fields: vec![],
                },
            ),
            Self::Validation(errors) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                ApiError {
                    code: ErrorCode::Validation,
                    message: "Certaines informations saisies sont invalides.".into(),
                    fields: errors.fields,
                },
            ),
            Self::NotFound(message) => (
                StatusCode::NOT_FOUND,
                ApiError {
                    code: ErrorCode::NotFound,
                    message: message.into(),
                    fields: vec![],
                },
            ),
            Self::Forbidden(message) => (
                StatusCode::FORBIDDEN,
                ApiError {
                    code: ErrorCode::Forbidden,
                    message: message.into(),
                    fields: vec![],
                },
            ),
            Self::Database(error) => {
                // Le détail reste dans les journaux : il n'a pas à être montré
                // aux clients.
                tracing::error!(%error, "erreur de base de données");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    ApiError {
                        code: ErrorCode::Internal,
                        message: "Erreur interne du serveur. Consultez ses journaux.".into(),
                        fields: vec![],
                    },
                )
            }
        };

        (status, Json(body)).into_response()
    }
}
