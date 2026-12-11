//! Notifications envoyées par le MJ.

use jdr_core::notification::NOTIFICATIONS_KEPT;
use jdr_core::{CampaignId, Notification, NotificationId, User, UserId};

use crate::convert::{now, parse_id, parse_timestamp};
use crate::sql;
use crate::{Database, DbError, DbResult};

#[derive(sqlx::FromRow)]
struct NotificationRow {
    id: String,
    campaign_id: String,
    recipient_id: Option<String>,
    recipient_name: Option<String>,
    text: String,
    created_at: String,
}

impl TryFrom<NotificationRow> for Notification {
    type Error = DbError;

    fn try_from(row: NotificationRow) -> Result<Self, Self::Error> {
        Ok(Notification {
            id: parse_id("notifications.id", &row.id)?,
            campaign_id: parse_id("notifications.campaign_id", &row.campaign_id)?,
            recipient: row
                .recipient_id
                .as_deref()
                .map(|id| parse_id("notifications.recipient_id", id))
                .transpose()?,
            recipient_name: row.recipient_name,
            text: row.text,
            created_at: parse_timestamp("notifications.created_at", &row.created_at)?,
        })
    }
}

macro_rules! columns {
    () => {
        "id, campaign_id, recipient_id, recipient_name, text, created_at"
    };
}

impl Database {
    /// Enregistre une notification (texte déjà validé ; `recipient` : un
    /// joueur de la campagne). Au-delà de [`NOTIFICATIONS_KEPT`], les plus
    /// anciennes s'effacent.
    pub async fn add_notification(
        &self,
        campaign: CampaignId,
        recipient: Option<&User>,
        text: &str,
    ) -> DbResult<Notification> {
        let id = NotificationId::new();
        let mut tx = self.pool.begin().await?;
        sql::query(
            "INSERT INTO notifications (id, campaign_id, recipient_id, recipient_name, text, \
             created_at) VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(id.to_string())
        .bind(campaign.to_string())
        .bind(recipient.map(|user| user.id.to_string()))
        .bind(recipient.map(|user| user.display_name.as_str()))
        .bind(text)
        .bind(now())
        .execute(&mut *tx)
        .await?;
        sql::query(
            "DELETE FROM notifications WHERE campaign_id = ?1 AND id NOT IN \
             (SELECT id FROM notifications WHERE campaign_id = ?1 ORDER BY id DESC LIMIT ?2)",
        )
        .bind(campaign.to_string())
        .bind(i64::from(NOTIFICATIONS_KEPT))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        let row: NotificationRow = sql::query_as(concat!(
            "SELECT ",
            columns!(),
            " FROM notifications WHERE id = ?"
        ))
        .bind(id.to_string())
        .fetch_one(&self.pool)
        .await?;
        row.try_into()
    }

    /// Notifications d'une campagne, des plus récentes aux plus anciennes :
    /// toutes pour le MJ (`reader` vide), celles adressées à la table ou à
    /// lui pour un joueur.
    pub async fn notifications(
        &self,
        campaign: CampaignId,
        reader: Option<UserId>,
        limit: u32,
    ) -> DbResult<Vec<Notification>> {
        let rows: Vec<NotificationRow> = sql::query_as(concat!(
            "SELECT ",
            columns!(),
            " FROM notifications WHERE campaign_id = ?1 \
             AND (?2 IS NULL OR recipient_id IS NULL OR recipient_id = ?2) \
             ORDER BY id DESC LIMIT ?3"
        ))
        .bind(campaign.to_string())
        .bind(reader.map(|id| id.to_string()))
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(Notification::try_from).collect()
    }
}
