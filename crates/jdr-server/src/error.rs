//! Erreurs de l'API et leur traduction en réponses HTTP.

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use jdr_core::{FieldError, ValidationErrors};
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
    Unauthorized(&'static str),
    #[error("{0}")]
    Forbidden(&'static str),
    #[error("{0}")]
    Conflict(String),
    #[error("{0}")]
    TooManyRequests(String),
    #[error(transparent)]
    Database(DbError),
    /// Échec inattendu côté serveur ; le détail ne va qu'aux journaux.
    #[error("{0}")]
    Internal(String),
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

impl AppError {
    /// Une ressource absente de la base devient « introuvable », avec ce
    /// message.
    pub fn or_missing(self, missing: &'static str) -> Self {
        match self {
            Self::Database(DbError::NotFound) => Self::NotFound(missing),
            other => other,
        }
    }
}

impl From<DbError> for AppError {
    fn from(error: DbError) -> Self {
        Self::Database(error)
    }
}

/// Erreur de validation portant sur un seul champ.
pub fn field_error(field: &str, message: &str) -> AppError {
    AppError::Validation(ValidationErrors {
        fields: vec![FieldError {
            field: field.to_owned(),
            message: message.to_owned(),
        }],
    })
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
            Self::Unauthorized(message) => simple(
                StatusCode::UNAUTHORIZED,
                ErrorCode::Unauthorized,
                message.into(),
            ),
            Self::Forbidden(message) => {
                simple(StatusCode::FORBIDDEN, ErrorCode::Forbidden, message.into())
            }
            Self::Conflict(message) => simple(StatusCode::CONFLICT, ErrorCode::Conflict, message),
            Self::TooManyRequests(message) => simple(
                StatusCode::TOO_MANY_REQUESTS,
                ErrorCode::TooManyRequests,
                message,
            ),
            Self::Database(error) => {
                // Le détail reste dans les journaux : il n'a pas à être montré
                // aux clients.
                tracing::error!(%error, "erreur de base de données");
                internal()
            }
            Self::Internal(detail) => {
                tracing::error!(%detail, "erreur interne");
                internal()
            }
        };

        (status, Json(body)).into_response()
    }
}

fn simple(status: StatusCode, code: ErrorCode, message: String) -> (StatusCode, ApiError) {
    (
        status,
        ApiError {
            code,
            message,
            fields: vec![],
        },
    )
}

fn internal() -> (StatusCode, ApiError) {
    simple(
        StatusCode::INTERNAL_SERVER_ERROR,
        ErrorCode::Internal,
        "Erreur interne du serveur. Consultez ses journaux.".into(),
    )
}
