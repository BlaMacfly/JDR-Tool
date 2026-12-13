//! Cartes : création, fond envoyé tuile par tuile, calques, éléments et
//! brouillard de guerre côté MJ ; carte filtrée côté joueur.
//!
//! Un joueur ne reçoit d'une carte montrée que les calques qu'on lui montre,
//! les éléments non secrets qui touchent une partie révélée, et les tuiles du
//! fond qui en touchent une : ce qui reste sous le brouillard ne quitte pas le
//! serveur (à une tuile ou un élément près, en bordure).

use std::collections::HashSet;

use axum::Router;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use jdr_core::maps::{
    ELEMENTS_MAX, MAP_SIDE_MAX, MAP_SIDE_MIN, MAPS_MAX, check_element_refs, tile_bounds,
    tile_count, tile_pixels,
};
use jdr_core::{
    BackgroundState, CampaignId, ChangeAction, ElementContext, ElementDraft, FogAudience,
    FogChange, FogGrid, GameMap, LayerKind, LayersDraft, MapDraft, MapElement, MapElementId,
    MapFog, MapId, MembershipStatus, User,
};
use jdr_db::{DbError, NewChange, StoredImage};
use jdr_shared::{
    BackgroundStart, Empty, MapView, PlayerFogView, PlayerMapView, PlayerName, WorldView,
};

use super::campaigns::{CAMPAIGN_NOT_FOUND, owned_campaign};
use super::player::approved_campaign;
use super::world::{player_location_images, player_world, shown_maps, world_view};
use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::{Gm, Player};
use crate::error::{AppError, field_error};
use crate::images::{ImageUpload, UPLOAD_BODY_LIMIT};

const MAP_NOT_FOUND: &str = "Cette carte n'existe pas ou a été supprimée.";
const ELEMENT_NOT_FOUND: &str = "Cet élément n'existe plus sur la carte : rechargez-la.";
const TILE_NOT_FOUND: &str = "Cette tuile n'existe pas pour les dimensions de la carte.";
const NO_UPLOAD: &str =
    "Aucun envoi de fond n'est en cours pour cette carte : recommencez l'import de l'image.";
const ELEMENTS_OUTSIDE: &str = "Des éléments sortent de ces dimensions : déplacez-les ou \
                                supprimez-les d'abord.";
const LOCKED: &str = "Ce calque est verrouillé : déverrouillez-le pour le modifier.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/campaigns/{id}/maps", post(create_map))
        .route(
            "/campaigns/{id}/maps/{map}",
            get(get_map).put(update_map).delete(delete_map),
        )
        .route(
            "/campaigns/{id}/maps/{map}/background",
            post(begin_background).delete(remove_background),
        )
        .route(
            "/campaigns/{id}/maps/{map}/background/finish",
            post(finish_background),
        )
        .route(
            "/campaigns/{id}/maps/{map}/tiles/{level}/{x}/{y}",
            put(put_tile).layer(DefaultBodyLimit::max(UPLOAD_BODY_LIMIT)),
        )
        .route("/campaigns/{id}/maps/{map}/layers", put(set_layers))
        .route("/campaigns/{id}/maps/{map}/elements", post(create_element))
        .route(
            "/campaigns/{id}/maps/{map}/elements/{element}",
            put(update_element).delete(delete_element),
        )
        .route("/campaigns/{id}/maps/{map}/fog", post(change_fog))
        .route("/player/campaigns/{id}/maps/{map}", get(get_player_map))
}

fn map_id(raw: &str) -> ApiResult<MapId> {
    raw.parse().map_err(|_| AppError::NotFound(MAP_NOT_FOUND))
}

fn element_id(raw: &str) -> ApiResult<MapElementId> {
    raw.parse()
        .map_err(|_| AppError::NotFound(ELEMENT_NOT_FOUND))
}

/// Carte de la campagne du MJ désignée dans l'adresse.
async fn owned_map(
    state: &AppState,
    gm: &User,
    raw_campaign: &str,
    raw_map: &str,
) -> ApiResult<(CampaignId, GameMap)> {
    let campaign = owned_campaign(state, gm, raw_campaign).await?;
    let map = state
        .db
        .map(campaign, map_id(raw_map)?)
        .await
        .map_err(|e| AppError::from_db(e, MAP_NOT_FOUND))?;
    Ok((campaign, map))
}

async fn players(state: &AppState, campaign: CampaignId) -> ApiResult<Vec<PlayerName>> {
    Ok(state
        .db
        .approved_players(campaign)
        .await?
        .into_iter()
        .map(|(id, name)| PlayerName { id, name })
        .collect())
}

async fn map_view(state: &AppState, campaign: CampaignId, map: GameMap) -> ApiResult<MapView> {
    Ok(MapView {
        layers: state.db.map_layers(map.id).await?,
        elements: state.db.map_elements(map.id).await?,
        tiles: state.db.map_tiles(map.id).await?,
        fog: state.db.map_fog(&map).await?,
        players: players(state, campaign).await?,
        map,
    })
}

/// Saisie validée, dont le lieu est de la campagne.
async fn checked_map(
    state: &AppState,
    campaign: CampaignId,
    draft: MapDraft,
) -> ApiResult<MapDraft> {
    let draft = draft.normalized()?;
    if let Some(location) = draft.location
        && !state.db.location_ids(campaign).await?.contains(&location)
    {
        return Err(field_error(
            "location",
            "Ce lieu n'existe plus : choisissez-en un autre.",
        ));
    }
    Ok(draft)
}

async fn create_map(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(draft): ApiJson<MapDraft>,
) -> ApiResult<(StatusCode, ApiJson<MapView>)> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let draft = checked_map(&state, id, draft).await?;
    let map = state.db.create_map(id, &draft).await.map_err(|e| match e {
        DbError::Conflict => {
            AppError::Conflict(format!("Une campagne compte {MAPS_MAX} cartes au plus."))
        }
        other => AppError::from_db(other, CAMPAIGN_NOT_FOUND),
    })?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::MapCreated,
            &map.name,
        ))
        .await;
    Ok((
        StatusCode::CREATED,
        ApiJson(map_view(&state, id, map).await?),
    ))
}

async fn get_map(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, map)): Path<(String, String)>,
) -> ApiResult<ApiJson<MapView>> {
    let (id, map) = owned_map(&state, &gm, &id, &map).await?;
    Ok(ApiJson(map_view(&state, id, map).await?))
}

async fn update_map(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, map)): Path<(String, String)>,
    ApiJson(draft): ApiJson<MapDraft>,
) -> ApiResult<ApiJson<MapView>> {
    let (id, map) = owned_map(&state, &gm, &id, &map).await?;
    let draft = checked_map(&state, id, draft).await?;
    let resized = (draft.width, draft.height) != (map.width, map.height);
    if resized && map.background != BackgroundState::None {
        return Err(AppError::Conflict(
            "Cette carte a un fond : ses dimensions sont celles de l'image. Retirez le fond \
             pour les changer."
                .into(),
        ));
    }
    let updated = state
        .db
        .update_map(id, map.id, &draft)
        .await
        .map_err(|e| match e {
            DbError::Conflict => AppError::Conflict(ELEMENTS_OUTSIDE.into()),
            other => AppError::from_db(other, MAP_NOT_FOUND),
        })?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::MapUpdated,
            &updated.name,
        ))
        .await;
    Ok(ApiJson(map_view(&state, id, updated).await?))
}

async fn delete_map(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, map)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<WorldView>> {
    let (id, map) = owned_map(&state, &gm, &id, &map).await?;
    let deleted = state
        .db
        .delete_map(id, map.id)
        .await
        .map_err(|e| AppError::from_db(e, MAP_NOT_FOUND))?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::MapDeleted,
            &deleted.name,
        ))
        .await;
    Ok(ApiJson(world_view(&state, id).await?))
}

/// Commence l'envoi d'un fond : l'ancien est effacé, la carte prend les
/// dimensions de la nouvelle image (le brouillard repart à zéro si elles
/// changent).
async fn begin_background(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, map)): Path<(String, String)>,
    ApiJson(size): ApiJson<BackgroundStart>,
) -> ApiResult<ApiJson<MapView>> {
    let (id, map) = owned_map(&state, &gm, &id, &map).await?;
    let mut errors = Vec::new();
    for (field, side) in [("width", size.width), ("height", size.height)] {
        if !(MAP_SIDE_MIN..=MAP_SIDE_MAX).contains(&side) {
            errors.push(jdr_core::FieldError {
                field: field.into(),
                message: format!(
                    "Une carte mesure de {MAP_SIDE_MIN} à {MAP_SIDE_MAX} pixels de côté."
                ),
            });
        }
    }
    if !errors.is_empty() {
        return Err(AppError::Validation(jdr_core::ValidationErrors {
            fields: errors,
        }));
    }
    let started = state
        .db
        .begin_map_background(id, map.id, size.width, size.height)
        .await
        .map_err(|e| match e {
            DbError::Conflict => AppError::Conflict(ELEMENTS_OUTSIDE.into()),
            other => AppError::from_db(other, MAP_NOT_FOUND),
        })?;
    Ok(ApiJson(map_view(&state, id, started).await?))
}

async fn put_tile(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, map, level, x, y)): Path<(String, String, String, String, String)>,
    ImageUpload(image): ImageUpload,
) -> ApiResult<StatusCode> {
    let (id, map) = owned_map(&state, &gm, &id, &map).await?;
    let (level, x, y) = match (level.parse::<u8>(), x.parse::<u32>(), y.parse::<u32>()) {
        (Ok(level), Ok(x), Ok(y)) => (level, x, y),
        _ => return Err(AppError::NotFound(TILE_NOT_FOUND)),
    };
    if map.background != BackgroundState::Uploading {
        return Err(AppError::Conflict(NO_UPLOAD.into()));
    }
    let Some((w, h)) = tile_pixels(map.width, map.height, level, x, y) else {
        return Err(AppError::NotFound(TILE_NOT_FOUND));
    };
    if (image.info.width, image.info.height) != (w, h) {
        return Err(field_error(
            "image",
            &format!("Cette tuile doit mesurer {w} × {h} pixels."),
        ));
    }
    state
        .db
        .put_map_tile(id, map.id, (level, x, y), &image)
        .await
        .map_err(|e| match e {
            DbError::Conflict => AppError::Conflict(NO_UPLOAD.into()),
            other => AppError::from_db(other, MAP_NOT_FOUND),
        })?;
    Ok(StatusCode::NO_CONTENT)
}

async fn finish_background(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, map)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<MapView>> {
    let (id, map) = owned_map(&state, &gm, &id, &map).await?;
    if map.background != BackgroundState::Uploading {
        return Err(AppError::Conflict(NO_UPLOAD.into()));
    }
    let ready = state
        .db
        .finish_map_background(id, map.id, tile_count(map.width, map.height))
        .await
        .map_err(|e| match e {
            DbError::Conflict => AppError::Conflict(
                "Des tuiles du fond manquent : recommencez l'import de l'image.".into(),
            ),
            other => AppError::from_db(other, MAP_NOT_FOUND),
        })?;
    tracing::info!(%id, map = %map.id, width = map.width, height = map.height, "fond de carte importé");
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::MapBackgroundChanged,
            &ready.name,
        ))
        .await;
    Ok(ApiJson(map_view(&state, id, ready).await?))
}

async fn remove_background(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, map)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<MapView>> {
    let (id, map) = owned_map(&state, &gm, &id, &map).await?;
    let blank = state
        .db
        .remove_map_background(id, map.id)
        .await
        .map_err(|e| AppError::from_db(e, MAP_NOT_FOUND))?;
    if map.background == BackgroundState::Ready {
        state
            .record(NewChange::in_campaign(
                id,
                &gm,
                ChangeAction::MapBackgroundChanged,
                &blank.name,
            ))
            .await;
    }
    Ok(ApiJson(map_view(&state, id, blank).await?))
}

async fn set_layers(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, map)): Path<(String, String)>,
    ApiJson(draft): ApiJson<LayersDraft>,
) -> ApiResult<ApiJson<MapView>> {
    let (id, map) = owned_map(&state, &gm, &id, &map).await?;
    let draft = draft.normalized()?;
    state
        .db
        .set_map_layers(id, map.id, &draft)
        .await
        .map_err(|e| match e {
            DbError::Conflict => AppError::Conflict(
                "Un calque qui porte des éléments ne peut pas devenir le brouillard de guerre."
                    .into(),
            ),
            other => AppError::from_db(other, MAP_NOT_FOUND),
        })?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::MapLayersChanged,
            &map.name,
        ))
        .await;
    Ok(ApiJson(map_view(&state, id, map).await?))
}

/// Saisie validée, dont les liens sont valables (voir
/// [`check_element_refs`]).
async fn checked_element(
    state: &AppState,
    campaign: CampaignId,
    map: &GameMap,
    draft: ElementDraft,
) -> ApiResult<ElementDraft> {
    let draft = draft.normalized(map.width, map.height)?;
    let layers = state.db.map_layers(map.id).await?;
    let locations = state.db.location_ids(campaign).await?;
    let maps: HashSet<MapId> = state
        .db
        .maps(campaign)
        .await?
        .into_iter()
        .map(|m| m.id)
        .collect();
    let characters = state
        .db
        .characters(campaign)
        .await?
        .into_iter()
        .map(|entry| entry.character.id)
        .collect();
    check_element_refs(
        &draft,
        &ElementContext {
            map: map.id,
            layers: &layers,
            locations: &locations,
            maps: &maps,
            characters: &characters,
        },
    )?;
    Ok(draft)
}

/// L'élément existant, s'il n'est pas sur un calque verrouillé.
async fn editable_element(
    state: &AppState,
    map: MapId,
    element: MapElementId,
) -> ApiResult<MapElement> {
    let current = state
        .db
        .map_elements(map)
        .await?
        .into_iter()
        .find(|e| e.id == element)
        .ok_or(AppError::NotFound(ELEMENT_NOT_FOUND))?;
    let locked = state
        .db
        .map_layers(map)
        .await?
        .iter()
        .any(|l| l.id == current.layer && l.locked);
    if locked {
        return Err(field_error("layer", LOCKED));
    }
    Ok(current)
}

async fn create_element(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, map)): Path<(String, String)>,
    ApiJson(draft): ApiJson<ElementDraft>,
) -> ApiResult<(StatusCode, ApiJson<MapElement>)> {
    let (id, map) = owned_map(&state, &gm, &id, &map).await?;
    let draft = checked_element(&state, id, &map, draft).await?;
    let element = state
        .db
        .create_map_element(id, map.id, &draft)
        .await
        .map_err(|e| match e {
            DbError::Conflict => {
                AppError::Conflict(format!("Une carte compte {ELEMENTS_MAX} éléments au plus."))
            }
            other => AppError::from_db(other, MAP_NOT_FOUND),
        })?;
    Ok((StatusCode::CREATED, ApiJson(element)))
}

async fn update_element(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, map, element)): Path<(String, String, String)>,
    ApiJson(draft): ApiJson<ElementDraft>,
) -> ApiResult<ApiJson<MapElement>> {
    let (id, map) = owned_map(&state, &gm, &id, &map).await?;
    let element = element_id(&element)?;
    editable_element(&state, map.id, element).await?;
    let draft = checked_element(&state, id, &map, draft).await?;
    let updated = state
        .db
        .update_map_element(id, map.id, element, &draft)
        .await
        .map_err(|e| AppError::from_db(e, ELEMENT_NOT_FOUND))?;
    Ok(ApiJson(updated))
}

/// Supprime un élément et le renvoie (l'éditeur s'en sert pour l'annulation).
async fn delete_element(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, map, element)): Path<(String, String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<MapElement>> {
    let (id, map) = owned_map(&state, &gm, &id, &map).await?;
    let element = element_id(&element)?;
    editable_element(&state, map.id, element).await?;
    let deleted = state
        .db
        .delete_map_element(id, map.id, element)
        .await
        .map_err(|e| AppError::from_db(e, ELEMENT_NOT_FOUND))?;
    Ok(ApiJson(deleted))
}

async fn change_fog(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, map)): Path<(String, String)>,
    ApiJson(change): ApiJson<FogChange>,
) -> ApiResult<ApiJson<MapFog>> {
    let (id, map) = owned_map(&state, &gm, &id, &map).await?;
    change.shape.check()?;
    if let FogAudience::Player { player } = change.audience
        && !state
            .db
            .approved_players(id)
            .await?
            .iter()
            .any(|(p, _)| *p == player)
    {
        return Err(field_error(
            "player",
            "Ce joueur ne fait pas (ou plus) partie de la campagne.",
        ));
    }
    let fog = state
        .db
        .change_map_fog(id, map.id, &change)
        .await
        .map_err(|e| AppError::from_db(e, MAP_NOT_FOUND))?;
    Ok(ApiJson(fog))
}

/// Ce qu'un joueur voit d'une carte qu'on lui montre ; `None` si elle ne lui
/// est pas montrée.
pub(crate) async fn player_map(
    state: &AppState,
    campaign: CampaignId,
    map: MapId,
    player: &User,
) -> ApiResult<Option<PlayerMapView>> {
    let map = match state.db.map(campaign, map).await {
        Ok(map) if map.shown_to_players => map,
        Ok(_) | Err(DbError::NotFound) => return Ok(None),
        Err(other) => return Err(other.into()),
    };
    let world = player_world(state, campaign).await?;
    let known: HashSet<_> = world.locations.iter().map(|l| l.id).collect();
    let shown = shown_maps(&world);
    let grid = FogGrid::of(map.width, map.height);
    let visible = if map.fog {
        Some(state.db.visible_fog(&map, player.id).await?)
    } else {
        None
    };
    let in_sight = |rect: &jdr_core::Rect| visible.as_ref().is_none_or(|v| v.touches(&grid, rect));
    let layers: Vec<_> = state
        .db
        .map_layers(map.id)
        .await?
        .into_iter()
        .filter(|l| l.shown_to_players && l.kind != LayerKind::Fog)
        .collect();
    let layer_ids: HashSet<_> = layers.iter().map(|l| l.id).collect();
    let elements = state
        .db
        .map_elements(map.id)
        .await?
        .into_iter()
        .filter(|e| layer_ids.contains(&e.layer) && !e.secret && in_sight(&e.bounds()))
        .map(|mut e| {
            e.location = e.location.filter(|l| known.contains(l));
            e.target = e.target.filter(|t| shown.contains(t));
            // L'interface du joueur ne s'en sert pas, et l'identifiant d'un
            // PNJ qu'il ne connaît pas n'a pas à lui parvenir.
            e.character = None;
            e
        })
        .collect();
    let tiles = if map.background == BackgroundState::Ready {
        state
            .db
            .map_tiles(map.id)
            .await?
            .into_iter()
            .filter(|t| in_sight(&tile_bounds(map.width, map.height, t.level, t.x, t.y)))
            .collect()
    } else {
        Vec::new()
    };
    let mut map = map;
    map.location = map.location.filter(|l| known.contains(l));
    Ok(Some(PlayerMapView {
        fog: visible.map(|visible| PlayerFogView { grid, visible }),
        map,
        layers,
        elements,
        tiles,
    }))
}

async fn get_player_map(
    State(state): State<AppState>,
    Player(player): Player,
    Path((id, map)): Path<(String, String)>,
) -> ApiResult<ApiJson<PlayerMapView>> {
    let campaign = approved_campaign(&state, &player, &id).await?;
    player_map(&state, campaign.id, map_id(&map)?, &player)
        .await?
        .map(ApiJson)
        .ok_or(AppError::NotFound(MAP_NOT_FOUND))
}

/// Un joueur accepté peut-il voir cette image de l'univers : image d'un lieu
/// révélé, ou tuile d'une carte montrée qui touche une partie révélée ?
pub(crate) async fn player_sees_world_image(
    state: &AppState,
    image: &StoredImage,
    player: &User,
) -> ApiResult<bool> {
    if state.db.membership(image.campaign_id, player.id).await? != Some(MembershipStatus::Approved)
    {
        return Ok(false);
    }
    if let Some((campaign, map, tile)) = state.db.tile_of_asset(image.id).await? {
        let map = match state.db.map(campaign, map).await {
            Ok(map) => map,
            Err(DbError::NotFound) => return Ok(false),
            Err(other) => return Err(other.into()),
        };
        if !map.shown_to_players || map.background != BackgroundState::Ready {
            return Ok(false);
        }
        if !map.fog {
            return Ok(true);
        }
        let visible = state.db.visible_fog(&map, player.id).await?;
        let grid = FogGrid::of(map.width, map.height);
        return Ok(visible.touches(
            &grid,
            &tile_bounds(map.width, map.height, tile.level, tile.x, tile.y),
        ));
    }
    let world = player_world(state, image.campaign_id).await?;
    Ok(player_location_images(&world).contains(&image.id))
}
