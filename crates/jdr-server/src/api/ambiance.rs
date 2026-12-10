//! Musique d'ambiance : le MJ choisit une piste de la banque, ou coupe la
//! musique. Les joueurs acceptés la reçoivent dans la vue de la campagne
//! (`PlayerCampaignView::ambiance`) ; chacun règle son volume sur son
//! appareil.
//!
//! Le choix n'est pas noté dans l'historique : il change souvent en cours de
//! partie et ne modifie rien de la campagne.

use axum::Router;
use axum::extract::{Path, State};
use axum::routing::get;
use jdr_core::{Ambiance, AmbianceTrack};
use jdr_shared::AmbianceChange;

use super::campaigns::owned_campaign;
use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::Gm;

pub fn routes() -> Router<AppState> {
    Router::new().route("/campaigns/{id}/ambiance", get(current).put(change))
}

async fn current(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<Option<Ambiance>>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    Ok(ApiJson(state.db.ambiance(id).await?))
}

async fn change(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(change): ApiJson<AmbianceChange>,
) -> ApiResult<ApiJson<Option<Ambiance>>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let track = change
        .track
        .as_deref()
        .map(AmbianceTrack::validate)
        .transpose()?;
    let ambiance = state
        .db
        .set_ambiance(id, track.map(|track| track.code))
        .await?;
    Ok(ApiJson(ambiance))
}
