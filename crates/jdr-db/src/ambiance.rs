//! Musique d'ambiance diffusée par une campagne.

use jdr_core::{Ambiance, CampaignId};

use crate::convert::{now, parse_timestamp};
use crate::sql;
use crate::{Database, DbResult};

impl Database {
    /// La musique que diffuse la campagne, s'il y en a une.
    pub async fn ambiance(&self, campaign: CampaignId) -> DbResult<Option<Ambiance>> {
        let row: Option<(String, String)> =
            sql::query_as("SELECT track, started_at FROM campaign_ambiance WHERE campaign_id = ?")
                .bind(campaign.to_string())
                .fetch_optional(&self.pool)
                .await?;
        row.map(|(track, started_at)| {
            Ok(Ambiance {
                track,
                started_at: parse_timestamp("campaign_ambiance.started_at", &started_at)?,
            })
        })
        .transpose()
    }

    /// Diffuse une piste depuis son début (même si c'était déjà elle), ou
    /// coupe la musique (`None`). Le code de la piste est vérifié par
    /// l'appelant.
    pub async fn set_ambiance(
        &self,
        campaign: CampaignId,
        track: Option<&str>,
    ) -> DbResult<Option<Ambiance>> {
        match track {
            Some(track) => {
                sql::query(
                    "INSERT INTO campaign_ambiance (campaign_id, track, started_at) \
                     VALUES (?, ?, ?) \
                     ON CONFLICT (campaign_id) DO UPDATE \
                     SET track = excluded.track, started_at = excluded.started_at",
                )
                .bind(campaign.to_string())
                .bind(track)
                .bind(now())
                .execute(&self.pool)
                .await?;
            }
            None => {
                sql::query("DELETE FROM campaign_ambiance WHERE campaign_id = ?")
                    .bind(campaign.to_string())
                    .execute(&self.pool)
                    .await?;
            }
        }
        self.ambiance(campaign).await
    }
}
