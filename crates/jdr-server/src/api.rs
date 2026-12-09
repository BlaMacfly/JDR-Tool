//! API HTTP (`/api/...`).
//!
//! Phase 1 : il n'y a pas encore d'authentification. Le serveur n'écoute donc
//! que sur la machine locale et l'utilisateur local est le MJ. La séparation
//! MJ/joueur par jetons arrive en phase 2 ; les gestionnaires réservés au MJ sont
//! regroupés dans [`gm_routes`] pour que la garde s'y branche en un seul point.

use axum::extract::{FromRequest, Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use jdr_core::{AccessCode, Campaign, CampaignDraft, CampaignId, CampaignUpdate};
use jdr_shared::{CampaignPublicSummary, Health, JoinLookupRequest};
use serde::Serialize;

use crate::AppState;
use crate::error::AppError;

const CAMPAIGN_NOT_FOUND: &str = "Cette campagne n'existe pas ou a été supprimée.";

/// Extracteur JSON dont les refus suivent le format d'erreur de l'API.
#[derive(FromRequest)]
#[from_request(via(Json), rejection(AppError))]
struct ApiJson<T>(T);

impl<T: Serialize> IntoResponse for ApiJson<T> {
    fn into_response(self) -> Response {
        Json(self.0).into_response()
    }
}

type ApiResult<T> = Result<T, AppError>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/health", get(health))
        .merge(gm_routes())
        .merge(player_routes())
        .fallback(unknown_route)
}

/// Routes réservées au MJ.
fn gm_routes() -> Router<AppState> {
    Router::new()
        .route("/campaigns", get(list_campaigns).post(create_campaign))
        .route(
            "/campaigns/{id}",
            get(get_campaign)
                .put(update_campaign)
                .delete(delete_campaign),
        )
}

/// Routes accessibles aux joueurs.
fn player_routes() -> Router<AppState> {
    Router::new().route("/join/lookup", post(join_lookup))
}

async fn unknown_route() -> AppError {
    AppError::NotFound("Cette route de l'API n'existe pas.")
}

async fn health() -> ApiJson<Health> {
    ApiJson(Health {
        name: "JDR Tool".into(),
        version: env!("CARGO_PKG_VERSION").into(),
    })
}

fn parse_campaign_id(raw: &str) -> ApiResult<CampaignId> {
    // Un identifiant illisible ne peut désigner aucune campagne existante.
    raw.parse()
        .map_err(|_| AppError::NotFound(CAMPAIGN_NOT_FOUND))
}

async fn list_campaigns(State(state): State<AppState>) -> ApiResult<ApiJson<Vec<Campaign>>> {
    let campaigns = state.db.campaigns().await.map_err(AppError::Database)?;
    Ok(ApiJson(campaigns))
}

async fn create_campaign(
    State(state): State<AppState>,
    ApiJson(draft): ApiJson<CampaignDraft>,
) -> ApiResult<(StatusCode, ApiJson<Campaign>)> {
    let draft = draft.normalized()?;
    let campaign = state
        .db
        .create_campaign(&draft)
        .await
        .map_err(AppError::Database)?;
    tracing::info!(id = %campaign.id, name = %campaign.name, "campagne créée");
    Ok((StatusCode::CREATED, ApiJson(campaign)))
}

async fn get_campaign(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<Campaign>> {
    let id = parse_campaign_id(&id)?;
    let campaign = state
        .db
        .campaign(id)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    Ok(ApiJson(campaign))
}

async fn update_campaign(
    State(state): State<AppState>,
    Path(id): Path<String>,
    ApiJson(update): ApiJson<CampaignUpdate>,
) -> ApiResult<ApiJson<Campaign>> {
    let id = parse_campaign_id(&id)?;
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
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let id = parse_campaign_id(&id)?;
    state
        .db
        .delete_campaign(id)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    tracing::info!(%id, "campagne supprimée");
    Ok(StatusCode::NO_CONTENT)
}

/// Un joueur soumet un code d'accès ; on lui indique quelle campagne il désigne,
/// sans rien révéler d'autre que le résumé public.
async fn join_lookup(
    State(state): State<AppState>,
    ApiJson(request): ApiJson<JoinLookupRequest>,
) -> ApiResult<ApiJson<CampaignPublicSummary>> {
    const UNKNOWN_CODE: &str = "Aucune campagne ne correspond à ce code.";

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
