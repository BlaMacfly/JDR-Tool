//! Appartenance des joueurs aux campagnes.

use chrono::{Duration, Utc};
use jdr_core::{Campaign, CampaignId, Member, MembershipStatus, PlayerCounts, User, UserId};

use crate::campaigns::{CampaignRow, campaign_columns};
use crate::characters::release_characters_of;
use crate::convert::{
    corrupt, format_timestamp, now, parse_id, parse_optional_timestamp, parse_timestamp,
};
use crate::users::UserRow;
use crate::{Database, DbError, DbResult};

/// La dernière visite d'un joueur n'est réécrite qu'à cet intervalle.
const MEMBER_TOUCH_INTERVAL: Duration = Duration::minutes(1);

/// Une campagne vue depuis l'espace d'un joueur, avec l'état de sa demande.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerCampaign {
    pub campaign: Campaign,
    pub status: MembershipStatus,
}

#[derive(sqlx::FromRow)]
struct MemberRow {
    #[sqlx(flatten)]
    user: UserRow,
    status: String,
    requested_at: String,
    decided_at: Option<String>,
    last_seen_at: Option<String>,
}

impl TryFrom<MemberRow> for Member {
    type Error = DbError;

    fn try_from(row: MemberRow) -> Result<Self, Self::Error> {
        Ok(Member {
            user: row.user.try_into()?,
            status: parse_status(row.status)?,
            requested_at: parse_timestamp("campaign_members.requested_at", &row.requested_at)?,
            decided_at: parse_optional_timestamp(
                "campaign_members.decided_at",
                row.decided_at.as_deref(),
            )?,
            last_seen_at: parse_optional_timestamp(
                "campaign_members.last_seen_at",
                row.last_seen_at.as_deref(),
            )?,
        })
    }
}

#[derive(sqlx::FromRow)]
struct PlayerCampaignRow {
    #[sqlx(flatten)]
    campaign: CampaignRow,
    member_status: String,
}

fn parse_status(code: String) -> DbResult<MembershipStatus> {
    MembershipStatus::from_code(&code).ok_or_else(|| corrupt("campaign_members.status", code))
}

/// Colonnes lues pour construire un [`Member`] (`u` : users, `m` : campaign_members).
macro_rules! member_columns {
    () => {
        "u.id, u.display_name, u.role, u.created_at, \
         m.status, m.requested_at, m.decided_at, m.last_seen_at"
    };
}

impl Database {
    /// État de l'appartenance de `user` (joueur) à la campagne, s'il en a une.
    pub async fn membership(
        &self,
        campaign: CampaignId,
        user: UserId,
    ) -> DbResult<Option<MembershipStatus>> {
        let status: Option<String> = sqlx::query_scalar(
            "SELECT status FROM campaign_members \
             WHERE campaign_id = ? AND user_id = ? AND role = 'player'",
        )
        .bind(campaign.to_string())
        .bind(user.to_string())
        .fetch_optional(&self.pool)
        .await?;
        status.map(parse_status).transpose()
    }

    /// Enregistre la demande d'un joueur, avec l'état décidé par les règles
    /// d'accès de la campagne (`Pending` ou `Approved`).
    ///
    /// Une demande ne remplace qu'un refus : un joueur déjà accepté, en
    /// attente ou exclu garde son état, qui est renvoyé.
    pub async fn request_membership(
        &self,
        campaign: CampaignId,
        user: UserId,
        status: MembershipStatus,
    ) -> DbResult<MembershipStatus> {
        let now = now();
        let decided_at = (status == MembershipStatus::Approved).then(|| now.clone());
        sqlx::query(
            "INSERT INTO campaign_members \
             (campaign_id, user_id, role, status, requested_at, decided_at) \
             VALUES (?, ?, 'player', ?, ?, ?) \
             ON CONFLICT (campaign_id, user_id) DO UPDATE \
             SET status = excluded.status, requested_at = excluded.requested_at, \
                 decided_at = excluded.decided_at, last_seen_at = NULL \
             WHERE campaign_members.status = 'refused' AND campaign_members.role = 'player'",
        )
        .bind(campaign.to_string())
        .bind(user.to_string())
        .bind(status.as_str())
        .bind(&now)
        .bind(decided_at)
        .execute(&self.pool)
        .await?;

        self.membership(campaign, user)
            .await?
            .ok_or(DbError::NotFound)
    }

    /// Les joueurs d'une campagne (sans son MJ) : demandes en attente d'abord,
    /// puis joueurs acceptés, refusés et exclus, par ordre d'arrivée.
    pub async fn members(&self, campaign: CampaignId) -> DbResult<Vec<Member>> {
        let rows: Vec<MemberRow> = sqlx::query_as(concat!(
            "SELECT ",
            member_columns!(),
            " FROM campaign_members m JOIN users u ON u.id = m.user_id \
             WHERE m.campaign_id = ? AND m.role = 'player' \
             ORDER BY CASE m.status WHEN 'pending' THEN 0 WHEN 'approved' THEN 1 \
                                    WHEN 'refused' THEN 2 ELSE 3 END, \
                      m.requested_at, u.id"
        ))
        .bind(campaign.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(Member::try_from).collect()
    }

    /// Un joueur de la campagne.
    pub async fn member(&self, campaign: CampaignId, user: UserId) -> DbResult<Member> {
        let row: Option<MemberRow> = sqlx::query_as(concat!(
            "SELECT ",
            member_columns!(),
            " FROM campaign_members m JOIN users u ON u.id = m.user_id \
             WHERE m.campaign_id = ? AND m.user_id = ? AND m.role = 'player'"
        ))
        .bind(campaign.to_string())
        .bind(user.to_string())
        .fetch_optional(&self.pool)
        .await?;
        row.ok_or(DbError::NotFound)?.try_into()
    }

    /// Applique une décision du MJ, si le joueur est toujours dans l'état
    /// `from` (sinon `NotFound` : la situation a changé entre-temps).
    pub async fn decide_membership(
        &self,
        campaign: CampaignId,
        user: UserId,
        from: MembershipStatus,
        to: MembershipStatus,
    ) -> DbResult<Member> {
        let mut tx = self.pool.begin().await?;
        let result = sqlx::query(
            "UPDATE campaign_members SET status = ?, decided_at = ? \
             WHERE campaign_id = ? AND user_id = ? AND role = 'player' AND status = ?",
        )
        .bind(to.as_str())
        .bind(now())
        .bind(campaign.to_string())
        .bind(user.to_string())
        .bind(from.as_str())
        .execute(&mut *tx)
        .await?;
        if result.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        // Seul un joueur accepté garde ses personnages.
        if to != MembershipStatus::Approved {
            release_characters_of(&mut tx, campaign, user).await?;
        }
        tx.commit().await?;
        self.member(campaign, user).await
    }

    /// Retire un joueur de la campagne (ses personnages redeviennent libres).
    /// Il pourra redemander à la rejoindre.
    pub async fn remove_member(&self, campaign: CampaignId, user: UserId) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        let result = sqlx::query(
            "DELETE FROM campaign_members \
             WHERE campaign_id = ? AND user_id = ? AND role = 'player'",
        )
        .bind(campaign.to_string())
        .bind(user.to_string())
        .execute(&mut *tx)
        .await?;
        if result.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        release_characters_of(&mut tx, campaign, user).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Joueurs acceptés de la campagne : identifiant et nom, par ordre
    /// alphabétique.
    pub async fn approved_players(&self, campaign: CampaignId) -> DbResult<Vec<(UserId, String)>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT u.id, u.display_name FROM campaign_members m JOIN users u ON u.id = m.user_id \
             WHERE m.campaign_id = ? AND m.role = 'player' AND m.status = 'approved' \
             ORDER BY u.display_name, u.id",
        )
        .bind(campaign.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|(id, name)| Ok((parse_id("users.id", &id)?, name)))
            .collect()
    }

    /// Les campagnes d'un joueur, hors exclusions, la plus récemment modifiée
    /// en premier.
    pub async fn player_campaigns(&self, user: UserId) -> DbResult<Vec<PlayerCampaign>> {
        let rows: Vec<PlayerCampaignRow> = sqlx::query_as(concat!(
            "SELECT ",
            campaign_columns!(),
            ", m.status AS member_status \
             FROM campaigns c JOIN campaign_members m ON m.campaign_id = c.id \
             WHERE m.user_id = ? AND m.role = 'player' AND m.status <> 'banned' \
             ORDER BY c.updated_at DESC, c.id DESC"
        ))
        .bind(user.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|row| {
                Ok(PlayerCampaign {
                    campaign: row.campaign.try_into()?,
                    status: parse_status(row.member_status)?,
                })
            })
            .collect()
    }

    /// Le maître du jeu de la campagne.
    pub async fn campaign_gm(&self, campaign: CampaignId) -> DbResult<User> {
        let row: Option<UserRow> = sqlx::query_as(
            "SELECT u.id, u.display_name, u.role, u.created_at \
             FROM campaign_members m JOIN users u ON u.id = m.user_id \
             WHERE m.campaign_id = ? AND m.role = 'gm' \
             ORDER BY m.requested_at, u.id LIMIT 1",
        )
        .bind(campaign.to_string())
        .fetch_optional(&self.pool)
        .await?;
        row.ok_or(DbError::NotFound)?.try_into()
    }

    /// Note la visite d'un joueur (au plus une écriture par minute).
    pub async fn touch_membership(&self, campaign: CampaignId, user: UserId) -> DbResult<()> {
        let now = Utc::now();
        sqlx::query(
            "UPDATE campaign_members SET last_seen_at = ? \
             WHERE campaign_id = ? AND user_id = ? AND role = 'player' \
               AND (last_seen_at IS NULL OR last_seen_at < ?)",
        )
        .bind(format_timestamp(now))
        .bind(campaign.to_string())
        .bind(user.to_string())
        .bind(format_timestamp(now - MEMBER_TOUCH_INTERVAL))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Nombre de joueurs en attente et acceptés, pour chaque campagne du MJ
    /// qui en a.
    pub async fn player_counts_of_gm(
        &self,
        gm: UserId,
    ) -> DbResult<Vec<(CampaignId, PlayerCounts)>> {
        let rows: Vec<(String, i64, i64)> = sqlx::query_as(
            "SELECT p.campaign_id, \
                    SUM(CASE WHEN p.status = 'pending' THEN 1 ELSE 0 END), \
                    SUM(CASE WHEN p.status = 'approved' THEN 1 ELSE 0 END) \
             FROM campaign_members p \
             JOIN campaign_members g ON g.campaign_id = p.campaign_id \
                                    AND g.user_id = ? AND g.role = 'gm' \
             WHERE p.role = 'player' \
             GROUP BY p.campaign_id",
        )
        .bind(gm.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|(id, pending, approved)| {
                Ok((
                    parse_id("campaign_members.campaign_id", &id)?,
                    PlayerCounts {
                        pending: count(pending),
                        approved: count(approved),
                    },
                ))
            })
            .collect()
    }
}

fn count(value: i64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}
