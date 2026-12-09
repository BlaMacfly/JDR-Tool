//! Campagnes : l'unité de base que le MJ crée, prépare et fait jouer.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::access_code::AccessCode;
use crate::id::{AssetId, CampaignId};
use crate::membership::CampaignAccess;
use crate::validation::{Collector, ValidationErrors, collapse_spaces};

pub const NAME_MAX_CHARS: usize = 120;
pub const UNIVERSE_MAX_CHARS: usize = 120;
pub const DESCRIPTION_MAX_CHARS: usize = 5000;
pub const PUBLIC_DESCRIPTION_MAX_CHARS: usize = 2000;

/// État d'avancement d'une campagne.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CampaignStatus {
    /// Le MJ prépare la campagne ; les joueurs ne peuvent pas la rejoindre.
    #[default]
    Preparation,
    /// La campagne est jouée.
    Active,
    /// La campagne est terminée ou mise de côté.
    Archived,
}

impl CampaignStatus {
    pub const ALL: [Self; 3] = [Self::Preparation, Self::Active, Self::Archived];

    /// Valeur technique stable, utilisée en base de données et dans l'API.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Preparation => "preparation",
            Self::Active => "active",
            Self::Archived => "archived",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.as_str() == code)
    }

    /// Libellé affiché à l'utilisateur.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Preparation => "En préparation",
            Self::Active => "En cours",
            Self::Archived => "Archivée",
        }
    }

    /// Les joueurs ne peuvent rejoindre qu'une campagne en cours.
    pub const fn accepts_players(self) -> bool {
        matches!(self, Self::Active)
    }
}

/// Campagne telle qu'elle est enregistrée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Campaign {
    pub id: CampaignId,
    pub name: String,
    /// Description et notes du MJ : jamais montrées aux joueurs.
    pub description: String,
    /// Présentation destinée aux joueurs (accroche, ambiance, attentes).
    pub public_description: String,
    /// Univers ou genre, en texte libre (« Médiéval fantastique », « Space opera »…).
    pub universe: String,
    pub access_code: AccessCode,
    pub status: CampaignStatus,
    pub access: CampaignAccess,
    /// Illustration de la campagne, montrée à ses joueurs.
    pub illustration: Option<AssetId>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Données saisies par le MJ pour créer une campagne.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CampaignDraft {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub universe: String,
}

impl CampaignDraft {
    /// Nettoie la saisie (espaces superflus) et la valide.
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let draft = Self {
            name: collapse_spaces(&self.name),
            description: self.description.trim().to_owned(),
            universe: collapse_spaces(&self.universe),
        };

        let mut errors = Collector::default();
        if draft.name.is_empty() {
            errors.push("name", "Le nom de la campagne est obligatoire.");
        }
        errors.max_chars("name", &draft.name, NAME_MAX_CHARS);
        errors.max_chars("universe", &draft.universe, UNIVERSE_MAX_CHARS);
        errors.max_chars("description", &draft.description, DESCRIPTION_MAX_CHARS);
        errors.finish()?;

        Ok(draft)
    }
}

/// Modification d'une campagne existante par le MJ.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CampaignUpdate {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub public_description: String,
    #[serde(default)]
    pub universe: String,
    pub status: CampaignStatus,
}

impl CampaignUpdate {
    /// Nettoie la saisie et la valide, avec les mêmes règles qu'à la création.
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let draft = CampaignDraft {
            name: self.name,
            description: self.description,
            universe: self.universe,
        }
        .normalized()?;

        let public_description = self.public_description.trim().to_owned();
        let mut errors = Collector::default();
        errors.max_chars(
            "public_description",
            &public_description,
            PUBLIC_DESCRIPTION_MAX_CHARS,
        );
        errors.finish()?;

        Ok(Self {
            name: draft.name,
            description: draft.description,
            public_description,
            universe: draft.universe,
            status: self.status,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(name: &str) -> CampaignDraft {
        CampaignDraft {
            name: name.to_owned(),
            ..CampaignDraft::default()
        }
    }

    #[test]
    fn normalizes_whitespace() {
        let normalized = CampaignDraft {
            name: "  Les   Terres  d'Émeraude ".into(),
            description: "\n Une longue histoire.\n\nEn deux paragraphes. \n".into(),
            universe: " Médiéval   fantastique ".into(),
        }
        .normalized()
        .unwrap();

        assert_eq!(normalized.name, "Les Terres d'Émeraude");
        assert_eq!(normalized.universe, "Médiéval fantastique");
        // Les sauts de ligne internes d'une description sont conservés.
        assert_eq!(
            normalized.description,
            "Une longue histoire.\n\nEn deux paragraphes."
        );
    }

    #[test]
    fn name_is_required() {
        let errors = draft("   ").normalized().unwrap_err();
        assert_eq!(
            errors.message_for("name"),
            Some("Le nom de la campagne est obligatoire.")
        );
    }

    #[test]
    fn lengths_are_counted_in_characters_not_bytes() {
        // 120 caractères accentués = 240 octets : doit être accepté.
        assert!(draft(&"é".repeat(NAME_MAX_CHARS)).normalized().is_ok());

        let errors = draft(&"é".repeat(NAME_MAX_CHARS + 1))
            .normalized()
            .unwrap_err();
        assert!(errors.message_for("name").unwrap().contains("120"));
    }

    #[test]
    fn reports_every_invalid_field_at_once() {
        let errors = CampaignDraft {
            name: String::new(),
            description: "x".repeat(DESCRIPTION_MAX_CHARS + 1),
            universe: "y".repeat(UNIVERSE_MAX_CHARS + 1),
        }
        .normalized()
        .unwrap_err();

        assert!(errors.message_for("name").is_some());
        assert!(errors.message_for("description").is_some());
        assert!(errors.message_for("universe").is_some());
    }

    #[test]
    fn update_checks_the_public_description() {
        let update = |public_description: String| CampaignUpdate {
            name: "Campagne".into(),
            description: String::new(),
            public_description,
            universe: String::new(),
            status: CampaignStatus::Active,
        };
        let normalized = update("  Une accroche. \n".into()).normalized().unwrap();
        assert_eq!(normalized.public_description, "Une accroche.");

        let errors = update("x".repeat(PUBLIC_DESCRIPTION_MAX_CHARS + 1))
            .normalized()
            .unwrap_err();
        assert!(errors.message_for("public_description").is_some());
    }

    #[test]
    fn status_codes_are_stable() {
        for status in CampaignStatus::ALL {
            assert_eq!(CampaignStatus::from_code(status.as_str()), Some(status));
            assert_eq!(
                serde_json::to_string(&status).unwrap(),
                format!("\"{}\"", status.as_str())
            );
        }
        assert_eq!(CampaignStatus::from_code("inconnu"), None);
    }

    #[test]
    fn only_active_campaigns_accept_players() {
        assert!(!CampaignStatus::Preparation.accepts_players());
        assert!(CampaignStatus::Active.accepts_players());
        assert!(!CampaignStatus::Archived.accepts_players());
    }
}
