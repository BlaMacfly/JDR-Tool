//! Personnages, côté maître du jeu : création, attribution aux joueurs,
//! portrait, transfert vers une autre campagne.

use axum::Router;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use jdr_core::{CampaignId, ChangeAction, Character, CharacterDraft, CharacterId, CharacterRole};
use jdr_db::{DbError, NewChange};
use jdr_shared::{
    CharacterOwnerChange, CharacterTransfer, CharacterUpdate, Empty, GmCharacter, NewCharacter,
};

use super::campaigns::{CAMPAIGN_NOT_FOUND, owned_campaign};
use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::Gm;
use crate::error::{AppError, field_error};
use crate::images::{ImageUpload, UPLOAD_BODY_LIMIT};

pub(crate) const CHARACTER_NOT_FOUND: &str =
    "Ce personnage n'existe pas ou n'est plus dans la campagne.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/campaigns/{id}/characters",
            get(list_characters).post(create_character),
        )
        .route(
            "/campaigns/{id}/characters/{character}",
            put(update_character).delete(delete_character),
        )
        .route(
            "/campaigns/{id}/characters/{character}/owner",
            put(change_owner),
        )
        .route(
            "/campaigns/{id}/characters/{character}/transfer",
            post(transfer_character),
        )
        .route(
            "/campaigns/{id}/characters/{character}/portrait",
            put(set_portrait)
                .delete(remove_portrait)
                .layer(DefaultBodyLimit::max(UPLOAD_BODY_LIMIT)),
        )
}

/// Personnage désigné dans l'adresse, au sein d'une campagne du MJ.
pub(crate) async fn campaign_character(
    state: &AppState,
    campaign: CampaignId,
    raw_id: &str,
) -> ApiResult<Character> {
    let id: CharacterId = raw_id
        .parse()
        .map_err(|_| AppError::NotFound(CHARACTER_NOT_FOUND))?;
    state
        .db
        .character(campaign, id)
        .await
        .map_err(|e| AppError::from_db(e, CHARACTER_NOT_FOUND))
}

/// Le lieu du rôle doit être de la campagne.
pub(crate) async fn check_role_location(
    state: &AppState,
    campaign: CampaignId,
    role: &CharacterRole,
) -> ApiResult<()> {
    if let Some(location) = role.location
        && !state.db.location_ids(campaign).await?.contains(&location)
    {
        return Err(field_error(
            "location",
            "Ce lieu n'existe plus : rechargez la page.",
        ));
    }
    Ok(())
}

async fn list_characters(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<Vec<GmCharacter>>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let characters = state
        .db
        .characters(id)
        .await?
        .into_iter()
        .map(|entry| GmCharacter {
            character: entry.character,
            owner_name: entry.owner_name,
        })
        .collect();
    Ok(ApiJson(characters))
}

async fn create_character(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(new): ApiJson<NewCharacter>,
) -> ApiResult<(StatusCode, ApiJson<Character>)> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let draft = new.draft.normalized()?;
    let role = new.role.normalized()?;
    check_role_location(&state, id, &role).await?;
    let character = state
        .db
        .create_character_with_role(id, &draft, &role)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    tracing::info!(campaign = %id, character = %character.id, "personnage créé");
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::CharacterCreated,
            &character.name,
        ))
        .await;
    Ok((StatusCode::CREATED, ApiJson(character)))
}

async fn update_character(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, character)): Path<(String, String)>,
    ApiJson(update): ApiJson<CharacterUpdate>,
) -> ApiResult<ApiJson<Character>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let character = campaign_character(&state, id, &character).await?;
    let draft = update.draft.normalized()?;
    let base = update.base;
    let updated = state
        .db
        .update_character_with(id, character.id, None, |current| match &base {
            None => Ok(draft),
            Some(base) => {
                let current = CharacterDraft {
                    profile: current.profile(),
                    gm_notes: current.gm_notes.clone(),
                };
                draft
                    .merged(base, &current)
                    .map_err(|conflict| AppError::Conflict(conflict.message()))
            }
        })
        .await
        .map_err(|e: AppError| e.or_missing(CHARACTER_NOT_FOUND))?;
    let changed = updated.name != character.name
        || updated.concept != character.concept
        || updated.description != character.description
        || updated.gm_notes != character.gm_notes;
    if changed {
        state
            .record(NewChange::in_campaign(
                id,
                &gm,
                ChangeAction::CharacterUpdated,
                &updated.name,
            ))
            .await;
    }
    Ok(ApiJson(updated))
}

async fn delete_character(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, character)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<StatusCode> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let character = campaign_character(&state, id, &character).await?;
    state
        .db
        .delete_character(id, character.id)
        .await
        .map_err(|e| AppError::from_db(e, CHARACTER_NOT_FOUND))?;
    tracing::info!(campaign = %id, character = %character.id, "personnage supprimé");
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::CharacterDeleted,
            &character.name,
        ))
        .await;
    Ok(StatusCode::NO_CONTENT)
}

/// Confier le personnage à un joueur accepté, ou le reprendre (`owner: null`).
async fn change_owner(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, character)): Path<(String, String)>,
    ApiJson(change): ApiJson<CharacterOwnerChange>,
) -> ApiResult<ApiJson<Character>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let character = campaign_character(&state, id, &character).await?;
    if change.owner.is_some() && !character.role.playable() {
        return Err(field_error(
            "owner",
            "Seul un personnage joueur (pas un PNJ, une créature ni un modèle) peut être confié à              un joueur.",
        ));
    }
    let updated = state
        .db
        .set_character_owner(id, character.id, change.owner)
        .await
        .map_err(|e| match e {
            // Le personnage existait à l'instant : c'est le joueur qui manque.
            DbError::NotFound => field_error(
                "owner",
                "Ce joueur ne fait pas (ou plus) partie des joueurs acceptés de la campagne.",
            ),
            other => other.into(),
        })?;
    if updated.owner != character.owner {
        match updated.owner {
            Some(owner) => {
                let player = state.db.user(owner).await?;
                state
                    .record(
                        NewChange::in_campaign(
                            id,
                            &gm,
                            ChangeAction::CharacterAssigned,
                            &updated.name,
                        )
                        .with_detail(&player.display_name),
                    )
                    .await;
            }
            None => {
                state
                    .record(NewChange::in_campaign(
                        id,
                        &gm,
                        ChangeAction::CharacterUnassigned,
                        &updated.name,
                    ))
                    .await;
            }
        }
    }
    Ok(ApiJson(updated))
}

/// Déplacer le personnage vers une autre campagne du même MJ.
async fn transfer_character(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, character)): Path<(String, String)>,
    ApiJson(transfer): ApiJson<CharacterTransfer>,
) -> ApiResult<ApiJson<Character>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let character = campaign_character(&state, id, &character).await?;
    let target = owned_campaign(&state, &gm, &transfer.campaign.to_string())
        .await
        .map_err(|_| {
            field_error(
                "campaign",
                "La campagne d'arrivée n'existe pas ou ne vous appartient pas.",
            )
        })?;
    if target == id {
        return Err(field_error(
            "campaign",
            "Le personnage est déjà dans cette campagne.",
        ));
    }
    let moved = state
        .db
        .transfer_character(id, character.id, target)
        .await
        .map_err(|e| AppError::from_db(e, CHARACTER_NOT_FOUND))?;
    tracing::info!(from = %id, to = %target, character = %moved.id, "personnage transféré");
    let source_name = state.db.campaign(id).await?.name;
    let target_name = state.db.campaign(target).await?.name;
    state
        .record(
            NewChange::in_campaign(id, &gm, ChangeAction::CharacterTransferredOut, &moved.name)
                .with_detail(&target_name),
        )
        .await;
    state
        .record(
            NewChange::in_campaign(
                target,
                &gm,
                ChangeAction::CharacterTransferredIn,
                &moved.name,
            )
            .with_detail(&source_name),
        )
        .await;
    Ok(ApiJson(moved))
}

async fn set_portrait(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, character)): Path<(String, String)>,
    ImageUpload(image): ImageUpload,
) -> ApiResult<ApiJson<Character>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let character = campaign_character(&state, id, &character).await?;
    let updated = state
        .db
        .set_character_portrait(id, character.id, Some(&image))
        .await
        .map_err(|e| AppError::from_db(e, CHARACTER_NOT_FOUND))?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::CharacterPortraitChanged,
            &updated.name,
        ))
        .await;
    Ok(ApiJson(updated))
}

async fn remove_portrait(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, character)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<Character>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let character = campaign_character(&state, id, &character).await?;
    let updated = state
        .db
        .set_character_portrait(id, character.id, None)
        .await
        .map_err(|e| AppError::from_db(e, CHARACTER_NOT_FOUND))?;
    if character.portrait.is_some() {
        state
            .record(NewChange::in_campaign(
                id,
                &gm,
                ChangeAction::CharacterPortraitRemoved,
                &updated.name,
            ))
            .await;
    }
    Ok(ApiJson(updated))
}
