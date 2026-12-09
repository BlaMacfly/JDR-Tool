//! Protocole entre le serveur et les interfaces (web, bureau, Android).
//!
//! Tout ce qui transite par l'API HTTP — et, à partir de la phase 7, par
//! WebSocket — est décrit ici, de sorte qu'un changement de protocole casse la
//! compilation des deux côtés au lieu de casser à l'exécution.

use chrono::{DateTime, Utc};
use jdr_core::{
    Campaign, CampaignId, CampaignStatus, FieldError, JoinPolicy, MembershipStatus, PlayerCounts,
    Role, User,
};
use serde::{Deserialize, Serialize};

/// Chemins de l'API, relatifs à la racine du serveur.
pub mod routes {
    pub const HEALTH: &str = "/api/health";
    pub const CAMPAIGNS: &str = "/api/campaigns";
    pub const JOIN_LOOKUP: &str = "/api/join/lookup";
    pub const JOIN: &str = "/api/join";
    pub const PLAYER_CAMPAIGNS: &str = "/api/player/campaigns";

    pub const AUTH_ME: &str = "/api/auth/me";
    pub const AUTH_GM_LOCAL: &str = "/api/auth/gm/local";
    pub const AUTH_GM_LOGIN: &str = "/api/auth/gm/login";
    pub const AUTH_GM_PASSWORD: &str = "/api/auth/gm/password";
    pub const AUTH_PLAYER: &str = "/api/auth/player";
    pub const AUTH_NAME: &str = "/api/auth/name";
    pub const AUTH_LOGOUT: &str = "/api/auth/logout";
    pub const AUTH_PLAYER_CODE: &str = "/api/auth/player/code";
    pub const AUTH_PLAYER_RECONNECT: &str = "/api/auth/player/reconnect";

    pub fn campaign(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}")
    }

    pub fn campaign_access(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/access")
    }

    pub fn campaign_access_code(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/access-code")
    }

    pub fn campaign_members(id: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/members")
    }

    pub fn campaign_member(id: impl std::fmt::Display, user: impl std::fmt::Display) -> String {
        format!("{CAMPAIGNS}/{id}/members/{user}")
    }

    pub fn campaign_member_code(
        id: impl std::fmt::Display,
        user: impl std::fmt::Display,
    ) -> String {
        format!("{CAMPAIGNS}/{id}/members/{user}/code")
    }

    pub fn player_campaign(id: impl std::fmt::Display) -> String {
        format!("{PLAYER_CAMPAIGNS}/{id}")
    }

    pub fn player_campaign_leave(id: impl std::fmt::Display) -> String {
        format!("{PLAYER_CAMPAIGNS}/{id}/leave")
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

/// Corps de `POST /api/join/lookup` (le joueur vérifie le code reçu du MJ) et
/// de `POST /api/join` (il demande à rejoindre la campagne).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinLookupRequest {
    pub code: String,
}

/// Ce qu'un joueur a le droit de voir d'une campagne avant de l'avoir rejointe.
///
/// Type volontairement distinct de `jdr_core::Campaign` : ajouter un champ à la
/// campagne ne l'expose pas aux joueurs par accident. La description n'y figure
/// pas : elle peut contenir des notes de préparation du MJ ; seule la
/// présentation destinée aux joueurs est montrée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CampaignPublicSummary {
    pub name: String,
    pub universe: String,
    pub status: CampaignStatus,
    pub public_description: String,
    pub gm_name: String,
    pub join_policy: JoinPolicy,
    /// Où en est le joueur de ce navigateur avec cette campagne, s'il l'a déjà
    /// demandée.
    pub membership: Option<MembershipStatus>,
}

/// Une campagne vue depuis l'espace d'un joueur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerCampaignView {
    pub id: CampaignId,
    pub name: String,
    pub universe: String,
    pub status: CampaignStatus,
    pub public_description: String,
    pub gm_name: String,
    pub membership: MembershipStatus,
    /// Les autres joueurs acceptés, si le joueur est accepté et que le MJ
    /// permet de les voir ; `None` sinon.
    pub party: Option<Vec<String>>,
}

/// Une campagne dans la liste du MJ, avec le nombre de ses joueurs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GmCampaignSummary {
    #[serde(flatten)]
    pub campaign: Campaign,
    pub players: PlayerCounts,
}

/// Corps de `PUT /api/campaigns/{id}/members/{user}` : décision du MJ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberDecision {
    pub status: MembershipStatus,
}

/// Code de reconnexion à usage unique, qui permet à un joueur de retrouver son
/// identité sur un autre appareil.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginCode {
    /// Code à saisir, sous sa forme affichée (`ABCD-EFGH`).
    pub code: String,
    pub expires_at: DateTime<Utc>,
}

/// Corps de `POST /api/auth/player/reconnect`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconnectRequest {
    pub code: String,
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
