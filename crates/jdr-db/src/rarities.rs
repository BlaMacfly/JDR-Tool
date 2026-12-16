//! Raretés de la campagne, variantes des objets, qualités d'exemplaire et
//! charges.

use std::collections::{HashMap, HashSet};

use jdr_core::inventory::INVENTORY_MAX;
use jdr_core::rarity::default_rarities;
use jdr_core::{
    CampaignId, CharacterId, InventoryEntry, InventoryEntryId, ItemId, ItemQuality, ItemVariant,
    Measure, QualitiesDraft, QualityDraft, QualityId, RaritiesDraft, Rarity, RarityDraft, RarityId,
    StatModifier,
};
use sqlx::AnyConnection;

use crate::convert::{corrupt, now, parse_id};
use crate::inventory::{hundredths, measure, settle_inventories};
use crate::sql::{self, Flag};
use crate::stats::character_of_campaign;
use crate::{Database, DbError, DbResult};

/// Un multiplicateur, en centièmes.
fn factor(context: &'static str, value: i64) -> DbResult<Measure> {
    measure(context, Some(value))?.ok_or_else(|| corrupt(context, value.to_string()))
}

#[derive(sqlx::FromRow)]
struct RarityRow {
    id: String,
    name: String,
    color: String,
    effects_factor: i64,
    price_factor: i64,
    frequency: i64,
}

impl TryFrom<RarityRow> for Rarity {
    type Error = DbError;

    fn try_from(row: RarityRow) -> DbResult<Self> {
        Ok(Self {
            id: parse_id("item_rarities.id", &row.id)?,
            name: row.name,
            color: row.color,
            effects: factor("item_rarities.effects_factor", row.effects_factor)?,
            price: factor("item_rarities.price_factor", row.price_factor)?,
            frequency: u32::try_from(row.frequency)
                .map_err(|_| corrupt("item_rarities.frequency", row.frequency.to_string()))?,
        })
    }
}

#[derive(sqlx::FromRow)]
struct QualityRow {
    id: String,
    name: String,
    color: String,
    description: String,
    effects_factor: i64,
    price_factor: i64,
}

impl TryFrom<QualityRow> for ItemQuality {
    type Error = DbError;

    fn try_from(row: QualityRow) -> DbResult<Self> {
        Ok(Self {
            id: parse_id("item_qualities.id", &row.id)?,
            name: row.name,
            color: row.color,
            description: row.description,
            effects: factor("item_qualities.effects_factor", row.effects_factor)?,
            price: factor("item_qualities.price_factor", row.price_factor)?,
            modifiers: Vec::new(),
        })
    }
}

/// Les raretés de la campagne, de la plus courante à la plus rare.
pub(crate) async fn rarities_of(
    conn: &mut AnyConnection,
    campaign: CampaignId,
) -> DbResult<Vec<Rarity>> {
    let rows: Vec<RarityRow> = sql::query_as(
        "SELECT id, name, color, effects_factor, price_factor, frequency FROM item_rarities \
         WHERE campaign_id = ? ORDER BY position, id",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    rows.into_iter().map(Rarity::try_from).collect()
}

/// Les qualités d'exemplaire de la campagne, dans l'ordre.
pub(crate) async fn qualities_of(
    conn: &mut AnyConnection,
    campaign: CampaignId,
) -> DbResult<Vec<ItemQuality>> {
    let rows: Vec<QualityRow> = sql::query_as(
        "SELECT id, name, color, description, effects_factor, price_factor FROM item_qualities \
         WHERE campaign_id = ? ORDER BY position, id",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    let mut qualities = rows
        .into_iter()
        .map(ItemQuality::try_from)
        .collect::<DbResult<Vec<_>>>()?;
    let modifiers: Vec<(String, String, i32, i32)> = sql::query_as(
        "SELECT m.quality_id, m.stat_id, m.ranks, m.value FROM quality_modifiers m \
         JOIN item_qualities q ON q.id = m.quality_id \
         WHERE q.campaign_id = ? ORDER BY m.position",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    for (quality, stat, ranks, value) in modifiers {
        let id: QualityId = parse_id("quality_modifiers.quality_id", &quality)?;
        if let Some(quality) = qualities.iter_mut().find(|quality| quality.id == id) {
            quality.modifiers.push(StatModifier {
                stat: parse_id("quality_modifiers.stat_id", &stat)?,
                ranks,
                value,
            });
        }
    }
    Ok(qualities)
}

/// Les variantes de chaque objet, de la plus courante à la plus rare.
pub(crate) async fn variants_of(
    conn: &mut AnyConnection,
    campaign: CampaignId,
) -> DbResult<HashMap<ItemId, Vec<ItemVariant>>> {
    let rows: Vec<(String, String, String, Option<i64>, String, Flag)> = sql::query_as(
        "SELECT v.item_id, v.rarity_id, v.name, v.value, v.effects, v.fixed_modifiers \
         FROM item_variants v JOIN item_rarities r ON r.id = v.rarity_id \
         WHERE r.campaign_id = ? ORDER BY r.position, r.id",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    let mut variants: HashMap<ItemId, Vec<ItemVariant>> = HashMap::new();
    if rows.is_empty() {
        return Ok(variants);
    }
    for (item, rarity, name, value, effects, fixed) in rows {
        variants
            .entry(parse_id("item_variants.item_id", &item)?)
            .or_default()
            .push(ItemVariant {
                rarity: parse_id("item_variants.rarity_id", &rarity)?,
                name,
                value: measure("item_variants.value", value)?,
                effects,
                modifiers: fixed.0.then(Vec::new),
                grants: Vec::new(),
            });
    }
    let mut variant = |item: &str, rarity: &str, change: &mut dyn FnMut(&mut ItemVariant)| {
        let item: ItemId = parse_id("item_variants.item_id", item)?;
        let rarity: RarityId = parse_id("item_variants.rarity_id", rarity)?;
        if let Some(found) = variants
            .get_mut(&item)
            .and_then(|list| list.iter_mut().find(|variant| variant.rarity == rarity))
        {
            change(found);
        }
        DbResult::Ok(())
    };
    let modifiers: Vec<(String, String, String, i32, i32)> = sql::query_as(
        "SELECT m.item_id, m.rarity_id, m.stat_id, m.ranks, m.value FROM variant_modifiers m \
         JOIN item_rarities r ON r.id = m.rarity_id \
         WHERE r.campaign_id = ? ORDER BY m.position",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    for (item, rarity, stat, ranks, value) in modifiers {
        let stat = parse_id("variant_modifiers.stat_id", &stat)?;
        variant(&item, &rarity, &mut |found| {
            if let Some(list) = &mut found.modifiers {
                list.push(StatModifier { stat, ranks, value });
            }
        })?;
    }
    let grants: Vec<(String, String, String)> = sql::query_as(
        "SELECT g.item_id, g.rarity_id, g.ability_id FROM variant_grants g \
         JOIN item_rarities r ON r.id = g.rarity_id \
         WHERE r.campaign_id = ? ORDER BY g.position",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    for (item, rarity, ability) in grants {
        let ability = parse_id("variant_grants.ability_id", &ability)?;
        variant(&item, &rarity, &mut |found| found.grants.push(ability))?;
    }
    Ok(variants)
}

/// Remplace les variantes d'un objet. Une rareté, une statistique ou une
/// capacité qui n'est pas (ou plus) de la campagne est ignorée, comme une
/// rareté répétée.
pub(crate) async fn write_variants(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    item: ItemId,
    variants: &[ItemVariant],
) -> DbResult<()> {
    sql::query("DELETE FROM item_variants WHERE item_id = ?")
        .bind(item.to_string())
        .execute(&mut *conn)
        .await?;
    let mut seen = HashSet::new();
    for variant in variants {
        if !seen.insert(variant.rarity) {
            continue;
        }
        let done = sql::query(
            "INSERT INTO item_variants (item_id, rarity_id, name, value, effects, fixed_modifiers) \
             SELECT ?, id, ?, ?, ?, ? FROM item_rarities WHERE id = ? AND campaign_id = ?",
        )
        .bind(item.to_string())
        .bind(&variant.name)
        .bind(hundredths(variant.value))
        .bind(&variant.effects)
        .bind(variant.modifiers.is_some())
        .bind(variant.rarity.to_string())
        .bind(campaign.to_string())
        .execute(&mut *conn)
        .await?;
        if done.rows_affected() == 0 {
            continue;
        }
        for (position, modifier) in variant.modifiers.iter().flatten().enumerate() {
            sql::query(
                "INSERT INTO variant_modifiers \
                     (item_id, rarity_id, stat_id, position, ranks, value) \
                 SELECT ?, ?, id, ?, ?, ? FROM stat_definitions WHERE id = ? AND campaign_id = ?",
            )
            .bind(item.to_string())
            .bind(variant.rarity.to_string())
            .bind(position as i64)
            .bind(modifier.ranks)
            .bind(modifier.value)
            .bind(modifier.stat.to_string())
            .bind(campaign.to_string())
            .execute(&mut *conn)
            .await?;
        }
        for (position, ability) in variant.grants.iter().enumerate() {
            sql::query(
                "INSERT INTO variant_grants (item_id, rarity_id, ability_id, position) \
                 SELECT ?, ?, id, ? FROM ability_definitions WHERE id = ? AND campaign_id = ?",
            )
            .bind(item.to_string())
            .bind(variant.rarity.to_string())
            .bind(position as i64)
            .bind(ability.to_string())
            .bind(campaign.to_string())
            .execute(&mut *conn)
            .await?;
        }
    }
    Ok(())
}

pub(crate) async fn insert_rarity(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    position: usize,
    draft: &RarityDraft,
) -> DbResult<RarityId> {
    let id = RarityId::new();
    sql::query(
        "INSERT INTO item_rarities \
             (id, campaign_id, position, name, color, effects_factor, price_factor, frequency) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(campaign.to_string())
    .bind(position as i64)
    .bind(&draft.name)
    .bind(&draft.color)
    .bind(hundredths(Some(draft.effects)))
    .bind(hundredths(Some(draft.price)))
    .bind(i64::from(draft.frequency))
    .execute(&mut *conn)
    .await?;
    Ok(id)
}

/// Donne à une campagne neuve les raretés par défaut.
pub(crate) async fn seed_default_rarities(
    conn: &mut AnyConnection,
    campaign: CampaignId,
) -> DbResult<()> {
    for (position, rarity) in default_rarities().iter().enumerate() {
        insert_rarity(conn, campaign, position, rarity).await?;
    }
    Ok(())
}

/// Écrit les raretés dans cet ordre.
pub(crate) async fn order_rarities(conn: &mut AnyConnection, order: &[RarityId]) -> DbResult<()> {
    for (position, id) in order.iter().enumerate() {
        sql::query("UPDATE item_rarities SET position = ? WHERE id = ?")
            .bind(position as i64)
            .bind(id.to_string())
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

async fn write_quality_modifiers(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    quality: &str,
    modifiers: &[StatModifier],
) -> DbResult<()> {
    sql::query("DELETE FROM quality_modifiers WHERE quality_id = ?")
        .bind(quality)
        .execute(&mut *conn)
        .await?;
    for (position, modifier) in modifiers.iter().enumerate() {
        sql::query(
            "INSERT INTO quality_modifiers (quality_id, stat_id, position, ranks, value) \
             SELECT ?, id, ?, ?, ? FROM stat_definitions WHERE id = ? AND campaign_id = ?",
        )
        .bind(quality)
        .bind(position as i64)
        .bind(modifier.ranks)
        .bind(modifier.value)
        .bind(modifier.stat.to_string())
        .bind(campaign.to_string())
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

pub(crate) async fn insert_quality(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    position: usize,
    draft: &QualityDraft,
) -> DbResult<QualityId> {
    let id = QualityId::new();
    sql::query(
        "INSERT INTO item_qualities \
             (id, campaign_id, position, name, color, description, effects_factor, price_factor) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(campaign.to_string())
    .bind(position as i64)
    .bind(&draft.name)
    .bind(&draft.color)
    .bind(&draft.description)
    .bind(hundredths(Some(draft.effects)))
    .bind(hundredths(Some(draft.price)))
    .execute(&mut *conn)
    .await?;
    write_quality_modifiers(conn, campaign, &id.to_string(), &draft.modifiers).await?;
    Ok(id)
}

/// La rareté de `to` qui correspond à chacune de `from` : celle de même nom,
/// sinon celle qui tient la même place (ou la plus rare).
pub(crate) fn matching_rarities(from: &[Rarity], to: &[Rarity]) -> HashMap<RarityId, RarityId> {
    from.iter()
        .enumerate()
        .filter_map(|(place, rarity)| {
            let name = rarity.name.to_lowercase();
            let found = to
                .iter()
                .find(|other| other.name.to_lowercase() == name)
                .or_else(|| to.get(place.min(to.len().checked_sub(1)?)))?;
            Some((rarity.id, found.id))
        })
        .collect()
}

/// Remet d'accord objets, variantes et exemplaires après un changement :
/// un objet sans rareté prend la plus courante, une variante égale à la
/// rareté de base disparaît, un exemplaire d'une rareté où l'objet n'existe
/// pas revient à celle de l'objet, et aucun n'a dépensé plus de charges que
/// l'objet n'en a.
pub(crate) async fn settle_rarities(
    conn: &mut AnyConnection,
    campaign: CampaignId,
) -> DbResult<()> {
    for statement in [
        "UPDATE item_definitions SET rarity_id = ( \
             SELECT r.id FROM item_rarities r WHERE r.campaign_id = ?1 \
             ORDER BY r.position, r.id LIMIT 1) \
         WHERE campaign_id = ?1 AND rarity_id IS NULL",
        "DELETE FROM item_variants WHERE EXISTS ( \
             SELECT 1 FROM item_definitions d \
             WHERE d.id = item_variants.item_id AND d.campaign_id = ?1 \
               AND d.rarity_id = item_variants.rarity_id)",
        "UPDATE inventory_entries SET rarity_id = NULL \
         WHERE rarity_id IS NOT NULL \
           AND item_id IN (SELECT id FROM item_definitions WHERE campaign_id = ?1) \
           AND NOT EXISTS (SELECT 1 FROM item_variants v \
                           WHERE v.item_id = inventory_entries.item_id \
                             AND v.rarity_id = inventory_entries.rarity_id)",
        "UPDATE stall_stock SET rarity_id = NULL \
         WHERE rarity_id IS NOT NULL \
           AND item_id IN (SELECT id FROM item_definitions WHERE campaign_id = ?1) \
           AND NOT EXISTS (SELECT 1 FROM item_variants v \
                           WHERE v.item_id = stall_stock.item_id \
                             AND v.rarity_id = stall_stock.rarity_id)",
        "UPDATE inventory_entries SET used = COALESCE( \
             (SELECT d.charges FROM item_definitions d WHERE d.id = inventory_entries.item_id), 0) \
         WHERE item_id IN (SELECT id FROM item_definitions WHERE campaign_id = ?1) \
           AND used > COALESCE( \
             (SELECT d.charges FROM item_definitions d WHERE d.id = inventory_entries.item_id), 0)",
    ] {
        sql::query(statement)
            .bind(campaign.to_string())
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// Les identifiants d'une liste de la campagne, et ceux que garde une saisie.
async fn kept_ids(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    query: &'static str,
    drafted: impl Iterator<Item = Option<String>>,
) -> DbResult<(Vec<String>, HashSet<String>)> {
    let existing: Vec<String> = sql::query_scalar(query)
        .bind(campaign.to_string())
        .fetch_all(&mut *conn)
        .await?;
    let kept = drafted
        .flatten()
        .filter(|id| existing.contains(id))
        .collect();
    Ok((existing, kept))
}

impl Database {
    /// Les raretés de la campagne, de la plus courante à la plus rare.
    pub async fn rarities(&self, campaign: CampaignId) -> DbResult<Vec<Rarity>> {
        let mut conn = self.pool.acquire().await?;
        rarities_of(&mut conn, campaign).await
    }

    /// Remplace les raretés de la campagne par une saisie **déjà validée**.
    /// Les objets d'une rareté supprimée deviennent de la plus courante ; ses
    /// variantes disparaissent et leurs exemplaires reviennent à l'objet de
    /// base.
    pub async fn set_rarities(
        &self,
        campaign: CampaignId,
        draft: &RaritiesDraft,
    ) -> DbResult<Vec<Rarity>> {
        let mut tx = self.pool.begin().await?;
        let (existing, kept) = kept_ids(
            &mut tx,
            campaign,
            "SELECT id FROM item_rarities WHERE campaign_id = ? ORDER BY position, id",
            draft.rarities.iter().map(|r| r.id.map(|id| id.to_string())),
        )
        .await?;
        for (place, id) in existing.iter().enumerate() {
            if kept.contains(id) {
                continue;
            }
            // Un étal plafonné à cette rareté descend à la précédente : sans
            // plafond, il se mettrait à vendre bien plus rare.
            let below = existing[..place]
                .iter()
                .rev()
                .chain(&existing[place..])
                .find(|id| kept.contains(*id));
            sql::query("UPDATE stalls SET max_rarity_id = ? WHERE max_rarity_id = ?")
                .bind(below)
                .bind(id)
                .execute(&mut *tx)
                .await?;
            sql::query("DELETE FROM item_rarities WHERE id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        for (position, rarity) in draft.rarities.iter().enumerate() {
            let id = rarity.id.map(|id| id.to_string());
            match id.filter(|id| kept.contains(id)) {
                Some(id) => {
                    sql::query(
                        "UPDATE item_rarities SET position = ?, name = ?, color = ?, \
                             effects_factor = ?, price_factor = ?, frequency = ? \
                         WHERE id = ?",
                    )
                    .bind(position as i64)
                    .bind(&rarity.name)
                    .bind(&rarity.color)
                    .bind(hundredths(Some(rarity.effects)))
                    .bind(hundredths(Some(rarity.price)))
                    .bind(i64::from(rarity.frequency))
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                }
                None => {
                    insert_rarity(&mut tx, campaign, position, rarity).await?;
                }
            }
        }
        settle_rarities(&mut tx, campaign).await?;
        tx.commit().await?;
        self.rarities(campaign).await
    }

    /// Les qualités d'exemplaire de la campagne, dans l'ordre.
    pub async fn item_qualities(&self, campaign: CampaignId) -> DbResult<Vec<ItemQuality>> {
        let mut conn = self.pool.acquire().await?;
        qualities_of(&mut conn, campaign).await
    }

    /// Nombre de personnages qui ont au moins un exemplaire de chaque qualité.
    pub async fn quality_usage(&self, campaign: CampaignId) -> DbResult<HashMap<QualityId, u32>> {
        let rows: Vec<(String, i64)> = sql::query_as(
            "SELECT e.quality_id, COUNT(DISTINCT e.character_id) FROM inventory_entries e \
             JOIN item_qualities q ON q.id = e.quality_id \
             WHERE q.campaign_id = ? GROUP BY e.quality_id",
        )
        .bind(campaign.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|(id, n)| {
                Ok((
                    parse_id("inventory_entries.quality_id", &id)?,
                    u32::try_from(n).unwrap_or(u32::MAX),
                ))
            })
            .collect()
    }

    /// Remplace les qualités de la campagne par une saisie **déjà validée**.
    /// Les exemplaires d'une qualité supprimée redeviennent ordinaires.
    pub async fn set_item_qualities(
        &self,
        campaign: CampaignId,
        draft: &QualitiesDraft,
    ) -> DbResult<Vec<ItemQuality>> {
        let mut tx = self.pool.begin().await?;
        let (existing, kept) = kept_ids(
            &mut tx,
            campaign,
            "SELECT id FROM item_qualities WHERE campaign_id = ?",
            draft
                .qualities
                .iter()
                .map(|q| q.id.map(|id| id.to_string())),
        )
        .await?;
        for id in existing.iter().filter(|id| !kept.contains(*id)) {
            sql::query("DELETE FROM item_qualities WHERE id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        for (position, quality) in draft.qualities.iter().enumerate() {
            let id = quality.id.map(|id| id.to_string());
            match id.filter(|id| kept.contains(id)) {
                Some(id) => {
                    sql::query(
                        "UPDATE item_qualities SET position = ?, name = ?, color = ?, \
                             description = ?, effects_factor = ?, price_factor = ? \
                         WHERE id = ?",
                    )
                    .bind(position as i64)
                    .bind(&quality.name)
                    .bind(&quality.color)
                    .bind(&quality.description)
                    .bind(hundredths(Some(quality.effects)))
                    .bind(hundredths(Some(quality.price)))
                    .bind(&id)
                    .execute(&mut *tx)
                    .await?;
                    write_quality_modifiers(&mut tx, campaign, &id, &quality.modifiers).await?;
                }
                None => {
                    insert_quality(&mut tx, campaign, position, quality).await?;
                }
            }
        }
        tx.commit().await?;
        self.item_qualities(campaign).await
    }

    /// Dépense une charge d'un exemplaire. Pris dans une pile, il s'en
    /// sépare : l'entrée (et son emplacement) reste à celui qui sert, les
    /// autres passent dans une entrée juste après, dans le sac. `NotFound` si
    /// l'entrée n'est pas à ce personnage ; `Conflict` s'il ne reste pas de
    /// charge, ou pas de place pour séparer la pile.
    pub async fn use_item_charge(
        &self,
        campaign: CampaignId,
        character: CharacterId,
        entry: InventoryEntryId,
    ) -> DbResult<Vec<InventoryEntry>> {
        let now = now();
        let mut tx = self.pool.begin().await?;
        character_of_campaign(&mut tx, campaign, character).await?;
        let row: Option<(i64, i64, i64, Option<i64>)> = sql::query_as(
            "SELECT e.quantity, e.used, e.position, d.charges FROM inventory_entries e \
             JOIN item_definitions d ON d.id = e.item_id \
             WHERE e.id = ? AND e.character_id = ?",
        )
        .bind(entry.to_string())
        .bind(character.to_string())
        .fetch_optional(&mut *tx)
        .await?;
        let (quantity, used, position, charges) = row.ok_or(DbError::NotFound)?;
        if used >= charges.unwrap_or(0) {
            return Err(DbError::Conflict);
        }
        // La pile a pu changer entre la lecture et l'écriture.
        let done = sql::query(
            "UPDATE inventory_entries SET quantity = 1, used = used + 1, updated_at = ? \
             WHERE id = ? AND quantity = ? AND used = ?",
        )
        .bind(&now)
        .bind(entry.to_string())
        .bind(quantity)
        .bind(used)
        .execute(&mut *tx)
        .await?;
        if done.rows_affected() == 0 {
            return Err(DbError::Conflict);
        }
        if quantity > 1 {
            let count: i64 =
                sql::query_scalar("SELECT COUNT(*) FROM inventory_entries WHERE character_id = ?")
                    .bind(character.to_string())
                    .fetch_one(&mut *tx)
                    .await?;
            if count >= INVENTORY_MAX as i64 {
                return Err(DbError::Conflict);
            }
            sql::query(
                "UPDATE inventory_entries SET position = position + 1 \
                 WHERE character_id = ? AND position > ?",
            )
            .bind(character.to_string())
            .bind(position)
            .execute(&mut *tx)
            .await?;
            sql::query(
                "INSERT INTO inventory_entries \
                     (id, character_id, item_id, rarity_id, quality_id, used, position, quantity, \
                      note, slot_id, updated_at) \
                 SELECT ?, character_id, item_id, rarity_id, quality_id, ?, ?, ?, note, NULL, ? \
                 FROM inventory_entries WHERE id = ?",
            )
            .bind(InventoryEntryId::new().to_string())
            .bind(used)
            .bind(position + 1)
            .bind(quantity - 1)
            .bind(&now)
            .bind(entry.to_string())
            .execute(&mut *tx)
            .await?;
        }
        settle_inventories(&mut tx, campaign).await?;
        sql::query("UPDATE characters SET updated_at = ? WHERE id = ?")
            .bind(&now)
            .bind(character.to_string())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        self.inventory(campaign, character).await
    }
}
