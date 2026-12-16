//! Format d'export d'une campagne.
//!
//! Un export est un document JSON autonome (images comprises, encodées en
//! base64) qui permet de déplacer une campagne d'un serveur à un autre, ou de la
//! garder à part. Le format est décrit dans `docs/EXPORT_FORMAT.md` ; toute
//! évolution incompatible augmente [`EXPORT_VERSION`].
//!
//! Ce qui n'est **pas** exporté : les joueurs (leurs identités n'ont de sens que
//! sur leur serveur), le code d'accès (un nouveau est tiré à l'import), les
//! notes privées des joueurs (le MJ ne les lit pas), les lancers de dés et les
//! musiques d'ambiance (trop lourdes, elles restent dans les sauvegardes).
//!
//! Dans les règles et les fiches, un élément en désigne un autre par sa place
//! dans sa liste, à partir de 0 : les identifiants ne quittent pas le serveur.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use uuid::Uuid;

use crate::abilities::{
    ABILITIES_MAX, AbilityDefinition, AbilityDraft, AbilityKind, CharacterAbility,
    check_character_abilities, normalize_character_abilities,
};
use crate::campaign::{CampaignStatus, CampaignUpdate};
use crate::character::{CharacterDraft, CharacterProfile};
use crate::dice::DiceRules;
pub use crate::export_society::{
    ExportedAppliedEffect, ExportedBond, ExportedEffect, ExportedEvent, ExportedFaction,
    ExportedMember, ExportedRelation, ExportedRole, ExportedSimulation, ExportedSociety, Places,
};
use crate::export_society::{validate_role, validate_society};
pub use crate::export_trade::{
    ExportedCoins, ExportedCurrency, ExportedOffer, ExportedStall, ExportedStockLine,
};
use crate::export_trade::{validate_currencies, validate_purse, validate_stall};
use crate::export_world::validate_world;
pub use crate::export_world::{
    ExportedElement, ExportedLayer, ExportedLocation, ExportedLocationType, ExportedMap,
    ExportedNeighbor, ExportedTile, ExportedWorld,
};
use crate::history::ChangeAction;
use crate::id::{
    AbilityId, CharacterId, EquipmentSlotId, ItemId, QualityId, RankId, RankScaleId, RarityId,
    SchoolId, SpellId, StatId, StateId,
};
use crate::image::ImageFormat;
use crate::inventory::{
    EquipmentSlot, ITEMS_MAX, InventoryEntryDraft, ItemCategory, ItemDefinition, ItemDraft,
    ItemRules, Measure, SlotDraft, SlotsDraft, StatModifier, check_inventory, normalize_inventory,
};
use crate::journal::{
    JOURNAL_CHARACTER_MAX, JOURNAL_TABLE_MAX, JournalCategory, JournalEntryDraft, JournalStatus,
    JournalVisibility,
};
use crate::magic::{
    CharacterMagic, CharacterSchool, CharacterSpell, MagicSchool, SCHOOLS_MAX, SPELLS_MAX,
    SchoolDraft, Spell, SpellDraft,
};
use crate::membership::CampaignAccess;
use crate::rarity::{
    ItemQuality, ItemVariant, QualitiesDraft, QualityDraft, RaritiesDraft, Rarity, RarityDraft,
    default_rarities,
};
use crate::rules::{PlacedCondition, PlacedFormula, RuleCatalog, RuleCondition};
use crate::session::{GameSessionDraft, GameSessionStatus, default_session_title};
use crate::sheet::CharacterSheet;
use crate::society::CharacterKind;
use crate::states::{
    CharacterState, STATES_MAX, StateDefinition, StateDraft, StateKind, check_character_states,
};
use crate::stats::{
    CharacterStat, RANK_SCALES_MAX, Rank, RankDraft, RankScale, RankScaleDraft, StatDefinition,
    StatDraft, StatSheet, StatsDraft, normalize_character_stats,
};
use crate::trade::Currency;
use crate::validation::ValidationErrors;

/// Valeur du champ `format` d'un export de campagne.
pub const EXPORT_FORMAT: &str = "jdr-tool/campagne";
/// Version du format écrite par ce programme, et la plus récente qu'il lit.
pub const EXPORT_VERSION: u32 = 1;
/// Suffixe proposé pour les fichiers d'export.
pub const EXPORT_FILE_SUFFIX: &str = ".jdrtool.json";
/// Taille maximale d'un fichier importé.
pub const IMPORT_MAX_BYTES: u64 = 200 * 1024 * 1024;
pub const IMPORT_MAX_CHARACTERS: usize = 5_000;
pub const IMPORT_MAX_SESSIONS: usize = 5_000;
pub const IMPORT_MAX_HISTORY: usize = 100_000;
/// Longueur maximale des textes d'une entrée d'historique importée.
pub const IMPORT_HISTORY_TEXT_MAX_CHARS: usize = 300;
/// Longueur maximale du nom de l'auteur d'une entrée de journal importée.
pub const IMPORT_AUTHOR_MAX_CHARS: usize = 60;

/// Export complet d'une campagne.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CampaignExport {
    /// Toujours [`EXPORT_FORMAT`].
    pub format: String,
    /// Version du format ([`EXPORT_VERSION`] à l'écriture).
    pub version: u32,
    pub exported_at: DateTime<Utc>,
    /// Programme qui a produit le fichier (« JDR Tool 1.0.0 »), à titre
    /// indicatif.
    #[serde(default)]
    pub generator: String,
    pub campaign: ExportedCampaign,
    /// Règles de la campagne : statistiques, compétences et capacités,
    /// emplacements d'équipement, objets, dés. Absentes des fichiers
    /// antérieurs : la campagne importée reçoit les règles par défaut.
    #[serde(default)]
    pub rules: Option<ExportedRules>,
    #[serde(default)]
    pub characters: Vec<ExportedCharacter>,
    #[serde(default)]
    pub sessions: Vec<ExportedSession>,
    /// Journal : publications du MJ et notes publiques des joueurs, de la plus
    /// ancienne à la plus récente.
    #[serde(default)]
    pub journal: Vec<ExportedJournalEntry>,
    /// Historique de la campagne, du plus ancien au plus récent. Les entrées
    /// dont l'action est inconnue de cette version (ajoutée par une version
    /// plus récente) sont ignorées à la lecture.
    #[serde(default, deserialize_with = "known_changes")]
    pub history: Vec<ExportedChange>,
    /// Univers et cartes. Absents des fichiers antérieurs : la campagne
    /// importée reçoit les types de lieux par défaut.
    #[serde(default)]
    pub world: Option<ExportedWorld>,
    /// Factions, relations, liens, chronique et simulation ; absent des
    /// fichiers antérieurs.
    #[serde(default)]
    pub society: Option<ExportedSociety>,
    /// Images utilisées par la campagne, chacune une seule fois.
    #[serde(default)]
    pub images: Vec<ExportedImage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedCampaign {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub public_description: String,
    #[serde(default)]
    pub universe: String,
    pub status: CampaignStatus,
    #[serde(default)]
    pub access: CampaignAccess,
    /// Empreinte de l'illustration, parmi [`CampaignExport::images`].
    #[serde(default)]
    pub illustration: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedCharacter {
    pub name: String,
    #[serde(default)]
    pub concept: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub gm_notes: String,
    /// Empreinte du portrait, parmi [`CampaignExport::images`].
    #[serde(default)]
    pub portrait: Option<String>,
    /// Nom du joueur à qui le personnage était confié, à titre indicatif : à
    /// l'import, le personnage est libre.
    #[serde(default)]
    pub player: Option<String>,
    /// Fiche complète (identité détaillée, progression, état). Absente des
    /// fichiers antérieurs : fiche vide.
    #[serde(default)]
    pub sheet: CharacterSheet,
    /// Rangs et valeurs internes, pour les statistiques de
    /// [`ExportedRules::stats`].
    #[serde(default)]
    pub stats: Vec<ExportedCharacterStat>,
    /// Compétences et capacités, parmi [`ExportedRules::abilities`].
    #[serde(default)]
    pub abilities: Vec<ExportedCharacterAbility>,
    /// Inventaire, dans son ordre, parmi [`ExportedRules::items`].
    #[serde(default)]
    pub inventory: Vec<ExportedInventoryEntry>,
    /// Écoles pratiquées, parmi [`ExportedRules::schools`].
    #[serde(default)]
    pub schools: Vec<ExportedCharacterSchool>,
    /// Sorts connus, parmi [`ExportedRules::spells`].
    #[serde(default)]
    pub spells: Vec<ExportedCharacterSpell>,
    /// États posés, parmi [`ExportedRules::states`].
    #[serde(default)]
    pub states: Vec<ExportedCharacterState>,
    /// Joueur, PNJ ou créature, modèle, lieu ; absent : personnage joueur.
    #[serde(default)]
    pub role: Option<ExportedRole>,
    /// Bourse, en monnaies de [`ExportedRules::currencies`].
    #[serde(default)]
    pub purse: Vec<ExportedCoins>,
    /// Étal d'un PNJ.
    #[serde(default)]
    pub stall: Option<ExportedStall>,
    pub created_at: DateTime<Utc>,
}

/// Règles d'une campagne.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedRules {
    /// Système hybride : les rangs ont des valeurs internes.
    #[serde(default)]
    pub internal_values: bool,
    #[serde(default)]
    pub scales: Vec<ExportedScale>,
    /// Dans l'ordre de la fiche.
    #[serde(default)]
    pub stats: Vec<ExportedStat>,
    #[serde(default)]
    pub abilities: Vec<ExportedAbility>,
    /// Dans l'ordre d'affichage.
    #[serde(default)]
    pub slots: Vec<ExportedSlot>,
    /// Raretés, de la plus courante à la plus rare. Absentes des fichiers de
    /// la version 1.0 : ce sont alors celles de départ.
    #[serde(default)]
    pub rarities: Option<Vec<ExportedRarity>>,
    /// Qualités d'exemplaire (maudit, béni…).
    #[serde(default)]
    pub qualities: Vec<ExportedQuality>,
    /// Monnaies, dans l'ordre d'affichage. Absentes des fichiers de la version
    /// 1.0 : la campagne importée reçoit celles de départ.
    #[serde(default)]
    pub currencies: Option<Vec<ExportedCurrency>>,
    #[serde(default)]
    pub items: Vec<ExportedItem>,
    #[serde(default)]
    pub dice: DiceRules,
    /// Écoles de magie. Absentes des fichiers antérieurs : la campagne
    /// importée reçoit les écoles de départ.
    #[serde(default)]
    pub schools: Option<Vec<ExportedSchool>>,
    #[serde(default)]
    pub spells: Vec<ExportedSpell>,
    /// États. Absents des fichiers antérieurs : la campagne importée reçoit
    /// les états de départ.
    #[serde(default)]
    pub states: Option<Vec<ExportedState>>,
}

/// École de magie.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedSchool {
    pub name: String,
    #[serde(default)]
    pub family: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub origin: String,
    #[serde(default)]
    pub rules: String,
    /// Empreinte de l'illustration, parmi [`CampaignExport::images`].
    #[serde(default)]
    pub image: Option<String>,
    /// Place de l'échelle de maîtrise ; `None` : sans maîtrise.
    #[serde(default)]
    pub scale: Option<usize>,
    /// Place de la statistique dont elle dépend ; `None` : d'aucune.
    #[serde(default)]
    pub stat: Option<usize>,
    #[serde(default)]
    pub access: Option<PlacedCondition>,
    #[serde(default)]
    pub access_note: String,
}

/// Sort.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedSpell {
    /// Place de son école dans [`ExportedRules::schools`].
    pub school: usize,
    pub name: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub description: String,
    /// Place du rang requis dans l'échelle de maîtrise de l'école.
    #[serde(default)]
    pub rank: Option<usize>,
    #[serde(default)]
    pub cost: String,
    #[serde(default)]
    pub range: String,
    #[serde(default)]
    pub duration: String,
    #[serde(default)]
    pub casting_time: String,
    #[serde(default)]
    pub effect: String,
    #[serde(default)]
    pub roll: Option<PlacedFormula>,
    #[serde(default)]
    pub conditions: Option<PlacedCondition>,
    #[serde(default)]
    pub restrictions: String,
}

/// État défini par le MJ.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedState {
    #[serde(default)]
    pub kind: StateKind,
    pub name: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub duration: String,
    #[serde(default)]
    pub modifiers: Vec<ExportedModifier>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedCharacterSchool {
    pub school: usize,
    /// Place du rang de maîtrise dans l'échelle de l'école.
    #[serde(default)]
    pub rank: Option<usize>,
    #[serde(default)]
    pub value: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedCharacterSpell {
    pub spell: usize,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedCharacterState {
    pub state: usize,
    #[serde(default)]
    pub note: String,
}

/// Échelle de rangs, du plus bas au plus haut.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedScale {
    pub name: String,
    pub ranks: Vec<ExportedRank>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedRank {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub progression: String,
    #[serde(default)]
    pub value: Option<i32>,
    /// Conditions vérifiées pour atteindre le rang.
    #[serde(default)]
    pub condition: Option<PlacedCondition>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedStat {
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Place de son échelle dans [`ExportedRules::scales`].
    pub scale: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedAbility {
    pub kind: AbilityKind,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Place de l'échelle de maîtrise ; `None` : sans maîtrise.
    #[serde(default)]
    pub scale: Option<usize>,
    #[serde(default)]
    pub open_to_players: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedSlot {
    pub name: String,
    #[serde(default = "one_u8")]
    pub capacity: u8,
}

coded_enum! {
    /// Rareté d'un objet telle que l'écrivait la version 1.0, où elles étaient
    /// fixes. Toujours écrite, pour que cette version relise le fichier.
    RarityCode {
        Common => "common", "Commun", "Communs";
        Uncommon => "uncommon", "Peu commun", "Peu communs";
        Rare => "rare", "Rare", "Rares";
        Epic => "epic", "Épique", "Épiques";
        Legendary => "legendary", "Légendaire", "Légendaires";
        Unique => "unique", "Unique", "Uniques";
    }
}

// Le macro ne sait pas marquer une variante `#[default]`.
#[allow(clippy::derivable_impls)]
impl Default for RarityCode {
    fn default() -> Self {
        Self::Common
    }
}

impl RarityCode {
    /// Le code le plus proche de la rareté à cette place.
    pub fn of_place(place: usize) -> Self {
        Self::ALL[place.min(Self::ALL.len() - 1)]
    }

    /// Sa place parmi les raretés de départ.
    pub fn place(self) -> usize {
        Self::ALL.iter().position(|code| *code == self).unwrap_or(0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedRarity {
    pub name: String,
    #[serde(default)]
    pub color: String,
    /// Multiplicateur des bonus.
    #[serde(default = "one_measure")]
    pub effects: Measure,
    /// Multiplicateur de la valeur.
    #[serde(default = "one_measure")]
    pub price: Measure,
    /// Poids dans les tirages au sort.
    #[serde(default = "one_frequency")]
    pub frequency: u32,
}

fn one_frequency() -> u32 {
    1
}

impl From<&RarityDraft> for ExportedRarity {
    fn from(draft: &RarityDraft) -> Self {
        Self {
            name: draft.name.clone(),
            color: draft.color.clone(),
            effects: draft.effects,
            price: draft.price,
            frequency: draft.frequency,
        }
    }
}

impl From<ExportedRarity> for RarityDraft {
    fn from(rarity: ExportedRarity) -> Self {
        Self {
            id: None,
            name: rarity.name,
            color: rarity.color,
            effects: rarity.effects,
            price: rarity.price,
            frequency: rarity.frequency,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedQuality {
    pub name: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "one_measure")]
    pub effects: Measure,
    #[serde(default = "one_measure")]
    pub price: Measure,
    #[serde(default)]
    pub modifiers: Vec<ExportedModifier>,
}

/// Un objet à une autre rareté que la sienne ; ce qui n'est pas précisé se
/// déduit de l'objet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedVariant {
    /// Place de la rareté, parmi [`ExportedRules::rarities`].
    pub rarity: usize,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub value: Option<Measure>,
    #[serde(default)]
    pub effects: String,
    #[serde(default)]
    pub modifiers: Option<Vec<ExportedModifier>>,
    #[serde(default)]
    pub grants: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedItem {
    pub category: ItemCategory,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Empreinte de l'illustration, parmi [`CampaignExport::images`].
    #[serde(default)]
    pub image: Option<String>,
    /// Rareté, au sens de la version 1.0 ; ne sert que sans `rarity_at`.
    #[serde(default)]
    pub rarity: RarityCode,
    /// Place de sa rareté de base, parmi [`ExportedRules::rarities`].
    #[serde(default)]
    pub rarity_at: Option<usize>,
    /// Les autres raretés où il existe.
    #[serde(default)]
    pub variants: Vec<ExportedVariant>,
    #[serde(default)]
    pub weight: Option<Measure>,
    #[serde(default)]
    pub value: Option<Measure>,
    /// Charges d'un exemplaire neuf ; `None` : il ne s'use pas.
    #[serde(default)]
    pub charges: Option<u32>,
    #[serde(default)]
    pub properties: Vec<String>,
    #[serde(default)]
    pub effects: String,
    #[serde(default)]
    pub conditions: String,
    /// Places des emplacements où il s'équipe.
    #[serde(default)]
    pub slots: Vec<usize>,
    #[serde(default)]
    pub modifiers: Vec<ExportedModifier>,
    /// Places des capacités conférées.
    #[serde(default)]
    pub grants: Vec<usize>,
}

/// Effet d'un objet équipé sur une statistique.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedModifier {
    pub stat: usize,
    #[serde(default)]
    pub ranks: i32,
    #[serde(default)]
    pub value: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedCharacterStat {
    pub stat: usize,
    /// Place du rang dans l'échelle de la statistique ; `None` : non évaluée.
    #[serde(default)]
    pub rank: Option<usize>,
    #[serde(default)]
    pub value: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedCharacterAbility {
    pub ability: usize,
    /// Place du rang de maîtrise dans l'échelle de la capacité.
    #[serde(default)]
    pub rank: Option<usize>,
    #[serde(default)]
    pub value: Option<i32>,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedInventoryEntry {
    pub item: usize,
    /// Place de sa rareté ; `None` : celle de l'objet.
    #[serde(default)]
    pub rarity: Option<usize>,
    /// Place de sa qualité, parmi [`ExportedRules::qualities`].
    #[serde(default)]
    pub quality: Option<usize>,
    /// Charges dépensées.
    #[serde(default)]
    pub used: u32,
    #[serde(default = "one_u32")]
    pub quantity: u32,
    #[serde(default)]
    pub note: String,
    /// Place de l'emplacement où l'entrée est équipée ; `None` : dans le sac.
    #[serde(default)]
    pub slot: Option<usize>,
}

/// Entrée du journal. Les notes privées des joueurs ne sont jamais exportées.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedJournalEntry {
    /// Place du personnage dans [`CampaignExport::characters`] ; `None` :
    /// journal de toute la table.
    #[serde(default)]
    pub character: Option<usize>,
    /// Nom de l'auteur au moment où il l'a écrite.
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub by_game_master: bool,
    pub category: JournalCategory,
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub visibility: JournalVisibility,
    #[serde(default)]
    pub status: JournalStatus,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

fn one_u8() -> u8 {
    1
}

fn one_measure() -> Measure {
    Measure::from_hundredths(100).unwrap_or_default()
}

fn one_u32() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedSession {
    pub number: u32,
    #[serde(default)]
    pub title: String,
    pub status: GameSessionStatus,
    #[serde(default)]
    pub scheduled_for: Option<DateTime<Utc>>,
    #[serde(default)]
    pub opened_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub closed_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedChange {
    #[serde(default)]
    pub actor: Option<String>,
    pub action: ChangeAction,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub detail: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedImage {
    /// Empreinte SHA-256 du contenu, en hexadécimal minuscule.
    pub sha256: String,
    pub format: ImageFormat,
    /// Contenu du fichier, en base64 (alphabet standard, avec remplissage).
    pub data: String,
}

fn known_changes<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<ExportedChange>, D::Error> {
    #[derive(Deserialize)]
    struct AnyChange {
        #[serde(default)]
        actor: Option<String>,
        action: String,
        #[serde(default)]
        subject: String,
        #[serde(default)]
        detail: String,
        created_at: DateTime<Utc>,
    }
    let changes = Vec::<AnyChange>::deserialize(deserializer)?;
    Ok(changes
        .into_iter()
        .filter_map(|change| {
            Some(ExportedChange {
                action: ChangeAction::from_code(&change.action)?,
                actor: change.actor,
                subject: change.subject,
                detail: change.detail,
                created_at: change.created_at,
            })
        })
        .collect())
}

/// Raison du refus d'un fichier d'import.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ImportError {
    #[error("Ce fichier n'est pas un export de campagne de JDR Tool.")]
    NotAnExport,
    #[error(
        "Ce fichier vient d'une version plus récente de JDR Tool (format {found}, cette \
         version lit jusqu'au format {supported}) : mettez l'application à jour."
    )]
    TooRecent { found: u32, supported: u32 },
    #[error("Le fichier est illisible : {0}")]
    Malformed(String),
    #[error("{0}")]
    Invalid(String),
}

/// Juste l'en-tête d'un export, pour expliquer un refus.
#[derive(Debug, Deserialize)]
pub struct ExportHeader {
    pub format: String,
    pub version: u32,
}

impl ExportHeader {
    /// Vérifie que le fichier est un export lisible par ce programme.
    pub fn check(&self) -> Result<(), ImportError> {
        if self.format != EXPORT_FORMAT || self.version == 0 {
            return Err(ImportError::NotAnExport);
        }
        if self.version > EXPORT_VERSION {
            return Err(ImportError::TooRecent {
                found: self.version,
                supported: EXPORT_VERSION,
            });
        }
        Ok(())
    }
}

/// Libellé d'un champ technique, pour les messages de refus.
fn field_label(field: &str) -> &str {
    match field {
        "name" => "nom",
        "description" => "description",
        "public_description" => "présentation",
        "universe" => "univers",
        "concept" => "concept",
        "gm_notes" => "notes du MJ",
        "title" => "titre",
        "body" => "texte",
        "ranks" => "rangs",
        "stats" => "statistiques",
        "slots" => "emplacements",
        "presets" => "lancers prédéfinis",
        "properties" => "propriétés",
        "effects" => "effets",
        "conditions" => "conditions",
        "modifiers" => "effets sur les statistiques",
        "grants" => "capacités conférées",
        "charges" => "charges",
        "rarities" => "raretés",
        "qualities" => "qualités",
        "currencies" => "monnaies",
        "purse" => "bourse",
        "offers" => "catalogue",
        "stock" => "stock",
        "frequency" => "fréquence",
        "variants" => "variantes",
        "inventory" => "inventaire",
        "abilities" => "compétences et capacités",
        "types" => "types de lieux",
        "details" => "fiche",
        "neighbors" => "voisins",
        "width" => "largeur",
        "height" => "hauteur",
        "background_color" => "couleur de fond",
        "grid" => "grille",
        "scale" => "échelle",
        "layers" => "calques",
        "points" => "points",
        "label" => "nom affiché",
        "color" => "couleur",
        "size" => "taille",
        "opacity" => "opacité",
        "character" => "personnage",
        other => other,
    }
}

/// Les erreurs, lisibles : « nom : … », ou « n° 3 : … » pour le troisième
/// élément d'une liste.
pub(crate) fn describe(errors: &ValidationErrors) -> String {
    errors
        .fields
        .iter()
        .map(|error| {
            let mut path = error.field.split('.');
            let head = path.next().unwrap_or_default();
            match path.next().and_then(|index| index.parse::<usize>().ok()) {
                Some(index) => format!("n° {} : {}", index + 1, error.message),
                None => format!("{} : {}", field_label(head), error.message),
            }
        })
        .collect::<Vec<_>>()
        .join(" ; ")
}

/// Une image désignée doit figurer dans le fichier.
pub(crate) fn check_image(
    keys: &HashSet<&str>,
    key: Option<&String>,
    owner: &str,
) -> Result<(), ImportError> {
    match key {
        Some(key) if !keys.contains(key.as_str()) => Err(ImportError::Invalid(format!(
            "{owner} : image introuvable dans le fichier ({key})."
        ))),
        _ => Ok(()),
    }
}

/// Les règles d'un export, avec des identifiants provisoires : de quoi vérifier
/// les fiches avec les contrôles de la saisie. Les listes gardent l'ordre du
/// fichier.
#[derive(Default)]
pub(crate) struct Catalog {
    pub(crate) currencies: Vec<Currency>,
    sheet: StatSheet,
    abilities: Vec<AbilityDefinition>,
    slots: Vec<EquipmentSlot>,
    pub(crate) rarities: Vec<Rarity>,
    pub(crate) qualities: Vec<ItemQuality>,
    pub(crate) items: Vec<ItemDefinition>,
    schools: Vec<MagicSchool>,
    spells: Vec<Spell>,
    states: Vec<StateDefinition>,
    stat_at: HashMap<StatId, usize>,
    ability_at: HashMap<AbilityId, usize>,
    slot_at: HashMap<EquipmentSlotId, usize>,
    pub(crate) rarity_at: HashMap<RarityId, usize>,
    pub(crate) quality_at: HashMap<QualityId, usize>,
    pub(crate) item_at: HashMap<ItemId, usize>,
    school_at: HashMap<SchoolId, usize>,
    spell_at: HashMap<SpellId, usize>,
    state_at: HashMap<StateId, usize>,
}

impl Catalog {
    fn rules(&self) -> RuleCatalog<'_> {
        RuleCatalog {
            sheet: &self.sheet,
            abilities: &self.abilities,
            schools: &self.schools,
            items: &self.items,
            states: &self.states,
        }
    }

    pub(crate) fn item_rules(&self) -> ItemRules<'_> {
        ItemRules {
            items: &self.items,
            rarities: &self.rarities,
            qualities: &self.qualities,
        }
    }

    /// Des effets du fichier, rapportés au catalogue ; `None` si une
    /// statistique manque.
    fn modifiers(&self, modifiers: &[ExportedModifier]) -> Option<Vec<StatModifier>> {
        modifiers
            .iter()
            .map(|modifier| {
                self.sheet
                    .stats
                    .get(modifier.stat)
                    .map(|stat| StatModifier {
                        stat: stat.id,
                        ranks: modifier.ranks,
                        value: modifier.value,
                    })
            })
            .collect()
    }

    /// Des effets du catalogue, remis à leur place dans le fichier.
    fn place_modifiers(&self, modifiers: &[StatModifier]) -> Vec<ExportedModifier> {
        modifiers
            .iter()
            .map(|modifier| ExportedModifier {
                stat: self.stat_at[&modifier.stat],
                ranks: modifier.ranks,
                value: modifier.value,
            })
            .collect()
    }

    fn abilities(&self, places: &[usize]) -> Option<Vec<AbilityId>> {
        places
            .iter()
            .map(|&place| self.abilities.get(place).map(|ability| ability.id))
            .collect()
    }

    fn place_abilities(&self, abilities: &[AbilityId]) -> Vec<usize> {
        abilities.iter().map(|id| self.ability_at[id]).collect()
    }

    /// Une condition du fichier, rapportée au catalogue et vérifiée.
    fn condition(&self, condition: &PlacedCondition) -> Result<RuleCondition, String> {
        let rules = self.rules();
        let condition = rules.unplace_condition(condition)?;
        rules.check_condition(&condition)?;
        Ok(condition)
    }

    /// Place d'un rang dans l'échelle `scale`.
    fn rank_place(&self, scale: Option<RankScaleId>, rank: Option<RankId>) -> Option<usize> {
        let scale = self.sheet.scale(scale?)?;
        scale.rank(rank?).map(|(place, _)| place)
    }

    /// Identifiant provisoire du rang `place` de l'échelle `scale`.
    fn rank_id(&self, scale: Option<RankScaleId>, place: usize) -> Option<RankId> {
        let scale = self.sheet.scale(scale?)?;
        scale.ranks.get(place).map(|rank| rank.id)
    }
}

/// Identifiants provisoires, uniques le temps d'une vérification (le cœur ne
/// tire pas d'identifiant : la base en donnera de vrais à l'import).
struct Provisional(u128);

impl Provisional {
    fn next(&mut self) -> Uuid {
        self.0 += 1;
        Uuid::from_u128(self.0)
    }
}

pub(crate) fn invalid<T>(message: String) -> Result<T, ImportError> {
    Err(ImportError::Invalid(message))
}

fn validate_rules(
    rules: ExportedRules,
    keys: &HashSet<&str>,
) -> Result<(ExportedRules, Catalog), ImportError> {
    let mut catalog = Catalog::default();
    let mut ids = Provisional(0);

    // Échelles.
    if rules.scales.len() > RANK_SCALES_MAX {
        return invalid(format!("Règles : {RANK_SCALES_MAX} échelles au plus."));
    }
    let mut scales = Vec::with_capacity(rules.scales.len());
    // Converties à la fin, une fois tout le catalogue lu.
    let mut rank_conditions: Vec<Vec<Option<PlacedCondition>>> = rules
        .scales
        .iter()
        .map(|scale| scale.ranks.iter().map(|r| r.condition.clone()).collect())
        .collect();
    for (index, scale) in rules.scales.into_iter().enumerate() {
        let label = format!("Échelle {} (« {} »)", index + 1, scale.name.trim());
        let draft = RankScaleDraft {
            name: scale.name,
            ranks: scale
                .ranks
                .into_iter()
                .map(|rank| RankDraft {
                    id: None,
                    name: rank.name,
                    description: rank.description,
                    color: rank.color,
                    icon: rank.icon,
                    progression: rank.progression,
                    // Convertie plus bas, une fois tout le catalogue lu.
                    condition: None,
                    value: rank.value,
                })
                .collect(),
        }
        .normalized()
        .map_err(|errors| ImportError::Invalid(format!("{label} — {}", describe(&errors))))?;
        catalog.sheet.scales.push(RankScale {
            id: RankScaleId::from_uuid(ids.next()),
            name: draft.name.clone(),
            ranks: draft
                .ranks
                .iter()
                .map(|rank| Rank {
                    id: RankId::from_uuid(ids.next()),
                    name: rank.name.clone(),
                    description: rank.description.clone(),
                    color: rank.color.clone(),
                    icon: rank.icon.clone(),
                    progression: rank.progression.clone(),
                    condition: None,
                    value: rank.value,
                })
                .collect(),
        });
        scales.push(ExportedScale {
            name: draft.name,
            ranks: draft
                .ranks
                .into_iter()
                .map(|rank| ExportedRank {
                    name: rank.name,
                    description: rank.description,
                    color: rank.color,
                    icon: rank.icon,
                    progression: rank.progression,
                    value: rank.value,
                    condition: None,
                })
                .collect(),
        });
    }
    let scale_ids: Vec<RankScaleId> = catalog.sheet.scales.iter().map(|s| s.id).collect();
    let scale_id = |place: usize, owner: &str| -> Result<RankScaleId, ImportError> {
        scale_ids.get(place).copied().ok_or_else(|| {
            ImportError::Invalid(format!("{owner} : échelle introuvable dans le fichier."))
        })
    };

    // Statistiques.
    let mut drafts = Vec::with_capacity(rules.stats.len());
    for (index, stat) in rules.stats.iter().enumerate() {
        let owner = format!("Statistique {} (« {} »)", index + 1, stat.name.trim());
        drafts.push(StatDraft {
            id: None,
            name: stat.name.clone(),
            description: stat.description.clone(),
            scale: scale_id(stat.scale, &owner)?,
        });
    }
    let stats = StatsDraft {
        internal_values: rules.internal_values,
        stats: drafts,
    }
    .normalized()
    .map_err(|errors| ImportError::Invalid(format!("Statistiques — {}", describe(&errors))))?;
    let mut exported_stats = Vec::with_capacity(stats.stats.len());
    for (draft, source) in stats.stats.into_iter().zip(&rules.stats) {
        let id = StatId::from_uuid(ids.next());
        catalog.stat_at.insert(id, catalog.sheet.stats.len());
        catalog.sheet.stats.push(StatDefinition {
            id,
            name: draft.name.clone(),
            description: draft.description.clone(),
            scale: draft.scale,
        });
        exported_stats.push(ExportedStat {
            name: draft.name,
            description: draft.description,
            scale: source.scale,
        });
    }
    catalog.sheet.internal_values = stats.internal_values;

    // Compétences et capacités.
    if rules.abilities.len() > ABILITIES_MAX {
        return invalid(format!("{ABILITIES_MAX} compétences et capacités au plus."));
    }
    let mut abilities = Vec::with_capacity(rules.abilities.len());
    for (index, ability) in rules.abilities.into_iter().enumerate() {
        let label = format!("Capacité {} (« {} »)", index + 1, ability.name.trim());
        let scale = ability
            .scale
            .map(|place| scale_id(place, &label))
            .transpose()?;
        let draft = AbilityDraft {
            kind: ability.kind,
            name: ability.name,
            description: ability.description,
            scale,
            open_to_players: ability.open_to_players,
        }
        .normalized()
        .map_err(|errors| ImportError::Invalid(format!("{label} — {}", describe(&errors))))?;
        let id = AbilityId::from_uuid(ids.next());
        catalog.ability_at.insert(id, catalog.abilities.len());
        catalog.abilities.push(AbilityDefinition {
            id,
            kind: draft.kind,
            name: draft.name.clone(),
            description: draft.description.clone(),
            scale: draft.scale,
            open_to_players: draft.open_to_players,
        });
        abilities.push(ExportedAbility {
            kind: draft.kind,
            name: draft.name,
            description: draft.description,
            scale: ability.scale,
            open_to_players: draft.open_to_players,
        });
    }

    // Emplacements.
    let slots = SlotsDraft {
        slots: rules
            .slots
            .into_iter()
            .map(|slot| SlotDraft {
                id: None,
                name: slot.name,
                capacity: slot.capacity,
            })
            .collect(),
    }
    .normalized()
    .map_err(|errors| {
        ImportError::Invalid(format!("Emplacements d'équipement — {}", describe(&errors)))
    })?;
    let mut exported_slots = Vec::with_capacity(slots.slots.len());
    for slot in slots.slots {
        let id = EquipmentSlotId::from_uuid(ids.next());
        catalog.slot_at.insert(id, catalog.slots.len());
        catalog.slots.push(EquipmentSlot {
            id,
            name: slot.name.clone(),
            capacity: slot.capacity,
        });
        exported_slots.push(ExportedSlot {
            name: slot.name,
            capacity: slot.capacity,
        });
    }

    // Raretés et qualités. Sans raretés (fichier de la version 1.0), ce sont
    // celles de départ : les objets les désignent par leur code.
    let rarities_given = rules.rarities.is_some();
    let drafts = RaritiesDraft {
        rarities: rules.rarities.map_or_else(default_rarities, |rarities| {
            rarities.into_iter().map(Into::into).collect()
        }),
    }
    .normalized()
    .map_err(|errors| ImportError::Invalid(format!("Raretés — {}", describe(&errors))))?;
    let mut rarities = Vec::with_capacity(drafts.rarities.len());
    for draft in drafts.rarities {
        let id = RarityId::from_uuid(ids.next());
        catalog.rarity_at.insert(id, catalog.rarities.len());
        rarities.push(ExportedRarity::from(&draft));
        catalog.rarities.push(Rarity {
            id,
            name: draft.name,
            color: draft.color,
            effects: draft.effects,
            price: draft.price,
            frequency: draft.frequency,
        });
    }
    let drafts = rules
        .qualities
        .into_iter()
        .map(|quality| {
            Some(QualityDraft {
                id: None,
                name: quality.name,
                color: quality.color,
                description: quality.description,
                effects: quality.effects,
                price: quality.price,
                modifiers: catalog.modifiers(&quality.modifiers)?,
            })
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| {
            ImportError::Invalid("Qualités : statistique introuvable dans le fichier.".into())
        })?;
    let drafts = QualitiesDraft { qualities: drafts }
        .normalized()
        .map_err(|errors| ImportError::Invalid(format!("Qualités — {}", describe(&errors))))?;
    let mut qualities = Vec::with_capacity(drafts.qualities.len());
    for draft in drafts.qualities {
        let id = QualityId::from_uuid(ids.next());
        catalog.quality_at.insert(id, catalog.qualities.len());
        qualities.push(ExportedQuality {
            name: draft.name.clone(),
            color: draft.color.clone(),
            description: draft.description.clone(),
            effects: draft.effects,
            price: draft.price,
            modifiers: catalog.place_modifiers(&draft.modifiers),
        });
        catalog.qualities.push(ItemQuality {
            id,
            name: draft.name,
            color: draft.color,
            description: draft.description,
            effects: draft.effects,
            price: draft.price,
            modifiers: draft.modifiers,
        });
    }

    // Monnaies.
    let currencies = rules
        .currencies
        .map(|currencies| {
            let (exported, known) = validate_currencies(currencies, || ids.next())?;
            catalog.currencies = known;
            Ok::<_, ImportError>(exported)
        })
        .transpose()?;

    // Objets.
    if rules.items.len() > ITEMS_MAX {
        return invalid(format!("{ITEMS_MAX} objets au plus."));
    }
    let mut items = Vec::with_capacity(rules.items.len());
    for (index, item) in rules.items.into_iter().enumerate() {
        let label = format!("Objet {} (« {} »)", index + 1, item.name.trim());
        check_image(keys, item.image.as_ref(), &label)?;
        let missing = |what: &str| {
            ImportError::Invalid(format!("{label} : {what} introuvable dans le fichier."))
        };
        let slots = item
            .slots
            .iter()
            .map(|&place| catalog.slots.get(place).map(|slot| slot.id))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| missing("emplacement"))?;
        let modifiers = catalog
            .modifiers(&item.modifiers)
            .ok_or_else(|| missing("statistique"))?;
        let grants = catalog
            .abilities(&item.grants)
            .ok_or_else(|| missing("capacité conférée"))?;
        let rarity_of = |place: usize| {
            catalog
                .rarities
                .get(place)
                .map(|rarity| rarity.id)
                .ok_or_else(|| missing("rareté"))
        };
        let rarity = match item.rarity_at {
            Some(place) => rarity_of(place)?,
            // Les raretés du fichier peuvent être moins nombreuses.
            None => rarity_of(item.rarity.place().min(catalog.rarities.len() - 1))?,
        };
        let variants = item
            .variants
            .into_iter()
            .map(|variant| {
                Ok(ItemVariant {
                    rarity: rarity_of(variant.rarity)?,
                    name: variant.name,
                    value: variant.value,
                    effects: variant.effects,
                    modifiers: variant
                        .modifiers
                        .map(|list| {
                            catalog
                                .modifiers(&list)
                                .ok_or_else(|| missing("statistique"))
                        })
                        .transpose()?,
                    grants: catalog
                        .abilities(&variant.grants)
                        .ok_or_else(|| missing("capacité conférée"))?,
                })
            })
            .collect::<Result<Vec<_>, ImportError>>()?;
        let draft = ItemDraft {
            category: item.category,
            name: item.name,
            description: item.description,
            rarity: Some(rarity),
            weight: item.weight,
            value: item.value,
            charges: item.charges,
            properties: item.properties,
            effects: item.effects,
            conditions: item.conditions,
            slots,
            modifiers,
            grants,
            variants,
        }
        .normalized()
        .map_err(|errors| ImportError::Invalid(format!("{label} — {}", describe(&errors))))?;
        let id = ItemId::from_uuid(ids.next());
        catalog.item_at.insert(id, catalog.items.len());
        let place = catalog.rarity_at[&rarity];
        items.push(ExportedItem {
            category: draft.category,
            name: draft.name.clone(),
            description: draft.description.clone(),
            image: item.image,
            rarity: RarityCode::of_place(place),
            rarity_at: Some(place),
            variants: draft
                .variants
                .iter()
                .map(|variant| ExportedVariant {
                    rarity: catalog.rarity_at[&variant.rarity],
                    name: variant.name.clone(),
                    value: variant.value,
                    effects: variant.effects.clone(),
                    modifiers: variant
                        .modifiers
                        .as_ref()
                        .map(|modifiers| catalog.place_modifiers(modifiers)),
                    grants: catalog.place_abilities(&variant.grants),
                })
                .collect(),
            weight: draft.weight,
            value: draft.value,
            charges: draft.charges,
            properties: draft.properties.clone(),
            effects: draft.effects.clone(),
            conditions: draft.conditions.clone(),
            slots: draft.slots.iter().map(|id| catalog.slot_at[id]).collect(),
            modifiers: catalog.place_modifiers(&draft.modifiers),
            grants: catalog.place_abilities(&draft.grants),
        });
        catalog.items.push(draft.into_definition(id, None, rarity));
    }

    // États.
    let states_given = rules.states.is_some();
    let source_states = rules.states.unwrap_or_default();
    if source_states.len() > STATES_MAX {
        return invalid(format!("{STATES_MAX} états au plus."));
    }
    let mut states = Vec::with_capacity(source_states.len());
    for (index, state) in source_states.into_iter().enumerate() {
        let label = format!("État {} (« {} »)", index + 1, state.name.trim());
        let modifiers = state
            .modifiers
            .iter()
            .map(|modifier| {
                catalog
                    .sheet
                    .stats
                    .get(modifier.stat)
                    .map(|stat| StatModifier {
                        stat: stat.id,
                        ranks: modifier.ranks,
                        value: modifier.value,
                    })
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| {
                ImportError::Invalid(format!(
                    "{label} : statistique introuvable dans le fichier."
                ))
            })?;
        let definition = StateDraft {
            kind: state.kind,
            name: state.name,
            icon: state.icon,
            color: state.color,
            description: state.description,
            duration: state.duration,
            modifiers,
        }
        .validated(StateId::from_uuid(ids.next()), &catalog.sheet)
        .map_err(|errors| ImportError::Invalid(format!("{label} — {}", describe(&errors))))?;
        states.push(ExportedState {
            kind: definition.kind,
            name: definition.name.clone(),
            icon: definition.icon.clone(),
            color: definition.color.clone(),
            description: definition.description.clone(),
            duration: definition.duration.clone(),
            modifiers: definition
                .modifiers
                .iter()
                .map(|modifier| ExportedModifier {
                    stat: catalog.stat_at[&modifier.stat],
                    ranks: modifier.ranks,
                    value: modifier.value,
                })
                .collect(),
        });
        catalog.state_at.insert(definition.id, catalog.states.len());
        catalog.states.push(definition);
    }

    // Écoles de magie (leurs conditions d'accès ensuite : elles peuvent
    // désigner une école plus loin dans la liste).
    let schools_given = rules.schools.is_some();
    let source_schools = rules.schools.unwrap_or_default();
    if source_schools.len() > SCHOOLS_MAX {
        return invalid(format!("{SCHOOLS_MAX} écoles de magie au plus."));
    }
    let mut schools = Vec::with_capacity(source_schools.len());
    let mut accesses = Vec::with_capacity(source_schools.len());
    for (index, school) in source_schools.into_iter().enumerate() {
        let label = format!("École {} (« {} »)", index + 1, school.name.trim());
        check_image(keys, school.image.as_ref(), &label)?;
        let scale = school
            .scale
            .map(|place| scale_id(place, &label))
            .transpose()?;
        let stat =
            match school.stat {
                Some(place) => Some(catalog.sheet.stats.get(place).map(|s| s.id).ok_or_else(
                    || {
                        ImportError::Invalid(format!(
                            "{label} : statistique introuvable dans le fichier."
                        ))
                    },
                )?),
                None => None,
            };
        let draft = SchoolDraft {
            name: school.name,
            family: school.family,
            description: school.description,
            origin: school.origin,
            rules: school.rules,
            scale,
            stat,
            access: None,
            access_note: school.access_note,
        }
        .normalized()
        .map_err(|errors| ImportError::Invalid(format!("{label} — {}", describe(&errors))))?;
        let id = SchoolId::from_uuid(ids.next());
        catalog.school_at.insert(id, catalog.schools.len());
        catalog.schools.push(MagicSchool {
            id,
            name: draft.name.clone(),
            family: draft.family.clone(),
            description: draft.description.clone(),
            origin: draft.origin.clone(),
            rules: draft.rules.clone(),
            image: None,
            scale: draft.scale,
            stat: draft.stat,
            access: None,
            access_note: draft.access_note.clone(),
        });
        schools.push(ExportedSchool {
            name: draft.name,
            family: draft.family,
            description: draft.description,
            origin: draft.origin,
            rules: draft.rules,
            image: school.image,
            scale: school.scale,
            stat: school.stat,
            access: None,
            access_note: draft.access_note,
        });
        accesses.push((label, school.access));
    }
    for (index, (label, access)) in accesses.into_iter().enumerate() {
        if let Some(access) = access {
            let condition = catalog.condition(&access).map_err(|message| {
                ImportError::Invalid(format!("{label} — conditions d'accès : {message}"))
            })?;
            catalog.schools[index].access = Some(condition);
            schools[index].access = Some(access);
        }
    }

    // Sorts.
    if rules.spells.len() > SPELLS_MAX {
        return invalid(format!("{SPELLS_MAX} sorts au plus."));
    }
    let mut spells = Vec::with_capacity(rules.spells.len());
    for (index, spell) in rules.spells.into_iter().enumerate() {
        let label = format!("Sort {} (« {} »)", index + 1, spell.name.trim());
        let fail = |message: String| ImportError::Invalid(format!("{label} — {message}"));
        let school = catalog
            .schools
            .get(spell.school)
            .ok_or_else(|| fail("école introuvable dans le fichier.".into()))?;
        let rank = match spell.rank {
            Some(place) => Some(catalog.rank_id(school.scale, place).ok_or_else(|| {
                fail(format!(
                    "rang absent de l'échelle de maîtrise de « {} ».",
                    school.name
                ))
            })?),
            None => None,
        };
        let rule_catalog = catalog.rules();
        let roll = match &spell.roll {
            Some(formula) => {
                rule_catalog.render_formula(&rule_catalog.unplace_formula(formula).map_err(fail)?)
            }
            None => String::new(),
        };
        let conditions = spell
            .conditions
            .as_ref()
            .map(|c| catalog.condition(c))
            .transpose()
            .map_err(|message| fail(format!("conditions : {message}")))?;
        let validated = SpellDraft {
            school: school.id,
            name: spell.name,
            icon: spell.icon,
            description: spell.description,
            rank,
            cost: spell.cost,
            range: spell.range,
            duration: spell.duration,
            casting_time: spell.casting_time,
            effect: spell.effect,
            roll,
            conditions,
            restrictions: spell.restrictions,
        }
        .validated(SpellId::from_uuid(ids.next()), &rule_catalog)
        .map_err(|errors| fail(describe(&errors)))?;
        spells.push(ExportedSpell {
            school: spell.school,
            name: validated.name.clone(),
            icon: validated.icon.clone(),
            description: validated.description.clone(),
            rank: spell.rank,
            cost: validated.cost.clone(),
            range: validated.range.clone(),
            duration: validated.duration.clone(),
            casting_time: validated.casting_time.clone(),
            effect: validated.effect.clone(),
            roll: validated
                .roll
                .as_ref()
                .and_then(|f| rule_catalog.place_formula(f)),
            conditions: spell.conditions,
            restrictions: validated.restrictions.clone(),
        });
        catalog.spell_at.insert(validated.id, catalog.spells.len());
        catalog.spells.push(validated);
    }

    // Conditions des rangs, qui peuvent tout désigner.
    for (scale_index, conditions) in rank_conditions.iter_mut().enumerate() {
        for (rank_index, condition) in conditions.iter_mut().enumerate() {
            let Some(condition) = condition.take() else {
                continue;
            };
            let converted = catalog.condition(&condition).map_err(|message| {
                ImportError::Invalid(format!(
                    "Échelle {} (« {} »), rang {} — conditions : {message}",
                    scale_index + 1,
                    scales[scale_index].name,
                    rank_index + 1
                ))
            })?;
            if let (Some(rank), Some(exported)) = (
                catalog.sheet.scales[scale_index].ranks.get_mut(rank_index),
                scales[scale_index].ranks.get_mut(rank_index),
            ) {
                rank.condition = Some(converted);
                exported.condition = Some(condition);
            }
        }
    }

    let dice = rules.dice.normalized().map_err(|errors| {
        ImportError::Invalid(format!("Règles de lancer — {}", describe(&errors)))
    })?;

    Ok((
        ExportedRules {
            internal_values: catalog.sheet.internal_values,
            scales,
            stats: exported_stats,
            abilities,
            slots: exported_slots,
            rarities: rarities_given.then_some(rarities),
            qualities,
            currencies,
            items,
            dice,
            schools: schools_given.then_some(schools),
            spells,
            states: states_given.then_some(states),
        },
        catalog,
    ))
}

/// Magie d'un personnage : écoles (maîtrise lue dans leur échelle) et sorts
/// du catalogue.
fn validate_character_magic(
    catalog: &Catalog,
    schools: Vec<ExportedCharacterSchool>,
    spells: Vec<ExportedCharacterSpell>,
) -> Result<(Vec<ExportedCharacterSchool>, Vec<ExportedCharacterSpell>), String> {
    let mut magic = CharacterMagic::default();
    for (index, entry) in schools.into_iter().enumerate() {
        let school = catalog
            .schools
            .get(entry.school)
            .ok_or_else(|| format!("n° {} : école introuvable dans le fichier.", index + 1))?;
        let rank = match entry.rank {
            Some(place) => Some(catalog.rank_id(school.scale, place).ok_or_else(|| {
                format!(
                    "n° {} : rang absent de l'échelle de maîtrise de « {} ».",
                    index + 1,
                    school.name
                )
            })?),
            None => None,
        };
        magic.schools.push(CharacterSchool {
            school: school.id,
            rank,
            value: entry.value,
        });
    }
    for (index, entry) in spells.into_iter().enumerate() {
        let spell = catalog
            .spells
            .get(entry.spell)
            .ok_or_else(|| format!("n° {} : sort introuvable dans le fichier.", index + 1))?;
        magic.spells.push(CharacterSpell {
            spell: spell.id,
            note: entry.note,
        });
    }
    let magic = magic
        .validated(&catalog.rules(), &catalog.spells)
        .map_err(|errors| describe(&errors))?;
    Ok((
        magic
            .schools
            .into_iter()
            .map(|entry| {
                let at = catalog.school_at[&entry.school];
                ExportedCharacterSchool {
                    school: at,
                    rank: catalog.rank_place(catalog.schools[at].scale, entry.rank),
                    value: entry.value,
                }
            })
            .collect(),
        magic
            .spells
            .into_iter()
            .map(|entry| ExportedCharacterSpell {
                spell: catalog.spell_at[&entry.spell],
                note: entry.note,
            })
            .collect(),
    ))
}

/// États posés sur un personnage.
fn validate_character_states(
    catalog: &Catalog,
    entries: Vec<ExportedCharacterState>,
) -> Result<Vec<ExportedCharacterState>, String> {
    let mut states = Vec::with_capacity(entries.len());
    for (index, entry) in entries.into_iter().enumerate() {
        let state = catalog
            .states
            .get(entry.state)
            .ok_or_else(|| format!("n° {} : état introuvable dans le fichier.", index + 1))?;
        states.push(CharacterState {
            state: state.id,
            note: entry.note,
        });
    }
    let states =
        check_character_states(states, &catalog.states).map_err(|errors| describe(&errors))?;
    Ok(states
        .into_iter()
        .map(|entry| ExportedCharacterState {
            state: catalog.state_at[&entry.state],
            note: entry.note,
        })
        .collect())
}

/// Statistiques d'un personnage : une par statistique, des rangs de son
/// échelle.
fn validate_character_stats(
    catalog: &Catalog,
    entries: Vec<ExportedCharacterStat>,
) -> Result<Vec<ExportedCharacterStat>, String> {
    let mut values = Vec::with_capacity(entries.len());
    for (index, entry) in entries.into_iter().enumerate() {
        let stat = catalog.sheet.stats.get(entry.stat).ok_or_else(|| {
            format!(
                "n° {} : statistique introuvable dans le fichier.",
                index + 1
            )
        })?;
        let rank = match entry.rank {
            Some(place) => Some(catalog.rank_id(Some(stat.scale), place).ok_or_else(|| {
                format!(
                    "n° {} : rang absent de l'échelle de « {} ».",
                    index + 1,
                    stat.name
                )
            })?),
            None => None,
        };
        values.push(CharacterStat {
            stat: stat.id,
            rank,
            value: entry.value,
        });
    }
    let values = normalize_character_stats(values).map_err(|errors| describe(&errors))?;
    catalog
        .sheet
        .check(&values)
        .map_err(|errors| describe(&errors))?;
    Ok(values
        .into_iter()
        .map(|value| {
            let scale = catalog.sheet.stat(value.stat).map(|stat| stat.scale);
            ExportedCharacterStat {
                stat: catalog.stat_at[&value.stat],
                rank: catalog.rank_place(scale, value.rank),
                value: value.value,
            }
        })
        .collect())
}

/// Compétences et capacités d'un personnage, maîtrise lue dans leur échelle.
fn validate_character_abilities(
    catalog: &Catalog,
    entries: Vec<ExportedCharacterAbility>,
) -> Result<Vec<ExportedCharacterAbility>, String> {
    let mut values = Vec::with_capacity(entries.len());
    for (index, entry) in entries.into_iter().enumerate() {
        let ability = catalog
            .abilities
            .get(entry.ability)
            .ok_or_else(|| format!("n° {} : capacité introuvable dans le fichier.", index + 1))?;
        let rank = match entry.rank {
            Some(place) => Some(catalog.rank_id(ability.scale, place).ok_or_else(|| {
                format!(
                    "n° {} : rang absent de l'échelle de maîtrise de « {} ».",
                    index + 1,
                    ability.name
                )
            })?),
            None => None,
        };
        values.push(CharacterAbility {
            ability: ability.id,
            rank,
            value: entry.value,
            note: entry.note,
        });
    }
    let values = normalize_character_abilities(values).map_err(|errors| describe(&errors))?;
    check_character_abilities(&catalog.abilities, &catalog.sheet, &values)
        .map_err(|errors| describe(&errors))?;
    Ok(values
        .into_iter()
        .map(|value| {
            let at = catalog.ability_at[&value.ability];
            ExportedCharacterAbility {
                ability: at,
                rank: catalog.rank_place(catalog.abilities[at].scale, value.rank),
                value: value.value,
                note: value.note,
            }
        })
        .collect())
}

/// Inventaire d'un personnage : objets du catalogue, équipés à des
/// emplacements qui les acceptent et qui ne débordent pas.
fn validate_inventory(
    catalog: &Catalog,
    entries: Vec<ExportedInventoryEntry>,
) -> Result<Vec<ExportedInventoryEntry>, String> {
    let mut drafts = Vec::with_capacity(entries.len());
    for (index, entry) in entries.into_iter().enumerate() {
        let item = catalog
            .items
            .get(entry.item)
            .ok_or_else(|| format!("n° {} : objet introuvable dans le fichier.", index + 1))?;
        let slot =
            match entry.slot {
                Some(place) => Some(catalog.slots.get(place).map(|slot| slot.id).ok_or_else(
                    || {
                        format!(
                            "n° {} : emplacement introuvable dans le fichier.",
                            index + 1
                        )
                    },
                )?),
                None => None,
            };
        let rarity = entry
            .rarity
            .map(|place| {
                catalog
                    .rarities
                    .get(place)
                    .map(|rarity| rarity.id)
                    .ok_or_else(|| {
                        format!("n° {} : rareté introuvable dans le fichier.", index + 1)
                    })
            })
            .transpose()?;
        let quality = entry
            .quality
            .map(|place| {
                catalog
                    .qualities
                    .get(place)
                    .map(|quality| quality.id)
                    .ok_or_else(|| {
                        format!("n° {} : qualité introuvable dans le fichier.", index + 1)
                    })
            })
            .transpose()?;
        drafts.push(InventoryEntryDraft {
            id: None,
            item: item.id,
            rarity,
            quality,
            used: entry.used,
            quantity: entry.quantity,
            note: entry.note,
            slot,
        });
    }
    let drafts = normalize_inventory(drafts).map_err(|errors| describe(&errors))?;
    check_inventory(catalog.item_rules(), &catalog.slots, &drafts)
        .map_err(|errors| describe(&errors))?;
    Ok(drafts
        .into_iter()
        .map(|draft| ExportedInventoryEntry {
            item: catalog.item_at[&draft.item],
            rarity: draft.rarity.map(|rarity| catalog.rarity_at[&rarity]),
            quality: draft.quality.map(|quality| catalog.quality_at[&quality]),
            used: draft.used,
            quantity: draft.quantity,
            note: draft.note,
            slot: draft.slot.map(|slot| catalog.slot_at[&slot]),
        })
        .collect())
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl CampaignExport {
    /// Vérifie l'export et en normalise les textes, avec les mêmes règles que la
    /// saisie dans l'application. Le contenu des images (base64, empreinte,
    /// format réel) est vérifié par le serveur.
    pub fn validated(self) -> Result<Self, ImportError> {
        ExportHeader {
            format: self.format.clone(),
            version: self.version,
        }
        .check()?;

        if self.characters.len() > IMPORT_MAX_CHARACTERS {
            return invalid(format!(
                "Trop de personnages ({} au plus).",
                IMPORT_MAX_CHARACTERS
            ));
        }
        if self.sessions.len() > IMPORT_MAX_SESSIONS {
            return invalid(format!(
                "Trop de séances ({} au plus).",
                IMPORT_MAX_SESSIONS
            ));
        }
        if self.history.len() > IMPORT_MAX_HISTORY {
            return invalid(format!(
                "Historique trop long ({} entrées au plus).",
                IMPORT_MAX_HISTORY
            ));
        }

        // Images : empreintes bien formées, sans doublon.
        let mut keys = HashSet::new();
        for image in &self.images {
            if !is_sha256(&image.sha256) {
                return invalid(format!(
                    "Empreinte d'image mal formée : « {} ».",
                    image.sha256
                ));
            }
            if !keys.insert(image.sha256.as_str()) {
                return invalid(format!("Image en double : {}.", image.sha256));
            }
        }

        // Campagne.
        let source = self.campaign;
        check_image(
            &keys,
            source.illustration.as_ref(),
            "Illustration de la campagne",
        )?;
        let update = CampaignUpdate {
            name: source.name,
            description: source.description,
            public_description: source.public_description,
            universe: source.universe,
            status: source.status,
        }
        .normalized()
        .map_err(|errors| ImportError::Invalid(format!("Campagne — {}", describe(&errors))))?;
        let campaign = ExportedCampaign {
            name: update.name,
            description: update.description,
            public_description: update.public_description,
            universe: update.universe,
            status: update.status,
            access: source.access,
            illustration: source.illustration,
            created_at: source.created_at,
        };

        // Règles : sans elles (fichier antérieur), les fiches ne désignent
        // rien.
        let (rules, catalog) = match self.rules {
            Some(rules) => {
                let (rules, catalog) = validate_rules(rules, &keys)?;
                (Some(rules), catalog)
            }
            None => (None, Catalog::default()),
        };

        // Personnages.
        let character_count = self.characters.len();
        let mut characters = Vec::with_capacity(character_count);
        for (index, character) in self.characters.into_iter().enumerate() {
            let label = format!("Personnage {} (« {} »)", index + 1, character.name.trim());
            check_image(&keys, character.portrait.as_ref(), &label)?;
            let stats = validate_character_stats(&catalog, character.stats).map_err(|message| {
                ImportError::Invalid(format!("{label} — statistiques — {message}"))
            })?;
            let abilities =
                validate_character_abilities(&catalog, character.abilities).map_err(|message| {
                    ImportError::Invalid(format!("{label} — compétences et capacités — {message}"))
                })?;
            let inventory =
                validate_inventory(&catalog, character.inventory).map_err(|message| {
                    ImportError::Invalid(format!("{label} — inventaire — {message}"))
                })?;
            let (schools, spells) =
                validate_character_magic(&catalog, character.schools, character.spells).map_err(
                    |message| ImportError::Invalid(format!("{label} — magie — {message}")),
                )?;
            let states = validate_character_states(&catalog, character.states)
                .map_err(|message| ImportError::Invalid(format!("{label} — états — {message}")))?;
            let draft = CharacterDraft {
                profile: CharacterProfile {
                    name: character.name,
                    concept: character.concept,
                    description: character.description,
                    sheet: character.sheet,
                },
                gm_notes: character.gm_notes,
            }
            .normalized()
            .map_err(|errors| ImportError::Invalid(format!("{label} — {}", describe(&errors))))?;
            characters.push(ExportedCharacter {
                name: draft.profile.name,
                concept: draft.profile.concept,
                description: draft.profile.description,
                gm_notes: draft.gm_notes,
                portrait: character.portrait,
                player: character
                    .player
                    .map(|name| name.trim().chars().take(60).collect::<String>())
                    .filter(|name| !name.is_empty()),
                sheet: draft.profile.sheet,
                stats,
                abilities,
                inventory,
                schools,
                spells,
                states,
                role: character.role,
                purse: validate_purse(&catalog, character.purse).map_err(|message| {
                    ImportError::Invalid(format!("{label} — bourse — {message}"))
                })?,
                stall: character
                    .stall
                    .map(|stall| validate_stall(&catalog, stall, character_count))
                    .transpose()
                    .map_err(|message| {
                        ImportError::Invalid(format!("{label} — étal — {message}"))
                    })?,
                created_at: character.created_at,
            });
        }

        // Séances : numéros distincts, une seule commencée.
        let mut numbers = HashSet::new();
        let mut live = 0;
        let mut sessions = Vec::with_capacity(self.sessions.len());
        for session in self.sessions {
            if session.number == 0 || !numbers.insert(session.number) {
                return invalid(format!(
                    "Séance numéro {} : numéro nul ou en double.",
                    session.number
                ));
            }
            if session.status.is_live() {
                live += 1;
            }
            let draft = GameSessionDraft {
                title: session.title,
                scheduled_for: session.scheduled_for,
            }
            .normalized()
            .map_err(|errors| {
                ImportError::Invalid(format!(
                    "Séance numéro {} — {}",
                    session.number,
                    describe(&errors)
                ))
            })?;
            sessions.push(ExportedSession {
                title: if draft.title.is_empty() {
                    default_session_title(session.number)
                } else {
                    draft.title
                },
                scheduled_for: draft.scheduled_for,
                ..session
            });
        }
        if live > 1 {
            return invalid("Plusieurs séances sont commencées : une seule peut l'être.".into());
        }

        // Journal : publications du MJ et notes publiques, dans les limites
        // de l'application.
        let mut per_character = vec![0_usize; characters.len()];
        let mut on_table = 0_usize;
        let mut journal = Vec::with_capacity(self.journal.len());
        for (index, entry) in self.journal.into_iter().enumerate() {
            let label = format!("Journal, entrée {} (« {} »)", index + 1, entry.title.trim());
            match entry.character {
                Some(character) => {
                    let Some(count) = per_character.get_mut(character) else {
                        return invalid(format!(
                            "{label} : personnage introuvable dans le fichier."
                        ));
                    };
                    *count += 1;
                    if *count > JOURNAL_CHARACTER_MAX {
                        return invalid(format!(
                            "{label} : {JOURNAL_CHARACTER_MAX} entrées au plus par journal de \
                             personnage."
                        ));
                    }
                }
                None => {
                    if !entry.by_game_master {
                        return invalid(format!(
                            "{label} : seul le MJ écrit dans le journal de toute la table."
                        ));
                    }
                    on_table += 1;
                    if on_table > JOURNAL_TABLE_MAX {
                        return invalid(format!(
                            "{label} : {JOURNAL_TABLE_MAX} publications au plus dans le journal \
                             de la table."
                        ));
                    }
                }
            }
            if !entry.by_game_master && entry.visibility == JournalVisibility::Private {
                return invalid(format!(
                    "{label} : les notes privées des joueurs ne s'importent pas."
                ));
            }
            let draft = JournalEntryDraft {
                character: entry.character.map(|_| CharacterId::from_uuid(Uuid::nil())),
                category: entry.category,
                title: entry.title,
                body: entry.body,
                visibility: entry.visibility,
                status: entry.status,
            }
            .normalized()
            .map_err(|errors| ImportError::Invalid(format!("{label} — {}", describe(&errors))))?;
            journal.push(ExportedJournalEntry {
                character: entry.character,
                author: entry
                    .author
                    .trim()
                    .chars()
                    .take(IMPORT_AUTHOR_MAX_CHARS)
                    .collect(),
                by_game_master: entry.by_game_master,
                category: draft.category,
                title: draft.title,
                body: draft.body,
                visibility: draft.visibility,
                status: draft.status,
                created_at: entry.created_at,
                updated_at: entry.updated_at,
            });
        }

        // Univers et cartes.
        let world = self
            .world
            .map(|world| validate_world(world, &keys, characters.len()))
            .transpose()?;

        // Rôles des personnages, puis habitants du monde et chronique.
        let locations = world.as_ref().map_or(0, |w| w.locations.len());
        for (index, character) in characters.iter_mut().enumerate() {
            if let Some(role) = character.role.take() {
                let label = format!("Personnage {} (« {} »)", index + 1, character.name);
                character.role = Some(validate_role(role, locations, &label)?);
            }
            // Seul un PNJ tient un étal.
            if character
                .role
                .as_ref()
                .is_none_or(|role| role.kind == CharacterKind::Player)
            {
                character.stall = None;
            }
        }
        let living: Vec<bool> = characters
            .iter()
            .map(|c| !c.role.as_ref().is_some_and(|r| r.template))
            .collect();
        let society = self
            .society
            .map(|society| validate_society(society, &keys, &living, locations))
            .transpose()?;

        // Historique : textes courts, rien d'autre à vérifier.
        let clip =
            |text: String| -> String { text.chars().take(IMPORT_HISTORY_TEXT_MAX_CHARS).collect() };
        let history = self
            .history
            .into_iter()
            .map(|change| ExportedChange {
                actor: change.actor.map(clip),
                subject: clip(change.subject),
                detail: clip(change.detail),
                ..change
            })
            .collect();

        Ok(Self {
            format: self.format,
            version: self.version,
            exported_at: self.exported_at,
            generator: self.generator,
            campaign,
            rules,
            characters,
            sessions,
            journal,
            history,
            world,
            society,
            images: self.images,
        })
    }

    /// Empreintes des images réellement utilisées (illustration, portraits,
    /// objets, écoles de magie…).
    pub fn used_images(&self) -> HashSet<&str> {
        let items = self.rules.iter().flat_map(|rules| {
            let schools = rules.schools.iter().flatten();
            rules
                .items
                .iter()
                .filter_map(|item| item.image.as_ref())
                .chain(schools.filter_map(|school| school.image.as_ref()))
        });
        self.campaign
            .illustration
            .iter()
            .chain(self.characters.iter().filter_map(|c| c.portrait.as_ref()))
            .chain(items)
            .map(String::as_str)
            .chain(self.world.iter().flat_map(ExportedWorld::used_images))
            .chain(self.society.iter().flat_map(ExportedSociety::used_images))
            .collect()
    }
}

/// Nom de fichier proposé pour l'export d'une campagne : lettres et chiffres
/// sans accent, tirets ailleurs.
pub fn export_file_name(campaign_name: &str) -> String {
    let mut stem = String::new();
    for c in campaign_name.chars() {
        let c = fold_accent(c);
        if c.is_ascii_alphanumeric() {
            stem.push(c.to_ascii_lowercase());
        } else if !stem.ends_with('-') && !stem.is_empty() {
            stem.push('-');
        }
    }
    let stem = stem.trim_end_matches('-');
    let stem: String = stem.chars().take(60).collect();
    let stem = stem.trim_end_matches('-');
    if stem.is_empty() {
        format!("campagne{EXPORT_FILE_SUFFIX}")
    } else {
        format!("{stem}{EXPORT_FILE_SUFFIX}")
    }
}

/// Lettre sans son accent, pour les lettres latines courantes.
fn fold_accent(c: char) -> char {
    match c {
        'à' | 'â' | 'ä' | 'á' | 'ã' | 'å' | 'À' | 'Â' | 'Ä' | 'Á' => 'a',
        'ç' | 'Ç' => 'c',
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
        'î' | 'ï' | 'í' | 'ì' | 'Î' | 'Ï' => 'i',
        'ô' | 'ö' | 'ó' | 'ò' | 'õ' | 'Ô' | 'Ö' => 'o',
        'ù' | 'û' | 'ü' | 'ú' | 'Ù' | 'Û' | 'Ü' => 'u',
        'ÿ' | 'ý' => 'y',
        'ñ' | 'Ñ' => 'n',
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dice::DicePreset;
    use crate::membership::JoinPolicy;

    const KEY: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0";

    fn sample() -> CampaignExport {
        CampaignExport {
            format: EXPORT_FORMAT.into(),
            version: EXPORT_VERSION,
            exported_at: DateTime::UNIX_EPOCH,
            generator: "JDR Tool".into(),
            campaign: ExportedCampaign {
                name: "  La   Marche grise ".into(),
                description: "Notes".into(),
                public_description: String::new(),
                universe: "Fantasy".into(),
                status: CampaignStatus::Active,
                access: CampaignAccess {
                    join_policy: JoinPolicy::Open,
                    ..CampaignAccess::default()
                },
                illustration: Some(KEY.into()),
                created_at: DateTime::UNIX_EPOCH,
            },
            rules: None,
            characters: vec![ExportedCharacter {
                name: " Elara ".into(),
                concept: String::new(),
                description: String::new(),
                gm_notes: "secret".into(),
                portrait: Some(KEY.into()),
                player: Some("Alice".into()),
                sheet: CharacterSheet {
                    race: " Elfe ".into(),
                    titles: vec!["Exilée".into()],
                    ..CharacterSheet::default()
                },
                stats: Vec::new(),
                abilities: Vec::new(),
                inventory: Vec::new(),
                schools: Vec::new(),
                spells: Vec::new(),
                states: Vec::new(),
                role: None,
                purse: Vec::new(),
                stall: None,
                created_at: DateTime::UNIX_EPOCH,
            }],
            sessions: vec![
                ExportedSession {
                    number: 1,
                    title: String::new(),
                    status: GameSessionStatus::Closed,
                    scheduled_for: None,
                    opened_at: None,
                    closed_at: None,
                    created_at: DateTime::UNIX_EPOCH,
                },
                ExportedSession {
                    number: 2,
                    title: "La tour".into(),
                    status: GameSessionStatus::Open,
                    scheduled_for: None,
                    opened_at: None,
                    closed_at: None,
                    created_at: DateTime::UNIX_EPOCH,
                },
            ],
            journal: Vec::new(),
            history: vec![ExportedChange {
                actor: Some("MJ".into()),
                action: ChangeAction::CampaignCreated,
                subject: "x".repeat(400),
                detail: String::new(),
                created_at: DateTime::UNIX_EPOCH,
            }],
            world: None,
            society: None,
            images: vec![ExportedImage {
                sha256: KEY.into(),
                format: ImageFormat::Png,
                data: String::new(),
            }],
        }
    }

    #[test]
    fn a_valid_export_is_normalized() {
        let export = sample().validated().unwrap();
        assert_eq!(export.campaign.name, "La Marche grise");
        assert_eq!(export.characters[0].name, "Elara");
        assert_eq!(export.characters[0].sheet.race, "Elfe");
        assert_eq!(export.characters[0].sheet.titles, ["Exilée"]);
        assert_eq!(export.sessions[0].title, "Séance 1");
        assert_eq!(export.sessions[1].title, "La tour");
        assert_eq!(
            export.history[0].subject.chars().count(),
            IMPORT_HISTORY_TEXT_MAX_CHARS
        );
        assert_eq!(export.used_images().len(), 1);
    }

    #[test]
    fn history_from_a_newer_version_is_read_without_its_unknown_actions() {
        let mut json = serde_json::to_value(sample()).unwrap();
        json["history"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "actor": "MJ",
                "action": "action_d_une_version_future",
                "subject": "Carte du monde",
                "created_at": "2026-12-09T10:00:00Z",
            }));
        let export: CampaignExport = serde_json::from_value(json).unwrap();
        assert_eq!(export.history.len(), 1);
        assert_eq!(export.history[0].action, ChangeAction::CampaignCreated);

        // Et ce que ce programme écrit, il le relit.
        let text = serde_json::to_string(&sample()).unwrap();
        assert_eq!(
            serde_json::from_str::<CampaignExport>(&text).unwrap(),
            sample()
        );
    }

    #[test]
    fn the_format_and_version_are_checked() {
        let mut other = sample();
        other.format = "autre".into();
        assert_eq!(other.validated(), Err(ImportError::NotAnExport));

        let mut future = sample();
        future.version = EXPORT_VERSION + 1;
        assert!(matches!(
            future.validated(),
            Err(ImportError::TooRecent { .. })
        ));
    }

    #[test]
    fn inconsistent_content_is_refused() {
        let mut missing = sample();
        missing.images.clear();
        assert!(
            matches!(missing.validated(), Err(ImportError::Invalid(m)) if m.contains("introuvable"))
        );

        let mut twice = sample();
        twice.sessions[1].number = 1;
        assert!(matches!(twice.validated(), Err(ImportError::Invalid(m)) if m.contains("double")));

        let mut two_live = sample();
        two_live.sessions[0].status = GameSessionStatus::Paused;
        assert!(
            matches!(two_live.validated(), Err(ImportError::Invalid(m)) if m.contains("une seule"))
        );

        let mut nameless = sample();
        nameless.characters[0].name = "   ".into();
        assert!(
            matches!(nameless.validated(), Err(ImportError::Invalid(m)) if m.starts_with("Personnage 1"))
        );

        let mut bad_key = sample();
        bad_key.images[0].sha256 = "ABC".into();
        assert!(
            matches!(bad_key.validated(), Err(ImportError::Invalid(m)) if m.contains("mal formée"))
        );
    }

    fn rank(name: &str) -> ExportedRank {
        ExportedRank {
            name: name.into(),
            description: String::new(),
            color: String::new(),
            icon: String::new(),
            progression: String::new(),
            value: None,
            condition: None,
        }
    }

    /// Un export avec des règles : une échelle, deux statistiques, une
    /// compétence avec maîtrise, deux emplacements, une épée qui s'équipe en
    /// main et donne de la Force, et un journal.
    fn with_rules() -> CampaignExport {
        let mut export = sample();
        export.rules = Some(ExportedRules {
            internal_values: true,
            scales: vec![ExportedScale {
                name: " Rangs ".into(),
                ranks: vec![rank("Faible"), rank("Moyen"), rank(" Fort ")],
            }],
            stats: vec![
                ExportedStat {
                    name: "Force".into(),
                    description: String::new(),
                    scale: 0,
                },
                ExportedStat {
                    name: "Agilité".into(),
                    description: String::new(),
                    scale: 0,
                },
            ],
            abilities: vec![ExportedAbility {
                kind: AbilityKind::Skill,
                name: " Escrime ".into(),
                description: String::new(),
                scale: Some(0),
                open_to_players: false,
            }],
            slots: vec![
                ExportedSlot {
                    name: "Tête".into(),
                    capacity: 1,
                },
                ExportedSlot {
                    name: "Main".into(),
                    capacity: 1,
                },
            ],
            rarities: None,
            qualities: Vec::new(),
            items: vec![ExportedItem {
                category: ItemCategory::Weapon,
                name: "Épée".into(),
                description: String::new(),
                image: Some(KEY.into()),
                rarity: RarityCode::Rare,
                rarity_at: None,
                variants: Vec::new(),
                weight: None,
                value: None,
                charges: None,
                properties: vec!["Tranchant".into(), "tranchant".into()],
                effects: String::new(),
                conditions: String::new(),
                slots: vec![1, 1],
                modifiers: vec![ExportedModifier {
                    stat: 0,
                    ranks: 1,
                    value: 0,
                }],
                grants: vec![0],
            }],
            dice: DiceRules {
                presets: vec![DicePreset {
                    name: "Attaque".into(),
                    expression: "1d20 + 5".into(),
                    for_players: true,
                }],
                players_roll_privately: false,
            },
            currencies: None,
            schools: None,
            spells: Vec::new(),
            states: None,
        });
        let elara = &mut export.characters[0];
        elara.stats = vec![
            ExportedCharacterStat {
                stat: 1,
                rank: Some(2),
                value: Some(12),
            },
            ExportedCharacterStat {
                stat: 0,
                rank: None,
                value: None,
            },
        ];
        elara.abilities = vec![ExportedCharacterAbility {
            ability: 0,
            rank: Some(1),
            value: None,
            note: " École du Nord ".into(),
        }];
        elara.inventory = vec![
            ExportedInventoryEntry {
                item: 0,
                rarity: None,
                quality: None,
                used: 0,
                quantity: 1,
                note: String::new(),
                slot: Some(1),
            },
            ExportedInventoryEntry {
                item: 0,
                rarity: None,
                quality: None,
                used: 0,
                quantity: 2,
                note: "De rechange".into(),
                slot: None,
            },
        ];
        export.journal = vec![
            ExportedJournalEntry {
                character: None,
                author: "MJ".into(),
                by_game_master: true,
                category: JournalCategory::Quest,
                title: " La tour ".into(),
                body: String::new(),
                visibility: JournalVisibility::Private,
                status: JournalStatus::Succeeded,
                created_at: DateTime::UNIX_EPOCH,
                updated_at: DateTime::UNIX_EPOCH,
            },
            ExportedJournalEntry {
                character: Some(0),
                author: "Alice".into(),
                by_game_master: false,
                category: JournalCategory::Note,
                title: "Une piste".into(),
                body: "Le meunier ment.".into(),
                visibility: JournalVisibility::Public,
                status: JournalStatus::Succeeded,
                created_at: DateTime::UNIX_EPOCH,
                updated_at: DateTime::UNIX_EPOCH,
            },
        ];
        export
    }

    #[test]
    fn rules_and_sheets_are_normalized_like_an_entry_in_the_application() {
        let export = with_rules().validated().unwrap();
        let rules = export.rules.as_ref().unwrap();
        assert_eq!(rules.scales[0].name, "Rangs");
        assert_eq!(rules.scales[0].ranks[2].name, "Fort");
        assert_eq!(rules.abilities[0].name, "Escrime");
        let sword = &rules.items[0];
        assert_eq!(sword.properties, ["Tranchant"]);
        assert_eq!(sword.slots, [1]);
        assert_eq!(sword.grants, [0]);
        assert_eq!(rules.dice.presets[0].expression, "1d20+5");
        assert!(!rules.dice.players_roll_privately);

        // Une statistique vide est retirée, les autres gardent leur rang.
        let elara = &export.characters[0];
        assert_eq!(
            elara.stats,
            [ExportedCharacterStat {
                stat: 1,
                rank: Some(2),
                value: Some(12),
            }]
        );
        assert_eq!(elara.abilities[0].rank, Some(1));
        assert_eq!(elara.abilities[0].note, "École du Nord");
        assert_eq!(elara.inventory.len(), 2);

        // Le journal de la table est public ; seuls objectifs et quêtes ont
        // un état.
        assert_eq!(export.journal[0].title, "La tour");
        assert_eq!(export.journal[0].visibility, JournalVisibility::Public);
        assert_eq!(export.journal[0].status, JournalStatus::Succeeded);
        assert_eq!(export.journal[1].status, JournalStatus::Open);

        // L'illustration de l'objet compte parmi les images utilisées.
        assert!(export.used_images().contains(KEY));

        // Ce que ce programme écrit, il le relit.
        let text = serde_json::to_string(&export).unwrap();
        assert_eq!(
            serde_json::from_str::<CampaignExport>(&text).unwrap(),
            export
        );
    }

    /// Les raretés du MJ, une variante fixée à la main, une qualité et des
    /// charges.
    fn with_rarities() -> CampaignExport {
        let mut export = with_rules();
        let rules = export.rules.as_mut().unwrap();
        let rarity = |name: &str, effects: &str| ExportedRarity {
            name: name.into(),
            color: "#AABBCC".into(),
            effects: effects.parse().unwrap(),
            price: effects.parse().unwrap(),
            frequency: 3,
        };
        rules.rarities = Some(vec![rarity(" Ordinaire ", "1"), rarity("Étrange", "2,5")]);
        rules.qualities = vec![ExportedQuality {
            name: "Maudit".into(),
            color: String::new(),
            description: String::new(),
            effects: one_measure(),
            price: one_measure(),
            modifiers: vec![ExportedModifier {
                stat: 1,
                ranks: -1,
                value: 0,
            }],
        }];
        let sword = &mut rules.items[0];
        sword.rarity_at = Some(0);
        sword.charges = Some(3);
        sword.variants = vec![ExportedVariant {
            rarity: 1,
            name: "Épée du Corbeau".into(),
            value: None,
            effects: String::new(),
            modifiers: Some(vec![ExportedModifier {
                stat: 1,
                ranks: 2,
                value: 0,
            }]),
            grants: vec![0],
        }];
        let entry = &mut export.characters[0].inventory[0];
        (entry.rarity, entry.quality, entry.used) = (Some(1), Some(0), 2);
        export
    }

    #[test]
    fn rarities_and_copies_survive_the_round_trip() {
        let export = with_rarities().validated().unwrap();
        let rules = export.rules.as_ref().unwrap();
        let rarities = rules.rarities.as_ref().unwrap();
        assert_eq!(rarities[0].name, "Ordinaire");
        assert_eq!(rarities[0].color, "#aabbcc");
        assert_eq!(rules.items[0].variants[0].name, "Épée du Corbeau");
        let entry = &export.characters[0].inventory[0];
        assert_eq!(
            (entry.rarity, entry.quality, entry.used),
            (Some(1), Some(0), 2)
        );
        let text = serde_json::to_string(&export).unwrap();
        let back: CampaignExport = serde_json::from_str(&text).unwrap();
        assert_eq!(back.validated().unwrap(), export);
        // La version 1.0 y lit un code qu'elle connaît.
        assert!(text.contains(r#""rarity":"common""#));
    }

    #[test]
    fn a_file_from_version_1_0_means_the_default_rarities() {
        let export = with_rules().validated().unwrap();
        let rules = export.rules.unwrap();
        assert_eq!(rules.rarities, None);
        assert_eq!(rules.items[0].rarity, RarityCode::Rare);
        assert_eq!(rules.items[0].rarity_at, Some(2));
        for (place, code) in RarityCode::ALL.into_iter().enumerate() {
            assert_eq!(code.place(), place);
            assert_eq!(code.label(), default_rarities()[place].name);
        }
        assert_eq!(RarityCode::of_place(11), RarityCode::Unique);
    }

    /// Deux monnaies, la bourse d'Elara et l'étal d'un marchand qui lui garde
    /// un objet.
    fn with_trade() -> CampaignExport {
        let mut export = with_rarities();
        let rules = export.rules.as_mut().unwrap();
        rules.currencies = Some(vec![
            ExportedCurrency {
                name: " Couronne ".into(),
                symbol: "cr".into(),
                value: Some("10".parse().unwrap()),
            },
            ExportedCurrency {
                name: "Liard".into(),
                symbol: "li".into(),
                value: Some("1".parse().unwrap()),
            },
        ]);
        rules.items[0].value = Some("30".parse().unwrap());
        export.characters[0].purse = vec![
            ExportedCoins {
                currency: 1,
                coins: 12,
            },
            ExportedCoins {
                currency: 0,
                coins: 0,
            },
        ];
        let mut merchant = export.characters[0].clone();
        merchant.name = "Toma".into();
        merchant.role = Some(ExportedRole {
            kind: CharacterKind::Merchant,
            ..ExportedRole::default()
        });
        merchant.stall = Some(ExportedStall {
            open: true,
            max_rarity: Some(1),
            offers: vec![ExportedOffer {
                item: 0,
                max_quantity: 3,
            }],
            stock: vec![ExportedStockLine {
                item: 0,
                rarity: Some(1),
                quality: None,
                quantity: 1,
                reserved_for: Some(0),
                deposit: "3".parse().unwrap(),
            }],
            ..ExportedStall::default()
        });
        export.characters.push(merchant);
        export
    }

    #[test]
    fn purses_and_stalls_survive_the_round_trip() {
        let export = with_trade().validated().unwrap();
        let currencies = export.rules.as_ref().unwrap().currencies.as_ref().unwrap();
        assert_eq!(currencies[0].name, "Couronne");
        // Zéro pièce ne s'écrit pas.
        assert_eq!(export.characters[0].purse.len(), 1);
        let stall = export.characters[1].stall.as_ref().unwrap();
        assert_eq!(stall.stock[0].reserved_for, Some(0));
        let text = serde_json::to_string(&export).unwrap();
        let back: CampaignExport = serde_json::from_str(&text).unwrap();
        assert_eq!(back.validated().unwrap(), export);
        // Un personnage joueur ne tient pas d'étal.
        let mut export = with_trade();
        export.characters[1].role = None;
        assert_eq!(export.validated().unwrap().characters[1].stall, None);
        // Un fichier de la version 1.0 n'en dit rien.
        let rules = with_rules().validated().unwrap().rules.unwrap();
        assert_eq!(rules.currencies, None);
    }

    #[test]
    fn purses_and_stalls_only_point_to_what_the_file_contains() {
        let broken = |change: fn(&mut CampaignExport)| {
            let mut export = with_trade();
            change(&mut export);
            refusal(export)
        };
        fn stall(export: &mut CampaignExport) -> &mut ExportedStall {
            export.characters[1].stall.as_mut().unwrap()
        }
        assert!(broken(|e| e.characters[0].purse[0].currency = 2).contains("monnaie introuvable"));
        assert!(broken(|e| e.characters[0].purse[1].currency = 1).contains("deux fois"));
        assert!(broken(|e| stall(e).max_rarity = Some(5)).contains("introuvable"));
        assert!(broken(|e| stall(e).offers[0].item = 50).contains("introuvable"));
        assert!(broken(|e| stall(e).stock[0].item = 50).contains("objet introuvable"));
        assert!(broken(|e| stall(e).stock[0].quality = Some(5)).contains("qualité introuvable"));
        assert!(
            broken(|e| stall(e).stock[0].reserved_for = Some(2)).contains("personnage introuvable")
        );
        assert!(broken(|e| stall(e).stock[0].quantity = 2).contains("seul exemplaire"));
        assert!(broken(|e| stall(e).slots = 0).contains("De 1 à 50"));
        assert!(
            broken(|e| {
                e.rules.as_mut().unwrap().currencies.as_mut().unwrap()[1].value =
                    Some("3".parse().unwrap());
            })
            .contains("Monnaies")
        );
    }

    #[test]
    fn rarities_only_point_to_what_the_file_contains() {
        let broken = |change: fn(&mut CampaignExport)| {
            let mut export = with_rarities();
            change(&mut export);
            refusal(export)
        };
        fn sword(export: &mut CampaignExport) -> &mut ExportedItem {
            &mut export.rules.as_mut().unwrap().items[0]
        }
        assert!(broken(|e| sword(e).rarity_at = Some(2)).contains("rareté introuvable"));
        assert!(broken(|e| sword(e).variants[0].rarity = 9).contains("rareté introuvable"));
        assert!(broken(|e| sword(e).variants[0].grants = vec![9]).contains("capacité"));
        assert!(
            broken(|e| e.characters[0].inventory[0].quality = Some(4))
                .contains("qualité introuvable")
        );
        assert!(broken(|e| e.characters[0].inventory[0].used = 4).contains("De 0 à 3 charges"));
        assert!(broken(|e| sword(e).variants.clear()).contains("n'existe pas à cette rareté"));
        assert!(
            broken(|e| e.rules.as_mut().unwrap().rarities = Some(Vec::new()))
                .contains("au moins une rareté")
        );
        assert!(
            broken(|e| e.rules.as_mut().unwrap().qualities[0].modifiers[0].stat = 7)
                .contains("statistique introuvable")
        );
    }

    fn refusal(export: CampaignExport) -> String {
        match export.validated() {
            Err(ImportError::Invalid(message)) => message,
            other => panic!("refus attendu, obtenu {other:?}"),
        }
    }

    #[test]
    fn sheets_only_point_to_what_the_file_contains() {
        let mut stat = with_rules();
        stat.characters[0].stats[0].stat = 9;
        assert!(refusal(stat).contains("statistique introuvable"));

        let mut rank = with_rules();
        rank.characters[0].stats[0].rank = Some(3);
        assert!(refusal(rank).contains("rang absent"));

        let mut mastery = with_rules();
        mastery.rules.as_mut().unwrap().abilities[0].scale = None;
        assert!(refusal(mastery).contains("Escrime"));

        let mut scale = with_rules();
        scale.rules.as_mut().unwrap().stats[0].scale = 4;
        assert!(refusal(scale).contains("échelle introuvable"));

        // Une épée ne s'équipe pas sur la tête, et la main ne tient qu'une
        // épée.
        let mut head = with_rules();
        head.characters[0].inventory[0].slot = Some(0);
        assert!(refusal(head).contains("ne s'équipe pas"));
        let mut full = with_rules();
        full.characters[0].inventory[1].slot = Some(1);
        assert!(refusal(full).contains("déjà occupé"));

        let mut image = with_rules();
        image.rules.as_mut().unwrap().items[0].image = Some("0".repeat(64));
        assert!(refusal(image).contains("Objet 1"));

        // Sans règles (fichier antérieur), une fiche ne désigne rien.
        let mut old = with_rules();
        old.rules = None;
        assert!(refusal(old).contains("introuvable dans le fichier"));
    }

    /// Les règles de `with_rules` avec de la magie et des états : un état,
    /// deux écoles (la seconde exige la maîtrise de la première), un sort
    /// avec jet et conditions, un rang qui demande le niveau 3, et Elara qui
    /// connaît le sort.
    fn with_magic() -> CampaignExport {
        use crate::rules::{Condition, parse_formula};
        let mut export = with_rules();
        let rules = export.rules.as_mut().unwrap();
        rules.scales[0].ranks[2].condition = Some(Condition::All {
            conditions: vec![
                Condition::Level { level: 3 },
                Condition::Item {
                    item: 0,
                    equipped: true,
                },
            ],
        });
        rules.states = Some(vec![ExportedState {
            kind: StateKind::Ailment,
            name: " Empoisonné ".into(),
            icon: "☠".into(),
            color: "#5A8F3C".into(),
            description: String::new(),
            duration: String::new(),
            modifiers: vec![ExportedModifier {
                stat: 1,
                ranks: -1,
                value: 0,
            }],
        }]);
        let school = |name: &str, access| ExportedSchool {
            name: name.into(),
            family: "Élémentaire".into(),
            description: String::new(),
            origin: String::new(),
            rules: String::new(),
            image: Some(KEY.into()),
            scale: Some(0),
            stat: Some(0),
            access,
            access_note: String::new(),
        };
        rules.schools = Some(vec![
            school(
                " Feu ",
                Some(Condition::State {
                    state: 0,
                    present: false,
                }),
            ),
            school(
                "Ombre",
                Some(Condition::School {
                    school: 0,
                    rank: Some(2),
                }),
            ),
        ]);
        rules.spells = vec![ExportedSpell {
            school: 0,
            name: " Boule de feu ".into(),
            icon: "🔥".into(),
            description: String::new(),
            rank: Some(1),
            cost: "3 PM".into(),
            range: String::new(),
            duration: String::new(),
            casting_time: String::new(),
            effect: String::new(),
            roll: Some(
                parse_formula("2d6 + [Force] / 2", |name| (name == "Force").then_some(0)).unwrap(),
            ),
            conditions: Some(Condition::Ability {
                ability: 0,
                rank: None,
            }),
            restrictions: String::new(),
        }];
        let elara = &mut export.characters[0];
        elara.schools = vec![ExportedCharacterSchool {
            school: 0,
            rank: Some(1),
            value: None,
        }];
        elara.spells = vec![ExportedCharacterSpell {
            spell: 0,
            note: "  appris  ".into(),
        }];
        elara.states = vec![ExportedCharacterState {
            state: 0,
            note: String::new(),
        }];
        export
    }

    #[test]
    fn magic_and_states_keep_their_references() {
        let export = with_magic().validated().unwrap();
        let rules = export.rules.as_ref().unwrap();
        let states = rules.states.as_ref().unwrap();
        assert_eq!(states[0].name, "Empoisonné");
        assert_eq!(states[0].color, "#5a8f3c");
        let schools = rules.schools.as_ref().unwrap();
        assert_eq!(schools[0].name, "Feu");
        assert_eq!(
            schools[1].access,
            Some(crate::rules::Condition::School {
                school: 0,
                rank: Some(2)
            })
        );
        let spell = &rules.spells[0];
        assert_eq!(spell.name, "Boule de feu");
        assert_eq!(spell.rank, Some(1));
        assert!(spell.roll.is_some());
        assert!(rules.scales[0].ranks[2].condition.is_some());
        let elara = &export.characters[0];
        assert_eq!(elara.spells[0].note, "appris");
        assert_eq!(elara.schools[0].rank, Some(1));
        assert_eq!(elara.states.len(), 1);
        assert!(export.used_images().contains(KEY));

        let text = serde_json::to_string(&export).unwrap();
        let read = serde_json::from_str::<CampaignExport>(&text).unwrap();
        assert_eq!(read, export);
        // Relu, il passe encore la vérification sans changer.
        assert_eq!(read.validated().unwrap(), export);
    }

    #[test]
    fn magic_only_points_to_what_the_file_contains() {
        use crate::rules::Condition;
        let mut school = with_magic();
        school.rules.as_mut().unwrap().spells[0].school = 5;
        assert!(refusal(school).contains("école introuvable"));

        let mut rank = with_magic();
        rank.rules.as_mut().unwrap().spells[0].rank = Some(7);
        assert!(refusal(rank).contains("rang absent"));

        let mut access = with_magic();
        access.rules.as_mut().unwrap().schools.as_mut().unwrap()[0].access =
            Some(Condition::State {
                state: 3,
                present: true,
            });
        assert!(refusal(access).contains("état introuvable"));

        let mut known = with_magic();
        known.characters[0].spells[0].spell = 4;
        assert!(refusal(known).contains("sort introuvable"));

        let mut state = with_magic();
        state.characters[0].states[0].state = 2;
        assert!(refusal(state).contains("état introuvable"));

        let mut ranked = with_magic();
        ranked.rules.as_mut().unwrap().scales[0].ranks[0].condition =
            Some(Condition::Stat { stat: 0, rank: 9 });
        assert!(refusal(ranked).contains("rang absent"));

        let mut image = with_magic();
        image.rules.as_mut().unwrap().schools.as_mut().unwrap()[1].image = Some("1".repeat(64));
        assert!(refusal(image).contains("École 2"));
    }

    #[test]
    fn private_notes_of_players_never_enter_a_campaign() {
        let mut private = with_rules();
        private.journal[1].visibility = JournalVisibility::Private;
        assert!(refusal(private).contains("notes privées"));

        let mut table = with_rules();
        table.journal[1].character = None;
        assert!(refusal(table).contains("seul le MJ"));

        let mut nowhere = with_rules();
        nowhere.journal[1].character = Some(5);
        assert!(refusal(nowhere).contains("personnage introuvable"));
    }

    #[test]
    fn file_names_are_portable() {
        assert_eq!(
            export_file_name("La Marche grise : Épisode 2"),
            "la-marche-grise-episode-2.jdrtool.json"
        );
        assert_eq!(export_file_name("???"), "campagne.jdrtool.json");
    }
}
