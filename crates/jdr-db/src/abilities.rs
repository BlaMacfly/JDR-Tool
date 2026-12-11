//! Compétences et capacités : catalogue de la campagne, et celles de chaque
//! personnage avec leur maîtrise.

use std::collections::HashMap;

use jdr_core::abilities::{ABILITIES_MAX, sort_catalog};
use jdr_core::{
    AbilityDefinition, AbilityDraft, AbilityId, AbilityKind, CampaignId, CharacterAbility,
    CharacterId,
};
use sqlx::AnyConnection;

use crate::convert::{corrupt, now, parse_id};
use crate::sql::{self, Flag};
use crate::stats::character_of_campaign;
use crate::{Database, DbError, DbResult};

#[derive(sqlx::FromRow)]
struct AbilityRow {
    id: String,
    kind: String,
    name: String,
    description: String,
    scale_id: Option<String>,
    #[sqlx(try_from = "Flag")]
    open_to_players: bool,
}

impl TryFrom<AbilityRow> for AbilityDefinition {
    type Error = DbError;

    fn try_from(row: AbilityRow) -> DbResult<Self> {
        Ok(Self {
            id: parse_id("ability_definitions.id", &row.id)?,
            kind: AbilityKind::from_code(&row.kind)
                .ok_or_else(|| corrupt("ability_definitions.kind", &row.kind))?,
            name: row.name,
            description: row.description,
            scale: row
                .scale_id
                .as_deref()
                .map(|id| parse_id("ability_definitions.scale_id", id))
                .transpose()?,
            open_to_players: row.open_to_players,
        })
    }
}

#[derive(sqlx::FromRow)]
struct CharacterAbilityRow {
    ability_id: String,
    rank_id: Option<String>,
    value: Option<i32>,
    note: String,
}

/// Colonnes lues pour construire une [`AbilityDefinition`].
macro_rules! ability_columns {
    () => {
        "id, kind, name, description, scale_id, open_to_players"
    };
}

/// L'échelle désignée est une échelle de la campagne (`Conflict` sinon : elle
/// a pu être supprimée entre la vérification et l'écriture).
async fn check_scale(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    draft: &AbilityDraft,
) -> DbResult<()> {
    let Some(scale) = draft.scale else {
        return Ok(());
    };
    let found: Option<i64> =
        sql::query_scalar("SELECT 1 FROM rank_scales WHERE id = ? AND campaign_id = ?")
            .bind(scale.to_string())
            .bind(campaign.to_string())
            .fetch_optional(&mut *conn)
            .await?;
    found.map(|_| ()).ok_or(DbError::Conflict)
}

/// Reporte les capacités d'un personnage transféré vers celles de même nature
/// et de même nom de la campagne d'arrivée, et la maîtrise vers le rang de
/// même nom de leur échelle ; le reste est abandonné.
pub(crate) async fn carry_abilities_over(
    conn: &mut AnyConnection,
    character: CharacterId,
    from: CampaignId,
    to: CampaignId,
) -> DbResult<()> {
    sql::query(
        "INSERT INTO character_abilities \
             (character_id, ability_id, rank_id, value, note, updated_at) \
         SELECT ca.character_id, target.id, \
                (SELECT r.id FROM ranks r JOIN ranks old ON old.id = ca.rank_id \
                 WHERE r.scale_id = target.scale_id AND lower(r.name) = lower(old.name) \
                 LIMIT 1), \
                ca.value, ca.note, ?1 \
         FROM character_abilities ca \
         JOIN ability_definitions source ON source.id = ca.ability_id \
                                         AND source.campaign_id = ?2 \
         JOIN ability_definitions target ON target.campaign_id = ?3 \
                                         AND target.kind = source.kind \
                                         AND lower(target.name) = lower(source.name) \
         WHERE ca.character_id = ?4",
    )
    .bind(now())
    .bind(from.to_string())
    .bind(to.to_string())
    .bind(character.to_string())
    .execute(&mut *conn)
    .await?;
    sql::query(
        "DELETE FROM character_abilities WHERE character_id = ? \
         AND ability_id IN (SELECT id FROM ability_definitions WHERE campaign_id = ?)",
    )
    .bind(character.to_string())
    .bind(from.to_string())
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Le catalogue de la campagne, par nature puis par nom, lu sur `conn`.
pub(crate) async fn abilities_of(
    conn: &mut AnyConnection,
    campaign: CampaignId,
) -> DbResult<Vec<AbilityDefinition>> {
    let rows: Vec<AbilityRow> = sql::query_as(concat!(
        "SELECT ",
        ability_columns!(),
        " FROM ability_definitions WHERE campaign_id = ?"
    ))
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    let mut catalog = rows
        .into_iter()
        .map(AbilityDefinition::try_from)
        .collect::<DbResult<Vec<_>>>()?;
    sort_catalog(&mut catalog);
    Ok(catalog)
}

/// Les capacités d'un personnage, lues sur `conn`.
pub(crate) async fn character_abilities_of(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    character: CharacterId,
) -> DbResult<Vec<CharacterAbility>> {
    let rows: Vec<CharacterAbilityRow> = sql::query_as(
        "SELECT ca.ability_id, ca.rank_id, ca.value, ca.note \
         FROM character_abilities ca \
         JOIN ability_definitions ad ON ad.id = ca.ability_id \
         WHERE ca.character_id = ? AND ad.campaign_id = ? \
         ORDER BY ad.kind, lower(ad.name), ad.id",
    )
    .bind(character.to_string())
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    rows.into_iter()
        .map(|row| {
            Ok(CharacterAbility {
                ability: parse_id("character_abilities.ability_id", &row.ability_id)?,
                rank: row
                    .rank_id
                    .as_deref()
                    .map(|id| parse_id("character_abilities.rank_id", id))
                    .transpose()?,
                value: row.value,
                note: row.note,
            })
        })
        .collect()
}

impl Database {
    /// Le catalogue de la campagne, par nature puis par nom.
    pub async fn abilities(&self, campaign: CampaignId) -> DbResult<Vec<AbilityDefinition>> {
        let mut conn = self.pool.acquire().await?;
        abilities_of(&mut conn, campaign).await
    }

    /// Nombre de personnages qui possèdent chaque capacité.
    pub async fn ability_usage(&self, campaign: CampaignId) -> DbResult<HashMap<AbilityId, u32>> {
        let rows: Vec<(String, i64)> = sql::query_as(
            "SELECT ca.ability_id, COUNT(*) \
             FROM character_abilities ca JOIN ability_definitions ad ON ad.id = ca.ability_id \
             WHERE ad.campaign_id = ? GROUP BY ca.ability_id",
        )
        .bind(campaign.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|(id, n)| {
                Ok((
                    parse_id("character_abilities.ability_id", &id)?,
                    u32::try_from(n).unwrap_or(u32::MAX),
                ))
            })
            .collect()
    }

    async fn ability(&self, campaign: CampaignId, id: AbilityId) -> DbResult<AbilityDefinition> {
        let row: AbilityRow = sql::query_as(concat!(
            "SELECT ",
            ability_columns!(),
            " FROM ability_definitions WHERE id = ? AND campaign_id = ?"
        ))
        .bind(id.to_string())
        .bind(campaign.to_string())
        .fetch_optional(&self.pool)
        .await?
        .ok_or(DbError::NotFound)?;
        row.try_into()
    }

    /// Ajoute au catalogue une capacité **déjà validée**. `Conflict` si le
    /// catalogue est plein ou si l'échelle n'est pas (ou plus) celle de la
    /// campagne.
    pub async fn create_ability(
        &self,
        campaign: CampaignId,
        draft: &AbilityDraft,
    ) -> DbResult<AbilityDefinition> {
        let id = AbilityId::new();
        let now = now();
        let mut tx = self.pool.begin().await?;
        let count: i64 =
            sql::query_scalar("SELECT COUNT(*) FROM ability_definitions WHERE campaign_id = ?")
                .bind(campaign.to_string())
                .fetch_one(&mut *tx)
                .await?;
        if count >= ABILITIES_MAX as i64 {
            return Err(DbError::Conflict);
        }
        check_scale(&mut tx, campaign, draft).await?;
        sql::query(
            "INSERT INTO ability_definitions \
                 (id, campaign_id, kind, name, description, scale_id, open_to_players, \
                  created_at, updated_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id.to_string())
        .bind(campaign.to_string())
        .bind(draft.kind.code())
        .bind(&draft.name)
        .bind(&draft.description)
        .bind(draft.scale.map(|scale| scale.to_string()))
        .bind(draft.open_to_players)
        .bind(&now)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        self.ability(campaign, id).await
    }

    /// Modifie une capacité **déjà validée**. Si elle change d'échelle, les
    /// personnages perdent leur rang pour elle (il ne veut plus rien dire).
    /// `NotFound` si elle n'est pas de la campagne, `Conflict` si l'échelle
    /// n'en est pas (ou plus).
    pub async fn update_ability(
        &self,
        campaign: CampaignId,
        id: AbilityId,
        draft: &AbilityDraft,
    ) -> DbResult<AbilityDefinition> {
        let mut tx = self.pool.begin().await?;
        let previous: Option<Option<String>> = sql::query_scalar(
            "SELECT scale_id FROM ability_definitions WHERE id = ? AND campaign_id = ?",
        )
        .bind(id.to_string())
        .bind(campaign.to_string())
        .fetch_optional(&mut *tx)
        .await?;
        let previous = previous.ok_or(DbError::NotFound)?;
        check_scale(&mut tx, campaign, draft).await?;
        sql::query(
            "UPDATE ability_definitions SET kind = ?, name = ?, description = ?, scale_id = ?, \
                 open_to_players = ?, updated_at = ? \
             WHERE id = ?",
        )
        .bind(draft.kind.code())
        .bind(&draft.name)
        .bind(&draft.description)
        .bind(draft.scale.map(|scale| scale.to_string()))
        .bind(draft.open_to_players)
        .bind(now())
        .bind(id.to_string())
        .execute(&mut *tx)
        .await?;
        if previous != draft.scale.map(|scale| scale.to_string()) {
            sql::query("UPDATE character_abilities SET rank_id = NULL WHERE ability_id = ?")
                .bind(id.to_string())
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        self.ability(campaign, id).await
    }

    /// Retire une capacité du catalogue, et des personnages qui l'avaient.
    /// Renvoie ce qu'elle était ; `NotFound` si elle n'est pas de la campagne.
    pub async fn delete_ability(
        &self,
        campaign: CampaignId,
        id: AbilityId,
    ) -> DbResult<AbilityDefinition> {
        let definition = self.ability(campaign, id).await?;
        let done = sql::query("DELETE FROM ability_definitions WHERE id = ? AND campaign_id = ?")
            .bind(id.to_string())
            .bind(campaign.to_string())
            .execute(&self.pool)
            .await?;
        if done.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        Ok(definition)
    }

    /// Les capacités d'un personnage. `NotFound` s'il n'est pas de la
    /// campagne.
    pub async fn character_abilities(
        &self,
        campaign: CampaignId,
        character: CharacterId,
    ) -> DbResult<Vec<CharacterAbility>> {
        let mut conn = self.pool.acquire().await?;
        character_of_campaign(&mut conn, campaign, character).await?;
        character_abilities_of(&mut conn, campaign, character).await
    }

    /// Remplace les capacités d'un personnage par une saisie **déjà validée**
    /// et vérifiée contre le catalogue. Une capacité retirée du catalogue
    /// entre-temps est ignorée.
    pub async fn set_character_abilities(
        &self,
        campaign: CampaignId,
        character: CharacterId,
        entries: &[CharacterAbility],
    ) -> DbResult<Vec<CharacterAbility>> {
        let now = now();
        let mut tx = self.pool.begin().await?;
        character_of_campaign(&mut tx, campaign, character).await?;
        sql::query("DELETE FROM character_abilities WHERE character_id = ?")
            .bind(character.to_string())
            .execute(&mut *tx)
            .await?;
        for entry in entries {
            sql::query(
                "INSERT INTO character_abilities \
                     (character_id, ability_id, rank_id, value, note, updated_at) \
                 SELECT ?, id, ?, ?, ?, ? FROM ability_definitions \
                 WHERE id = ? AND campaign_id = ?",
            )
            .bind(character.to_string())
            .bind(entry.rank.map(|id| id.to_string()))
            .bind(entry.value)
            .bind(&entry.note)
            .bind(&now)
            .bind(entry.ability.to_string())
            .bind(campaign.to_string())
            .execute(&mut *tx)
            .await?;
        }
        sql::query("UPDATE characters SET updated_at = ? WHERE id = ?")
            .bind(&now)
            .bind(character.to_string())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        self.character_abilities(campaign, character).await
    }
}
