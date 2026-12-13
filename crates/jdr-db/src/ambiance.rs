//! Musiques d'ambiance d'une campagne, apportées par le MJ, et celle qu'elle
//! diffuse.

use jdr_core::ambiance::{MUSIC_CAMPAIGN_MAX_BYTES, MUSIC_PER_CAMPAIGN_MAX};
use jdr_core::{Ambiance, AudioFormat, CampaignId, MusicId, MusicTrack, UserId};

use crate::convert::{corrupt, now, parse_id, parse_timestamp};
use crate::sql;
use crate::{Database, DbError, DbResult};

/// Une musique à ranger : contenu déjà vérifié par l'appelant.
#[derive(Debug, Clone)]
pub struct NewMusic {
    pub title: String,
    pub format: AudioFormat,
    pub sha256: String,
    pub data: Vec<u8>,
}

/// Ce qu'occupent les musiques d'une campagne.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MusicUsage {
    pub count: usize,
    pub bytes: u64,
}

impl MusicUsage {
    /// Une musique de `bytes` octets tient-elle encore ?
    pub fn room_for(self, bytes: u64) -> bool {
        self.count < MUSIC_PER_CAMPAIGN_MAX
            && self.bytes.saturating_add(bytes) <= MUSIC_CAMPAIGN_MAX_BYTES
    }
}

/// Une musique et sa campagne, pour décider qui peut l'entendre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredMusic {
    pub campaign_id: CampaignId,
    pub track: MusicTrack,
    pub sha256: String,
}

#[derive(sqlx::FromRow)]
struct MusicRow {
    id: String,
    campaign_id: String,
    title: String,
    format: String,
    byte_size: i64,
    sha256: String,
    created_at: String,
}

impl TryFrom<MusicRow> for StoredMusic {
    type Error = DbError;

    fn try_from(row: MusicRow) -> DbResult<Self> {
        Ok(Self {
            campaign_id: parse_id("campaign_music.campaign_id", &row.campaign_id)?,
            track: MusicTrack {
                id: parse_id("campaign_music.id", &row.id)?,
                title: row.title,
                format: AudioFormat::from_code(&row.format)
                    .ok_or_else(|| corrupt("campaign_music.format", row.format.clone()))?,
                byte_size: u64::try_from(row.byte_size)
                    .map_err(|_| corrupt("campaign_music.byte_size", row.byte_size.to_string()))?,
                created_at: parse_timestamp("campaign_music.created_at", &row.created_at)?,
            },
            sha256: row.sha256,
        })
    }
}

const MUSIC_COLUMNS: &str = "id, campaign_id, title, format, byte_size, sha256, created_at";

impl Database {
    /// Les musiques de la campagne, dans l'ordre où elles ont été ajoutées.
    pub async fn music_tracks(&self, campaign: CampaignId) -> DbResult<Vec<MusicTrack>> {
        let rows: Vec<MusicRow> = sql::query_as(&format!(
            "SELECT {MUSIC_COLUMNS} FROM campaign_music WHERE campaign_id = ? \
             ORDER BY created_at, id"
        ))
        .bind(campaign.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|row| StoredMusic::try_from(row).map(|music| music.track))
            .collect()
    }

    /// Une musique, sans son contenu.
    pub async fn music(&self, id: MusicId) -> DbResult<StoredMusic> {
        let row: Option<MusicRow> = sql::query_as(&format!(
            "SELECT {MUSIC_COLUMNS} FROM campaign_music WHERE id = ?"
        ))
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?;
        row.ok_or(DbError::NotFound)?.try_into()
    }

    /// Nombre et poids des musiques de la campagne.
    pub async fn music_usage(&self, campaign: CampaignId) -> DbResult<MusicUsage> {
        let (count, bytes): (i64, Option<i64>) = sql::query_as(
            // Converti : sous PostgreSQL, la somme d'entiers est un `numeric`.
            "SELECT COUNT(*), CAST(SUM(byte_size) AS BIGINT) FROM campaign_music \
             WHERE campaign_id = ?",
        )
        .bind(campaign.to_string())
        .fetch_one(&self.pool)
        .await?;
        Ok(MusicUsage {
            count: usize::try_from(count).unwrap_or(usize::MAX),
            bytes: u64::try_from(bytes.unwrap_or(0)).unwrap_or(u64::MAX),
        })
    }

    /// Range une musique dans la campagne. [`DbError::Conflict`] si elle
    /// dépasse les limites de la campagne (vérifiées dans la même
    /// transaction que l'ajout).
    pub async fn add_music(&self, campaign: CampaignId, music: &NewMusic) -> DbResult<MusicTrack> {
        let id = MusicId::new();
        let bytes = u64::try_from(music.data.len()).unwrap_or(u64::MAX);
        let mut tx = self.pool.begin().await?;
        let (count, used): (i64, Option<i64>) = sql::query_as(
            // Converti : sous PostgreSQL, la somme d'entiers est un `numeric`.
            "SELECT COUNT(*), CAST(SUM(byte_size) AS BIGINT) FROM campaign_music \
             WHERE campaign_id = ?",
        )
        .bind(campaign.to_string())
        .fetch_one(&mut *tx)
        .await?;
        let usage = MusicUsage {
            count: usize::try_from(count).unwrap_or(usize::MAX),
            bytes: u64::try_from(used.unwrap_or(0)).unwrap_or(u64::MAX),
        };
        if !usage.room_for(bytes) {
            return Err(DbError::Conflict);
        }
        sql::query(
            "INSERT INTO campaign_music \
             (id, campaign_id, title, format, byte_size, sha256, data, created_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id.to_string())
        .bind(campaign.to_string())
        .bind(&music.title)
        .bind(music.format.code())
        .bind(i64::try_from(bytes).unwrap_or(i64::MAX))
        .bind(&music.sha256)
        .bind(music.data.clone())
        .bind(now())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(self.music(id).await?.track)
    }

    /// Change le titre d'une musique de la campagne.
    pub async fn rename_music(
        &self,
        campaign: CampaignId,
        id: MusicId,
        title: &str,
    ) -> DbResult<MusicTrack> {
        let done =
            sql::query("UPDATE campaign_music SET title = ? WHERE id = ? AND campaign_id = ?")
                .bind(title)
                .bind(id.to_string())
                .bind(campaign.to_string())
                .execute(&self.pool)
                .await?;
        if done.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        Ok(self.music(id).await?.track)
    }

    /// Retire une musique de la campagne (et la coupe si elle était
    /// diffusée). Renvoie son titre.
    pub async fn remove_music(&self, campaign: CampaignId, id: MusicId) -> DbResult<String> {
        let music = self.music(id).await?;
        if music.campaign_id != campaign {
            return Err(DbError::NotFound);
        }
        sql::query("DELETE FROM campaign_music WHERE id = ? AND campaign_id = ?")
            .bind(id.to_string())
            .bind(campaign.to_string())
            .execute(&self.pool)
            .await?;
        Ok(music.track.title)
    }

    /// Une part du contenu d'une musique : `length` octets à partir de
    /// `start` (compté depuis 0).
    pub async fn music_bytes(&self, id: MusicId, start: u64, length: u64) -> DbResult<Vec<u8>> {
        let index = |value: u64| {
            i64::try_from(value).map_err(|_| corrupt("campaign_music.data", value.to_string()))
        };
        // `substr` compte depuis 1, en octets pour un contenu binaire, sous
        // SQLite comme sous PostgreSQL.
        let data: Option<Vec<u8>> = sql::query_scalar(
            "SELECT substr(data, CAST(? AS INTEGER), CAST(? AS INTEGER)) \
             FROM campaign_music WHERE id = ?",
        )
        .bind(index(start.saturating_add(1))?)
        .bind(index(length)?)
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?;
        data.ok_or(DbError::NotFound)
    }

    /// Un joueur accepté dans la campagne qui diffuse cette musique ?
    pub async fn player_may_hear_music(&self, user: UserId, music: MusicId) -> DbResult<bool> {
        let found: Option<i64> = sql::query_scalar(
            "SELECT 1 FROM campaign_ambiance a \
             JOIN campaign_members m ON m.campaign_id = a.campaign_id \
             WHERE a.music_id = ? AND m.user_id = ? AND m.role = 'player' \
             AND m.status = 'approved' LIMIT 1",
        )
        .bind(music.to_string())
        .bind(user.to_string())
        .fetch_optional(&self.pool)
        .await?;
        Ok(found.is_some())
    }

    /// La musique que diffuse la campagne, s'il y en a une.
    pub async fn ambiance(&self, campaign: CampaignId) -> DbResult<Option<Ambiance>> {
        let row: Option<(String, String, String)> = sql::query_as(
            "SELECT a.music_id, m.title, a.started_at FROM campaign_ambiance a \
             JOIN campaign_music m ON m.id = a.music_id WHERE a.campaign_id = ?",
        )
        .bind(campaign.to_string())
        .fetch_optional(&self.pool)
        .await?;
        row.map(|(music, title, started_at)| {
            Ok(Ambiance {
                music: parse_id("campaign_ambiance.music_id", &music)?,
                title,
                started_at: parse_timestamp("campaign_ambiance.started_at", &started_at)?,
            })
        })
        .transpose()
    }

    /// Diffuse une musique de la campagne depuis son début (même si c'était
    /// déjà elle), ou coupe la musique (`None`). [`DbError::NotFound`] si la
    /// musique n'est pas celle de la campagne.
    pub async fn set_ambiance(
        &self,
        campaign: CampaignId,
        music: Option<MusicId>,
    ) -> DbResult<Option<Ambiance>> {
        match music {
            Some(music) => {
                if self.music(music).await?.campaign_id != campaign {
                    return Err(DbError::NotFound);
                }
                sql::query(
                    "INSERT INTO campaign_ambiance (campaign_id, music_id, started_at) \
                     VALUES (?, ?, ?) \
                     ON CONFLICT (campaign_id) DO UPDATE \
                     SET music_id = excluded.music_id, started_at = excluded.started_at",
                )
                .bind(campaign.to_string())
                .bind(music.to_string())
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
