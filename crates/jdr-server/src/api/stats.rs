//! Statistiques qualitatives, côté maître du jeu : échelles de rangs,
//! statistiques de la campagne, rangs de chaque personnage. Les joueurs voient
//! les rangs de leurs personnages dans la vue de la campagne (`player.rs`).

use axum::Router;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use jdr_core::stats::{RANK_SCALES_MAX, normalize_character_stats};
use jdr_core::{
    CampaignId, ChangeAction, CharacterStat, RankScaleDraft, RankScaleId, StatsDraft, User,
};
use jdr_db::{DbError, NewChange};
use jdr_shared::{Empty, StatSheetView};

use super::campaigns::{CAMPAIGN_NOT_FOUND, owned_campaign};
use super::characters::{CHARACTER_NOT_FOUND, campaign_character};
use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::Gm;
use crate::error::AppError;

const SCALE_NOT_FOUND: &str = "Cette échelle de rangs n'existe pas ou a été supprimée.";

/// Les conditions de progression des rangs désignent des choses de la
/// campagne.
async fn check_conditions(
    state: &AppState,
    campaign: jdr_core::CampaignId,
    draft: &RankScaleDraft,
) -> ApiResult<()> {
    if draft.ranks.iter().all(|rank| rank.condition.is_none()) {
        return Ok(());
    }
    let book = state.db.rule_book(campaign).await?;
    draft.check_conditions(&book.catalog())?;
    Ok(())
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/campaigns/{id}/stats", get(get_stats).put(set_stats))
        .route("/campaigns/{id}/rank-scales", post(create_scale))
        .route(
            "/campaigns/{id}/rank-scales/{scale}",
            put(update_scale).delete(delete_scale),
        )
        .route(
            "/campaigns/{id}/characters/{character}/stats",
            get(get_character_stats).put(set_character_stats),
        )
}

async fn sheet_view(state: &AppState, campaign: CampaignId) -> ApiResult<StatSheetView> {
    let sheet = state
        .db
        .stat_sheet(campaign)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    let usage = state.db.stat_usage(campaign).await?;
    Ok(StatSheetView {
        sheet,
        rank_usage: usage.ranks,
        stat_usage: usage.stats,
        ability_scale_usage: usage.ability_scales,
    })
}

fn scale_id(raw: &str) -> ApiResult<RankScaleId> {
    raw.parse().map_err(|_| AppError::NotFound(SCALE_NOT_FOUND))
}

async fn record(
    state: &AppState,
    campaign: CampaignId,
    gm: &User,
    action: ChangeAction,
    subject: &str,
) {
    state
        .record(NewChange::in_campaign(campaign, gm, action, subject))
        .await;
}

async fn get_stats(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<StatSheetView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    Ok(ApiJson(sheet_view(&state, id).await?))
}

async fn set_stats(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(draft): ApiJson<StatsDraft>,
) -> ApiResult<ApiJson<StatSheetView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let draft = draft.normalized()?;
    let sheet = state
        .db
        .stat_sheet(id)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    draft.check_scales(&sheet)?;
    state.db.set_stats(id, &draft).await.map_err(|e| match e {
        DbError::Conflict => AppError::Conflict(
            "Une échelle de rangs a été supprimée entre-temps : rechargez la page.".into(),
        ),
        other => AppError::from_db(other, CAMPAIGN_NOT_FOUND),
    })?;
    let campaign = state
        .db
        .campaign(id)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    record(&state, id, &gm, ChangeAction::StatsChanged, &campaign.name).await;
    Ok(ApiJson(sheet_view(&state, id).await?))
}

async fn create_scale(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(draft): ApiJson<RankScaleDraft>,
) -> ApiResult<(StatusCode, ApiJson<StatSheetView>)> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let draft = draft.normalized()?;
    check_conditions(&state, id, &draft).await?;
    state
        .db
        .create_rank_scale(id, &draft)
        .await
        .map_err(|e| match e {
            DbError::Conflict => AppError::Conflict(format!(
                "Une campagne compte {RANK_SCALES_MAX} échelles de rangs au plus."
            )),
            other => AppError::from_db(other, CAMPAIGN_NOT_FOUND),
        })?;
    record(&state, id, &gm, ChangeAction::RankScaleCreated, &draft.name).await;
    Ok((StatusCode::CREATED, ApiJson(sheet_view(&state, id).await?)))
}

async fn update_scale(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, scale)): Path<(String, String)>,
    ApiJson(draft): ApiJson<RankScaleDraft>,
) -> ApiResult<ApiJson<StatSheetView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let scale = scale_id(&scale)?;
    let draft = draft.normalized()?;
    check_conditions(&state, id, &draft).await?;
    state
        .db
        .update_rank_scale(id, scale, &draft)
        .await
        .map_err(|e| AppError::from_db(e, SCALE_NOT_FOUND))?;
    record(&state, id, &gm, ChangeAction::RankScaleUpdated, &draft.name).await;
    Ok(ApiJson(sheet_view(&state, id).await?))
}

async fn delete_scale(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, scale)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<StatSheetView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let scale = scale_id(&scale)?;
    let name = state
        .db
        .stat_sheet(id)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?
        .scale(scale)
        .map(|scale| scale.name.clone())
        .ok_or(AppError::NotFound(SCALE_NOT_FOUND))?;
    state
        .db
        .delete_rank_scale(id, scale)
        .await
        .map_err(|e| match e {
            DbError::Conflict => AppError::Conflict(
                "Des statistiques ou des compétences se lisent dans cette échelle : \
                 rattachez-les à une autre avant de la supprimer."
                    .into(),
            ),
            other => AppError::from_db(other, SCALE_NOT_FOUND),
        })?;
    record(&state, id, &gm, ChangeAction::RankScaleDeleted, &name).await;
    Ok(ApiJson(sheet_view(&state, id).await?))
}

async fn get_character_stats(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, character)): Path<(String, String)>,
) -> ApiResult<ApiJson<Vec<CharacterStat>>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let character = campaign_character(&state, id, &character).await?;
    let values = state
        .db
        .character_stats(id, character.id)
        .await
        .map_err(|e| AppError::from_db(e, CHARACTER_NOT_FOUND))?;
    Ok(ApiJson(values))
}

async fn set_character_stats(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, character)): Path<(String, String)>,
    ApiJson(values): ApiJson<Vec<CharacterStat>>,
) -> ApiResult<ApiJson<Vec<CharacterStat>>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let character = campaign_character(&state, id, &character).await?;
    let sheet = state
        .db
        .stat_sheet(id)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    // Les erreurs désignent les entrées dans l'ordre de la saisie.
    sheet.check(&values)?;
    let values = normalize_character_stats(values)?;
    let stored = state
        .db
        .set_character_stats(id, character.id, &values)
        .await
        .map_err(|e| AppError::from_db(e, CHARACTER_NOT_FOUND))?;
    record(
        &state,
        id,
        &gm,
        ChangeAction::CharacterStatsChanged,
        &character.name,
    )
    .await;
    Ok(ApiJson(stored))
}
