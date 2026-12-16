//! Images : envoi à qui a le droit de les voir, illustration des campagnes.

use axum::Router;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::{get, put};
use jdr_core::{AssetId, Campaign, ChangeAction, Role};
use jdr_db::{NewChange, StoredImage};
use jdr_shared::Empty;

use super::campaigns::{CAMPAIGN_NOT_FOUND, owned_campaign};
use super::maps::player_sees_world_image;
use super::market::player_sees_stall_image;
use super::player::visible_view;
use super::society::player_sees_society_image;
use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::{Gm, identity};
use crate::error::AppError;
use crate::images::{ImageUpload, UPLOAD_BODY_LIMIT, image_response, is_cached};

const IMAGE_NOT_FOUND: &str = "Cette image n'existe pas, ou vous n'avez pas le droit de la voir.";

pub fn routes() -> Router<AppState> {
    Router::new().route("/assets/{id}", get(serve_image)).route(
        "/campaigns/{id}/illustration",
        put(set_illustration)
            .delete(remove_illustration)
            .layer(DefaultBodyLimit::max(UPLOAD_BODY_LIMIT)),
    )
}

/// Le MJ de la campagne voit toutes ses images ; un joueur, seulement celles
/// que lui montre sa vue de la campagne ou de son univers.
async fn can_see(state: &AppState, headers: &HeaderMap, image: &StoredImage) -> ApiResult<bool> {
    if let Some(gm) = identity(state, headers, Role::Gm).await?
        && state.db.is_campaign_gm(image.campaign_id, gm.id).await?
    {
        return Ok(true);
    }
    if let Some(player) = identity(state, headers, Role::Player).await? {
        if let Some(view) = visible_view(state, image.campaign_id, &player).await?
            && view.images().contains(&image.id)
        {
            return Ok(true);
        }
        // Emblèmes des factions et portraits des PNJ connus.
        if player_sees_society_image(state, image, &player).await? {
            return Ok(true);
        }
        // Objets des étals ouverts.
        if player_sees_stall_image(state, image, &player).await? {
            return Ok(true);
        }
        // Images de l'univers : lieux révélés, tuiles des cartes montrées.
        return player_sees_world_image(state, image, &player).await;
    }
    Ok(false)
}

/// Une image interdite est signalée comme introuvable : son existence même
/// n'a pas à être révélée.
async fn serve_image(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let id: AssetId = id
        .parse()
        .map_err(|_| AppError::NotFound(IMAGE_NOT_FOUND))?;
    let image = state
        .db
        .image(id)
        .await
        .map_err(|e| AppError::from_db(e, IMAGE_NOT_FOUND))?;
    if !can_see(&state, &headers, &image).await? {
        return Err(AppError::NotFound(IMAGE_NOT_FOUND));
    }
    if is_cached(&headers, &image) {
        return Ok(image_response(&image, None));
    }
    let data = state
        .db
        .image_data(&image)
        .await
        .map_err(|e| AppError::from_db(e, IMAGE_NOT_FOUND))?;
    Ok(image_response(&image, Some(data)))
}

async fn set_illustration(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ImageUpload(image): ImageUpload,
) -> ApiResult<ApiJson<Campaign>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let campaign = state
        .db
        .set_campaign_illustration(id, Some(&image))
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    tracing::info!(%id, bytes = image.info.byte_size, "illustration de campagne importée");
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::IllustrationChanged,
            &campaign.name,
        ))
        .await;
    Ok(ApiJson(campaign))
}

async fn remove_illustration(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<Campaign>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let had_one = state
        .db
        .campaign(id)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?
        .illustration
        .is_some();
    let campaign = state
        .db
        .set_campaign_illustration(id, None)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    if had_one {
        state
            .record(NewChange::in_campaign(
                id,
                &gm,
                ChangeAction::IllustrationRemoved,
                &campaign.name,
            ))
            .await;
    }
    Ok(ApiJson(campaign))
}
