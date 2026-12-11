//! Séances de jeu.

use jdr_core::session::default_session_title;
use jdr_core::{CampaignId, GameSession, GameSessionDraft, GameSessionId, GameSessionStatus};

use crate::campaigns::is_unique_violation_on;
use crate::convert::{
    corrupt, format_timestamp, now, parse_id, parse_optional_timestamp, parse_timestamp,
};
use crate::sql;
use crate::{Database, DbError, DbResult};

/// Tentatives d'attribution d'un numéro de séance, si deux séances sont
/// créées au même instant.
const NUMBER_ATTEMPTS: usize = 4;

macro_rules! session_columns {
    () => {
        "id, campaign_id, number, title, status, scheduled_for, opened_at, closed_at, created_at"
    };
}

#[derive(sqlx::FromRow)]
struct SessionRow {
    id: String,
    campaign_id: String,
    number: i64,
    title: String,
    status: String,
    scheduled_for: Option<String>,
    opened_at: Option<String>,
    closed_at: Option<String>,
    created_at: String,
}

impl TryFrom<SessionRow> for GameSession {
    type Error = DbError;

    fn try_from(row: SessionRow) -> Result<Self, Self::Error> {
        Ok(GameSession {
            id: parse_id("game_sessions.id", &row.id)?,
            campaign_id: parse_id("game_sessions.campaign_id", &row.campaign_id)?,
            number: u32::try_from(row.number)
                .map_err(|_| corrupt("game_sessions.number", row.number.to_string()))?,
            title: row.title,
            status: GameSessionStatus::from_code(&row.status)
                .ok_or_else(|| corrupt("game_sessions.status", row.status.clone()))?,
            scheduled_for: parse_optional_timestamp(
                "game_sessions.scheduled_for",
                row.scheduled_for.as_deref(),
            )?,
            opened_at: parse_optional_timestamp(
                "game_sessions.opened_at",
                row.opened_at.as_deref(),
            )?,
            closed_at: parse_optional_timestamp(
                "game_sessions.closed_at",
                row.closed_at.as_deref(),
            )?,
            created_at: parse_timestamp("game_sessions.created_at", &row.created_at)?,
        })
    }
}

/// Titre enregistré : celui du MJ, ou « Séance n » s'il n'en a pas donné.
fn title_or_default(draft: &GameSessionDraft, number: u32) -> String {
    if draft.title.is_empty() {
        default_session_title(number)
    } else {
        draft.title.clone()
    }
}

impl Database {
    /// Prévoit une séance à partir d'une saisie **déjà validée** (voir
    /// [`GameSessionDraft::normalized`]). Elle reçoit le numéro suivant.
    pub async fn create_session(
        &self,
        campaign: CampaignId,
        draft: &GameSessionDraft,
    ) -> DbResult<GameSession> {
        for _ in 0..NUMBER_ATTEMPTS {
            let last: Option<i64> =
                sql::query_scalar("SELECT MAX(number) FROM game_sessions WHERE campaign_id = ?")
                    .bind(campaign.to_string())
                    .fetch_one(&self.pool)
                    .await?;
            let number = u32::try_from(last.unwrap_or(0) + 1)
                .map_err(|_| corrupt("game_sessions.number", format!("{last:?}")))?;
            let id = GameSessionId::new();
            let result = sql::query(
                "INSERT INTO game_sessions \
                 (id, campaign_id, number, title, status, scheduled_for, created_at) \
                 VALUES (?, ?, ?, ?, 'planned', ?, ?)",
            )
            .bind(id.to_string())
            .bind(campaign.to_string())
            .bind(i64::from(number))
            .bind(title_or_default(draft, number))
            .bind(draft.scheduled_for.map(format_timestamp))
            .bind(now())
            .execute(&self.pool)
            .await;
            match result {
                Ok(_) => return self.session(campaign, id).await,
                Err(error) if is_unique_violation_on(&error, "game_sessions.number") => continue,
                Err(error) => return Err(error.into()),
            }
        }
        Err(DbError::Conflict)
    }

    /// Les séances d'une campagne, dans l'ordre de leurs numéros.
    pub async fn sessions(&self, campaign: CampaignId) -> DbResult<Vec<GameSession>> {
        let rows: Vec<SessionRow> = sql::query_as(concat!(
            "SELECT ",
            session_columns!(),
            " FROM game_sessions WHERE campaign_id = ? ORDER BY number"
        ))
        .bind(campaign.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(GameSession::try_from).collect()
    }

    /// Une séance de la campagne.
    pub async fn session(&self, campaign: CampaignId, id: GameSessionId) -> DbResult<GameSession> {
        let row: Option<SessionRow> = sql::query_as(concat!(
            "SELECT ",
            session_columns!(),
            " FROM game_sessions WHERE id = ? AND campaign_id = ?"
        ))
        .bind(id.to_string())
        .bind(campaign.to_string())
        .fetch_optional(&self.pool)
        .await?;
        row.ok_or(DbError::NotFound)?.try_into()
    }

    /// Change le titre et la date annoncée d'une séance.
    pub async fn update_session(
        &self,
        campaign: CampaignId,
        id: GameSessionId,
        draft: &GameSessionDraft,
    ) -> DbResult<GameSession> {
        let current = self.session(campaign, id).await?;
        sql::query(
            "UPDATE game_sessions SET title = ?, scheduled_for = ? \
             WHERE id = ? AND campaign_id = ?",
        )
        .bind(title_or_default(draft, current.number))
        .bind(draft.scheduled_for.map(format_timestamp))
        .bind(id.to_string())
        .bind(campaign.to_string())
        .execute(&self.pool)
        .await?;
        self.session(campaign, id).await
    }

    /// Fait passer une séance de l'état `from` à l'état `to`.
    ///
    /// `NotFound` si la séance n'est plus dans l'état `from` ;
    /// [`DbError::Conflict`] si une autre séance de la campagne est déjà
    /// commencée.
    pub async fn set_session_status(
        &self,
        campaign: CampaignId,
        id: GameSessionId,
        from: GameSessionStatus,
        to: GameSessionStatus,
    ) -> DbResult<GameSession> {
        let now = now();
        let result = sql::query(
            "UPDATE game_sessions \
             SET status = ?, \
                 opened_at = CASE WHEN ? = 'open' THEN COALESCE(opened_at, ?) ELSE opened_at END, \
                 closed_at = CASE WHEN ? = 'closed' THEN ? ELSE closed_at END \
             WHERE id = ? AND campaign_id = ? AND status = ?",
        )
        .bind(to.as_str())
        .bind(to.as_str())
        .bind(&now)
        .bind(to.as_str())
        .bind(&now)
        .bind(id.to_string())
        .bind(campaign.to_string())
        .bind(from.as_str())
        .execute(&self.pool)
        .await;
        match result {
            Ok(done) if done.rows_affected() == 0 => Err(DbError::NotFound),
            Ok(_) => self.session(campaign, id).await,
            Err(error) if is_unique_violation_on(&error, "game_sessions.campaign_id") => {
                Err(DbError::Conflict)
            }
            Err(error) => Err(error.into()),
        }
    }

    /// Supprime une séance qui n'est pas commencée (prévue ou terminée).
    pub async fn delete_session(&self, campaign: CampaignId, id: GameSessionId) -> DbResult<()> {
        let result = sql::query(
            "DELETE FROM game_sessions \
             WHERE id = ? AND campaign_id = ? AND status NOT IN ('open', 'paused')",
        )
        .bind(id.to_string())
        .bind(campaign.to_string())
        .execute(&self.pool)
        .await?;
        if result.rows_affected() == 0 {
            // Introuvable, ou commencée entre-temps.
            return match self.session(campaign, id).await {
                Ok(_) => Err(DbError::Conflict),
                Err(error) => Err(error),
            };
        }
        Ok(())
    }

    /// La séance commencée (en cours ou en pause) de la campagne, s'il y en a une.
    pub async fn live_session(&self, campaign: CampaignId) -> DbResult<Option<GameSession>> {
        let row: Option<SessionRow> = sql::query_as(concat!(
            "SELECT ",
            session_columns!(),
            " FROM game_sessions WHERE campaign_id = ? AND status IN ('open', 'paused')"
        ))
        .bind(campaign.to_string())
        .fetch_optional(&self.pool)
        .await?;
        row.map(GameSession::try_from).transpose()
    }

    /// La prochaine séance prévue : la plus proche des séances datées, sinon
    /// la première prévue.
    pub async fn next_session(&self, campaign: CampaignId) -> DbResult<Option<GameSession>> {
        let row: Option<SessionRow> = sql::query_as(concat!(
            "SELECT ",
            session_columns!(),
            " FROM game_sessions WHERE campaign_id = ? AND status = 'planned' \
             ORDER BY scheduled_for IS NULL, scheduled_for, number LIMIT 1"
        ))
        .bind(campaign.to_string())
        .fetch_optional(&self.pool)
        .await?;
        row.map(GameSession::try_from).transpose()
    }
}
