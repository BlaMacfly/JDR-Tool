//! Protocole entre le serveur et les interfaces (web, bureau, Android).
//!
//! Tout ce qui transite par l'API HTTP — et, à partir de la phase 7, par
//! WebSocket — est décrit ici, de sorte qu'un changement de protocole casse la
//! compilation des deux côtés au lieu de casser à l'exécution.

use jdr_core::{CampaignStatus, FieldError};
use serde::{Deserialize, Serialize};

/// Chemins de l'API, relatifs à la racine du serveur.
pub mod routes {
    pub const HEALTH: &str = "/api/health";
    pub const CAMPAIGNS: &str = "/api/campaigns";
    pub const JOIN_LOOKUP: &str = "/api/join/lookup";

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
    /// L'opération n'est pas permise.
    Forbidden,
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
