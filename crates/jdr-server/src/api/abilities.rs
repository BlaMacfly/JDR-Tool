//! Compétences et capacités, côté maître du jeu : catalogue de la campagne et
//! maîtrise de chaque personnage. Les joueurs voient les leurs dans la vue de
//! la campagne, et les choisissent eux-mêmes si le MJ le permet (`player.rs`).

use axum::Router;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use jdr_core::abilities::{
    ABILITIES_MAX, check_character_abilities, normalize_character_abilities,
};
use jdr_core::{AbilityDraft, AbilityId, CampaignId, ChangeAction, CharacterAbility};
use jdr_db::{DbError, NewChange};
use jdr_shared::{AbilityCatalogView, Empty};

use super::campaigns::{CAMPAIGN_NOT_FOUND, owned_campaign};
use super::characters::{CHARACTER_NOT_FOUND, campaign_character};
use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::Gm;
use crate::error::AppError;

const ABILITY_NOT_FOUND: &str = "Cette compétence ou capacité n'existe pas ou a été supprimée.";
const SCALE_GONE: &str = "Cette échelle de rangs a été supprimée entre-temps : rechargez la page.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/campaigns/{id}/abilities",
            get(get_catalog).post(create_ability),
        )
        .route(
            "/campaigns/{id}/abilities/{ability}",
            put(update_ability).delete(delete_ability),
        )
        .route(
            "/campaigns/{id}/characters/{character}/abilities",
            get(get_character_abilities).put(set_character_abilities),
        )
}

async fn catalog_view(state: &AppState, campaign: CampaignId) -> ApiResult<AbilityCatalogView> {
    Ok(AbilityCatalogView {
        abilities: state.db.abilities(campaign).await?,
        usage: state.db.ability_usage(campaign).await?,
    })
}

fn ability_id(raw: &str) -> ApiResult<AbilityId> {
    raw.parse()
        .map_err(|_| AppError::NotFound(ABILITY_NOT_FOUND))
}

/// Saisie validée, et dont l'échelle est bien de la campagne.
async fn checked_draft(
    state: &AppState,
    campaign: CampaignId,
    draft: AbilityDraft,
) -> ApiResult<AbilityDraft> {
    let draft = draft.normalized()?;
    let sheet = state
        .db
        .stat_sheet(campaign)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    draft.check_scale(&sheet)?;
    Ok(draft)
}

async fn get_catalog(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<AbilityCatalogView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    Ok(ApiJson(catalog_view(&state, id).await?))
}

async fn create_ability(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(draft): ApiJson<AbilityDraft>,
) -> ApiResult<(StatusCode, ApiJson<AbilityCatalogView>)> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let draft = checked_draft(&state, id, draft).await?;
    let created = state
        .db
        .create_ability(id, &draft)
        .await
        .map_err(|e| match e {
            DbError::Conflict if draft.scale.is_some() => AppError::Conflict(format!(
                "Une campagne compte {ABILITIES_MAX} compétences et capacités au plus, \
                 ou l'échelle choisie a été supprimée entre-temps."
            )),
            DbError::Conflict => AppError::Conflict(format!(
                "Une campagne compte {ABILITIES_MAX} compétences et capacités au plus."
            )),
            other => AppError::from_db(other, CAMPAIGN_NOT_FOUND),
        })?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::AbilityCreated,
            &created.name,
        ))
        .await;
    Ok((
        StatusCode::CREATED,
        ApiJson(catalog_view(&state, id).await?),
    ))
}

async fn update_ability(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, ability)): Path<(String, String)>,
    ApiJson(draft): ApiJson<AbilityDraft>,
) -> ApiResult<ApiJson<AbilityCatalogView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let ability = ability_id(&ability)?;
    let draft = checked_draft(&state, id, draft).await?;
    let updated = state
        .db
        .update_ability(id, ability, &draft)
        .await
        .map_err(|e| match e {
            DbError::Conflict => AppError::Conflict(SCALE_GONE.into()),
            other => AppError::from_db(other, ABILITY_NOT_FOUND),
        })?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::AbilityUpdated,
            &updated.name,
        ))
        .await;
    Ok(ApiJson(catalog_view(&state, id).await?))
}

async fn delete_ability(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, ability)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<AbilityCatalogView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let ability = ability_id(&ability)?;
    let deleted = state
        .db
        .delete_ability(id, ability)
        .await
        .map_err(|e| AppError::from_db(e, ABILITY_NOT_FOUND))?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::AbilityDeleted,
            &deleted.name,
        ))
        .await;
    Ok(ApiJson(catalog_view(&state, id).await?))
}

async fn get_character_abilities(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, character)): Path<(String, String)>,
) -> ApiResult<ApiJson<Vec<CharacterAbility>>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let character = campaign_character(&state, id, &character).await?;
    let entries = state
        .db
        .character_abilities(id, character.id)
        .await
        .map_err(|e| AppError::from_db(e, CHARACTER_NOT_FOUND))?;
    Ok(ApiJson(entries))
}

async fn set_character_abilities(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, character)): Path<(String, String)>,
    ApiJson(entries): ApiJson<Vec<CharacterAbility>>,
) -> ApiResult<ApiJson<Vec<CharacterAbility>>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let character = campaign_character(&state, id, &character).await?;
    let catalog = state.db.abilities(id).await?;
    let sheet = state
        .db
        .stat_sheet(id)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    // Les erreurs désignent les entrées dans l'ordre de la saisie.
    check_character_abilities(&catalog, &sheet, &entries)?;
    let entries = normalize_character_abilities(entries)?;
    let stored = state
        .db
        .set_character_abilities(id, character.id, &entries)
        .await
        .map_err(|e| AppError::from_db(e, CHARACTER_NOT_FOUND))?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::CharacterAbilitiesChanged,
            &character.name,
        ))
        .await;
    Ok(ApiJson(stored))
}
