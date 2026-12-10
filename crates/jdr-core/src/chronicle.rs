//! La chronique du monde : événements politiques et simulation (phase 5).
//!
//! Un **événement** raconte ce qui arrive (déclaration de guerre, coup
//! d'État, pénurie…) et peut avoir des **effets** sur le monde : relation
//! entre deux factions, maître d'un lieu, dirigeant, puissance, stabilité,
//! lien entre deux personnages. Appliquer un événement note, pour chaque
//! effet, l'état d'avant : l'annuler le rétablit.
//!
//! Le MJ écrit ses événements ; la **simulation** en propose, selon des règles
//! qu'il règle ([`SimulationSettings`]). Le MJ garde la main : il valide,
//! rejette, annule, ou garde un événement pour le récit sans ses effets.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::society::{BOND_INTENSITY_MAX, BondKind, FactionKind, GAUGE_MAX, Standing, pair};
use crate::validation::{Collector, collapse_spaces};
use crate::{CharacterId, FactionId, LocationId, ValidationErrors, WorldEventId};

pub const EVENT_TITLE_MAX_CHARS: usize = 160;
pub const EVENT_TEXT_MAX_CHARS: usize = 10_000;
/// Date en jeu, libre : « An 302, printemps », « troisième lune »…
pub const EVENT_DATE_MAX_CHARS: usize = 80;
pub const EVENT_EFFECTS_MAX: usize = 30;
/// Factions, lieux et personnages liés à un événement, chacun.
pub const EVENT_LINKS_MAX: usize = 50;
/// Événements au plus dans une campagne.
pub const EVENTS_MAX: usize = 10_000;
pub const CUSTOM_RULES_MAX: usize = 30;
pub const CUSTOM_RULE_TEXT_MAX_CHARS: usize = 2_000;
/// Un mois entre deux tours, au plus.
pub const SIMULATION_INTERVAL_MAX_HOURS: u32 = 24 * 30;
pub const SIMULATION_PENDING_MAX: u32 = 100;
pub const SIMULATION_PER_TICK_MAX: u32 = 20;
/// Écart de puissance ou de stabilité d'une règle personnalisée.
pub const CUSTOM_DELTA_MAX: i8 = 50;

// Seuils des règles de la simulation (voir `RuleKind::description`).
/// Puissance minimale des deux camps pour qu'une guerre éclate.
pub const WAR_MIN_POWER: u8 = 30;
/// Stabilité sous laquelle un camp épuisé signe la paix.
pub const PEACE_MAX_STABILITY: u8 = 30;
/// Avance de puissance qu'il faut pour conquérir un lieu.
pub const CONQUEST_MARGIN: u8 = 15;
pub const CRISIS_MAX_STABILITY: u8 = 25;
pub const COUP_MAX_STABILITY: u8 = 20;
pub const REBELLION_MAX_STABILITY: u8 = 15;
pub const GROWTH_MIN_STABILITY: u8 = 60;
/// Stabilité jusqu'à laquelle une faction en paix se rétablit.
pub const RECOVERY_CEILING: u8 = 60;

coded_enum! {
    /// Genre d'un événement.
    EventKind {
        WarPreparation => "war_preparation", "Préparatifs de guerre", "Préparatifs de guerre";
        WarDeclared => "war_declared", "Déclaration de guerre", "Déclarations de guerre";
        Conquest => "conquest", "Conquête", "Conquêtes";
        TerritoryLost => "territory_lost", "Perte de territoire", "Pertes de territoire";
        Treaty => "treaty", "Traité", "Traités";
        Alliance => "alliance", "Alliance", "Alliances";
        Rapprochement => "rapprochement", "Rapprochement", "Rapprochements";
        DiplomaticBreak => "diplomatic_break", "Rupture diplomatique", "Ruptures diplomatiques";
        Rebellion => "rebellion", "Rébellion", "Rébellions";
        Coup => "coup", "Coup d'État", "Coups d'État";
        LeaderChange => "leader_change", "Changement de dirigeant", "Changements de dirigeant";
        Assassination => "assassination", "Assassinat", "Assassinats";
        Crisis => "crisis", "Crise", "Crises";
        Shortage => "shortage", "Pénurie", "Pénuries";
        Influence => "influence", "Montée en influence", "Montées en influence";
        Recovery => "recovery", "Apaisement", "Apaisements";
        Other => "other", "Autre événement", "Autres événements";
    }
}

coded_enum! {
    /// Où en est un événement.
    EventStatus {
        Proposed => "proposed", "Proposé", "Proposés";
        Applied => "applied", "Appliqué", "Appliqués";
        Narrative => "narrative", "Narratif", "Narratifs";
        Cancelled => "cancelled", "Annulé", "Annulés";
        Rejected => "rejected", "Rejeté", "Rejetés";
    }
}

coded_enum! {
    /// Qui a écrit l'événement.
    EventOrigin {
        Gm => "gm", "MJ", "MJ";
        Simulation => "simulation", "Simulation", "Simulation";
    }
}

coded_enum! {
    /// Décision du MJ sur un événement.
    EventDecision {
        Apply => "apply", "Valider et appliquer", "Valider et appliquer";
        Reject => "reject", "Rejeter", "Rejeter";
        Cancel => "cancel", "Annuler ses effets", "Annuler ses effets";
        Narrate => "narrate", "Garder pour le récit, sans effets", "Garder pour le récit";
    }
}

/// Ce que fait une décision aux effets de l'événement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectsChange {
    Apply,
    Revert,
    Keep,
}

impl EventStatus {
    /// Le nouvel état et ce qu'il advient des effets ; `None` si la décision
    /// n'a pas de sens dans cet état.
    pub fn decide(self, decision: EventDecision) -> Option<(Self, EffectsChange)> {
        use EventDecision as D;
        use EventStatus as S;
        match (self, decision) {
            (S::Proposed | S::Narrative | S::Rejected | S::Cancelled, D::Apply) => {
                Some((S::Applied, EffectsChange::Apply))
            }
            (S::Proposed, D::Reject) => Some((S::Rejected, EffectsChange::Keep)),
            (S::Applied, D::Cancel) => Some((S::Cancelled, EffectsChange::Revert)),
            (S::Applied, D::Narrate) => Some((S::Narrative, EffectsChange::Revert)),
            (S::Proposed | S::Rejected | S::Cancelled, D::Narrate) => {
                Some((S::Narrative, EffectsChange::Keep))
            }
            _ => None,
        }
    }

    /// Fait partie de l'histoire du monde (vue des joueurs, si public).
    pub const fn is_history(self) -> bool {
        matches!(self, Self::Applied | Self::Narrative)
    }
}

/// Un effet d'événement : l'état visé d'une chose du monde. Avant
/// application, c'est la cible ; enregistré comme « avant », c'est l'état
/// trouvé.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Effect {
    /// Relation entre deux factions ; `None` : pas de relation (seulement
    /// comme état d'avant). Seul le niveau réel change : façade, secret et
    /// note restent.
    Standing {
        a: FactionId,
        b: FactionId,
        standing: Option<Standing>,
    },
    /// Maître d'un lieu ; `None` : lieu indépendant.
    Territory {
        location: LocationId,
        faction: Option<FactionId>,
    },
    Leader {
        faction: FactionId,
        leader: Option<CharacterId>,
    },
    Power {
        faction: FactionId,
        value: u8,
    },
    Stability {
        faction: FactionId,
        value: u8,
    },
    /// Lien entre deux personnages ; `None` : pas de lien de ce genre.
    Bond {
        from: CharacterId,
        to: CharacterId,
        kind: BondKind,
        intensity: Option<u8>,
    },
}

/// Ce sur quoi porte un effet : deux effets d'un même événement ne visent pas
/// la même chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EffectTarget {
    Standing(FactionId, FactionId),
    Territory(LocationId),
    Leader(FactionId),
    Power(FactionId),
    Stability(FactionId),
    Bond(CharacterId, CharacterId, BondKind),
}

impl Effect {
    pub fn target(&self) -> EffectTarget {
        match *self {
            Self::Standing { a, b, .. } => {
                let (a, b) = pair(a, b);
                EffectTarget::Standing(a, b)
            }
            Self::Territory { location, .. } => EffectTarget::Territory(location),
            Self::Leader { faction, .. } => EffectTarget::Leader(faction),
            Self::Power { faction, .. } => EffectTarget::Power(faction),
            Self::Stability { faction, .. } => EffectTarget::Stability(faction),
            Self::Bond { from, to, kind, .. } => EffectTarget::Bond(from, to, kind),
        }
    }

    pub fn factions(&self) -> Vec<FactionId> {
        match *self {
            Self::Standing { a, b, .. } => vec![a, b],
            Self::Territory { faction, .. } => faction.into_iter().collect(),
            Self::Leader { faction, .. }
            | Self::Power { faction, .. }
            | Self::Stability { faction, .. } => vec![faction],
            Self::Bond { .. } => vec![],
        }
    }

    pub fn locations(&self) -> Vec<LocationId> {
        match *self {
            Self::Territory { location, .. } => vec![location],
            _ => vec![],
        }
    }

    pub fn characters(&self) -> Vec<CharacterId> {
        match *self {
            Self::Leader { leader, .. } => leader.into_iter().collect(),
            Self::Bond { from, to, .. } => vec![from, to],
            _ => vec![],
        }
    }

    /// Valide un effet demandé. Erreurs sur `effects.{index}`.
    fn check(&self, index: usize, errors: &mut Collector) {
        let field = format!("effects.{index}");
        match *self {
            Self::Standing { a, b, standing } => {
                if a == b {
                    errors.push(&field, "Une faction n'a pas de relation avec elle-même.");
                }
                if standing.is_none() {
                    errors.push(&field, "Choisissez le niveau de la relation.");
                }
            }
            Self::Power { value, .. } | Self::Stability { value, .. } if value > GAUGE_MAX => {
                errors.push(&field, "La valeur va de 0 à 100.");
            }
            Self::Bond {
                from,
                to,
                intensity,
                ..
            } => {
                if from == to {
                    errors.push(&field, "Un personnage ne se lie pas à lui-même.");
                }
                if let Some(intensity) = intensity
                    && !(1..=BOND_INTENSITY_MAX).contains(&intensity)
                {
                    errors.push(&field, "L'intensité va de 1 à 5.");
                }
            }
            _ => {}
        }
    }

    /// La forme rangée (paire de factions ordonnée).
    fn ordered(self) -> Self {
        match self {
            Self::Standing { a, b, standing } => {
                let (a, b) = pair(a, b);
                Self::Standing { a, b, standing }
            }
            other => other,
        }
    }
}

/// Un effet et l'état trouvé quand il a été appliqué.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppliedEffect {
    pub effect: Effect,
    /// Rempli à l'application ; sert à l'annuler.
    #[serde(default)]
    pub before: Option<Effect>,
}

/// Événement saisi par le MJ, ou proposé par la simulation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldEventDraft {
    pub kind: EventKind,
    pub title: String,
    #[serde(default)]
    pub description: String,
    /// Date en jeu, en texte libre.
    #[serde(default)]
    pub date: String,
    /// Connu des joueurs : il figure dans leur chronique.
    #[serde(default)]
    pub public: bool,
    #[serde(default)]
    pub factions: Vec<FactionId>,
    #[serde(default)]
    pub locations: Vec<LocationId>,
    #[serde(default)]
    pub characters: Vec<CharacterId>,
    #[serde(default)]
    pub effects: Vec<Effect>,
}

fn dedupe<T: Copy + Eq + std::hash::Hash>(items: Vec<T>) -> Vec<T> {
    let mut seen = HashSet::new();
    items.into_iter().filter(|i| seen.insert(*i)).collect()
}

impl WorldEventDraft {
    /// Nettoie et valide ; les factions, lieux et personnages visés par les
    /// effets rejoignent les liens de l'événement. Erreurs sur `title`,
    /// `description`, `date`, `factions`, `locations`, `characters`,
    /// `effects` et `effects.{n}`.
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        let title = collapse_spaces(&self.title);
        if title.is_empty() {
            errors.push("title", "Donnez un titre à cet événement.");
        }
        errors.max_chars("title", &title, EVENT_TITLE_MAX_CHARS);
        errors.no_control("title", &title);
        let description = self.description.trim().to_owned();
        errors.max_chars("description", &description, EVENT_TEXT_MAX_CHARS);
        let date = collapse_spaces(&self.date);
        errors.max_chars("date", &date, EVENT_DATE_MAX_CHARS);
        errors.no_control("date", &date);
        if self.effects.len() > EVENT_EFFECTS_MAX {
            errors.push("effects", format!("{EVENT_EFFECTS_MAX} effets au plus."));
        }
        let mut targets = HashSet::new();
        let effects: Vec<Effect> = self.effects.into_iter().map(Effect::ordered).collect();
        for (index, effect) in effects.iter().enumerate() {
            effect.check(index, &mut errors);
            if !targets.insert(effect.target()) {
                errors.push(
                    &format!("effects.{index}"),
                    "Un autre effet de cet événement porte déjà sur la même chose.",
                );
            }
        }
        let mut factions = self.factions;
        let mut locations = self.locations;
        let mut characters = self.characters;
        for (field, len) in [
            ("factions", factions.len()),
            ("locations", locations.len()),
            ("characters", characters.len()),
        ] {
            if len > EVENT_LINKS_MAX {
                errors.push(field, format!("{EVENT_LINKS_MAX} au plus."));
            }
        }
        errors.finish()?;
        for effect in &effects {
            factions.extend(effect.factions());
            locations.extend(effect.locations());
            characters.extend(effect.characters());
        }
        Ok(Self {
            kind: self.kind,
            title,
            description,
            date,
            public: self.public,
            factions: dedupe(factions),
            locations: dedupe(locations),
            characters: dedupe(characters),
            effects,
        })
    }
}

/// Vérifie que tout ce que l'événement nomme est de la campagne.
pub fn check_event_refs(
    draft: &WorldEventDraft,
    factions: &HashSet<FactionId>,
    locations: &HashSet<LocationId>,
    characters: &HashSet<CharacterId>,
) -> Result<(), ValidationErrors> {
    let mut errors = Collector::default();
    if draft.factions.iter().any(|f| !factions.contains(f)) {
        errors.push(
            "factions",
            "Une de ces factions n'existe plus : rechargez la page.",
        );
    }
    if draft.locations.iter().any(|l| !locations.contains(l)) {
        errors.push(
            "locations",
            "Un de ces lieux n'existe plus : rechargez la page.",
        );
    }
    if draft.characters.iter().any(|c| !characters.contains(c)) {
        errors.push(
            "characters",
            "Un de ces personnages n'existe plus : rechargez la page.",
        );
    }
    errors.finish()
}

/// Corps de `POST /api/campaigns/{id}/events` : un événement et son état de
/// départ (proposé, appliqué tout de suite, ou narratif).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewWorldEvent {
    #[serde(flatten)]
    pub draft: WorldEventDraft,
    pub status: EventStatus,
}

/// Événement tel qu'il est enregistré.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldEvent {
    pub id: WorldEventId,
    pub kind: EventKind,
    pub title: String,
    pub description: String,
    pub date: String,
    pub public: bool,
    pub factions: Vec<FactionId>,
    pub locations: Vec<LocationId>,
    pub characters: Vec<CharacterId>,
    pub effects: Vec<AppliedEffect>,
    pub status: EventStatus,
    pub origin: EventOrigin,
    /// Règle de la simulation qui l'a proposé.
    pub rule: Option<RuleKind>,
    /// Tour de simulation où il a été proposé.
    pub turn: Option<u32>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl WorldEvent {
    pub fn draft(&self) -> WorldEventDraft {
        WorldEventDraft {
            kind: self.kind,
            title: self.title.clone(),
            description: self.description.clone(),
            date: self.date.clone(),
            public: self.public,
            factions: self.factions.clone(),
            locations: self.locations.clone(),
            characters: self.characters.clone(),
            effects: self.effects.iter().map(|e| e.effect.clone()).collect(),
        }
    }
}

coded_enum! {
    /// Règles de la simulation du monde.
    RuleKind {
        Mobilization => "mobilization", "Préparatifs de guerre", "Préparatifs de guerre";
        War => "war", "Déclaration de guerre", "Déclarations de guerre";
        WarToll => "war_toll", "Usure de la guerre", "Usures de la guerre";
        Conquest => "conquest", "Conquête", "Conquêtes";
        Peace => "peace", "Traité de paix", "Traités de paix";
        Rupture => "rupture", "Rupture diplomatique", "Ruptures diplomatiques";
        Rapprochement => "rapprochement", "Ennemi commun", "Ennemis communs";
        Alliance => "alliance", "Alliance", "Alliances";
        Growth => "growth", "Montée en influence", "Montées en influence";
        Recovery => "recovery", "Apaisement", "Apaisements";
        Crisis => "crisis", "Crise", "Crises";
        Rebellion => "rebellion", "Rébellion", "Rébellions";
        Coup => "coup", "Coup d'État", "Coups d'État";
        Assassination => "assassination", "Assassinat", "Assassinats";
    }
}

impl RuleKind {
    /// Quand la règle s'applique et ce qu'elle fait.
    pub const fn description(self) -> &'static str {
        match self {
            Self::Mobilization => {
                "Deux factions hostiles : la plus puissante se prépare à la guerre (puissance +5)."
            }
            Self::War => {
                "Deux factions hostiles, de puissance 30 au moins chacune, entrent en guerre."
            }
            Self::WarToll => "Une faction en guerre s'use : stabilité −5, puissance −3.",
            Self::Conquest => {
                "En guerre, une faction plus puissante de 15 points prend un lieu à l'autre \
                 (puissance +5 pour elle, −5 pour l'autre)."
            }
            Self::Peace => {
                "Deux factions en guerre, dont l'une a une stabilité de 30 au plus, signent la \
                 paix : elles restent hostiles."
            }
            Self::Rupture => "Deux factions rivales rompent : elles deviennent hostiles.",
            Self::Rapprochement => {
                "Deux factions neutres ou méfiantes qui ont un ennemi commun se rapprochent \
                 d'un cran."
            }
            Self::Alliance => "Deux factions très amicales s'allient.",
            Self::Growth => {
                "Une faction en paix, de stabilité 60 au moins, étend son influence \
                 (puissance +5)."
            }
            Self::Recovery => {
                "Une faction en paix, de stabilité inférieure à 60, retrouve le calme \
                 (stabilité +5)."
            }
            Self::Crisis => {
                "Une faction de stabilité 25 au plus traverse une crise (stabilité −10, \
                 puissance −5)."
            }
            Self::Rebellion => {
                "Une faction de stabilité 15 au plus perd un lieu, qui devient indépendant \
                 (puissance −10)."
            }
            Self::Coup => {
                "Une faction de stabilité 20 au plus change de dirigeant : un autre membre \
                 prend le pouvoir (stabilité +10)."
            }
            Self::Assassination => {
                "Le dirigeant d'une faction qui a des ennemis est assassiné (stabilité −15)."
            }
        }
    }

    /// Chance par défaut, en pour cent, à chaque tour et pour chaque cas.
    pub const fn default_chance(self) -> u8 {
        match self {
            Self::Mobilization | Self::Peace | Self::Growth | Self::Rebellion => 15,
            Self::War | Self::Rupture | Self::Rapprochement | Self::Alliance | Self::Coup => 10,
            Self::WarToll => 50,
            Self::Conquest => 20,
            Self::Recovery => 30,
            Self::Crisis => 25,
            Self::Assassination => 3,
        }
    }
}

/// Réglage d'une règle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleSetting {
    pub rule: RuleKind,
    pub enabled: bool,
    /// Chance, en pour cent, à chaque tour et pour chaque cas.
    pub chance: u8,
}

/// Événement aléatoire écrit par le MJ : à chaque tour, il a `chance` pour
/// cent de toucher une faction tirée au sort (du genre `target`, s'il est
/// donné). `{faction}` dans le titre ou le récit est remplacé par son nom.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomRule {
    pub title: String,
    pub kind: EventKind,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub target: Option<FactionKind>,
    pub chance: u8,
    /// Écart de puissance, de −50 à 50.
    #[serde(default)]
    pub power: i8,
    /// Écart de stabilité, de −50 à 50.
    #[serde(default)]
    pub stability: i8,
    #[serde(default = "yes")]
    pub enabled: bool,
}

const fn yes() -> bool {
    true
}

/// Réglages de la simulation d'une campagne.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimulationSettings {
    /// La simulation est en service.
    pub enabled: bool,
    /// Suspendue : plus de tour automatique (le MJ peut toujours en lancer
    /// un).
    pub paused: bool,
    /// Heures entre deux tours automatiques ; 0 : seulement à la demande.
    pub interval_hours: u32,
    /// Les événements proposés sont appliqués sans attendre la validation.
    pub auto_apply: bool,
    /// Événements au plus par tour.
    pub per_tick: u32,
    /// Plus de tour automatique tant que tant d'événements attendent une
    /// décision.
    pub max_pending: u32,
    pub rules: Vec<RuleSetting>,
    #[serde(default)]
    pub custom: Vec<CustomRule>,
}

impl Default for SimulationSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            paused: false,
            interval_hours: 24,
            auto_apply: false,
            per_tick: 5,
            max_pending: 20,
            rules: RuleKind::ALL
                .into_iter()
                .map(|rule| RuleSetting {
                    rule,
                    enabled: true,
                    chance: rule.default_chance(),
                })
                .collect(),
            custom: Vec::new(),
        }
    }
}

impl SimulationSettings {
    /// Nettoie et valide : chaque règle figure une fois, dans l'ordre (les
    /// absentes reprennent leur réglage par défaut). Erreurs sur
    /// `interval_hours`, `per_tick`, `max_pending`, `rules.{n}.chance`,
    /// `custom` et `custom.{n}.{title, description, chance, power,
    /// stability}`.
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        if self.interval_hours > SIMULATION_INTERVAL_MAX_HOURS {
            errors.push(
                "interval_hours",
                format!("{SIMULATION_INTERVAL_MAX_HOURS} heures au plus entre deux tours."),
            );
        }
        if self.per_tick == 0 || self.per_tick > SIMULATION_PER_TICK_MAX {
            errors.push(
                "per_tick",
                format!("De 1 à {SIMULATION_PER_TICK_MAX} événements par tour."),
            );
        }
        if self.max_pending == 0 || self.max_pending > SIMULATION_PENDING_MAX {
            errors.push(
                "max_pending",
                format!("De 1 à {SIMULATION_PENDING_MAX} événements en attente."),
            );
        }
        let rules = RuleKind::ALL
            .into_iter()
            .enumerate()
            .map(|(index, rule)| {
                let setting = self
                    .rules
                    .iter()
                    .find(|s| s.rule == rule)
                    .cloned()
                    .unwrap_or(RuleSetting {
                        rule,
                        enabled: true,
                        chance: rule.default_chance(),
                    });
                if setting.chance > 100 {
                    errors.push(
                        &format!("rules.{index}.chance"),
                        "La chance va de 0 à 100 %.",
                    );
                }
                setting
            })
            .collect();
        if self.custom.len() > CUSTOM_RULES_MAX {
            errors.push(
                "custom",
                format!("{CUSTOM_RULES_MAX} événements personnalisés au plus."),
            );
        }
        let mut custom = Vec::with_capacity(self.custom.len());
        for (index, rule) in self.custom.into_iter().enumerate() {
            let field = |part: &str| format!("custom.{index}.{part}");
            let title = collapse_spaces(&rule.title);
            if title.is_empty() {
                errors.push(&field("title"), "Donnez un titre à cet événement.");
            }
            errors.max_chars(&field("title"), &title, EVENT_TITLE_MAX_CHARS);
            errors.no_control(&field("title"), &title);
            let description = rule.description.trim().to_owned();
            errors.max_chars(
                &field("description"),
                &description,
                CUSTOM_RULE_TEXT_MAX_CHARS,
            );
            if rule.chance > 100 {
                errors.push(&field("chance"), "La chance va de 0 à 100 %.");
            }
            for (part, delta) in [("power", rule.power), ("stability", rule.stability)] {
                if !(-CUSTOM_DELTA_MAX..=CUSTOM_DELTA_MAX).contains(&delta) {
                    errors.push(&field(part), "L'écart va de −50 à 50.");
                }
            }
            custom.push(CustomRule {
                title,
                description,
                ..rule
            });
        }
        errors.finish()?;
        Ok(Self {
            rules,
            custom,
            ..self
        })
    }

    pub fn rule(&self, rule: RuleKind) -> Option<&RuleSetting> {
        self.rules.iter().find(|s| s.rule == rule)
    }
}

/// État de la simulation d'une campagne.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimulationState {
    pub settings: SimulationSettings,
    /// Tours joués.
    pub turn: u32,
    pub last_tick: Option<DateTime<Utc>>,
    /// Prochain tour automatique, s'il y en a un de prévu.
    pub next_tick: Option<DateTime<Utc>>,
}

impl SimulationState {
    /// Date du prochain tour automatique : jamais si la simulation est hors
    /// service, suspendue, ou seulement à la demande.
    pub fn next_tick_after(
        settings: &SimulationSettings,
        last_tick: Option<DateTime<Utc>>,
        enabled_since: DateTime<Utc>,
    ) -> Option<DateTime<Utc>> {
        if !settings.enabled || settings.paused || settings.interval_hours == 0 {
            return None;
        }
        let from = last_tick.unwrap_or(enabled_since).max(enabled_since);
        Some(from + chrono::Duration::hours(i64::from(settings.interval_hours)))
    }
}

/// Un événement tel qu'un joueur le lit dans la chronique.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerEvent {
    pub id: WorldEventId,
    pub kind: EventKind,
    pub title: String,
    pub description: String,
    pub date: String,
    /// Factions, lieux et personnages liés que le joueur connaît.
    pub factions: Vec<FactionId>,
    pub locations: Vec<LocationId>,
    pub characters: Vec<CharacterId>,
    pub created_at: DateTime<Utc>,
}

/// La chronique d'un joueur : les événements publics appliqués ou narratifs,
/// sans effets ni rien de ce qu'il ne connaît pas.
pub fn player_chronicle(
    events: &[WorldEvent],
    factions: &HashSet<FactionId>,
    locations: &HashSet<LocationId>,
    characters: &HashSet<CharacterId>,
) -> Vec<PlayerEvent> {
    events
        .iter()
        .filter(|e| e.public && e.status.is_history())
        .map(|e| PlayerEvent {
            id: e.id,
            kind: e.kind,
            title: e.title.clone(),
            description: e.description.clone(),
            date: e.date.clone(),
            factions: e
                .factions
                .iter()
                .copied()
                .filter(|f| factions.contains(f))
                .collect(),
            locations: e
                .locations
                .iter()
                .copied()
                .filter(|l| locations.contains(l))
                .collect(),
            characters: e
                .characters
                .iter()
                .copied()
                .filter(|c| characters.contains(c))
                .collect(),
            created_at: e.created_at,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    const EPOCH: DateTime<Utc> = DateTime::<Utc>::UNIX_EPOCH;

    fn id<T: std::str::FromStr>(n: u128) -> T
    where
        T::Err: std::fmt::Debug,
    {
        Uuid::from_u128(n).to_string().parse().unwrap()
    }

    fn draft(effects: Vec<Effect>) -> WorldEventDraft {
        WorldEventDraft {
            kind: EventKind::WarDeclared,
            title: "  La   guerre ".to_owned(),
            description: String::new(),
            date: " An 302 ".to_owned(),
            public: true,
            factions: vec![],
            locations: vec![],
            characters: vec![],
            effects,
        }
    }

    #[test]
    fn an_event_links_what_its_effects_touch() {
        let (a, b): (FactionId, FactionId) = (id(2), id(1));
        let event = draft(vec![
            Effect::Standing {
                a,
                b,
                standing: Some(Standing::AtWar),
            },
            Effect::Territory {
                location: id(10),
                faction: Some(a),
            },
            Effect::Leader {
                faction: b,
                leader: Some(id(20)),
            },
        ])
        .normalized()
        .unwrap();
        assert_eq!(event.title, "La guerre");
        assert_eq!(event.date, "An 302");
        assert_eq!(event.factions, vec![b, a]);
        assert_eq!(event.locations, vec![id::<LocationId>(10)]);
        assert_eq!(event.characters, vec![id::<CharacterId>(20)]);
        // La paire est rangée.
        assert_eq!(
            event.effects[0],
            Effect::Standing {
                a: b,
                b: a,
                standing: Some(Standing::AtWar)
            }
        );
        let factions = HashSet::from([a]);
        let errors =
            check_event_refs(&event, &factions, &HashSet::new(), &HashSet::new()).unwrap_err();
        assert_eq!(errors.fields.len(), 3);
    }

    #[test]
    fn effects_must_make_sense_and_not_overlap() {
        let a: FactionId = id(1);
        let errors = WorldEventDraft {
            title: String::new(),
            ..draft(vec![
                Effect::Power {
                    faction: a,
                    value: 120,
                },
                Effect::Power {
                    faction: a,
                    value: 10,
                },
                Effect::Standing {
                    a,
                    b: a,
                    standing: None,
                },
                Effect::Bond {
                    from: id(5),
                    to: id(6),
                    kind: BondKind::Debt,
                    intensity: Some(0),
                },
            ])
        }
        .normalized()
        .unwrap_err();
        assert!(errors.message_for("title").is_some());
        assert!(errors.message_for("effects.0").is_some());
        assert!(errors.message_for("effects.1").is_some());
        assert!(errors.message_for("effects.2").is_some());
        assert!(errors.message_for("effects.3").is_some());
    }

    #[test]
    fn decisions_follow_the_life_of_an_event() {
        use EffectsChange as E;
        use EventDecision as D;
        use EventStatus as S;
        assert_eq!(S::Proposed.decide(D::Apply), Some((S::Applied, E::Apply)));
        assert_eq!(
            S::Applied.decide(D::Cancel),
            Some((S::Cancelled, E::Revert))
        );
        assert_eq!(
            S::Applied.decide(D::Narrate),
            Some((S::Narrative, E::Revert))
        );
        assert_eq!(
            S::Proposed.decide(D::Narrate),
            Some((S::Narrative, E::Keep))
        );
        assert_eq!(S::Applied.decide(D::Apply), None);
        assert_eq!(S::Applied.decide(D::Reject), None);
        assert_eq!(S::Narrative.decide(D::Cancel), None);
        assert!(S::Narrative.is_history());
        assert!(!S::Proposed.is_history());
    }

    #[test]
    fn settings_keep_every_rule_once_and_check_custom_events() {
        let mut settings = SimulationSettings {
            rules: vec![RuleSetting {
                rule: RuleKind::War,
                enabled: false,
                chance: 40,
            }],
            ..Default::default()
        };
        let clean = settings.clone().normalized().unwrap();
        assert_eq!(clean.rules.len(), RuleKind::ALL.len());
        assert_eq!(clean.rule(RuleKind::War).unwrap().chance, 40);
        assert!(!clean.rule(RuleKind::War).unwrap().enabled);
        assert_eq!(
            clean.rule(RuleKind::Coup).unwrap().chance,
            RuleKind::Coup.default_chance()
        );

        settings.per_tick = 0;
        settings.custom = vec![CustomRule {
            title: " ".to_owned(),
            kind: EventKind::Shortage,
            description: String::new(),
            target: None,
            chance: 130,
            power: -60,
            stability: 0,
            enabled: true,
        }];
        let errors = settings.normalized().unwrap_err();
        for field in [
            "per_tick",
            "custom.0.title",
            "custom.0.chance",
            "custom.0.power",
        ] {
            assert!(errors.message_for(field).is_some(), "{field}");
        }
    }

    #[test]
    fn the_next_automatic_tick_depends_on_the_settings() {
        let now = EPOCH;
        let mut settings = SimulationSettings {
            enabled: true,
            interval_hours: 6,
            ..Default::default()
        };
        assert_eq!(
            SimulationState::next_tick_after(&settings, None, now),
            Some(now + chrono::Duration::hours(6))
        );
        settings.paused = true;
        assert_eq!(SimulationState::next_tick_after(&settings, None, now), None);
        settings.paused = false;
        settings.interval_hours = 0;
        assert_eq!(SimulationState::next_tick_after(&settings, None, now), None);
    }

    #[test]
    fn players_read_only_public_history_and_what_they_know() {
        let known: FactionId = id(1);
        let event = |n: u128, status: EventStatus, public: bool| WorldEvent {
            id: id(n),
            kind: EventKind::Crisis,
            title: format!("Événement {n}"),
            description: String::new(),
            date: String::new(),
            public,
            factions: vec![known, id(2)],
            locations: vec![id(3)],
            characters: vec![],
            effects: vec![],
            status,
            origin: EventOrigin::Gm,
            rule: None,
            turn: None,
            created_at: EPOCH,
            updated_at: EPOCH,
        };
        let events = vec![
            event(10, EventStatus::Applied, true),
            event(11, EventStatus::Narrative, true),
            event(12, EventStatus::Applied, false),
            event(13, EventStatus::Proposed, true),
            event(14, EventStatus::Cancelled, true),
        ];
        let seen = player_chronicle(
            &events,
            &HashSet::from([known]),
            &HashSet::new(),
            &HashSet::new(),
        );
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].factions, vec![known]);
        assert!(seen[0].locations.is_empty());
    }
}
