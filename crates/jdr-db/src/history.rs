//! Historique des modifications importantes.

use chrono::{DateTime, Utc};
use jdr_core::{CampaignId, ChangeAction, ChangeEntry, LogEntryId, User};
use sqlx::AnyConnection;

use crate::convert::{corrupt, now, parse_id, parse_timestamp};
use crate::sql;
use crate::{Database, DbError, DbResult};

/// Longueur maximale (en caractères) du sujet et du détail d'une entrée.
pub const CHANGE_TEXT_MAX_CHARS: usize = 300;

/// Changement à inscrire dans l'historique.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewChange<'a> {
    /// Campagne concernée ; `None` pour un événement du serveur.
    pub campaign: Option<CampaignId>,
    /// Auteur ; `None` pour une action du serveur lui-même.
    pub actor: Option<&'a User>,
    pub action: ChangeAction,
    pub subject: &'a str,
    pub detail: &'a str,
}

impl<'a> NewChange<'a> {
    /// Changement apporté à une campagne.
    pub fn in_campaign(
        campaign: CampaignId,
        actor: &'a User,
        action: ChangeAction,
        subject: &'a str,
    ) -> Self {
        Self {
            campaign: Some(campaign),
            actor: Some(actor),
            action,
            subject,
            detail: "",
        }
    }

    /// Événement du serveur (sauvegardes, suppression d'une campagne).
    pub fn on_server(actor: Option<&'a User>, action: ChangeAction, subject: &'a str) -> Self {
        Self {
            campaign: None,
            actor,
            action,
            subject,
            detail: "",
        }
    }

    pub fn with_detail(self, detail: &'a str) -> Self {
        Self { detail, ..self }
    }
}

/// Coupe un texte trop long (à la limite d'un caractère, jamais au milieu).
fn clipped(text: &str) -> &str {
    match text.char_indices().nth(CHANGE_TEXT_MAX_CHARS) {
        Some((end, _)) => &text[..end],
        None => text,
    }
}

#[derive(sqlx::FromRow)]
struct ChangeRow {
    id: String,
    campaign_id: Option<String>,
    actor_name: Option<String>,
    action: String,
    subject: String,
    detail: String,
    created_at: String,
}

impl TryFrom<ChangeRow> for ChangeEntry {
    type Error = DbError;

    fn try_from(row: ChangeRow) -> Result<Self, Self::Error> {
        Ok(ChangeEntry {
            id: parse_id("change_log.id", &row.id)?,
            campaign_id: row
                .campaign_id
                .map(|id| parse_id("change_log.campaign_id", &id))
                .transpose()?,
            actor: row.actor_name,
            action: ChangeAction::from_code(&row.action)
                .ok_or_else(|| corrupt("change_log.action", row.action.clone()))?,
            subject: row.subject,
            detail: row.detail,
            created_at: parse_timestamp("change_log.created_at", &row.created_at)?,
        })
    }
}

/// Inscrit une entrée, à la date donnée (celle du changement, ou celle d'origine
/// pour une campagne importée).
pub(crate) async fn insert_change(
    conn: &mut AnyConnection,
    change: &NewChange<'_>,
    actor_name: Option<&str>,
    at: &str,
) -> DbResult<LogEntryId> {
    let id = LogEntryId::new();
    sql::query(
        "INSERT INTO change_log \
         (id, campaign_id, actor_id, actor_name, action, subject, detail, created_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(change.campaign.map(|id| id.to_string()))
    .bind(change.actor.map(|actor| actor.id.to_string()))
    .bind(actor_name.map(clipped))
    .bind(change.action.as_str())
    .bind(clipped(change.subject))
    .bind(clipped(change.detail))
    .bind(at)
    .execute(&mut *conn)
    .await?;
    Ok(id)
}

macro_rules! change_columns {
    () => {
        "id, campaign_id, actor_name, action, subject, detail, created_at"
    };
}

/// Codes d'action connus de cette version, en liste SQL (`('a', 'b')`), pour la
/// condition `action IN …`. Une base restaurée depuis une version plus récente
/// peut contenir des actions inconnues ici : elles sont laissées de côté plutôt
/// que de rendre tout l'historique illisible.
///
/// Les codes sont des constantes du programme : la liste peut entrer telle
/// quelle dans le texte de la requête.
pub(crate) fn known_actions() -> String {
    let codes: Vec<String> = ChangeAction::ALL
        .iter()
        .map(|action| format!("'{}'", action.as_str().replace('\'', "''")))
        .collect();
    format!("({})", codes.join(", "))
}

impl Database {
    /// Inscrit un changement dans l'historique.
    pub async fn record_change(&self, change: &NewChange<'_>) -> DbResult<LogEntryId> {
        let mut conn = self.pool.acquire().await?;
        let actor_name = change.actor.map(|actor| actor.display_name.as_str());
        insert_change(&mut conn, change, actor_name, &now()).await
    }

    /// Historique d'une campagne, du plus récent au plus ancien, par pages :
    /// `before` est le dernier identifiant de la page précédente.
    pub async fn campaign_history(
        &self,
        campaign: CampaignId,
        before: Option<LogEntryId>,
        limit: u32,
    ) -> DbResult<Vec<ChangeEntry>> {
        let rows: Vec<ChangeRow> = sql::query_as(&format!(
            concat!(
                "SELECT ",
                change_columns!(),
                " FROM change_log WHERE campaign_id = ?1 AND (?2 IS NULL OR id < ?2) \
                 AND action IN {} ORDER BY id DESC LIMIT ?3"
            ),
            known_actions()
        ))
        .bind(campaign.to_string())
        .bind(before.map(|id| id.to_string()))
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(ChangeEntry::try_from).collect()
    }

    /// Événements du serveur (sauvegardes, suppressions de campagnes), du plus
    /// récent au plus ancien, par pages.
    pub async fn server_history(
        &self,
        before: Option<LogEntryId>,
        limit: u32,
    ) -> DbResult<Vec<ChangeEntry>> {
        let rows: Vec<ChangeRow> = sql::query_as(&format!(
            concat!(
                "SELECT ",
                change_columns!(),
                " FROM change_log WHERE campaign_id IS NULL AND (?1 IS NULL OR id < ?1) \
                 AND action IN {} ORDER BY id DESC LIMIT ?2"
            ),
            known_actions()
        ))
        .bind(before.map(|id| id.to_string()))
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(ChangeEntry::try_from).collect()
    }

    /// Date du changement le plus récent inscrit dans l'historique (toutes
    /// campagnes confondues), sans compter ce qui ne change pas les données :
    /// création ou suppression de sauvegardes, ouverture ou fermeture du partage
    /// sur le réseau.
    pub async fn last_change_at(&self) -> DbResult<Option<DateTime<Utc>>> {
        let latest: Option<String> = sql::query_scalar(
            "SELECT max(created_at) FROM change_log \
             WHERE action NOT IN \
             ('backup_created', 'backup_deleted', 'network_opened', 'network_closed')",
        )
        .fetch_one(&self.pool)
        .await?;
        latest
            .map(|value| parse_timestamp("change_log.created_at", &value))
            .transpose()
    }

    /// Vrai si le serveur contient au moins une campagne.
    pub async fn has_campaigns(&self) -> DbResult<bool> {
        let found: Option<i64> = sql::query_scalar("SELECT 1 FROM campaigns LIMIT 1")
            .fetch_optional(&self.pool)
            .await?;
        Ok(found.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_texts_are_clipped_on_a_character_boundary() {
        let long = "é".repeat(CHANGE_TEXT_MAX_CHARS + 10);
        assert_eq!(clipped(&long).chars().count(), CHANGE_TEXT_MAX_CHARS);
        assert_eq!(clipped("court"), "court");
    }
}
