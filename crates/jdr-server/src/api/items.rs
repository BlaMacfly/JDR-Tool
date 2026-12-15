//! Inventaire et équipement, côté maître du jeu : catalogue d'objets, raretés,
//! qualités d'exemplaire, emplacements d'équipement, inventaire de chaque personnage, dons. Les
//! joueurs voient leur inventaire dans la vue de la campagne, et le rangent
//! eux-mêmes si le MJ le permet (`player.rs`).

use axum::Router;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use jdr_core::inventory::{ITEMS_MAX, QUANTITY_MAX, check_inventory, normalize_inventory};
use jdr_core::{
    CampaignId, ChangeAction, InventoryEntry, InventoryEntryDraft, ItemDraft, ItemId, ItemPick,
    ItemRules, QualitiesDraft, RaritiesDraft, SlotsDraft, User,
};
use jdr_db::{DbError, NewChange};
use jdr_shared::{Empty, GiveItem, ItemCatalogView};

use super::campaigns::{CAMPAIGN_NOT_FOUND, owned_campaign};
use super::characters::{CHARACTER_NOT_FOUND, campaign_character};
use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::Gm;
use crate::error::{AppError, field_error};
use crate::images::{ImageUpload, UPLOAD_BODY_LIMIT};

const ITEM_NOT_FOUND: &str = "Cet objet n'existe pas ou a été supprimé.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/campaigns/{id}/items", get(get_catalog).post(create_item))
        .route(
            "/campaigns/{id}/items/{item}",
            put(update_item).delete(delete_item),
        )
        .route(
            "/campaigns/{id}/items/{item}/image",
            put(set_image)
                .delete(remove_image)
                .layer(DefaultBodyLimit::max(UPLOAD_BODY_LIMIT)),
        )
        .route("/campaigns/{id}/items/{item}/give", post(give_item))
        .route("/campaigns/{id}/equipment-slots", put(set_slots))
        .route("/campaigns/{id}/rarities", put(set_rarities))
        .route("/campaigns/{id}/item-qualities", put(set_qualities))
        .route(
            "/campaigns/{id}/characters/{character}/inventory",
            get(get_inventory).put(set_inventory),
        )
}

async fn catalog_view(state: &AppState, campaign: CampaignId) -> ApiResult<ItemCatalogView> {
    let sheet = state
        .db
        .stat_sheet(campaign)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    Ok(ItemCatalogView {
        items: state.db.items(campaign).await?,
        rarities: state.db.rarities(campaign).await?,
        qualities: state.db.item_qualities(campaign).await?,
        quality_usage: state.db.quality_usage(campaign).await?,
        slots: state.db.equipment_slots(campaign).await?,
        usage: state.db.item_usage(campaign).await?,
        slot_usage: state.db.slot_usage(campaign).await?,
        internal_values: sheet.internal_values,
        stats: sheet.stats,
        abilities: state.db.abilities(campaign).await?,
    })
}

fn item_id(raw: &str) -> ApiResult<ItemId> {
    raw.parse().map_err(|_| AppError::NotFound(ITEM_NOT_FOUND))
}

/// Saisie validée, dont les raretés, emplacements, statistiques et capacités
/// sont bien ceux de la campagne.
async fn checked_draft(
    state: &AppState,
    campaign: CampaignId,
    draft: ItemDraft,
) -> ApiResult<ItemDraft> {
    let rarities = state.db.rarities(campaign).await?;
    // Avant la validation : une variante ne reprend pas la rareté de base.
    let draft = draft.with_default_rarity(&rarities).normalized()?;
    let sheet = state
        .db
        .stat_sheet(campaign)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    let slots = state.db.equipment_slots(campaign).await?;
    let abilities = state.db.abilities(campaign).await?;
    draft.check_references(&rarities, &slots, &sheet, &abilities)?;
    Ok(draft)
}

async fn get_catalog(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<ItemCatalogView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    Ok(ApiJson(catalog_view(&state, id).await?))
}

async fn create_item(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(draft): ApiJson<ItemDraft>,
) -> ApiResult<(StatusCode, ApiJson<ItemCatalogView>)> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let draft = checked_draft(&state, id, draft).await?;
    let created = state
        .db
        .create_item(id, &draft)
        .await
        .map_err(|e| match e {
            DbError::Conflict => {
                AppError::Conflict(format!("Une campagne compte {ITEMS_MAX} objets au plus."))
            }
            other => AppError::from_db(other, CAMPAIGN_NOT_FOUND),
        })?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::ItemCreated,
            &created.name,
        ))
        .await;
    Ok((
        StatusCode::CREATED,
        ApiJson(catalog_view(&state, id).await?),
    ))
}

async fn update_item(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, item)): Path<(String, String)>,
    ApiJson(draft): ApiJson<ItemDraft>,
) -> ApiResult<ApiJson<ItemCatalogView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let item = item_id(&item)?;
    let draft = checked_draft(&state, id, draft).await?;
    let updated = state
        .db
        .update_item(id, item, &draft)
        .await
        .map_err(|e| AppError::from_db(e, ITEM_NOT_FOUND))?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::ItemUpdated,
            &updated.name,
        ))
        .await;
    Ok(ApiJson(catalog_view(&state, id).await?))
}

async fn delete_item(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, item)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<ItemCatalogView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let item = item_id(&item)?;
    let deleted = state
        .db
        .delete_item(id, item)
        .await
        .map_err(|e| AppError::from_db(e, ITEM_NOT_FOUND))?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::ItemDeleted,
            &deleted.name,
        ))
        .await;
    Ok(ApiJson(catalog_view(&state, id).await?))
}

async fn set_image(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, item)): Path<(String, String)>,
    ImageUpload(image): ImageUpload,
) -> ApiResult<ApiJson<ItemCatalogView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let item = item_id(&item)?;
    let updated = state
        .db
        .set_item_image(id, item, Some(&image))
        .await
        .map_err(|e| AppError::from_db(e, ITEM_NOT_FOUND))?;
    state
        .record(
            NewChange::in_campaign(id, &gm, ChangeAction::ItemUpdated, &updated.name)
                .with_detail("illustration changée"),
        )
        .await;
    Ok(ApiJson(catalog_view(&state, id).await?))
}

async fn remove_image(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, item)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<ItemCatalogView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let item = item_id(&item)?;
    let updated = state
        .db
        .set_item_image(id, item, None)
        .await
        .map_err(|e| AppError::from_db(e, ITEM_NOT_FOUND))?;
    state
        .record(
            NewChange::in_campaign(id, &gm, ChangeAction::ItemUpdated, &updated.name)
                .with_detail("illustration retirée"),
        )
        .await;
    Ok(ApiJson(catalog_view(&state, id).await?))
}

async fn give_item(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, item)): Path<(String, String)>,
    ApiJson(gift): ApiJson<GiveItem>,
) -> ApiResult<ApiJson<ItemCatalogView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let item = item_id(&item)?;
    if !(1..=QUANTITY_MAX).contains(&gift.quantity) {
        return Err(field_error("quantity", "De 1 à 1 000 000 exemplaires."));
    }
    let character = campaign_character(&state, id, &gift.character.to_string()).await?;
    let pick = ItemPick {
        item,
        rarity: gift.rarity,
        quality: gift.quality,
    };
    let items = state.db.items(id).await?;
    let rarities = state.db.rarities(id).await?;
    let qualities = state.db.item_qualities(id).await?;
    let rules = ItemRules {
        items: &items,
        rarities: &rarities,
        qualities: &qualities,
    };
    let found = rules.item(item).ok_or(AppError::NotFound(ITEM_NOT_FOUND))?;
    if gift.rarity.is_some_and(|rarity| !found.exists_at(rarity)) {
        return Err(field_error(
            "rarity",
            "Cet objet n'existe pas à cette rareté : rechargez la page.",
        ));
    }
    if gift
        .quality
        .is_some_and(|quality| rules.quality(quality).is_none())
    {
        return Err(field_error(
            "quality",
            "Cette qualité n'existe plus : rechargez la page.",
        ));
    }
    let name = found.name.clone();
    state
        .db
        .give_item(id, pick, character.id, gift.quantity)
        .await
        .map_err(|e| match e {
            DbError::Conflict => AppError::Conflict(format!(
                "L'inventaire de {} est plein : faites-y de la place d'abord.",
                character.name
            )),
            other => AppError::from_db(other, ITEM_NOT_FOUND),
        })?;
    // « Elara (×2, Rare, Maudit) »
    let count = (gift.quantity > 1).then(|| format!("×{}", gift.quantity));
    let marks = Some(rules.marks(pick)).filter(|marks| !marks.is_empty());
    let parts: Vec<String> = count.into_iter().chain(marks).collect();
    let detail = if parts.is_empty() {
        character.name.clone()
    } else {
        format!("{} ({})", character.name, parts.join(", "))
    };
    state
        .record(
            NewChange::in_campaign(id, &gm, ChangeAction::ItemGiven, &name).with_detail(&detail),
        )
        .await;
    Ok(ApiJson(catalog_view(&state, id).await?))
}

async fn set_slots(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(draft): ApiJson<SlotsDraft>,
) -> ApiResult<ApiJson<ItemCatalogView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let draft = draft.normalized()?;
    state
        .db
        .set_equipment_slots(id, &draft)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    record_settings(&state, id, &gm, ChangeAction::EquipmentSlotsChanged).await?;
    Ok(ApiJson(catalog_view(&state, id).await?))
}

/// Note dans l'historique un changement de réglage des objets, sous le nom de
/// la campagne.
async fn record_settings(
    state: &AppState,
    id: CampaignId,
    gm: &User,
    action: ChangeAction,
) -> ApiResult<()> {
    let campaign = state
        .db
        .campaign(id)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    state
        .record(NewChange::in_campaign(id, gm, action, &campaign.name))
        .await;
    Ok(())
}

async fn set_rarities(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(draft): ApiJson<RaritiesDraft>,
) -> ApiResult<ApiJson<ItemCatalogView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let draft = draft.normalized()?;
    state
        .db
        .set_rarities(id, &draft)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    record_settings(&state, id, &gm, ChangeAction::RaritiesChanged).await?;
    Ok(ApiJson(catalog_view(&state, id).await?))
}

async fn set_qualities(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(draft): ApiJson<QualitiesDraft>,
) -> ApiResult<ApiJson<ItemCatalogView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let draft = draft.normalized()?;
    let sheet = state
        .db
        .stat_sheet(id)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    draft.check_references(&sheet)?;
    state
        .db
        .set_item_qualities(id, &draft)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    record_settings(&state, id, &gm, ChangeAction::QualitiesChanged).await?;
    Ok(ApiJson(catalog_view(&state, id).await?))
}

async fn get_inventory(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, character)): Path<(String, String)>,
) -> ApiResult<ApiJson<Vec<InventoryEntry>>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let character = campaign_character(&state, id, &character).await?;
    let entries = state
        .db
        .inventory(id, character.id)
        .await
        .map_err(|e| AppError::from_db(e, CHARACTER_NOT_FOUND))?;
    Ok(ApiJson(entries))
}

async fn set_inventory(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, character)): Path<(String, String)>,
    ApiJson(entries): ApiJson<Vec<InventoryEntryDraft>>,
) -> ApiResult<ApiJson<Vec<InventoryEntry>>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let character = campaign_character(&state, id, &character).await?;
    let entries = normalize_inventory(entries)?;
    let items = state.db.items(id).await?;
    let rarities = state.db.rarities(id).await?;
    let qualities = state.db.item_qualities(id).await?;
    let slots = state.db.equipment_slots(id).await?;
    let rules = ItemRules {
        items: &items,
        rarities: &rarities,
        qualities: &qualities,
    };
    check_inventory(rules, &slots, &entries)?;
    let stored = state
        .db
        .set_inventory(id, character.id, &entries)
        .await
        .map_err(|e| AppError::from_db(e, CHARACTER_NOT_FOUND))?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::CharacterInventoryChanged,
            &character.name,
        ))
        .await;
    Ok(ApiJson(stored))
}
