//! Magie, états et règles personnalisées : écoles et sorts, états, magie et
//! états de chaque personnage, et lancer d'un sort (par le MJ ou par le
//! joueur à qui le personnage est confié).

use axum::Router;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use jdr_core::magic::{
    CharacterMagic, SCHOOLS_MAX, SPELLS_MAX, SchoolDraft, Spell, SpellDraft, magic_view,
    spell_access, spell_roll,
};
use jdr_core::rules::{CharacterRecord, RuleBook};
use jdr_core::states::{CharacterState, STATES_MAX, StateDraft, check_character_states};
use jdr_core::{CampaignId, ChangeAction, Character, RollDraft, SchoolId, SpellId, StateId, User};
use jdr_db::{DbError, NewChange};
use jdr_shared::{CharacterRulesView, DiceRollView, Empty, MagicCatalogView, SpellCast};

use super::campaigns::{CAMPAIGN_NOT_FOUND, owned_campaign};
use super::characters::{CHARACTER_NOT_FOUND, campaign_character};
use super::dice::roll_and_record;
use super::player::approved_campaign;
use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::{Gm, Player};
use crate::error::AppError;
use crate::images::{ImageUpload, UPLOAD_BODY_LIMIT};

const SCHOOL_NOT_FOUND: &str = "Cette école de magie n'existe pas ou a été supprimée.";
const SPELL_NOT_FOUND: &str = "Ce sort n'existe pas ou a été supprimé.";
const STATE_NOT_FOUND: &str = "Cet état n'existe pas ou a été supprimé.";
const REFERENCE_GONE: &str =
    "L'échelle ou la statistique choisie a été supprimée entre-temps : rechargez la page.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/campaigns/{id}/magic", get(get_catalog))
        .route("/campaigns/{id}/magic/schools", post(create_school))
        .route("/campaigns/{id}/magic/schools/seed", post(seed_schools))
        .route(
            "/campaigns/{id}/magic/schools/{school}",
            put(update_school).delete(delete_school),
        )
        .route(
            "/campaigns/{id}/magic/schools/{school}/image",
            put(set_school_image)
                .delete(remove_school_image)
                .layer(DefaultBodyLimit::max(UPLOAD_BODY_LIMIT)),
        )
        .route("/campaigns/{id}/magic/spells", post(create_spell))
        .route(
            "/campaigns/{id}/magic/spells/{spell}",
            put(update_spell).delete(delete_spell),
        )
        .route("/campaigns/{id}/states", post(create_state))
        .route("/campaigns/{id}/states/seed", post(seed_states))
        .route(
            "/campaigns/{id}/states/{state}",
            put(update_state).delete(delete_state),
        )
        .route(
            "/campaigns/{id}/characters/{character}/rules",
            get(get_character_rules),
        )
        .route(
            "/campaigns/{id}/characters/{character}/magic",
            put(set_character_magic),
        )
        .route(
            "/campaigns/{id}/characters/{character}/states",
            put(set_character_states),
        )
        .route(
            "/campaigns/{id}/characters/{character}/spells/{spell}/cast",
            post(gm_cast),
        )
        .route(
            "/player/campaigns/{id}/characters/{character}/spells/{spell}/cast",
            post(player_cast),
        )
}

async fn book(state: &AppState, campaign: CampaignId) -> ApiResult<RuleBook> {
    state
        .db
        .rule_book(campaign)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))
}

async fn catalog_view(state: &AppState, campaign: CampaignId) -> ApiResult<MagicCatalogView> {
    let (school_usage, spell_usage) = state.db.magic_usage(campaign).await?;
    Ok(MagicCatalogView {
        book: book(state, campaign).await?,
        school_usage,
        spell_usage,
        state_usage: state.db.state_usage(campaign).await?,
    })
}

fn parse<T: std::str::FromStr>(raw: &str, missing: &'static str) -> ApiResult<T> {
    raw.parse().map_err(|_| AppError::NotFound(missing))
}

async fn get_catalog(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<MagicCatalogView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    Ok(ApiJson(catalog_view(&state, id).await?))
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

// --- Écoles ---

async fn checked_school(
    state: &AppState,
    campaign: CampaignId,
    draft: SchoolDraft,
) -> ApiResult<SchoolDraft> {
    let draft = draft.normalized()?;
    let book = book(state, campaign).await?;
    draft.check_references(&book.catalog())?;
    Ok(draft)
}

async fn create_school(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(draft): ApiJson<SchoolDraft>,
) -> ApiResult<(StatusCode, ApiJson<MagicCatalogView>)> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let draft = checked_school(&state, id, draft).await?;
    let created = state
        .db
        .create_school(id, &draft)
        .await
        .map_err(|e| match e {
            DbError::Conflict => AppError::Conflict(format!(
                "Une campagne compte {SCHOOLS_MAX} écoles de magie au plus, ou l'échelle \
                 choisie a été supprimée entre-temps."
            )),
            other => AppError::from_db(other, CAMPAIGN_NOT_FOUND),
        })?;
    record(&state, id, &gm, ChangeAction::SchoolCreated, &created.name).await;
    Ok((
        StatusCode::CREATED,
        ApiJson(catalog_view(&state, id).await?),
    ))
}

async fn seed_schools(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<MagicCatalogView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let added = state
        .db
        .seed_schools(id)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    if added == 0 {
        return Err(AppError::Conflict(
            "La campagne a déjà des écoles de magie : les écoles de départ ne s'ajoutent qu'à \
             une liste vide."
                .into(),
        ));
    }
    record(
        &state,
        id,
        &gm,
        ChangeAction::SchoolsSeeded,
        &format!("{added} écoles"),
    )
    .await;
    Ok(ApiJson(catalog_view(&state, id).await?))
}

async fn update_school(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, school)): Path<(String, String)>,
    ApiJson(draft): ApiJson<SchoolDraft>,
) -> ApiResult<ApiJson<MagicCatalogView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let school: SchoolId = parse(&school, SCHOOL_NOT_FOUND)?;
    let draft = checked_school(&state, id, draft).await?;
    let updated = state
        .db
        .update_school(id, school, &draft)
        .await
        .map_err(|e| match e {
            DbError::Conflict => AppError::Conflict(REFERENCE_GONE.into()),
            other => AppError::from_db(other, SCHOOL_NOT_FOUND),
        })?;
    record(&state, id, &gm, ChangeAction::SchoolUpdated, &updated.name).await;
    Ok(ApiJson(catalog_view(&state, id).await?))
}

async fn delete_school(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, school)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<MagicCatalogView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let school: SchoolId = parse(&school, SCHOOL_NOT_FOUND)?;
    let deleted = state
        .db
        .delete_school(id, school)
        .await
        .map_err(|e| AppError::from_db(e, SCHOOL_NOT_FOUND))?;
    record(&state, id, &gm, ChangeAction::SchoolDeleted, &deleted.name).await;
    Ok(ApiJson(catalog_view(&state, id).await?))
}

async fn set_school_image(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, school)): Path<(String, String)>,
    ImageUpload(image): ImageUpload,
) -> ApiResult<ApiJson<MagicCatalogView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let school: SchoolId = parse(&school, SCHOOL_NOT_FOUND)?;
    let updated = state
        .db
        .set_school_image(id, school, Some(&image))
        .await
        .map_err(|e| AppError::from_db(e, SCHOOL_NOT_FOUND))?;
    state
        .record(
            NewChange::in_campaign(id, &gm, ChangeAction::SchoolUpdated, &updated.name)
                .with_detail("illustration changée"),
        )
        .await;
    Ok(ApiJson(catalog_view(&state, id).await?))
}

async fn remove_school_image(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, school)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<MagicCatalogView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let school: SchoolId = parse(&school, SCHOOL_NOT_FOUND)?;
    let updated = state
        .db
        .set_school_image(id, school, None)
        .await
        .map_err(|e| AppError::from_db(e, SCHOOL_NOT_FOUND))?;
    state
        .record(
            NewChange::in_campaign(id, &gm, ChangeAction::SchoolUpdated, &updated.name)
                .with_detail("illustration retirée"),
        )
        .await;
    Ok(ApiJson(catalog_view(&state, id).await?))
}

// --- Sorts ---

fn spell_conflict(e: DbError) -> AppError {
    match e {
        DbError::Conflict => AppError::Conflict(format!(
            "Une campagne compte {SPELLS_MAX} sorts au plus, ou l'école choisie a été supprimée \
             entre-temps."
        )),
        other => AppError::from_db(other, SPELL_NOT_FOUND),
    }
}

async fn create_spell(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(draft): ApiJson<SpellDraft>,
) -> ApiResult<(StatusCode, ApiJson<MagicCatalogView>)> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let book = book(&state, id).await?;
    let spell = draft.validated(SpellId::new(), &book.catalog())?;
    let created = state
        .db
        .create_spell(id, &spell)
        .await
        .map_err(spell_conflict)?;
    record(&state, id, &gm, ChangeAction::SpellCreated, &created.name).await;
    Ok((
        StatusCode::CREATED,
        ApiJson(catalog_view(&state, id).await?),
    ))
}

async fn update_spell(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, spell)): Path<(String, String)>,
    ApiJson(draft): ApiJson<SpellDraft>,
) -> ApiResult<ApiJson<MagicCatalogView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let spell: SpellId = parse(&spell, SPELL_NOT_FOUND)?;
    let book = book(&state, id).await?;
    let spell = draft.validated(spell, &book.catalog())?;
    let updated = state
        .db
        .update_spell(id, &spell)
        .await
        .map_err(spell_conflict)?;
    record(&state, id, &gm, ChangeAction::SpellUpdated, &updated.name).await;
    Ok(ApiJson(catalog_view(&state, id).await?))
}

async fn delete_spell(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, spell)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<MagicCatalogView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let spell: SpellId = parse(&spell, SPELL_NOT_FOUND)?;
    let deleted = state
        .db
        .delete_spell(id, spell)
        .await
        .map_err(|e| AppError::from_db(e, SPELL_NOT_FOUND))?;
    record(&state, id, &gm, ChangeAction::SpellDeleted, &deleted.name).await;
    Ok(ApiJson(catalog_view(&state, id).await?))
}

// --- États ---

async fn create_state(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(draft): ApiJson<StateDraft>,
) -> ApiResult<(StatusCode, ApiJson<MagicCatalogView>)> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let sheet = state.db.stat_sheet(id).await?;
    let definition = draft.validated(StateId::new(), &sheet)?;
    let created = state
        .db
        .create_state(id, &definition)
        .await
        .map_err(|e| match e {
            DbError::Conflict => {
                AppError::Conflict(format!("Une campagne compte {STATES_MAX} états au plus."))
            }
            other => AppError::from_db(other, CAMPAIGN_NOT_FOUND),
        })?;
    record(&state, id, &gm, ChangeAction::StateCreated, &created.name).await;
    Ok((
        StatusCode::CREATED,
        ApiJson(catalog_view(&state, id).await?),
    ))
}

async fn seed_states(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<MagicCatalogView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let added = state
        .db
        .seed_states(id)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    if added == 0 {
        return Err(AppError::Conflict(
            "La campagne a déjà des états : les états de départ ne s'ajoutent qu'à une liste \
             vide."
                .into(),
        ));
    }
    record(
        &state,
        id,
        &gm,
        ChangeAction::StatesSeeded,
        &format!("{added} états"),
    )
    .await;
    Ok(ApiJson(catalog_view(&state, id).await?))
}

async fn update_state(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, which)): Path<(String, String)>,
    ApiJson(draft): ApiJson<StateDraft>,
) -> ApiResult<ApiJson<MagicCatalogView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let which: StateId = parse(&which, STATE_NOT_FOUND)?;
    let sheet = state.db.stat_sheet(id).await?;
    let definition = draft.validated(which, &sheet)?;
    let updated = state
        .db
        .update_state(id, which, &definition.draft())
        .await
        .map_err(|e| AppError::from_db(e, STATE_NOT_FOUND))?;
    record(&state, id, &gm, ChangeAction::StateUpdated, &updated.name).await;
    Ok(ApiJson(catalog_view(&state, id).await?))
}

async fn delete_state(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, which)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<MagicCatalogView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let which: StateId = parse(&which, STATE_NOT_FOUND)?;
    let deleted = state
        .db
        .delete_state(id, which)
        .await
        .map_err(|e| AppError::from_db(e, STATE_NOT_FOUND))?;
    record(&state, id, &gm, ChangeAction::StateDeleted, &deleted.name).await;
    Ok(ApiJson(catalog_view(&state, id).await?))
}

// --- Personnages ---

async fn record_of(
    state: &AppState,
    book: &RuleBook,
    character: &Character,
) -> ApiResult<CharacterRecord> {
    state
        .db
        .character_record(book, character)
        .await
        .map_err(|e| AppError::from_db(e, CHARACTER_NOT_FOUND))
}

/// Magie, états et progression d'un personnage, vus par le MJ.
async fn rules_view(state: &AppState, character: &Character) -> ApiResult<CharacterRulesView> {
    let book = book(state, character.campaign_id).await?;
    let record = record_of(state, &book, character).await?;
    let facts = record.facts(&book);
    Ok(CharacterRulesView {
        view: magic_view(&book.spells, &record.magic.spells, &facts),
        progress: facts.progress_lines(),
        magic: record.magic.clone(),
        states: record.states.clone(),
    })
}

async fn get_character_rules(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, character)): Path<(String, String)>,
) -> ApiResult<ApiJson<CharacterRulesView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let character = campaign_character(&state, id, &character).await?;
    Ok(ApiJson(rules_view(&state, &character).await?))
}

async fn set_character_magic(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, character)): Path<(String, String)>,
    ApiJson(magic): ApiJson<CharacterMagic>,
) -> ApiResult<ApiJson<CharacterRulesView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let character = campaign_character(&state, id, &character).await?;
    let book = book(&state, id).await?;
    let magic = magic.validated(&book.catalog(), &book.spells)?;
    state
        .db
        .set_character_magic(id, character.id, &magic)
        .await
        .map_err(|e| AppError::from_db(e, CHARACTER_NOT_FOUND))?;
    record(
        &state,
        id,
        &gm,
        ChangeAction::CharacterMagicChanged,
        &character.name,
    )
    .await;
    Ok(ApiJson(rules_view(&state, &character).await?))
}

async fn set_character_states(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, character)): Path<(String, String)>,
    ApiJson(states): ApiJson<Vec<CharacterState>>,
) -> ApiResult<ApiJson<CharacterRulesView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let character = campaign_character(&state, id, &character).await?;
    let catalog = state.db.states(id).await?;
    let states = check_character_states(states, &catalog)?;
    state
        .db
        .set_character_states(id, character.id, &states)
        .await
        .map_err(|e| AppError::from_db(e, CHARACTER_NOT_FOUND))?;
    record(
        &state,
        id,
        &gm,
        ChangeAction::CharacterStatesChanged,
        &character.name,
    )
    .await;
    Ok(ApiJson(rules_view(&state, &character).await?))
}

// --- Lancer d'un sort ---

/// Le lancer du jet d'un sort pour un personnage. `enforce` : le personnage
/// doit pouvoir lancer le sort (pour un joueur ; le MJ lance ce qu'il veut).
async fn cast(
    state: &AppState,
    roller: &User,
    character: &Character,
    spell: &str,
    visibility: jdr_core::RollVisibility,
    enforce: bool,
) -> ApiResult<DiceRollView> {
    let spell: SpellId = parse(spell, SPELL_NOT_FOUND)?;
    let book = book(state, character.campaign_id).await?;
    let spell: &Spell = book
        .spells
        .iter()
        .find(|s| s.id == spell)
        .ok_or(AppError::NotFound(SPELL_NOT_FOUND))?;
    let record = record_of(state, &book, character).await?;
    let facts = record.facts(&book);
    if enforce {
        let known = record.magic.spells.iter().any(|s| s.spell == spell.id);
        let access = spell_access(spell, known, &facts);
        if !access.usable {
            return Err(AppError::Conflict(format!(
                "{} ne peut pas lancer « {} » : {}",
                character.name,
                spell.name,
                access.reasons.join(" ")
            )));
        }
    }
    let Some((expression, _missing)) = spell_roll(spell, &facts) else {
        return Err(AppError::Conflict(format!(
            "« {} » n'a pas de jet : le MJ en décrit l'effet.",
            spell.name
        )));
    };
    // Système hybride : le lancer résolu trahirait des valeurs internes ;
    // les joueurs n'en verront que la formule écrite et le total.
    let shown = (book.sheet.internal_values)
        .then(|| {
            spell
                .roll
                .as_ref()
                .map(|formula| book.catalog().render_formula(formula))
        })
        .flatten();
    let label = if spell.icon.is_empty() {
        spell.name.clone()
    } else {
        format!("{} {}", spell.icon, spell.name)
    };
    let (draft, expression) = RollDraft {
        expression,
        label,
        visibility,
        character: Some(character.id),
    }
    .normalized()?;
    roll_and_record(
        state,
        character.campaign_id,
        roller,
        Some(character),
        &draft,
        &expression,
        shown.as_deref(),
    )
    .await
}

async fn gm_cast(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, character, spell)): Path<(String, String, String)>,
    ApiJson(request): ApiJson<SpellCast>,
) -> ApiResult<(StatusCode, ApiJson<DiceRollView>)> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let character = campaign_character(&state, id, &character).await?;
    let view = cast(&state, &gm, &character, &spell, request.visibility, false).await?;
    Ok((StatusCode::CREATED, ApiJson(view)))
}

async fn player_cast(
    State(state): State<AppState>,
    Player(player): Player,
    Path((id, character, spell)): Path<(String, String, String)>,
    ApiJson(request): ApiJson<SpellCast>,
) -> ApiResult<(StatusCode, ApiJson<DiceRollView>)> {
    let campaign = approved_campaign(&state, &player, &id).await?;
    let character = campaign_character(&state, campaign.id, &character).await?;
    if character.owner != Some(player.id) {
        return Err(AppError::Forbidden("Ce personnage ne vous est pas confié."));
    }
    if request.visibility == jdr_core::RollVisibility::Private {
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
    let view = cast(
        &state,
        &player,
        &character,
        &spell,
        request.visibility,
        true,
    )
    .await?;
    Ok((StatusCode::CREATED, ApiJson(view)))
}
