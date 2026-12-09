//! Personnes connues du serveur : le maître du jeu et les joueurs.
//!
//! Le MJ possède le serveur et ses campagnes. Un joueur est une identité créée
//! la première fois qu'il demande à rejoindre une campagne : un nom affiché et
//! un jeton conservé par son appareil, sans adresse e-mail ni mot de passe.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::id::UserId;
use crate::validation::{Collector, ValidationErrors, collapse_spaces};

pub const DISPLAY_NAME_MAX_CHARS: usize = 60;
pub const PASSWORD_MIN_CHARS: usize = 10;
pub const PASSWORD_MAX_CHARS: usize = 200;

/// Rôle d'une personne sur le serveur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Maître du jeu : crée et administre les campagnes.
    Gm,
    /// Joueur : rejoint des campagnes et y incarne des personnages.
    Player,
}

impl Role {
    pub const ALL: [Self; 2] = [Self::Gm, Self::Player];

    /// Valeur technique stable, utilisée en base de données et dans l'API.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Gm => "gm",
            Self::Player => "player",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|role| role.as_str() == code)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Gm => "Maître du jeu",
            Self::Player => "Joueur",
        }
    }
}

/// Personne connue du serveur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub id: UserId,
    pub display_name: String,
    pub role: Role,
    pub created_at: DateTime<Utc>,
}

/// Nettoie et valide un nom affiché (champ `display_name`).
pub fn normalize_display_name(raw: &str) -> Result<String, ValidationErrors> {
    let name = collapse_spaces(raw);
    let mut errors = Collector::default();
    if name.is_empty() {
        errors.push("display_name", "Indiquez un nom.");
    }
    errors.max_chars("display_name", &name, DISPLAY_NAME_MAX_CHARS);
    errors.no_control("display_name", &name);
    errors.finish()?;
    Ok(name)
}

/// Vérifie qu'un nouveau mot de passe est acceptable.
///
/// Seule la longueur est imposée : une longue phrase facile à retenir vaut mieux
/// qu'un mot court truffé de symboles.
pub fn check_new_password(field: &str, password: &str) -> Result<(), ValidationErrors> {
    let mut errors = Collector::default();
    let count = password.chars().count();
    if count < PASSWORD_MIN_CHARS {
        errors.push(
            field,
            format!("{PASSWORD_MIN_CHARS} caractères au minimum ({count} saisis)."),
        );
    }
    errors.max_chars(field, password, PASSWORD_MAX_CHARS);
    errors.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_names_are_cleaned_and_bounded() {
        assert_eq!(
            normalize_display_name("  Aria   la  Rôdeuse ").unwrap(),
            "Aria la Rôdeuse"
        );
        assert!(normalize_display_name("   ").is_err());
        assert!(normalize_display_name(&"é".repeat(DISPLAY_NAME_MAX_CHARS)).is_ok());
        assert!(normalize_display_name(&"é".repeat(DISPLAY_NAME_MAX_CHARS + 1)).is_err());
        // Les caractères de contrôle invisibles sont refusés.
        let errors = normalize_display_name("Aria\u{7}").unwrap_err();
        assert!(errors.message_for("display_name").is_some());
    }

    #[test]
    fn passwords_need_a_minimum_length() {
        assert!(check_new_password("new_password", "court").is_err());
        assert!(check_new_password("new_password", "une phrase assez longue").is_ok());
        assert!(check_new_password("new_password", &"x".repeat(PASSWORD_MAX_CHARS + 1)).is_err());
        let errors = check_new_password("new_password", "abc").unwrap_err();
        assert!(errors.message_for("new_password").unwrap().contains("10"));
    }

    #[test]
    fn role_codes_are_stable() {
        for role in Role::ALL {
            assert_eq!(Role::from_code(role.as_str()), Some(role));
            assert_eq!(
                serde_json::to_string(&role).unwrap(),
                format!("\"{}\"", role.as_str())
            );
        }
    }
}
