//! Séances de jeu : les rendez-vous d'une campagne, que le MJ prévoit, ouvre,
//! met en pause et termine.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::id::{CampaignId, GameSessionId};
use crate::validation::{Collector, ValidationErrors, collapse_spaces};

pub const SESSION_TITLE_MAX_CHARS: usize = 120;

/// Où en est une séance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameSessionStatus {
    /// Prévue : le MJ l'a annoncée, elle n'a pas commencé.
    #[default]
    Planned,
    /// La partie se joue.
    Open,
    /// La partie est suspendue (pause, interruption) et reprendra.
    Paused,
    /// La séance est terminée.
    Closed,
}

impl GameSessionStatus {
    pub const ALL: [Self; 4] = [Self::Planned, Self::Open, Self::Paused, Self::Closed];

    /// Valeur technique stable, utilisée en base de données et dans l'API.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Open => "open",
            Self::Paused => "paused",
            Self::Closed => "closed",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.as_str() == code)
    }

    /// Libellé affiché à l'utilisateur.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Planned => "Prévue",
            Self::Open => "En cours",
            Self::Paused => "En pause",
            Self::Closed => "Terminée",
        }
    }

    /// Vrai pour une séance commencée et pas encore terminée. Une campagne n'en
    /// a jamais plus d'une à la fois.
    pub const fn is_live(self) -> bool {
        matches!(self, Self::Open | Self::Paused)
    }

    /// Changements d'état que le MJ peut demander.
    ///
    /// Une séance terminée le reste : pour rejouer, le MJ en prévoit une autre.
    pub const fn can_become(self, target: Self) -> bool {
        matches!(
            (self, target),
            (Self::Planned | Self::Paused, Self::Open)
                | (Self::Open, Self::Paused)
                | (Self::Open | Self::Paused, Self::Closed)
        )
    }
}

/// Séance telle qu'elle est enregistrée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameSession {
    pub id: GameSessionId,
    pub campaign_id: CampaignId,
    /// Numéro d'ordre dans la campagne (1, 2, 3…), jamais réattribué.
    pub number: u32,
    pub title: String,
    pub status: GameSessionStatus,
    /// Date annoncée aux joueurs, si le MJ en a fixé une.
    pub scheduled_for: Option<DateTime<Utc>>,
    /// Première ouverture de la séance.
    pub opened_at: Option<DateTime<Utc>>,
    pub closed_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

/// Séance prévue ou modifiée par le MJ.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GameSessionDraft {
    /// Titre libre ; vide, la séance s'appelle « Séance n ».
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub scheduled_for: Option<DateTime<Utc>>,
}

impl GameSessionDraft {
    /// Nettoie la saisie et la valide.
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let title = collapse_spaces(&self.title);
        let mut errors = Collector::default();
        errors.max_chars("title", &title, SESSION_TITLE_MAX_CHARS);
        errors.finish()?;
        Ok(Self {
            title,
            scheduled_for: self.scheduled_for,
        })
    }
}

/// Titre donné à une séance que le MJ n'a pas nommée.
pub fn default_session_title(number: u32) -> String {
    format!("Séance {number}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_stable() {
        for status in GameSessionStatus::ALL {
            assert_eq!(GameSessionStatus::from_code(status.as_str()), Some(status));
            assert_eq!(
                serde_json::to_string(&status).unwrap(),
                format!("\"{}\"", status.as_str())
            );
        }
        assert_eq!(GameSessionStatus::from_code("active"), None);
    }

    #[test]
    fn a_session_is_played_then_ended() {
        use GameSessionStatus::*;
        assert!(Planned.can_become(Open));
        assert!(Open.can_become(Paused));
        assert!(Paused.can_become(Open));
        assert!(Open.can_become(Closed));
        assert!(Paused.can_become(Closed));
        // Pas de retour en arrière : une séance commencée n'est plus « prévue »,
        // une séance terminée ne rouvre pas.
        for status in GameSessionStatus::ALL {
            assert!(!status.can_become(Planned));
            assert!(!Closed.can_become(status));
            assert!(!status.can_become(status));
        }
        // Une séance qui n'a pas commencé ne se « termine » pas : on la supprime.
        assert!(!Planned.can_become(Closed));
        assert!(!Planned.can_become(Paused));
    }

    #[test]
    fn only_started_sessions_are_live() {
        assert!(!GameSessionStatus::Planned.is_live());
        assert!(GameSessionStatus::Open.is_live());
        assert!(GameSessionStatus::Paused.is_live());
        assert!(!GameSessionStatus::Closed.is_live());
    }

    #[test]
    fn the_title_is_optional_and_bounded() {
        let draft = GameSessionDraft {
            title: "  Le   bal des masques ".into(),
            scheduled_for: None,
        }
        .normalized()
        .unwrap();
        assert_eq!(draft.title, "Le bal des masques");

        assert!(GameSessionDraft::default().normalized().is_ok());
        let errors = GameSessionDraft {
            title: "x".repeat(SESSION_TITLE_MAX_CHARS + 1),
            scheduled_for: None,
        }
        .normalized()
        .unwrap_err();
        assert!(errors.message_for("title").is_some());
        assert_eq!(default_session_title(3), "Séance 3");
    }
}
