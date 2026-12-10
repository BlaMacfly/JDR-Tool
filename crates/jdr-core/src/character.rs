//! Personnages d'une campagne. Le MJ les crée — avant même l'arrivée des
//! joueurs — puis les confie à un joueur.
//!
//! Nom, concept, présentation, portrait, notes du MJ et joueur associé
//! (phase 2), plus la fiche complète : identité détaillée, progression, état
//! ([`CharacterSheet`]). Les statistiques qualitatives sont à part
//! ([`crate::stats`]).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::id::{AssetId, CampaignId, CharacterId, UserId};
use crate::sheet::{CharacterSheet, SheetField, SheetFields};
use crate::society::CharacterRole;
use crate::validation::{Collector, ValidationErrors, collapse_spaces};

pub const CHARACTER_NAME_MAX_CHARS: usize = 120;
pub const CONCEPT_MAX_CHARS: usize = 160;
pub const CHARACTER_DESCRIPTION_MAX_CHARS: usize = 5000;
pub const GM_NOTES_MAX_CHARS: usize = 5000;

/// Personnage tel qu'il est enregistré.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Character {
    pub id: CharacterId,
    pub campaign_id: CampaignId,
    pub name: String,
    /// Le personnage en une ligne (« Rôdeuse elfe en exil »).
    pub concept: String,
    /// Présentation : apparence, histoire, ce que le joueur en sait.
    pub description: String,
    /// Notes du MJ : jamais montrées aux joueurs.
    pub gm_notes: String,
    pub portrait: Option<AssetId>,
    /// Joueur à qui le personnage est confié.
    pub owner: Option<UserId>,
    /// Identité détaillée, progression, état.
    #[serde(default)]
    pub sheet: CharacterSheet,
    /// Genre (personnage joueur, PNJ, créature…), modèle, lieu, comportement.
    #[serde(default)]
    pub role: CharacterRole,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Character {
    /// Ce qui se modifie par un formulaire de fiche.
    pub fn profile(&self) -> CharacterProfile {
        CharacterProfile {
            name: self.name.clone(),
            concept: self.concept.clone(),
            description: self.description.clone(),
            sheet: self.sheet.clone(),
        }
    }
}

/// La fiche hors notes du MJ et portrait : ce que le MJ modifie, et ce dont un
/// joueur peut modifier une partie si le MJ le permet.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CharacterProfile {
    pub name: String,
    #[serde(default)]
    pub concept: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub sheet: CharacterSheet,
}

impl CharacterProfile {
    /// Ce qu'un joueur propose, réduit aux champs que le MJ lui ouvre : les
    /// autres gardent leur valeur actuelle (une saisie restée ouverte pendant
    /// que le MJ modifiait la fiche n'efface donc rien).
    pub fn restricted_to(self, current: &Self, allowed: SheetFields) -> Self {
        let pick = |field: SheetField, proposed: String, current: &String| {
            if allowed.contains(field) {
                proposed
            } else {
                current.clone()
            }
        };
        let mut sheet = current.sheet.clone();
        sheet.take_fields(&self.sheet, allowed);
        Self {
            name: pick(SheetField::Name, self.name, &current.name),
            concept: pick(SheetField::Concept, self.concept, &current.concept),
            description: pick(
                SheetField::Description,
                self.description,
                &current.description,
            ),
            sheet,
        }
    }

    /// Nettoie la saisie et la valide.
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        let sheet = match self.sheet.normalized() {
            Ok(sheet) => sheet,
            Err(sheet_errors) => {
                errors.extend(sheet_errors);
                CharacterSheet::default()
            }
        };
        let profile = Self {
            name: collapse_spaces(&self.name),
            concept: collapse_spaces(&self.concept),
            description: self.description.trim().to_owned(),
            sheet,
        };
        if profile.name.is_empty() {
            errors.push("name", "Le nom du personnage est obligatoire.");
        }
        errors.max_chars("name", &profile.name, CHARACTER_NAME_MAX_CHARS);
        errors.max_chars("concept", &profile.concept, CONCEPT_MAX_CHARS);
        errors.max_chars(
            "description",
            &profile.description,
            CHARACTER_DESCRIPTION_MAX_CHARS,
        );
        errors.finish()?;
        Ok(profile)
    }
}

/// Personnage créé ou modifié par le MJ.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CharacterDraft {
    #[serde(flatten)]
    pub profile: CharacterProfile,
    #[serde(default)]
    pub gm_notes: String,
}

impl CharacterDraft {
    /// Nettoie la saisie et la valide, en signalant toutes les erreurs à la fois.
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let gm_notes = self.gm_notes.trim().to_owned();
        let mut errors = Collector::default();
        errors.max_chars("gm_notes", &gm_notes, GM_NOTES_MAX_CHARS);
        let profile = match self.profile.normalized() {
            Ok(profile) => Some(profile),
            Err(profile_errors) => {
                errors.extend(profile_errors);
                None
            }
        };
        errors.finish()?;
        Ok(Self {
            profile: profile.expect("aucune erreur de validation"),
            gm_notes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(name: &str) -> CharacterDraft {
        CharacterDraft {
            profile: CharacterProfile {
                name: name.into(),
                ..CharacterProfile::default()
            },
            gm_notes: String::new(),
        }
    }

    #[test]
    fn normalizes_the_input() {
        let draft = CharacterDraft {
            profile: CharacterProfile {
                name: "  Elara   Vent-de-Givre ".into(),
                concept: " Rôdeuse   elfe ".into(),
                description: "\n Née au nord.\n\nExilée. \n".into(),
                sheet: CharacterSheet::default(),
            },
            gm_notes: "  Sa sœur est vivante.  ".into(),
        }
        .normalized()
        .unwrap();
        assert_eq!(draft.profile.name, "Elara Vent-de-Givre");
        assert_eq!(draft.profile.concept, "Rôdeuse elfe");
        assert_eq!(draft.profile.description, "Née au nord.\n\nExilée.");
        assert_eq!(draft.gm_notes, "Sa sœur est vivante.");
    }

    #[test]
    fn the_name_is_required() {
        let errors = draft(" ").normalized().unwrap_err();
        assert_eq!(
            errors.message_for("name"),
            Some("Le nom du personnage est obligatoire.")
        );
    }

    #[test]
    fn reports_every_invalid_field_at_once() {
        let errors = CharacterDraft {
            profile: CharacterProfile {
                name: String::new(),
                concept: "c".repeat(CONCEPT_MAX_CHARS + 1),
                description: String::new(),
                sheet: CharacterSheet::default(),
            },
            gm_notes: "n".repeat(GM_NOTES_MAX_CHARS + 1),
        }
        .normalized()
        .unwrap_err();
        assert!(errors.message_for("name").is_some());
        assert!(errors.message_for("concept").is_some());
        assert!(errors.message_for("gm_notes").is_some());
    }

    #[test]
    fn a_draft_reads_as_flat_json() {
        let draft: CharacterDraft =
            serde_json::from_str(r#"{"name":"Elara","gm_notes":"secret"}"#).unwrap();
        assert_eq!(draft.profile.name, "Elara");
        assert_eq!(draft.profile.concept, "");
        assert_eq!(draft.gm_notes, "secret");
    }
}
