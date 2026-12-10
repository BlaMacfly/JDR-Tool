//! Lanceur de dés : lancers et règles de lancer, côté MJ et côté joueur.
//!
//! Les dés sont toujours tirés ici, par le serveur, avec un générateur
//! cryptographique : un joueur ne peut pas choisir son résultat, seulement
//! demander un lancer.

use axum::Router;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use jdr_core::{
    CampaignId, ChangeAction, Character, CharacterId, DiceRoll, DiceRules, Role, RollDraft,
    RollVisibility, User, UserId,
};
use jdr_db::{NewChange, NewRoll, RollViewer};
use jdr_dice::{Expression, Roll};
use jdr_shared::{DICE_ROLLS_PAGE_SIZE, DiceRollPage, DiceRollQuery, DiceRollView};
use rand::RngExt;

use super::campaigns::{CAMPAIGN_NOT_FOUND, owned_campaign};
use super::player::approved_campaign;
use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::{Gm, Player};
use crate::error::AppError;

const CHARACTER_NOT_FOUND: &str = "Ce personnage n'existe pas ou n'est plus dans la campagne.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/campaigns/{id}/rolls", get(gm_rolls).post(gm_roll))
        .route("/campaigns/{id}/dice-rules", get(gm_rules).put(set_rules))
        .route(
            "/player/campaigns/{id}/rolls",
            get(player_rolls).post(player_roll),
        )
        .route("/player/campaigns/{id}/dice-rules", get(player_rules))
}

fn page_query(query: Result<Query<DiceRollQuery>, QueryRejection>) -> ApiResult<DiceRollQuery> {
    query
        .map(|Query(query)| query)
        .map_err(|rejection| AppError::BadRequest(format!("Requête illisible : {rejection}")))
}

/// Un lancer tel que `viewer` le voit. Un joueur ne voit d'un lancer masqué
/// (système hybride) que la formule écrite et le total.
fn view(roll: DiceRoll, viewer: UserId, gm: bool) -> DiceRollView {
    let shown = match roll.shown_expression {
        Some(expression) if !gm => Roll {
            expression,
            terms: Vec::new(),
            total: roll.roll.total,
        },
        _ => roll.roll,
    };
    DiceRollView {
        id: roll.id,
        roller_name: roll.roller_name,
        by_gm: roll.by_gm,
        mine: roll.roller_id == Some(viewer),
        character_name: roll.character_name,
        label: roll.label,
        visibility: roll.visibility,
        roll: shown,
        created_at: roll.created_at,
    }
}

/// Une page : on lit un lancer de plus pour savoir s'il en reste.
fn page(mut rolls: Vec<DiceRoll>, viewer: UserId, gm: bool) -> DiceRollPage {
    let size = DICE_ROLLS_PAGE_SIZE as usize;
    let more = rolls.len() > size;
    rolls.truncate(size);
    DiceRollPage {
        rolls: rolls
            .into_iter()
            .map(|roll| view(roll, viewer, gm))
            .collect(),
        more,
    }
}

async fn campaign_character(
    state: &AppState,
    campaign: CampaignId,
    id: CharacterId,
) -> ApiResult<Character> {
    state
        .db
        .character(campaign, id)
        .await
        .map_err(|e| AppError::from_db(e, CHARACTER_NOT_FOUND))
}

/// Tire les dés et enregistre le lancer.
pub(crate) async fn roll_and_record(
    state: &AppState,
    campaign: CampaignId,
    roller: &User,
    character: Option<&Character>,
    draft: &RollDraft,
    expression: &Expression,
    shown_expression: Option<&str>,
) -> ApiResult<DiceRollView> {
    let roll = expression.roll(&mut |sides| rand::rng().random_range(1..=sides));
    let stored = state
        .db
        .record_roll(NewRoll {
            campaign,
            roller,
            character,
            label: &draft.label,
            visibility: draft.visibility,
            roll: &roll,
            shown_expression,
        })
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    tracing::debug!(%campaign, expression = %roll.expression, total = roll.total, "lancer de dés");
    Ok(view(stored, roller.id, roller.role == Role::Gm))
}

async fn gm_rolls(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    query: Result<Query<DiceRollQuery>, QueryRejection>,
) -> ApiResult<ApiJson<DiceRollPage>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let query = page_query(query)?;
    let rolls = state
        .db
        .dice_rolls(id, RollViewer::Gm, query.before, DICE_ROLLS_PAGE_SIZE + 1)
        .await?;
    Ok(ApiJson(page(rolls, gm.id, true)))
}

async fn gm_roll(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(draft): ApiJson<RollDraft>,
) -> ApiResult<(StatusCode, ApiJson<DiceRollView>)> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let (draft, expression) = draft.normalized()?;
    let character = match draft.character {
        Some(character) => Some(campaign_character(&state, id, character).await?),
        None => None,
    };
    let view = roll_and_record(
        &state,
        id,
        &gm,
        character.as_ref(),
        &draft,
        &expression,
        None,
    )
    .await?;
    Ok((StatusCode::CREATED, ApiJson(view)))
}

async fn gm_rules(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<DiceRules>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let rules = state
        .db
        .dice_rules(id)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    Ok(ApiJson(rules))
}

async fn set_rules(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(rules): ApiJson<DiceRules>,
) -> ApiResult<ApiJson<DiceRules>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let rules = rules.normalized()?;
    state
        .db
        .set_dice_rules(id, &rules)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    let campaign = state
        .db
        .campaign(id)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::DiceRulesChanged,
            &campaign.name,
        ))
        .await;
    Ok(ApiJson(rules))
}

async fn player_rolls(
    State(state): State<AppState>,
    Player(player): Player,
    Path(id): Path<String>,
    query: Result<Query<DiceRollQuery>, QueryRejection>,
) -> ApiResult<ApiJson<DiceRollPage>> {
    let campaign = approved_campaign(&state, &player, &id).await?;
    let query = page_query(query)?;
    let rolls = state
        .db
        .dice_rolls(
            campaign.id,
            RollViewer::Player(player.id),
            query.before,
            DICE_ROLLS_PAGE_SIZE + 1,
        )
        .await?;
    Ok(ApiJson(page(rolls, player.id, false)))
}

async fn player_roll(
    State(state): State<AppState>,
    Player(player): Player,
    Path(id): Path<String>,
    ApiJson(draft): ApiJson<RollDraft>,
) -> ApiResult<(StatusCode, ApiJson<DiceRollView>)> {
    let campaign = approved_campaign(&state, &player, &id).await?;
    let (draft, expression) = draft.normalized()?;
    if draft.visibility == RollVisibility::Private {
        let rules = state
            .db
            .dice_rules(campaign.id)
            .await
            .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
        if !rules.players_roll_privately {
            return Err(AppError::Forbidden(
                "Le maître du jeu ne permet pas les lancers privés dans cette campagne.",
            ));
        }
    }
    let character = match draft.character {
        Some(character) => {
            let character = campaign_character(&state, campaign.id, character).await?;
            if character.owner != Some(player.id) {
                return Err(AppError::Forbidden("Ce personnage ne vous est pas confié."));
            }
            Some(character)
        }
        None => None,
    };
    let view = roll_and_record(
        &state,
        campaign.id,
        &player,
        character.as_ref(),
        &draft,
        &expression,
        None,
    )
    .await?;
    Ok((StatusCode::CREATED, ApiJson(view)))
}

async fn player_rules(
    State(state): State<AppState>,
    Player(player): Player,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<DiceRules>> {
    let campaign = approved_campaign(&state, &player, &id).await?;
    let rules = state
        .db
        .dice_rules(campaign.id)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    Ok(ApiJson(rules.for_players()))
}
