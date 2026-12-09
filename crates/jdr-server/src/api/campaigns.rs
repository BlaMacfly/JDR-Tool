//! Campagnes, côté maître du jeu.

use std::collections::HashMap;

use axum::Router;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;
use jdr_core::{Campaign, CampaignDraft, CampaignId, CampaignUpdate, User};
use jdr_shared::GmCampaignSummary;

use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::Gm;
use crate::error::AppError;

pub(crate) const CAMPAIGN_NOT_FOUND: &str = "Cette campagne n'existe pas ou a été supprimée.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/campaigns", get(list_campaigns).post(create_campaign))
        .route(
            "/campaigns/{id}",
            get(get_campaign)
                .put(update_campaign)
                .delete(delete_campaign),
        )
}

/// Vérifie que `gm` est bien le maître du jeu de la campagne désignée.
///
/// Une campagne d'un autre MJ est signalée comme introuvable : son existence
/// même n'a pas à être révélée.
pub(crate) async fn owned_campaign(
    state: &AppState,
    gm: &User,
    raw_id: &str,
) -> ApiResult<CampaignId> {
    // Un identifiant illisible ne peut désigner aucune campagne existante.
    let id: CampaignId = raw_id
        .parse()
        .map_err(|_| AppError::NotFound(CAMPAIGN_NOT_FOUND))?;
    if !state.db.is_campaign_gm(id, gm.id).await? {
        return Err(AppError::NotFound(CAMPAIGN_NOT_FOUND));
    }
    Ok(id)
}

async fn list_campaigns(
    State(state): State<AppState>,
    Gm(gm): Gm,
) -> ApiResult<ApiJson<Vec<GmCampaignSummary>>> {
    let counts: HashMap<_, _> = state
        .db
        .player_counts_of_gm(gm.id)
        .await?
        .into_iter()
        .collect();
    let campaigns = state.db.campaigns_of_gm(gm.id).await?;
    Ok(ApiJson(
        campaigns
            .into_iter()
            .map(|campaign| GmCampaignSummary {
                players: counts.get(&campaign.id).copied().unwrap_or_default(),
                campaign,
            })
            .collect(),
    ))
}

async fn create_campaign(
    State(state): State<AppState>,
    Gm(gm): Gm,
    ApiJson(draft): ApiJson<CampaignDraft>,
) -> ApiResult<(StatusCode, ApiJson<Campaign>)> {
    let draft = draft.normalized()?;
    let campaign = state.db.create_campaign(&draft, gm.id).await?;
    tracing::info!(id = %campaign.id, name = %campaign.name, "campagne créée");
    Ok((StatusCode::CREATED, ApiJson(campaign)))
}

async fn get_campaign(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<Campaign>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let campaign = state
        .db
        .campaign(id)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    Ok(ApiJson(campaign))
}

async fn update_campaign(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(update): ApiJson<CampaignUpdate>,
) -> ApiResult<ApiJson<Campaign>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let update = update.normalized()?;
    let campaign = state
        .db
        .update_campaign(id, &update)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    Ok(ApiJson(campaign))
}

async fn delete_campaign(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let id = owned_campaign(&state, &gm, &id).await?;
    state
        .db
        .delete_campaign(id)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    tracing::info!(%id, "campagne supprimée");
    Ok(StatusCode::NO_CONTENT)
}
