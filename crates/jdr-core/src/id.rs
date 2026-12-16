//! Identifiants typés.
//!
//! Chaque entité possède son propre type d'identifiant afin que le compilateur
//! refuse, par exemple, de passer l'identifiant d'un personnage là où une
//! campagne est attendue. Tous reposent sur des UUID v7 (ordonnés dans le temps),
//! générés côté serveur.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Déclare un identifiant typé reposant sur un UUID.
macro_rules! typed_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(Uuid);

        impl $name {
            /// Génère un nouvel identifiant (UUID v7).
            #[cfg(feature = "generate")]
            #[allow(clippy::new_without_default)]
            pub fn new() -> Self {
                Self(Uuid::now_v7())
            }

            pub const fn from_uuid(uuid: Uuid) -> Self {
                Self(uuid)
            }

            pub const fn as_uuid(&self) -> Uuid {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.as_hyphenated().fmt(f)
            }
        }

        impl FromStr for $name {
            type Err = uuid::Error;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Uuid::parse_str(s).map(Self)
            }
        }
    };
}

typed_id!(
    /// Identifiant d'une campagne.
    CampaignId
);

typed_id!(
    /// Identifiant d'une personne connue du serveur (MJ ou joueur).
    UserId
);

typed_id!(
    /// Identifiant d'une séance de jeu.
    GameSessionId
);

typed_id!(
    /// Identifiant d'un personnage.
    CharacterId
);

typed_id!(
    /// Identifiant d'un fichier importé (illustration, portrait…).
    AssetId
);

typed_id!(
    /// Identifiant d'une sauvegarde de campagne.
    BackupId
);

typed_id!(
    /// Identifiant d'une entrée de l'historique des modifications.
    LogEntryId
);

typed_id!(
    /// Identifiant d'un lancer de dés.
    DiceRollId
);

typed_id!(
    /// Identifiant d'une échelle de rangs.
    RankScaleId
);

typed_id!(
    /// Identifiant d'un rang d'une échelle.
    RankId
);

typed_id!(
    /// Identifiant d'une statistique de campagne.
    StatId
);

typed_id!(
    /// Identifiant d'une compétence ou capacité du catalogue d'une campagne.
    AbilityId
);

typed_id!(
    /// Identifiant d'un objet du catalogue d'une campagne.
    ItemId
);

typed_id!(
    /// Identifiant d'une rareté de la campagne.
    RarityId
);

typed_id!(
    /// Identifiant d'une qualité d'exemplaire (maudit, béni…).
    QualityId
);

typed_id!(
    /// Identifiant d'un emplacement d'équipement.
    EquipmentSlotId
);

typed_id!(
    /// Identifiant d'une monnaie de la campagne.
    CurrencyId
);

typed_id!(
    /// Identifiant d'un lot sur l'étal d'un marchand.
    StockId
);

typed_id!(
    /// Identifiant d'une entrée de l'inventaire d'un personnage.
    InventoryEntryId
);

typed_id!(
    /// Identifiant d'une entrée de journal.
    JournalEntryId
);

typed_id!(
    /// Identifiant d'un type de lieu (royaume, cité volante…).
    LocationTypeId
);

typed_id!(
    /// Identifiant d'un lieu de l'univers.
    LocationId
);

typed_id!(
    /// Identifiant d'une carte.
    MapId
);

typed_id!(
    /// Identifiant d'un calque de carte.
    MapLayerId
);

typed_id!(
    /// Identifiant d'un élément de carte.
    MapElementId
);

typed_id!(
    /// Identifiant d'une faction.
    FactionId
);

typed_id!(
    /// Identifiant d'un lien entre deux personnages.
    BondId
);

typed_id!(
    /// Identifiant d'un événement du monde.
    WorldEventId
);

typed_id!(
    /// Identifiant d'une école de magie.
    SchoolId
);

typed_id!(
    /// Identifiant d'un sort.
    SpellId
);

typed_id!(
    /// Identifiant d'un état personnalisé (empoisonné, béni…).
    StateId
);

typed_id!(
    /// Identifiant d'une notification envoyée par le MJ.
    NotificationId
);

typed_id!(
    /// Identifiant d'une musique d'ambiance apportée par le MJ.
    MusicId
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_text_and_json() {
        let id: CampaignId = "018f4e2a-7b3c-7d10-9a55-1c2d3e4f5a6b".parse().unwrap();
        assert_eq!(id.to_string(), "018f4e2a-7b3c-7d10-9a55-1c2d3e4f5a6b");

        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(json, "\"018f4e2a-7b3c-7d10-9a55-1c2d3e4f5a6b\"");
        assert_eq!(serde_json::from_str::<CampaignId>(&json).unwrap(), id);
    }

    #[test]
    fn rejects_malformed_identifiers() {
        assert!("pas-un-uuid".parse::<CampaignId>().is_err());
    }

    #[cfg(feature = "generate")]
    #[test]
    fn generated_identifiers_are_unique_and_time_ordered() {
        let first = CampaignId::new();
        let second = CampaignId::new();
        assert_ne!(first, second);
        assert!(first < second, "les UUID v7 doivent être croissants");
    }
}
