//! Habitants du monde : rôle des personnages (PNJ, créatures, modèles),
//! factions, relations entre factions et liens entre personnages. Le MJ voit
//! et modifie tout ; un joueur voit ce que le MJ lui fait connaître.

use std::collections::{HashMap, HashSet};

use axum::Router;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use jdr_core::chronicle::player_chronicle;
use jdr_core::society::{
    BONDS_MAX, FACTIONS_MAX, SocietyInput, check_faction_refs, player_society,
};
use jdr_core::world::player_locations;
use jdr_core::{
    BondDraft, BondId, Campaign, CampaignId, ChangeAction, Character, CharacterId, CharacterRole,
    FactionDraft, FactionId, FactionRelationChange, LocationId, MembershipStatus, TemplateCopies,
    User,
};
use jdr_db::{DbError, NewChange, StoredImage};
use jdr_shared::{Empty, Place, PlayerSocietyView, SocietyCharacter, SocietyView};

use super::campaigns::{CAMPAIGN_NOT_FOUND, owned_campaign};
use super::characters::{CHARACTER_NOT_FOUND, campaign_character, check_role_location};
use super::player::approved_campaign;
use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::{Gm, Player};
use crate::error::{AppError, field_error};
use crate::images::{ImageUpload, UPLOAD_BODY_LIMIT};

pub(crate) const FACTION_NOT_FOUND: &str = "Cette faction n'existe pas ou a été supprimée.";
const BOND_NOT_FOUND: &str = "Ce lien n'existe pas ou a été supprimé.";
const GONE: &str = "Ce personnage n'existe plus, ou c'est un modèle : rechargez la page.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/campaigns/{id}/society", get(get_society))
        .route("/campaigns/{id}/factions", post(create_faction))
        .route(
            "/campaigns/{id}/factions/{faction}",
            put(update_faction).delete(delete_faction),
        )
        .route(
            "/campaigns/{id}/factions/{faction}/emblem",
            put(set_emblem)
                .delete(remove_emblem)
                .layer(DefaultBodyLimit::max(UPLOAD_BODY_LIMIT)),
        )
        .route("/campaigns/{id}/faction-relations", put(set_relation))
        .route("/campaigns/{id}/bonds", post(create_bond))
        .route(
            "/campaigns/{id}/bonds/{bond}",
            put(update_bond).delete(delete_bond),
        )
        .route("/campaigns/{id}/characters/{character}/role", put(set_role))
        .route(
            "/campaigns/{id}/characters/{character}/copies",
            post(copy_template),
        )
        .route("/player/campaigns/{id}/society", get(get_player_society))
}

fn faction_id(raw: &str) -> ApiResult<FactionId> {
    raw.parse()
        .map_err(|_| AppError::NotFound(FACTION_NOT_FOUND))
}

fn bond_id(raw: &str) -> ApiResult<BondId> {
    raw.parse().map_err(|_| AppError::NotFound(BOND_NOT_FOUND))
}

/// Tout ce que le MJ voit des habitants du monde.
pub(crate) async fn society_view(state: &AppState, campaign: CampaignId) -> ApiResult<SocietyView> {
    Ok(SocietyView {
        factions: state.db.factions(campaign).await?,
        relations: state.db.faction_relations(campaign).await?,
        bonds: state.db.bonds(campaign).await?,
        characters: state
            .db
            .characters(campaign)
            .await?
            .iter()
            .map(|entry| SocietyCharacter::from(&entry.character))
            .collect(),
        places: state
            .db
            .locations(campaign)
            .await?
            .into_iter()
            .map(|l| Place {
                id: l.id,
                name: l.name,
            })
            .collect(),
    })
}

/// Noms des personnages de la campagne, pour l'historique.
async fn character_names(
    state: &AppState,
    campaign: CampaignId,
) -> ApiResult<HashMap<CharacterId, String>> {
    Ok(state
        .db
        .characters(campaign)
        .await?
        .into_iter()
        .map(|entry| (entry.character.id, entry.character.name))
        .collect())
}

async fn get_society(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<SocietyView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    Ok(ApiJson(society_view(&state, id).await?))
}

async fn checked_faction(
    state: &AppState,
    campaign: CampaignId,
    draft: FactionDraft,
) -> ApiResult<FactionDraft> {
    let draft = draft.normalized()?;
    check_faction_refs(
        &draft,
        &state.db.living_character_ids(campaign).await?,
        &state.db.location_ids(campaign).await?,
    )?;
    Ok(draft)
}

async fn create_faction(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(draft): ApiJson<FactionDraft>,
) -> ApiResult<(StatusCode, ApiJson<SocietyView>)> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let draft = checked_faction(&state, id, draft).await?;
    let faction = state
        .db
        .create_faction(id, &draft)
        .await
        .map_err(|e| match e {
            DbError::Conflict => AppError::Conflict(format!(
                "Une campagne compte au plus {FACTIONS_MAX} factions."
            )),
            other => AppError::from_db(other, CAMPAIGN_NOT_FOUND),
        })?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::FactionCreated,
            &faction.name,
        ))
        .await;
    Ok((
        StatusCode::CREATED,
        ApiJson(society_view(&state, id).await?),
    ))
}

async fn update_faction(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, faction)): Path<(String, String)>,
    ApiJson(draft): ApiJson<FactionDraft>,
) -> ApiResult<ApiJson<SocietyView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let faction = faction_id(&faction)?;
    let before = state
        .db
        .faction(id, faction)
        .await
        .map_err(|e| AppError::from_db(e, FACTION_NOT_FOUND))?;
    let draft = checked_faction(&state, id, draft).await?;
    let updated = state
        .db
        .update_faction(id, faction, &draft)
        .await
        .map_err(|e| AppError::from_db(e, FACTION_NOT_FOUND))?;
    if updated.draft() != before.draft() {
        state
            .record(NewChange::in_campaign(
                id,
                &gm,
                ChangeAction::FactionUpdated,
                &updated.name,
            ))
            .await;
    }
    Ok(ApiJson(society_view(&state, id).await?))
}

async fn delete_faction(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, faction)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<SocietyView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let faction = faction_id(&faction)?;
    let name = state
        .db
        .delete_faction(id, faction)
        .await
        .map_err(|e| AppError::from_db(e, FACTION_NOT_FOUND))?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::FactionDeleted,
            &name,
        ))
        .await;
    Ok(ApiJson(society_view(&state, id).await?))
}

async fn set_emblem(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, faction)): Path<(String, String)>,
    ImageUpload(image): ImageUpload,
) -> ApiResult<ApiJson<SocietyView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let faction = faction_id(&faction)?;
    let updated = state
        .db
        .set_faction_emblem(id, faction, Some(&image))
        .await
        .map_err(|e| AppError::from_db(e, FACTION_NOT_FOUND))?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::FactionEmblemChanged,
            &updated.name,
        ))
        .await;
    Ok(ApiJson(society_view(&state, id).await?))
}

async fn remove_emblem(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, faction)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<SocietyView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let faction = faction_id(&faction)?;
    let before = state
        .db
        .faction(id, faction)
        .await
        .map_err(|e| AppError::from_db(e, FACTION_NOT_FOUND))?;
    let updated = state
        .db
        .set_faction_emblem(id, faction, None)
        .await
        .map_err(|e| AppError::from_db(e, FACTION_NOT_FOUND))?;
    if before.emblem.is_some() {
        state
            .record(NewChange::in_campaign(
                id,
                &gm,
                ChangeAction::FactionEmblemChanged,
                &updated.name,
            ))
            .await;
    }
    Ok(ApiJson(society_view(&state, id).await?))
}

async fn set_relation(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(change): ApiJson<FactionRelationChange>,
) -> ApiResult<ApiJson<SocietyView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let change = change.normalized()?;
    if let Some(terms) = &change.terms {
        let living = state.db.living_character_ids(id).await?;
        if terms.known_by.iter().any(|c| !living.contains(c)) {
            return Err(field_error("known_by", GONE));
        }
    }
    state
        .db
        .set_faction_relation(id, &change)
        .await
        .map_err(|e| match e {
            DbError::NotFound => field_error(
                "b",
                "Une de ces factions n'existe plus : rechargez la page.",
            ),
            other => other.into(),
        })?;
    let factions: HashMap<FactionId, String> = state
        .db
        .factions(id)
        .await?
        .into_iter()
        .map(|f| (f.id, f.name))
        .collect();
    let subject = format!(
        "{} – {}",
        factions.get(&change.a).map_or("?", String::as_str),
        factions.get(&change.b).map_or("?", String::as_str)
    );
    let detail = match &change.terms {
        Some(terms) => terms.standing.label().to_owned(),
        None => "relation retirée".to_owned(),
    };
    state
        .record(
            NewChange::in_campaign(id, &gm, ChangeAction::FactionRelationChanged, &subject)
                .with_detail(&detail),
        )
        .await;
    Ok(ApiJson(society_view(&state, id).await?))
}

async fn checked_bond(
    state: &AppState,
    campaign: CampaignId,
    draft: BondDraft,
) -> ApiResult<BondDraft> {
    let draft = draft.normalized()?;
    let living = state.db.living_character_ids(campaign).await?;
    if !living.contains(&draft.from) {
        return Err(field_error("from", GONE));
    }
    if !living.contains(&draft.to) {
        return Err(field_error("to", GONE));
    }
    Ok(draft)
}

const SAME_BOND: &str = "Ces deux personnages ont déjà un lien de ce genre : modifiez-le plutôt.";

async fn record_bond(
    state: &AppState,
    gm: &User,
    campaign: CampaignId,
    action: ChangeAction,
    draft: &BondDraft,
) -> ApiResult<()> {
    let names = character_names(state, campaign).await?;
    let subject = format!(
        "{} → {}",
        names.get(&draft.from).map_or("?", String::as_str),
        names.get(&draft.to).map_or("?", String::as_str)
    );
    state
        .record(
            NewChange::in_campaign(campaign, gm, action, &subject).with_detail(draft.kind.label()),
        )
        .await;
    Ok(())
}

async fn create_bond(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(draft): ApiJson<BondDraft>,
) -> ApiResult<(StatusCode, ApiJson<SocietyView>)> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let draft = checked_bond(&state, id, draft).await?;
    if state.db.bonds(id).await?.len() >= BONDS_MAX {
        return Err(AppError::Conflict(format!(
            "Une campagne compte au plus {BONDS_MAX} liens entre personnages."
        )));
    }
    state
        .db
        .create_bond(id, &draft)
        .await
        .map_err(|e| match e {
            DbError::Conflict => AppError::Conflict(SAME_BOND.into()),
            other => AppError::from_db(other, CAMPAIGN_NOT_FOUND),
        })?;
    record_bond(&state, &gm, id, ChangeAction::BondCreated, &draft).await?;
    Ok((
        StatusCode::CREATED,
        ApiJson(society_view(&state, id).await?),
    ))
}

async fn update_bond(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, bond)): Path<(String, String)>,
    ApiJson(draft): ApiJson<BondDraft>,
) -> ApiResult<ApiJson<SocietyView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let bond = bond_id(&bond)?;
    let before = state
        .db
        .bonds(id)
        .await?
        .into_iter()
        .find(|b| b.id == bond)
        .ok_or(AppError::NotFound(BOND_NOT_FOUND))?;
    let draft = checked_bond(&state, id, draft).await?;
    state
        .db
        .update_bond(id, bond, &draft)
        .await
        .map_err(|e| match e {
            DbError::Conflict => AppError::Conflict(SAME_BOND.into()),
            other => AppError::from_db(other, BOND_NOT_FOUND),
        })?;
    if before.draft != draft {
        record_bond(&state, &gm, id, ChangeAction::BondUpdated, &draft).await?;
    }
    Ok(ApiJson(society_view(&state, id).await?))
}

async fn delete_bond(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, bond)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<SocietyView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let bond = bond_id(&bond)?;
    let before = state
        .db
        .bonds(id)
        .await?
        .into_iter()
        .find(|b| b.id == bond)
        .ok_or(AppError::NotFound(BOND_NOT_FOUND))?;
    state
        .db
        .delete_bond(id, bond)
        .await
        .map_err(|e| AppError::from_db(e, BOND_NOT_FOUND))?;
    record_bond(&state, &gm, id, ChangeAction::BondDeleted, &before.draft).await?;
    Ok(ApiJson(society_view(&state, id).await?))
}

/// Change le genre d'un personnage, en fait un modèle, le fait connaître des
/// joueurs, le place dans un lieu, ou règle sa manière de jouer.
async fn set_role(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, character)): Path<(String, String)>,
    ApiJson(role): ApiJson<CharacterRole>,
) -> ApiResult<ApiJson<Character>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let character = campaign_character(&state, id, &character).await?;
    let role = role.normalized()?;
    check_role_location(&state, id, &role).await?;
    let updated = state
        .db
        .set_character_role(id, character.id, &role)
        .await
        .map_err(|e| AppError::from_db(e, CHARACTER_NOT_FOUND))?;
    if updated.role != character.role {
        state
            .record(
                NewChange::in_campaign(id, &gm, ChangeAction::CharacterRoleChanged, &updated.name)
                    .with_detail(updated.role.kind.label()),
            )
            .await;
    }
    if character.owner.is_some() && updated.owner.is_none() {
        state
            .record(NewChange::in_campaign(
                id,
                &gm,
                ChangeAction::CharacterUnassigned,
                &updated.name,
            ))
            .await;
    }
    Ok(ApiJson(updated))
}

/// Crée des personnages semblables à un autre : fiche, portrait,
/// statistiques, compétences, inventaire et manière de jouer.
async fn copy_template(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, character)): Path<(String, String)>,
    ApiJson(copies): ApiJson<TemplateCopies>,
) -> ApiResult<(StatusCode, ApiJson<Vec<Character>>)> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let model = campaign_character(&state, id, &character).await?;
    let copies = copies.normalized()?;
    let created = state
        .db
        .copy_template(id, model.id, &copies)
        .await
        .map_err(|e| AppError::from_db(e, CHARACTER_NOT_FOUND))?;
    tracing::info!(campaign = %id, model = %model.id, count = created.len(), "personnages créés d'après un modèle");
    for character in &created {
        state
            .record(
                NewChange::in_campaign(id, &gm, ChangeAction::TemplateCopied, &character.name)
                    .with_detail(&model.name),
            )
            .await;
    }
    Ok((StatusCode::CREATED, ApiJson(created)))
}

/// Ce qu'un joueur accepté sait des habitants du monde et de son histoire.
pub(crate) async fn player_society_view(
    state: &AppState,
    campaign: &Campaign,
    player: &User,
) -> ApiResult<PlayerSocietyView> {
    let id = campaign.id;
    let characters: Vec<Character> = state
        .db
        .characters(id)
        .await?
        .into_iter()
        .map(|entry| entry.character)
        .collect();
    let own: HashSet<CharacterId> = characters
        .iter()
        .filter(|c| c.owner == Some(player.id))
        .map(|c| c.id)
        .collect();
    let party: HashSet<CharacterId> = if campaign.access.players_see_party {
        characters
            .iter()
            .filter(|c| c.owner.is_some())
            .map(|c| c.id)
            .collect()
    } else {
        own.clone()
    };
    let places = player_locations(&state.db.locations(id).await?);
    let revealed: HashSet<LocationId> = places.iter().map(|l| l.id).collect();
    let factions = state.db.factions(id).await?;
    let relations = state.db.faction_relations(id).await?;
    let bonds = state.db.bonds(id).await?;
    let society = player_society(&SocietyInput {
        factions: &factions,
        relations: &relations,
        bonds: &bonds,
        characters: &characters,
        own: &own,
        party: &party,
        revealed_locations: &revealed,
    });
    let known_factions: HashSet<FactionId> = society.factions.iter().map(|f| f.id).collect();
    let known_characters: HashSet<CharacterId> = society.characters.iter().map(|c| c.id).collect();
    let events = player_chronicle(
        &state.db.world_events(id).await?,
        &known_factions,
        &revealed,
        &known_characters,
    );
    Ok(PlayerSocietyView {
        society,
        events,
        places: places
            .into_iter()
            .map(|l| Place {
                id: l.id,
                name: l.name,
            })
            .collect(),
    })
}

async fn get_player_society(
    State(state): State<AppState>,
    Player(player): Player,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<PlayerSocietyView>> {
    let campaign = approved_campaign(&state, &player, &id).await?;
    Ok(ApiJson(
        player_society_view(&state, &campaign, &player).await?,
    ))
}

/// Emblème d'une faction connue, ou portrait d'un PNJ connu du joueur.
pub(crate) async fn player_sees_society_image(
    state: &AppState,
    image: &StoredImage,
    player: &User,
) -> ApiResult<bool> {
    if state.db.membership(image.campaign_id, player.id).await? != Some(MembershipStatus::Approved)
    {
        return Ok(false);
    }
    let campaign = match state.db.campaign(image.campaign_id).await {
        Ok(campaign) => campaign,
        Err(DbError::NotFound) => return Ok(false),
        Err(other) => return Err(other.into()),
    };
    let view = player_society_view(state, &campaign, player).await?;
    Ok(view.images().contains(&image.id))
}
