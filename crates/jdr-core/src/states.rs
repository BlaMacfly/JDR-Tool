//! États personnalisés : empoisonné, béni, épuisé, invisible… Le MJ les
//! définit (nom, icône, couleur, description, effets sur les
//! statistiques) et les pose sur les personnages. Leurs effets s'ajoutent à
//! ceux de l'équipement ; les conditions du moteur de règles peuvent tester
//! leur présence.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::inventory::{StatBonus, StatModifier, add_modifiers, normalize_modifiers};
use crate::stats::normalize_color;
use crate::validation::{Collector, collapse_spaces};
use crate::{StatSheet, StateId, ValidationErrors};

/// États au plus, par campagne.
pub const STATES_MAX: usize = 200;
/// États au plus sur un personnage.
pub const CHARACTER_STATES_MAX: usize = 30;
pub const STATE_NAME_MAX_CHARS: usize = 60;
pub const STATE_ICON_MAX_CHARS: usize = 4;
pub const STATE_DESCRIPTION_MAX_CHARS: usize = 2_000;
/// Durée habituelle (« 1 heure », « jusqu'au repos »), et note sur un
/// personnage (« depuis la morsure de la vouivre »).
pub const STATE_SHORT_MAX_CHARS: usize = 120;

coded_enum! {
    /// Genre d'un état, pour le présenter.
    StateKind {
        Ailment => "ailment", "Altération", "Altérations";
        Blessing => "blessing", "Bienfait", "Bienfaits";
        Curse => "curse", "Malédiction", "Malédictions";
        Other => "other", "Autre", "Autres";
    }
}

// `coded_enum!` ne permet pas `#[default]` sur une variante.
#[allow(clippy::derivable_impls)]
impl Default for StateKind {
    fn default() -> Self {
        Self::Ailment
    }
}

/// Un état défini par le MJ.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateDefinition {
    pub id: StateId,
    pub kind: StateKind,
    pub name: String,
    pub icon: String,
    /// `#rrggbb`, ou vide.
    pub color: String,
    pub description: String,
    pub duration: String,
    pub modifiers: Vec<StatModifier>,
}

/// État saisi par le MJ.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StateDraft {
    pub kind: StateKind,
    pub name: String,
    pub icon: String,
    pub color: String,
    pub description: String,
    pub duration: String,
    pub modifiers: Vec<StatModifier>,
}

impl StateDraft {
    /// Nettoie la saisie et la valide contre la fiche de la campagne. Les
    /// erreurs portent sur `name`, `icon`, `color`, `description`,
    /// `duration`, `modifiers`, `modifiers.<n>.stat`, `.ranks` ou `.value`.
    pub fn validated(
        self,
        id: StateId,
        sheet: &StatSheet,
    ) -> Result<StateDefinition, ValidationErrors> {
        let mut errors = Collector::default();
        let name = collapse_spaces(&self.name);
        if name.is_empty() {
            errors.push("name", "Donnez un nom à l'état.");
        }
        errors.max_chars("name", &name, STATE_NAME_MAX_CHARS);
        errors.no_control("name", &name);
        let icon = self.icon.trim().to_owned();
        errors.max_chars("icon", &icon, STATE_ICON_MAX_CHARS);
        errors.no_control("icon", &icon);
        let color = normalize_color(&self.color).unwrap_or_else(|| {
            errors.push("color", "Une couleur s'écrit #rrggbb.");
            String::new()
        });
        let description = self.description.trim().to_owned();
        errors.max_chars("description", &description, STATE_DESCRIPTION_MAX_CHARS);
        let duration = collapse_spaces(&self.duration);
        errors.max_chars("duration", &duration, STATE_SHORT_MAX_CHARS);
        errors.no_control("duration", &duration);
        let modifiers = normalize_modifiers(&mut errors, self.modifiers);
        for (index, modifier) in modifiers.iter().enumerate() {
            if sheet.stat(modifier.stat).is_none() {
                errors.push(
                    &format!("modifiers.{index}.stat"),
                    "Cette statistique n'existe plus : rechargez la page.",
                );
            }
        }
        errors.finish()?;
        Ok(StateDefinition {
            id,
            kind: self.kind,
            name,
            icon,
            color,
            description,
            duration,
            modifiers,
        })
    }
}

impl StateDefinition {
    pub fn draft(&self) -> StateDraft {
        StateDraft {
            kind: self.kind,
            name: self.name.clone(),
            icon: self.icon.clone(),
            color: self.color.clone(),
            description: self.description.clone(),
            duration: self.duration.clone(),
            modifiers: self.modifiers.clone(),
        }
    }
}

/// Un état posé sur un personnage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterState {
    pub state: StateId,
    /// Note du MJ (« jusqu'à l'aube », « morsure de vouivre »).
    #[serde(default)]
    pub note: String,
}

/// Valide les états d'un personnage (la saisie remplace le tout ; un état
/// une fois, la dernière saisie l'emporte). Les erreurs portent sur `states`
/// ou `states.<n>.note`.
pub fn check_character_states(
    states: Vec<CharacterState>,
    catalog: &[StateDefinition],
) -> Result<Vec<CharacterState>, ValidationErrors> {
    let mut errors = Collector::default();
    let mut seen = HashSet::new();
    let mut kept = Vec::with_capacity(states.len());
    for (index, entry) in states.into_iter().enumerate().rev() {
        if !seen.insert(entry.state) {
            continue;
        }
        if !catalog.iter().any(|s| s.id == entry.state) {
            errors.push(
                "states",
                "Un de ces états n'existe plus : rechargez la page.",
            );
        }
        let note = collapse_spaces(&entry.note);
        let field = format!("states.{index}.note");
        errors.max_chars(&field, &note, STATE_SHORT_MAX_CHARS);
        errors.no_control(&field, &note);
        kept.push(CharacterState {
            state: entry.state,
            note,
        });
    }
    kept.reverse();
    if kept.len() > CHARACTER_STATES_MAX {
        errors.push(
            "states",
            format!("{CHARACTER_STATES_MAX} états au plus sur un personnage."),
        );
    }
    errors.finish()?;
    Ok(kept)
}

/// Ajoute aux bonus (ceux de l'équipement, par exemple) les effets des
/// états du personnage, chaque état noté comme source.
pub fn add_state_effects(
    bonuses: &mut Vec<StatBonus>,
    catalog: &[StateDefinition],
    active: &[CharacterState],
) {
    for entry in active {
        if let Some(state) = catalog.iter().find(|s| s.id == entry.state) {
            add_modifiers(bonuses, &state.modifiers, &state.name);
        }
    }
}

/// Un état tel qu'on le montre sur une fiche (sans ses effets chiffrés, que
/// les joueurs ne voient pas).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateBadge {
    pub id: StateId,
    pub kind: StateKind,
    pub name: String,
    pub icon: String,
    pub color: String,
    pub description: String,
    pub duration: String,
    pub note: String,
}

/// Les états d'un personnage, tels qu'on les montre.
pub fn state_badges(catalog: &[StateDefinition], active: &[CharacterState]) -> Vec<StateBadge> {
    active
        .iter()
        .filter_map(|entry| {
            let state = catalog.iter().find(|s| s.id == entry.state)?;
            Some(StateBadge {
                id: state.id,
                kind: state.kind,
                name: state.name.clone(),
                icon: state.icon.clone(),
                color: state.color.clone(),
                description: state.description.clone(),
                duration: state.duration.clone(),
                note: entry.note.clone(),
            })
        })
        .collect()
}

/// États proposés à la création d'une campagne : genre, nom, icône,
/// couleur, description.
pub const DEFAULT_STATES: [(StateKind, &str, &str, &str, &str); 6] = [
    (
        StateKind::Ailment,
        "Empoisonné",
        "☠",
        "#4f8a3a",
        "Le poison affaiblit le corps tant qu'il n'est pas soigné.",
    ),
    (
        StateKind::Ailment,
        "Épuisé",
        "💤",
        "#7a6a55",
        "Fatigue extrême : chaque effort coûte.",
    ),
    (
        StateKind::Ailment,
        "Effrayé",
        "😱",
        "#6b4f8a",
        "La peur trouble le jugement.",
    ),
    (
        StateKind::Ailment,
        "Blessé",
        "🩸",
        "#a33a3a",
        "Une blessure sérieuse, qui demande des soins.",
    ),
    (
        StateKind::Blessing,
        "Béni",
        "✨",
        "#c9a227",
        "Une faveur divine accompagne le personnage.",
    ),
    (
        StateKind::Other,
        "Invisible",
        "👁",
        "#5a7d9a",
        "Personne ne le voit, tant qu'il ne se trahit pas.",
    ),
];
