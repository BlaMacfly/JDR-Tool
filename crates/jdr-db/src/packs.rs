//! Packs de ressources demandés par les campagnes.

use jdr_core::{CampaignId, UserId};

use crate::sql;
use crate::{Database, DbResult};

/// Packs qu'une campagne peut demander au plus.
pub const CAMPAIGN_PACKS_MAX: usize = 50;

impl Database {
    /// Packs demandés par la campagne, dans l'ordre.
    pub async fn campaign_packs(&self, campaign: CampaignId) -> DbResult<Vec<String>> {
        Ok(sql::query_scalar(
            "SELECT pack FROM campaign_packs WHERE campaign_id = ? ORDER BY position",
        )
        .bind(campaign.to_string())
        .fetch_all(&self.pool)
        .await?)
    }

    /// Remplace la liste des packs de la campagne (noms déjà validés, sans
    /// doublon).
    pub async fn set_campaign_packs(&self, campaign: CampaignId, packs: &[String]) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        sql::query("DELETE FROM campaign_packs WHERE campaign_id = ?")
            .bind(campaign.to_string())
            .execute(&mut *tx)
            .await?;
        for (position, pack) in packs.iter().enumerate() {
            sql::query("INSERT INTO campaign_packs (campaign_id, pack, position) VALUES (?, ?, ?)")
                .bind(campaign.to_string())
                .bind(pack)
                .bind(position as i64)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Le joueur est-il accepté dans une campagne qui demande ce pack ?
    pub async fn player_may_read_pack(&self, user: UserId, pack: &str) -> DbResult<bool> {
        let found: Option<i64> = sql::query_scalar(
            "SELECT 1 FROM campaign_packs p \
             JOIN campaign_members m ON m.campaign_id = p.campaign_id \
             WHERE p.pack = ? AND m.user_id = ? AND m.role = 'player' AND m.status = 'approved' \
             LIMIT 1",
        )
        .bind(pack)
        .bind(user.to_string())
        .fetch_optional(&self.pool)
        .await?;
        Ok(found.is_some())
    }
}
