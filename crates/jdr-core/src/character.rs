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

/// Champs qu'une autre personne a modifiés pendant une saisie, autrement que
/// la saisie elle-même : aucun des deux changements n'est choisi à la place
/// de l'auteur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditConflict {
    /// Libellés des champs en cause, dans l'ordre de la fiche.
    pub fields: Vec<&'static str>,
}

impl EditConflict {
    /// Message pour l'auteur de la saisie.
    pub fn message(&self) -> String {
        let list = self
            .fields
            .iter()
            .map(|field| format!("« {field} »"))
            .collect::<Vec<_>>()
            .join(", ");
        let (noun, verb) = if self.fields.len() > 1 {
            ("ces champs", "ont été modifiés")
        } else {
            ("ce champ", "a été modifié")
        };
        format!(
            "Pendant votre saisie, {list} {verb} par quelqu'un d'autre. Rien n'est enregistré : \
             choisissez la version à garder pour {noun}."
        )
    }
}

/// Version retenue pour un champ modifié des deux côtés.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    /// La saisie.
    Mine,
    /// La version enregistrée entre-temps.
    Theirs,
}

/// Fusion à trois d'une valeur : la saisie (`mine`) partie de `base`, et la
/// version enregistrée entre-temps (`theirs`).
fn merge_value<T: PartialEq + Clone>(
    label: &'static str,
    mine: T,
    base: &T,
    theirs: &T,
    keep: Keep,
    conflicts: &mut Vec<&'static str>,
) -> T {
    if mine == *base || mine == *theirs {
        theirs.clone()
    } else if theirs == base {
        mine
    } else {
        conflicts.push(label);
        match keep {
            Keep::Mine => mine,
            Keep::Theirs => theirs.clone(),
        }
    }
}

impl CharacterProfile {
    /// Fusionne la saisie (`self`), commencée sur la version `base`, avec la
    /// version enregistrée `current` : un champ que la saisie n'a pas touché
    /// garde la valeur enregistrée ; un champ touché d'un seul côté prend la
    /// nouvelle valeur ; un champ changé des deux côtés, différemment, est un
    /// conflit.
    pub fn merged(self, base: &Self, current: &Self) -> Result<Self, EditConflict> {
        let mut conflicts = Vec::new();
        let merged = self.merge_into(base, current, Keep::Theirs, &mut conflicts);
        if conflicts.is_empty() {
            Ok(merged)
        } else {
            Err(EditConflict { fields: conflicts })
        }
    }

    /// Comme [`Self::merged`], les conflits étant tranchés par `keep`.
    pub fn resolved(self, base: &Self, current: &Self, keep: Keep) -> Self {
        self.merge_into(base, current, keep, &mut Vec::new())
    }

    fn merge_into(
        self,
        base: &Self,
        current: &Self,
        keep: Keep,
        conflicts: &mut Vec<&'static str>,
    ) -> Self {
        let name = merge_value(
            SheetField::Name.label(),
            self.name,
            &base.name,
            &current.name,
            keep,
            conflicts,
        );
        let concept = merge_value(
            SheetField::Concept.label(),
            self.concept,
            &base.concept,
            &current.concept,
            keep,
            conflicts,
        );
        let description = merge_value(
            SheetField::Description.label(),
            self.description,
            &base.description,
            &current.description,
            keep,
            conflicts,
        );
        let mut sheet = current.sheet.clone();
        for field in SheetField::ALL {
            let (Some(mine), Some(before), Some(theirs)) = (
                self.sheet.value(field),
                base.sheet.value(field),
                current.sheet.value(field),
            ) else {
                continue;
            };
            if mine == before || mine == theirs {
                continue;
            }
            if theirs != before {
                conflicts.push(field.label());
                if keep == Keep::Theirs {
                    continue;
                }
            }
            sheet.take_fields(&self.sheet, SheetFields::from_iter([field]));
        }
        Self {
            name,
            concept,
            description,
            sheet,
        }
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

    /// Comme [`CharacterProfile::merged`], notes du MJ comprises.
    pub fn merged(self, base: &Self, current: &Self) -> Result<Self, EditConflict> {
        let mut conflicts = Vec::new();
        let merged = self.merge_into(base, current, Keep::Theirs, &mut conflicts);
        if conflicts.is_empty() {
            Ok(merged)
        } else {
            Err(EditConflict { fields: conflicts })
        }
    }

    /// Comme [`Self::merged`], les conflits étant tranchés par `keep`.
    pub fn resolved(self, base: &Self, current: &Self, keep: Keep) -> Self {
        self.merge_into(base, current, keep, &mut Vec::new())
    }

    fn merge_into(
        self,
        base: &Self,
        current: &Self,
        keep: Keep,
        conflicts: &mut Vec<&'static str>,
    ) -> Self {
        let profile = self
            .profile
            .merge_into(&base.profile, &current.profile, keep, conflicts);
        let gm_notes = merge_value(
            "Notes du MJ",
            self.gm_notes,
            &base.gm_notes,
            &current.gm_notes,
            keep,
            conflicts,
        );
        Self { profile, gm_notes }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simultaneous_edits_merge_field_by_field() {
        let base = CharacterProfile {
            name: "Elara".into(),
            concept: "Rôdeuse".into(),
            description: String::new(),
            sheet: CharacterSheet {
                health: "Indemne".into(),
                level: Some(3),
                ..CharacterSheet::default()
            },
        };
        // Le MJ a monté le niveau pendant que le joueur changeait sa santé et
        // son concept.
        let mut current = base.clone();
        current.sheet.level = Some(4);
        let mut mine = base.clone();
        mine.concept = "Rôdeuse en exil".into();
        mine.sheet.health = "Blessée".into();
        let merged = mine.clone().merged(&base, &current).unwrap();
        assert_eq!(merged.concept, "Rôdeuse en exil");
        assert_eq!(merged.sheet.health, "Blessée");
        assert_eq!(merged.sheet.level, Some(4));

        // Le même changement des deux côtés n'est pas un conflit.
        let mut same = current.clone();
        same.sheet.health = "Blessée".into();
        assert!(mine.clone().merged(&base, &same).is_ok());

        // Deux valeurs différentes pour le même champ : conflit, nommé.
        let mut other = current.clone();
        other.sheet.health = "Mourante".into();
        other.concept = "Rôdeuse repentie".into();
        let conflict = mine.clone().merged(&base, &other).unwrap_err();
        assert_eq!(conflict.fields, ["Concept", "Santé"]);
        assert!(
            conflict
                .message()
                .contains("« Concept », « Santé » ont été modifiés")
        );

        // Les notes du MJ suivent la même règle.
        let draft = |notes: &str| CharacterDraft {
            profile: base.clone(),
            gm_notes: notes.into(),
        };
        let conflict = draft("Traîtresse")
            .merged(&draft(""), &draft("Alliée"))
            .unwrap_err();
        assert_eq!(conflict.fields, ["Notes du MJ"]);
        assert_eq!(
            draft("")
                .merged(&draft(""), &draft("Alliée"))
                .unwrap()
                .gm_notes,
            "Alliée"
        );

        // Trancher : chaque côté garde ses changements sans conflit, et le
        // choix ne porte que sur les champs en conflit.
        let keep_mine = mine.clone().resolved(&base, &other, Keep::Mine);
        assert_eq!(keep_mine.sheet.health, "Blessée");
        assert_eq!(keep_mine.concept, "Rôdeuse en exil");
        assert_eq!(keep_mine.sheet.level, Some(4));
        let keep_theirs = mine.resolved(&base, &other, Keep::Theirs);
        assert_eq!(keep_theirs.sheet.health, "Mourante");
        assert_eq!(keep_theirs.concept, "Rôdeuse repentie");
    }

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
