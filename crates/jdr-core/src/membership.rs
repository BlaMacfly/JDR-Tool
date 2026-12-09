//! Appartenance des joueurs aux campagnes : demandes, décisions du MJ, règles
//! d'accès.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::sheet::SheetFields;
use crate::user::User;

/// Où en est la relation entre un joueur et une campagne.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MembershipStatus {
    /// Le joueur a demandé à rejoindre ; le MJ n'a pas encore répondu.
    Pending,
    /// Le joueur fait partie de la campagne.
    Approved,
    /// Le MJ a refusé la demande ; le joueur peut en refaire une.
    Refused,
    /// Le MJ a exclu le joueur : toute nouvelle demande est rejetée.
    Banned,
}

impl MembershipStatus {
    pub const ALL: [Self; 4] = [Self::Pending, Self::Approved, Self::Refused, Self::Banned];

    /// Valeur technique stable, utilisée en base de données et dans l'API.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Refused => "refused",
            Self::Banned => "banned",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.as_str() == code)
    }

    /// Libellé affiché à l'utilisateur.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pending => "En attente",
            Self::Approved => "Accepté",
            Self::Refused => "Refusé",
            Self::Banned => "Exclu",
        }
    }

    /// Décisions que le MJ peut prendre à partir de cet état.
    ///
    /// Retirer un joueur de la campagne (sans l'exclure) n'est pas un état : son
    /// appartenance est simplement supprimée, et il peut redemander à entrer.
    pub const fn can_become(self, target: Self) -> bool {
        matches!(
            (self, target),
            (Self::Pending | Self::Refused | Self::Banned, Self::Approved)
                | (Self::Pending, Self::Refused)
                | (Self::Pending | Self::Approved | Self::Refused, Self::Banned)
        )
    }
}

/// Qui peut entrer dans une campagne avec son code d'accès.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JoinPolicy {
    /// Chaque demande attend l'accord du MJ.
    #[default]
    Approval,
    /// Le code suffit : le joueur entre directement.
    Open,
    /// Aucune nouvelle demande n'est acceptée.
    Closed,
}

impl JoinPolicy {
    pub const ALL: [Self; 3] = [Self::Approval, Self::Open, Self::Closed];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Approval => "approval",
            Self::Open => "open",
            Self::Closed => "closed",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|policy| policy.as_str() == code)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Approval => "Sur approbation du MJ",
            Self::Open => "Ouverte : le code suffit",
            Self::Closed => "Fermée aux nouveaux joueurs",
        }
    }

    /// État d'une nouvelle demande, ou `None` si elle doit être rejetée.
    pub const fn new_request_status(self) -> Option<MembershipStatus> {
        match self {
            Self::Approval => Some(MembershipStatus::Pending),
            Self::Open => Some(MembershipStatus::Approved),
            Self::Closed => None,
        }
    }
}

/// Règles d'accès et permissions des joueurs d'une campagne, réglées par le MJ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CampaignAccess {
    pub join_policy: JoinPolicy,
    /// Les joueurs acceptés voient la liste des autres joueurs de la campagne
    /// et de leurs personnages.
    pub players_see_party: bool,
    /// Un joueur accepté sans personnage peut choisir lui-même parmi ceux que
    /// le MJ n'a confiés à personne.
    #[serde(default)]
    pub players_choose_characters: bool,
    /// Un joueur peut modifier son personnage : les champs de
    /// `player_fields`, jamais les notes du MJ ni les statistiques.
    #[serde(default)]
    pub players_edit_characters: bool,
    /// Champs de la fiche ouverts aux joueurs quand ils peuvent modifier leur
    /// personnage. Par défaut, la présentation (nom, concept, présentation,
    /// portrait), seule modifiable avant ce choix.
    #[serde(default = "SheetFields::presentation")]
    pub player_fields: SheetFields,
}

impl CampaignAccess {
    /// Champs qu'un joueur peut effectivement modifier.
    pub fn editable_fields(&self) -> SheetFields {
        if self.players_edit_characters {
            self.player_fields
        } else {
            SheetFields::empty()
        }
    }
}

impl Default for CampaignAccess {
    fn default() -> Self {
        Self {
            join_policy: JoinPolicy::default(),
            players_see_party: true,
            players_choose_characters: false,
            players_edit_characters: false,
            player_fields: SheetFields::presentation(),
        }
    }
}

/// Un joueur d'une campagne, vu par le MJ.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub user: User,
    pub status: MembershipStatus,
    /// Date de la (dernière) demande.
    pub requested_at: DateTime<Utc>,
    /// Date de la dernière décision du MJ.
    pub decided_at: Option<DateTime<Utc>>,
    /// Dernière visite du joueur dans la campagne.
    pub last_seen_at: Option<DateTime<Utc>>,
}

/// Nombre de joueurs d'une campagne, par état utile au MJ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PlayerCounts {
    /// Demandes en attente d'une décision.
    pub pending: u32,
    /// Joueurs acceptés.
    pub approved: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_stable() {
        for status in MembershipStatus::ALL {
            assert_eq!(MembershipStatus::from_code(status.as_str()), Some(status));
            assert_eq!(
                serde_json::to_string(&status).unwrap(),
                format!("\"{}\"", status.as_str())
            );
        }
        for policy in JoinPolicy::ALL {
            assert_eq!(JoinPolicy::from_code(policy.as_str()), Some(policy));
            assert_eq!(
                serde_json::to_string(&policy).unwrap(),
                format!("\"{}\"", policy.as_str())
            );
        }
        assert_eq!(MembershipStatus::from_code("gm"), None);
        assert_eq!(JoinPolicy::from_code(""), None);
    }

    #[test]
    fn game_master_decisions() {
        use MembershipStatus::*;
        // Accepter une demande, revenir sur un refus ou lever une exclusion.
        assert!(Pending.can_become(Approved));
        assert!(Refused.can_become(Approved));
        assert!(Banned.can_become(Approved));
        // Refuser n'a de sens que pour une demande en attente.
        assert!(Pending.can_become(Refused));
        assert!(!Approved.can_become(Refused));
        assert!(!Banned.can_become(Refused));
        // Exclure est toujours possible, sauf deux fois.
        assert!(Pending.can_become(Banned));
        assert!(Approved.can_become(Banned));
        assert!(!Banned.can_become(Banned));
        // Rien ne ramène à « en attente » : c'est le joueur qui redemande. Et
        // une décision qui ne change rien n'en est pas une.
        for status in MembershipStatus::ALL {
            assert!(!status.can_become(Pending));
            assert!(!status.can_become(status));
        }
    }

    #[test]
    fn join_policy_decides_new_requests() {
        assert_eq!(
            JoinPolicy::Approval.new_request_status(),
            Some(MembershipStatus::Pending)
        );
        assert_eq!(
            JoinPolicy::Open.new_request_status(),
            Some(MembershipStatus::Approved)
        );
        assert_eq!(JoinPolicy::Closed.new_request_status(), None);
    }

    #[test]
    fn default_access_requires_approval_and_shows_the_party() {
        let access = CampaignAccess::default();
        assert_eq!(access.join_policy, JoinPolicy::Approval);
        assert!(access.players_see_party);
        // Les personnages restent entre les mains du MJ tant qu'il n'en décide
        // pas autrement.
        assert!(!access.players_choose_characters);
        assert!(!access.players_edit_characters);
    }
}
