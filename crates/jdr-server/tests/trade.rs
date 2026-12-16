//! Monnaies et marchands de bout en bout : le MJ règle les monnaies et les
//! étals, un joueur achète, vend et réserve, et n'en voit pas davantage.

mod common;

use axum::http::StatusCode;
use common::{Browser, Reply, TestServer};
use jdr_core::{Campaign, Character, InventoryEntry, ItemDefinition};
use jdr_shared::{
    ApiError, HistoryPage, ItemCatalogView, MarketView, PlayerMarket, StallHold, routes,
};
use serde_json::{Value, json};

struct Table {
    gm: Browser,
    alice: Browser,
    campaign: Campaign,
    toma: Character,
    osric: Character,
    sword: ItemDefinition,
}

impl Table {
    async fn new(server: &TestServer) -> Self {
        let gm = server.gm().await;
        let campaign = gm.create_campaign("La Marche grise").await;
        let id = campaign.id;
        gm.put(
            &format!("/api/campaigns/{id}"),
            json!({ "name": "La Marche grise", "status": "active" }),
        )
        .await
        .expect(StatusCode::OK);
        gm.put(
            &routes::campaign_access(id),
            json!({ "join_policy": "open", "players_see_party": true }),
        )
        .await
        .expect(StatusCode::OK);
        let alice = server.player("Alice").await;
        alice
            .post(
                "/api/join",
                json!({ "code": campaign.access_code.to_string() }),
            )
            .await
            .expect(StatusCode::OK);
        let character = async |body: Value| -> Character {
            gm.post(&format!("/api/campaigns/{id}/characters"), body)
                .await
                .expect(StatusCode::CREATED)
                .json()
        };
        let toma = character(json!({ "name": "Toma" })).await;
        let role = json!({ "kind": "npc", "revealed": true });
        let osric = character(json!({ "name": "Osric", "role": role })).await;
        let player = alice.me().await.player.unwrap().id;
        gm.put(
            &format!("/api/campaigns/{id}/characters/{}/owner", toma.id),
            json!({ "owner": player }),
        )
        .await
        .expect(StatusCode::OK);
        let catalog: ItemCatalogView = gm
            .post(
                &routes::campaign_items(id),
                json!({ "category": "weapon", "name": "Épée", "value": 10 }),
            )
            .await
            .expect(StatusCode::CREATED)
            .json();
        Self {
            gm,
            alice,
            toma,
            osric,
            sword: catalog.items[0].clone(),
            campaign,
        }
    }

    fn at(&self, rest: &str) -> String {
        routes::market(self.campaign.id, rest)
    }

    /// Une adresse de l'étal d'Osric.
    fn stall(&self, rest: &str) -> String {
        self.at(&format!("/stalls/{}{rest}", self.osric.id))
    }

    fn player_stall(&self, rest: &str) -> String {
        routes::player_market(
            self.campaign.id,
            &format!("/stalls/{}{rest}", self.osric.id),
        )
    }

    async fn market(&self) -> MarketView {
        self.gm
            .get(&self.at(""))
            .await
            .expect(StatusCode::OK)
            .json()
    }

    async fn seen(&self) -> PlayerMarket {
        self.alice
            .get(&routes::player_market(self.campaign.id, ""))
            .await
            .expect(StatusCode::OK)
            .json()
    }

    /// Ouvre l'étal avec trois épées, et donne 30 po à Toma.
    async fn open(&self, settings: Value) {
        let mut open = json!({ "open": true });
        open.as_object_mut()
            .unwrap()
            .extend(settings.as_object().unwrap().clone());
        self.gm
            .put(&self.stall(""), open)
            .await
            .expect(StatusCode::OK);
        self.gm
            .post(
                &self.stall("/stock"),
                json!({ "item": self.sword.id, "quantity": 3 }),
            )
            .await
            .expect(StatusCode::OK);
        let gold = self.market().await.currencies[0].id;
        self.gm
            .post(
                &self.at("/give"),
                json!({ "characters": [self.toma.id], "coins": { gold.to_string(): 30 } }),
            )
            .await
            .expect(StatusCode::OK);
    }

    async fn money(&self) -> String {
        let seen = self.seen().await;
        seen.purses
            .get(&self.toma.id)
            .map(|purse| purse.describe(&seen.currencies))
            .unwrap_or_default()
    }

    async fn bag(&self) -> Vec<InventoryEntry> {
        self.gm
            .get(&routes::campaign_character_inventory(
                self.campaign.id,
                self.toma.id,
            ))
            .await
            .expect(StatusCode::OK)
            .json()
    }
}

#[track_caller]
fn refused(reply: &Reply, status: StatusCode, message: &str) {
    let error: ApiError = reply.expect(status).json();
    assert_eq!(error.message, message);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_player_does_business() {
    let server = TestServer::new().await;
    let table = Table::new(&server).await;
    table.open(json!({ "adjustment": 20 })).await;
    let seen = table.seen().await;
    assert_eq!(seen.currencies.len(), 3);
    assert_eq!(table.money().await, "30 po");
    let stall = &seen.stalls[0];
    assert_eq!((stall.name.as_str(), stall.reserves), ("Osric", true));
    assert_eq!(stall.buyback.as_ref().unwrap().percent, 50);
    let line = &stall.lines[0];
    assert_eq!(line.price.to_string(), "12");
    assert_eq!(line.deposit.to_string(), "1,2");
    assert_eq!((line.quantity, line.hold), (3, StallHold::Free));
    assert_eq!(line.rarity.as_ref().unwrap().name, "Commun");

    // Achat, au prix affiché.
    let buy = |seen: f64, quantity: u32| json!({ "character": table.toma.id, "line": line.id, "quantity": quantity, "seen": seen });
    let buying = table.player_stall("/buy");
    refused(
        &table.alice.post(&buying, buy(10.0, 1)).await,
        StatusCode::CONFLICT,
        "Le prix vient de changer : vérifiez-le avant de recommencer.",
    );
    refused(
        &table.alice.post(&buying, buy(36.0, 3)).await,
        StatusCode::CONFLICT,
        "Il n'y a pas assez d'argent dans la bourse.",
    );
    assert_eq!(table.money().await, "30 po");
    assert!(table.bag().await.is_empty());
    let after: PlayerMarket = table
        .alice
        .post(&buying, buy(12.0, 1))
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(after.stalls[0].lines[0].quantity, 2);
    assert_eq!(table.money().await, "18 po");
    let bag = table.bag().await;
    assert_eq!((bag.len(), bag[0].quantity), (1, 1));

    // Réservation : un exemplaire se sépare du lot.
    let reserve = json!({ "character": table.toma.id, "line": line.id, "free": true });
    let after: PlayerMarket = table
        .alice
        .post(&table.player_stall("/reserve"), reserve)
        .await
        .expect(StatusCode::OK)
        .json();
    let kept = after.stalls[0]
        .lines
        .iter()
        .find(|line| line.hold != StallHold::Free)
        .unwrap();
    assert!(matches!(
        kept.hold,
        StallHold::Mine { character, deposit }
            if character == table.toma.id && deposit.to_string() == "1,2"
    ));
    assert_eq!(
        table.money().await,
        "16 po 8 pa",
        "un joueur paie l'acompte"
    );
    table
        .alice
        .post(&table.player_stall("/release"), json!({ "line": kept.id }))
        .await
        .expect(StatusCode::OK);
    assert_eq!(table.money().await, "16 po 8 pa");

    // Vente de l'épée achetée.
    let sale = json!({
        "character": table.toma.id, "entry": bag[0].id, "quantity": 1, "seen": 5,
    });
    table
        .alice
        .post(&table.player_stall("/sell"), sale)
        .await
        .expect(StatusCode::OK);
    assert_eq!(table.money().await, "21 po 8 pa");
    assert!(table.bag().await.is_empty());
    assert_eq!(table.market().await.stalls[0].stock[0].quantity, 3);

    let history: HistoryPage = table
        .gm
        .get(&format!("/api/campaigns/{}/history", table.campaign.id))
        .await
        .expect(StatusCode::OK)
        .json();
    let told: Vec<(Option<&str>, String)> = history.entries[..4]
        .iter()
        .map(|entry| (entry.actor.as_deref(), entry.description()))
        .collect();
    let alice = Some("Alice");
    assert_eq!(
        told,
        [
            (alice, "Osric — achète à Toma : Épée pour 5 po".to_owned()),
            (
                alice,
                "Osric — annule la réservation de Toma : Épée".to_owned()
            ),
            (
                alice,
                "Osric — réserve à Toma : Épée, acompte de 1 po 2 pa".to_owned()
            ),
            (alice, "Osric — vend à Toma : Épée pour 12 po".to_owned()),
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_player_sees_only_open_stalls_and_their_own_purse() {
    let server = TestServer::new().await;
    let table = Table::new(&server).await;
    table
        .open(json!({ "offers": [{ "item": table.sword.id, "max_quantity": 5 }] }))
        .await;
    let gold = table.market().await.currencies[0].id.to_string();
    let purse = table.at(&format!("/purses/{}", table.osric.id));
    table
        .gm
        .put(&purse, json!({ gold: 999 }))
        .await
        .expect(StatusCode::OK);
    let raw = table
        .alice
        .get(&routes::player_market(table.campaign.id, ""))
        .await
        .text();
    for secret in ["999", "offers", "adjustment", "max_rarity"] {
        assert!(
            !raw.contains(secret),
            "« {secret} » ne se montre pas : {raw}"
        );
    }
    let line = table.seen().await.stalls[0].lines[0].id;
    let buy = json!({ "character": table.toma.id, "line": line, "quantity": 1 });
    let closed = "Cet étal n'existe pas, ou n'est plus ouvert.";

    // Traiter pour un personnage qui n'est pas à soi.
    let other = json!({ "character": table.osric.id, "line": line, "quantity": 1 });
    refused(
        &table.alice.post(&table.player_stall("/buy"), other).await,
        StatusCode::NOT_FOUND,
        closed,
    );
    // Étal fermé.
    table
        .gm
        .put(&table.stall(""), json!({ "open": false }))
        .await
        .expect(StatusCode::OK);
    assert!(table.seen().await.stalls.is_empty());
    refused(
        &table
            .alice
            .post(&table.player_stall("/buy"), buy.clone())
            .await,
        StatusCode::NOT_FOUND,
        closed,
    );
    // Le MJ peut toujours vendre.
    table
        .gm
        .post(&table.stall("/buy"), buy)
        .await
        .expect(StatusCode::OK);
    assert_eq!(table.money().await, "20 po");

    // Un joueur étranger à la campagne n'a pas de marché.
    let bruno = server.player("Bruno").await;
    bruno
        .get(&routes::player_market(table.campaign.id, ""))
        .await
        .expect(StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_game_master_runs_the_market() {
    let server = TestServer::new().await;
    let table = Table::new(&server).await;
    let gm = &table.gm;

    // Des monnaies qui ne se rendent pas la monnaie sont refusées.
    let reply = gm
        .put(
            &table.at("/currencies"),
            json!({ "currencies": [
                { "name": "Or", "symbol": "po", "value": 1 },
                { "name": "Tiers", "symbol": "t", "value": 0.3 },
            ] }),
        )
        .await;
    let error: ApiError = reply.expect(StatusCode::UNPROCESSABLE_ENTITY).json();
    assert_eq!(error.fields.len(), 1, "{error:?}");

    // Un personnage joueur ne tient pas d'étal.
    let reply = gm
        .put(&table.at(&format!("/stalls/{}", table.toma.id)), json!({}))
        .await;
    refused(
        &reply,
        StatusCode::NOT_FOUND,
        "Un personnage joueur ne tient pas d'étal : choisissez un PNJ.",
    );
    refused(
        &gm.post(&table.at("/restock"), json!({})).await,
        StatusCode::CONFLICT,
        "Aucun étal n'a de catalogue où piocher.",
    );

    // Réassort : l'unique objet du catalogue, en quantité tirée au sort.
    gm.put(
        &table.stall(""),
        json!({ "open": true, "offers": [{ "item": table.sword.id, "max_quantity": 5 }] }),
    )
    .await
    .expect(StatusCode::OK);
    for rest in ["/restock", &format!("/stalls/{}/restock", table.osric.id)] {
        let market: MarketView = gm
            .post(&table.at(rest), json!({}))
            .await
            .expect(StatusCode::OK)
            .json();
        let stock = &market.stalls[0].stock;
        assert_eq!(stock.len(), 1);
        assert!((1..=5).contains(&stock[0].quantity));
        assert!(market.stalls[0].restocked_at.is_some());
    }
    let line = table.market().await.stalls[0].stock[0].id;
    let at = table.stall(&format!("/stock/{line}"));
    gm.put(&at, json!({ "quantity": 0 }))
        .await
        .expect(StatusCode::UNPROCESSABLE_ENTITY);
    let market: MarketView = gm
        .put(&at, json!({ "quantity": 12 }))
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(market.stalls[0].stock[0].quantity, 12);
    let market: MarketView = gm
        .delete_with(&at, json!({}))
        .await
        .expect(StatusCode::OK)
        .json();
    assert!(market.stalls[0].stock.is_empty());
    let market: MarketView = gm
        .delete_with(&table.stall(""), json!({}))
        .await
        .expect(StatusCode::OK)
        .json();
    assert!(market.stalls.is_empty());

    // Un don sans destinataire ou sans pièce ne veut rien dire.
    let gold = market.currencies[0].id.to_string();
    for (body, field) in [
        (
            json!({ "characters": [], "coins": { gold.clone(): 3 } }),
            "characters",
        ),
        (
            json!({ "characters": [table.toma.id], "coins": {} }),
            "coins",
        ),
    ] {
        let reply = gm.post(&table.at("/give"), body).await;
        let error: ApiError = reply.expect(StatusCode::UNPROCESSABLE_ENTITY).json();
        assert_eq!(error.fields[0].field, field);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn goods_on_display_show_their_picture() {
    /// PNG de 1 × 1 pixel.
    const PNG: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8,
        0xCF, 0xC0, 0xF0, 0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    let server = TestServer::new().await;
    let table = Table::new(&server).await;
    let catalog: ItemCatalogView = table
        .gm
        .upload(
            &routes::campaign_item_image(table.campaign.id, table.sword.id),
            "image/png",
            PNG.to_vec(),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    let image = routes::asset(catalog.items[0].image.unwrap());
    table.alice.get(&image).await.expect(StatusCode::NOT_FOUND);
    table.open(json!({})).await;
    table.alice.get(&image).await.expect(StatusCode::OK);
}
