//! Accès d'un joueur à une campagne par son code.

use axum::Router;
use axum::extract::State;
use axum::routing::post;
use jdr_core::AccessCode;
use jdr_shared::{CampaignPublicSummary, JoinLookupRequest};

use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::error::AppError;

const UNKNOWN_CODE: &str = "Aucune campagne ne correspond à ce code.";

pub fn routes() -> Router<AppState> {
    Router::new().route("/join/lookup", post(join_lookup))
}

/// Un joueur soumet un code d'accès ; on lui indique quelle campagne il désigne,
/// sans rien révéler d'autre que le résumé public.
async fn join_lookup(
    State(state): State<AppState>,
    ApiJson(request): ApiJson<JoinLookupRequest>,
) -> ApiResult<ApiJson<CampaignPublicSummary>> {
    let code = AccessCode::parse(&request.code).map_err(|e| AppError::BadRequest(e.to_string()))?;
    let campaign = state
        .db
        .campaign_by_access_code(&code)
        .await
        .map_err(|e| AppError::from_db(e, UNKNOWN_CODE))?;

    Ok(ApiJson(CampaignPublicSummary {
        name: campaign.name,
        universe: campaign.universe,
        status: campaign.status,
    }))
}
