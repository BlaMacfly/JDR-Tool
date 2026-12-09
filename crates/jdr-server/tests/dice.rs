//! Lanceur de dés : tirages par le serveur, visibilité des lancers, règles de
//! lancer du MJ, de bout en bout à travers l'API.

mod common;

use std::collections::BTreeSet;

use axum::http::StatusCode;
use common::{Browser, TestServer};
use jdr_core::{Campaign, Character, DiceRules};
use jdr_shared::{ApiError, DiceRollPage, DiceRollView, HistoryPage};
use serde_json::{Value, json};

/// Campagne « En cours », ouverte à tous, et deux joueurs entrés.
struct Table {
    server: TestServer,
    gm: Browser,
    campaign: Campaign,
    alice: Browser,
    bruno: Browser,
}

async fn table() -> Table {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = gm.create_campaign("La Marche grise").await;
    gm.put(
        &format!("/api/campaigns/{}", campaign.id),
        json!({ "name": "La Marche grise", "status": "active" }),
    )
    .await
    .expect(StatusCode::OK);
    gm.put(
        &format!("/api/campaigns/{}/access", campaign.id),
        json!({ "join_policy": "open", "players_see_party": true }),
    )
    .await
    .expect(StatusCode::OK);
    let alice = joined(&server, &campaign, "Alice").await;
    let bruno = joined(&server, &campaign, "Bruno").await;
    Table {
        server,
        gm,
        campaign,
        alice,
        bruno,
    }
}

async fn joined(server: &TestServer, campaign: &Campaign, name: &str) -> Browser {
    let browser = server.player(name).await;
    browser
        .post(
            "/api/join",
            json!({ "code": campaign.access_code.to_string() }),
        )
        .await
        .expect(StatusCode::OK);
    browser
}

impl Table {
    fn gm_rolls(&self) -> String {
        format!("/api/campaigns/{}/rolls", self.campaign.id)
    }

    fn player_rolls(&self) -> String {
        format!("/api/player/campaigns/{}/rolls", self.campaign.id)
    }

    fn gm_rules(&self) -> String {
        format!("/api/campaigns/{}/dice-rules", self.campaign.id)
    }

    fn player_rules(&self) -> String {
        format!("/api/player/campaigns/{}/dice-rules", self.campaign.id)
    }

    async fn gm_roll(&self, body: Value) -> DiceRollView {
        self.gm
            .post(&self.gm_rolls(), body)
            .await
            .expect(StatusCode::CREATED)
            .json()
    }

    async fn player_roll(&self, player: &Browser, body: Value) -> DiceRollView {
        player
            .post(&self.player_rolls(), body)
            .await
            .expect(StatusCode::CREATED)
            .json()
    }

    async fn labels_seen_by(&self, browser: &Browser, uri: &str) -> Vec<String> {
        let page: DiceRollPage = browser.get(uri).await.expect(StatusCode::OK).json();
        page.rolls.into_iter().map(|roll| roll.label).collect()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn rolls_are_drawn_by_the_server_and_shown_to_the_right_people() {
    let t = table().await;

    let roll = t
        .gm_roll(json!({ "expression": "D20 + 5", "label": " Initiative " }))
        .await;
    assert_eq!(roll.roll.expression, "1d20+5");
    assert!((6..=25).contains(&roll.roll.total), "{}", roll.roll.total);
    assert_eq!(roll.label, "Initiative");
    assert!(roll.by_gm && roll.mine);
    assert_eq!(roll.roller_name, "Maître du jeu");

    t.gm_roll(json!({ "expression": "1d100", "label": "secret", "visibility": "private" }))
        .await;
    let alice_roll = t
        .player_roll(
            &t.alice,
            json!({ "expression": "2d20kh1", "label": "Alice" }),
        )
        .await;
    assert!(alice_roll.mine && !alice_roll.by_gm);
    t.player_roll(
        &t.bruno,
        json!({ "expression": "1d6", "label": "privé de Bruno", "visibility": "private" }),
    )
    .await;

    assert_eq!(
        t.labels_seen_by(&t.gm, &t.gm_rolls()).await,
        ["privé de Bruno", "Alice", "secret", "Initiative"]
    );
    assert_eq!(
        t.labels_seen_by(&t.alice, &t.player_rolls()).await,
        ["Alice", "Initiative"]
    );
    assert_eq!(
        t.labels_seen_by(&t.bruno, &t.player_rolls()).await,
        ["privé de Bruno", "Alice", "Initiative"]
    );

    // « mine » dépend de qui regarde.
    let seen_by_bruno: DiceRollPage = t.bruno.get(&t.player_rolls()).await.json();
    let mine: Vec<bool> = seen_by_bruno.rolls.iter().map(|r| r.mine).collect();
    assert_eq!(mine, [true, false, false]);
}

#[tokio::test(flavor = "multi_thread")]
async fn every_face_comes_up_and_none_other() {
    let t = table().await;
    let mut faces = BTreeSet::new();
    for _ in 0..40 {
        let roll = t.gm_roll(json!({ "expression": "5d6" })).await;
        let jdr_dice::RolledKind::Dice { results, .. } = &roll.roll.terms[0].kind else {
            panic!("pas de dés dans le lancer");
        };
        assert_eq!(results.len(), 5);
        let sum: u32 = results.iter().map(|die| die.value).sum();
        assert_eq!(i64::from(sum), roll.roll.total);
        faces.extend(results.iter().map(|die| die.value));
    }
    // 200 dés : chaque face est sortie, aucune autre.
    assert_eq!(faces, (1..=6).collect());
}

#[tokio::test(flavor = "multi_thread")]
async fn bad_rolls_and_forbidden_rolls_are_refused() {
    let t = table().await;

    let reply = t
        .alice
        .post(&t.player_rolls(), json!({ "expression": "1d20 +" }))
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    let error: ApiError = reply.json();
    assert!(error.fields.iter().any(|f| f.field == "expression"));

    // Le MJ interdit les lancers privés aux joueurs : lui peut toujours.
    t.gm.put(&t.gm_rules(), json!({ "players_roll_privately": false }))
        .await
        .expect(StatusCode::OK);
    t.alice
        .post(
            &t.player_rolls(),
            json!({ "expression": "1d20", "visibility": "private" }),
        )
        .await
        .expect(StatusCode::FORBIDDEN);
    t.gm_roll(json!({ "expression": "1d20", "visibility": "private" }))
        .await;

    // Un personnage confié à un autre joueur.
    let elara: Character =
        t.gm.post(
            &format!("/api/campaigns/{}/characters", t.campaign.id),
            json!({ "name": "Elara" }),
        )
        .await
        .expect(StatusCode::CREATED)
        .json();
    let bruno_id = t.bruno.me().await.player.unwrap().id;
    t.gm.put(
        &format!(
            "/api/campaigns/{}/characters/{}/owner",
            t.campaign.id, elara.id
        ),
        json!({ "owner": bruno_id }),
    )
    .await
    .expect(StatusCode::OK);
    t.alice
        .post(
            &t.player_rolls(),
            json!({ "expression": "1d20", "character": elara.id }),
        )
        .await
        .expect(StatusCode::FORBIDDEN);
    let for_elara = t
        .player_roll(
            &t.bruno,
            json!({ "expression": "1d20", "character": elara.id }),
        )
        .await;
    assert_eq!(for_elara.character_name.as_deref(), Some("Elara"));
    // Le MJ lance pour n'importe quel personnage de la campagne.
    t.gm_roll(json!({ "expression": "1d20", "character": elara.id }))
        .await;

    // Un joueur pas encore accepté, ou étranger à la campagne.
    t.gm.put(
        &format!("/api/campaigns/{}/access", t.campaign.id),
        json!({ "join_policy": "approval", "players_see_party": true }),
    )
    .await
    .expect(StatusCode::OK);
    let carla = joined(&t.server, &t.campaign, "Carla").await;
    carla
        .post(&t.player_rolls(), json!({ "expression": "1d20" }))
        .await
        .expect(StatusCode::FORBIDDEN);
    carla
        .get(&t.player_rolls())
        .await
        .expect(StatusCode::FORBIDDEN);
    let stranger = t.server.player("Denis").await;
    stranger
        .get(&t.player_rolls())
        .await
        .expect(StatusCode::NOT_FOUND);
    // Un joueur ne passe pas par les routes du MJ.
    t.alice
        .post(&t.gm_rolls(), json!({ "expression": "1d20" }))
        .await
        .expect(StatusCode::UNAUTHORIZED);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_game_master_sets_the_rolling_rules() {
    let t = table().await;
    let defaults: DiceRules = t.gm.get(&t.gm_rules()).await.json();
    assert_eq!(defaults, DiceRules::default());

    let reply =
        t.gm.put(
            &t.gm_rules(),
            json!({ "presets": [
                { "name": "Avantage", "expression": "2D20 kh" },
                { "name": "", "expression": "3d" }
            ] }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    let error: ApiError = reply.json();
    let fields: Vec<&str> = error.fields.iter().map(|f| f.field.as_str()).collect();
    assert_eq!(fields, ["presets.1.name", "presets.1.expression"]);

    let saved: DiceRules =
        t.gm.put(
            &t.gm_rules(),
            json!({ "presets": [
                { "name": "Avantage", "expression": "2D20 kh" },
                { "name": "Perception passive", "expression": "1d20+3", "for_players": false }
            ], "players_roll_privately": false }),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(saved.presets[0].expression, "2d20kh1");
    assert_eq!(t.gm.get(&t.gm_rules()).await.json::<DiceRules>(), saved);

    let seen: DiceRules = t
        .alice
        .get(&t.player_rules())
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(seen.presets.len(), 1);
    assert_eq!(seen.presets[0].name, "Avantage");
    assert!(!seen.players_roll_privately);

    // Inscrit à l'historique de la campagne.
    let history: HistoryPage =
        t.gm.get(&format!("/api/campaigns/{}/history", t.campaign.id))
            .await
            .json();
    assert_eq!(
        history.entries[0].action,
        jdr_core::ChangeAction::DiceRulesChanged
    );

    // Les joueurs ne changent pas les règles.
    t.alice
        .put(&t.gm_rules(), json!({ "presets": [] }))
        .await
        .expect(StatusCode::UNAUTHORIZED);
}
