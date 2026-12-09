//! Statistiques qualitatives de bout en bout : le MJ définit échelles et
//! statistiques, évalue les personnages ; le joueur voit les rangs de son
//! personnage, jamais les valeurs internes.

mod common;

use axum::http::StatusCode;
use common::{Browser, TestServer};
use jdr_core::{Campaign, ChangeAction, Character, CharacterStat};
use jdr_shared::{ApiError, HistoryPage, PlayerCampaignView, StatSheetView};
use serde_json::{Value, json};

struct Table {
    gm: Browser,
    campaign: Campaign,
    alice: Browser,
    elara: Character,
}

async fn table(server: &TestServer) -> Table {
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
    let alice = server.player("Alice").await;
    alice
        .post(
            "/api/join",
            json!({ "code": campaign.access_code.to_string() }),
        )
        .await
        .expect(StatusCode::OK);
    let elara: Character = gm
        .post(
            &format!("/api/campaigns/{}/characters", campaign.id),
            json!({ "name": "Elara" }),
        )
        .await
        .expect(StatusCode::CREATED)
        .json();
    let alice_id = alice.me().await.player.unwrap().id;
    gm.put(
        &format!(
            "/api/campaigns/{}/characters/{}/owner",
            campaign.id, elara.id
        ),
        json!({ "owner": alice_id }),
    )
    .await
    .expect(StatusCode::OK);
    Table {
        gm,
        campaign,
        alice,
        elara,
    }
}

impl Table {
    fn stats(&self) -> String {
        format!("/api/campaigns/{}/stats", self.campaign.id)
    }

    fn scales(&self) -> String {
        format!("/api/campaigns/{}/rank-scales", self.campaign.id)
    }

    fn scale(&self, scale: impl std::fmt::Display) -> String {
        format!("/api/campaigns/{}/rank-scales/{scale}", self.campaign.id)
    }

    fn elara_stats(&self) -> String {
        format!(
            "/api/campaigns/{}/characters/{}/stats",
            self.campaign.id, self.elara.id
        )
    }

    async fn sheet(&self) -> StatSheetView {
        self.gm
            .get(&self.stats())
            .await
            .expect(StatusCode::OK)
            .json()
    }
}

/// Saisie d'une échelle à partir de ce qui est enregistré.
fn scale_body(view: &StatSheetView, index: usize) -> Value {
    let scale = &view.sheet.scales[index];
    json!({
        "name": scale.name,
        "ranks": scale.ranks.iter().map(|rank| json!({
            "id": rank.id,
            "name": rank.name,
            "description": rank.description,
            "color": rank.color,
            "icon": rank.icon,
            "progression": rank.progression,
            "value": rank.value,
        })).collect::<Vec<_>>(),
    })
}

fn stats_body(view: &StatSheetView, internal_values: bool) -> Value {
    json!({
        "internal_values": internal_values,
        "stats": view.sheet.stats.iter().map(|stat| json!({
            "id": stat.id,
            "name": stat.name,
            "description": stat.description,
            "scale": stat.scale,
        })).collect::<Vec<_>>(),
    })
}

fn fields(reply: &common::Reply) -> Vec<String> {
    let error: ApiError = reply.json();
    error.fields.into_iter().map(|f| f.field).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_game_master_shapes_ranks_and_stats() {
    let server = TestServer::new().await;
    let t = table(&server).await;

    let view = t.sheet().await;
    assert_eq!(view.sheet.scales.len(), 1);
    assert_eq!(view.sheet.scales[0].ranks.len(), 13);
    assert_eq!(view.sheet.stats.len(), 13);

    // Rang renommé avec une couleur, des conditions de progression ; un rang
    // ajouté.
    let mut body = scale_body(&view, 0);
    body["ranks"][7]["name"] = json!("Virtuose");
    body["ranks"][7]["color"] = json!("ABCDEF");
    body["ranks"][7]["progression"] = json!("Vaincre un maître d'armes en duel.");
    body["ranks"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "name": "Transcendant", "icon": "✺" }));
    let view: StatSheetView =
        t.gm.put(&t.scale(view.sheet.scales[0].id), body)
            .await
            .expect(StatusCode::OK)
            .json();
    let ranks = &view.sheet.scales[0].ranks;
    assert_eq!(ranks.len(), 14);
    assert_eq!(ranks[7].name, "Virtuose");
    assert_eq!(ranks[7].color, "#abcdef");
    assert_eq!(ranks[13].name, "Transcendant");

    // Saisie invalide : toutes les erreurs, par champ.
    let mut body = scale_body(&view, 0);
    body["ranks"][0]["color"] = json!("bleu");
    body["ranks"][1]["name"] = json!("Virtuose");
    let reply = t.gm.put(&t.scale(view.sheet.scales[0].id), body).await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["ranks.0.color", "ranks.7.name"]);

    // Une seconde échelle, et une statistique qui s'y lit ; valeurs internes
    // activées.
    let view: StatSheetView =
        t.gm.post(
            &t.scales(),
            json!({ "name": "Maîtrise", "ranks": [{ "name": "Initié" }, { "name": "Maître" }] }),
        )
        .await
        .expect(StatusCode::CREATED)
        .json();
    let mastery = view.sheet.scales[1].id;
    let mut body = stats_body(&view, true);
    body["stats"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "name": "Escrime", "scale": mastery }));
    let view: StatSheetView =
        t.gm.put(&t.stats(), body)
            .await
            .expect(StatusCode::OK)
            .json();
    assert!(view.sheet.internal_values);
    assert_eq!(view.sheet.stats[13].name, "Escrime");

    // Une échelle inconnue est refusée, champ désigné.
    let mut body = stats_body(&view, true);
    body["stats"][0]["scale"] = json!("01a25a00-3422-7156-95e5-3239c0f21f17");
    let reply = t.gm.put(&t.stats(), body).await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["stats.0.scale"]);

    // Une échelle utilisée ne se supprime pas.
    t.gm.delete_with(&t.scale(mastery), json!({}))
        .await
        .expect(StatusCode::CONFLICT);
    let mut body = stats_body(&view, true);
    body["stats"].as_array_mut().unwrap().pop();
    t.gm.put(&t.stats(), body).await.expect(StatusCode::OK);
    let view: StatSheetView =
        t.gm.delete_with(&t.scale(mastery), json!({}))
            .await
            .expect(StatusCode::OK)
            .json();
    assert_eq!(view.sheet.scales.len(), 1);
    t.gm.delete_with(&t.scale(mastery), json!({}))
        .await
        .expect(StatusCode::NOT_FOUND);

    // Tout est inscrit à l'historique.
    let history: HistoryPage =
        t.gm.get(&format!("/api/campaigns/{}/history", t.campaign.id))
            .await
            .json();
    let actions: Vec<ChangeAction> = history.entries.iter().map(|e| e.action).collect();
    assert_eq!(
        &actions[..5],
        [
            ChangeAction::RankScaleDeleted,
            ChangeAction::StatsChanged,
            ChangeAction::StatsChanged,
            ChangeAction::RankScaleCreated,
            ChangeAction::RankScaleUpdated,
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn players_see_their_ranks_but_never_internal_values() {
    let server = TestServer::new().await;
    let t = table(&server).await;
    let view = t.sheet().await;
    let force = view.sheet.stats[0].id;
    let charisme = view.sheet.stats[6].id;
    let expert = view.sheet.scales[0].ranks[7].id;

    let stored: Vec<CharacterStat> =
        t.gm.put(
            &t.elara_stats(),
            json!([
                { "stat": force, "rank": expert, "value": 4242 },
                { "stat": charisme }
            ]),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(
        stored,
        [CharacterStat {
            stat: force,
            rank: Some(expert),
            value: Some(4242)
        }]
    );
    let usage = t.sheet().await;
    assert_eq!(usage.rank_usage.get(&expert), Some(&1));

    let reply = t
        .alice
        .get(&format!("/api/player/campaigns/{}", t.campaign.id))
        .await;
    reply.expect(StatusCode::OK);
    assert!(!reply.text().contains("4242"), "{}", reply.text());
    let seen: PlayerCampaignView = reply.json();
    let elara = &seen.my_characters[0];
    assert_eq!(elara.stats.len(), 13);
    let badge = elara.stats[0].rank.as_ref().unwrap();
    assert_eq!(
        (badge.name.as_str(), badge.position, badge.out_of),
        ("Expert", 8, 13)
    );
    assert!(elara.stats[1].rank.is_none());

    // Un rang d'une autre échelle (ou une statistique inconnue) est refusé.
    let other: StatSheetView =
        t.gm.post(
            &t.scales(),
            json!({ "name": "Maîtrise", "ranks": [{ "name": "Initié" }] }),
        )
        .await
        .expect(StatusCode::CREATED)
        .json();
    let foreign_rank = other.sheet.scales[1].ranks[0].id;
    let reply =
        t.gm.put(
            &t.elara_stats(),
            json!([{ "stat": force, "rank": expert }, { "stat": force, "rank": foreign_rank }]),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["stats.1.rank"]);
    let reply =
        t.gm.put(
            &t.elara_stats(),
            json!([{ "stat": force, "value": 2_000_000 }]),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["stats.0.value"]);

    let read: Vec<CharacterStat> = t.gm.get(&t.elara_stats()).await.json();
    assert_eq!(read, stored);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_game_master_touches_the_stats() {
    let server = TestServer::new().await;
    let t = table(&server).await;
    let view = t.sheet().await;

    for uri in [t.stats(), t.elara_stats()] {
        t.alice.get(&uri).await.expect(StatusCode::UNAUTHORIZED);
    }
    t.alice
        .post(
            &t.scales(),
            json!({ "name": "X", "ranks": [{ "name": "A" }] }),
        )
        .await
        .expect(StatusCode::UNAUTHORIZED);
    t.alice
        .put(&t.stats(), stats_body(&view, true))
        .await
        .expect(StatusCode::UNAUTHORIZED);

    t.gm.get("/api/campaigns/01a25a00-3422-7156-95e5-3239c0f21f17/stats")
        .await
        .expect(StatusCode::NOT_FOUND);
    t.gm.get(&format!(
        "/api/campaigns/{}/characters/01a25a00-3422-7156-95e5-3239c0f21f17/stats",
        t.campaign.id
    ))
    .await
    .expect(StatusCode::NOT_FOUND);
    t.gm.put(&t.scale("pas-un-identifiant"), scale_body(&view, 0))
        .await
        .expect(StatusCode::NOT_FOUND);
}
