//! Espace du joueur : ses campagnes, ce qu'il a le droit d'en voir, et ses
//! personnages.

use std::collections::HashMap;

use axum::Router;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use jdr_core::abilities::{ability_lines, merge_player_abilities};
use jdr_core::inventory::{
    check_inventory, equipment_effects, granted_lines, inventory_lines, merge_player_inventory,
};
use jdr_core::magic::magic_view;
use jdr_core::rules::RuleBook;
use jdr_core::states::state_badges;
use jdr_core::{
    AbilityLine, Campaign, CampaignId, ChangeAction, Character, CharacterDraft, CharacterId,
    EquipmentSlot, InventoryEntryDraft, InventoryEntryId, ItemRules, MembershipStatus,
    PlayerAbility, PlayerInventoryEntry, SheetField, SheetFields, User, UserId,
};
use jdr_db::{DbError, NewChange};
use jdr_shared::{
    CharacterCard, Empty, OwnCharacter, PartyMember, PlayerCampaignView, ProfileUpdate,
};

use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::Player;
use crate::error::AppError;
use crate::images::{ImageUpload, UPLOAD_BODY_LIMIT};

const NOT_A_MEMBER: &str = "Vous ne faites pas partie de cette campagne.";
const BANNED: &str = "Le maître du jeu vous a retiré l'accès à cette campagne.";
const NOT_YET_APPROVED: &str = "Le maître du jeu n'a pas encore accepté votre demande.";
const CHARACTER_NOT_YOURS: &str = "Ce personnage ne vous est pas confié.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/player/campaigns", get(my_campaigns))
        .route("/player/campaigns/{id}", get(my_campaign))
        .route("/player/campaigns/{id}/leave", post(leave_campaign))
        .route(
            "/player/campaigns/{id}/characters/{character}",
            put(edit_character),
        )
        .route(
            "/player/campaigns/{id}/characters/{character}/abilities",
            put(choose_abilities),
        )
        .route(
            "/player/campaigns/{id}/characters/{character}/inventory",
            put(arrange_inventory),
        )
        .route(
            "/player/campaigns/{id}/characters/{character}/inventory/{entry}/use",
            post(use_charge),
        )
        .route(
            "/player/campaigns/{id}/characters/{character}/claim",
            post(claim_character),
        )
        .route(
            "/player/campaigns/{id}/characters/{character}/release",
            post(release_character),
        )
        .route(
            "/player/campaigns/{id}/characters/{character}/portrait",
            put(set_portrait)
                .delete(remove_portrait)
                .layer(DefaultBodyLimit::max(UPLOAD_BODY_LIMIT)),
        )
}

/// Ce que le joueur voit d'une campagne, selon l'état de sa demande.
///
/// Construit champ par champ : les notes du MJ (campagne et personnages) et
/// le code d'accès n'y figurent jamais. Les détails (séances, personnages,
/// groupe) ne sont donnés qu'à un joueur accepté, et seulement si `detail`
/// (page de la campagne ; la liste des campagnes s'en passe).
pub(crate) async fn player_view(
    state: &AppState,
    campaign: Campaign,
    player: &User,
    membership: MembershipStatus,
    detail: bool,
) -> ApiResult<PlayerCampaignView> {
    let gm = state.db.campaign_gm(campaign.id).await?;
    let mut view = PlayerCampaignView {
        id: campaign.id,
        name: campaign.name,
        universe: campaign.universe,
        status: campaign.status,
        public_description: campaign.public_description,
        gm_name: gm.display_name,
        membership,
        illustration: campaign.illustration,
        live_session: None,
        next_session: None,
        my_characters: Vec::new(),
        party: None,
        available_characters: None,
        can_choose_characters: false,
        can_edit_characters: false,
        editable_fields: SheetFields::empty(),
        ability_choices: Vec::new(),
        equipment_slots: Vec::new(),
        ambiance: None,
    };
    if !detail || membership != MembershipStatus::Approved {
        return Ok(view);
    }

    let id = campaign.id;
    let access = campaign.access;
    view.live_session = state.db.live_session(id).await?.map(Into::into);
    view.next_session = state.db.next_session(id).await?.map(Into::into);
    view.ambiance = state.db.ambiance(id).await?;
    let mine = state.db.characters_of_player(id, player.id).await?;
    if access.players_choose_characters && mine.is_empty() {
        let free = state.db.unassigned_characters(id).await?;
        view.available_characters = Some(free.iter().map(CharacterCard::from).collect());
    }
    if access.players_see_party {
        view.party = Some(party(state, id).await?);
    }
    let rules = CharacterRules::of(state, id).await?;
    let mut my_characters = Vec::with_capacity(mine.len());
    for character in mine {
        my_characters.push(rules.own_character(state, character).await?);
    }
    view.my_characters = my_characters;
    view.can_choose_characters = access.players_choose_characters;
    view.editable_fields = access.editable_fields();
    view.can_edit_characters = !view.editable_fields.is_empty();
    if view.editable_fields.contains(SheetField::Abilities) {
        view.ability_choices = rules
            .book
            .abilities
            .iter()
            .filter(|ability| ability.open_to_players)
            .map(AbilityLine::of)
            .collect();
    }
    view.equipment_slots = rules.slots;
    Ok(view)
}

/// Ce qu'il faut pour montrer un personnage à son joueur : les règles de la
/// campagne (statistiques, compétences, magie, objets, états) et les
/// emplacements d'équipement.
struct CharacterRules {
    book: RuleBook,
    slots: Vec<EquipmentSlot>,
}

impl CharacterRules {
    async fn of(state: &AppState, campaign: CampaignId) -> ApiResult<Self> {
        Ok(Self {
            book: state.db.rule_book(campaign).await?,
            slots: state.db.equipment_slots(campaign).await?,
        })
    }

    /// Un personnage tel que le voit son joueur : sa fiche, le rang de chacune
    /// de ses statistiques (équipement et états compris), ses compétences et
    /// leur maîtrise, son inventaire, sa magie et ses états ; jamais les notes
    /// du MJ ni les valeurs internes.
    async fn own_character(
        &self,
        state: &AppState,
        character: Character,
    ) -> ApiResult<OwnCharacter> {
        let book = &self.book;
        let record = state.db.character_record(book, &character).await?;
        let inventory = state
            .db
            .inventory(character.campaign_id, character.id)
            .await?;
        let effects = equipment_effects(
            book.item_rules(),
            inventory
                .iter()
                .filter(|entry| entry.slot.is_some())
                .map(Into::into),
        );
        let facts = record.facts(book);
        let mut magic = magic_view(&book.spells, &record.magic.spells, &facts);
        if book.sheet.internal_values {
            // Le lancer résolu trahirait les valeurs internes.
            for spell in &mut magic.spells {
                spell.resolved = None;
            }
        }
        let mut own = OwnCharacter::from(character);
        own.stats = book.sheet.lines_with(&record.stats, &record.bonuses);
        own.abilities = ability_lines(&book.abilities, &book.sheet, &record.abilities);
        own.granted_abilities = granted_lines(&book.abilities, &record.abilities, &effects);
        own.inventory = inventory_lines(
            book.item_rules(),
            &book.sheet.stats,
            &book.abilities,
            &inventory,
        );
        own.magic = magic;
        own.states = state_badges(&book.states, &record.states);
        Ok(own)
    }
}

async fn own_character(state: &AppState, character: Character) -> ApiResult<OwnCharacter> {
    CharacterRules::of(state, character.campaign_id)
        .await?
        .own_character(state, character)
        .await
}

/// Les joueurs acceptés et les personnages qui leur sont confiés.
async fn party(state: &AppState, campaign: CampaignId) -> ApiResult<Vec<PartyMember>> {
    let mut by_owner: HashMap<UserId, Vec<CharacterCard>> = HashMap::new();
    for entry in state.db.characters(campaign).await? {
        if let Some(owner) = entry.character.owner {
            by_owner
                .entry(owner)
                .or_default()
                .push(CharacterCard::from(&entry.character));
        }
    }
    Ok(state
        .db
        .approved_players(campaign)
        .await?
        .into_iter()
        .map(|(id, name)| PartyMember {
            name,
            characters: by_owner.remove(&id).unwrap_or_default(),
        })
        .collect())
}

/// Ce que le joueur voit de la campagne, s'il en est membre et n'en est pas
/// exclu : sert à décider s'il peut télécharger une image.
pub(crate) async fn visible_view(
    state: &AppState,
    campaign: CampaignId,
    player: &User,
) -> ApiResult<Option<PlayerCampaignView>> {
    let Some(status) = state.db.membership(campaign, player.id).await? else {
        return Ok(None);
    };
    if status == MembershipStatus::Banned {
        return Ok(None);
    }
    let campaign = state
        .db
        .campaign(campaign)
        .await
        .map_err(|e| AppError::from_db(e, NOT_A_MEMBER))?;
    Ok(Some(
        player_view(state, campaign, player, status, true).await?,
    ))
}

/// Campagne dont le joueur est membre (exclusions comprises : à lui de le
/// savoir, mais il n'en voit rien de plus).
async fn joined_campaign(
    state: &AppState,
    player: &User,
    raw_id: &str,
) -> ApiResult<(Campaign, MembershipStatus)> {
    let id: CampaignId = raw_id
        .parse()
        .map_err(|_| AppError::NotFound(NOT_A_MEMBER))?;
    let Some(status) = state.db.membership(id, player.id).await? else {
        return Err(AppError::NotFound(NOT_A_MEMBER));
    };
    let campaign = state
        .db
        .campaign(id)
        .await
        .map_err(|e| AppError::from_db(e, NOT_A_MEMBER))?;
    Ok((campaign, status))
}

/// Campagne dont le joueur est un membre accepté.
pub(crate) async fn approved_campaign(
    state: &AppState,
    player: &User,
    raw_id: &str,
) -> ApiResult<Campaign> {
    match joined_campaign(state, player, raw_id).await? {
        (campaign, MembershipStatus::Approved) => Ok(campaign),
        (_, MembershipStatus::Banned) => Err(AppError::Forbidden(BANNED)),
        _ => Err(AppError::Forbidden(NOT_YET_APPROVED)),
    }
}

/// Personnage de la campagne désigné dans l'adresse.
async fn campaign_character(
    state: &AppState,
    campaign: CampaignId,
    raw_id: &str,
) -> ApiResult<Character> {
    const NOT_FOUND: &str = "Ce personnage n'existe pas ou n'est plus dans la campagne.";
    let id: CharacterId = raw_id.parse().map_err(|_| AppError::NotFound(NOT_FOUND))?;
    state
        .db
        .character(campaign, id)
        .await
        .map_err(|e| AppError::from_db(e, NOT_FOUND))
}

/// Personnage confié à ce joueur, qu'il a le droit de modifier, et les champs
/// de la fiche que le MJ lui ouvre.
async fn editable_character(
    state: &AppState,
    player: &User,
    raw_campaign: &str,
    raw_character: &str,
) -> ApiResult<(Character, SheetFields)> {
    let campaign = approved_campaign(state, player, raw_campaign).await?;
    let fields = campaign.access.editable_fields();
    if fields.is_empty() {
        return Err(AppError::Forbidden(
            "Le maître du jeu ne permet pas aux joueurs de modifier leurs personnages.",
        ));
    }
    let character = campaign_character(state, campaign.id, raw_character).await?;
    if character.owner != Some(player.id) {
        return Err(AppError::Forbidden(CHARACTER_NOT_YOURS));
    }
    Ok((character, fields))
}

/// Même chose, pour changer le portrait.
async fn portrait_character(
    state: &AppState,
    player: &User,
    raw_campaign: &str,
    raw_character: &str,
) -> ApiResult<Character> {
    let (character, fields) =
        editable_character(state, player, raw_campaign, raw_character).await?;
    if !fields.contains(SheetField::Portrait) {
        return Err(AppError::Forbidden(
            "Le maître du jeu ne permet pas aux joueurs de changer le portrait.",
        ));
    }
    Ok(character)
}

async fn my_campaigns(
    State(state): State<AppState>,
    Player(player): Player,
) -> ApiResult<ApiJson<Vec<PlayerCampaignView>>> {
    let mut views = Vec::new();
    for joined in state.db.player_campaigns(player.id).await? {
        views.push(player_view(&state, joined.campaign, &player, joined.status, false).await?);
    }
    Ok(ApiJson(views))
}

async fn my_campaign(
    State(state): State<AppState>,
    Player(player): Player,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<PlayerCampaignView>> {
    let (campaign, status) = joined_campaign(&state, &player, &id).await?;
    if status == MembershipStatus::Banned {
        return Err(AppError::Forbidden(BANNED));
    }
    state.db.touch_membership(campaign.id, player.id).await?;
    Ok(ApiJson(
        player_view(&state, campaign, &player, status, true).await?,
    ))
}

/// Le joueur quitte la campagne (ou retire sa demande). Ses personnages
/// redeviennent libres.
async fn leave_campaign(
    State(state): State<AppState>,
    Player(player): Player,
    Path(id): Path<String>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<StatusCode> {
    let (campaign, status) = joined_campaign(&state, &player, &id).await?;
    // Une exclusion ne s'efface pas en partant : seul le MJ peut la lever.
    if status == MembershipStatus::Banned {
        return Err(AppError::Forbidden(BANNED));
    }
    state.db.remove_member(campaign.id, player.id).await?;
    tracing::info!(campaign = %campaign.id, player = %player.id, "un joueur quitte la campagne");
    state
        .record(NewChange::in_campaign(
            campaign.id,
            &player,
            ChangeAction::MemberLeft,
            &player.display_name,
        ))
        .await;
    Ok(StatusCode::NO_CONTENT)
}

/// Le joueur choisit un personnage libre, si le MJ le permet.
async fn claim_character(
    State(state): State<AppState>,
    Player(player): Player,
    Path((id, character)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<OwnCharacter>> {
    let campaign = approved_campaign(&state, &player, &id).await?;
    if !campaign.access.players_choose_characters {
        return Err(AppError::Forbidden(
            "Le maître du jeu attribue lui-même les personnages.",
        ));
    }
    let character = campaign_character(&state, campaign.id, &character).await?;
    if !state
        .db
        .claim_character(campaign.id, character.id, player.id)
        .await?
    {
        return Err(AppError::Conflict(
            "Ce personnage n'est plus libre, ou vous en avez déjà un.".into(),
        ));
    }
    tracing::info!(
        campaign = %campaign.id,
        character = %character.id,
        player = %player.id,
        "personnage choisi par un joueur"
    );
    state
        .record(
            NewChange::in_campaign(
                campaign.id,
                &player,
                ChangeAction::CharacterClaimed,
                &character.name,
            )
            .with_detail(&player.display_name),
        )
        .await;
    let character = state.db.character(campaign.id, character.id).await?;
    Ok(ApiJson(own_character(&state, character).await?))
}

/// Le joueur rend le personnage qu'il avait choisi, pour en prendre un autre.
async fn release_character(
    State(state): State<AppState>,
    Player(player): Player,
    Path((id, character)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<StatusCode> {
    let campaign = approved_campaign(&state, &player, &id).await?;
    // Sans choix libre, les personnages sont l'affaire du MJ.
    if !campaign.access.players_choose_characters {
        return Err(AppError::Forbidden(
            "Le maître du jeu attribue lui-même les personnages.",
        ));
    }
    let character = campaign_character(&state, campaign.id, &character).await?;
    if !state
        .db
        .release_character(campaign.id, character.id, player.id)
        .await?
    {
        return Err(AppError::Forbidden(CHARACTER_NOT_YOURS));
    }
    state
        .record(
            NewChange::in_campaign(
                campaign.id,
                &player,
                ChangeAction::CharacterReleased,
                &character.name,
            )
            .with_detail(&player.display_name),
        )
        .await;
    Ok(StatusCode::NO_CONTENT)
}

/// Le joueur modifie la présentation de son personnage, si le MJ le permet.
async fn edit_character(
    State(state): State<AppState>,
    Player(player): Player,
    Path((id, character)): Path<(String, String)>,
    ApiJson(update): ApiJson<ProfileUpdate>,
) -> ApiResult<ApiJson<OwnCharacter>> {
    let (character, fields) = editable_character(&state, &player, &id, &character).await?;
    let ProfileUpdate { profile, base } = update;
    let updated = state
        .db
        .update_character_with(
            character.campaign_id,
            character.id,
            Some(player.id),
            |current| {
                let current_profile = current.profile();
                // Seuls les champs ouverts par le MJ sont retenus ; les autres
                // gardent leur valeur.
                let proposed = profile
                    .restricted_to(&current_profile, fields)
                    .normalized()?;
                let profile = match &base {
                    None => proposed,
                    Some(base) => proposed
                        .merged(base, &current_profile)
                        .map_err(|conflict| AppError::Conflict(conflict.message()))?,
                };
                Ok(CharacterDraft {
                    profile,
                    gm_notes: current.gm_notes.clone(),
                })
            },
        )
        .await
        .map_err(|e: AppError| e.or_missing(CHARACTER_NOT_YOURS))?;
    state
        .record(NewChange::in_campaign(
            updated.campaign_id,
            &player,
            ChangeAction::CharacterUpdated,
            &updated.name,
        ))
        .await;
    Ok(ApiJson(own_character(&state, updated).await?))
}

/// Le joueur prend ou retire les compétences que le MJ lui ouvre, et annote
/// les siennes ; la maîtrise reste au MJ.
async fn choose_abilities(
    State(state): State<AppState>,
    Player(player): Player,
    Path((id, character)): Path<(String, String)>,
    ApiJson(proposed): ApiJson<Vec<PlayerAbility>>,
) -> ApiResult<ApiJson<OwnCharacter>> {
    let (character, fields) = editable_character(&state, &player, &id, &character).await?;
    if !fields.contains(SheetField::Abilities) {
        return Err(AppError::Forbidden(
            "Le maître du jeu ne permet pas aux joueurs de choisir leurs compétences.",
        ));
    }
    let catalog = state.db.abilities(character.campaign_id).await?;
    let current = state
        .db
        .character_abilities(character.campaign_id, character.id)
        .await
        .map_err(|e| AppError::from_db(e, CHARACTER_NOT_YOURS))?;
    let merged = merge_player_abilities(&catalog, &current, proposed)?;
    state
        .db
        .set_character_abilities(character.campaign_id, character.id, &merged)
        .await
        .map_err(|e| AppError::from_db(e, CHARACTER_NOT_YOURS))?;
    state
        .record(NewChange::in_campaign(
            character.campaign_id,
            &player,
            ChangeAction::CharacterAbilitiesChanged,
            &character.name,
        ))
        .await;
    Ok(ApiJson(own_character(&state, character).await?))
}

const INVENTORY_LOCKED: &str =
    "Le maître du jeu ne permet pas aux joueurs de ranger leur inventaire.";

async fn arrange_inventory(
    State(state): State<AppState>,
    Player(player): Player,
    Path((id, character)): Path<(String, String)>,
    ApiJson(proposed): ApiJson<Vec<PlayerInventoryEntry>>,
) -> ApiResult<ApiJson<OwnCharacter>> {
    let (character, fields) = editable_character(&state, &player, &id, &character).await?;
    if !fields.contains(SheetField::Inventory) {
        return Err(AppError::Forbidden(INVENTORY_LOCKED));
    }
    let items = state.db.items(character.campaign_id).await?;
    let rarities = state.db.rarities(character.campaign_id).await?;
    let qualities = state.db.item_qualities(character.campaign_id).await?;
    let rules = ItemRules {
        items: &items,
        rarities: &rarities,
        qualities: &qualities,
    };
    let slots = state.db.equipment_slots(character.campaign_id).await?;
    let current = state
        .db
        .inventory(character.campaign_id, character.id)
        .await
        .map_err(|e| AppError::from_db(e, CHARACTER_NOT_YOURS))?;
    let merged = merge_player_inventory(&items, &current, proposed)?;
    check_inventory(rules, &slots, &merged)?;
    let unchanged: Vec<InventoryEntryDraft> = current.iter().map(Into::into).collect();
    if merged != unchanged {
        state
            .db
            .set_inventory(character.campaign_id, character.id, &merged)
            .await
            .map_err(|e| AppError::from_db(e, CHARACTER_NOT_YOURS))?;
        state
            .record(NewChange::in_campaign(
                character.campaign_id,
                &player,
                ChangeAction::CharacterInventoryChanged,
                &character.name,
            ))
            .await;
    }
    Ok(ApiJson(own_character(&state, character).await?))
}

/// Le joueur dépense une charge d'un de ses objets, avec la même permission
/// que pour ranger son inventaire. Seul le MJ les rend.
async fn use_charge(
    State(state): State<AppState>,
    Player(player): Player,
    Path((id, character, entry)): Path<(String, String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<OwnCharacter>> {
    const NOT_CARRIED: &str = "Cet objet n'est plus dans l'inventaire : rechargez la page.";
    let (character, fields) = editable_character(&state, &player, &id, &character).await?;
    if !fields.contains(SheetField::Inventory) {
        return Err(AppError::Forbidden(INVENTORY_LOCKED));
    }
    let entry: InventoryEntryId = entry.parse().map_err(|_| AppError::NotFound(NOT_CARRIED))?;
    let carried = state
        .db
        .inventory(character.campaign_id, character.id)
        .await
        .map_err(|e| AppError::from_db(e, CHARACTER_NOT_YOURS))?
        .into_iter()
        .find(|carried| carried.id == entry)
        .ok_or(AppError::NotFound(NOT_CARRIED))?;
    let book = state.db.rule_book(character.campaign_id).await?;
    let item = book
        .item_rules()
        .resolve((&carried).into())
        .ok_or(AppError::NotFound(NOT_CARRIED))?;
    let Some(left) = item.charges_left(carried.used) else {
        return Err(AppError::Conflict(format!(
            "« {} » n'a pas de charges.",
            item.name
        )));
    };
    if left == 0 {
        return Err(AppError::Conflict(format!(
            "« {} » n'a plus de charge.",
            item.name
        )));
    }
    state
        .db
        .use_item_charge(character.campaign_id, character.id, entry)
        .await
        .map_err(|e| match e {
            DbError::Conflict => AppError::Conflict(
                "Impossible d'utiliser cette charge : l'objet vient de changer, ou \
                 l'inventaire est trop plein pour le séparer de sa pile."
                    .into(),
            ),
            other => AppError::from_db(other, NOT_CARRIED),
        })?;
    state
        .record(
            NewChange::in_campaign(
                character.campaign_id,
                &player,
                ChangeAction::CharacterInventoryChanged,
                &character.name,
            )
            .with_detail(&format!("une charge de « {} » utilisée", item.name)),
        )
        .await;
    Ok(ApiJson(own_character(&state, character).await?))
}

async fn set_portrait(
    State(state): State<AppState>,
    Player(player): Player,
    Path((id, character)): Path<(String, String)>,
    ImageUpload(image): ImageUpload,
) -> ApiResult<ApiJson<OwnCharacter>> {
    let character = portrait_character(&state, &player, &id, &character).await?;
    let updated = state
        .db
        .set_character_portrait(character.campaign_id, character.id, Some(&image))
        .await
        .map_err(|e| AppError::from_db(e, CHARACTER_NOT_YOURS))?;
    state
        .record(NewChange::in_campaign(
            updated.campaign_id,
            &player,
            ChangeAction::CharacterPortraitChanged,
            &updated.name,
        ))
        .await;
    Ok(ApiJson(own_character(&state, updated).await?))
}

async fn remove_portrait(
    State(state): State<AppState>,
    Player(player): Player,
    Path((id, character)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<OwnCharacter>> {
    let character = portrait_character(&state, &player, &id, &character).await?;
    let updated = state
        .db
        .set_character_portrait(character.campaign_id, character.id, None)
        .await
        .map_err(|e| AppError::from_db(e, CHARACTER_NOT_YOURS))?;
    state
        .record(NewChange::in_campaign(
            updated.campaign_id,
            &player,
            ChangeAction::CharacterPortraitRemoved,
            &updated.name,
        ))
        .await;
    Ok(ApiJson(own_character(&state, updated).await?))
}
