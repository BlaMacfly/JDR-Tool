//! Tests des monnaies, des bourses et des étals.

use std::collections::HashMap;

use jdr_core::pack::PackManifest;
use jdr_core::trade::default_currencies;
use jdr_core::{
    CampaignDraft, CampaignExport, CampaignId, CharacterDraft, CharacterId, CharacterKind,
    CharacterProfile, CharacterRole, CurrenciesDraft, Currency, CurrencyDraft, InventoryEntryDraft,
    ItemCategory, ItemDefinition, ItemDraft, ItemVariant, Measure, Purse, RaritiesDraft,
    RarityDraft, Stall, StallOffer, StallSettings, StockDraft, TemplateCopies, TradeRefusal, User,
    UserId,
};
use jdr_db::{Database, DbError, TradeError, Trader};

use Trader::GameMaster;

fn measure(text: &str) -> Measure {
    text.parse().unwrap()
}

fn named(name: &str) -> CharacterDraft {
    CharacterDraft {
        profile: CharacterProfile {
            name: name.into(),
            ..CharacterProfile::default()
        },
        ..CharacterDraft::default()
    }
}

async fn campaign(db: &Database, name: &str) -> CampaignId {
    let gm = db.ensure_gm_account().await.unwrap();
    db.create_campaign(
        &CampaignDraft {
            name: name.into(),
            ..CampaignDraft::default()
        },
        gm.id,
    )
    .await
    .unwrap()
    .id
}

async fn priced(db: &Database, campaign: CampaignId, name: &str, value: &str) -> ItemDefinition {
    let mut draft = ItemDraft::new(ItemCategory::Weapon);
    draft.name = name.into();
    draft.value = Some(measure(value));
    db.create_item(campaign, &draft).await.unwrap()
}

/// Une bourse décrite comme « 12 po 5 pa ».
async fn purse(db: &Database, campaign: CampaignId, text: &str) -> Purse {
    let currencies = db.currencies(campaign).await.unwrap();
    let words: Vec<&str> = text.split_whitespace().collect();
    words
        .chunks(2)
        .map(|pair| {
            let currency = currencies.iter().find(|c| c.symbol == pair[1]).unwrap();
            (currency.id, pair[0].parse().unwrap())
        })
        .collect()
}

/// Une campagne, Toma et son joueur, Mira et le sien, un étal tenu par Osric.
struct Market {
    db: Database,
    gm: User,
    id: CampaignId,
    alice: UserId,
    toma: CharacterId,
    mira: CharacterId,
    osric: CharacterId,
    sword: ItemDefinition,
}

impl Market {
    async fn new(db: Database) -> Self {
        let gm = db.ensure_gm_account().await.unwrap();
        let id = campaign(&db, "La Marche grise").await;
        let mut players = Vec::new();
        for (player, hero) in [("Alice", "Toma"), ("Bruno", "Mira")] {
            let user = db.create_player(player).await.unwrap().id;
            let status = jdr_core::MembershipStatus::Approved;
            db.request_membership(id, user, status).await.unwrap();
            let hero = db.create_character(id, &named(hero)).await.unwrap().id;
            db.set_character_owner(id, hero, Some(user)).await.unwrap();
            players.push((user, hero));
        }
        let osric = db
            .create_character_with_role(
                id,
                &named("Osric"),
                &CharacterRole {
                    kind: CharacterKind::Npc,
                    revealed: true,
                    ..CharacterRole::default()
                },
            )
            .await
            .unwrap()
            .id;
        let mut draft = ItemDraft::new(ItemCategory::Weapon);
        draft.name = "Épée".into();
        draft.value = Some(measure("10"));
        draft.charges = Some(4);
        let rarities = db.rarities(id).await.unwrap();
        draft.variants = vec![ItemVariant {
            value: Some(measure("40")),
            ..ItemVariant::new(rarities[2].id)
        }];
        let sword = db.create_item(id, &draft).await.unwrap();
        let market = Self {
            db,
            gm,
            id,
            alice: players[0].0,
            toma: players[0].1,
            mira: players[1].1,
            osric,
            sword,
        };
        market.settle(StallSettings::default()).await;
        market
    }

    async fn settle(&self, settings: StallSettings) {
        self.db
            .set_stall(
                self.id,
                self.osric,
                &StallSettings {
                    open: true,
                    ..settings
                },
            )
            .await
            .unwrap();
    }

    async fn stall(&self) -> Stall {
        self.db.stall(self.id, self.osric).await.unwrap()
    }

    async fn supply(&self, quantity: u32) {
        let draft = StockDraft {
            item: self.sword.id,
            rarity: None,
            quality: None,
            quantity,
        };
        self.db
            .add_stock(self.id, self.osric, &draft)
            .await
            .unwrap();
    }

    async fn fund(&self, character: CharacterId, text: &str) {
        let purse = purse(&self.db, self.id, text).await;
        self.db.set_purse(self.id, character, &purse).await.unwrap();
    }

    async fn coins(&self, character: CharacterId) -> String {
        let currencies = self.db.currencies(self.id).await.unwrap();
        let purse = self.db.purse(self.id, character).await.unwrap();
        purse.describe(&currencies)
    }

    /// Quantité de chaque entrée du sac.
    async fn bag(&self, character: CharacterId) -> Vec<u32> {
        let bag = self.db.inventory(self.id, character).await.unwrap();
        bag.iter().map(|entry| entry.quantity).collect()
    }

    /// « quantité, réservé » de chaque lot.
    async fn shelves(&self) -> Vec<(u32, bool)> {
        let stall = self.stall().await;
        stall
            .stock
            .iter()
            .map(|line| (line.quantity, line.reserved.is_some()))
            .collect()
    }
}

async fn market() -> Market {
    Market::new(Database::in_memory().await.unwrap()).await
}

fn refusal<T: std::fmt::Debug>(result: Result<T, TradeError>) -> TradeRefusal {
    match result {
        Err(TradeError::Refused(refusal)) => refusal,
        other => panic!("un refus était attendu : {other:?}"),
    }
}

#[track_caller]
fn hidden<T: std::fmt::Debug>(result: Result<T, TradeError>) {
    assert!(
        matches!(result, Err(TradeError::Db(DbError::NotFound))),
        "{result:?}"
    );
}

#[tokio::test]
async fn an_older_campaign_gets_the_default_currencies() {
    use sqlx::{ConnectOptions, Connection};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("jdr-tool.db");
    jdr_db::testing::create_older_database(&path, 20)
        .await
        .unwrap();
    let mut conn = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(&path)
        .connect()
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO campaigns (id, name, access_code, status, created_at, updated_at) VALUES \
         ('01a25a00-3422-7156-95e5-3239c0f21f17', 'Ancienne', 'ABCDEFGH', 'active', \
          '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
    )
    .execute(&mut conn)
    .await
    .unwrap();
    conn.close().await.unwrap();

    let db = Database::open(&path).await.unwrap();
    let id = db.campaigns().await.unwrap()[0].id;
    let currencies: Vec<CurrencyDraft> = db
        .currencies(id)
        .await
        .unwrap()
        .iter()
        .map(|currency| CurrencyDraft {
            id: None,
            ..CurrencyDraft::from(currency)
        })
        .collect();
    assert_eq!(currencies, default_currencies());
    assert!(db.stalls(id).await.unwrap().is_empty());
    db.close().await;
}

#[tokio::test]
async fn the_game_master_reshapes_the_currencies() {
    let m = market().await;
    m.fund(m.toma, "3 po 4 pa").await;
    m.fund(m.mira, "1 pa").await;
    let currencies = m.db.currencies(m.id).await.unwrap();
    let usage = m.db.currency_usage(m.id).await.unwrap();
    assert_eq!(usage.get(&currencies[0].id), Some(&1));
    assert_eq!(usage.get(&currencies[1].id), Some(&2));
    assert_eq!(usage.get(&currencies[2].id), None);

    // Les pièces d'or changent de nom, l'argent disparaît, l'éclat arrive.
    let mut gold = CurrencyDraft::from(&currencies[0]);
    gold.name = "Couronne".into();
    gold.symbol = "cr".into();
    let shard = CurrencyDraft {
        id: None,
        name: "Éclat d'âme".into(),
        symbol: "éa".into(),
        value: None,
    };
    let kept: Vec<Currency> =
        m.db.set_currencies(
            m.id,
            &CurrenciesDraft {
                currencies: vec![shard, gold],
            }
            .normalized()
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[1].id, currencies[0].id);
    assert_eq!(m.coins(m.toma).await, "3 cr");
    assert_eq!(m.coins(m.mira).await, "");
}

#[tokio::test]
async fn gifts_reach_everyone_or_nobody() {
    let m = market().await;
    let full = jdr_core::trade::COINS_MAX;
    m.fund(m.mira, &format!("{full} po")).await;
    let gift = purse(&m.db, m.id, "2 po").await;
    let result = m.db.give_coins(m.id, &[m.toma, m.mira], &gift).await;
    assert_eq!(refusal(result), TradeRefusal::PurseFull);
    assert_eq!(m.coins(m.toma).await, "");
    m.fund(m.mira, "1 pa").await;
    m.db.give_coins(m.id, &[m.toma, m.mira, m.toma], &gift)
        .await
        .unwrap();
    assert_eq!(m.coins(m.toma).await, "2 po", "une seule fois chacun");
    assert_eq!(m.coins(m.mira).await, "2 po 1 pa");
}

#[tokio::test]
async fn buying_moves_coins_and_goods_together() {
    let m = market().await;
    m.settle(StallSettings {
        adjustment: 15,
        ..StallSettings::default()
    })
    .await;
    m.supply(3).await;
    m.fund(m.toma, "30 po").await;
    let line = m.stall().await.stock[0].id;
    let buyer = Trader::Player(m.alice);

    // Le prix vu n'est plus le bon : rien ne se fait.
    let result =
        m.db.buy_from_stall(m.id, m.osric, buyer, m.toma, (line, 2), Some(measure("20")))
            .await;
    assert_eq!(refusal(result), TradeRefusal::PriceChanged);
    let receipt =
        m.db.buy_from_stall(m.id, m.osric, buyer, m.toma, (line, 2), Some(measure("23")))
            .await
            .unwrap();
    assert_eq!(receipt.merchant, "Osric");
    assert_eq!(receipt.character, "Toma");
    assert_eq!(receipt.goods, "Épée ×2");
    assert_eq!(receipt.amount, "23 po");
    assert_eq!(m.coins(m.toma).await, "7 po");
    assert_eq!(m.bag(m.toma).await, [2]);
    assert_eq!(m.shelves().await, [(1, false)]);

    // Pas assez d'argent, puis pas assez de stock : rien ne bouge.
    let result =
        m.db.buy_from_stall(m.id, m.osric, buyer, m.toma, (line, 1), None)
            .await;
    assert_eq!(refusal(result), TradeRefusal::NotEnough);
    let result =
        m.db.buy_from_stall(m.id, m.osric, buyer, m.toma, (line, 2), None)
            .await;
    assert_eq!(refusal(result), TradeRefusal::NotInStock);
    assert_eq!(m.coins(m.toma).await, "7 po");
    assert_eq!(m.bag(m.toma).await, [2]);
    assert_eq!(m.shelves().await, [(1, false)]);

    // La monnaie est rendue, et le dernier exemplaire quitte l'étal.
    m.fund(m.toma, "12 po").await;
    m.db.buy_from_stall(m.id, m.osric, buyer, m.toma, (line, 1), None)
        .await
        .unwrap();
    assert_eq!(m.coins(m.toma).await, "5 pa");
    assert_eq!(m.bag(m.toma).await, [3]);
    assert!(m.shelves().await.is_empty());
    let result =
        m.db.buy_from_stall(m.id, m.osric, buyer, m.toma, (line, 1), None)
            .await;
    assert_eq!(refusal(result), TradeRefusal::Gone);
}

#[tokio::test]
async fn a_full_bag_costs_nothing() {
    let m = market().await;
    m.supply(1).await;
    m.fund(m.toma, "10 po").await;
    let pebble = priced(&m.db, m.id, "Caillou", "1").await;
    let pebbles: Vec<InventoryEntryDraft> = (0..jdr_core::inventory::INVENTORY_MAX)
        .map(|n| InventoryEntryDraft {
            id: None,
            item: pebble.id,
            rarity: None,
            quality: None,
            used: 0,
            quantity: 1,
            note: format!("n° {n}"),
            slot: None,
        })
        .collect();
    m.db.set_inventory(m.id, m.toma, &pebbles).await.unwrap();
    let line = m.stall().await.stock[0].id;
    let result =
        m.db.buy_from_stall(m.id, m.osric, GameMaster, m.toma, (line, 1), None)
            .await;
    assert_eq!(refusal(result), TradeRefusal::InventoryFull);
    assert_eq!(m.coins(m.toma).await, "10 po");
    assert_eq!(m.shelves().await, [(1, false)]);
}

#[tokio::test]
async fn players_only_trade_with_what_they_see_and_own() {
    let m = market().await;
    m.supply(5).await;
    m.fund(m.toma, "50 po").await;
    m.fund(m.mira, "50 po").await;
    let line = m.stall().await.stock[0].id;
    let alice = Trader::Player(m.alice);
    let buy = async |trader, character| {
        m.db.buy_from_stall(m.id, m.osric, trader, character, (line, 1), None)
            .await
    };
    hidden(buy(alice, m.mira).await);
    buy(alice, m.toma).await.unwrap();

    // Étal fermé : le MJ seul y fait affaire.
    let closed = StallSettings::default();
    assert!(!closed.open, "un nouvel étal est fermé");
    m.db.set_stall(m.id, m.osric, &closed).await.unwrap();
    hidden(buy(alice, m.toma).await);
    buy(GameMaster, m.toma).await.unwrap();

    // Marchand inconnu des joueurs.
    m.settle(StallSettings::default()).await;
    let secret = CharacterRole {
        kind: CharacterKind::Npc,
        ..CharacterRole::default()
    };
    m.db.set_character_role(m.id, m.osric, &secret)
        .await
        .unwrap();
    hidden(buy(alice, m.toma).await);

    // Un étal d'une autre campagne n'existe pas ici.
    let other = campaign(&m.db, "Le Val").await;
    let result =
        m.db.buy_from_stall(other, m.osric, GameMaster, m.toma, (line, 1), None)
            .await;
    hidden(result);

    // Un PNJ devenu personnage joueur ne tient plus d'étal, et n'en ouvre pas.
    m.db.set_character_role(m.id, m.osric, &CharacterRole::default())
        .await
        .unwrap();
    assert!(m.db.stalls(m.id).await.unwrap().is_empty());
    assert!(matches!(
        m.db.set_stall(m.id, m.osric, &StallSettings::default())
            .await,
        Err(DbError::NotFound)
    ));
}

#[tokio::test]
async fn selling_gives_coins_and_fills_the_stall() {
    let m = market().await;
    let alice = Trader::Player(m.alice);
    let entry = |used, quantity, slot| InventoryEntryDraft {
        id: None,
        item: m.sword.id,
        rarity: None,
        quality: None,
        used,
        quantity,
        note: String::new(),
        slot,
    };
    m.db.set_inventory(m.id, m.toma, &[entry(0, 3, None), entry(2, 1, None)])
        .await
        .unwrap();
    let bag = m.db.inventory(m.id, m.toma).await.unwrap();
    let (fresh, worn) = (bag[0].id, bag[1].id);
    let sell = async |entry, quantity| {
        m.db.sell_to_stall(m.id, m.osric, alice, m.toma, (entry, quantity), None)
            .await
    };
    // Moitié prix.
    let receipt = sell(fresh, 2).await.unwrap();
    assert_eq!(
        (receipt.goods.as_str(), receipt.amount.as_str()),
        ("Épée ×2", "10 po")
    );
    assert_eq!(m.coins(m.toma).await, "10 po");
    assert_eq!(m.bag(m.toma).await, [1, 1]);
    assert_eq!(m.shelves().await, [(2, false)]);
    assert_eq!(refusal(sell(fresh, 2).await), TradeRefusal::NotSoMany);

    // Deux charges sur quatre : moitié moins, et il ne revient pas en vente.
    sell(worn, 1).await.unwrap();
    assert_eq!(m.coins(m.toma).await, "12 po 5 pa");
    assert_eq!(m.shelves().await, [(2, false)]);
    assert_eq!(refusal(sell(worn, 1).await), TradeRefusal::NotCarried);

    // Le dernier rejoint les autres.
    sell(fresh, 1).await.unwrap();
    assert!(m.bag(m.toma).await.is_empty());
    assert_eq!(m.shelves().await, [(3, false)]);
}

#[tokio::test]
async fn a_reserved_copy_waits_for_its_buyer() {
    let m = market().await;
    let alice = Trader::Player(m.alice);
    m.settle(StallSettings {
        offers: vec![StallOffer {
            item: m.sword.id,
            max_quantity: 2,
        }],
        ..StallSettings::default()
    })
    .await;
    m.supply(2).await;
    m.fund(m.toma, "10 po").await;
    let line = m.stall().await.stock[0].id;
    let receipt =
        m.db.reserve_in_stall(m.id, m.osric, alice, m.toma, (line, false), None)
            .await
            .unwrap();
    assert_eq!(receipt.amount, "1 po");
    assert_eq!(m.coins(m.toma).await, "9 po");
    assert_eq!(m.shelves().await, [(1, false), (1, true)]);
    let kept = m.stall().await.stock[1].id;

    // Ni vendu à un autre, ni emporté par un réassort.
    m.fund(m.mira, "50 po").await;
    let result =
        m.db.buy_from_stall(m.id, m.osric, GameMaster, m.mira, (kept, 1), None)
            .await;
    assert_eq!(refusal(result), TradeRefusal::Reserved);
    let stall = m.db.restock(m.id, m.osric, &mut |_| 0).await.unwrap();
    assert!(stall.restocked_at.is_some());
    assert_eq!(stall.stock.len(), 2, "un lot tiré, un lot réservé");
    assert!(stall.line(kept).is_some());
    assert!(stall.line(line).is_none(), "l'ancien stock est parti");

    // L'acompte est déduit.
    m.db.buy_from_stall(m.id, m.osric, alice, m.toma, (kept, 1), Some(measure("9")))
        .await
        .unwrap();
    assert_eq!(m.coins(m.toma).await, "");
    assert_eq!(m.bag(m.toma).await, [1]);
}

#[tokio::test]
async fn giving_up_costs_the_deposit_unless_the_game_master_decides() {
    let m = market().await;
    let alice = Trader::Player(m.alice);
    m.supply(2).await;
    m.fund(m.toma, "10 po").await;
    let reserve = async |trader, free| {
        let line = m.stall().await.stock[0].id;
        m.db.reserve_in_stall(m.id, m.osric, trader, m.toma, (line, free), None)
            .await
            .unwrap();
        let stall = m.stall().await;
        stall
            .stock
            .iter()
            .find(|l| l.reserved.is_some())
            .unwrap()
            .id
    };
    let release = async |trader, line| m.db.release_in_stall(m.id, m.osric, trader, line).await;

    let line = reserve(alice, false).await;
    let bruno = Trader::Player(m.gm.id);
    hidden(release(bruno, line).await);
    assert_eq!(release(alice, line).await.unwrap().amount, "");
    assert_eq!(m.coins(m.toma).await, "9 po", "acompte perdu");
    assert_eq!(m.shelves().await, [(2, false)], "il rejoint les autres");

    let line = reserve(alice, false).await;
    assert_eq!(release(GameMaster, line).await.unwrap().amount, "1 po");
    assert_eq!(m.coins(m.toma).await, "9 po", "acompte rendu");

    let line = reserve(GameMaster, true).await;
    assert_eq!(m.coins(m.toma).await, "9 po", "offert par le MJ");
    release(GameMaster, line).await.unwrap();
    let line = m.stall().await.stock[0].id;
    assert_eq!(
        refusal(release(GameMaster, line).await),
        TradeRefusal::NotReserved
    );

    // Retirer le lot, l'objet ou l'étal rend aussi l'acompte.
    let line = reserve(alice, false).await;
    assert_eq!(m.coins(m.toma).await, "8 po");
    m.db.set_stock_quantity(m.id, m.osric, line, 0)
        .await
        .unwrap();
    assert_eq!(m.coins(m.toma).await, "9 po");
    reserve(alice, false).await;
    m.db.delete_stall(m.id, m.osric).await.unwrap();
    assert_eq!(m.coins(m.toma).await, "9 po");
    m.settle(StallSettings::default()).await;
    m.supply(1).await;
    reserve(alice, false).await;
    m.db.delete_item(m.id, m.sword.id).await.unwrap();
    assert_eq!(m.coins(m.toma).await, "9 po");

    // Un marchand qui ne réserve pas refuse les joueurs, pas le MJ.
    let axe = priced(&m.db, m.id, "Hache", "10").await;
    m.settle(StallSettings {
        reserves: false,
        ..StallSettings::default()
    })
    .await;
    let draft = StockDraft {
        item: axe.id,
        rarity: None,
        quality: None,
        quantity: 1,
    };
    m.db.add_stock(m.id, m.osric, &draft).await.unwrap();
    let line = m.stall().await.stock[0].id;
    let result =
        m.db.reserve_in_stall(m.id, m.osric, alice, m.toma, (line, false), None)
            .await;
    assert_eq!(refusal(result), TradeRefusal::NoReservation);
    reserve(GameMaster, false).await;
}

#[tokio::test]
async fn the_last_copy_is_sold_once() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("jdr-tool.db"))
        .await
        .unwrap();
    let m = Market::new(db).await;
    m.fund(m.toma, "100 po").await;
    m.fund(m.mira, "100 po").await;
    for round in 1..=10 {
        m.supply(1).await;
        let line = m.stall().await.stock[0].id;
        let buy = |character| {
            m.db.buy_from_stall(m.id, m.osric, GameMaster, character, (line, 1), None)
        };
        let (first, second) = tokio::join!(buy(m.toma), buy(m.mira));
        let (won, lost) = if first.is_ok() {
            (first, second)
        } else {
            (second, first)
        };
        won.unwrap();
        assert_eq!(refusal(lost), TradeRefusal::Gone);
        let mut sold = 0;
        for hero in [m.toma, m.mira] {
            sold += m.bag(hero).await.iter().sum::<u32>();
        }
        assert_eq!(sold, round);
        assert!(m.shelves().await.is_empty());
    }
    m.db.close().await;
}

#[tokio::test]
async fn a_lost_rarity_lowers_the_ceiling() {
    let m = market().await;
    let rarities = m.db.rarities(m.id).await.unwrap();
    m.settle(StallSettings {
        max_rarity: Some(rarities[2].id),
        ..StallSettings::default()
    })
    .await;
    let rare = StockDraft {
        item: m.sword.id,
        rarity: Some(rarities[2].id),
        quality: None,
        quantity: 1,
    };
    m.db.add_stock(m.id, m.osric, &rare).await.unwrap();
    let mut drafts: Vec<RarityDraft> = rarities.iter().map(Into::into).collect();
    drafts.remove(2);
    m.db.set_rarities(m.id, &RaritiesDraft { rarities: drafts })
        .await
        .unwrap();
    let stall = m.stall().await;
    assert_eq!(stall.settings.max_rarity, Some(rarities[1].id));
    assert_eq!(stall.stock[0].rarity, None);
    let mut drafts: Vec<RarityDraft> =
        m.db.rarities(m.id)
            .await
            .unwrap()
            .iter()
            .map(Into::into)
            .collect();
    drafts.drain(..2);
    m.db.set_rarities(m.id, &RaritiesDraft { rarities: drafts })
        .await
        .unwrap();
    assert_eq!(
        m.stall().await.settings.max_rarity,
        Some(rarities[3].id),
        "à défaut, la première qui reste"
    );
}

/// Un étal garni et réservé, des bourses pleines.
async fn busy() -> Market {
    let m = market().await;
    let rarities = m.db.rarities(m.id).await.unwrap();
    m.settle(StallSettings {
        slots: 7,
        adjustment: -20,
        max_rarity: Some(rarities[3].id),
        buy_categories: vec![ItemCategory::Weapon],
        deposit_percent: 25,
        offers: vec![StallOffer {
            item: m.sword.id,
            max_quantity: 4,
        }],
        ..StallSettings::default()
    })
    .await;
    m.supply(3).await;
    m.fund(m.toma, "12 po 5 pc").await;
    m.fund(m.osric, "3 pa").await;
    let line = m.stall().await.stock[0].id;
    m.db.reserve_in_stall(m.id, m.osric, GameMaster, m.toma, (line, false), None)
        .await
        .unwrap();
    assert_eq!(m.coins(m.toma).await, "10 po 5 pc");
    m
}

async fn find(db: &Database, campaign: CampaignId, name: &str) -> CharacterId {
    let all = db.characters(campaign).await.unwrap();
    all.iter()
        .find(|c| c.character.name == name)
        .unwrap()
        .character
        .id
}

async fn described(db: &Database, campaign: CampaignId, name: &str) -> String {
    let currencies = db.currencies(campaign).await.unwrap();
    let id = find(db, campaign, name).await;
    db.purse(campaign, id).await.unwrap().describe(&currencies)
}

#[tokio::test]
async fn trade_survives_export_and_import() {
    let m = busy().await;
    let export = m.db.export_campaign(m.id, "tests").await.unwrap();
    let json = serde_json::to_vec(&export).unwrap();
    let export: CampaignExport = serde_json::from_slice(&json).unwrap();
    let copy =
        m.db.import_campaign(&export.validated().unwrap(), &HashMap::new(), &m.gm)
            .await
            .unwrap()
            .id;
    assert_eq!(described(&m.db, copy, "Toma").await, "10 po 5 pc");
    assert_eq!(described(&m.db, copy, "Osric").await, "3 pa");
    let stall = m.db.stalls(copy).await.unwrap().pop().unwrap();
    let toma = find(&m.db, copy, "Toma").await;
    let sword = m.db.items(copy).await.unwrap()[0].id;
    let before = m.stall().await;
    let rarities = m.db.rarities(copy).await.unwrap();
    assert_eq!(
        stall.settings,
        StallSettings {
            max_rarity: Some(rarities[3].id),
            offers: vec![StallOffer {
                item: sword,
                max_quantity: 4
            }],
            ..before.settings
        }
    );
    assert_eq!(stall.stock.len(), 2);
    assert_eq!(stall.stock[0].quantity, 2);
    let reserved = stall.stock[1].reserved.unwrap();
    assert_eq!((reserved.character, reserved.deposit), (toma, measure("2")));

    // Un fichier d'avant les monnaies reçoit celles de départ.
    let mut old: serde_json::Value = serde_json::from_slice(&json).unwrap();
    old["rules"].as_object_mut().unwrap().remove("currencies");
    for character in old["characters"].as_array_mut().unwrap() {
        let character = character.as_object_mut().unwrap();
        character.remove("purse");
        character.remove("stall");
    }
    let old: CampaignExport = serde_json::from_value(old).unwrap();
    let copy =
        m.db.import_campaign(&old.validated().unwrap(), &HashMap::new(), &m.gm)
            .await
            .unwrap()
            .id;
    assert_eq!(m.db.currencies(copy).await.unwrap().len(), 3);
    assert_eq!(described(&m.db, copy, "Toma").await, "");
    assert!(m.db.stalls(copy).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_pack_brings_a_merchant_without_customers() {
    let m = busy().await;
    let manifest = PackManifest {
        id: uuid::Uuid::from_u128(0x78),
        name: "Boutiques".into(),
        version: "1.0".into(),
        author: "BlaMacfly".into(),
        description: String::new(),
        license: "CC BY 4.0".into(),
    };
    let pack =
        m.db.export_content_pack(m.id, manifest, &[m.osric], "essai")
            .await
            .unwrap()
            .validated()
            .unwrap();
    assert_eq!(pack.contents().currencies, 3);
    let stock = &pack.characters[0].stall.as_ref().unwrap().stock;
    assert_eq!(stock.len(), 2);
    assert!(stock.iter().all(|line| line.reserved_for.is_none()));

    // La campagne d'arrivée a ses propres monnaies : la bourse s'y plie.
    let target = campaign(&m.db, "Le Val").await;
    let crowns = CurrenciesDraft {
        currencies: vec![CurrencyDraft {
            id: None,
            name: "Denier".into(),
            symbol: "d".into(),
            value: Some(measure("0,05")),
        }],
    };
    m.db.set_currencies(target, &crowns).await.unwrap();
    let report =
        m.db.apply_content_pack(target, &pack, &HashMap::new(), &m.gm)
            .await
            .unwrap();
    assert_eq!(report.added.currencies, 0);
    assert_eq!(described(&m.db, target, "Osric").await, "6 d");
    let stall = m.db.stalls(target).await.unwrap().pop().unwrap();
    assert_eq!(stall.settings.slots, 7);
    assert_eq!(stall.settings.offers.len(), 1);
    assert_eq!(stall.stock.len(), 2);

    // Sans aucune monnaie, elle reçoit celles du pack.
    let bare = campaign(&m.db, "La Côte").await;
    m.db.set_currencies(bare, &CurrenciesDraft { currencies: vec![] })
        .await
        .unwrap();
    let report =
        m.db.apply_content_pack(bare, &pack, &HashMap::new(), &m.gm)
            .await
            .unwrap();
    assert_eq!(report.added.currencies, 3);
    assert_eq!(described(&m.db, bare, "Osric").await, "3 pa");
}

#[tokio::test]
async fn coins_follow_a_character_to_another_campaign() {
    let m = busy().await;
    let target = campaign(&m.db, "Le Val").await;
    m.db.transfer_character(m.id, m.toma, target).await.unwrap();
    assert_eq!(
        described(&m.db, target, "Toma").await,
        "12 po 5 pc",
        "acompte rendu"
    );
    assert_eq!(m.shelves().await, [(2, false), (1, false)]);
    m.db.transfer_character(m.id, m.osric, target)
        .await
        .unwrap();
    assert!(m.db.stalls(target).await.unwrap().is_empty());
    assert_eq!(described(&m.db, target, "Osric").await, "3 pa");
}

#[tokio::test]
async fn a_template_hands_down_its_stall() {
    let m = busy().await;
    let template = CharacterRole {
        kind: CharacterKind::Npc,
        template: true,
        ..CharacterRole::default()
    };
    m.db.set_character_role(m.id, m.osric, &template)
        .await
        .unwrap();
    for (kind, stalls) in [(CharacterKind::Npc, 1), (CharacterKind::Player, 0)] {
        let copies = TemplateCopies {
            name: "Copie".into(),
            count: 1,
            kind,
        };
        let copy = m.db.copy_template(m.id, m.osric, &copies).await.unwrap();
        let copy = copy[0].id;
        assert_eq!(m.coins(copy).await, "3 pa");
        let stall = m.db.stall(m.id, copy).await;
        assert_eq!(usize::from(stall.is_ok()), stalls);
        if let Ok(stall) = stall {
            assert_eq!(stall.settings, m.stall().await.settings);
            assert_eq!(stall.stock.len(), 2);
            assert!(stall.stock.iter().all(|line| line.reserved.is_none()));
        }
    }
}
