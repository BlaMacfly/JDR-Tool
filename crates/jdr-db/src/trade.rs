//! Monnaies, bourses et étals des marchands.
//!
//! Chaque affaire (achat, vente, réservation) tient dans une transaction qui
//! commence par écrire dans l'étal puis dans la fiche de l'acheteur : deux
//! joueurs qui veulent le même objet passent l'un après l'autre, et le second
//! trouve le stock à jour. Prix, fonds et stock sont lus dans la transaction ;
//! un refus n'écrit rien.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use jdr_core::export::{ExportedCharacter, ExportedRules};
use jdr_core::export_trade::ExportedStall;
use jdr_core::inventory::QUANTITY_MAX;
use jdr_core::trade::{STOCK_MAX, convert_coins, default_currencies, draw_stock};
use jdr_core::{
    CampaignId, CharacterId, Coinage, CurrenciesDraft, Currency, CurrencyDraft, CurrencyId,
    InventoryEntryId, ItemCategory, ItemDefinition, ItemPick, ItemQuality, ItemRules, Measure,
    Purse, Rarity, Reservation, Stall, StallOffer, StallSettings, StockDraft, StockId, StockLine,
    TradeRefusal, UserId,
};
use sqlx::AnyConnection;

use crate::convert::{corrupt, format_timestamp, now, parse_id, parse_optional_timestamp};
use crate::export::{ImportedRules, imported};
use crate::inventory::{add_to_inventory, hundredths, inventory_of, items_of, measure};
use crate::rarities::{qualities_of, rarities_of};
use crate::sql::{self, Flag};
use crate::stats::character_of_campaign;
use crate::{Database, DbError, DbResult};

/// Pourquoi une affaire a échoué.
#[derive(Debug, thiserror::Error)]
pub enum TradeError {
    /// Les règles s'y opposent ; rien n'a changé.
    #[error(transparent)]
    Refused(#[from] TradeRefusal),
    #[error(transparent)]
    Db(#[from] DbError),
}

impl From<sqlx::Error> for TradeError {
    fn from(error: sqlx::Error) -> Self {
        Self::Db(error.into())
    }
}

pub type TradeResult<T> = Result<T, TradeError>;

/// Qui fait affaire : le MJ, avec n'importe quel étal et n'importe quel
/// personnage, ou un joueur, avec les siens et les étals qui lui sont ouverts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trader {
    GameMaster,
    Player(UserId),
}

/// Ce qui vient d'être conclu, pour l'historique.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    pub merchant: String,
    pub character: String,
    /// « Épée longue (Rare) ×2 ».
    pub goods: String,
    /// « 12 po 5 pa ».
    pub amount: String,
}

#[derive(sqlx::FromRow)]
struct CurrencyRow {
    id: String,
    name: String,
    symbol: String,
    value: Option<i64>,
}

pub(crate) async fn currencies_of(
    conn: &mut AnyConnection,
    campaign: CampaignId,
) -> DbResult<Vec<Currency>> {
    let rows: Vec<CurrencyRow> = sql::query_as(
        "SELECT id, name, symbol, value FROM currencies WHERE campaign_id = ? \
         ORDER BY position, id",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    rows.into_iter()
        .map(|row| {
            Ok(Currency {
                id: parse_id("currencies.id", &row.id)?,
                name: row.name,
                symbol: row.symbol,
                value: measure("currencies.value", row.value)?,
            })
        })
        .collect()
}

pub(crate) async fn insert_currency(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    position: usize,
    draft: &CurrencyDraft,
) -> DbResult<CurrencyId> {
    let id = CurrencyId::new();
    sql::query(
        "INSERT INTO currencies (id, campaign_id, position, name, symbol, value) \
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(campaign.to_string())
    .bind(position as i64)
    .bind(&draft.name)
    .bind(&draft.symbol)
    .bind(hundredths(draft.value))
    .execute(&mut *conn)
    .await?;
    Ok(id)
}

/// Donne à une campagne neuve les monnaies par défaut.
pub(crate) async fn seed_default_currencies(
    conn: &mut AnyConnection,
    campaign: CampaignId,
) -> DbResult<()> {
    for (position, currency) in default_currencies().iter().enumerate() {
        insert_currency(conn, campaign, position, currency).await?;
    }
    Ok(())
}

fn coins(value: i64) -> DbResult<u64> {
    u64::try_from(value).map_err(|_| corrupt("character_purses.coins", value.to_string()))
}

pub(crate) async fn purse_of(conn: &mut AnyConnection, character: CharacterId) -> DbResult<Purse> {
    let rows: Vec<(String, i64)> =
        sql::query_as("SELECT currency_id, coins FROM character_purses WHERE character_id = ?")
            .bind(character.to_string())
            .fetch_all(&mut *conn)
            .await?;
    rows.into_iter()
        .map(|(id, count)| {
            Ok((
                parse_id("character_purses.currency_id", &id)?,
                coins(count)?,
            ))
        })
        .collect()
}

pub(crate) async fn write_purse(
    conn: &mut AnyConnection,
    character: CharacterId,
    purse: &Purse,
) -> DbResult<()> {
    sql::query("DELETE FROM character_purses WHERE character_id = ?")
        .bind(character.to_string())
        .execute(&mut *conn)
        .await?;
    for (currency, count) in purse.iter().filter(|(_, count)| *count > 0) {
        sql::query(
            "INSERT INTO character_purses (character_id, currency_id, coins) VALUES (?, ?, ?)",
        )
        .bind(character.to_string())
        .bind(currency.to_string())
        .bind(i64::try_from(count).unwrap_or(i64::MAX))
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Réserve la fiche d'un personnage jusqu'à la fin de la transaction : les
/// écritures suivantes dans sa bourse ou son sac attendront. `NotFound` s'il
/// n'est pas de la campagne.
async fn lock_character(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    character: CharacterId,
) -> DbResult<()> {
    let done = sql::query("UPDATE characters SET updated_at = ? WHERE id = ? AND campaign_id = ?")
        .bind(now())
        .bind(character.to_string())
        .bind(campaign.to_string())
        .execute(&mut *conn)
        .await?;
    if done.rows_affected() == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

/// Réserve un étal jusqu'à la fin de la transaction. `NotFound` s'il n'existe
/// pas.
async fn lock_stall(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    merchant: CharacterId,
) -> DbResult<()> {
    let done = sql::query(
        "UPDATE stalls SET updated_at = ? WHERE character_id = ? \
           AND EXISTS (SELECT 1 FROM characters c WHERE c.id = ? AND c.campaign_id = ?)",
    )
    .bind(now())
    .bind(merchant.to_string())
    .bind(merchant.to_string())
    .bind(campaign.to_string())
    .execute(&mut *conn)
    .await?;
    if done.rows_affected() == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
struct StallRow {
    character_id: String,
    #[sqlx(try_from = "Flag")]
    open: bool,
    slots: i64,
    adjustment: i64,
    max_rarity_id: Option<String>,
    #[sqlx(try_from = "Flag")]
    buys: bool,
    buy_percent: i64,
    buy_categories: String,
    #[sqlx(try_from = "Flag")]
    resells: bool,
    #[sqlx(try_from = "Flag")]
    reserves: bool,
    deposit_percent: i64,
    restocked_at: Option<String>,
}

#[derive(sqlx::FromRow)]
struct OfferRow {
    character_id: String,
    item_id: String,
    max_quantity: i64,
}

#[derive(sqlx::FromRow)]
struct StockRow {
    id: String,
    character_id: String,
    item_id: String,
    rarity_id: Option<String>,
    quality_id: Option<String>,
    quantity: i64,
    reserved_for: Option<String>,
    deposit: i64,
}

fn small(context: &'static str, value: i64) -> DbResult<u32> {
    u32::try_from(value).map_err(|_| corrupt(context, value.to_string()))
}

fn optional_id<T: std::str::FromStr>(
    context: &'static str,
    value: Option<&str>,
) -> DbResult<Option<T>>
where
    T::Err: std::fmt::Display,
{
    value.map(|value| parse_id(context, value)).transpose()
}

impl TryFrom<StockRow> for StockLine {
    type Error = DbError;

    fn try_from(row: StockRow) -> DbResult<Self> {
        let deposit = measure("stall_stock.deposit", Some(row.deposit))?.unwrap_or_default();
        Ok(Self {
            id: parse_id("stall_stock.id", &row.id)?,
            item: parse_id("stall_stock.item_id", &row.item_id)?,
            rarity: optional_id("stall_stock.rarity_id", row.rarity_id.as_deref())?,
            quality: optional_id("stall_stock.quality_id", row.quality_id.as_deref())?,
            quantity: small("stall_stock.quantity", row.quantity)?,
            reserved: optional_id("stall_stock.reserved_for", row.reserved_for.as_deref())?
                .map(|character| Reservation { character, deposit }),
        })
    }
}

/// Les étals de la campagne, ou celui de `only`.
pub(crate) async fn stalls_of(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    only: Option<CharacterId>,
) -> DbResult<Vec<Stall>> {
    let only = only.map(|id| id.to_string());
    let rows: Vec<StallRow> = sql::query_as(
        "SELECT s.character_id, s.open, s.slots, s.adjustment, s.max_rarity_id, s.buys, \
                s.buy_percent, s.buy_categories, s.resells, s.reserves, s.deposit_percent, \
                s.restocked_at \
         FROM stalls s JOIN characters c ON c.id = s.character_id \
         WHERE c.campaign_id = ?1 AND (?2 IS NULL OR s.character_id = ?2) \
         ORDER BY c.name, c.id",
    )
    .bind(campaign.to_string())
    .bind(&only)
    .fetch_all(&mut *conn)
    .await?;
    let offer_rows: Vec<OfferRow> = sql::query_as(
        "SELECT o.character_id, o.item_id, o.max_quantity \
         FROM stall_offers o JOIN characters c ON c.id = o.character_id \
         WHERE c.campaign_id = ?1 AND (?2 IS NULL OR o.character_id = ?2) \
         ORDER BY o.position",
    )
    .bind(campaign.to_string())
    .bind(&only)
    .fetch_all(&mut *conn)
    .await?;
    let stock_rows: Vec<StockRow> = sql::query_as(
        "SELECT l.id, l.character_id, l.item_id, l.rarity_id, l.quality_id, l.quantity, \
                l.reserved_for, l.deposit \
         FROM stall_stock l JOIN characters c ON c.id = l.character_id \
         WHERE c.campaign_id = ?1 AND (?2 IS NULL OR l.character_id = ?2) \
         ORDER BY l.position, l.id",
    )
    .bind(campaign.to_string())
    .bind(&only)
    .fetch_all(&mut *conn)
    .await?;
    let mut offers: HashMap<String, Vec<StallOffer>> = HashMap::new();
    for row in offer_rows {
        offers
            .entry(row.character_id)
            .or_default()
            .push(StallOffer {
                item: parse_id("stall_offers.item_id", &row.item_id)?,
                max_quantity: small("stall_offers.max_quantity", row.max_quantity)?,
            });
    }
    let mut stock: HashMap<String, Vec<StockLine>> = HashMap::new();
    for row in stock_rows {
        let merchant = row.character_id.clone();
        stock.entry(merchant).or_default().push(row.try_into()?);
    }
    rows.into_iter()
        .map(|row| {
            let buy_categories: Vec<ItemCategory> = serde_json::from_str(&row.buy_categories)
                .map_err(|e| corrupt("stalls.buy_categories", e.to_string()))?;
            Ok(Stall {
                character: parse_id("stalls.character_id", &row.character_id)?,
                settings: StallSettings {
                    open: row.open,
                    slots: small("stalls.slots", row.slots)?,
                    adjustment: i32::try_from(row.adjustment)
                        .map_err(|_| corrupt("stalls.adjustment", row.adjustment.to_string()))?,
                    max_rarity: optional_id("stalls.max_rarity_id", row.max_rarity_id.as_deref())?,
                    buys: row.buys,
                    buy_percent: small("stalls.buy_percent", row.buy_percent)?,
                    buy_categories,
                    resells: row.resells,
                    reserves: row.reserves,
                    deposit_percent: small("stalls.deposit_percent", row.deposit_percent)?,
                    offers: offers.remove(&row.character_id).unwrap_or_default(),
                },
                stock: stock.remove(&row.character_id).unwrap_or_default(),
                restocked_at: parse_optional_timestamp(
                    "stalls.restocked_at",
                    row.restocked_at.as_deref(),
                )?,
            })
        })
        .collect()
}

/// Écrit les réglages d'un étal, qu'il existe ou non ; son stock ne bouge
/// pas.
pub(crate) async fn write_stall(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    merchant: CharacterId,
    settings: &StallSettings,
) -> DbResult<()> {
    let categories = serde_json::to_string(&settings.buy_categories)
        .map_err(|e| corrupt("stalls.buy_categories", e.to_string()))?;
    sql::query(
        "INSERT INTO stalls \
             (character_id, open, slots, adjustment, max_rarity_id, buys, buy_percent, \
              buy_categories, resells, reserves, deposit_percent, updated_at) \
         VALUES (?, ?, ?, ?, \
                 (SELECT r.id FROM item_rarities r WHERE r.id = ? AND r.campaign_id = ?), \
                 ?, ?, ?, ?, ?, ?, ?) \
         ON CONFLICT (character_id) DO UPDATE SET \
             open = excluded.open, slots = excluded.slots, adjustment = excluded.adjustment, \
             max_rarity_id = excluded.max_rarity_id, buys = excluded.buys, \
             buy_percent = excluded.buy_percent, buy_categories = excluded.buy_categories, \
             resells = excluded.resells, reserves = excluded.reserves, \
             deposit_percent = excluded.deposit_percent, updated_at = excluded.updated_at",
    )
    .bind(merchant.to_string())
    .bind(settings.open)
    .bind(i64::from(settings.slots))
    .bind(i64::from(settings.adjustment))
    .bind(settings.max_rarity.map(|rarity| rarity.to_string()))
    .bind(campaign.to_string())
    .bind(settings.buys)
    .bind(i64::from(settings.buy_percent))
    .bind(categories)
    .bind(settings.resells)
    .bind(settings.reserves)
    .bind(i64::from(settings.deposit_percent))
    .bind(now())
    .execute(&mut *conn)
    .await?;
    sql::query("DELETE FROM stall_offers WHERE character_id = ?")
        .bind(merchant.to_string())
        .execute(&mut *conn)
        .await?;
    for (position, offer) in settings.offers.iter().enumerate() {
        sql::query(
            "INSERT INTO stall_offers (character_id, item_id, position, max_quantity) \
             SELECT ?, d.id, ?, ? FROM item_definitions d WHERE d.id = ? AND d.campaign_id = ? \
             ON CONFLICT (character_id, item_id) DO NOTHING",
        )
        .bind(merchant.to_string())
        .bind(position as i64)
        .bind(i64::from(offer.max_quantity))
        .bind(offer.item.to_string())
        .bind(campaign.to_string())
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Ajoute un lot à la fin de l'étal.
pub(crate) async fn insert_stock(
    conn: &mut AnyConnection,
    merchant: CharacterId,
    pick: ItemPick,
    quantity: u32,
    reserved: Option<Reservation>,
) -> DbResult<StockId> {
    let id = StockId::new();
    sql::query(
        "INSERT INTO stall_stock \
             (id, character_id, item_id, rarity_id, quality_id, position, quantity, \
              reserved_for, deposit) \
         VALUES (?, ?, ?, ?, ?, \
                 (SELECT COALESCE(MAX(position) + 1, 0) FROM stall_stock WHERE character_id = ?), \
                 ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(merchant.to_string())
    .bind(pick.item.to_string())
    .bind(pick.rarity.map(|rarity| rarity.to_string()))
    .bind(pick.quality.map(|quality| quality.to_string()))
    .bind(merchant.to_string())
    .bind(i64::from(quantity))
    .bind(reserved.map(|reserved| reserved.character.to_string()))
    .bind(hundredths(Some(
        reserved.map_or(Measure::ZERO, |reserved| reserved.deposit),
    )))
    .execute(&mut *conn)
    .await?;
    Ok(id)
}

/// Change la quantité d'un lot ; zéro le retire.
async fn set_stock(conn: &mut AnyConnection, line: StockId, quantity: u32) -> DbResult<()> {
    if quantity == 0 {
        sql::query("DELETE FROM stall_stock WHERE id = ?")
            .bind(line.to_string())
            .execute(&mut *conn)
            .await?;
    } else {
        sql::query("UPDATE stall_stock SET quantity = ? WHERE id = ?")
            .bind(i64::from(quantity))
            .bind(line.to_string())
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// Pose des exemplaires sur l'étal, avec les mêmes s'il y en a. Faux s'il n'y
/// a plus de place.
async fn put_in_stock(
    conn: &mut AnyConnection,
    stall: &Stall,
    pick: ItemPick,
    quantity: u32,
) -> DbResult<bool> {
    let same = stall.stock.iter().find(|line| {
        line.reserved.is_none()
            && ItemPick::from(*line) == pick
            && line.quantity <= QUANTITY_MAX - quantity.min(QUANTITY_MAX)
    });
    match same {
        Some(line) => set_stock(conn, line.id, line.quantity + quantity).await?,
        None if stall.stock.len() >= STOCK_MAX => return Ok(false),
        None => {
            insert_stock(conn, stall.character, pick, quantity, None).await?;
        }
    }
    Ok(true)
}

/// Ce que désigne une réservation à rembourser.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Refund {
    Stall(CharacterId),
    Item(jdr_core::ItemId),
    Line(StockId),
}

/// Rend les acomptes versés pour des objets que le MJ retire. À appeler avant
/// de les supprimer.
pub(crate) async fn refund_deposits(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    what: Refund,
) -> DbResult<()> {
    let (query, id) = match what {
        Refund::Stall(id) => (
            "SELECT reserved_for, deposit FROM stall_stock \
             WHERE reserved_for IS NOT NULL AND deposit > 0 AND character_id = ?",
            id.to_string(),
        ),
        Refund::Item(id) => (
            "SELECT reserved_for, deposit FROM stall_stock \
             WHERE reserved_for IS NOT NULL AND deposit > 0 AND item_id = ?",
            id.to_string(),
        ),
        Refund::Line(id) => (
            "SELECT reserved_for, deposit FROM stall_stock \
             WHERE reserved_for IS NOT NULL AND deposit > 0 AND id = ?",
            id.to_string(),
        ),
    };
    let rows: Vec<(String, i64)> = sql::query_as(query).bind(id).fetch_all(&mut *conn).await?;
    if rows.is_empty() {
        return Ok(());
    }
    let currencies = currencies_of(conn, campaign).await?;
    let Some(coinage) = Coinage::of(&currencies) else {
        return Ok(());
    };
    for (character, deposit) in rows {
        let character = parse_id("stall_stock.reserved_for", &character)?;
        let deposit = measure("stall_stock.deposit", Some(deposit))?.unwrap_or_default();
        lock_character(conn, campaign, character).await?;
        let mut purse = purse_of(conn, character).await?;
        // Une bourse pleine à craquer n'empêche pas de ranger l'étal.
        if purse.receive(&coinage, deposit).is_ok() {
            write_purse(conn, character, &purse).await?;
        }
    }
    Ok(())
}

/// Retire l'étal d'un personnage qui n'en tient plus, acomptes rendus.
pub(crate) async fn remove_stall(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    merchant: CharacterId,
) -> DbResult<bool> {
    refund_deposits(conn, campaign, Refund::Stall(merchant)).await?;
    let done = sql::query("DELETE FROM stalls WHERE character_id = ?")
        .bind(merchant.to_string())
        .execute(&mut *conn)
        .await?;
    Ok(done.rows_affected() > 0)
}

/// Copie la bourse d'un modèle et son étal, sans les réservations.
pub(crate) async fn copy_trade(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    from: CharacterId,
    to: CharacterId,
    with_stall: bool,
) -> DbResult<()> {
    let purse = purse_of(conn, from).await?;
    write_purse(conn, to, &purse).await?;
    if !with_stall {
        return Ok(());
    }
    if let Some(stall) = stalls_of(conn, campaign, Some(from)).await?.pop() {
        write_stall(conn, campaign, to, &stall.settings).await?;
        for line in &stall.stock {
            insert_stock(conn, to, line.into(), line.quantity, None).await?;
        }
        set_restocked_at(conn, to, stall.restocked_at).await?;
    }
    Ok(())
}

/// Emporte la bourse d'un personnage vers une autre campagne, dans les
/// monnaies de celle-ci. Son étal et ses réservations restent en arrière,
/// acomptes rendus.
pub(crate) async fn carry_purse_over(
    conn: &mut AnyConnection,
    character: CharacterId,
    from: CampaignId,
    to: CampaignId,
) -> DbResult<()> {
    let old = currencies_of(conn, from).await?;
    let new = currencies_of(conn, to).await?;
    let mut purse = purse_of(conn, character).await?;
    // Ses réservations sont levées par le MJ : les acomptes lui reviennent.
    let deposits: Vec<i64> =
        sql::query_scalar("SELECT deposit FROM stall_stock WHERE reserved_for = ?")
            .bind(character.to_string())
            .fetch_all(&mut *conn)
            .await?;
    if let Some(coinage) = Coinage::of(&old) {
        for deposit in deposits {
            let deposit = measure("stall_stock.deposit", Some(deposit))?.unwrap_or_default();
            // Une bourse pleine à craquer n'empêche pas de partir.
            let _ = purse.receive(&coinage, deposit);
        }
    }
    let carried = convert_coins(
        old.iter().map(|currency| {
            (
                currency.name.as_str(),
                currency.value,
                purse.coins(currency.id),
            )
        }),
        &new,
    );
    write_purse(conn, character, &carried).await?;
    remove_stall(conn, from, character).await?;
    sql::query("UPDATE stall_stock SET reserved_for = NULL, deposit = 0 WHERE reserved_for = ?")
        .bind(character.to_string())
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Remplit la bourse d'un personnage importé, dans les monnaies de la
/// campagne.
pub(crate) async fn import_purse(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    character: CharacterId,
    source: &ExportedCharacter,
    rules: Option<&ExportedRules>,
) -> DbResult<()> {
    if source.purse.is_empty() {
        return Ok(());
    }
    let listed = rules
        .and_then(|rules| rules.currencies.as_deref())
        .unwrap_or_default();
    let here = currencies_of(conn, campaign).await?;
    let purse = convert_coins(
        source.purse.iter().filter_map(|entry| {
            let currency = listed.get(entry.currency)?;
            Some((currency.name.as_str(), currency.value, entry.coins))
        }),
        &here,
    );
    write_purse(conn, character, &purse).await
}

/// Dresse l'étal d'un PNJ importé ; `characters` : les personnages du fichier,
/// par place, pour les réservations.
pub(crate) async fn import_stall(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    merchant: CharacterId,
    stall: &ExportedStall,
    done: &ImportedRules,
    characters: &[CharacterId],
) -> DbResult<()> {
    let settings = stall
        .settings(
            |place| done.rarities.get(place).copied(),
            |place| done.items.get(place).copied(),
        )
        .ok_or_else(|| corrupt("export.characters.stall", "rareté ou objet absent"))?;
    write_stall(conn, campaign, merchant, &settings).await?;
    for line in &stall.stock {
        let context = "export.characters.stall.stock";
        let pick = ItemPick {
            item: imported(&done.items, line.item, context)?,
            rarity: line
                .rarity
                .map(|place| imported(&done.rarities, place, context))
                .transpose()?,
            quality: line
                .quality
                .map(|place| imported(&done.qualities, place, context))
                .transpose()?,
        };
        let reserved = line
            .reserved_for
            .and_then(|place| characters.get(place))
            .map(|&character| Reservation {
                character,
                deposit: line.deposit,
            });
        insert_stock(conn, merchant, pick, line.quantity, reserved).await?;
    }
    set_restocked_at(conn, merchant, stall.restocked_at).await
}

async fn set_restocked_at(
    conn: &mut AnyConnection,
    merchant: CharacterId,
    at: Option<DateTime<Utc>>,
) -> DbResult<()> {
    sql::query("UPDATE stalls SET restocked_at = ? WHERE character_id = ?")
        .bind(at.map(format_timestamp))
        .bind(merchant.to_string())
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Tout ce qu'il faut pour conclure une affaire, lu dans la transaction.
struct Shop {
    stall: Stall,
    items: Vec<ItemDefinition>,
    rarities: Vec<Rarity>,
    qualities: Vec<ItemQuality>,
    currencies: Vec<Currency>,
    merchant: String,
}

impl Shop {
    /// Réserve l'étal et lit ce qui l'entoure. Pour un joueur, un étal fermé
    /// ou tenu par un PNJ qu'il ne connaît pas n'existe pas.
    async fn enter(
        conn: &mut AnyConnection,
        campaign: CampaignId,
        merchant: CharacterId,
        trader: Trader,
    ) -> DbResult<Self> {
        lock_stall(conn, campaign, merchant).await?;
        let stall = stalls_of(conn, campaign, Some(merchant))
            .await?
            .pop()
            .ok_or(DbError::NotFound)?;
        let row: NameRow = sql::query_as(
            "SELECT name, revealed, template FROM characters WHERE id = ? AND kind <> 'player'",
        )
        .bind(merchant.to_string())
        .fetch_optional(&mut *conn)
        .await?
        .ok_or(DbError::NotFound)?;
        let visible = stall.settings.open && row.revealed && !row.template;
        if trader != Trader::GameMaster && !visible {
            return Err(DbError::NotFound);
        }
        Ok(Self {
            stall,
            items: items_of(conn, campaign).await?,
            rarities: rarities_of(conn, campaign).await?,
            qualities: qualities_of(conn, campaign).await?,
            currencies: currencies_of(conn, campaign).await?,
            merchant: row.name,
        })
    }

    fn rules(&self) -> ItemRules<'_> {
        ItemRules {
            items: &self.items,
            rarities: &self.rarities,
            qualities: &self.qualities,
        }
    }

    fn coinage(&self) -> Result<Coinage<'_>, TradeRefusal> {
        Coinage::of(&self.currencies).ok_or(TradeRefusal::NoCurrency)
    }

    fn line(&self, id: StockId) -> Result<&StockLine, TradeRefusal> {
        self.stall.line(id).ok_or(TradeRefusal::Gone)
    }

    /// « Épée longue (Rare) ×2 ».
    fn goods(&self, pick: ItemPick, quantity: u32) -> String {
        let rules = self.rules();
        let name = rules.item(pick.item).map_or("?", |item| item.name.as_str());
        let marks = rules.marks(pick);
        let mut text = name.to_owned();
        if !marks.is_empty() {
            text.push_str(&format!(" ({marks})"));
        }
        if quantity > 1 {
            text.push_str(&format!(" ×{quantity}"));
        }
        text
    }
}

#[derive(sqlx::FromRow)]
struct NameRow {
    name: String,
    #[sqlx(try_from = "Flag")]
    revealed: bool,
    #[sqlx(try_from = "Flag")]
    template: bool,
}

/// Réserve la fiche de qui fait affaire et renvoie son nom. Un joueur ne peut
/// engager que ses personnages.
async fn lock_customer(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    character: CharacterId,
    trader: Trader,
) -> DbResult<String> {
    lock_character(conn, campaign, character).await?;
    let (name, owner): (String, Option<String>) =
        sql::query_as("SELECT name, owner_id FROM characters WHERE id = ?")
            .bind(character.to_string())
            .fetch_one(&mut *conn)
            .await?;
    if let Trader::Player(player) = trader
        && owner != Some(player.to_string())
    {
        return Err(DbError::NotFound);
    }
    Ok(name)
}

/// Refuse l'affaire si le prix vu par le client n'est plus le bon.
fn same_price(seen: Option<Measure>, price: Measure) -> Result<(), TradeRefusal> {
    match seen {
        Some(seen) if seen != price => Err(TradeRefusal::PriceChanged),
        _ => Ok(()),
    }
}

impl Database {
    /// Les monnaies de la campagne, dans l'ordre.
    pub async fn currencies(&self, campaign: CampaignId) -> DbResult<Vec<Currency>> {
        let mut conn = self.pool.acquire().await?;
        currencies_of(&mut conn, campaign).await
    }

    /// Nombre de personnages qui ont des pièces de chaque monnaie.
    pub async fn currency_usage(&self, campaign: CampaignId) -> DbResult<HashMap<CurrencyId, u32>> {
        let rows: Vec<(String, i64)> = sql::query_as(
            "SELECT p.currency_id, COUNT(*) FROM character_purses p \
             JOIN currencies c ON c.id = p.currency_id \
             WHERE c.campaign_id = ? GROUP BY p.currency_id",
        )
        .bind(campaign.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|(id, n)| {
                Ok((
                    parse_id("character_purses.currency_id", &id)?,
                    u32::try_from(n).unwrap_or(u32::MAX),
                ))
            })
            .collect()
    }

    /// Remplace les monnaies de la campagne par une saisie **déjà validée**.
    /// Les pièces d'une monnaie supprimée disparaissent des bourses.
    pub async fn set_currencies(
        &self,
        campaign: CampaignId,
        draft: &CurrenciesDraft,
    ) -> DbResult<Vec<Currency>> {
        let mut tx = self.pool.begin().await?;
        let existing: HashSet<CurrencyId> = currencies_of(&mut tx, campaign)
            .await?
            .into_iter()
            .map(|currency| currency.id)
            .collect();
        let kept: HashSet<CurrencyId> = draft
            .currencies
            .iter()
            .filter_map(|currency| currency.id)
            .filter(|id| existing.contains(id))
            .collect();
        for id in existing.difference(&kept) {
            sql::query("DELETE FROM currencies WHERE id = ?")
                .bind(id.to_string())
                .execute(&mut *tx)
                .await?;
        }
        for (position, currency) in draft.currencies.iter().enumerate() {
            match currency.id.filter(|id| kept.contains(id)) {
                Some(id) => {
                    sql::query(
                        "UPDATE currencies SET position = ?, name = ?, symbol = ?, value = ? \
                         WHERE id = ?",
                    )
                    .bind(position as i64)
                    .bind(&currency.name)
                    .bind(&currency.symbol)
                    .bind(hundredths(currency.value))
                    .bind(id.to_string())
                    .execute(&mut *tx)
                    .await?;
                }
                None => {
                    insert_currency(&mut tx, campaign, position, currency).await?;
                }
            }
        }
        tx.commit().await?;
        self.currencies(campaign).await
    }

    /// Les bourses de la campagne ; un personnage sans pièce n'y est pas.
    pub async fn purses(&self, campaign: CampaignId) -> DbResult<HashMap<CharacterId, Purse>> {
        let rows: Vec<(String, String, i64)> = sql::query_as(
            "SELECT p.character_id, p.currency_id, p.coins FROM character_purses p \
             JOIN characters c ON c.id = p.character_id WHERE c.campaign_id = ?",
        )
        .bind(campaign.to_string())
        .fetch_all(&self.pool)
        .await?;
        let mut purses: HashMap<CharacterId, Purse> = HashMap::new();
        for (character, currency, count) in rows {
            purses
                .entry(parse_id("character_purses.character_id", &character)?)
                .or_default()
                .set(
                    parse_id("character_purses.currency_id", &currency)?,
                    coins(count)?,
                );
        }
        Ok(purses)
    }

    /// La bourse d'un personnage. `NotFound` s'il n'est pas de la campagne.
    pub async fn purse(&self, campaign: CampaignId, character: CharacterId) -> DbResult<Purse> {
        let mut conn = self.pool.acquire().await?;
        character_of_campaign(&mut conn, campaign, character).await?;
        purse_of(&mut conn, character).await
    }

    /// Remplace la bourse d'un personnage par une saisie **déjà vérifiée**.
    pub async fn set_purse(
        &self,
        campaign: CampaignId,
        character: CharacterId,
        purse: &Purse,
    ) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        lock_character(&mut tx, campaign, character).await?;
        write_purse(&mut tx, character, purse).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Donne ces pièces à chacun des personnages, ou à aucun.
    pub async fn give_coins(
        &self,
        campaign: CampaignId,
        characters: &[CharacterId],
        gift: &Purse,
    ) -> TradeResult<()> {
        // Toujours dans le même ordre : deux dons simultanés ne se bloquent
        // pas l'un l'autre.
        let mut characters = characters.to_vec();
        characters.sort_unstable();
        characters.dedup();
        let mut tx = self.pool.begin().await?;
        for character in characters {
            lock_character(&mut tx, campaign, character).await?;
            let mut purse = purse_of(&mut tx, character).await?;
            purse.add(gift)?;
            write_purse(&mut tx, character, &purse).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Les étals de la campagne, par nom de marchand.
    pub async fn stalls(&self, campaign: CampaignId) -> DbResult<Vec<Stall>> {
        let mut conn = self.pool.acquire().await?;
        stalls_of(&mut conn, campaign, None).await
    }

    /// L'étal d'un PNJ. `NotFound` s'il n'en tient pas.
    pub async fn stall(&self, campaign: CampaignId, merchant: CharacterId) -> DbResult<Stall> {
        let mut conn = self.pool.acquire().await?;
        stalls_of(&mut conn, campaign, Some(merchant))
            .await?
            .pop()
            .ok_or(DbError::NotFound)
    }

    /// Ouvre ou règle l'étal d'un PNJ, réglages **déjà vérifiés**. `NotFound`
    /// si ce n'est pas un PNJ de la campagne.
    pub async fn set_stall(
        &self,
        campaign: CampaignId,
        merchant: CharacterId,
        settings: &StallSettings,
    ) -> DbResult<Stall> {
        let mut tx = self.pool.begin().await?;
        lock_character(&mut tx, campaign, merchant).await?;
        let npc: Option<i64> =
            sql::query_scalar("SELECT 1 FROM characters WHERE id = ? AND kind <> 'player'")
                .bind(merchant.to_string())
                .fetch_optional(&mut *tx)
                .await?;
        if npc.is_none() {
            return Err(DbError::NotFound);
        }
        write_stall(&mut tx, campaign, merchant, settings).await?;
        tx.commit().await?;
        self.stall(campaign, merchant).await
    }

    /// Retire l'étal d'un PNJ ; les acomptes sont rendus. `NotFound` s'il n'en
    /// tient pas.
    pub async fn delete_stall(&self, campaign: CampaignId, merchant: CharacterId) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        lock_stall(&mut tx, campaign, merchant).await?;
        remove_stall(&mut tx, campaign, merchant).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Renouvelle le stock d'un étal, tiré au sort dans son catalogue
    /// (`pick(n)` : de 0 à `n` − 1). Les exemplaires réservés restent.
    pub async fn restock(
        &self,
        campaign: CampaignId,
        merchant: CharacterId,
        pick: &mut (dyn FnMut(u32) -> u32 + Send),
    ) -> DbResult<Stall> {
        let mut tx = self.pool.begin().await?;
        let shop = Shop::enter(&mut tx, campaign, merchant, Trader::GameMaster).await?;
        let mut lots = draw_stock(shop.rules(), &shop.stall.settings, pick);
        let reserved = shop
            .stall
            .stock
            .iter()
            .filter(|line| line.reserved.is_some())
            .count();
        lots.truncate(STOCK_MAX.saturating_sub(reserved));
        sql::query("DELETE FROM stall_stock WHERE character_id = ? AND reserved_for IS NULL")
            .bind(merchant.to_string())
            .execute(&mut *tx)
            .await?;
        for lot in lots {
            let pick = ItemPick {
                item: lot.item,
                rarity: lot.rarity,
                quality: None,
            };
            insert_stock(&mut tx, merchant, pick, lot.quantity, None).await?;
        }
        set_restocked_at(&mut tx, merchant, Some(Utc::now())).await?;
        tx.commit().await?;
        self.stall(campaign, merchant).await
    }

    /// Pose un lot sur l'étal, saisie **déjà vérifiée**. Renvoie son libellé.
    pub async fn add_stock(
        &self,
        campaign: CampaignId,
        merchant: CharacterId,
        draft: &StockDraft,
    ) -> TradeResult<String> {
        let mut tx = self.pool.begin().await?;
        let shop = Shop::enter(&mut tx, campaign, merchant, Trader::GameMaster).await?;
        let pick = ItemPick {
            item: draft.item,
            rarity: draft.rarity,
            quality: draft.quality,
        };
        if !put_in_stock(&mut tx, &shop.stall, pick, draft.quantity).await? {
            return Err(TradeRefusal::StallFull.into());
        }
        tx.commit().await?;
        Ok(shop.goods(pick, draft.quantity))
    }

    /// Change la quantité d'un lot, ou le retire (0) : l'acompte d'un lot
    /// réservé est alors rendu. Renvoie son libellé.
    pub async fn set_stock_quantity(
        &self,
        campaign: CampaignId,
        merchant: CharacterId,
        line: StockId,
        quantity: u32,
    ) -> TradeResult<String> {
        let mut tx = self.pool.begin().await?;
        let shop = Shop::enter(&mut tx, campaign, merchant, Trader::GameMaster).await?;
        let found = shop.line(line)?;
        if found.reserved.is_some() && quantity > 1 {
            return Err(TradeRefusal::Reserved.into());
        }
        if quantity == 0 {
            refund_deposits(&mut tx, campaign, Refund::Line(line)).await?;
        }
        set_stock(&mut tx, line, quantity.min(QUANTITY_MAX)).await?;
        tx.commit().await?;
        Ok(shop.goods(found.into(), quantity))
    }

    /// Un personnage achète `quantity` exemplaires d'un lot. `seen` est le
    /// prix que montrait l'interface : s'il a changé, rien ne se fait.
    pub async fn buy_from_stall(
        &self,
        campaign: CampaignId,
        merchant: CharacterId,
        trader: Trader,
        character: CharacterId,
        (line, quantity): (StockId, u32),
        seen: Option<Measure>,
    ) -> TradeResult<Receipt> {
        let mut tx = self.pool.begin().await?;
        let shop = Shop::enter(&mut tx, campaign, merchant, trader).await?;
        let name = lock_customer(&mut tx, campaign, character, trader).await?;
        let coinage = shop.coinage()?;
        let found = shop.line(line)?;
        let purchase =
            shop.stall
                .quote_purchase(shop.rules(), &coinage, found, character, quantity)?;
        same_price(seen, purchase.due)?;
        let mut purse = purse_of(&mut tx, character).await?;
        purse.pay(&coinage, purchase.due)?;
        write_purse(&mut tx, character, &purse).await?;
        add_to_inventory(&mut tx, campaign, found.into(), character, quantity)
            .await
            .map_err(|error| match error {
                DbError::Conflict => TradeError::from(TradeRefusal::InventoryFull),
                other => other.into(),
            })?;
        set_stock(&mut tx, line, found.quantity - quantity).await?;
        tx.commit().await?;
        Ok(Receipt {
            goods: shop.goods(found.into(), quantity),
            amount: coinage.format(purchase.due),
            merchant: shop.merchant.clone(),
            character: name,
        })
    }

    /// Un personnage vend au marchand `quantity` exemplaires qu'il porte.
    pub async fn sell_to_stall(
        &self,
        campaign: CampaignId,
        merchant: CharacterId,
        trader: Trader,
        character: CharacterId,
        (entry, quantity): (InventoryEntryId, u32),
        seen: Option<Measure>,
    ) -> TradeResult<Receipt> {
        let mut tx = self.pool.begin().await?;
        let shop = Shop::enter(&mut tx, campaign, merchant, trader).await?;
        let name = lock_customer(&mut tx, campaign, character, trader).await?;
        let coinage = shop.coinage()?;
        let carried = inventory_of(&mut tx, campaign, character)
            .await?
            .into_iter()
            .find(|carried| carried.id == entry)
            .ok_or(TradeRefusal::NotCarried)?;
        let gain = shop
            .stall
            .settings
            .quote_sale(shop.rules(), &coinage, &carried, quantity)?;
        same_price(seen, gain)?;
        let mut purse = purse_of(&mut tx, character).await?;
        purse.receive(&coinage, gain)?;
        write_purse(&mut tx, character, &purse).await?;
        if quantity == carried.quantity {
            sql::query("DELETE FROM inventory_entries WHERE id = ?")
                .bind(entry.to_string())
                .execute(&mut *tx)
                .await?;
        } else {
            sql::query(
                "UPDATE inventory_entries SET quantity = quantity - ?, updated_at = ? WHERE id = ?",
            )
            .bind(i64::from(quantity))
            .bind(now())
            .bind(entry.to_string())
            .execute(&mut *tx)
            .await?;
        }
        // Un objet entamé ne se revend pas comme un neuf. Un étal plein garde
        // l'objet en réserve : l'affaire se fait quand même.
        if shop.stall.settings.resells && carried.used == 0 {
            put_in_stock(&mut tx, &shop.stall, (&carried).into(), quantity).await?;
        }
        tx.commit().await?;
        Ok(Receipt {
            goods: shop.goods((&carried).into(), quantity),
            amount: coinage.format(gain),
            merchant: shop.merchant.clone(),
            character: name,
        })
    }

    /// Met de côté un exemplaire d'un lot pour un personnage, contre un
    /// acompte (`free` : sans rien verser, réservé au MJ). Pris dans un lot, il
    /// s'en sépare.
    pub async fn reserve_in_stall(
        &self,
        campaign: CampaignId,
        merchant: CharacterId,
        trader: Trader,
        character: CharacterId,
        (line, free): (StockId, bool),
        seen: Option<Measure>,
    ) -> TradeResult<Receipt> {
        let mut tx = self.pool.begin().await?;
        let shop = Shop::enter(&mut tx, campaign, merchant, trader).await?;
        let name = lock_customer(&mut tx, campaign, character, trader).await?;
        let coinage = shop.coinage()?;
        if trader != Trader::GameMaster && !shop.stall.settings.reserves {
            return Err(TradeRefusal::NoReservation.into());
        }
        let found = shop.line(line)?;
        let mut deposit = shop
            .stall
            .quote_reservation(shop.rules(), &coinage, found)?;
        if free && trader == Trader::GameMaster {
            deposit = Measure::ZERO;
        } else {
            same_price(seen, deposit)?;
        }
        let mut purse = purse_of(&mut tx, character).await?;
        purse.pay(&coinage, deposit)?;
        write_purse(&mut tx, character, &purse).await?;
        if found.quantity > 1 {
            if shop.stall.stock.len() >= STOCK_MAX {
                return Err(TradeRefusal::StallFull.into());
            }
            set_stock(&mut tx, line, found.quantity - 1).await?;
            insert_stock(
                &mut tx,
                merchant,
                found.into(),
                1,
                Some(Reservation { character, deposit }),
            )
            .await?;
        } else {
            sql::query("UPDATE stall_stock SET reserved_for = ?, deposit = ? WHERE id = ?")
                .bind(character.to_string())
                .bind(hundredths(Some(deposit)))
                .bind(line.to_string())
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(Receipt {
            goods: shop.goods(found.into(), 1),
            amount: coinage.format(deposit),
            merchant: shop.merchant.clone(),
            character: name,
        })
    }

    /// Lève une réservation. Si c'est le joueur qui renonce, l'acompte reste
    /// au marchand ; si c'est le MJ, il est rendu.
    pub async fn release_in_stall(
        &self,
        campaign: CampaignId,
        merchant: CharacterId,
        trader: Trader,
        line: StockId,
    ) -> TradeResult<Receipt> {
        let mut tx = self.pool.begin().await?;
        let mut shop = Shop::enter(&mut tx, campaign, merchant, trader).await?;
        let found = shop.line(line)?.clone();
        let reserved = found.reserved.ok_or(TradeRefusal::NotReserved)?;
        let name = lock_customer(&mut tx, campaign, reserved.character, trader).await?;
        let refunded = if trader == Trader::GameMaster {
            refund_deposits(&mut tx, campaign, Refund::Line(line)).await?;
            reserved.deposit
        } else {
            Measure::ZERO
        };
        // L'exemplaire rejoint les mêmes, s'il y en a.
        shop.stall.stock.retain(|other| other.id != line);
        let pick = ItemPick::from(&found);
        let same = shop
            .stall
            .stock
            .iter()
            .any(|other| other.reserved.is_none() && ItemPick::from(other) == pick);
        if same {
            set_stock(&mut tx, line, 0).await?;
            put_in_stock(&mut tx, &shop.stall, pick, 1).await?;
        } else {
            sql::query("UPDATE stall_stock SET reserved_for = NULL, deposit = 0 WHERE id = ?")
                .bind(line.to_string())
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(Receipt {
            goods: shop.goods(pick, 1),
            amount: if refunded == Measure::ZERO {
                String::new()
            } else {
                Coinage::of(&shop.currencies)
                    .map(|coinage| coinage.format(refunded))
                    .unwrap_or_default()
            },
            merchant: shop.merchant.clone(),
            character: name,
        })
    }
}
