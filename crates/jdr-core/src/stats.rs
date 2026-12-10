//! Statistiques qualitatives : échelles de rangs définies par le MJ,
//! statistiques de la campagne, et rang de chaque personnage.
//!
//! Un personnage n'a pas « 14 en Force » mais « Force : Expert ». Le MJ
//! renomme, ajoute, supprime et réordonne les rangs, leur donne une
//! description, une couleur, une icône et des conditions de progression. Il
//! peut aussi associer à chaque rang une **valeur interne** facultative (le
//! système hybride) : les joueurs voient le rang, la valeur reste au MJ et aux
//! moteurs.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::inventory::StatBonus;
use crate::rules::RuleCondition;
use crate::validation::{Collector, collapse_spaces};
use crate::{RankId, RankScaleId, StatId, ValidationErrors};

/// Échelles de rangs au plus, par campagne.
pub const RANK_SCALES_MAX: usize = 10;
/// Rangs au plus dans une échelle.
pub const RANKS_MAX: usize = 30;
/// Statistiques au plus, par campagne.
pub const STATS_MAX: usize = 60;
pub const RANK_SCALE_NAME_MAX_CHARS: usize = 60;
pub const RANK_NAME_MAX_CHARS: usize = 40;
/// Description d'un rang, et conditions pour l'atteindre.
pub const RANK_TEXT_MAX_CHARS: usize = 500;
/// Une icône est un symbole (« ★ », « ⚔ ») : quelques caractères au plus.
pub const RANK_ICON_MAX_CHARS: usize = 4;
pub const STAT_NAME_MAX_CHARS: usize = 40;
pub const STAT_DESCRIPTION_MAX_CHARS: usize = 500;
/// Bornes d'une valeur interne (en valeur absolue).
pub const INTERNAL_VALUE_MAX: i32 = 1_000_000;
/// Nom de l'échelle créée avec chaque campagne.
pub const DEFAULT_SCALE_NAME: &str = "Rangs";

/// Un rang d'une échelle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rank {
    pub id: RankId,
    pub name: String,
    pub description: String,
    /// Couleur `#rrggbb`, ou vide.
    pub color: String,
    /// Symbole affiché devant le nom, ou vide.
    pub icon: String,
    /// Ce qu'il faut accomplir pour atteindre ce rang, en texte libre.
    pub progression: String,
    /// La même chose en règle vérifiée : le MJ voit quels personnages la
    /// remplissent (« peut progresser »).
    #[serde(default)]
    pub condition: Option<RuleCondition>,
    /// Valeur interne par défaut des personnages de ce rang.
    pub value: Option<i32>,
}

/// Échelle de rangs, du plus bas au plus haut.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RankScale {
    pub id: RankScaleId,
    pub name: String,
    pub ranks: Vec<Rank>,
}

impl RankScale {
    /// Le rang et sa position (0 pour le plus bas).
    pub fn rank(&self, id: RankId) -> Option<(usize, &Rank)> {
        self.ranks
            .iter()
            .enumerate()
            .find(|(_, rank)| rank.id == id)
    }
}

/// Statistique de la campagne (Force, Charisme… ou toute autre).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatDefinition {
    pub id: StatId,
    pub name: String,
    pub description: String,
    /// Échelle dans laquelle se lisent ses rangs.
    pub scale: RankScaleId,
}

/// Les statistiques d'une campagne, telles que le MJ les a définies.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StatSheet {
    /// Système hybride : une valeur interne accompagne les rangs.
    pub internal_values: bool,
    pub scales: Vec<RankScale>,
    pub stats: Vec<StatDefinition>,
}

impl StatSheet {
    pub fn scale(&self, id: RankScaleId) -> Option<&RankScale> {
        self.scales.iter().find(|scale| scale.id == id)
    }

    pub fn stat(&self, id: StatId) -> Option<&StatDefinition> {
        self.stats.iter().find(|stat| stat.id == id)
    }

    /// Le rang tel qu'on l'affiche, s'il appartient à l'échelle.
    pub fn badge(&self, scale: RankScaleId, rank: RankId) -> Option<RankBadge> {
        let scale = self.scale(scale)?;
        let (position, rank) = scale.rank(rank)?;
        Some(RankBadge {
            name: rank.name.clone(),
            description: rank.description.clone(),
            color: rank.color.clone(),
            icon: rank.icon.clone(),
            position: position as u32 + 1,
            out_of: scale.ranks.len() as u32,
        })
    }

    /// Vérifie qu'une saisie des statistiques d'un personnage ne désigne que
    /// des statistiques de la campagne, et des rangs de leur échelle. Les
    /// erreurs portent sur `stats.<n>.rank`.
    pub fn check(&self, values: &[CharacterStat]) -> Result<(), ValidationErrors> {
        let mut errors = Collector::default();
        for (index, entry) in values.iter().enumerate() {
            let field = format!("stats.{index}.rank");
            let Some(stat) = self.stat(entry.stat) else {
                errors.push(
                    &field,
                    "Cette statistique n'existe plus dans la campagne : rechargez la page.",
                );
                continue;
            };
            if let Some(rank) = entry.rank {
                let known = self
                    .scale(stat.scale)
                    .is_some_and(|scale| scale.rank(rank).is_some());
                if !known {
                    errors.push(
                        &field,
                        format!(
                            "Ce rang n'appartient plus à l'échelle de « {} ».",
                            stat.name
                        ),
                    );
                }
            }
        }
        errors.finish()
    }

    /// Ce que le joueur voit des statistiques d'un personnage : le rang de
    /// chacune, sans les valeurs internes.
    pub fn lines(&self, values: &[CharacterStat]) -> Vec<StatLine> {
        self.lines_with(values, &[])
    }

    /// Même chose, avec les rangs gagnés ou perdus par l'équipement (sans
    /// sortir de l'échelle). Une statistique non évaluée le reste.
    pub fn lines_with(&self, values: &[CharacterStat], bonuses: &[StatBonus]) -> Vec<StatLine> {
        let by_stat: HashMap<StatId, &CharacterStat> =
            values.iter().map(|value| (value.stat, value)).collect();
        self.stats
            .iter()
            .map(|stat| {
                let bonus = bonuses
                    .iter()
                    .find(|bonus| bonus.stat == stat.id && bonus.ranks != 0);
                let shift = bonus.map_or(0, |bonus| bonus.ranks);
                let rank = by_stat
                    .get(&stat.id)
                    .and_then(|value| value.rank)
                    .and_then(|rank| {
                        let scale = self.scale(stat.scale)?;
                        let (position, _) = scale.rank(rank)?;
                        let last = scale.ranks.len().checked_sub(1)? as i64;
                        let shifted = (position as i64 + i64::from(shift)).clamp(0, last);
                        self.badge(stat.scale, scale.ranks[shifted as usize].id)
                    });
                StatLine {
                    name: stat.name.clone(),
                    description: stat.description.clone(),
                    rank,
                    bonus: shift,
                    bonus_sources: bonus.map(|bonus| bonus.sources.clone()).unwrap_or_default(),
                }
            })
            .collect()
    }
}

/// Rang (et valeur interne) d'un personnage pour une statistique. Sert à la
/// lecture comme à la saisie : la saisie remplace toutes les statistiques du
/// personnage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterStat {
    pub stat: StatId,
    #[serde(default)]
    pub rank: Option<RankId>,
    /// Valeur interne propre au personnage ; à défaut, celle du rang.
    #[serde(default)]
    pub value: Option<i32>,
}

/// Une statistique telle que le joueur la voit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatLine {
    pub name: String,
    pub description: String,
    /// `None` : pas encore évaluée par le MJ. Équipement compris.
    pub rank: Option<RankBadge>,
    /// Rangs gagnés (ou perdus) grâce à l'équipement, déjà comptés dans
    /// `rank`.
    #[serde(default)]
    pub bonus: i32,
    /// Les objets qui donnent ce bonus.
    #[serde(default)]
    pub bonus_sources: Vec<String>,
}

/// Un rang tel qu'on l'affiche : nom, couleur, icône, et sa place dans
/// l'échelle (`position` sur `out_of`, 1 pour le plus bas).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RankBadge {
    pub name: String,
    pub description: String,
    pub color: String,
    pub icon: String,
    pub position: u32,
    pub out_of: u32,
}

/// Rang saisi par le MJ. Sans identifiant (ou avec un identifiant inconnu),
/// c'est un nouveau rang.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RankDraft {
    #[serde(default)]
    pub id: Option<RankId>,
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
    pub condition: Option<RuleCondition>,
    #[serde(default)]
    pub value: Option<i32>,
}

/// Échelle saisie par le MJ : son nom et tous ses rangs, du plus bas au plus
/// haut. Les rangs absents de la saisie sont supprimés.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RankScaleDraft {
    pub name: String,
    pub ranks: Vec<RankDraft>,
}

impl RankScaleDraft {
    /// Nettoie la saisie et la valide. Les erreurs portent sur `name`,
    /// `ranks` ou `ranks.<n>.<champ>`.
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        let name = collapse_spaces(&self.name);
        if name.is_empty() {
            errors.push("name", "Donnez un nom à l'échelle.");
        }
        errors.max_chars("name", &name, RANK_SCALE_NAME_MAX_CHARS);
        errors.no_control("name", &name);
        if self.ranks.is_empty() {
            errors.push("ranks", "Une échelle compte au moins un rang.");
        }
        if self.ranks.len() > RANKS_MAX {
            errors.push("ranks", format!("{RANKS_MAX} rangs au plus par échelle."));
        }
        let mut names = HashSet::new();
        let mut ids = HashSet::new();
        let ranks = self
            .ranks
            .into_iter()
            .enumerate()
            .map(|(index, rank)| {
                let field = |part: &str| format!("ranks.{index}.{part}");
                let name = collapse_spaces(&rank.name);
                if name.is_empty() {
                    errors.push(&field("name"), "Donnez un nom à ce rang.");
                } else if !names.insert(name.to_lowercase()) {
                    errors.push(&field("name"), "Deux rangs de l'échelle portent ce nom.");
                }
                errors.max_chars(&field("name"), &name, RANK_NAME_MAX_CHARS);
                errors.no_control(&field("name"), &name);
                let description = rank.description.trim().to_owned();
                errors.max_chars(&field("description"), &description, RANK_TEXT_MAX_CHARS);
                let progression = rank.progression.trim().to_owned();
                errors.max_chars(&field("progression"), &progression, RANK_TEXT_MAX_CHARS);
                let color = match normalize_color(&rank.color) {
                    Some(color) => color,
                    None => {
                        errors.push(
                            &field("color"),
                            "Couleur attendue sous la forme #rrggbb (#c8943a, par exemple).",
                        );
                        rank.color
                    }
                };
                let icon = rank.icon.trim().to_owned();
                errors.max_chars(&field("icon"), &icon, RANK_ICON_MAX_CHARS);
                errors.no_control(&field("icon"), &icon);
                check_value(&mut errors, &field("value"), rank.value);
                if let Some(Err(error)) = rank.condition.as_ref().map(|c| c.check()) {
                    errors.push(&field("condition"), error.to_string());
                }
                // Un identifiant en double : le second rang est un nouveau rang.
                let id = rank.id.filter(|id| ids.insert(*id));
                RankDraft {
                    id,
                    name,
                    description,
                    color,
                    icon,
                    progression,
                    condition: rank.condition,
                    value: rank.value,
                }
            })
            .collect();
        errors.finish()?;
        Ok(Self { name, ranks })
    }
}

impl RankScaleDraft {
    /// Les conditions de progression désignent des choses de la campagne.
    /// Les erreurs portent sur `ranks.<n>.condition`.
    pub fn check_conditions(
        &self,
        catalog: &crate::rules::RuleCatalog<'_>,
    ) -> Result<(), ValidationErrors> {
        let mut errors = Collector::default();
        for (index, rank) in self.ranks.iter().enumerate() {
            if let Some(condition) = &rank.condition
                && let Err(message) = catalog.check_condition(condition)
            {
                errors.push(&format!("ranks.{index}.condition"), message);
            }
        }
        errors.finish()
    }
}

/// Statistique saisie par le MJ. Sans identifiant (ou avec un identifiant
/// inconnu), c'est une nouvelle statistique.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatDraft {
    #[serde(default)]
    pub id: Option<StatId>,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub scale: RankScaleId,
}

/// Toutes les statistiques de la campagne, dans l'ordre d'affichage, et le
/// choix du système hybride. Les statistiques absentes de la saisie sont
/// supprimées, avec les rangs des personnages pour elles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatsDraft {
    #[serde(default)]
    pub internal_values: bool,
    pub stats: Vec<StatDraft>,
}

impl StatsDraft {
    /// Nettoie la saisie et la valide. Les erreurs portent sur `stats` ou
    /// `stats.<n>.<champ>`. L'existence des échelles désignées est vérifiée à
    /// part, contre la campagne ([`StatsDraft::check_scales`]).
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        if self.stats.len() > STATS_MAX {
            errors.push("stats", format!("{STATS_MAX} statistiques au plus."));
        }
        let mut names = HashSet::new();
        let mut ids = HashSet::new();
        let stats = self
            .stats
            .into_iter()
            .enumerate()
            .map(|(index, stat)| {
                let field = |part: &str| format!("stats.{index}.{part}");
                let name = collapse_spaces(&stat.name);
                if name.is_empty() {
                    errors.push(&field("name"), "Donnez un nom à cette statistique.");
                } else if !names.insert(name.to_lowercase()) {
                    errors.push(&field("name"), "Deux statistiques portent ce nom.");
                }
                errors.max_chars(&field("name"), &name, STAT_NAME_MAX_CHARS);
                errors.no_control(&field("name"), &name);
                let description = stat.description.trim().to_owned();
                errors.max_chars(
                    &field("description"),
                    &description,
                    STAT_DESCRIPTION_MAX_CHARS,
                );
                StatDraft {
                    id: stat.id.filter(|id| ids.insert(*id)),
                    name,
                    description,
                    scale: stat.scale,
                }
            })
            .collect();
        errors.finish()?;
        Ok(Self {
            internal_values: self.internal_values,
            stats,
        })
    }

    /// Chaque statistique se lit dans une échelle de la campagne.
    pub fn check_scales(&self, sheet: &StatSheet) -> Result<(), ValidationErrors> {
        let mut errors = Collector::default();
        for (index, stat) in self.stats.iter().enumerate() {
            if sheet.scale(stat.scale).is_none() {
                errors.push(
                    &format!("stats.{index}.scale"),
                    "Cette échelle n'existe plus : choisissez-en une autre.",
                );
            }
        }
        errors.finish()
    }
}

/// Nettoie la saisie des statistiques d'un personnage : une entrée par
/// statistique (la dernière l'emporte), les entrées vides retirées. Les
/// erreurs portent sur `stats.<n>.value`.
pub fn normalize_character_stats(
    values: Vec<CharacterStat>,
) -> Result<Vec<CharacterStat>, ValidationErrors> {
    let mut errors = Collector::default();
    if values.len() > STATS_MAX {
        errors.push("stats", format!("{STATS_MAX} statistiques au plus."));
    }
    for (index, value) in values.iter().enumerate() {
        check_value(&mut errors, &format!("stats.{index}.value"), value.value);
    }
    errors.finish()?;
    let mut kept: Vec<CharacterStat> = Vec::with_capacity(values.len());
    for value in values {
        kept.retain(|other| other.stat != value.stat);
        if value.rank.is_some() || value.value.is_some() {
            kept.push(value);
        }
    }
    Ok(kept)
}

pub(crate) fn check_value(errors: &mut Collector, field: &str, value: Option<i32>) {
    if value.is_some_and(|value| value.unsigned_abs() > INTERNAL_VALUE_MAX.unsigned_abs()) {
        errors.push(
            field,
            format!("La valeur interne va de −{INTERNAL_VALUE_MAX} à {INTERNAL_VALUE_MAX}."),
        );
    }
}

/// `#RRGGBB`, `rrggbb` ou vide ; renvoie la forme `#rrggbb` (ou vide).
pub(crate) fn normalize_color(input: &str) -> Option<String> {
    let hex = input.trim();
    if hex.is_empty() {
        return Some(String::new());
    }
    let hex = hex.strip_prefix('#').unwrap_or(hex);
    (hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| format!("#{}", hex.to_ascii_lowercase()))
}

/// Rang de l'échelle par défaut : nom, couleur, icône, valeur interne,
/// description.
struct DefaultRank(&'static str, &'static str, &'static str, i32, &'static str);

/// L'échelle proposée par le cahier des charges, à la création de chaque
/// campagne. La valeur interne va de 5 à 100 (« Expert » vaut 75).
const DEFAULT_RANKS: [DefaultRank; 13] = [
    DefaultRank("Déficient", "#6b6b7a", "▽", 5, "Bien en dessous du commun."),
    DefaultRank("Faible", "#8a8799", "◇", 15, "En dessous du commun."),
    DefaultRank("Novice", "#9fb3a0", "○", 25, "Les premiers pas."),
    DefaultRank(
        "Apprenti",
        "#6fbf8e",
        "◔",
        35,
        "Des bases acquises, encore hésitantes.",
    ),
    DefaultRank(
        "Intermédiaire",
        "#4fa3a5",
        "◑",
        45,
        "Le niveau d'une personne exercée.",
    ),
    DefaultRank(
        "Confirmé",
        "#4a8fd0",
        "◕",
        55,
        "Fiable dans la plupart des situations.",
    ),
    DefaultRank("Compétent", "#5a78e0", "●", 65, "Un savoir-faire reconnu."),
    DefaultRank(
        "Expert",
        "#8f84ff",
        "★",
        75,
        "Parmi les meilleurs d'une région.",
    ),
    DefaultRank(
        "Maître",
        "#b36ae2",
        "✦",
        85,
        "Une référence, que d'autres viennent consulter.",
    ),
    DefaultRank(
        "Grand Maître",
        "#d45fa8",
        "✧",
        92,
        "Une poignée d'êtres à ce niveau par génération.",
    ),
    DefaultRank(
        "Légendaire",
        "#e0b35a",
        "♛",
        96,
        "Le sujet des chansons et des récits.",
    ),
    DefaultRank(
        "Mythique",
        "#f08a4b",
        "✺",
        99,
        "Au-delà de ce que les mortels atteignent.",
    ),
    DefaultRank("Divin", "#f7f1d6", "☀", 100, "Le domaine des dieux."),
];

/// Statistiques créées avec chaque campagne : nom et description.
const DEFAULT_STATS: [(&str, &str); 13] = [
    ("Force", "Puissance physique : soulever, frapper, forcer."),
    ("Agilité", "Adresse, souplesse, précision des gestes."),
    (
        "Constitution",
        "Robustesse du corps, résistance aux maladies et aux poisons.",
    ),
    ("Intelligence", "Raisonnement, mémoire, savoir."),
    (
        "Sagesse",
        "Jugement, intuition, connaissance de soi et des autres.",
    ),
    (
        "Perception",
        "Voir, entendre, remarquer ce qui échappe aux autres.",
    ),
    ("Charisme", "Présence, éloquence, influence sur autrui."),
    (
        "Volonté",
        "Force de caractère, résistance à la peur et à la manipulation.",
    ),
    ("Chance", "Ce que le destin accorde, ou refuse."),
    (
        "Résistance physique",
        "Encaisser les coups, la fatigue, les blessures.",
    ),
    (
        "Résistance magique",
        "Tenir face aux sorts et aux forces surnaturelles.",
    ),
    ("Vitesse", "Rapidité de déplacement et de réaction."),
    (
        "Endurance",
        "Tenir dans la durée : marches, combats, efforts prolongés.",
    ),
];

/// Les rangs de l'échelle créée avec chaque campagne.
pub fn default_ranks() -> Vec<RankDraft> {
    DEFAULT_RANKS
        .iter()
        .map(
            |&DefaultRank(name, color, icon, value, description)| RankDraft {
                id: None,
                name: name.to_owned(),
                description: description.to_owned(),
                color: color.to_owned(),
                icon: icon.to_owned(),
                progression: String::new(),
                condition: None,
                value: Some(value),
            },
        )
        .collect()
}

/// Les statistiques créées avec chaque campagne (nom, description), toutes
/// dans l'échelle par défaut.
pub fn default_stats() -> impl Iterator<Item = (&'static str, &'static str)> {
    DEFAULT_STATS.into_iter()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use uuid::Uuid;

    use super::*;

    /// Identifiants distincts, sans générateur (le cœur n'en a pas en test).
    fn uuid() -> Uuid {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Uuid::from_u128(u128::from(NEXT.fetch_add(1, Ordering::Relaxed)))
    }

    fn rank(name: &str) -> RankDraft {
        RankDraft {
            name: name.into(),
            ..RankDraft::default()
        }
    }

    #[test]
    fn the_default_scale_and_stats_are_valid() {
        let scale = RankScaleDraft {
            name: DEFAULT_SCALE_NAME.into(),
            ranks: default_ranks(),
        }
        .normalized()
        .unwrap();
        assert_eq!(scale.ranks.len(), 13);
        assert_eq!(scale.ranks[7].name, "Expert");
        assert_eq!(scale.ranks[7].value, Some(75));
        let names: Vec<&str> = default_stats().map(|(name, _)| name).collect();
        assert_eq!(names.len(), 13);
        assert_eq!(names[0], "Force");
    }

    #[test]
    fn a_scale_is_cleaned_and_checked() {
        let draft = RankScaleDraft {
            name: "  Maîtrise   des armes ".into(),
            ranks: vec![
                RankDraft {
                    color: "C8943A".into(),
                    icon: " ⚔ ".into(),
                    ..rank("  Novice ")
                },
                rank("Expert"),
            ],
        }
        .normalized()
        .unwrap();
        assert_eq!(draft.name, "Maîtrise des armes");
        assert_eq!(draft.ranks[0].name, "Novice");
        assert_eq!(draft.ranks[0].color, "#c8943a");
        assert_eq!(draft.ranks[0].icon, "⚔");

        let errors = RankScaleDraft {
            name: String::new(),
            ranks: vec![
                rank("Novice"),
                rank("novice"),
                RankDraft {
                    color: "rouge".into(),
                    icon: "trop long".into(),
                    value: Some(2_000_000),
                    ..rank("")
                },
            ],
        }
        .normalized()
        .unwrap_err();
        let fields: Vec<&str> = errors.fields.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(
            fields,
            [
                "name",
                "ranks.1.name",
                "ranks.2.name",
                "ranks.2.color",
                "ranks.2.icon",
                "ranks.2.value"
            ]
        );

        let empty = RankScaleDraft {
            name: "Vide".into(),
            ranks: vec![],
        }
        .normalized()
        .unwrap_err();
        assert!(empty.message_for("ranks").is_some());
    }

    #[test]
    fn duplicate_ids_become_new_entries() {
        let id = RankId::from_uuid(uuid());
        let draft = RankScaleDraft {
            name: "Rangs".into(),
            ranks: vec![
                RankDraft {
                    id: Some(id),
                    ..rank("A")
                },
                RankDraft {
                    id: Some(id),
                    ..rank("B")
                },
            ],
        }
        .normalized()
        .unwrap();
        assert_eq!(draft.ranks[0].id, Some(id));
        assert_eq!(draft.ranks[1].id, None);
    }

    fn sheet() -> StatSheet {
        let scale = RankScaleId::from_uuid(uuid());
        StatSheet {
            internal_values: true,
            scales: vec![RankScale {
                id: scale,
                name: "Rangs".into(),
                ranks: ["Novice", "Expert", "Maître"]
                    .into_iter()
                    .map(|name| Rank {
                        id: RankId::from_uuid(uuid()),
                        name: name.into(),
                        description: String::new(),
                        color: "#ffffff".into(),
                        icon: String::new(),
                        progression: String::new(),
                        condition: None,
                        value: Some(10),
                    })
                    .collect(),
            }],
            stats: ["Force", "Charisme"]
                .into_iter()
                .map(|name| StatDefinition {
                    id: StatId::from_uuid(uuid()),
                    name: name.into(),
                    description: String::new(),
                    scale,
                })
                .collect(),
        }
    }

    #[test]
    fn character_stats_must_fit_the_sheet() {
        let sheet = sheet();
        let force = sheet.stats[0].id;
        let expert = sheet.scales[0].ranks[1].id;
        let ok = [CharacterStat {
            stat: force,
            rank: Some(expert),
            value: Some(80),
        }];
        sheet.check(&ok).unwrap();

        let errors = sheet
            .check(&[
                CharacterStat {
                    stat: StatId::from_uuid(uuid()),
                    rank: None,
                    value: None,
                },
                CharacterStat {
                    stat: force,
                    rank: Some(RankId::from_uuid(uuid())),
                    value: None,
                },
            ])
            .unwrap_err();
        let fields: Vec<&str> = errors.fields.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(fields, ["stats.0.rank", "stats.1.rank"]);
    }

    #[test]
    fn character_stats_are_deduplicated_and_emptied_entries_dropped() {
        let (a, b) = (StatId::from_uuid(uuid()), StatId::from_uuid(uuid()));
        let rank = RankId::from_uuid(uuid());
        let kept = normalize_character_stats(vec![
            CharacterStat {
                stat: a,
                rank: Some(rank),
                value: None,
            },
            CharacterStat {
                stat: b,
                rank: None,
                value: None,
            },
            CharacterStat {
                stat: a,
                rank: None,
                value: Some(3),
            },
        ])
        .unwrap();
        assert_eq!(
            kept,
            [CharacterStat {
                stat: a,
                rank: None,
                value: Some(3)
            }]
        );
        assert!(
            normalize_character_stats(vec![CharacterStat {
                stat: a,
                rank: None,
                value: Some(i32::MIN),
            }])
            .is_err()
        );
    }

    #[test]
    fn players_see_ranks_and_their_place_in_the_scale() {
        let sheet = sheet();
        let lines = sheet.lines(&[CharacterStat {
            stat: sheet.stats[1].id,
            rank: Some(sheet.scales[0].ranks[2].id),
            value: Some(99),
        }]);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].name, "Force");
        assert!(lines[0].rank.is_none());
        let badge = lines[1].rank.as_ref().unwrap();
        assert_eq!(
            (badge.name.as_str(), badge.position, badge.out_of),
            ("Maître", 3, 3)
        );
    }

    #[test]
    fn stats_are_cleaned_and_checked_against_the_scales() {
        let sheet = sheet();
        let scale = sheet.scales[0].id;
        let draft = StatsDraft {
            internal_values: false,
            stats: vec![
                StatDraft {
                    id: None,
                    name: " Ruse ".into(),
                    description: String::new(),
                    scale,
                },
                StatDraft {
                    id: None,
                    name: "Magie".into(),
                    description: String::new(),
                    scale: RankScaleId::from_uuid(uuid()),
                },
            ],
        }
        .normalized()
        .unwrap();
        assert_eq!(draft.stats[0].name, "Ruse");
        let errors = draft.check_scales(&sheet).unwrap_err();
        assert!(errors.message_for("stats.1.scale").is_some());

        let errors = StatsDraft {
            internal_values: false,
            stats: vec![
                StatDraft {
                    id: None,
                    name: "Ruse".into(),
                    description: String::new(),
                    scale,
                },
                StatDraft {
                    id: None,
                    name: "RUSE".into(),
                    description: String::new(),
                    scale,
                },
            ],
        }
        .normalized()
        .unwrap_err();
        assert!(errors.message_for("stats.1.name").is_some());
    }
}
