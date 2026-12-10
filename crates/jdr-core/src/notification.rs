//! Notifications : un message court que le MJ envoie à toute la table ou à un
//! joueur (« Vous entendez des pas dans le couloir »). Elles s'affichent tout
//! de suite chez les joueurs connectés et restent lisibles ensuite.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::id::{CampaignId, NotificationId, UserId};
use crate::validation::{Collector, ValidationErrors, collapse_spaces};

pub const NOTIFICATION_MAX_CHARS: usize = 280;
/// Notifications gardées par campagne : les plus anciennes s'effacent.
pub const NOTIFICATIONS_KEPT: u32 = 200;

/// Notification telle qu'elle est enregistrée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notification {
    pub id: NotificationId,
    pub campaign_id: CampaignId,
    /// Joueur destinataire ; `None` : toute la table.
    pub recipient: Option<UserId>,
    /// Son nom au moment de l'envoi.
    pub recipient_name: Option<String>,
    pub text: String,
    pub created_at: DateTime<Utc>,
}

/// Notification que le MJ veut envoyer.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NotificationDraft {
    pub text: String,
    /// Un seul joueur ; absent : toute la table.
    #[serde(default)]
    pub recipient: Option<UserId>,
}

impl NotificationDraft {
    /// Nettoie la saisie et la valide : un texte non vide, sur une ligne.
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let text = collapse_spaces(&self.text);
        let mut errors = Collector::default();
        if text.is_empty() {
            errors.push("text", "Écrivez le message à envoyer.");
        }
        errors.max_chars("text", &text, NOTIFICATION_MAX_CHARS);
        errors.no_control("text", &text);
        errors.finish()?;
        Ok(Self {
            text,
            recipient: self.recipient,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notification_is_one_short_line() {
        let draft = NotificationDraft {
            text: "  Vous entendez
 des   pas. "
                .into(),
            recipient: None,
        }
        .normalized()
        .unwrap();
        assert_eq!(draft.text, "Vous entendez des pas.");
        let empty = NotificationDraft::default().normalized().unwrap_err();
        assert!(empty.message_for("text").is_some());
        let long = NotificationDraft {
            text: "x".repeat(NOTIFICATION_MAX_CHARS + 1),
            recipient: None,
        }
        .normalized()
        .unwrap_err();
        assert!(long.message_for("text").is_some());
    }
}
