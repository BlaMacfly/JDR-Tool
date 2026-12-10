//! Univers : types de lieux et arbre des lieux. Le MJ voit et modifie tout ;
//! un joueur ne voit que les lieux révélés, et de leur fiche les rubriques que
//! le MJ lui montre.

use std::collections::HashSet;

use axum::Router;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use jdr_core::world::{LOCATIONS_MAX, check_location_refs, check_parent, player_locations};
use jdr_core::{
    AssetId, CampaignId, ChangeAction, LocationDraft, LocationId, LocationMove, LocationTypesDraft,
    MapId,
};
use jdr_db::{DbError, NewChange};
use jdr_shared::{Empty, PlayerWorldView, WorldView};

use super::campaigns::{CAMPAIGN_NOT_FOUND, owned_campaign};
use super::player::approved_campaign;
use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::{Gm, Player};
use crate::error::AppError;
use crate::images::{ImageUpload, UPLOAD_BODY_LIMIT};

pub(crate) const LOCATION_NOT_FOUND: &str = "Ce lieu n'existe pas ou a été supprimé.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/campaigns/{id}/world", get(get_world))
        .route("/campaigns/{id}/location-types", put(set_location_types))
        .route("/campaigns/{id}/locations", post(create_location))
        .route(
            "/campaigns/{id}/locations/{location}",
            put(update_location).delete(delete_location),
        )
        .route(
            "/campaigns/{id}/locations/{location}/place",
            put(move_location),
        )
        .route(
            "/campaigns/{id}/locations/{location}/image",
            put(set_location_image)
                .delete(remove_location_image)
                .layer(DefaultBodyLimit::max(UPLOAD_BODY_LIMIT)),
        )
        .route("/player/campaigns/{id}/world", get(get_player_world))
}

pub(crate) async fn world_view(state: &AppState, campaign: CampaignId) -> ApiResult<WorldView> {
    Ok(WorldView {
        types: state.db.location_types(campaign).await?,
        locations: state.db.locations(campaign).await?,
        maps: state.db.maps(campaign).await?,
    })
}

pub(crate) fn location_id(raw: &str) -> ApiResult<LocationId> {
    raw.parse()
        .map_err(|_| AppError::NotFound(LOCATION_NOT_FOUND))
}

/// Saisie validée, dont le type et les voisins sont de la campagne.
async fn checked_draft(
    state: &AppState,
    campaign: CampaignId,
    own: Option<LocationId>,
    draft: LocationDraft,
) -> ApiResult<LocationDraft> {
    let draft = draft.normalized(own)?;
    let types = state.db.location_types(campaign).await?;
    let ids = state.db.location_ids(campaign).await?;
    check_location_refs(&draft, &types, &ids)?;
    Ok(draft)
}

async fn get_world(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<WorldView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    Ok(ApiJson(world_view(&state, id).await?))
}

async fn set_location_types(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(draft): ApiJson<LocationTypesDraft>,
) -> ApiResult<ApiJson<WorldView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let draft = draft.normalized()?;
    state
        .db
        .set_location_types(id, &draft)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    let campaign = state.db.campaign(id).await?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::LocationTypesChanged,
            &campaign.name,
        ))
        .await;
    Ok(ApiJson(world_view(&state, id).await?))
}

async fn create_location(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(draft): ApiJson<LocationDraft>,
) -> ApiResult<(StatusCode, ApiJson<WorldView>)> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let draft = checked_draft(&state, id, None, draft).await?;
    let tree = state.db.location_tree(id).await?;
    check_parent(&tree, None, draft.parent)?;
    let created = state
        .db
        .create_location(id, &draft)
        .await
        .map_err(|e| match e {
            DbError::Conflict => AppError::Conflict(format!(
                "Une campagne compte {LOCATIONS_MAX} lieux au plus."
            )),
            other => AppError::from_db(other, CAMPAIGN_NOT_FOUND),
        })?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::LocationCreated,
            &created.name,
        ))
        .await;
    Ok((StatusCode::CREATED, ApiJson(world_view(&state, id).await?)))
}

/// Modifie la fiche ; `parent` est ignoré (voir `move_location`).
async fn update_location(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, location)): Path<(String, String)>,
    ApiJson(draft): ApiJson<LocationDraft>,
) -> ApiResult<ApiJson<WorldView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let location = location_id(&location)?;
    let draft = checked_draft(&state, id, Some(location), draft).await?;
    let updated = state
        .db
        .update_location(id, location, &draft)
        .await
        .map_err(|e| AppError::from_db(e, LOCATION_NOT_FOUND))?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::LocationUpdated,
            &updated.name,
        ))
        .await;
    Ok(ApiJson(world_view(&state, id).await?))
}

async fn move_location(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, location)): Path<(String, String)>,
    ApiJson(place): ApiJson<LocationMove>,
) -> ApiResult<ApiJson<WorldView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let location = location_id(&location)?;
    let tree = state.db.location_tree(id).await?;
    if !tree.contains_key(&location) {
        return Err(AppError::NotFound(LOCATION_NOT_FOUND));
    }
    check_parent(&tree, Some(location), place.parent)?;
    let moved = state
        .db
        .move_location(id, location, place)
        .await
        .map_err(|e| AppError::from_db(e, LOCATION_NOT_FOUND))?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::LocationMoved,
            &moved.name,
        ))
        .await;
    Ok(ApiJson(world_view(&state, id).await?))
}

/// Supprime le lieu, ses sous-lieux et les cartes qui leur sont rattachées.
async fn delete_location(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, location)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<WorldView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let location = location_id(&location)?;
    let (name, count) = state
        .db
        .delete_location(id, location)
        .await
        .map_err(|e| AppError::from_db(e, LOCATION_NOT_FOUND))?;
    let subject = match count {
        0 | 1 => name,
        n => format!("{name} et {} sous-lieux", n - 1),
    };
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::LocationDeleted,
            &subject,
        ))
        .await;
    Ok(ApiJson(world_view(&state, id).await?))
}

async fn set_location_image(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, location)): Path<(String, String)>,
    ImageUpload(image): ImageUpload,
) -> ApiResult<ApiJson<WorldView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let location = location_id(&location)?;
    let updated = state
        .db
        .set_location_image(id, location, Some(&image))
        .await
        .map_err(|e| AppError::from_db(e, LOCATION_NOT_FOUND))?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::LocationUpdated,
            &updated.name,
        ))
        .await;
    Ok(ApiJson(world_view(&state, id).await?))
}

async fn remove_location_image(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, location)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<WorldView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let location = location_id(&location)?;
    let before = state
        .db
        .location(id, location)
        .await
        .map_err(|e| AppError::from_db(e, LOCATION_NOT_FOUND))?;
    let updated = state
        .db
        .set_location_image(id, location, None)
        .await
        .map_err(|e| AppError::from_db(e, LOCATION_NOT_FOUND))?;
    if before.image.is_some() {
        state
            .record(NewChange::in_campaign(
                id,
                &gm,
                ChangeAction::LocationUpdated,
                &updated.name,
            ))
            .await;
    }
    Ok(ApiJson(world_view(&state, id).await?))
}

/// Ce qu'un joueur voit de l'univers : les lieux révélés (rattachés au plus
/// proche ancêtre révélé), les cartes montrées.
pub(crate) async fn player_world(
    state: &AppState,
    campaign: CampaignId,
) -> ApiResult<PlayerWorldView> {
    let locations = player_locations(&state.db.locations(campaign).await?);
    let known: HashSet<LocationId> = locations.iter().map(|l| l.id).collect();
    let maps = state
        .db
        .maps(campaign)
        .await?
        .into_iter()
        .filter(|map| map.shown_to_players)
        .map(|mut map| {
            map.location = map.location.filter(|l| known.contains(l));
            map
        })
        .collect();
    Ok(PlayerWorldView {
        types: state.db.location_types(campaign).await?,
        locations,
        maps,
    })
}

/// Les images de lieux qu'un joueur peut voir.
pub(crate) fn player_location_images(world: &PlayerWorldView) -> HashSet<AssetId> {
    world.locations.iter().filter_map(|l| l.image).collect()
}

/// Les cartes montrées aux joueurs.
pub(crate) fn shown_maps(world: &PlayerWorldView) -> HashSet<MapId> {
    world.maps.iter().map(|m| m.id).collect()
}

async fn get_player_world(
    State(state): State<AppState>,
    Player(player): Player,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<PlayerWorldView>> {
    let campaign = approved_campaign(&state, &player, &id).await?;
    Ok(ApiJson(player_world(&state, campaign.id).await?))
}
