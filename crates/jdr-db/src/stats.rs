//! Statistiques qualitatives : échelles de rangs, statistiques de campagne,
//! rangs des personnages.

use std::collections::{HashMap, HashSet};

use jdr_core::stats::{DEFAULT_SCALE_NAME, RANK_SCALES_MAX, default_ranks, default_stats};
use jdr_core::{
    CampaignId, CharacterId, CharacterStat, Rank, RankDraft, RankId, RankScale, RankScaleDraft,
    RankScaleId, StatDefinition, StatId, StatSheet, StatsDraft,
};
use sqlx::SqliteConnection;

use crate::convert::{load_rule, now, parse_id, store_rule};
use crate::{Database, DbError, DbResult};

/// Combien de personnages utilisent chaque rang et chaque statistique : de quoi
/// prévenir le MJ avant une suppression.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatUsage {
    /// Évaluations (statistiques et maîtrises de compétences) qui désignent
    /// ce rang.
    pub ranks: HashMap<RankId, u32>,
    /// Personnages évalués pour cette statistique.
    pub stats: HashMap<StatId, u32>,
    /// Compétences et capacités dont la maîtrise se lit dans cette échelle.
    pub ability_scales: HashMap<RankScaleId, u32>,
}

#[derive(sqlx::FromRow)]
struct RankRow {
    id: String,
    scale_id: String,
    name: String,
    description: String,
    color: String,
    icon: String,
    progression: String,
    condition: Option<String>,
    value: Option<i32>,
}

#[derive(sqlx::FromRow)]
struct StatRow {
    id: String,
    name: String,
    description: String,
    scale_id: String,
}

#[derive(sqlx::FromRow)]
struct CharacterStatRow {
    stat_id: String,
    rank_id: Option<String>,
    value: Option<i32>,
}

async fn insert_rank(
    conn: &mut SqliteConnection,
    scale: RankScaleId,
    position: usize,
    id: RankId,
    rank: &RankDraft,
) -> DbResult<()> {
    sqlx::query(
        "INSERT INTO ranks \
         (id, scale_id, position, name, description, color, icon, progression, condition, \
          value) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(scale.to_string())
    .bind(position as i64)
    .bind(&rank.name)
    .bind(&rank.description)
    .bind(&rank.color)
    .bind(&rank.icon)
    .bind(&rank.progression)
    .bind(store_rule(rank.condition.as_ref()))
    .bind(rank.value)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Ajoute une échelle en fin de liste ; renvoie son identifiant et ceux de ses
/// rangs, du plus bas au plus haut.
pub(crate) async fn insert_scale(
    conn: &mut SqliteConnection,
    campaign: CampaignId,
    draft: &RankScaleDraft,
) -> DbResult<(RankScaleId, Vec<RankId>)> {
    let id = RankScaleId::new();
    let now = now();
    sqlx::query(
        "INSERT INTO rank_scales (id, campaign_id, position, name, created_at, updated_at) \
         VALUES (?, ?, (SELECT COALESCE(MAX(position) + 1, 0) FROM rank_scales \
                        WHERE campaign_id = ?), ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(campaign.to_string())
    .bind(campaign.to_string())
    .bind(&draft.name)
    .bind(&now)
    .bind(&now)
    .execute(&mut *conn)
    .await?;
    let mut ranks = Vec::with_capacity(draft.ranks.len());
    for (position, rank) in draft.ranks.iter().enumerate() {
        let rank_id = RankId::new();
        insert_rank(conn, id, position, rank_id, rank).await?;
        ranks.push(rank_id);
    }
    Ok((id, ranks))
}

/// Donne à une campagne neuve l'échelle et les statistiques par défaut.
pub(crate) async fn seed_default_sheet(
    conn: &mut SqliteConnection,
    campaign: CampaignId,
) -> DbResult<()> {
    let (scale, _) = insert_scale(
        conn,
        campaign,
        &RankScaleDraft {
            name: DEFAULT_SCALE_NAME.to_owned(),
            ranks: default_ranks(),
        },
    )
    .await?;
    for (position, (name, description)) in default_stats().enumerate() {
        sqlx::query(
            "INSERT INTO stat_definitions \
             (id, campaign_id, scale_id, position, name, description) \
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(StatId::new().to_string())
        .bind(campaign.to_string())
        .bind(scale.to_string())
        .bind(position as i64)
        .bind(name)
        .bind(description)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Reporte les statistiques d'un personnage transféré vers les statistiques de
/// même nom de la campagne d'arrivée, et les rangs vers les rangs de même nom
/// de leur échelle ; le reste est abandonné.
pub(crate) async fn carry_stats_over(
    conn: &mut SqliteConnection,
    character: CharacterId,
    from: CampaignId,
    to: CampaignId,
) -> DbResult<()> {
    sqlx::query(
        "INSERT INTO character_stats (character_id, stat_id, rank_id, value, updated_at) \
         SELECT cs.character_id, target.id, \
                (SELECT r.id FROM ranks r JOIN ranks old ON old.id = cs.rank_id \
                 WHERE r.scale_id = target.scale_id AND lower(r.name) = lower(old.name) \
                 LIMIT 1), \
                cs.value, ?1 \
         FROM character_stats cs \
         JOIN stat_definitions source ON source.id = cs.stat_id AND source.campaign_id = ?2 \
         JOIN stat_definitions target ON target.campaign_id = ?3 \
                                     AND lower(target.name) = lower(source.name) \
         WHERE cs.character_id = ?4",
    )
    .bind(now())
    .bind(from.to_string())
    .bind(to.to_string())
    .bind(character.to_string())
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "DELETE FROM character_stats WHERE character_id = ? \
         AND stat_id IN (SELECT id FROM stat_definitions WHERE campaign_id = ?)",
    )
    .bind(character.to_string())
    .bind(from.to_string())
    .execute(&mut *conn)
    .await?;
    Ok(())
}

async fn scale_of_campaign(
    conn: &mut SqliteConnection,
    campaign: CampaignId,
    scale: RankScaleId,
) -> DbResult<()> {
    let found: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM rank_scales WHERE id = ? AND campaign_id = ?")
            .bind(scale.to_string())
            .bind(campaign.to_string())
            .fetch_optional(&mut *conn)
            .await?;
    found.map(|_| ()).ok_or(DbError::NotFound)
}

pub(crate) async fn character_of_campaign(
    conn: &mut SqliteConnection,
    campaign: CampaignId,
    character: CharacterId,
) -> DbResult<()> {
    let found: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM characters WHERE id = ? AND campaign_id = ?")
            .bind(character.to_string())
            .bind(campaign.to_string())
            .fetch_optional(&mut *conn)
            .await?;
    found.map(|_| ()).ok_or(DbError::NotFound)
}

fn ids<T>(context: &'static str, rows: Vec<String>) -> DbResult<HashSet<T>>
where
    T: std::str::FromStr + Eq + std::hash::Hash,
    T::Err: std::fmt::Display,
{
    rows.iter().map(|id| parse_id(context, id)).collect()
}

/// Les statistiques d'une campagne, lues sur `conn` (dans une transaction,
/// par exemple).
pub(crate) async fn stat_sheet_of(
    conn: &mut SqliteConnection,
    campaign: CampaignId,
) -> DbResult<StatSheet> {
    let internal_values: Option<bool> =
        sqlx::query_scalar("SELECT internal_values FROM campaigns WHERE id = ?")
            .bind(campaign.to_string())
            .fetch_optional(&mut *conn)
            .await?;
    let internal_values = internal_values.ok_or(DbError::NotFound)?;

    let scales: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, name FROM rank_scales WHERE campaign_id = ? ORDER BY position, id",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    let mut scales: Vec<RankScale> = scales
        .into_iter()
        .map(|(id, name)| {
            Ok(RankScale {
                id: parse_id("rank_scales.id", &id)?,
                name,
                ranks: Vec::new(),
            })
        })
        .collect::<DbResult<_>>()?;

    let ranks: Vec<RankRow> = sqlx::query_as(
        "SELECT r.id, r.scale_id, r.name, r.description, r.color, r.icon, r.progression, \
                    r.condition, r.value \
             FROM ranks r JOIN rank_scales s ON s.id = r.scale_id \
             WHERE s.campaign_id = ? ORDER BY r.position, r.id",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    for row in ranks {
        let scale: RankScaleId = parse_id("ranks.scale_id", &row.scale_id)?;
        if let Some(scale) = scales.iter_mut().find(|s| s.id == scale) {
            scale.ranks.push(Rank {
                id: parse_id("ranks.id", &row.id)?,
                name: row.name,
                description: row.description,
                color: row.color,
                icon: row.icon,
                progression: row.progression,
                condition: load_rule("ranks.condition", row.condition.as_deref())?,
                value: row.value,
            });
        }
    }

    let stats: Vec<StatRow> = sqlx::query_as(
        "SELECT id, name, description, scale_id FROM stat_definitions \
             WHERE campaign_id = ? ORDER BY position, id",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    let stats = stats
        .into_iter()
        .map(|row| {
            Ok(StatDefinition {
                id: parse_id("stat_definitions.id", &row.id)?,
                name: row.name,
                description: row.description,
                scale: parse_id("stat_definitions.scale_id", &row.scale_id)?,
            })
        })
        .collect::<DbResult<_>>()?;

    Ok(StatSheet {
        internal_values,
        scales,
        stats,
    })
}

/// Rangs et valeurs internes d'un personnage, lus sur `conn`.
pub(crate) async fn character_stats_of(
    conn: &mut SqliteConnection,
    campaign: CampaignId,
    character: CharacterId,
) -> DbResult<Vec<CharacterStat>> {
    let rows: Vec<CharacterStatRow> = sqlx::query_as(
        "SELECT cs.stat_id, cs.rank_id, cs.value \
         FROM character_stats cs JOIN stat_definitions sd ON sd.id = cs.stat_id \
         WHERE cs.character_id = ? AND sd.campaign_id = ? ORDER BY sd.position, sd.id",
    )
    .bind(character.to_string())
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    rows.into_iter()
        .map(|row| {
            Ok(CharacterStat {
                stat: parse_id("character_stats.stat_id", &row.stat_id)?,
                rank: row
                    .rank_id
                    .as_deref()
                    .map(|id| parse_id("character_stats.rank_id", id))
                    .transpose()?,
                value: row.value,
            })
        })
        .collect()
}

impl Database {
    /// Les statistiques d'une campagne : échelles (rangs du plus bas au plus
    /// haut), statistiques dans l'ordre d'affichage, système hybride.
    pub async fn stat_sheet(&self, campaign: CampaignId) -> DbResult<StatSheet> {
        let mut conn = self.pool.acquire().await?;
        stat_sheet_of(&mut conn, campaign).await
    }

    /// Nombre de personnages par rang et par statistique.
    pub async fn stat_usage(&self, campaign: CampaignId) -> DbResult<StatUsage> {
        let ranks: Vec<(String, i64)> = sqlx::query_as(
            "SELECT rank_id, COUNT(*) FROM ( \
                 SELECT cs.rank_id FROM character_stats cs \
                 JOIN stat_definitions sd ON sd.id = cs.stat_id \
                 WHERE sd.campaign_id = ?1 AND cs.rank_id IS NOT NULL \
                 UNION ALL \
                 SELECT ca.rank_id FROM character_abilities ca \
                 JOIN ability_definitions ad ON ad.id = ca.ability_id \
                 WHERE ad.campaign_id = ?1 AND ca.rank_id IS NOT NULL \
             ) GROUP BY rank_id",
        )
        .bind(campaign.to_string())
        .fetch_all(&self.pool)
        .await?;
        let ability_scales: Vec<(String, i64)> = sqlx::query_as(
            "SELECT scale_id, COUNT(*) FROM ability_definitions \
             WHERE campaign_id = ? AND scale_id IS NOT NULL GROUP BY scale_id",
        )
        .bind(campaign.to_string())
        .fetch_all(&self.pool)
        .await?;
        let stats: Vec<(String, i64)> = sqlx::query_as(
            "SELECT cs.stat_id, COUNT(*) \
             FROM character_stats cs JOIN stat_definitions sd ON sd.id = cs.stat_id \
             WHERE sd.campaign_id = ? GROUP BY cs.stat_id",
        )
        .bind(campaign.to_string())
        .fetch_all(&self.pool)
        .await?;
        let count = |n: i64| u32::try_from(n).unwrap_or(u32::MAX);
        Ok(StatUsage {
            ranks: ranks
                .into_iter()
                .map(|(id, n)| Ok((parse_id("character_stats.rank_id", &id)?, count(n))))
                .collect::<DbResult<_>>()?,
            stats: stats
                .into_iter()
                .map(|(id, n)| Ok((parse_id("character_stats.stat_id", &id)?, count(n))))
                .collect::<DbResult<_>>()?,
            ability_scales: ability_scales
                .into_iter()
                .map(|(id, n)| Ok((parse_id("ability_definitions.scale_id", &id)?, count(n))))
                .collect::<DbResult<_>>()?,
        })
    }

    /// Ajoute une échelle **déjà validée**. `Conflict` si la campagne en a
    /// déjà [`RANK_SCALES_MAX`].
    pub async fn create_rank_scale(
        &self,
        campaign: CampaignId,
        draft: &RankScaleDraft,
    ) -> DbResult<RankScaleId> {
        let mut tx = self.pool.begin().await?;
        let count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM rank_scales WHERE campaign_id = ?")
                .bind(campaign.to_string())
                .fetch_one(&mut *tx)
                .await?;
        if count >= RANK_SCALES_MAX as i64 {
            return Err(DbError::Conflict);
        }
        let (id, _) = insert_scale(&mut tx, campaign, draft).await?;
        tx.commit().await?;
        Ok(id)
    }

    /// Remplace le nom et les rangs d'une échelle par une saisie **déjà
    /// validée**. Les rangs gardent leur identifiant (donc les personnages qui
    /// les ont) ; ceux qui ne figurent plus dans la saisie sont supprimés et
    /// leurs personnages redeviennent « non évalués ».
    pub async fn update_rank_scale(
        &self,
        campaign: CampaignId,
        scale: RankScaleId,
        draft: &RankScaleDraft,
    ) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        scale_of_campaign(&mut tx, campaign, scale).await?;
        let existing: Vec<String> = sqlx::query_scalar("SELECT id FROM ranks WHERE scale_id = ?")
            .bind(scale.to_string())
            .fetch_all(&mut *tx)
            .await?;
        let existing: HashSet<RankId> = ids("ranks.id", existing)?;
        let mut kept = HashSet::new();
        for (position, rank) in draft.ranks.iter().enumerate() {
            match rank.id.filter(|id| existing.contains(id)) {
                Some(id) => {
                    sqlx::query(
                        "UPDATE ranks SET position = ?, name = ?, description = ?, color = ?, \
                         icon = ?, progression = ?, condition = ?, value = ? WHERE id = ?",
                    )
                    .bind(position as i64)
                    .bind(&rank.name)
                    .bind(&rank.description)
                    .bind(&rank.color)
                    .bind(&rank.icon)
                    .bind(&rank.progression)
                    .bind(store_rule(rank.condition.as_ref()))
                    .bind(rank.value)
                    .bind(id.to_string())
                    .execute(&mut *tx)
                    .await?;
                    kept.insert(id);
                }
                None => insert_rank(&mut tx, scale, position, RankId::new(), rank).await?,
            }
        }
        for gone in existing.difference(&kept) {
            sqlx::query("DELETE FROM ranks WHERE id = ?")
                .bind(gone.to_string())
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query("UPDATE rank_scales SET name = ?, updated_at = ? WHERE id = ?")
            .bind(&draft.name)
            .bind(now())
            .bind(scale.to_string())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Supprime une échelle et ses rangs. `Conflict` si une statistique ou
    /// la maîtrise d'une compétence s'y lit encore.
    pub async fn delete_rank_scale(
        &self,
        campaign: CampaignId,
        scale: RankScaleId,
    ) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        scale_of_campaign(&mut tx, campaign, scale).await?;
        let used: Option<i64> = sqlx::query_scalar(
            "SELECT 1 FROM stat_definitions WHERE scale_id = ?1 \
             UNION ALL SELECT 1 FROM ability_definitions WHERE scale_id = ?1 \
             UNION ALL SELECT 1 FROM magic_schools WHERE scale_id = ?1 LIMIT 1",
        )
        .bind(scale.to_string())
        .fetch_optional(&mut *tx)
        .await?;
        if used.is_some() {
            return Err(DbError::Conflict);
        }
        sqlx::query("DELETE FROM rank_scales WHERE id = ?")
            .bind(scale.to_string())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Remplace les statistiques de la campagne par une saisie **déjà
    /// validée**. Une statistique qui change d'échelle perd les rangs de ses
    /// personnages (ils ne veulent plus rien dire) ; une statistique retirée
    /// est supprimée avec eux. `Conflict` si une échelle désignée n'est pas
    /// (ou plus) celle de la campagne.
    pub async fn set_stats(&self, campaign: CampaignId, draft: &StatsDraft) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        let result =
            sqlx::query("UPDATE campaigns SET internal_values = ?, updated_at = ? WHERE id = ?")
                .bind(draft.internal_values)
                .bind(now())
                .bind(campaign.to_string())
                .execute(&mut *tx)
                .await?;
        if result.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        let scales: Vec<String> =
            sqlx::query_scalar("SELECT id FROM rank_scales WHERE campaign_id = ?")
                .bind(campaign.to_string())
                .fetch_all(&mut *tx)
                .await?;
        let scales: HashSet<RankScaleId> = ids("rank_scales.id", scales)?;
        if draft.stats.iter().any(|stat| !scales.contains(&stat.scale)) {
            return Err(DbError::Conflict);
        }
        let existing: Vec<(String, String)> =
            sqlx::query_as("SELECT id, scale_id FROM stat_definitions WHERE campaign_id = ?")
                .bind(campaign.to_string())
                .fetch_all(&mut *tx)
                .await?;
        let existing: HashMap<StatId, RankScaleId> = existing
            .iter()
            .map(|(id, scale)| {
                Ok((
                    parse_id("stat_definitions.id", id)?,
                    parse_id("stat_definitions.scale_id", scale)?,
                ))
            })
            .collect::<DbResult<_>>()?;
        let mut kept = HashSet::new();
        for (position, stat) in draft.stats.iter().enumerate() {
            match stat.id.filter(|id| existing.contains_key(id)) {
                Some(id) => {
                    if existing[&id] != stat.scale {
                        sqlx::query("UPDATE character_stats SET rank_id = NULL WHERE stat_id = ?")
                            .bind(id.to_string())
                            .execute(&mut *tx)
                            .await?;
                    }
                    sqlx::query(
                        "UPDATE stat_definitions \
                         SET position = ?, name = ?, description = ?, scale_id = ? WHERE id = ?",
                    )
                    .bind(position as i64)
                    .bind(&stat.name)
                    .bind(&stat.description)
                    .bind(stat.scale.to_string())
                    .bind(id.to_string())
                    .execute(&mut *tx)
                    .await?;
                    kept.insert(id);
                }
                None => {
                    sqlx::query(
                        "INSERT INTO stat_definitions \
                         (id, campaign_id, scale_id, position, name, description) \
                         VALUES (?, ?, ?, ?, ?, ?)",
                    )
                    .bind(StatId::new().to_string())
                    .bind(campaign.to_string())
                    .bind(stat.scale.to_string())
                    .bind(position as i64)
                    .bind(&stat.name)
                    .bind(&stat.description)
                    .execute(&mut *tx)
                    .await?;
                }
            }
        }
        for gone in existing.keys().filter(|id| !kept.contains(*id)) {
            sqlx::query("DELETE FROM stat_definitions WHERE id = ?")
                .bind(gone.to_string())
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Rangs et valeurs internes d'un personnage, dans l'ordre des
    /// statistiques. `NotFound` si le personnage n'est pas de la campagne.
    pub async fn character_stats(
        &self,
        campaign: CampaignId,
        character: CharacterId,
    ) -> DbResult<Vec<CharacterStat>> {
        let mut conn = self.pool.acquire().await?;
        character_of_campaign(&mut conn, campaign, character).await?;
        character_stats_of(&mut conn, campaign, character).await
    }

    /// Remplace toutes les statistiques d'un personnage par une saisie **déjà
    /// validée** et vérifiée contre la campagne ([`StatSheet::check`]).
    pub async fn set_character_stats(
        &self,
        campaign: CampaignId,
        character: CharacterId,
        values: &[CharacterStat],
    ) -> DbResult<Vec<CharacterStat>> {
        let now = now();
        let mut tx = self.pool.begin().await?;
        character_of_campaign(&mut tx, campaign, character).await?;
        sqlx::query("DELETE FROM character_stats WHERE character_id = ?")
            .bind(character.to_string())
            .execute(&mut *tx)
            .await?;
        for value in values {
            sqlx::query(
                "INSERT INTO character_stats (character_id, stat_id, rank_id, value, updated_at) \
                 VALUES (?, ?, ?, ?, ?)",
            )
            .bind(character.to_string())
            .bind(value.stat.to_string())
            .bind(value.rank.map(|id| id.to_string()))
            .bind(value.value)
            .bind(&now)
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query("UPDATE characters SET updated_at = ? WHERE id = ?")
            .bind(&now)
            .bind(character.to_string())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        self.character_stats(campaign, character).await
    }
}
