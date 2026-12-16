//! Inventaire et équipement : emplacements de la campagne, catalogue
//! d'objets, inventaire de chaque personnage.

use std::collections::HashMap;

use jdr_core::inventory::{INVENTORY_MAX, ITEMS_MAX, QUANTITY_MAX, default_slots, sort_items};
use jdr_core::rarity::QUALITIES_MAX;
use jdr_core::{
    AbilityId, CampaignId, CharacterId, EquipmentSlot, EquipmentSlotId, InventoryEntry,
    InventoryEntryDraft, InventoryEntryId, ItemCategory, ItemDefinition, ItemDraft, ItemId,
    ItemPick, ItemVariant, Measure, QualityDraft, QualityId, RarityId, SlotsDraft, StatId,
    StatModifier,
};
use sqlx::AnyConnection;

use crate::assets::{NewImage, delete_image, insert_image, parse_asset_id};
use crate::convert::{corrupt, now, parse_id};
use crate::rarities::{
    insert_quality, matching_rarities, qualities_of, rarities_of, settle_rarities, variants_of,
    write_variants,
};
use crate::sql;
use crate::stats::character_of_campaign;
use crate::trade::{Refund, refund_deposits};
use crate::{Database, DbError, DbResult};

#[derive(sqlx::FromRow)]
struct SlotRow {
    id: String,
    name: String,
    capacity: i64,
}

impl TryFrom<SlotRow> for EquipmentSlot {
    type Error = DbError;

    fn try_from(row: SlotRow) -> DbResult<Self> {
        Ok(Self {
            id: parse_id("equipment_slots.id", &row.id)?,
            name: row.name,
            capacity: u8::try_from(row.capacity)
                .map_err(|_| corrupt("equipment_slots.capacity", row.capacity.to_string()))?,
        })
    }
}

#[derive(sqlx::FromRow)]
struct ItemRow {
    id: String,
    category: String,
    name: String,
    description: String,
    image_id: Option<String>,
    rarity_id: Option<String>,
    weight: Option<i64>,
    value: Option<i64>,
    charges: Option<i64>,
    properties: String,
    effects: String,
    conditions: String,
}

pub(crate) fn measure(context: &'static str, value: Option<i64>) -> DbResult<Option<Measure>> {
    value
        .map(|value| {
            u64::try_from(value)
                .ok()
                .and_then(Measure::from_hundredths)
                .ok_or_else(|| corrupt(context, value.to_string()))
        })
        .transpose()
}

pub(crate) fn hundredths(value: Option<Measure>) -> Option<i64> {
    value.map(|value| i64::try_from(value.hundredths()).unwrap_or(i64::MAX))
}

impl TryFrom<ItemRow> for ItemDefinition {
    type Error = DbError;

    fn try_from(row: ItemRow) -> DbResult<Self> {
        Ok(Self {
            id: parse_id("item_definitions.id", &row.id)?,
            category: ItemCategory::from_code(&row.category)
                .ok_or_else(|| corrupt("item_definitions.category", &row.category))?,
            name: row.name,
            description: row.description,
            image: parse_asset_id("item_definitions.image_id", row.image_id.as_deref())?,
            rarity: parse_id(
                "item_definitions.rarity_id",
                row.rarity_id.as_deref().unwrap_or_default(),
            )?,
            weight: measure("item_definitions.weight", row.weight)?,
            value: measure("item_definitions.value", row.value)?,
            charges: row
                .charges
                .map(|charges| {
                    u32::try_from(charges)
                        .map_err(|_| corrupt("item_definitions.charges", charges.to_string()))
                })
                .transpose()?,
            properties: serde_json::from_str(&row.properties)
                .map_err(|e| corrupt("item_definitions.properties", e.to_string()))?,
            effects: row.effects,
            conditions: row.conditions,
            slots: Vec::new(),
            modifiers: Vec::new(),
            grants: Vec::new(),
            variants: Vec::new(),
        })
    }
}

#[derive(sqlx::FromRow)]
struct EntryRow {
    id: String,
    item_id: String,
    rarity_id: Option<String>,
    quality_id: Option<String>,
    used: i64,
    quantity: i64,
    note: String,
    slot_id: Option<String>,
}

impl TryFrom<EntryRow> for InventoryEntry {
    type Error = DbError;

    fn try_from(row: EntryRow) -> DbResult<Self> {
        Ok(Self {
            id: parse_id("inventory_entries.id", &row.id)?,
            item: parse_id("inventory_entries.item_id", &row.item_id)?,
            rarity: row
                .rarity_id
                .as_deref()
                .map(|id| parse_id("inventory_entries.rarity_id", id))
                .transpose()?,
            quality: row
                .quality_id
                .as_deref()
                .map(|id| parse_id("inventory_entries.quality_id", id))
                .transpose()?,
            used: u32::try_from(row.used)
                .map_err(|_| corrupt("inventory_entries.used", row.used.to_string()))?,
            quantity: u32::try_from(row.quantity)
                .map_err(|_| corrupt("inventory_entries.quantity", row.quantity.to_string()))?,
            note: row.note,
            slot: row
                .slot_id
                .as_deref()
                .map(|id| parse_id("inventory_entries.slot_id", id))
                .transpose()?,
        })
    }
}

pub(crate) async fn slots_of(
    conn: &mut AnyConnection,
    campaign: CampaignId,
) -> DbResult<Vec<EquipmentSlot>> {
    let rows: Vec<SlotRow> = sql::query_as(
        "SELECT id, name, capacity FROM equipment_slots WHERE campaign_id = ? ORDER BY position",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    rows.into_iter().map(EquipmentSlot::try_from).collect()
}

/// Le catalogue de la campagne, par catégorie puis par nom, avec les
/// emplacements, effets, capacités et variantes de chaque objet.
pub(crate) async fn items_of(
    conn: &mut AnyConnection,
    campaign: CampaignId,
) -> DbResult<Vec<ItemDefinition>> {
    let rows: Vec<ItemRow> = sql::query_as(
        "SELECT d.id, d.category, d.name, d.description, d.image_id, \
                COALESCE(d.rarity_id, (SELECT r.id FROM item_rarities r \
                                       WHERE r.campaign_id = d.campaign_id \
                                       ORDER BY r.position, r.id LIMIT 1)) AS rarity_id, \
                d.weight, d.value, d.charges, d.properties, d.effects, d.conditions \
         FROM item_definitions d WHERE d.campaign_id = ?",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    let mut items = rows
        .into_iter()
        .map(ItemDefinition::try_from)
        .collect::<DbResult<Vec<_>>>()?;
    let index: HashMap<ItemId, usize> = items
        .iter()
        .enumerate()
        .map(|(at, item)| (item.id, at))
        .collect();
    let item_at = |raw: &str| -> DbResult<Option<usize>> {
        let id: ItemId = parse_id("item_definitions.id", raw)?;
        Ok(index.get(&id).copied())
    };

    let slots: Vec<(String, String)> = sql::query_as(
        "SELECT x.item_id, x.slot_id FROM item_slots x \
         JOIN equipment_slots s ON s.id = x.slot_id \
         WHERE s.campaign_id = ? ORDER BY s.position",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    for (item, slot) in slots {
        if let Some(at) = item_at(&item)? {
            items[at].slots.push(parse_id("item_slots.slot_id", &slot)?);
        }
    }

    let modifiers: Vec<(String, String, i32, i32)> = sql::query_as(
        "SELECT m.item_id, m.stat_id, m.ranks, m.value FROM item_modifiers m \
         JOIN item_definitions d ON d.id = m.item_id \
         WHERE d.campaign_id = ? ORDER BY m.position",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    for (item, stat, ranks, value) in modifiers {
        if let Some(at) = item_at(&item)? {
            items[at].modifiers.push(StatModifier {
                stat: parse_id("item_modifiers.stat_id", &stat)?,
                ranks,
                value,
            });
        }
    }

    let grants: Vec<(String, String)> = sql::query_as(
        "SELECT g.item_id, g.ability_id FROM item_grants g \
         JOIN item_definitions d ON d.id = g.item_id \
         WHERE d.campaign_id = ? ORDER BY g.position",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    for (item, ability) in grants {
        if let Some(at) = item_at(&item)? {
            items[at]
                .grants
                .push(parse_id("item_grants.ability_id", &ability)?);
        }
    }
    let mut variants = variants_of(conn, campaign).await?;
    for item in &mut items {
        item.variants = variants.remove(&item.id).unwrap_or_default();
    }
    sort_items(&mut items);
    Ok(items)
}

/// L'inventaire d'un personnage, dans son ordre, lu sur `conn`.
pub(crate) async fn inventory_of(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    character: CharacterId,
) -> DbResult<Vec<InventoryEntry>> {
    let rows: Vec<EntryRow> = sql::query_as(
        "SELECT e.id, e.item_id, e.rarity_id, e.quality_id, e.used, e.quantity, e.note, e.slot_id \
         FROM inventory_entries e \
         JOIN item_definitions d ON d.id = e.item_id \
         WHERE e.character_id = ? AND d.campaign_id = ? \
         ORDER BY e.position, e.id",
    )
    .bind(character.to_string())
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    rows.into_iter().map(InventoryEntry::try_from).collect()
}

pub(crate) async fn insert_slot(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    position: usize,
    name: &str,
    capacity: u8,
) -> DbResult<EquipmentSlotId> {
    let id = EquipmentSlotId::new();
    let now = now();
    sql::query(
        "INSERT INTO equipment_slots \
             (id, campaign_id, position, name, capacity, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(campaign.to_string())
    .bind(position as i64)
    .bind(name)
    .bind(i64::from(capacity))
    .bind(&now)
    .bind(&now)
    .execute(&mut *conn)
    .await?;
    Ok(id)
}

/// Donne à une campagne neuve les emplacements par défaut.
pub(crate) async fn seed_default_slots(
    conn: &mut AnyConnection,
    campaign: CampaignId,
) -> DbResult<()> {
    for (position, slot) in default_slots().iter().enumerate() {
        insert_slot(conn, campaign, position, &slot.name, slot.capacity).await?;
    }
    Ok(())
}

/// Remet d'accord les inventaires avec le catalogue, après un changement de
/// l'un ou de l'autre : raretés, charges et emplacements.
pub(crate) async fn settle_inventories(
    conn: &mut AnyConnection,
    campaign: CampaignId,
) -> DbResult<()> {
    settle_rarities(conn, campaign).await?;
    release_misplaced(conn, campaign).await
}

/// Range dans le sac ce qui n'a plus sa place : un objet équipé à un
/// emplacement qu'il n'accepte plus, ou au-delà de la contenance de
/// l'emplacement (les premiers de l'inventaire restent équipés).
async fn release_misplaced(conn: &mut AnyConnection, campaign: CampaignId) -> DbResult<()> {
    sql::query(
        "UPDATE inventory_entries SET slot_id = NULL \
         WHERE slot_id IN (SELECT id FROM equipment_slots WHERE campaign_id = ?1) \
           AND NOT EXISTS (SELECT 1 FROM item_slots x \
                           WHERE x.item_id = inventory_entries.item_id \
                             AND x.slot_id = inventory_entries.slot_id)",
    )
    .bind(campaign.to_string())
    .execute(&mut *conn)
    .await?;
    sql::query(
        "UPDATE inventory_entries SET slot_id = NULL WHERE id IN ( \
             SELECT id FROM ( \
                 SELECT e.id, s.capacity, ROW_NUMBER() OVER ( \
                     PARTITION BY e.character_id, e.slot_id ORDER BY e.position, e.id) AS n \
                 FROM inventory_entries e JOIN equipment_slots s ON s.id = e.slot_id \
                 WHERE s.campaign_id = ?1) \
             WHERE n > capacity)",
    )
    .bind(campaign.to_string())
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Écrit les emplacements, effets, capacités et variantes d'un objet. Ce qui
/// n'est pas (ou plus) de la campagne est ignoré.
async fn write_item_links(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    item: ItemId,
    draft: &ItemDraft,
) -> DbResult<()> {
    for table in [
        "DELETE FROM item_slots WHERE item_id = ?",
        "DELETE FROM item_modifiers WHERE item_id = ?",
        "DELETE FROM item_grants WHERE item_id = ?",
    ] {
        sql::query(table)
            .bind(item.to_string())
            .execute(&mut *conn)
            .await?;
    }
    for slot in &draft.slots {
        sql::query(
            "INSERT INTO item_slots (item_id, slot_id) \
             SELECT ?, id FROM equipment_slots WHERE id = ? AND campaign_id = ?",
        )
        .bind(item.to_string())
        .bind(slot.to_string())
        .bind(campaign.to_string())
        .execute(&mut *conn)
        .await?;
    }
    for (position, modifier) in draft.modifiers.iter().enumerate() {
        sql::query(
            "INSERT INTO item_modifiers (item_id, stat_id, position, ranks, value) \
             SELECT ?, id, ?, ?, ? FROM stat_definitions WHERE id = ? AND campaign_id = ?",
        )
        .bind(item.to_string())
        .bind(position as i64)
        .bind(modifier.ranks)
        .bind(modifier.value)
        .bind(modifier.stat.to_string())
        .bind(campaign.to_string())
        .execute(&mut *conn)
        .await?;
    }
    for (position, ability) in draft.grants.iter().enumerate() {
        sql::query(
            "INSERT INTO item_grants (item_id, ability_id, position) \
             SELECT ?, id, ? FROM ability_definitions WHERE id = ? AND campaign_id = ?",
        )
        .bind(item.to_string())
        .bind(position as i64)
        .bind(ability.to_string())
        .bind(campaign.to_string())
        .execute(&mut *conn)
        .await?;
    }
    write_variants(conn, campaign, item, &draft.variants).await
}

/// Ajoute un objet au catalogue. Sans rareté (ou si elle n'est plus de la
/// campagne), il est de la plus courante.
pub(crate) async fn insert_item(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    id: ItemId,
    draft: &ItemDraft,
) -> DbResult<()> {
    let now = now();
    let properties = serde_json::to_string(&draft.properties)
        .map_err(|e| corrupt("item_definitions.properties", e.to_string()))?;
    sql::query(
        "INSERT INTO item_definitions \
             (id, campaign_id, category, name, description, rarity_id, weight, value, charges, \
              properties, effects, conditions, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, \
                 COALESCE((SELECT id FROM item_rarities WHERE id = ? AND campaign_id = ?), \
                          (SELECT id FROM item_rarities WHERE campaign_id = ? \
                           ORDER BY position, id LIMIT 1)), \
                 ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(campaign.to_string())
    .bind(draft.category.code())
    .bind(&draft.name)
    .bind(&draft.description)
    .bind(draft.rarity.map(|rarity| rarity.to_string()))
    .bind(campaign.to_string())
    .bind(campaign.to_string())
    .bind(hundredths(draft.weight))
    .bind(hundredths(draft.value))
    .bind(draft.charges.map(i64::from))
    .bind(properties)
    .bind(&draft.effects)
    .bind(&draft.conditions)
    .bind(&now)
    .bind(&now)
    .execute(&mut *conn)
    .await?;
    write_item_links(conn, campaign, id, draft).await
}

async fn count_items(conn: &mut AnyConnection, campaign: CampaignId) -> DbResult<usize> {
    let count: i64 =
        sql::query_scalar("SELECT COUNT(*) FROM item_definitions WHERE campaign_id = ?")
            .bind(campaign.to_string())
            .fetch_one(&mut *conn)
            .await?;
    Ok(usize::try_from(count).unwrap_or(usize::MAX))
}

/// Correspondances par nom (sans tenir compte de la casse) entre deux
/// campagnes : `(identifiant de départ, identifiant d'arrivée)`.
async fn matching(
    conn: &mut AnyConnection,
    query: &'static str,
    from: CampaignId,
    to: CampaignId,
) -> DbResult<HashMap<String, String>> {
    let rows: Vec<(String, String)> = sql::query_as(query)
        .bind(from.to_string())
        .bind(to.to_string())
        .fetch_all(&mut *conn)
        .await?;
    Ok(rows.into_iter().collect())
}

/// Reporte l'inventaire d'un personnage transféré : chaque objet devient
/// celui de même catégorie et de même nom de la campagne d'arrivée, ou y est
/// recopié (avec son illustration ; ses emplacements, effets et capacités
/// retrouvés par leur nom). Un objet équipé le reste si l'emplacement de même
/// nom l'accepte. Si le catalogue d'arrivée est plein, les objets qui n'y ont
/// pas d'équivalent sont perdus.
///
/// Une rareté devient celle de même nom, sinon celle qui tient la même place ;
/// un exemplaire d'une rareté où l'objet d'arrivée n'existe pas prend celle de
/// l'objet. Les qualités qui manquent sont recopiées, tant qu'il y a de la
/// place.
pub(crate) async fn carry_inventory_over(
    conn: &mut AnyConnection,
    character: CharacterId,
    from: CampaignId,
    to: CampaignId,
) -> DbResult<()> {
    let rows: Vec<EntryRow> = sql::query_as(
        "SELECT id, item_id, rarity_id, quality_id, used, quantity, note, slot_id \
         FROM inventory_entries \
         WHERE character_id = ? ORDER BY position",
    )
    .bind(character.to_string())
    .fetch_all(&mut *conn)
    .await?;
    if rows.is_empty() {
        return Ok(());
    }
    let entries = rows
        .into_iter()
        .map(InventoryEntry::try_from)
        .collect::<DbResult<Vec<_>>>()?;
    let source = items_of(conn, from).await?;
    let mut target = items_of(conn, to).await?;
    let slots = matching(
        conn,
        "SELECT s.id, t.id FROM equipment_slots s \
         JOIN equipment_slots t ON lower(t.name) = lower(s.name) AND t.campaign_id = ?2 \
         WHERE s.campaign_id = ?1",
        from,
        to,
    )
    .await?;
    let stats = matching(
        conn,
        "SELECT s.id, t.id FROM stat_definitions s \
         JOIN stat_definitions t ON lower(t.name) = lower(s.name) AND t.campaign_id = ?2 \
         WHERE s.campaign_id = ?1",
        from,
        to,
    )
    .await?;
    let abilities = matching(
        conn,
        "SELECT s.id, t.id FROM ability_definitions s \
         JOIN ability_definitions t ON t.kind = s.kind AND lower(t.name) = lower(s.name) \
                                    AND t.campaign_id = ?2 \
         WHERE s.campaign_id = ?1",
        from,
        to,
    )
    .await?;
    let map_slot = |slot: &EquipmentSlotId| -> Option<EquipmentSlotId> {
        slots.get(&slot.to_string())?.parse().ok()
    };

    let map_modifiers = |modifiers: &[StatModifier]| -> Vec<StatModifier> {
        modifiers
            .iter()
            .filter_map(|modifier| {
                let stat: StatId = stats.get(&modifier.stat.to_string())?.parse().ok()?;
                Some(StatModifier { stat, ..*modifier })
            })
            .collect()
    };
    let map_abilities = |grants: &[AbilityId]| -> Vec<AbilityId> {
        grants
            .iter()
            .filter_map(|ability| abilities.get(&ability.to_string())?.parse().ok())
            .collect()
    };
    let rarities = matching_rarities(
        &rarities_of(conn, from).await?,
        &rarities_of(conn, to).await?,
    );

    // Les qualités des exemplaires emportés.
    let known = qualities_of(conn, to).await?;
    let mut quality_count = known.len();
    let mut qualities: HashMap<QualityId, QualityId> = HashMap::new();
    for quality in qualities_of(conn, from).await? {
        if !entries
            .iter()
            .any(|entry| entry.quality == Some(quality.id))
        {
            continue;
        }
        let name = quality.name.to_lowercase();
        if let Some(found) = known.iter().find(|q| q.name.to_lowercase() == name) {
            qualities.insert(quality.id, found.id);
        } else if quality_count < QUALITIES_MAX {
            let mut draft = QualityDraft::from(&quality);
            draft.modifiers = map_modifiers(&quality.modifiers);
            let id = insert_quality(conn, to, quality_count, &draft).await?;
            qualities.insert(quality.id, id);
            quality_count += 1;
        }
    }

    let mut mapped: HashMap<ItemId, Option<ItemId>> = HashMap::new();
    let mut count = target.len();
    for entry in &entries {
        if mapped.contains_key(&entry.item) {
            continue;
        }
        let Some(original) = source.iter().find(|item| item.id == entry.item) else {
            mapped.insert(entry.item, None);
            continue;
        };
        let name = original.name.to_lowercase();
        if let Some(existing) = target
            .iter()
            .find(|item| item.category == original.category && item.name.to_lowercase() == name)
        {
            mapped.insert(entry.item, Some(existing.id));
            continue;
        }
        if count >= ITEMS_MAX {
            mapped.insert(entry.item, None);
            continue;
        }
        let mut draft = original.draft();
        draft.slots = original.slots.iter().filter_map(map_slot).collect();
        draft.modifiers = map_modifiers(&original.modifiers);
        draft.grants = map_abilities(&original.grants);
        draft.rarity = rarities.get(&original.rarity).copied();
        draft.variants = original
            .variants
            .iter()
            .filter_map(|variant| {
                Some(ItemVariant {
                    rarity: *rarities.get(&variant.rarity)?,
                    modifiers: variant.modifiers.as_deref().map(map_modifiers),
                    grants: map_abilities(&variant.grants),
                    ..variant.clone()
                })
            })
            .collect();
        let id = ItemId::new();
        insert_item(conn, to, id, &draft).await?;
        if let Some(image) = original.image {
            let copy = jdr_core::AssetId::new();
            sql::query(
                "INSERT INTO assets \
                     (id, campaign_id, sha256, format, byte_size, width, height, created_at) \
                 SELECT ?, ?, sha256, format, byte_size, width, height, ? \
                 FROM assets WHERE id = ?",
            )
            .bind(copy.to_string())
            .bind(to.to_string())
            .bind(now())
            .bind(image.to_string())
            .execute(&mut *conn)
            .await?;
            sql::query("UPDATE item_definitions SET image_id = ? WHERE id = ?")
                .bind(copy.to_string())
                .bind(id.to_string())
                .execute(&mut *conn)
                .await?;
        }
        target.push(ItemDefinition {
            id,
            image: None,
            category: draft.category,
            name: draft.name,
            slots: draft.slots,
            ..original.clone()
        });
        count += 1;
        mapped.insert(entry.item, Some(id));
    }

    for entry in &entries {
        match mapped.get(&entry.item).copied().flatten() {
            Some(item) => {
                let allowed = target
                    .iter()
                    .find(|candidate| candidate.id == item)
                    .map(|candidate| candidate.slots.clone())
                    .unwrap_or_default();
                let slot = entry
                    .slot
                    .as_ref()
                    .and_then(map_slot)
                    .filter(|slot| allowed.contains(slot));
                let rarity = entry.rarity.and_then(|id| rarities.get(&id));
                let quality = entry.quality.and_then(|id| qualities.get(&id));
                sql::query(
                    "UPDATE inventory_entries \
                     SET item_id = ?, rarity_id = ?, quality_id = ?, slot_id = ? WHERE id = ?",
                )
                .bind(item.to_string())
                .bind(rarity.map(ToString::to_string))
                .bind(quality.map(ToString::to_string))
                .bind(slot.map(|slot| slot.to_string()))
                .bind(entry.id.to_string())
                .execute(&mut *conn)
                .await?;
            }
            None => {
                sql::query("DELETE FROM inventory_entries WHERE id = ?")
                    .bind(entry.id.to_string())
                    .execute(&mut *conn)
                    .await?;
            }
        }
    }
    settle_inventories(conn, to).await
}

/// Met des exemplaires neufs dans le sac d'un personnage (voir
/// [`Database::give_item`]).
pub(crate) async fn add_to_inventory(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    pick: ItemPick,
    character: CharacterId,
    quantity: u32,
) -> DbResult<()> {
    let item = pick.item;
    let now = now();
    character_of_campaign(conn, campaign, character).await?;
    let known = items_of(conn, campaign)
        .await?
        .into_iter()
        .find(|known| known.id == item)
        .ok_or(DbError::NotFound)?;
    // La rareté de l'objet lui-même ne se note pas.
    let rarity: Option<RarityId> = pick.rarity.filter(|rarity| *rarity != known.rarity);
    if rarity.is_some_and(|rarity| !known.exists_at(rarity)) {
        return Err(DbError::NotFound);
    }
    if let Some(quality) = pick.quality
        && !qualities_of(conn, campaign)
            .await?
            .iter()
            .any(|known| known.id == quality)
    {
        return Err(DbError::NotFound);
    }
    let rarity = rarity.map(|rarity| rarity.to_string());
    let quality = pick.quality.map(|quality| quality.to_string());
    let stack: Option<String> = sql::query_scalar(
        "SELECT id FROM inventory_entries \
         WHERE character_id = ? AND item_id = ? AND slot_id IS NULL AND note = '' \
           AND used = 0 AND quantity <= ? AND COALESCE(rarity_id, '') = ? AND COALESCE(quality_id, '') = ? \
         ORDER BY position LIMIT 1",
    )
    .bind(character.to_string())
    .bind(item.to_string())
    .bind(i64::from(QUANTITY_MAX.saturating_sub(quantity)))
    .bind(rarity.clone().unwrap_or_default())
    .bind(quality.clone().unwrap_or_default())
    .fetch_optional(&mut *conn)
    .await?;
    match stack {
        Some(stack) => {
            sql::query(
                "UPDATE inventory_entries SET quantity = quantity + ?, updated_at = ? \
                 WHERE id = ?",
            )
            .bind(i64::from(quantity))
            .bind(&now)
            .bind(stack)
            .execute(&mut *conn)
            .await?;
        }
        None => {
            let count: i64 =
                sql::query_scalar("SELECT COUNT(*) FROM inventory_entries WHERE character_id = ?")
                    .bind(character.to_string())
                    .fetch_one(&mut *conn)
                    .await?;
            if count >= INVENTORY_MAX as i64 {
                return Err(DbError::Conflict);
            }
            sql::query(
                "INSERT INTO inventory_entries \
                     (id, character_id, item_id, rarity_id, quality_id, position, quantity, \
                      note, slot_id, updated_at) \
                 VALUES (?, ?, ?, ?, ?, (SELECT COALESCE(MAX(position) + 1, 0) \
                                   FROM inventory_entries WHERE character_id = ?), \
                         ?, '', NULL, ?)",
            )
            .bind(InventoryEntryId::new().to_string())
            .bind(character.to_string())
            .bind(item.to_string())
            .bind(rarity)
            .bind(quality)
            .bind(character.to_string())
            .bind(i64::from(quantity.min(QUANTITY_MAX)))
            .bind(&now)
            .execute(&mut *conn)
            .await?;
        }
    }
    sql::query("UPDATE characters SET updated_at = ? WHERE id = ?")
        .bind(&now)
        .bind(character.to_string())
        .execute(&mut *conn)
        .await?;
    Ok(())
}

impl Database {
    /// Les emplacements d'équipement de la campagne, dans l'ordre.
    pub async fn equipment_slots(&self, campaign: CampaignId) -> DbResult<Vec<EquipmentSlot>> {
        let mut conn = self.pool.acquire().await?;
        slots_of(&mut conn, campaign).await
    }

    /// Nombre d'objets équipés à chaque emplacement, tous personnages
    /// confondus.
    pub async fn slot_usage(
        &self,
        campaign: CampaignId,
    ) -> DbResult<HashMap<EquipmentSlotId, u32>> {
        let rows: Vec<(String, i64)> = sql::query_as(
            "SELECT e.slot_id, COUNT(*) FROM inventory_entries e \
             JOIN equipment_slots s ON s.id = e.slot_id \
             WHERE s.campaign_id = ? GROUP BY e.slot_id",
        )
        .bind(campaign.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|(id, n)| {
                Ok((
                    parse_id("inventory_entries.slot_id", &id)?,
                    u32::try_from(n).unwrap_or(u32::MAX),
                ))
            })
            .collect()
    }

    /// Remplace les emplacements de la campagne par une saisie **déjà
    /// validée**. Ceux qui manquent sont supprimés (leurs objets retournent
    /// dans le sac) ; une contenance réduite range les objets en trop.
    pub async fn set_equipment_slots(
        &self,
        campaign: CampaignId,
        draft: &SlotsDraft,
    ) -> DbResult<Vec<EquipmentSlot>> {
        let mut tx = self.pool.begin().await?;
        let existing: Vec<String> =
            sql::query_scalar("SELECT id FROM equipment_slots WHERE campaign_id = ?")
                .bind(campaign.to_string())
                .fetch_all(&mut *tx)
                .await?;
        let kept: Vec<String> = draft
            .slots
            .iter()
            .filter_map(|slot| slot.id.map(|id| id.to_string()))
            .filter(|id| existing.contains(id))
            .collect();
        for id in existing.iter().filter(|id| !kept.contains(id)) {
            sql::query("DELETE FROM equipment_slots WHERE id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        for (position, slot) in draft.slots.iter().enumerate() {
            match slot
                .id
                .map(|id| id.to_string())
                .filter(|id| kept.contains(id))
            {
                Some(id) => {
                    sql::query(
                        "UPDATE equipment_slots SET position = ?, name = ?, capacity = ?, \
                             updated_at = ? \
                         WHERE id = ?",
                    )
                    .bind(position as i64)
                    .bind(&slot.name)
                    .bind(i64::from(slot.capacity))
                    .bind(now())
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                }
                None => {
                    insert_slot(&mut tx, campaign, position, &slot.name, slot.capacity).await?;
                }
            }
        }
        release_misplaced(&mut tx, campaign).await?;
        tx.commit().await?;
        self.equipment_slots(campaign).await
    }

    /// Le catalogue de la campagne, par catégorie puis par nom.
    pub async fn items(&self, campaign: CampaignId) -> DbResult<Vec<ItemDefinition>> {
        let mut conn = self.pool.acquire().await?;
        items_of(&mut conn, campaign).await
    }

    /// Nombre de personnages qui possèdent chaque objet.
    pub async fn item_usage(&self, campaign: CampaignId) -> DbResult<HashMap<ItemId, u32>> {
        let rows: Vec<(String, i64)> = sql::query_as(
            "SELECT e.item_id, COUNT(DISTINCT e.character_id) FROM inventory_entries e \
             JOIN item_definitions d ON d.id = e.item_id \
             WHERE d.campaign_id = ? GROUP BY e.item_id",
        )
        .bind(campaign.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|(id, n)| {
                Ok((
                    parse_id("inventory_entries.item_id", &id)?,
                    u32::try_from(n).unwrap_or(u32::MAX),
                ))
            })
            .collect()
    }

    async fn item(&self, campaign: CampaignId, id: ItemId) -> DbResult<ItemDefinition> {
        self.items(campaign)
            .await?
            .into_iter()
            .find(|item| item.id == id)
            .ok_or(DbError::NotFound)
    }

    /// Ajoute au catalogue un objet **déjà validé**. `Conflict` si le
    /// catalogue est plein. Un emplacement, une statistique ou une capacité
    /// supprimés entre-temps sont ignorés.
    pub async fn create_item(
        &self,
        campaign: CampaignId,
        draft: &ItemDraft,
    ) -> DbResult<ItemDefinition> {
        let id = ItemId::new();
        let mut tx = self.pool.begin().await?;
        if count_items(&mut tx, campaign).await? >= ITEMS_MAX {
            return Err(DbError::Conflict);
        }
        insert_item(&mut tx, campaign, id, draft).await?;
        tx.commit().await?;
        self.item(campaign, id).await
    }

    /// Modifie un objet **déjà validé**. S'il ne s'équipe plus à un
    /// emplacement, les personnages qui l'y portaient le rangent dans leur
    /// sac ; s'il n'existe plus à une rareté, leurs exemplaires prennent la
    /// sienne. `NotFound` s'il n'est pas de la campagne.
    pub async fn update_item(
        &self,
        campaign: CampaignId,
        id: ItemId,
        draft: &ItemDraft,
    ) -> DbResult<ItemDefinition> {
        let properties = serde_json::to_string(&draft.properties)
            .map_err(|e| corrupt("item_definitions.properties", e.to_string()))?;
        let mut tx = self.pool.begin().await?;
        let done = sql::query(
            "UPDATE item_definitions SET category = ?, name = ?, description = ?, \
                 rarity_id = COALESCE( \
                     (SELECT r.id FROM item_rarities r WHERE r.id = ? AND r.campaign_id = ?), \
                     rarity_id), \
                 weight = ?, value = ?, charges = ?, properties = ?, effects = ?, \
                 conditions = ?, updated_at = ? \
             WHERE id = ? AND campaign_id = ?",
        )
        .bind(draft.category.code())
        .bind(&draft.name)
        .bind(&draft.description)
        .bind(draft.rarity.map(|rarity| rarity.to_string()))
        .bind(campaign.to_string())
        .bind(hundredths(draft.weight))
        .bind(hundredths(draft.value))
        .bind(draft.charges.map(i64::from))
        .bind(properties)
        .bind(&draft.effects)
        .bind(&draft.conditions)
        .bind(now())
        .bind(id.to_string())
        .bind(campaign.to_string())
        .execute(&mut *tx)
        .await?;
        if done.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        write_item_links(&mut tx, campaign, id, draft).await?;
        settle_inventories(&mut tx, campaign).await?;
        tx.commit().await?;
        self.item(campaign, id).await
    }

    /// Retire un objet du catalogue, des inventaires qui le contenaient, et
    /// son illustration. Renvoie ce qu'il était ; `NotFound` s'il n'est pas de
    /// la campagne.
    pub async fn delete_item(&self, campaign: CampaignId, id: ItemId) -> DbResult<ItemDefinition> {
        let item = self.item(campaign, id).await?;
        let mut tx = self.pool.begin().await?;
        refund_deposits(&mut tx, campaign, Refund::Item(id)).await?;
        sql::query("DELETE FROM item_definitions WHERE id = ? AND campaign_id = ?")
            .bind(id.to_string())
            .bind(campaign.to_string())
            .execute(&mut *tx)
            .await?;
        if let Some(image) = item.image {
            delete_image(&mut tx, image).await?;
        }
        tx.commit().await?;
        Ok(item)
    }

    /// Remplace (ou retire, avec `None`) l'illustration d'un objet.
    pub async fn set_item_image(
        &self,
        campaign: CampaignId,
        id: ItemId,
        image: Option<&NewImage>,
    ) -> DbResult<ItemDefinition> {
        let mut tx = self.pool.begin().await?;
        let previous: Option<Option<String>> = sql::query_scalar(
            "SELECT image_id FROM item_definitions WHERE id = ? AND campaign_id = ?",
        )
        .bind(id.to_string())
        .bind(campaign.to_string())
        .fetch_optional(&mut *tx)
        .await?;
        let Some(previous) = previous else {
            return Err(DbError::NotFound);
        };
        let stored = match image {
            Some(image) => Some(insert_image(&mut tx, campaign, image).await?),
            None => None,
        };
        sql::query("UPDATE item_definitions SET image_id = ?, updated_at = ? WHERE id = ?")
            .bind(stored.map(|id| id.to_string()))
            .bind(now())
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        if let Some(previous) = parse_asset_id("item_definitions.image_id", previous.as_deref())? {
            delete_image(&mut tx, previous).await?;
        }
        tx.commit().await?;
        self.item(campaign, id).await
    }

    /// L'inventaire d'un personnage, dans son ordre. `NotFound` s'il n'est pas
    /// de la campagne.
    pub async fn inventory(
        &self,
        campaign: CampaignId,
        character: CharacterId,
    ) -> DbResult<Vec<InventoryEntry>> {
        let mut conn = self.pool.acquire().await?;
        character_of_campaign(&mut conn, campaign, character).await?;
        inventory_of(&mut conn, campaign, character).await
    }

    /// Remplace l'inventaire d'un personnage par une saisie **déjà validée**
    /// et vérifiée contre le catalogue et les emplacements. Les entrées
    /// gardent leur identifiant ; un objet retiré du catalogue entre-temps est
    /// ignoré, un emplacement supprimé laisse l'objet dans le sac, une rareté
    /// ou une qualité supprimée laisse un exemplaire ordinaire.
    pub async fn set_inventory(
        &self,
        campaign: CampaignId,
        character: CharacterId,
        entries: &[InventoryEntryDraft],
    ) -> DbResult<Vec<InventoryEntry>> {
        let now = now();
        let mut tx = self.pool.begin().await?;
        character_of_campaign(&mut tx, campaign, character).await?;
        let existing: Vec<String> =
            sql::query_scalar("SELECT id FROM inventory_entries WHERE character_id = ?")
                .bind(character.to_string())
                .fetch_all(&mut *tx)
                .await?;
        sql::query("DELETE FROM inventory_entries WHERE character_id = ?")
            .bind(character.to_string())
            .execute(&mut *tx)
            .await?;
        for (position, entry) in entries.iter().enumerate() {
            let id = entry
                .id
                .filter(|id| existing.contains(&id.to_string()))
                .unwrap_or_else(InventoryEntryId::new);
            sql::query(
                "INSERT INTO inventory_entries \
                     (id, character_id, item_id, position, quantity, used, note, rarity_id, \
                      quality_id, slot_id, updated_at) \
                 SELECT ?, ?, d.id, ?, ?, ?, ?, \
                        (SELECT r.id FROM item_rarities r WHERE r.id = ? AND r.campaign_id = ?), \
                        (SELECT q.id FROM item_qualities q WHERE q.id = ? AND q.campaign_id = ?), \
                        (SELECT s.id FROM equipment_slots s WHERE s.id = ? AND s.campaign_id = ?), ? \
                 FROM item_definitions d WHERE d.id = ? AND d.campaign_id = ?",
            )
            .bind(id.to_string())
            .bind(character.to_string())
            .bind(position as i64)
            .bind(i64::from(entry.quantity))
            .bind(i64::from(entry.used))
            .bind(&entry.note)
            .bind(entry.rarity.map(|rarity| rarity.to_string()))
            .bind(campaign.to_string())
            .bind(entry.quality.map(|quality| quality.to_string()))
            .bind(campaign.to_string())
            .bind(entry.slot.map(|slot| slot.to_string()))
            .bind(campaign.to_string())
            .bind(&now)
            .bind(entry.item.to_string())
            .bind(campaign.to_string())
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

    /// Donne des exemplaires d'un objet à un personnage : ils rejoignent une
    /// pile d'exemplaires identiques (rareté, qualité, charges intactes)
    /// rangée dans le sac et sans note, ou une nouvelle entrée en fin
    /// d'inventaire. `NotFound` si l'objet (à cette rareté), la qualité ou le
    /// personnage n'est pas de la campagne, `Conflict` si l'inventaire est
    /// plein.
    pub async fn give_item(
        &self,
        campaign: CampaignId,
        pick: ItemPick,
        character: CharacterId,
        quantity: u32,
    ) -> DbResult<Vec<InventoryEntry>> {
        let mut tx = self.pool.begin().await?;
        add_to_inventory(&mut tx, campaign, pick, character, quantity).await?;
        tx.commit().await?;
        self.inventory(campaign, character).await
    }
}
