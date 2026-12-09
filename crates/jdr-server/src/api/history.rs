//! Historique des modifications, consulté par le maître du jeu.

use axum::Router;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::routing::get;
use jdr_core::ChangeEntry;
use jdr_shared::{HISTORY_PAGE_SIZE, HistoryPage, HistoryQuery};

use super::campaigns::owned_campaign;
use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::Gm;
use crate::error::AppError;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/campaigns/{id}/history", get(campaign_history))
        .route("/history", get(server_history))
}

fn page_query(query: Result<Query<HistoryQuery>, QueryRejection>) -> ApiResult<HistoryQuery> {
    query
        .map(|Query(query)| query)
        .map_err(|rejection| AppError::BadRequest(format!("Requête illisible : {rejection}")))
}

/// Une page : on lit une entrée de plus pour savoir s'il en reste.
fn page(mut entries: Vec<ChangeEntry>) -> HistoryPage {
    let size = HISTORY_PAGE_SIZE as usize;
    let more = entries.len() > size;
    entries.truncate(size);
    HistoryPage { entries, more }
}

async fn campaign_history(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    query: Result<Query<HistoryQuery>, QueryRejection>,
) -> ApiResult<ApiJson<HistoryPage>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let query = page_query(query)?;
    let entries = state
        .db
        .campaign_history(id, query.before, HISTORY_PAGE_SIZE + 1)
        .await?;
    Ok(ApiJson(page(entries)))
}

/// Événements du serveur : sauvegardes, suppressions de campagnes.
async fn server_history(
    State(state): State<AppState>,
    Gm(_): Gm,
    query: Result<Query<HistoryQuery>, QueryRejection>,
) -> ApiResult<ApiJson<HistoryPage>> {
    let query = page_query(query)?;
    let entries = state
        .db
        .server_history(query.before, HISTORY_PAGE_SIZE + 1)
        .await?;
    Ok(ApiJson(page(entries)))
}
