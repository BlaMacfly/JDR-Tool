//! Historique des modifications importantes.
//!
//! Chaque entrée dit qui a fait quoi, quand, et sur quoi : `subject` est le
//! nom de ce qui a changé (campagne, joueur, personnage, séance, sauvegarde) au
//! moment du changement, `detail` une précision facultative (nouvel état,
//! joueur ou campagne concernés). Les phrases sont composées à l'affichage, à
//! partir du code de l'action : l'historique ne dépend pas de la langue.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{CampaignId, LogEntryId};

/// Nombre maximal d'entrées renvoyées par page d'historique.
pub const HISTORY_PAGE_MAX: u32 = 200;

macro_rules! actions {
    ($($variant:ident => $code:literal, $label:literal;)*) => {
        /// Ce qui s'est passé.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum ChangeAction {
            $($variant,)*
        }

        impl ChangeAction {
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];

            /// Code stocké en base (identique à la forme JSON).
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $code,)*
                }
            }

            pub fn from_code(code: &str) -> Option<Self> {
                match code {
                    $($code => Some(Self::$variant),)*
                    _ => None,
                }
            }

            /// Ce qui est arrivé au sujet de l'entrée, en quelques mots.
            pub const fn label(self) -> &'static str {
                match self {
                    $(Self::$variant => $label,)*
                }
            }
        }
    };
}

actions! {
    CampaignCreated => "campaign_created", "campagne créée";
    CampaignUpdated => "campaign_updated", "informations modifiées";
    CampaignStatusChanged => "campaign_status_changed", "état de la campagne changé";
    CampaignAccessChanged => "campaign_access_changed", "règles d'accès modifiées";
    DiceRulesChanged => "dice_rules_changed", "règles de lancer modifiées";
    RankScaleCreated => "rank_scale_created", "échelle de rangs créée";
    RankScaleUpdated => "rank_scale_updated", "échelle de rangs modifiée";
    RankScaleDeleted => "rank_scale_deleted", "échelle de rangs supprimée";
    StatsChanged => "stats_changed", "statistiques de la campagne modifiées";
    AbilityCreated => "ability_created", "compétence ou capacité créée";
    AbilityUpdated => "ability_updated", "compétence ou capacité modifiée";
    AbilityDeleted => "ability_deleted", "compétence ou capacité supprimée";
    SchoolCreated => "school_created", "école de magie créée";
    SchoolUpdated => "school_updated", "école de magie modifiée";
    SchoolDeleted => "school_deleted", "école de magie supprimée";
    SchoolsSeeded => "schools_seeded", "écoles de magie de départ ajoutées";
    SpellCreated => "spell_created", "sort créé";
    SpellUpdated => "spell_updated", "sort modifié";
    SpellDeleted => "spell_deleted", "sort supprimé";
    StateCreated => "state_created", "état créé";
    StateUpdated => "state_updated", "état modifié";
    StateDeleted => "state_deleted", "état supprimé";
    StatesSeeded => "states_seeded", "états de départ ajoutés";
    ItemCreated => "item_created", "objet créé";
    ItemUpdated => "item_updated", "objet modifié";
    ItemDeleted => "item_deleted", "objet supprimé";
    ItemGiven => "item_given", "objet donné à";
    EquipmentSlotsChanged => "equipment_slots_changed", "emplacements d'équipement modifiés";
    RaritiesChanged => "rarities_changed", "raretés des objets modifiées";
    QualitiesChanged => "qualities_changed", "qualités des objets modifiées";
    CurrenciesChanged => "currencies_changed", "monnaies modifiées";
    PurseChanged => "purse_changed", "bourse modifiée";
    CoinsGiven => "coins_given", "argent reçu";
    StallChanged => "stall_changed", "étal modifié";
    StallRemoved => "stall_removed", "étal retiré";
    StallRestocked => "stall_restocked", "étal réassorti";
    ItemBought => "item_bought", "vend à";
    ItemSold => "item_sold", "achète à";
    ItemReserved => "item_reserved", "réserve à";
    ReservationReleased => "reservation_released", "annule la réservation de";
    JournalPublished => "journal_published", "publié dans le journal de";
    JournalPublicationUpdated => "journal_publication_updated", "publication du journal modifiée";
    JournalEntryRemoved => "journal_entry_removed", "retiré du journal de";
    LocationTypesChanged => "location_types_changed", "types de lieux modifiés";
    LocationCreated => "location_created", "lieu créé";
    LocationUpdated => "location_updated", "lieu modifié";
    LocationMoved => "location_moved", "lieu déplacé";
    LocationDeleted => "location_deleted", "lieu supprimé";
    MapCreated => "map_created", "carte créée";
    MapUpdated => "map_updated", "carte modifiée";
    MapBackgroundChanged => "map_background_changed", "fond de carte changé";
    MapLayersChanged => "map_layers_changed", "calques modifiés";
    MapDeleted => "map_deleted", "carte supprimée";
    AccessCodeRenewed => "access_code_renewed", "code d'accès renouvelé";
    IllustrationChanged => "illustration_changed", "illustration changée";
    IllustrationRemoved => "illustration_removed", "illustration retirée";
    CampaignExported => "campaign_exported", "campagne exportée";
    CampaignImported => "campaign_imported", "campagne importée";
    CampaignDeleted => "campaign_deleted", "campagne supprimée";
    MemberRequested => "member_requested", "demande à rejoindre la campagne";
    MemberJoined => "member_joined", "entre dans la campagne";
    MemberApproved => "member_approved", "demande acceptée";
    MemberRefused => "member_refused", "demande refusée";
    MemberBanned => "member_banned", "exclusion";
    MemberRemoved => "member_removed", "retrait de la campagne";
    MemberLeft => "member_left", "quitte la campagne";
    MemberUnbanned => "member_unbanned", "exclusion levée";
    LoginCodeIssued => "login_code_issued", "code de reconnexion remis";
    CharacterCreated => "character_created", "personnage créé";
    CharacterUpdated => "character_updated", "fiche modifiée";
    CharacterStatsChanged => "character_stats_changed", "statistiques modifiées";
    CharacterAbilitiesChanged => "character_abilities_changed", "compétences et capacités modifiées";
    CharacterInventoryChanged => "character_inventory_changed", "inventaire modifié";
    CharacterMagicChanged => "character_magic_changed", "magie modifiée";
    CharacterStatesChanged => "character_states_changed", "états modifiés";
    CharacterAssigned => "character_assigned", "confié à";
    CharacterUnassigned => "character_unassigned", "redevenu libre";
    CharacterClaimed => "character_claimed", "choisi par";
    CharacterReleased => "character_released", "rendu par";
    CharacterPortraitChanged => "character_portrait_changed", "portrait changé";
    CharacterPortraitRemoved => "character_portrait_removed", "portrait retiré";
    CharacterTransferredOut => "character_transferred_out", "transféré vers";
    CharacterTransferredIn => "character_transferred_in", "reçu de";
    CharacterDeleted => "character_deleted", "personnage supprimé";
    CharacterRoleChanged => "character_role_changed", "rôle dans le monde modifié";
    TemplateCopied => "template_copied", "créé à partir du modèle";
    FactionCreated => "faction_created", "faction créée";
    FactionUpdated => "faction_updated", "faction modifiée";
    FactionEmblemChanged => "faction_emblem_changed", "emblème changé";
    FactionDeleted => "faction_deleted", "faction supprimée";
    FactionRelationChanged => "faction_relation_changed", "relation entre factions modifiée";
    BondCreated => "bond_created", "lien entre personnages créé";
    BondUpdated => "bond_updated", "lien entre personnages modifié";
    BondDeleted => "bond_deleted", "lien entre personnages supprimé";
    EventCreated => "event_created", "événement du monde créé";
    EventUpdated => "event_updated", "événement du monde modifié";
    EventApplied => "event_applied", "événement appliqué";
    EventRejected => "event_rejected", "événement rejeté";
    EventCancelled => "event_cancelled", "événement annulé";
    EventNarrated => "event_narrated", "événement gardé pour le récit";
    EventDeleted => "event_deleted", "événement du monde supprimé";
    SimulationChanged => "simulation_changed", "réglages de la simulation modifiés";
    SimulationTurn => "simulation_turn", "tour de simulation joué";
    SessionPlanned => "session_planned", "séance prévue";
    SessionUpdated => "session_updated", "séance modifiée";
    SessionOpened => "session_opened", "séance commencée";
    SessionPaused => "session_paused", "séance mise en pause";
    SessionResumed => "session_resumed", "séance reprise";
    SessionClosed => "session_closed", "séance terminée";
    SessionDeleted => "session_deleted", "séance supprimée";
    BackupCreated => "backup_created", "sauvegarde créée";
    BackupRestored => "backup_restored", "sauvegarde restaurée";
    BackupDeleted => "backup_deleted", "sauvegarde supprimée";
    NetworkOpened => "network_opened", "partage sur le réseau ouvert";
    NetworkClosed => "network_closed", "partage sur le réseau fermé";
    RemoteOpened => "remote_opened", "connexion à distance ouverte";
    RemoteClosed => "remote_closed", "connexion à distance fermée";
    PacksChanged => "packs_changed", "packs de ressources de la campagne modifiés";
    ContentPackInstalled => "content_pack_installed", "pack de contenu ajouté à la bibliothèque";
    ContentPackRemoved => "content_pack_removed", "pack de contenu retiré de la bibliothèque";
    ContentPackApplied => "content_pack_applied", "pack de contenu ajouté à la campagne";
    MusicAdded => "music_added", "musique d'ambiance ajoutée";
    MusicRemoved => "music_removed", "musique d'ambiance retirée";
}

/// Une entrée de l'historique.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeEntry {
    pub id: LogEntryId,
    /// Campagne concernée ; `None` pour les événements du serveur
    /// (sauvegardes, suppressions et imports de campagnes).
    pub campaign_id: Option<CampaignId>,
    /// Nom de l'auteur au moment du changement ; `None` pour une action du
    /// serveur lui-même (sauvegarde automatique).
    pub actor: Option<String>,
    pub action: ChangeAction,
    pub subject: String,
    pub detail: String,
    pub created_at: DateTime<Utc>,
}

impl ChangeEntry {
    /// Description de l'événement, sans son auteur : « Elara — confié à
    /// Alice », « Séance 3 — séance commencée ».
    pub fn description(&self) -> String {
        let mut text = String::new();
        if !self.subject.is_empty() {
            text.push_str(&self.subject);
            text.push_str(" — ");
        }
        text.push_str(self.action.label());
        if !self.detail.is_empty() {
            // Les libellés qui appellent un complément (« confié à ») le
            // reçoivent directement ; les autres le prennent après deux-points.
            let joined = self.action.label().ends_with(" à")
                || self.action.label().ends_with(" par")
                || self.action.label().ends_with(" vers")
                || self.action.label().ends_with(" de");
            text.push_str(if joined { " " } else { " : " });
            text.push_str(&self.detail);
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_unique_and_round_trip() {
        let mut seen = std::collections::HashSet::new();
        for &action in ChangeAction::ALL {
            assert!(
                seen.insert(action.as_str()),
                "code en double : {}",
                action.as_str()
            );
            assert_eq!(ChangeAction::from_code(action.as_str()), Some(action));
            assert_eq!(
                serde_json::to_string(&action).unwrap(),
                format!("\"{}\"", action.as_str())
            );
        }
        assert_eq!(ChangeAction::from_code("inconnu"), None);
    }

    fn entry(action: ChangeAction, subject: &str, detail: &str) -> ChangeEntry {
        ChangeEntry {
            id: "01a25a00-3422-7156-95e5-3239c0f21f17".parse().unwrap(),
            campaign_id: None,
            actor: None,
            action,
            subject: subject.into(),
            detail: detail.into(),
            created_at: DateTime::UNIX_EPOCH,
        }
    }

    #[test]
    fn descriptions_read_naturally() {
        assert_eq!(
            entry(ChangeAction::CharacterAssigned, "Elara", "Alice").description(),
            "Elara — confié à Alice"
        );
        assert_eq!(
            entry(
                ChangeAction::CampaignStatusChanged,
                "La Marche grise",
                "En cours"
            )
            .description(),
            "La Marche grise — état de la campagne changé : En cours"
        );
        assert_eq!(
            entry(ChangeAction::MemberApproved, "Alice", "").description(),
            "Alice — demande acceptée"
        );
        assert_eq!(
            entry(ChangeAction::AccessCodeRenewed, "", "").description(),
            "code d'accès renouvelé"
        );
    }
}
