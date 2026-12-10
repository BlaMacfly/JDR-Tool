//! Compétences et capacités : le catalogue de la campagne, défini par le MJ,
//! et celles de chaque personnage, avec leur rang de maîtrise.
//!
//! Le MJ décrit une fois « Escrime », « Vision nocturne » ou « Rage du
//! berserker » ; il les attribue ensuite aux personnages, avec un rang lu dans
//! l'échelle de maîtrise choisie pour chacune (ou sans maîtrise). Une capacité
//! peut être ouverte aux joueurs : ils la prennent ou la retirent eux-mêmes,
//! si le MJ leur ouvre leurs compétences ; la maîtrise reste au MJ.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::stats::check_value;
use crate::validation::{Collector, collapse_spaces};
use crate::{AbilityId, RankBadge, RankId, RankScaleId, StatSheet, ValidationErrors};

/// Compétences et capacités au plus, dans le catalogue d'une campagne.
pub const ABILITIES_MAX: usize = 300;
/// Compétences et capacités au plus, pour un personnage.
pub const CHARACTER_ABILITIES_MAX: usize = 100;
pub const ABILITY_NAME_MAX_CHARS: usize = 60;
pub const ABILITY_DESCRIPTION_MAX_CHARS: usize = 2000;
/// Note propre à un personnage (« apprise auprès de maître Ilan »).
pub const ABILITY_NOTE_MAX_CHARS: usize = 500;

macro_rules! ability_kinds {
    ($($variant:ident => $code:literal, $label:literal, $plural:literal;)*) => {
        /// Nature d'une compétence ou capacité.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum AbilityKind {
            $($variant,)*
        }

        impl AbilityKind {
            /// Dans l'ordre d'affichage.
            pub const ALL: [Self; ability_kinds!(@count $($variant)*)] = [$(Self::$variant,)*];

            /// Code stable, utilisé dans l'API et la base.
            pub const fn code(self) -> &'static str {
                match self {
                    $(Self::$variant => $code,)*
                }
            }

            pub const fn label(self) -> &'static str {
                match self {
                    $(Self::$variant => $label,)*
                }
            }

            pub const fn plural(self) -> &'static str {
                match self {
                    $(Self::$variant => $plural,)*
                }
            }

            pub fn from_code(code: &str) -> Option<Self> {
                match code {
                    $($code => Some(Self::$variant),)*
                    _ => None,
                }
            }
        }
    };
    (@count) => { 0 };
    (@count $head:ident $($tail:ident)*) => { 1 + ability_kinds!(@count $($tail)*) };
}

ability_kinds! {
    Skill => "skill", "Compétence", "Compétences";
    Passive => "passive", "Passif", "Passifs";
    Active => "active", "Capacité active", "Capacités actives";
    Talent => "talent", "Talent", "Talents";
    Technique => "technique", "Technique", "Techniques";
    Power => "power", "Pouvoir", "Pouvoirs";
    Racial => "racial", "Aptitude raciale", "Aptitudes raciales";
    Class => "class", "Aptitude de classe", "Aptitudes de classe";
}

/// Compétence ou capacité du catalogue de la campagne.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbilityDefinition {
    pub id: AbilityId,
    pub kind: AbilityKind,
    pub name: String,
    pub description: String,
    /// Échelle de sa maîtrise ; `None` : elle se possède ou non, sans rang.
    pub scale: Option<RankScaleId>,
    /// Les joueurs peuvent la prendre ou la retirer eux-mêmes.
    pub open_to_players: bool,
}

/// Compétence ou capacité saisie par le MJ.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbilityDraft {
    pub kind: AbilityKind,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub scale: Option<RankScaleId>,
    #[serde(default)]
    pub open_to_players: bool,
}

impl AbilityDraft {
    /// Nettoie la saisie et la valide. Les erreurs portent sur `name` et
    /// `description` ; l'échelle est vérifiée à part, contre la campagne
    /// ([`AbilityDraft::check_scale`]).
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        let name = collapse_spaces(&self.name);
        if name.is_empty() {
            errors.push("name", "Donnez-lui un nom.");
        }
        errors.max_chars("name", &name, ABILITY_NAME_MAX_CHARS);
        errors.no_control("name", &name);
        let description = self.description.trim().to_owned();
        errors.max_chars("description", &description, ABILITY_DESCRIPTION_MAX_CHARS);
        errors.finish()?;
        Ok(Self {
            name,
            description,
            ..self
        })
    }

    /// L'échelle de maîtrise est une échelle de la campagne.
    pub fn check_scale(&self, sheet: &StatSheet) -> Result<(), ValidationErrors> {
        let mut errors = Collector::default();
        if let Some(scale) = self.scale
            && sheet.scale(scale).is_none()
        {
            errors.push(
                "scale",
                "Cette échelle n'existe plus : choisissez-en une autre.",
            );
        }
        errors.finish()
    }
}

/// Compétence ou capacité d'un personnage : sa maîtrise (et valeur interne)
/// et une note. Sert à la lecture comme à la saisie du MJ, qui remplace toutes
/// celles du personnage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterAbility {
    pub ability: AbilityId,
    #[serde(default)]
    pub rank: Option<RankId>,
    /// Valeur interne propre au personnage (système hybride) ; à défaut,
    /// celle du rang.
    #[serde(default)]
    pub value: Option<i32>,
    #[serde(default)]
    pub note: String,
}

/// Ce que le joueur envoie : les capacités qu'il garde ou prend, et ses notes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerAbility {
    pub ability: AbilityId,
    #[serde(default)]
    pub note: String,
}

/// Une compétence ou capacité telle que le joueur la voit : jamais de valeur
/// interne.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbilityLine {
    pub id: AbilityId,
    pub kind: AbilityKind,
    pub name: String,
    pub description: String,
    /// Elle a une échelle de maîtrise.
    pub mastery: bool,
    /// `None` : sans maîtrise, ou pas encore évaluée par le MJ.
    pub rank: Option<RankBadge>,
    pub note: String,
    /// Le joueur peut la prendre ou la retirer lui-même.
    pub open_to_players: bool,
    /// Conférée par ces objets équipés (le personnage ne l'a pas en propre).
    #[serde(default)]
    pub granted_by: Vec<String>,
}

impl AbilityLine {
    /// Une entrée du catalogue, sans maîtrise ni note.
    pub fn of(definition: &AbilityDefinition) -> Self {
        Self {
            id: definition.id,
            kind: definition.kind,
            name: definition.name.clone(),
            description: definition.description.clone(),
            mastery: definition.scale.is_some(),
            rank: None,
            note: String::new(),
            open_to_players: definition.open_to_players,
            granted_by: Vec::new(),
        }
    }
}

/// Ordre d'affichage : par nature, puis par nom.
pub fn sort_catalog(catalog: &mut [AbilityDefinition]) {
    catalog.sort_by(|a, b| {
        a.kind
            .cmp(&b.kind)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

/// Ce que le joueur voit des compétences et capacités d'un personnage, dans
/// l'ordre du catalogue.
pub fn ability_lines(
    catalog: &[AbilityDefinition],
    sheet: &StatSheet,
    entries: &[CharacterAbility],
) -> Vec<AbilityLine> {
    let by_ability: HashMap<AbilityId, &CharacterAbility> =
        entries.iter().map(|entry| (entry.ability, entry)).collect();
    catalog
        .iter()
        .filter_map(|definition| {
            let entry = by_ability.get(&definition.id)?;
            let mut line = AbilityLine::of(definition);
            line.rank = definition
                .scale
                .zip(entry.rank)
                .and_then(|(scale, rank)| sheet.badge(scale, rank));
            line.note.clone_from(&entry.note);
            Some(line)
        })
        .collect()
}

/// Vérifie qu'une saisie ne désigne que des capacités du catalogue, et des
/// rangs de leur échelle. Les erreurs portent sur `abilities.<n>.ability` ou
/// `abilities.<n>.rank`.
pub fn check_character_abilities(
    catalog: &[AbilityDefinition],
    sheet: &StatSheet,
    entries: &[CharacterAbility],
) -> Result<(), ValidationErrors> {
    let mut errors = Collector::default();
    for (index, entry) in entries.iter().enumerate() {
        let Some(definition) = catalog.iter().find(|d| d.id == entry.ability) else {
            errors.push(
                &format!("abilities.{index}.ability"),
                "Cette capacité n'existe plus dans la campagne : rechargez la page.",
            );
            continue;
        };
        if let Some(rank) = entry.rank {
            let known = definition
                .scale
                .and_then(|scale| sheet.scale(scale))
                .is_some_and(|scale| scale.rank(rank).is_some());
            if !known {
                errors.push(
                    &format!("abilities.{index}.rank"),
                    format!(
                        "Ce rang n'appartient pas à l'échelle de maîtrise de « {} ».",
                        definition.name
                    ),
                );
            }
        }
    }
    errors.finish()
}

/// Nettoie la saisie des capacités d'un personnage : une entrée par capacité
/// (la dernière l'emporte), notes rognées. Les erreurs portent sur
/// `abilities`, `abilities.<n>.note` ou `abilities.<n>.value`.
pub fn normalize_character_abilities(
    entries: Vec<CharacterAbility>,
) -> Result<Vec<CharacterAbility>, ValidationErrors> {
    let mut errors = Collector::default();
    let entries: Vec<CharacterAbility> = entries
        .into_iter()
        .enumerate()
        .map(|(index, entry)| {
            let note = entry.note.trim().to_owned();
            errors.max_chars(
                &format!("abilities.{index}.note"),
                &note,
                ABILITY_NOTE_MAX_CHARS,
            );
            check_value(
                &mut errors,
                &format!("abilities.{index}.value"),
                entry.value,
            );
            CharacterAbility { note, ..entry }
        })
        .collect();
    let mut kept: Vec<CharacterAbility> = Vec::with_capacity(entries.len());
    for entry in entries {
        kept.retain(|other| other.ability != entry.ability);
        kept.push(entry);
    }
    if kept.len() > CHARACTER_ABILITIES_MAX {
        errors.push(
            "abilities",
            format!("{CHARACTER_ABILITIES_MAX} compétences et capacités au plus."),
        );
    }
    errors.finish()?;
    Ok(kept)
}

/// Applique le choix d'un joueur aux capacités de son personnage. Il ne prend
/// ou ne retire que des capacités ouvertes aux joueurs ; les autres restent,
/// qu'il les envoie ou non. Il annote toutes celles qu'il garde. La maîtrise
/// ne change pas. Les erreurs portent sur `abilities.<n>.ability` (dans
/// l'ordre de `proposed`).
pub fn merge_player_abilities(
    catalog: &[AbilityDefinition],
    current: &[CharacterAbility],
    proposed: Vec<PlayerAbility>,
) -> Result<Vec<CharacterAbility>, ValidationErrors> {
    let open = |id: AbilityId| catalog.iter().any(|d| d.id == id && d.open_to_players);
    let mut errors = Collector::default();
    for (index, choice) in proposed.iter().enumerate() {
        let known = current.iter().any(|entry| entry.ability == choice.ability);
        if !known && !open(choice.ability) {
            errors.push(
                &format!("abilities.{index}.ability"),
                "Le maître du jeu ne vous ouvre pas cette capacité.",
            );
        }
    }
    errors.finish()?;
    let notes: HashMap<AbilityId, &str> = proposed
        .iter()
        .map(|choice| (choice.ability, choice.note.as_str()))
        .collect();
    let mut merged: Vec<CharacterAbility> = current
        .iter()
        .filter(|entry| notes.contains_key(&entry.ability) || !open(entry.ability))
        .map(|entry| CharacterAbility {
            note: notes
                .get(&entry.ability)
                .map_or_else(|| entry.note.clone(), |note| (*note).to_owned()),
            ..entry.clone()
        })
        .collect();
    for choice in proposed {
        if !merged.iter().any(|entry| entry.ability == choice.ability) {
            merged.push(CharacterAbility {
                ability: choice.ability,
                rank: None,
                value: None,
                note: choice.note,
            });
        }
    }
    normalize_character_abilities(merged)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use uuid::Uuid;

    use super::*;
    use crate::{Rank, RankScale};

    /// Identifiants distincts, sans générateur (le cœur n'en a pas en test).
    fn uuid() -> Uuid {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Uuid::from_u128(u128::from(NEXT.fetch_add(1, Ordering::Relaxed)))
    }

    fn scale() -> RankScale {
        RankScale {
            id: RankScaleId::from_uuid(uuid()),
            name: "Maîtrise".into(),
            ranks: ["Initié", "Adepte", "Maître"]
                .into_iter()
                .map(|name| Rank {
                    id: RankId::from_uuid(uuid()),
                    name: name.into(),
                    description: String::new(),
                    color: String::new(),
                    icon: String::new(),
                    progression: String::new(),
                    condition: None,
                    value: None,
                })
                .collect(),
        }
    }

    fn definition(name: &str, scale: Option<RankScaleId>, open: bool) -> AbilityDefinition {
        AbilityDefinition {
            id: AbilityId::from_uuid(uuid()),
            kind: AbilityKind::Skill,
            name: name.into(),
            description: String::new(),
            scale,
            open_to_players: open,
        }
    }

    fn owned(ability: &AbilityDefinition, rank: Option<RankId>) -> CharacterAbility {
        CharacterAbility {
            ability: ability.id,
            rank,
            value: Some(42),
            note: "Apprise au monastère".into(),
        }
    }

    #[test]
    fn kinds_have_stable_codes() {
        for kind in AbilityKind::ALL {
            assert_eq!(AbilityKind::from_code(kind.code()), Some(kind));
            let json = serde_json::to_string(&kind).unwrap();
            assert_eq!(json, format!("\"{}\"", kind.code()));
        }
        assert_eq!(AbilityKind::ALL.len(), 8);
        assert_eq!(AbilityKind::from_code("spell"), None);
    }

    #[test]
    fn drafts_are_cleaned_and_checked() {
        let draft = AbilityDraft {
            kind: AbilityKind::Talent,
            name: "  Vision   nocturne ".into(),
            description: " Voit dans le noir. ".into(),
            scale: None,
            open_to_players: true,
        }
        .normalized()
        .unwrap();
        assert_eq!(draft.name, "Vision nocturne");
        assert_eq!(draft.description, "Voit dans le noir.");

        let errors = AbilityDraft {
            kind: AbilityKind::Skill,
            name: " ".into(),
            description: "x".repeat(ABILITY_DESCRIPTION_MAX_CHARS + 1),
            scale: None,
            open_to_players: false,
        }
        .normalized()
        .unwrap_err();
        assert!(errors.message_for("name").is_some());
        assert!(errors.message_for("description").is_some());

        let sheet = StatSheet::default();
        let with_unknown_scale = AbilityDraft {
            scale: Some(RankScaleId::from_uuid(uuid())),
            ..draft
        };
        let errors = with_unknown_scale.check_scale(&sheet).unwrap_err();
        assert!(errors.message_for("scale").is_some());
    }

    #[test]
    fn ranks_must_come_from_the_ability_scale() {
        let mastery = scale();
        let other = scale();
        let sheet = StatSheet {
            internal_values: true,
            scales: vec![mastery.clone(), other.clone()],
            stats: vec![],
        };
        let sword = definition("Escrime", Some(mastery.id), false);
        let sight = definition("Vision nocturne", None, false);
        let catalog = vec![sword.clone(), sight.clone()];

        let fine = [
            owned(&sword, Some(mastery.ranks[2].id)),
            owned(&sight, None),
        ];
        check_character_abilities(&catalog, &sheet, &fine).unwrap();

        let wrong = [
            owned(&sword, Some(other.ranks[0].id)),
            owned(&sight, Some(mastery.ranks[0].id)),
            owned(&definition("Disparue", None, false), None),
        ];
        let errors = check_character_abilities(&catalog, &sheet, &wrong).unwrap_err();
        assert!(errors.message_for("abilities.0.rank").is_some());
        assert!(errors.message_for("abilities.1.rank").is_some());
        assert!(errors.message_for("abilities.2.ability").is_some());

        let lines = ability_lines(&catalog, &sheet, &fine);
        assert_eq!(lines.len(), 2);
        let badge = lines[0].rank.as_ref().unwrap();
        assert_eq!(
            (badge.name.as_str(), badge.position, badge.out_of),
            ("Maître", 3, 3)
        );
        assert!(lines[0].mastery);
        assert!(!lines[1].mastery);
        assert_eq!(lines[1].note, "Apprise au monastère");
    }

    #[test]
    fn entries_are_deduplicated_and_limited() {
        let sword = definition("Escrime", None, false);
        let mut first = owned(&sword, None);
        first.note = "  ancienne  ".into();
        let mut second = owned(&sword, None);
        second.note = " nouvelle ".into();
        let kept = normalize_character_abilities(vec![first, second]).unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].note, "nouvelle");

        let mut too_long = owned(&sword, None);
        too_long.note = "x".repeat(ABILITY_NOTE_MAX_CHARS + 1);
        too_long.value = Some(i32::MAX);
        let errors = normalize_character_abilities(vec![too_long]).unwrap_err();
        assert!(errors.message_for("abilities.0.note").is_some());
        assert!(errors.message_for("abilities.0.value").is_some());

        let many = (0..=CHARACTER_ABILITIES_MAX)
            .map(|_| owned(&definition("x", None, false), None))
            .collect();
        let errors = normalize_character_abilities(many).unwrap_err();
        assert!(errors.message_for("abilities").is_some());
    }

    #[test]
    fn players_take_and_drop_only_open_abilities() {
        let mastery = scale();
        let sword = definition("Escrime", Some(mastery.id), false);
        let herbs = definition("Herboristerie", Some(mastery.id), true);
        let climb = definition("Escalade", None, true);
        let secret = definition("Sang maudit", None, false);
        let catalog = vec![sword.clone(), herbs.clone(), climb.clone(), secret.clone()];
        let current = vec![
            owned(&sword, Some(mastery.ranks[1].id)),
            owned(&herbs, Some(mastery.ranks[0].id)),
        ];

        // Il retire l'herboristerie, prend l'escalade, annote l'escrime, et
        // n'envoie pas l'escrime… qui reste quand même, avec sa maîtrise.
        let merged = merge_player_abilities(
            &catalog,
            &current,
            vec![PlayerAbility {
                ability: climb.id,
                note: "Falaises du nord".into(),
            }],
        )
        .unwrap();
        let ids: Vec<_> = merged.iter().map(|entry| entry.ability).collect();
        assert_eq!(ids, [sword.id, climb.id]);
        assert_eq!(merged[0].rank, Some(mastery.ranks[1].id));
        assert_eq!(merged[0].value, Some(42));
        assert_eq!(merged[1].rank, None);

        let annotated = merge_player_abilities(
            &catalog,
            &current,
            vec![
                PlayerAbility {
                    ability: sword.id,
                    note: " Lame d'Orme ".into(),
                },
                PlayerAbility {
                    ability: herbs.id,
                    note: String::new(),
                },
            ],
        )
        .unwrap();
        assert_eq!(annotated[0].note, "Lame d'Orme");
        assert_eq!(annotated[0].rank, Some(mastery.ranks[1].id));
        assert_eq!(annotated[1].note, "");

        let errors = merge_player_abilities(
            &catalog,
            &current,
            vec![PlayerAbility {
                ability: secret.id,
                note: String::new(),
            }],
        )
        .unwrap_err();
        assert!(errors.message_for("abilities.0.ability").is_some());
    }

    #[test]
    fn the_catalog_is_sorted_by_kind_then_name() {
        let mut catalog = vec![
            AbilityDefinition {
                kind: AbilityKind::Racial,
                ..definition("Vision nocturne", None, false)
            },
            definition("escrime", None, false),
            definition("Acrobatie", None, false),
        ];
        sort_catalog(&mut catalog);
        let names: Vec<_> = catalog.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["Acrobatie", "escrime", "Vision nocturne"]);
    }
}
