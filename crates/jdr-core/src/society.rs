//! Les habitants du monde et leurs liens (phase 5).
//!
//! - Les PNJ, monstres, créatures, ennemis et boss sont des **personnages**
//!   d'un autre genre ([`CharacterKind`]) : ils ont la même fiche, les mêmes
//!   statistiques, compétences et inventaire que ceux des joueurs, plus un
//!   rôle ([`CharacterRole`]) : lieu où ils se trouvent, comportement,
//!   répliques, niveau de danger. Un **modèle** sert à en créer plusieurs
//!   semblables.
//! - Une **faction** (royaume, guilde, religion…) a un dirigeant, des membres,
//!   un territoire (des lieux), une puissance et une stabilité.
//! - Deux factions entretiennent une **relation** symétrique : son niveau
//!   réel, une façade officielle facultative, une valeur interne facultative,
//!   et qui la connaît.
//! - Deux personnages ont des **liens** orientés (amitié, dette, haine…).
//!
//! Ce que voit un joueur est calculé ici ([`player_society`]) : le serveur ne
//! lui envoie que cela.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::character::{CHARACTER_NAME_MAX_CHARS, Character};
use crate::validation::{Collector, collapse_spaces};
use crate::world::DangerLevel;
use crate::{AssetId, BondId, CharacterId, FactionId, LocationId, ValidationErrors};

/// Répliques au plus d'un personnage.
pub const DIALOGUES_MAX: usize = 50;
pub const DIALOGUE_MAX_CHARS: usize = 500;
pub const BEHAVIOR_MAX_CHARS: usize = 2_000;
/// Personnages créés au plus d'un coup à partir d'un modèle.
pub const TEMPLATE_COPIES_MAX: u32 = 20;
/// Factions au plus dans une campagne.
pub const FACTIONS_MAX: usize = 300;
pub const FACTION_NAME_MAX_CHARS: usize = 120;
/// Description et histoire.
pub const FACTION_TEXT_MAX_CHARS: usize = 10_000;
/// Ressources, objectifs, notes.
pub const FACTION_SHORT_TEXT_MAX_CHARS: usize = 2_000;
pub const FACTION_MEMBERS_MAX: usize = 500;
pub const FACTION_TERRITORY_MAX: usize = 1_000;
pub const MEMBER_ROLE_MAX_CHARS: usize = 80;
pub const RELATION_NOTE_MAX_CHARS: usize = 500;
/// Valeur interne d'une relation : de −100 (haine absolue) à 100.
pub const RELATION_VALUE_MAX: i32 = 100;
/// Personnages au plus qui connaissent la vérité d'une relation.
pub const KNOWN_BY_MAX: usize = 100;
/// Liens au plus entre personnages dans une campagne.
pub const BONDS_MAX: usize = 5_000;
pub const BOND_INTENSITY_MAX: u8 = 5;
/// Puissance et stabilité : de 0 à 100.
pub const GAUGE_MAX: u8 = 100;

coded_enum! {
    /// Genre d'un personnage.
    CharacterKind {
        Player => "player", "Personnage joueur", "Personnages joueurs";
        Npc => "npc", "PNJ", "PNJ";
        Merchant => "merchant", "Marchand", "Marchands";
        Inhabitant => "inhabitant", "Habitant", "Habitants";
        Guard => "guard", "Garde", "Gardes";
        Noble => "noble", "Noble", "Nobles";
        Ruler => "ruler", "Dirigeant", "Dirigeants";
        Monster => "monster", "Monstre", "Monstres";
        Creature => "creature", "Créature", "Créatures";
        Enemy => "enemy", "Ennemi", "Ennemis";
        Boss => "boss", "Boss", "Boss";
    }
}

coded_enum! {
    /// Les grandes familles de personnages, pour ranger les listes.
    KindGroup {
        Players => "players", "Personnage joueur", "Personnages joueurs";
        Npcs => "npcs", "PNJ", "PNJ";
        Adversaries => "adversaries", "Adversaire", "Adversaires";
    }
}

impl CharacterKind {
    pub const fn group(self) -> KindGroup {
        match self {
            Self::Player => KindGroup::Players,
            Self::Npc
            | Self::Merchant
            | Self::Inhabitant
            | Self::Guard
            | Self::Noble
            | Self::Ruler => KindGroup::Npcs,
            Self::Monster | Self::Creature | Self::Enemy | Self::Boss => KindGroup::Adversaries,
        }
    }
}

// `coded_enum!` ne permet pas `#[default]` sur une variante.
#[allow(clippy::derivable_impls)]
impl Default for CharacterKind {
    fn default() -> Self {
        Self::Player
    }
}

/// Ce qui sert au MJ pour jouer un PNJ ou une créature.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NpcDetails {
    /// Comportement, motivations, manière de réagir.
    pub behavior: String,
    /// Répliques prêtes à dire, une par ligne.
    pub dialogues: Vec<String>,
    pub danger: Option<DangerLevel>,
}

/// Le rôle d'un personnage dans le monde.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CharacterRole {
    pub kind: CharacterKind,
    /// Un modèle : il ne joue pas, il sert à créer des personnages semblables.
    pub template: bool,
    /// Les joueurs connaissent ce personnage (PNJ et créatures seulement : les
    /// personnages joueurs suivent les règles du groupe).
    pub revealed: bool,
    /// Lieu où il se trouve.
    pub location: Option<LocationId>,
    pub details: NpcDetails,
}

impl CharacterRole {
    /// Peut être confié à un joueur ou choisi par lui.
    pub fn playable(&self) -> bool {
        self.kind == CharacterKind::Player && !self.template
    }

    /// Connu des joueurs en tant que PNJ ou créature.
    pub fn shown_as_npc(&self) -> bool {
        self.kind != CharacterKind::Player && self.revealed && !self.template
    }

    /// Nettoie et valide. Erreurs sur `behavior`, `dialogues` et
    /// `dialogues.{n}`.
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        let behavior = self.details.behavior.trim().to_owned();
        errors.max_chars("behavior", &behavior, BEHAVIOR_MAX_CHARS);
        let dialogues: Vec<String> = self
            .details
            .dialogues
            .iter()
            .map(|line| collapse_spaces(line))
            .filter(|line| !line.is_empty())
            .collect();
        if dialogues.len() > DIALOGUES_MAX {
            errors.push("dialogues", format!("{DIALOGUES_MAX} répliques au plus."));
        }
        for (index, line) in dialogues.iter().enumerate() {
            errors.max_chars(&format!("dialogues.{index}"), line, DIALOGUE_MAX_CHARS);
            errors.no_control(&format!("dialogues.{index}"), line);
        }
        errors.finish()?;
        let revealed = self.revealed && self.kind != CharacterKind::Player;
        Ok(Self {
            kind: self.kind,
            template: self.template,
            revealed,
            location: self.location,
            details: NpcDetails {
                behavior,
                dialogues,
                danger: self.details.danger,
            },
        })
    }
}

/// Création de personnages à partir d'un modèle : fiche, statistiques,
/// compétences et inventaire sont copiés.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateCopies {
    pub count: u32,
    /// Genre des personnages créés : un modèle peut devenir PNJ ou ennemi.
    pub kind: CharacterKind,
    /// Nom des personnages ; numéroté s'ils sont plusieurs.
    pub name: String,
}

impl TemplateCopies {
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        if self.count == 0 || self.count > TEMPLATE_COPIES_MAX {
            errors.push(
                "count",
                format!("De 1 à {TEMPLATE_COPIES_MAX} personnages à la fois."),
            );
        }
        let name = collapse_spaces(&self.name);
        if name.is_empty() {
            errors.push("name", "Le nom est obligatoire.");
        }
        // Place laissée au numéro.
        errors.max_chars("name", &name, CHARACTER_NAME_MAX_CHARS - 4);
        errors.no_control("name", &name);
        errors.finish()?;
        Ok(Self { name, ..self })
    }

    /// Les noms des personnages à créer.
    pub fn names(&self) -> Vec<String> {
        if self.count == 1 {
            vec![self.name.clone()]
        } else {
            (1..=self.count)
                .map(|n| format!("{} {n}", self.name))
                .collect()
        }
    }
}

coded_enum! {
    /// Ce que représente une faction.
    FactionKind {
        Kingdom => "kingdom", "Royaume", "Royaumes";
        Empire => "empire", "Empire", "Empires";
        Guild => "guild", "Guilde", "Guildes";
        Organization => "organization", "Organisation", "Organisations";
        Army => "army", "Armée", "Armées";
        Religion => "religion", "Religion", "Religions";
        NobleHouse => "noble_house", "Famille noble", "Familles nobles";
        People => "people", "Peuple", "Peuples";
        Civilization => "civilization", "Civilisation", "Civilisations";
        Corporation => "corporation", "Corporation", "Corporations";
        Criminal => "criminal", "Organisation criminelle", "Organisations criminelles";
        Other => "other", "Autre", "Autres";
    }
}

/// Rubriques de la fiche d'une faction. Les joueurs qui la connaissent lisent
/// la description et l'histoire ; ressources, objectifs et notes restent au
/// MJ.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FactionDetails {
    pub description: String,
    pub history: String,
    pub resources: String,
    pub objectives: String,
    pub gm_notes: String,
}

/// Membre d'une faction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactionMember {
    pub character: CharacterId,
    /// « Grand prêtre », « recrue »…
    #[serde(default)]
    pub role: String,
}

/// Faction telle qu'elle est enregistrée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Faction {
    pub id: FactionId,
    pub name: String,
    pub kind: FactionKind,
    pub emblem: Option<AssetId>,
    pub details: FactionDetails,
    pub leader: Option<CharacterId>,
    /// De 0 à 100 ; voir [`power_label`].
    pub power: u8,
    /// De 0 à 100 ; voir [`stability_label`].
    pub stability: u8,
    /// Les joueurs connaissent cette faction.
    pub revealed: bool,
    pub members: Vec<FactionMember>,
    /// Lieux qu'elle contrôle. Un lieu n'a qu'un maître.
    pub territory: Vec<LocationId>,
}

const fn fifty() -> u8 {
    50
}

/// Faction saisie par le MJ.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactionDraft {
    pub name: String,
    pub kind: FactionKind,
    #[serde(default)]
    pub details: FactionDetails,
    #[serde(default)]
    pub leader: Option<CharacterId>,
    #[serde(default = "fifty")]
    pub power: u8,
    #[serde(default = "fifty")]
    pub stability: u8,
    #[serde(default)]
    pub revealed: bool,
    #[serde(default)]
    pub members: Vec<FactionMember>,
    #[serde(default)]
    pub territory: Vec<LocationId>,
}

impl Faction {
    pub fn draft(&self) -> FactionDraft {
        FactionDraft {
            name: self.name.clone(),
            kind: self.kind,
            details: self.details.clone(),
            leader: self.leader,
            power: self.power,
            stability: self.stability,
            revealed: self.revealed,
            members: self.members.clone(),
            territory: self.territory.clone(),
        }
    }

    pub fn is_member(&self, character: CharacterId) -> bool {
        self.members.iter().any(|m| m.character == character)
    }
}

impl FactionDraft {
    /// Nettoie et valide. Erreurs sur `name`, `description`, `history`,
    /// `resources`, `objectives`, `gm_notes`, `power`, `stability`,
    /// `members`, `members.{n}.role`, `territory`.
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        let name = collapse_spaces(&self.name);
        if name.is_empty() {
            errors.push("name", "Donnez un nom à cette faction.");
        }
        errors.max_chars("name", &name, FACTION_NAME_MAX_CHARS);
        errors.no_control("name", &name);
        let details = FactionDetails {
            description: self.details.description.trim().to_owned(),
            history: self.details.history.trim().to_owned(),
            resources: self.details.resources.trim().to_owned(),
            objectives: self.details.objectives.trim().to_owned(),
            gm_notes: self.details.gm_notes.trim().to_owned(),
        };
        errors.max_chars("description", &details.description, FACTION_TEXT_MAX_CHARS);
        errors.max_chars("history", &details.history, FACTION_TEXT_MAX_CHARS);
        for (field, text) in [
            ("resources", &details.resources),
            ("objectives", &details.objectives),
            ("gm_notes", &details.gm_notes),
        ] {
            errors.max_chars(field, text, FACTION_SHORT_TEXT_MAX_CHARS);
        }
        if self.power > GAUGE_MAX {
            errors.push("power", "La puissance va de 0 à 100.");
        }
        if self.stability > GAUGE_MAX {
            errors.push("stability", "La stabilité va de 0 à 100.");
        }
        if self.members.len() > FACTION_MEMBERS_MAX {
            errors.push("members", format!("{FACTION_MEMBERS_MAX} membres au plus."));
        }
        let mut seen = HashSet::new();
        let mut members = Vec::with_capacity(self.members.len());
        for (index, member) in self.members.into_iter().enumerate() {
            if !seen.insert(member.character) {
                errors.push(
                    "members",
                    "Un personnage figure deux fois parmi les membres.",
                );
                continue;
            }
            let role = collapse_spaces(&member.role);
            let field = format!("members.{index}.role");
            errors.max_chars(&field, &role, MEMBER_ROLE_MAX_CHARS);
            errors.no_control(&field, &role);
            members.push(FactionMember {
                character: member.character,
                role,
            });
        }
        if self.territory.len() > FACTION_TERRITORY_MAX {
            errors.push(
                "territory",
                format!("{FACTION_TERRITORY_MAX} lieux au plus."),
            );
        }
        let mut places = HashSet::new();
        let territory: Vec<LocationId> = self
            .territory
            .into_iter()
            .filter(|l| places.insert(*l))
            .collect();
        errors.finish()?;
        Ok(Self {
            name,
            kind: self.kind,
            details,
            leader: self.leader,
            power: self.power,
            stability: self.stability,
            revealed: self.revealed,
            members,
            territory,
        })
    }
}

/// Vérifie que dirigeant, membres et territoire sont de la campagne.
/// `characters` : les personnages qui peuvent en faire partie (les modèles
/// en sont exclus).
pub fn check_faction_refs(
    draft: &FactionDraft,
    characters: &HashSet<CharacterId>,
    locations: &HashSet<LocationId>,
) -> Result<(), ValidationErrors> {
    let mut errors = Collector::default();
    if let Some(leader) = draft.leader
        && !characters.contains(&leader)
    {
        errors.push("leader", "Ce personnage n'existe plus, ou c'est un modèle.");
    }
    for (index, member) in draft.members.iter().enumerate() {
        if !characters.contains(&member.character) {
            errors.push(
                &format!("members.{index}.role"),
                "Ce personnage n'existe plus, ou c'est un modèle.",
            );
        }
    }
    if draft.territory.iter().any(|l| !locations.contains(l)) {
        errors.push(
            "territory",
            "Un de ces lieux n'existe plus : rechargez la page.",
        );
    }
    errors.finish()
}

/// Puissance en mots.
pub fn power_label(value: u8) -> &'static str {
    match value {
        0..=14 => "Insignifiante",
        15..=29 => "Faible",
        30..=44 => "Modeste",
        45..=59 => "Notable",
        60..=74 => "Grande",
        75..=89 => "Dominante",
        _ => "Écrasante",
    }
}

/// Stabilité en mots.
pub fn stability_label(value: u8) -> &'static str {
    match value {
        0..=14 => "Effondrée",
        15..=29 => "Chancelante",
        30..=44 => "Fragile",
        45..=59 => "Correcte",
        60..=74 => "Solide",
        75..=89 => "Très solide",
        _ => "Inébranlable",
    }
}

coded_enum! {
    /// Niveau d'une relation entre factions, de la meilleure à la pire.
    Standing {
        Allied => "allied", "Alliée", "Alliées";
        VeryFriendly => "very_friendly", "Très amicale", "Très amicales";
        Friendly => "friendly", "Amicale", "Amicales";
        Neutral => "neutral", "Neutre", "Neutres";
        Wary => "wary", "Méfiante", "Méfiantes";
        Rival => "rival", "Rivale", "Rivales";
        Hostile => "hostile", "Hostile", "Hostiles";
        AtWar => "at_war", "En guerre", "En guerre";
    }
}

coded_enum! {
    /// Ce que résume une relation, pour consulter le monde d'un coup d'œil.
    Stance {
        Alliance => "alliance", "Alliance", "Alliances";
        Friendship => "friendship", "Bonne entente", "Bonnes ententes";
        Neutrality => "neutrality", "Neutralité", "Neutralités";
        Rivalry => "rivalry", "Rivalité", "Rivalités";
        Conflict => "conflict", "Conflit", "Conflits";
    }
}

impl Standing {
    /// Rang, de 0 (alliée) à 7 (en guerre).
    pub fn rank(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }

    /// Décalé de `steps` crans : positif vers la guerre, négatif vers
    /// l'alliance. Borné aux extrêmes.
    pub fn shifted(self, steps: i32) -> Self {
        let last = Self::ALL.len() as i32 - 1;
        let rank = (self.rank() as i32 + steps).clamp(0, last);
        Self::ALL[rank as usize]
    }

    pub const fn stance(self) -> Stance {
        match self {
            Self::Allied | Self::VeryFriendly => Stance::Alliance,
            Self::Friendly => Stance::Friendship,
            Self::Neutral => Stance::Neutrality,
            Self::Wary | Self::Rival => Stance::Rivalry,
            Self::Hostile | Self::AtWar => Stance::Conflict,
        }
    }

    /// Valeur interne proposée pour ce niveau.
    pub const fn typical_value(self) -> i32 {
        match self {
            Self::Allied => 90,
            Self::VeryFriendly => 65,
            Self::Friendly => 35,
            Self::Neutral => 0,
            Self::Wary => -25,
            Self::Rival => -50,
            Self::Hostile => -75,
            Self::AtWar => -100,
        }
    }

    /// Hostile ou en guerre.
    pub const fn is_enmity(self) -> bool {
        matches!(self, Self::Hostile | Self::AtWar)
    }
}

coded_enum! {
    /// Qui connaît une relation entre factions.
    Secrecy {
        Public => "public", "Publique", "Publiques";
        Secret => "secret", "Secrète", "Secrètes";
        GmOnly => "gm_only", "Connue du MJ seul", "Connues du MJ seul";
    }
}

// `coded_enum!` ne permet pas `#[default]` sur une variante.
#[allow(clippy::derivable_impls)]
impl Default for Secrecy {
    fn default() -> Self {
        Self::Public
    }
}

/// Les termes d'une relation entre deux factions.
///
/// - `standing` : la vérité ; `official` : la façade qu'en voit le public
///   (« officiellement neutre, secrètement hostile »), `None` s'il n'y en a pas.
/// - Une relation **publique** est vue de tous les joueurs (sa façade s'il y
///   en a une) ; une relation **secrète**, seulement des joueurs dont un
///   personnage figure dans `known_by` ; une relation **connue du MJ seul**,
///   de personne. Les personnages de `known_by` voient la vérité.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelationTerms {
    pub standing: Standing,
    #[serde(default)]
    pub official: Option<Standing>,
    /// Valeur interne facultative, de −100 à 100.
    #[serde(default)]
    pub value: Option<i32>,
    #[serde(default)]
    pub secrecy: Secrecy,
    #[serde(default)]
    pub known_by: Vec<CharacterId>,
    #[serde(default)]
    pub note: String,
}

impl RelationTerms {
    pub fn new(standing: Standing) -> Self {
        Self {
            standing,
            official: None,
            value: None,
            secrecy: Secrecy::Public,
            known_by: Vec::new(),
            note: String::new(),
        }
    }

    /// Nettoie et valide. Erreurs sur `value`, `known_by`, `note`.
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        if let Some(value) = self.value
            && !(-RELATION_VALUE_MAX..=RELATION_VALUE_MAX).contains(&value)
        {
            errors.push("value", "La valeur interne va de −100 à 100.");
        }
        let mut seen = HashSet::new();
        let known_by: Vec<CharacterId> = self
            .known_by
            .into_iter()
            .filter(|c| seen.insert(*c))
            .collect();
        if known_by.len() > KNOWN_BY_MAX {
            errors.push("known_by", format!("{KNOWN_BY_MAX} personnages au plus."));
        }
        let note = self.note.trim().to_owned();
        errors.max_chars("note", &note, RELATION_NOTE_MAX_CHARS);
        errors.finish()?;
        Ok(Self {
            standing: self.standing,
            official: self.official.filter(|o| *o != self.standing),
            value: self.value,
            secrecy: self.secrecy,
            known_by,
            note,
        })
    }
}

/// Relation entre deux factions, rangée une fois par paire (`a < b`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactionRelation {
    pub a: FactionId,
    pub b: FactionId,
    #[serde(flatten)]
    pub terms: RelationTerms,
}

impl FactionRelation {
    /// L'autre faction de la paire, si `faction` en est.
    pub fn other(&self, faction: FactionId) -> Option<FactionId> {
        if self.a == faction {
            Some(self.b)
        } else if self.b == faction {
            Some(self.a)
        } else {
            None
        }
    }
}

/// Corps de `PUT /api/campaigns/{id}/faction-relations` : fixe la relation
/// entre deux factions, ou la retire (`terms` absent).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactionRelationChange {
    pub a: FactionId,
    pub b: FactionId,
    #[serde(default)]
    pub terms: Option<RelationTerms>,
}

impl FactionRelationChange {
    /// Paire ordonnée et termes validés.
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        if self.a == self.b {
            return Err(ValidationErrors {
                fields: vec![crate::FieldError {
                    field: "b".to_owned(),
                    message: "Une faction n'a pas de relation avec elle-même.".to_owned(),
                }],
            });
        }
        let (a, b) = pair(self.a, self.b);
        let terms = self.terms.map(RelationTerms::normalized).transpose()?;
        Ok(Self { a, b, terms })
    }
}

/// La paire rangée dans l'ordre de la base.
pub fn pair(a: FactionId, b: FactionId) -> (FactionId, FactionId) {
    // L'ordre des UUID est celui de leur forme texte, comparée par la base.
    if a <= b { (a, b) } else { (b, a) }
}

coded_enum! {
    /// Lien d'un personnage envers un autre.
    BondKind {
        Friendship => "friendship", "Amitié", "Amitiés";
        Love => "love", "Amour", "Amours";
        Rivalry => "rivalry", "Rivalité", "Rivalités";
        Trust => "trust", "Confiance", "Confiances";
        Distrust => "distrust", "Méfiance", "Méfiances";
        Respect => "respect", "Respect", "Respects";
        Hatred => "hatred", "Haine", "Haines";
        Loyalty => "loyalty", "Loyauté", "Loyautés";
        Debt => "debt", "Dette", "Dettes";
        Betrayal => "betrayal", "Trahison", "Trahisons";
        Kinship => "kinship", "Parenté", "Parentés";
    }
}

impl BondKind {
    /// Chaleureux (`Some(true)`), hostile (`Some(false)`) ou ni l'un ni
    /// l'autre (dette).
    pub const fn warmth(self) -> Option<bool> {
        match self {
            Self::Friendship
            | Self::Love
            | Self::Trust
            | Self::Respect
            | Self::Loyalty
            | Self::Kinship => Some(true),
            Self::Rivalry | Self::Distrust | Self::Hatred | Self::Betrayal => Some(false),
            Self::Debt => None,
        }
    }
}

coded_enum! {
    /// Qui connaît un lien entre personnages.
    BondSecrecy {
        Public => "public", "Connu de tous", "Connus de tous";
        Private => "private", "Connu des intéressés", "Connus des intéressés";
        GmOnly => "gm_only", "Connu du MJ seul", "Connus du MJ seul";
    }
}

// `coded_enum!` ne permet pas `#[default]` sur une variante.
#[allow(clippy::derivable_impls)]
impl Default for BondSecrecy {
    fn default() -> Self {
        Self::Public
    }
}

/// Intensité d'un lien en mots.
pub fn intensity_label(value: u8) -> &'static str {
    match value {
        0 | 1 => "léger",
        2 => "modéré",
        3 => "fort",
        4 => "très fort",
        _ => "absolu",
    }
}

const fn three() -> u8 {
    3
}

/// Lien orienté : `from` éprouve `kind` envers `to`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bond {
    pub id: BondId,
    #[serde(flatten)]
    pub draft: BondDraft,
}

/// Lien saisi par le MJ. Une même paire n'a qu'un lien de chaque genre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BondDraft {
    pub from: CharacterId,
    pub to: CharacterId,
    pub kind: BondKind,
    /// De 1 (léger) à 5 (absolu).
    #[serde(default = "three")]
    pub intensity: u8,
    #[serde(default)]
    pub secrecy: BondSecrecy,
    #[serde(default)]
    pub note: String,
}

impl BondDraft {
    /// Erreurs sur `to`, `intensity`, `note`.
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        if self.from == self.to {
            errors.push("to", "Un personnage ne se lie pas à lui-même.");
        }
        if !(1..=BOND_INTENSITY_MAX).contains(&self.intensity) {
            errors.push("intensity", "L'intensité va de 1 à 5.");
        }
        let note = self.note.trim().to_owned();
        errors.max_chars("note", &note, RELATION_NOTE_MAX_CHARS);
        errors.finish()?;
        Ok(Self { note, ..self })
    }
}

/// Une faction telle qu'un joueur la connaît.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerFaction {
    pub id: FactionId,
    pub name: String,
    pub kind: FactionKind,
    pub emblem: Option<AssetId>,
    pub description: String,
    pub history: String,
    /// Dirigeant, s'il est connu du joueur.
    pub leader: Option<CharacterId>,
    /// Membres connus du joueur.
    pub members: Vec<FactionMember>,
    /// Lieux contrôlés que le joueur connaît.
    pub territory: Vec<LocationId>,
}

/// Une relation entre factions telle qu'un joueur la voit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerRelation {
    pub a: FactionId,
    pub b: FactionId,
    /// Ce qu'il en sait : la façade, ou la vérité s'il la connaît.
    pub standing: Standing,
    /// Il connaît la vérité ; `official` est alors la façade, s'il y en a une.
    pub insight: bool,
    pub official: Option<Standing>,
}

/// Un personnage tel qu'un joueur le connaît : un membre du groupe, ou un PNJ
/// ou une créature que le MJ lui a fait connaître.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerKnownCharacter {
    pub id: CharacterId,
    pub name: String,
    pub concept: String,
    pub kind: CharacterKind,
    pub portrait: Option<AssetId>,
    /// Présentation, pour un PNJ ou une créature.
    pub description: String,
    /// Lieu où il se trouve, si le joueur connaît ce lieu.
    pub location: Option<LocationId>,
}

/// Un lien entre personnages tel qu'un joueur le voit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerBond {
    pub from: CharacterId,
    pub to: CharacterId,
    pub kind: BondKind,
    pub intensity: u8,
}

/// Ce qu'un joueur sait des habitants du monde.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PlayerSociety {
    pub factions: Vec<PlayerFaction>,
    pub relations: Vec<PlayerRelation>,
    pub characters: Vec<PlayerKnownCharacter>,
    pub bonds: Vec<PlayerBond>,
}

/// Ce dont dépend la vue d'un joueur.
pub struct SocietyInput<'a> {
    pub factions: &'a [Faction],
    pub relations: &'a [FactionRelation],
    pub bonds: &'a [Bond],
    pub characters: &'a [Character],
    /// Les personnages confiés au joueur.
    pub own: &'a HashSet<CharacterId>,
    /// Les personnages joueurs qu'il voit (les siens, plus ceux du groupe si
    /// le MJ le permet).
    pub party: &'a HashSet<CharacterId>,
    /// Les lieux qu'il connaît.
    pub revealed_locations: &'a HashSet<LocationId>,
}

impl SocietyInput<'_> {
    /// Les personnages que le joueur connaît.
    pub fn known_characters(&self) -> HashSet<CharacterId> {
        self.characters
            .iter()
            .filter(|c| self.party.contains(&c.id) || c.role.shown_as_npc())
            .map(|c| c.id)
            .collect()
    }

    /// Les factions qu'il connaît.
    pub fn known_factions(&self) -> HashSet<FactionId> {
        self.factions
            .iter()
            .filter(|f| f.revealed)
            .map(|f| f.id)
            .collect()
    }
}

/// Ce qu'un joueur sait des habitants du monde : factions révélées (fiche
/// publique), relations entre elles selon leur secret, personnages connus,
/// liens entre personnages connus selon leur secret.
pub fn player_society(input: &SocietyInput<'_>) -> PlayerSociety {
    let known = input.known_characters();
    let factions = input.known_factions();
    let characters = input
        .characters
        .iter()
        .filter(|c| known.contains(&c.id))
        .map(|c| PlayerKnownCharacter {
            id: c.id,
            name: c.name.clone(),
            concept: c.concept.clone(),
            kind: c.role.kind,
            portrait: c.portrait,
            description: if c.role.shown_as_npc() {
                c.description.clone()
            } else {
                String::new()
            },
            location: c
                .role
                .location
                .filter(|l| input.revealed_locations.contains(l)),
        })
        .collect();
    let player_factions = input
        .factions
        .iter()
        .filter(|f| f.revealed)
        .map(|f| PlayerFaction {
            id: f.id,
            name: f.name.clone(),
            kind: f.kind,
            emblem: f.emblem,
            description: f.details.description.clone(),
            history: f.details.history.clone(),
            leader: f.leader.filter(|l| known.contains(l)),
            members: f
                .members
                .iter()
                .filter(|m| known.contains(&m.character))
                .cloned()
                .collect(),
            territory: f
                .territory
                .iter()
                .copied()
                .filter(|l| input.revealed_locations.contains(l))
                .collect(),
        })
        .collect();
    let relations = input
        .relations
        .iter()
        .filter(|r| factions.contains(&r.a) && factions.contains(&r.b))
        .filter_map(|r| {
            let terms = &r.terms;
            let insight = terms.known_by.iter().any(|c| input.own.contains(c));
            let truth = PlayerRelation {
                a: r.a,
                b: r.b,
                standing: terms.standing,
                insight: true,
                official: terms.official,
            };
            match (terms.secrecy, insight) {
                (Secrecy::GmOnly, _) => None,
                (_, true) => Some(truth),
                (Secrecy::Secret, false) => None,
                (Secrecy::Public, false) => Some(PlayerRelation {
                    a: r.a,
                    b: r.b,
                    standing: terms.official.unwrap_or(terms.standing),
                    insight: false,
                    official: None,
                }),
            }
        })
        .collect();
    let bonds = input
        .bonds
        .iter()
        .map(|b| &b.draft)
        .filter(|b| known.contains(&b.from) && known.contains(&b.to))
        .filter(|b| match b.secrecy {
            BondSecrecy::Public => true,
            BondSecrecy::Private => input.own.contains(&b.from) || input.own.contains(&b.to),
            BondSecrecy::GmOnly => false,
        })
        .map(|b| PlayerBond {
            from: b.from,
            to: b.to,
            kind: b.kind,
            intensity: b.intensity,
        })
        .collect();
    PlayerSociety {
        factions: player_factions,
        relations,
        characters,
        bonds,
    }
}

/// Alliances, ententes, rivalités et conflits d'un coup d'œil : pour chaque
/// résumé, les paires de factions concernées (niveau réel).
pub fn stances(relations: &[FactionRelation]) -> BTreeMap<Stance, Vec<(FactionId, FactionId)>> {
    let mut by_stance: BTreeMap<Stance, Vec<(FactionId, FactionId)>> = BTreeMap::new();
    for relation in relations {
        by_stance
            .entry(relation.terms.standing.stance())
            .or_default()
            .push((relation.a, relation.b));
    }
    by_stance
}

/// Les ennemis (hostiles ou en guerre) de chaque faction.
pub fn enemies(relations: &[FactionRelation]) -> HashMap<FactionId, HashSet<FactionId>> {
    let mut map: HashMap<FactionId, HashSet<FactionId>> = HashMap::new();
    for relation in relations.iter().filter(|r| r.terms.standing.is_enmity()) {
        map.entry(relation.a).or_default().insert(relation.b);
        map.entry(relation.b).or_default().insert(relation.a);
    }
    map
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};
    use uuid::Uuid;

    use super::*;
    use crate::CampaignId;

    fn id<T: std::str::FromStr>(n: u128) -> T
    where
        T::Err: std::fmt::Debug,
    {
        Uuid::from_u128(n).to_string().parse().unwrap()
    }

    fn character(n: u128, kind: CharacterKind, revealed: bool) -> Character {
        Character {
            id: id(n),
            campaign_id: id::<CampaignId>(999),
            name: format!("Personnage {n}"),
            concept: String::new(),
            description: format!("Présentation {n}"),
            gm_notes: "secret".to_owned(),
            portrait: None,
            owner: None,
            sheet: Default::default(),
            role: CharacterRole {
                kind,
                revealed,
                ..Default::default()
            },
            created_at: DateTime::<Utc>::UNIX_EPOCH,
            updated_at: DateTime::<Utc>::UNIX_EPOCH,
        }
    }

    fn faction(n: u128, revealed: bool) -> Faction {
        Faction {
            id: id(n),
            name: format!("Faction {n}"),
            kind: FactionKind::Kingdom,
            emblem: None,
            details: FactionDetails {
                description: "publique".to_owned(),
                objectives: "secrets".to_owned(),
                ..Default::default()
            },
            leader: None,
            power: 50,
            stability: 50,
            revealed,
            members: vec![],
            territory: vec![],
        }
    }

    #[test]
    fn a_role_is_cleaned_and_player_characters_are_never_revealed_as_npcs() {
        let role = CharacterRole {
            kind: CharacterKind::Player,
            revealed: true,
            details: NpcDetails {
                behavior: "  Bourru  ".to_owned(),
                dialogues: vec!["  « Halte !  »  ".to_owned(), "   ".to_owned()],
                danger: Some(DangerLevel::Low),
            },
            ..Default::default()
        }
        .normalized()
        .unwrap();
        assert!(!role.revealed);
        assert_eq!(role.details.behavior, "Bourru");
        assert_eq!(role.details.dialogues, vec!["« Halte ! »".to_owned()]);

        let too_many = CharacterRole {
            kind: CharacterKind::Guard,
            details: NpcDetails {
                dialogues: vec!["Oui".to_owned(); DIALOGUES_MAX + 1],
                ..Default::default()
            },
            ..Default::default()
        };
        let errors = too_many.normalized().unwrap_err();
        assert!(errors.message_for("dialogues").is_some());
    }

    #[test]
    fn only_non_template_player_characters_are_playable() {
        let mut role = CharacterRole::default();
        assert!(role.playable());
        role.template = true;
        assert!(!role.playable());
        role.template = false;
        role.kind = CharacterKind::Boss;
        assert!(!role.playable());
        assert_eq!(CharacterKind::Boss.group(), KindGroup::Adversaries);
        assert_eq!(CharacterKind::Merchant.group(), KindGroup::Npcs);
    }

    #[test]
    fn template_copies_are_numbered_when_there_are_several() {
        let one = TemplateCopies {
            count: 1,
            kind: CharacterKind::Guard,
            name: " Garde  du port ".to_owned(),
        }
        .normalized()
        .unwrap();
        assert_eq!(one.names(), vec!["Garde du port".to_owned()]);
        let three = TemplateCopies { count: 3, ..one };
        assert_eq!(three.names()[2], "Garde du port 3");
        let none = TemplateCopies {
            count: 0,
            kind: CharacterKind::Guard,
            name: String::new(),
        };
        let errors = none.normalized().unwrap_err();
        assert!(errors.message_for("count").is_some());
        assert!(errors.message_for("name").is_some());
    }

    #[test]
    fn a_faction_draft_is_cleaned_and_checked() {
        let a: CharacterId = id(1);
        let draft = FactionDraft {
            name: "  Ordre   d'Argent ".to_owned(),
            kind: FactionKind::Religion,
            details: FactionDetails::default(),
            leader: Some(a),
            power: 101,
            stability: 40,
            revealed: false,
            members: vec![
                FactionMember {
                    character: a,
                    role: " Grand  prêtre ".to_owned(),
                },
                FactionMember {
                    character: a,
                    role: String::new(),
                },
            ],
            territory: vec![id(5), id(5)],
        };
        let errors = draft.clone().normalized().unwrap_err();
        assert!(errors.message_for("power").is_some());
        assert!(errors.message_for("members").is_some());

        let mut fixed = draft;
        fixed.power = 70;
        fixed.members.pop();
        let fixed = fixed.normalized().unwrap();
        assert_eq!(fixed.name, "Ordre d'Argent");
        assert_eq!(fixed.members[0].role, "Grand prêtre");
        assert_eq!(fixed.territory.len(), 1);

        let characters = HashSet::new();
        let locations = HashSet::from([id::<LocationId>(5)]);
        let errors = check_faction_refs(&fixed, &characters, &locations).unwrap_err();
        assert!(errors.message_for("leader").is_some());
        assert_eq!(power_label(fixed.power), "Grande");
        assert_eq!(stability_label(10), "Effondrée");
    }

    #[test]
    fn standings_shift_and_summarise() {
        assert_eq!(Standing::Hostile.shifted(1), Standing::AtWar);
        assert_eq!(Standing::AtWar.shifted(3), Standing::AtWar);
        assert_eq!(Standing::Neutral.shifted(-1), Standing::Friendly);
        assert_eq!(Standing::Allied.shifted(-1), Standing::Allied);
        assert_eq!(Standing::Rival.stance(), Stance::Rivalry);
        assert!(Standing::AtWar.is_enmity());
    }

    #[test]
    fn a_relation_change_orders_its_pair_and_drops_a_facade_equal_to_the_truth() {
        let (a, b): (FactionId, FactionId) = (id(2), id(1));
        let change = FactionRelationChange {
            a,
            b,
            terms: Some(RelationTerms {
                official: Some(Standing::Hostile),
                value: Some(-80),
                ..RelationTerms::new(Standing::Hostile)
            }),
        }
        .normalized()
        .unwrap();
        assert_eq!((change.a, change.b), (b, a));
        assert_eq!(change.terms.as_ref().unwrap().official, None);

        let same = FactionRelationChange {
            a,
            b: a,
            terms: None,
        };
        assert!(same.normalized().is_err());
        let out_of_range = RelationTerms {
            value: Some(150),
            ..RelationTerms::new(Standing::Neutral)
        };
        assert!(out_of_range.normalized().is_err());
    }

    #[test]
    fn a_bond_needs_two_characters_and_a_sensible_intensity() {
        let draft = BondDraft {
            from: id(1),
            to: id(1),
            kind: BondKind::Love,
            intensity: 9,
            secrecy: BondSecrecy::Private,
            note: String::new(),
        };
        let errors = draft.normalized().unwrap_err();
        assert!(errors.message_for("to").is_some());
        assert!(errors.message_for("intensity").is_some());
        assert_eq!(BondKind::Debt.warmth(), None);
        assert_eq!(intensity_label(5), "absolu");
    }

    #[test]
    fn a_player_sees_only_what_the_gm_reveals() {
        // 1 : son personnage ; 2 : un autre joueur du groupe ; 3 : PNJ connu ;
        // 4 : PNJ inconnu ; 5 : PNJ connu mais modèle.
        let mut template = character(5, CharacterKind::Guard, true);
        template.role.template = true;
        let characters = vec![
            character(1, CharacterKind::Player, false),
            character(2, CharacterKind::Player, false),
            character(3, CharacterKind::Merchant, true),
            character(4, CharacterKind::Boss, false),
            template,
        ];
        let mut known_faction = faction(10, true);
        known_faction.leader = Some(id(4));
        known_faction.members = vec![
            FactionMember {
                character: id(3),
                role: "Trésorier".to_owned(),
            },
            FactionMember {
                character: id(4),
                role: "Maître".to_owned(),
            },
        ];
        known_faction.territory = vec![id(100), id(101)];
        let factions = vec![known_faction, faction(11, true), faction(12, false)];
        let relation = |a: u128, b: u128, terms: RelationTerms| FactionRelation {
            a: id(a),
            b: id(b),
            terms,
        };
        let relations = vec![
            // Publique avec façade : le joueur voit la façade.
            relation(
                10,
                11,
                RelationTerms {
                    official: Some(Standing::Neutral),
                    ..RelationTerms::new(Standing::Hostile)
                },
            ),
            // Avec une faction inconnue : rien.
            relation(10, 12, RelationTerms::new(Standing::Allied)),
        ];
        let bond = |n: u128, from: u128, to: u128, secrecy: BondSecrecy| Bond {
            id: id(n),
            draft: BondDraft {
                from: id(from),
                to: id(to),
                kind: BondKind::Debt,
                intensity: 2,
                secrecy,
                note: "note du MJ".to_owned(),
            },
        };
        let bonds = vec![
            bond(20, 1, 3, BondSecrecy::Private),
            bond(21, 2, 3, BondSecrecy::Private),
            bond(22, 2, 3, BondSecrecy::Public),
            bond(23, 3, 4, BondSecrecy::Public),
            bond(24, 1, 3, BondSecrecy::GmOnly),
        ];
        let own = HashSet::from([id::<CharacterId>(1)]);
        let party = HashSet::from([id::<CharacterId>(1), id(2)]);
        let revealed_locations = HashSet::from([id::<LocationId>(100)]);
        let input = SocietyInput {
            factions: &factions,
            relations: &relations,
            bonds: &bonds,
            characters: &characters,
            own: &own,
            party: &party,
            revealed_locations: &revealed_locations,
        };
        let seen = player_society(&input);
        let names: Vec<&str> = seen.characters.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Personnage 1", "Personnage 2", "Personnage 3"]);
        assert_eq!(seen.characters[0].description, "");
        assert_eq!(seen.characters[2].description, "Présentation 3");

        assert_eq!(seen.factions.len(), 2);
        let first = &seen.factions[0];
        assert_eq!(first.leader, None, "dirigeant inconnu du joueur");
        assert_eq!(first.members.len(), 1);
        assert_eq!(first.territory, vec![id::<LocationId>(100)]);

        assert_eq!(seen.relations.len(), 1);
        assert_eq!(seen.relations[0].standing, Standing::Neutral);
        assert!(!seen.relations[0].insight);

        let bond_ids: Vec<(CharacterId, CharacterId)> =
            seen.bonds.iter().map(|b| (b.from, b.to)).collect();
        assert_eq!(bond_ids, vec![(id(1), id(3)), (id(2), id(3))]);

        // Son personnage connaît le secret : il voit la vérité et la façade.
        let variant = |secrecy: Secrecy, known_by: Vec<CharacterId>| {
            let mut changed = relations.clone();
            changed[0].terms.secrecy = secrecy;
            changed[0].terms.known_by = known_by;
            changed
        };
        let secret = variant(Secrecy::Secret, vec![]);
        let seen = player_society(&SocietyInput {
            relations: &secret,
            ..input
        });
        assert!(seen.relations.is_empty());
        let shared = variant(Secrecy::Secret, vec![id(1)]);
        let seen = player_society(&SocietyInput {
            relations: &shared,
            ..input
        });
        assert_eq!(seen.relations[0].standing, Standing::Hostile);
        assert_eq!(seen.relations[0].official, Some(Standing::Neutral));
        assert!(seen.relations[0].insight);
        let hidden = variant(Secrecy::GmOnly, vec![id(1)]);
        let seen = player_society(&SocietyInput {
            relations: &hidden,
            ..input
        });
        assert!(seen.relations.is_empty());
    }
}
