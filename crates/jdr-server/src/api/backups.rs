//! Sauvegardes de la base, gérées par le maître du jeu.

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE};
use axum::response::Response;
use axum::routing::{delete, get, post};
use jdr_core::ChangeAction;
use jdr_db::{BackupProblem, NewChange};
use jdr_shared::{BackupInfo, BackupKind, BackupOverview, Empty};
use tokio_util::io::ReaderStream;

use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::Gm;
use crate::backups::{AUTOMATIC_EVERY, AUTOMATIC_KEPT, BackupError};
use crate::error::AppError;

const BACKUP_NOT_FOUND: &str = "Cette sauvegarde n'existe pas (ou plus).";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/backups", get(overview).post(create))
        .route("/backups/{name}", delete(remove))
        .route("/backups/{name}/restore", post(restore))
        .route("/backups/{name}/file", get(download))
}

fn backup_error(error: BackupError) -> AppError {
    match error {
        BackupError::NotFound => AppError::NotFound(BACKUP_NOT_FOUND),
        BackupError::Unsuitable(problem) => AppError::Conflict(
            match problem {
                BackupProblem::Unreadable => "Ce fichier n'est pas une base de données lisible.",
                BackupProblem::NotJdrTool => "Ce fichier n'est pas une sauvegarde de JDR Tool.",
                BackupProblem::Damaged => {
                    "Cette sauvegarde est endommagée : elle ne peut pas être restaurée."
                }
                BackupProblem::TooRecent => {
                    "Cette sauvegarde vient d'une version plus récente de JDR Tool : mettez \
                     l'application à jour pour la restaurer."
                }
            }
            .into(),
        ),
        BackupError::Database(error) => AppError::Database(error),
        BackupError::Io(error) => AppError::Internal(format!("sauvegardes : {error}")),
    }
}

async fn overview(State(state): State<AppState>, Gm(_): Gm) -> ApiResult<ApiJson<BackupOverview>> {
    let backups = state
        .backups
        .list()
        .await
        .map_err(|error| backup_error(error.into()))?;
    Ok(ApiJson(BackupOverview {
        backups,
        folder: state.backups.dir().display().to_string(),
        automatic_every_hours: u32::try_from(AUTOMATIC_EVERY.as_secs() / 3600).unwrap_or(0),
        automatic_kept: u32::try_from(AUTOMATIC_KEPT).unwrap_or(u32::MAX),
    }))
}

async fn create(
    State(state): State<AppState>,
    Gm(gm): Gm,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<(StatusCode, ApiJson<BackupInfo>)> {
    let backup = state
        .backups
        .create(&state.db, BackupKind::Manual)
        .await
        .map_err(backup_error)?;
    tracing::info!(name = %backup.name, "sauvegarde manuelle créée");
    state
        .record(
            NewChange::on_server(Some(&gm), ChangeAction::BackupCreated, &backup.name)
                .with_detail(backup.kind.label()),
        )
        .await;
    Ok((StatusCode::CREATED, ApiJson(backup)))
}

async fn remove(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(name): Path<String>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<StatusCode> {
    let backup = state.backups.delete(&name).await.map_err(backup_error)?;
    tracing::info!(name = %backup.name, "sauvegarde supprimée");
    state
        .record(
            NewChange::on_server(Some(&gm), ChangeAction::BackupDeleted, &backup.name)
                .with_detail(backup.kind.label()),
        )
        .await;
    Ok(StatusCode::NO_CONTENT)
}

/// Restaure une sauvegarde ; renvoie celle de l'état d'avant, qui permet de
/// revenir en arrière.
async fn restore(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(name): Path<String>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<BackupInfo>> {
    let safety = state
        .backups
        .restore(&state.db, &name)
        .await
        .map_err(backup_error)?;
    tracing::warn!(%name, safety = %safety.name, "sauvegarde restaurée");
    let detail = format!("état précédent gardé dans {}", safety.name);
    state
        .record(
            NewChange::on_server(Some(&gm), ChangeAction::BackupRestored, &name)
                .with_detail(&detail),
        )
        .await;
    Ok(ApiJson(safety))
}

/// Télécharge le fichier d'une sauvegarde (pour le garder ailleurs, ou le
/// déposer dans le dossier des sauvegardes d'une autre installation).
async fn download(
    State(state): State<AppState>,
    Gm(_): Gm,
    Path(name): Path<String>,
) -> ApiResult<Response> {
    let path = state.backups.path_of(&name).await.map_err(backup_error)?;
    let file = tokio::fs::File::open(&path)
        .await
        .map_err(|error| backup_error(error.into()))?;
    let length = file
        .metadata()
        .await
        .map_err(|error| backup_error(error.into()))?
        .len();
    // Le nom a été vérifié (lettres, chiffres, tirets et points) : il peut
    // figurer tel quel dans l'en-tête.
    Response::builder()
        .header(CONTENT_TYPE, "application/vnd.sqlite3")
        .header(CONTENT_LENGTH, length)
        .header(
            CONTENT_DISPOSITION,
            format!("attachment; filename=\"{name}\""),
        )
        .header(CACHE_CONTROL, "no-store")
        .body(Body::from_stream(ReaderStream::new(file)))
        .map_err(|error| AppError::Internal(error.to_string()))
}
