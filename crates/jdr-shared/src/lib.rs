//! Protocole entre le serveur et les interfaces (web, bureau, Android).
//!
//! Tout ce qui transite par l'API HTTP — et, à partir de la phase 7, par
//! WebSocket — est décrit ici, de sorte qu'un changement de protocole casse la
//! compilation des deux côtés au lieu de casser à l'exécution.

use jdr_core::{CampaignStatus, FieldError, Role, User};
use serde::{Deserialize, Serialize};

/// Chemins de l'API, relatifs à la racine du serveur.
pub mod routes {
    pub const HEALTH: &str = "/api/health";
    pub const CAMPAIGNS: &str = "/api/campaigns";
    pub const JOIN_LOOKUP: &str = "/api/join/lookup";

    pub const AUTH_ME: &str = "/api/auth/me";
    pub const AUTH_GM_LOCAL: &str = "/api/auth/gm/local";
    pub const AUTH_GM_LOGIN: &str = "/api/auth/gm/login";
    pub const AUTH_GM_PASSWORD: &str = "/api/auth/gm/password";
    pub const AUTH_PLAYER: &str = "/api/auth/player";
    pub const AUTH_NAME: &str = "/api/auth/name";
    pub const AUTH_LOGOUT: &str = "/api/auth/logout";

    pub fn campaign(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}")
    }
}

/// Réponse de `GET /api/health`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Health {
    pub name: String,
    pub version: String,
}

/// Catégorie d'erreur renvoyée par l'API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// La requête est mal formée (JSON invalide, identifiant illisible…).
    BadRequest,
    /// Les données sont bien formées mais refusées par les règles métier.
    Validation,
    /// La ressource demandée n'existe pas.
    NotFound,
    /// Il faut être connecté (en tant que MJ ou joueur, selon la route).
    Unauthorized,
    /// L'opération n'est pas permise.
    Forbidden,
    /// L'opération contredit l'état actuel (séance déjà ouverte…).
    Conflict,
    /// Trop de tentatives : il faut patienter.
    TooManyRequests,
    /// Erreur interne du serveur.
    Internal,
}

/// Corps de toute réponse d'erreur de l'API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiError {
    pub code: ErrorCode,
    /// Message destiné à l'utilisateur.
    pub message: String,
    /// Détail par champ pour les erreurs de validation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<FieldError>,
}

/// Corps de `POST /api/join/lookup` : le joueur soumet le code reçu du MJ.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinLookupRequest {
    pub code: String,
}

/// Ce qu'un joueur a le droit de voir d'une campagne avant de l'avoir rejointe.
///
/// Type volontairement distinct de `jdr_core::Campaign` : ajouter un champ à la
/// campagne ne l'expose pas aux joueurs par accident. La description n'y figure
/// pas : elle peut contenir des notes de préparation du MJ.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CampaignPublicSummary {
    pub name: String,
    pub universe: String,
    pub status: CampaignStatus,
}

/// Corps vide (`{}`) des requêtes d'action sans paramètre.
///
/// Toute écriture exige un corps JSON : un formulaire d'un autre site ne peut
/// pas en envoyer sans l'accord du serveur, ce qui ferme la porte aux requêtes
/// forgées depuis une page malveillante.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Empty {}

/// Réponse de `GET /api/auth/me` : qui est connecté depuis ce navigateur.
///
/// Un même navigateur peut porter les deux identités à la fois (le MJ qui
/// teste sa campagne côté joueur) ; elles restent indépendantes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Me {
    pub gm: Option<User>,
    pub player: Option<User>,
    /// Vrai si ce navigateur peut ouvrir la session du MJ sans mot de passe,
    /// parce qu'il tourne sur la machine même qui exécute le serveur.
    pub local_gm_login: bool,
    /// Vrai si le MJ a défini un mot de passe (connexion depuis un autre appareil).
    pub gm_password_set: bool,
}

/// Corps de `POST /api/auth/gm/login`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GmLoginRequest {
    pub password: String,
}

/// Corps de `PUT /api/auth/gm/password`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GmPasswordChange {
    /// Mot de passe actuel, exigé s'il en existe un.
    #[serde(default)]
    pub current_password: String,
    pub new_password: String,
}

/// Corps de `DELETE /api/auth/gm/password`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GmPasswordRemoval {
    pub current_password: String,
}

/// Corps de `POST /api/auth/player` (création d'une identité de joueur) et de
/// `PUT /api/auth/name` (changement de nom).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayNameRequest {
    pub display_name: String,
    /// Identité visée par un changement de nom ; ignoré à la création.
    #[serde(default = "player_role")]
    pub role: Role,
}

fn player_role() -> Role {
    Role::Player
}

/// Corps de `POST /api/auth/logout`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogoutRequest {
    pub role: Role,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_error_omits_empty_field_list() {
        let error = ApiError {
            code: ErrorCode::NotFound,
            message: "Campagne introuvable.".into(),
            fields: vec![],
        };
        assert_eq!(
            serde_json::to_string(&error).unwrap(),
            r#"{"code":"not_found","message":"Campagne introuvable."}"#
        );
        assert_eq!(
            serde_json::from_str::<ApiError>(
                r#"{"code":"not_found","message":"Campagne introuvable."}"#
            )
            .unwrap(),
            error
        );
    }
}
