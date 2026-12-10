//! Lancers de dés d'une campagne : les règles fixées par le MJ et les lancers
//! enregistrés. La lecture des lancers et les tirages sont l'affaire de la
//! crate `jdr-dice`.

use chrono::{DateTime, Utc};
use jdr_dice::{Expression, Roll};
use serde::{Deserialize, Serialize};

use crate::validation::{Collector, collapse_spaces};
use crate::{CampaignId, CharacterId, DiceRollId, UserId, ValidationErrors};

/// Lancers prédéfinis au plus, par campagne.
pub const DICE_PRESETS_MAX: usize = 30;
/// Longueur maximale du nom d'un lancer prédéfini.
pub const DICE_PRESET_NAME_MAX_CHARS: usize = 40;
/// Longueur maximale de la raison d'un lancer (« Attaque », « Perception »…).
pub const ROLL_LABEL_MAX_CHARS: usize = 60;
/// Lancers gardés par campagne : au-delà, les plus anciens s'effacent.
pub const DICE_ROLLS_KEPT: u32 = 1000;
/// Lancers renvoyés au plus par page d'historique.
pub const DICE_ROLLS_PAGE_MAX: u32 = 100;

/// Qui voit un lancer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RollVisibility {
    /// Toute la table : le MJ et les joueurs acceptés.
    #[default]
    Public,
    /// Celui qui lance et le MJ ; lancé par le MJ, le MJ seul.
    Private,
}

impl RollVisibility {
    pub const ALL: [Self; 2] = [Self::Public, Self::Private];

    /// Code stocké en base (identique à la forme JSON).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Private => "private",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.as_str() == code)
    }
}

/// Lancer prédéfini, proposé en un clic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DicePreset {
    pub name: String,
    pub expression: String,
    /// Proposé aussi aux joueurs ; sinon au MJ seul.
    #[serde(default = "yes")]
    pub for_players: bool,
}

/// Règles de lancer d'une campagne, fixées par le MJ.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiceRules {
    #[serde(default)]
    pub presets: Vec<DicePreset>,
    /// Les joueurs peuvent lancer en privé : vus d'eux et du MJ seulement.
    #[serde(default = "yes")]
    pub players_roll_privately: bool,
}

fn yes() -> bool {
    true
}

impl Default for DiceRules {
    fn default() -> Self {
        Self {
            presets: Vec::new(),
            players_roll_privately: true,
        }
    }
}

impl DiceRules {
    /// Nettoie la saisie du MJ et la valide. Les lancers prédéfinis sont
    /// réécrits sous leur forme canonique. Les erreurs portent sur
    /// `presets.<n>.name` ou `presets.<n>.expression`.
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        if self.presets.len() > DICE_PRESETS_MAX {
            errors.push(
                "presets",
                format!("{DICE_PRESETS_MAX} lancers prédéfinis au plus."),
            );
        }
        let presets = self
            .presets
            .into_iter()
            .enumerate()
            .map(|(index, preset)| {
                let name_field = format!("presets.{index}.name");
                let name = collapse_spaces(&preset.name);
                if name.is_empty() {
                    errors.push(&name_field, "Donnez un nom à ce lancer.");
                }
                errors.max_chars(&name_field, &name, DICE_PRESET_NAME_MAX_CHARS);
                errors.no_control(&name_field, &name);
                let expression = match Expression::parse(&preset.expression) {
                    Ok(expression) => expression.to_string(),
                    Err(error) => {
                        errors.push(&format!("presets.{index}.expression"), error.to_string());
                        preset.expression
                    }
                };
                DicePreset {
                    name,
                    expression,
                    for_players: preset.for_players,
                }
            })
            .collect();
        errors.finish()?;
        Ok(Self {
            presets,
            players_roll_privately: self.players_roll_privately,
        })
    }

    /// Ce que les joueurs voient des règles : les lancers prédéfinis qui leur
    /// sont proposés.
    pub fn for_players(&self) -> Self {
        Self {
            presets: self
                .presets
                .iter()
                .filter(|preset| preset.for_players)
                .cloned()
                .collect(),
            players_roll_privately: self.players_roll_privately,
        }
    }
}

/// Lancer demandé par le MJ ou un joueur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RollDraft {
    pub expression: String,
    /// Raison du lancer, facultative.
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub visibility: RollVisibility,
    /// Personnage pour qui l'on lance, facultatif.
    #[serde(default)]
    pub character: Option<CharacterId>,
}

impl RollDraft {
    /// Nettoie la saisie et la valide ; rend aussi le lancer lu.
    pub fn normalized(self) -> Result<(Self, Expression), ValidationErrors> {
        let mut errors = Collector::default();
        let label = collapse_spaces(&self.label);
        errors.max_chars("label", &label, ROLL_LABEL_MAX_CHARS);
        errors.no_control("label", &label);
        let expression = Expression::parse(&self.expression);
        if let Err(error) = &expression {
            errors.push("expression", error.to_string());
        }
        errors.finish()?;
        let expression = expression.expect("erreur déjà signalée");
        Ok((
            Self {
                expression: expression.to_string(),
                label,
                visibility: self.visibility,
                character: self.character,
            },
            expression,
        ))
    }
}

/// Lancer enregistré.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiceRoll {
    pub id: DiceRollId,
    pub campaign_id: CampaignId,
    /// Qui a lancé, s'il est encore connu du serveur.
    pub roller_id: Option<UserId>,
    /// Son nom au moment du lancer.
    pub roller_name: String,
    pub by_gm: bool,
    pub character_id: Option<CharacterId>,
    /// Le nom du personnage au moment du lancer.
    pub character_name: Option<String>,
    pub label: String,
    pub visibility: RollVisibility,
    pub roll: Roll,
    /// Ce que voient les joueurs à la place du lancer résolu et de ses dés,
    /// avec le total (système hybride : il trahirait des valeurs internes).
    pub shown_expression: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(name: &str, expression: &str) -> DicePreset {
        DicePreset {
            name: name.into(),
            expression: expression.into(),
            for_players: true,
        }
    }

    #[test]
    fn rules_are_cleaned_and_checked() {
        let rules = DiceRules {
            presets: vec![preset("  Attaque   à l'épée ", "D20 + 5")],
            players_roll_privately: false,
        }
        .normalized()
        .unwrap();
        assert_eq!(rules.presets[0].name, "Attaque à l'épée");
        assert_eq!(rules.presets[0].expression, "1d20+5");
        assert!(!rules.players_roll_privately);

        let errors = DiceRules {
            presets: vec![preset("Bon", "1d6"), preset(" ", "1d"), preset("x", "1d6")],
            players_roll_privately: true,
        }
        .normalized()
        .unwrap_err();
        assert!(errors.message_for("presets.1.name").is_some());
        assert!(
            errors
                .message_for("presets.1.expression")
                .unwrap()
                .contains("incomplet")
        );
        assert_eq!(errors.fields.len(), 2);

        let many = DiceRules {
            presets: vec![preset("x", "1d6"); DICE_PRESETS_MAX + 1],
            players_roll_privately: true,
        };
        assert!(
            many.normalized()
                .unwrap_err()
                .message_for("presets")
                .is_some()
        );
    }

    #[test]
    fn players_only_see_their_presets() {
        let mut secret = preset("Perception passive", "1d20+3");
        secret.for_players = false;
        let rules = DiceRules {
            presets: vec![preset("Avantage", "2d20kh1"), secret],
            players_roll_privately: true,
        };
        let names: Vec<_> = rules
            .for_players()
            .presets
            .into_iter()
            .map(|p| p.name)
            .collect();
        assert_eq!(names, ["Avantage"]);
    }

    #[test]
    fn older_rules_get_defaults() {
        let rules: DiceRules = serde_json::from_str("{}").unwrap();
        assert_eq!(rules, DiceRules::default());
        let preset: DicePreset =
            serde_json::from_str(r#"{"name":"Init","expression":"1d20"}"#).unwrap();
        assert!(preset.for_players);
    }

    #[test]
    fn roll_drafts_are_checked() {
        let (draft, expression) = RollDraft {
            expression: "2 d20 kh1 + 3".into(),
            label: "  Attaque ".into(),
            visibility: RollVisibility::Private,
            character: None,
        }
        .normalized()
        .unwrap();
        assert_eq!(draft.expression, "2d20kh1+3");
        assert_eq!(draft.label, "Attaque");
        assert_eq!(expression.to_string(), "2d20kh1+3");

        let errors = RollDraft {
            expression: "1d".into(),
            label: "x".repeat(ROLL_LABEL_MAX_CHARS + 1),
            visibility: RollVisibility::Public,
            character: None,
        }
        .normalized()
        .unwrap_err();
        assert!(errors.message_for("expression").is_some());
        assert!(errors.message_for("label").is_some());
    }

    #[test]
    fn visibility_codes_are_stable() {
        for visibility in RollVisibility::ALL {
            assert_eq!(
                RollVisibility::from_code(visibility.as_str()),
                Some(visibility)
            );
            assert_eq!(
                serde_json::to_string(&visibility).unwrap(),
                format!("\"{}\"", visibility.as_str())
            );
        }
    }
}
