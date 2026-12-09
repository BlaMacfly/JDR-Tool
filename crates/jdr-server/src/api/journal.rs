//! Journal personnel des personnages et publications du MJ, côté MJ et côté
//! joueur.
//!
//! Qui lit quoi est appliqué par la base (`JournalReader`) ; qui modifie ou
//! retire quoi, ici, avec les règles de `jdr_core::journal`. Les notes des
//! joueurs ne sont pas notées dans l'historique : elles sont à eux. Les
//! publications du MJ le sont.

use axum::Router;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use jdr_core::journal::{JOURNAL_CHARACTER_MAX, JOURNAL_TABLE_MAX};
use jdr_core::{
    CampaignId, ChangeAction, CharacterId, FieldError, JournalEntry, JournalEntryDraft,
    JournalEntryId, User, ValidationErrors,
};
use jdr_db::{DbError, JournalReader, NewChange, NewJournalEntry};
use jdr_shared::{Empty, JournalEntryView, JournalRecipient, JournalView};

use super::campaigns::owned_campaign;
use super::player::approved_campaign;
use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::{Gm, Player};
use crate::error::AppError;

const ENTRY_NOT_FOUND: &str = "Cette entrée du journal n'existe pas ou a été supprimée.";
const CHARACTER_NOT_FOUND: &str = "Ce personnage n'existe pas ou n'est plus dans la campagne.";
const NOT_YOUR_CHARACTER: &str = "Vous n'écrivez que dans le journal de vos personnages.";
const NOT_YOUR_NOTE: &str = "Vous ne modifiez que vos propres notes.";
const PLAYER_NOTE: &str = "Seul son auteur modifie une note de joueur.";
/// Nom du journal de toute la table, dans l'historique.
const WHOLE_TABLE: &str = "toute la table";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/campaigns/{id}/journal", get(gm_journal).post(publish))
        .route(
            "/campaigns/{id}/journal/{entry}",
            put(update_publication).delete(gm_remove),
        )
        .route(
            "/player/campaigns/{id}/journal",
            get(player_journal).post(write_note),
        )
        .route(
            "/player/campaigns/{id}/journal/{entry}",
            put(rewrite_note).delete(remove_note),
        )
}

fn entry_id(raw: &str) -> ApiResult<JournalEntryId> {
    raw.parse().map_err(|_| AppError::NotFound(ENTRY_NOT_FOUND))
}

/// Erreur d'écriture : journal plein, ou personnage disparu entre-temps.
fn write_error(error: DbError, character: Option<CharacterId>) -> AppError {
    match error {
        DbError::Conflict if character.is_some() => AppError::Conflict(format!(
            "Le journal d'un personnage compte {JOURNAL_CHARACTER_MAX} entrées au plus : \
             retirez-en avant d'en ajouter."
        )),
        DbError::Conflict => AppError::Conflict(format!(
            "Le journal de la table compte {JOURNAL_TABLE_MAX} publications au plus : \
             retirez-en avant d'en ajouter."
        )),
        other => AppError::from_db(other, CHARACTER_NOT_FOUND),
    }
}

/// Le journal tel que le lit le MJ, et ceux où il peut publier.
async fn gm_view(state: &AppState, campaign: CampaignId) -> ApiResult<JournalView> {
    let entries = state
        .db
        .journal(campaign, JournalReader::GameMaster)
        .await?;
    let characters = state.db.characters(campaign).await?;
    Ok(JournalView {
        entries: entries
            .into_iter()
            .map(|entry| {
                let editable = entry.editable_by_game_master();
                let removable = entry.removable_by_game_master();
                JournalEntryView::of(entry, editable, removable)
            })
            .collect(),
        recipients: characters
            .into_iter()
            .map(|owned| JournalRecipient {
                id: owned.character.id,
                name: owned.character.name,
            })
            .collect(),
    })
}

/// Le journal tel que le lit un joueur, et ceux où il peut écrire.
async fn player_view(
    state: &AppState,
    campaign: CampaignId,
    player: &User,
) -> ApiResult<JournalView> {
    let mine = state.db.characters_of_player(campaign, player.id).await?;
    let ids: Vec<CharacterId> = mine.iter().map(|character| character.id).collect();
    let entries = state
        .db
        .journal(campaign, JournalReader::Player(player.id))
        .await?;
    Ok(JournalView {
        entries: entries
            .into_iter()
            .map(|entry| {
                let editable = entry.editable_by_player(player.id, &ids);
                JournalEntryView::of(entry, editable, editable)
            })
            .collect(),
        recipients: mine
            .into_iter()
            .map(|character| JournalRecipient {
                id: character.id,
                name: character.name,
            })
            .collect(),
    })
}

/// Nom du journal visé, pour l'historique ; vérifie que le personnage est
/// bien de la campagne.
async fn journal_name(
    state: &AppState,
    campaign: CampaignId,
    character: Option<CharacterId>,
) -> ApiResult<String> {
    match character {
        Some(character) => Ok(state
            .db
            .character(campaign, character)
            .await
            .map_err(|e| AppError::from_db(e, CHARACTER_NOT_FOUND))?
            .name),
        None => Ok(WHOLE_TABLE.to_owned()),
    }
}

fn named(entry: &JournalEntry) -> String {
    entry
        .character_name
        .clone()
        .unwrap_or_else(|| WHOLE_TABLE.to_owned())
}

async fn gm_journal(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<JournalView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    Ok(ApiJson(gm_view(&state, id).await?))
}

async fn publish(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(draft): ApiJson<JournalEntryDraft>,
) -> ApiResult<(StatusCode, ApiJson<JournalView>)> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let draft = draft.normalized()?;
    let recipient = journal_name(&state, id, draft.character).await?;
    let entry = state
        .db
        .create_journal_entry(NewJournalEntry {
            campaign: id,
            author: &gm,
            by_game_master: true,
            draft: &draft,
        })
        .await
        .map_err(|e| write_error(e, draft.character))?;
    state
        .record(
            NewChange::in_campaign(id, &gm, ChangeAction::JournalPublished, &entry.title)
                .with_detail(&recipient),
        )
        .await;
    Ok((StatusCode::CREATED, ApiJson(gm_view(&state, id).await?)))
}

async fn update_publication(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, entry)): Path<(String, String)>,
    ApiJson(draft): ApiJson<JournalEntryDraft>,
) -> ApiResult<ApiJson<JournalView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let entry = entry_id(&entry)?;
    let existing = state
        .db
        .journal_entry(id, entry)
        .await
        .map_err(|e| AppError::from_db(e, ENTRY_NOT_FOUND))?;
    if !existing.readable_by_game_master() {
        return Err(AppError::NotFound(ENTRY_NOT_FOUND));
    }
    if !existing.editable_by_game_master() {
        return Err(AppError::Forbidden(PLAYER_NOTE));
    }
    let draft = draft.normalized()?;
    journal_name(&state, id, draft.character).await?;
    let updated = state
        .db
        .update_journal_entry(id, entry, &draft)
        .await
        .map_err(|e| match e {
            DbError::NotFound if draft.character.is_none() => AppError::NotFound(ENTRY_NOT_FOUND),
            other => write_error(other, draft.character),
        })?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::JournalPublicationUpdated,
            &updated.title,
        ))
        .await;
    Ok(ApiJson(gm_view(&state, id).await?))
}

async fn gm_remove(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, entry)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<JournalView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let entry = entry_id(&entry)?;
    let existing = state
        .db
        .journal_entry(id, entry)
        .await
        .map_err(|e| AppError::from_db(e, ENTRY_NOT_FOUND))?;
    if !existing.removable_by_game_master() {
        return Err(AppError::NotFound(ENTRY_NOT_FOUND));
    }
    state
        .db
        .delete_journal_entry(id, entry)
        .await
        .map_err(|e| AppError::from_db(e, ENTRY_NOT_FOUND))?;
    state
        .record(
            NewChange::in_campaign(id, &gm, ChangeAction::JournalEntryRemoved, &existing.title)
                .with_detail(&named(&existing)),
        )
        .await;
    Ok(ApiJson(gm_view(&state, id).await?))
}

/// Saisie d'un joueur, validée et adressée au journal d'un de ses
/// personnages.
async fn checked_note(
    state: &AppState,
    campaign: CampaignId,
    player: &User,
    draft: JournalEntryDraft,
) -> ApiResult<JournalEntryDraft> {
    let Some(character) = draft.character else {
        return Err(ValidationErrors {
            fields: vec![FieldError {
                field: "character".into(),
                message: "Choisissez le personnage dans le journal duquel écrire.".into(),
            }],
        }
        .into());
    };
    let draft = draft.normalized()?;
    let character = state
        .db
        .character(campaign, character)
        .await
        .map_err(|e| AppError::from_db(e, CHARACTER_NOT_FOUND))?;
    if character.owner != Some(player.id) {
        return Err(AppError::Forbidden(NOT_YOUR_CHARACTER));
    }
    Ok(draft)
}

/// Note du joueur désignée dans l'adresse, qu'il a le droit de modifier.
async fn own_note(
    state: &AppState,
    campaign: CampaignId,
    player: &User,
    raw_entry: &str,
) -> ApiResult<JournalEntry> {
    let entry = entry_id(raw_entry)?;
    let existing = state
        .db
        .journal_entry(campaign, entry)
        .await
        .map_err(|e| AppError::from_db(e, ENTRY_NOT_FOUND))?;
    let mine: Vec<CharacterId> = state
        .db
        .characters_of_player(campaign, player.id)
        .await?
        .iter()
        .map(|character| character.id)
        .collect();
    if !existing.readable_by_player(player.id, &mine) {
        return Err(AppError::NotFound(ENTRY_NOT_FOUND));
    }
    if !existing.editable_by_player(player.id, &mine) {
        return Err(AppError::Forbidden(NOT_YOUR_NOTE));
    }
    Ok(existing)
}

async fn player_journal(
    State(state): State<AppState>,
    Player(player): Player,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<JournalView>> {
    let campaign = approved_campaign(&state, &player, &id).await?;
    Ok(ApiJson(player_view(&state, campaign.id, &player).await?))
}

async fn write_note(
    State(state): State<AppState>,
    Player(player): Player,
    Path(id): Path<String>,
    ApiJson(draft): ApiJson<JournalEntryDraft>,
) -> ApiResult<(StatusCode, ApiJson<JournalView>)> {
    let campaign = approved_campaign(&state, &player, &id).await?.id;
    let draft = checked_note(&state, campaign, &player, draft).await?;
    state
        .db
        .create_journal_entry(NewJournalEntry {
            campaign,
            author: &player,
            by_game_master: false,
            draft: &draft,
        })
        .await
        .map_err(|e| write_error(e, draft.character))?;
    Ok((
        StatusCode::CREATED,
        ApiJson(player_view(&state, campaign, &player).await?),
    ))
}

async fn rewrite_note(
    State(state): State<AppState>,
    Player(player): Player,
    Path((id, entry)): Path<(String, String)>,
    ApiJson(draft): ApiJson<JournalEntryDraft>,
) -> ApiResult<ApiJson<JournalView>> {
    let campaign = approved_campaign(&state, &player, &id).await?.id;
    let existing = own_note(&state, campaign, &player, &entry).await?;
    let draft = checked_note(&state, campaign, &player, draft).await?;
    state
        .db
        .update_journal_entry(campaign, existing.id, &draft)
        .await
        .map_err(|e| write_error(e, draft.character))?;
    Ok(ApiJson(player_view(&state, campaign, &player).await?))
}

async fn remove_note(
    State(state): State<AppState>,
    Player(player): Player,
    Path((id, entry)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<JournalView>> {
    let campaign = approved_campaign(&state, &player, &id).await?.id;
    let existing = own_note(&state, campaign, &player, &entry).await?;
    state
        .db
        .delete_journal_entry(campaign, existing.id)
        .await
        .map_err(|e| AppError::from_db(e, ENTRY_NOT_FOUND))?;
    Ok(ApiJson(player_view(&state, campaign, &player).await?))
}
