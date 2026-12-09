//! Rejoindre une campagne par son code, décisions du MJ, codes de reconnexion.

mod common;

use axum::http::StatusCode;
use common::{Browser, TestServer};
use jdr_core::{Campaign, JoinPolicy, Member, MembershipStatus};
use jdr_shared::{CampaignPublicSummary, GmCampaignSummary, LoginCode, Me, PlayerCampaignView};
use serde_json::{Value, json};

use MembershipStatus::{Approved, Banned, Pending, Refused};

/// Campagne créée par le MJ et passée « En cours », avec des notes privées.
async fn active_campaign(gm: &Browser, name: &str) -> Campaign {
    let campaign = gm.create_campaign(name).await;
    gm.put(
        &format!("/api/campaigns/{}", campaign.id),
        json!({
            "name": name,
            "description": "Notes secrètes du MJ",
            "public_description": "Une aventure dans les marais.",
            "status": "active"
        }),
    )
    .await
    .expect(StatusCode::OK)
    .json()
}

async fn set_access(gm: &Browser, campaign: &Campaign, policy: &str, see_party: bool) {
    gm.put(
        &format!("/api/campaigns/{}/access", campaign.id),
        json!({ "join_policy": policy, "players_see_party": see_party }),
    )
    .await
    .expect(StatusCode::OK);
}

async fn join(player: &Browser, campaign: &Campaign) -> PlayerCampaignView {
    player
        .post(
            "/api/join",
            json!({ "code": campaign.access_code.to_string() }),
        )
        .await
        .expect(StatusCode::OK)
        .json()
}

async fn decide(gm: &Browser, campaign: &Campaign, player: &Me, status: &str) -> Member {
    let user = player.player.as_ref().unwrap().id;
    gm.put(
        &format!("/api/campaigns/{}/members/{user}", campaign.id),
        json!({ "status": status }),
    )
    .await
    .expect(StatusCode::OK)
    .json()
}

/// Noms des joueurs du groupe, tel que le joueur le voit.
fn party_names(view: &PlayerCampaignView) -> Option<Vec<String>> {
    view.party
        .as_ref()
        .map(|party| party.iter().map(|member| member.name.clone()).collect())
}

async fn view(player: &Browser, campaign: &Campaign) -> PlayerCampaignView {
    player
        .get(&format!("/api/player/campaigns/{}", campaign.id))
        .await
        .expect(StatusCode::OK)
        .json()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_player_joins_after_the_game_master_approves() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = active_campaign(&gm, "La Marche grise").await;
    let alice = server.player("Alice").await;
    let alice_me = alice.me().await;

    // Le code révèle la présentation publique, jamais les notes du MJ.
    let lookup = alice
        .post(
            "/api/join/lookup",
            json!({ "code": campaign.access_code.to_string() }),
        )
        .await;
    lookup.expect(StatusCode::OK);
    assert!(!lookup.text().contains("Notes secrètes"));
    let summary: CampaignPublicSummary = lookup.json();
    assert_eq!(summary.name, "La Marche grise");
    assert_eq!(summary.public_description, "Une aventure dans les marais.");
    assert_eq!(summary.gm_name, "Maître du jeu");
    assert_eq!(summary.join_policy, JoinPolicy::Approval);
    assert_eq!(summary.membership, None);

    // Demande : en attente, sans accès à la liste des joueurs.
    let joined = join(&alice, &campaign).await;
    assert_eq!(joined.membership, Pending);
    assert_eq!(joined.party, None);
    let summary: CampaignPublicSummary = alice
        .post(
            "/api/join/lookup",
            json!({ "code": campaign.access_code.to_string() }),
        )
        .await
        .json();
    assert_eq!(summary.membership, Some(Pending));

    // Le MJ voit la demande, y compris depuis la liste de ses campagnes.
    let members: Vec<Member> = gm
        .get(&format!("/api/campaigns/{}/members", campaign.id))
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(members.len(), 1);
    assert_eq!(members[0].user.display_name, "Alice");
    assert_eq!(members[0].status, Pending);
    let list: Vec<GmCampaignSummary> = gm.get("/api/campaigns").await.json();
    assert_eq!(list[0].players.pending, 1);

    // Accord du MJ : le joueur entre et voit le groupe.
    let member = decide(&gm, &campaign, &alice_me, "approved").await;
    assert_eq!(member.status, Approved);
    let seen = view(&alice, &campaign).await;
    assert_eq!(seen.membership, Approved);
    assert_eq!(party_names(&seen), Some(vec!["Alice".to_owned()]));
    assert_eq!(seen.gm_name, "Maître du jeu");

    let mine: Vec<PlayerCampaignView> = alice.get("/api/player/campaigns").await.json();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].id, campaign.id);

    let list: Vec<GmCampaignSummary> = gm.get("/api/campaigns").await.json();
    assert_eq!(list[0].players.pending, 0);
    assert_eq!(list[0].players.approved, 1);

    // La visite du joueur est notée pour le MJ.
    let members: Vec<Member> = gm
        .get(&format!("/api/campaigns/{}/members", campaign.id))
        .await
        .json();
    assert!(members[0].last_seen_at.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_player_view_never_exposes_game_master_data() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = active_campaign(&gm, "Secrets").await;
    set_access(&gm, &campaign, "open", true).await;
    let alice = server.player("Alice").await;
    join(&alice, &campaign).await;

    for uri in [
        format!("/api/player/campaigns/{}", campaign.id),
        "/api/player/campaigns".to_owned(),
    ] {
        let reply = alice.get(&uri).await;
        reply.expect(StatusCode::OK);
        let text = reply.text();
        assert!(!text.contains("Notes secrètes"), "{uri} : {text}");
        assert!(
            !text.contains(campaign.access_code.as_str()),
            "{uri} : {text}"
        );
        assert!(!text.contains("\"description\""), "{uri} : {text}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_campaign_in_preparation_does_not_accept_players() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = gm.create_campaign("Pas encore prête").await;
    let alice = server.player("Alice").await;

    alice
        .post(
            "/api/join",
            json!({ "code": campaign.access_code.to_string() }),
        )
        .await
        .expect(StatusCode::FORBIDDEN);
    let mine: Vec<Value> = alice.get("/api/player/campaigns").await.json();
    assert!(mine.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn joining_requires_a_player_identity() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = active_campaign(&gm, "Identité").await;

    server
        .lan_browser()
        .post(
            "/api/join",
            json!({ "code": campaign.access_code.to_string() }),
        )
        .await
        .expect(StatusCode::UNAUTHORIZED);
    // Le MJ n'est pas un joueur de sa propre campagne.
    gm.post(
        "/api/join",
        json!({ "code": campaign.access_code.to_string() }),
    )
    .await
    .expect(StatusCode::UNAUTHORIZED);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_join_policy_is_applied() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = active_campaign(&gm, "Politique").await;

    set_access(&gm, &campaign, "open", true).await;
    let alice = server.player("Alice").await;
    assert_eq!(join(&alice, &campaign).await.membership, Approved);

    set_access(&gm, &campaign, "closed", true).await;
    let bruno = server.player("Bruno").await;
    bruno
        .post(
            "/api/join",
            json!({ "code": campaign.access_code.to_string() }),
        )
        .await
        .expect(StatusCode::FORBIDDEN);
    // Fermer la campagne ne chasse pas les joueurs déjà admis.
    assert_eq!(join(&alice, &campaign).await.membership, Approved);
    assert_eq!(view(&alice, &campaign).await.membership, Approved);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_party_is_hidden_when_the_game_master_wants() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = active_campaign(&gm, "Discrète").await;
    set_access(&gm, &campaign, "open", false).await;

    let alice = server.player("Alice").await;
    join(&alice, &campaign).await;
    assert_eq!(view(&alice, &campaign).await.party, None);

    set_access(&gm, &campaign, "open", true).await;
    assert_eq!(
        party_names(&view(&alice, &campaign).await),
        Some(vec!["Alice".to_owned()])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn refused_players_may_ask_again_but_banned_ones_may_not() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = active_campaign(&gm, "Refus").await;
    let alice = server.player("Alice").await;
    let alice_me = alice.me().await;

    join(&alice, &campaign).await;
    decide(&gm, &campaign, &alice_me, "refused").await;
    assert_eq!(view(&alice, &campaign).await.membership, Refused);
    assert_eq!(join(&alice, &campaign).await.membership, Pending);

    assert_eq!(
        decide(&gm, &campaign, &alice_me, "banned").await.status,
        Banned
    );
    alice
        .post(
            "/api/join",
            json!({ "code": campaign.access_code.to_string() }),
        )
        .await
        .expect(StatusCode::FORBIDDEN);
    alice
        .get(&format!("/api/player/campaigns/{}", campaign.id))
        .await
        .expect(StatusCode::FORBIDDEN);
    // Partir n'efface pas une exclusion.
    alice
        .post(
            &format!("/api/player/campaigns/{}/leave", campaign.id),
            json!({}),
        )
        .await
        .expect(StatusCode::FORBIDDEN);
    let mine: Vec<Value> = alice.get("/api/player/campaigns").await.json();
    assert!(mine.is_empty());

    // Le MJ lève l'exclusion : le joueur peut redemander.
    let user = alice_me.player.unwrap().id;
    gm.delete_with(
        &format!("/api/campaigns/{}/members/{user}", campaign.id),
        json!({}),
    )
    .await
    .expect(StatusCode::NO_CONTENT);
    assert_eq!(join(&alice, &campaign).await.membership, Pending);
}

#[tokio::test(flavor = "multi_thread")]
async fn impossible_decisions_are_refused() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = active_campaign(&gm, "Décisions").await;
    set_access(&gm, &campaign, "open", true).await;
    let alice = server.player("Alice").await;
    let alice_me = alice.me().await;
    join(&alice, &campaign).await;
    let user = alice_me.player.unwrap().id;
    let uri = format!("/api/campaigns/{}/members/{user}", campaign.id);

    // Un joueur accepté ne peut pas être « refusé », ni remis en attente.
    for status in ["refused", "pending", "approved"] {
        gm.put(&uri, json!({ "status": status }))
            .await
            .expect(StatusCode::CONFLICT);
    }
    // Un inconnu, ou un identifiant illisible.
    gm.put(
        &format!(
            "/api/campaigns/{}/members/{}",
            campaign.id,
            jdr_core::UserId::new()
        ),
        json!({ "status": "approved" }),
    )
    .await
    .expect(StatusCode::NOT_FOUND);
    gm.put(
        &format!("/api/campaigns/{}/members/nimporte", campaign.id),
        json!({ "status": "approved" }),
    )
    .await
    .expect(StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_player_loses_access_and_may_ask_again() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = active_campaign(&gm, "Expulsion").await;
    set_access(&gm, &campaign, "open", true).await;
    let alice = server.player("Alice").await;
    let alice_me = alice.me().await;
    join(&alice, &campaign).await;

    let user = alice_me.player.unwrap().id;
    gm.delete_with(
        &format!("/api/campaigns/{}/members/{user}", campaign.id),
        json!({}),
    )
    .await
    .expect(StatusCode::NO_CONTENT);
    alice
        .get(&format!("/api/player/campaigns/{}", campaign.id))
        .await
        .expect(StatusCode::NOT_FOUND);

    set_access(&gm, &campaign, "approval", true).await;
    assert_eq!(join(&alice, &campaign).await.membership, Pending);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_player_can_leave() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = active_campaign(&gm, "Départ").await;
    let alice = server.player("Alice").await;
    join(&alice, &campaign).await;

    alice
        .post(
            &format!("/api/player/campaigns/{}/leave", campaign.id),
            json!({}),
        )
        .await
        .expect(StatusCode::NO_CONTENT);
    let members: Vec<Member> = gm
        .get(&format!("/api/campaigns/{}/members", campaign.id))
        .await
        .json();
    assert!(members.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn players_cannot_manage_players_or_see_other_campaigns() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = active_campaign(&gm, "Privée").await;
    let alice = server.player("Alice").await;
    let alice_me = alice.me().await;
    join(&alice, &campaign).await;
    let bruno = server.player("Bruno").await;

    let user = alice_me.player.unwrap().id;
    let id = campaign.id;
    for (method, uri) in [
        ("GET", format!("/api/campaigns/{id}/members")),
        ("PUT", format!("/api/campaigns/{id}/members/{user}")),
        ("DELETE", format!("/api/campaigns/{id}/members/{user}")),
        ("POST", format!("/api/campaigns/{id}/members/{user}/code")),
        ("PUT", format!("/api/campaigns/{id}/access")),
        ("POST", format!("/api/campaigns/{id}/access-code")),
    ] {
        let body =
            json!({ "status": "approved", "join_policy": "open", "players_see_party": true });
        let reply = alice
            .request(method.parse().unwrap(), &uri, Some(body), &[])
            .await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{method} {uri}");
    }
    // Bruno n'a pas rejoint : la campagne lui reste invisible.
    bruno
        .get(&format!("/api/player/campaigns/{id}"))
        .await
        .expect(StatusCode::NOT_FOUND);
    // Et Alice n'est pas devenue MJ pour autant.
    assert_eq!(
        server.state.db.membership(campaign.id, user).await.unwrap(),
        Some(Pending)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_access_code_replaces_the_old_one() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = active_campaign(&gm, "Nouveau code").await;
    let alice = server.player("Alice").await;
    join(&alice, &campaign).await;

    let renewed: Campaign = gm
        .post(
            &format!("/api/campaigns/{}/access-code", campaign.id),
            json!({}),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_ne!(renewed.access_code, campaign.access_code);

    let bruno = server.player("Bruno").await;
    bruno
        .post(
            "/api/join",
            json!({ "code": campaign.access_code.to_string() }),
        )
        .await
        .expect(StatusCode::NOT_FOUND);
    assert_eq!(join(&bruno, &renewed).await.membership, Pending);
    // Les joueurs déjà présents gardent leur place.
    assert_eq!(view(&alice, &campaign).await.membership, Pending);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_player_moves_to_another_device_with_a_code() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = active_campaign(&gm, "Deux appareils").await;
    let phone = server.player("Alice").await;
    let alice = phone.me().await.player.unwrap();
    join(&phone, &campaign).await;

    let code: LoginCode = phone
        .post("/api/auth/player/code", json!({}))
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(code.code.len(), 9, "forme ABCD-EFGH : {}", code.code);

    // Sur l'ordinateur, saisi en minuscules et sans tiret.
    let computer = server.lan_browser();
    let typed = code.code.replace('-', "").to_lowercase();
    let me: Me = computer
        .post("/api/auth/player/reconnect", json!({ "code": typed }))
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(me.player.as_ref().map(|p| p.id), Some(alice.id));
    assert_eq!(view(&computer, &campaign).await.membership, Pending);

    // Le code ne sert qu'une fois ; le téléphone reste connecté.
    server
        .lan_browser()
        .post("/api/auth/player/reconnect", json!({ "code": code.code }))
        .await
        .expect(StatusCode::NOT_FOUND);
    assert_eq!(view(&phone, &campaign).await.membership, Pending);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_game_master_can_give_a_player_a_reconnection_code() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = active_campaign(&gm, "Code du MJ").await;
    let lost = server.player("Alice").await;
    let alice_me = lost.me().await;
    let alice = alice_me.player.clone().unwrap();
    join(&lost, &campaign).await;

    let uri = format!("/api/campaigns/{}/members/{}/code", campaign.id, alice.id);
    let code: LoginCode = gm.post(&uri, json!({})).await.expect(StatusCode::OK).json();
    let found = server.lan_browser();
    let me: Me = found
        .post("/api/auth/player/reconnect", json!({ "code": code.code }))
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(me.player.map(|p| p.id), Some(alice.id));

    // Pas de code pour un joueur exclu.
    assert_eq!(
        decide(&gm, &campaign, &alice_me, "banned").await.status,
        Banned
    );
    gm.post(&uri, json!({})).await.expect(StatusCode::FORBIDDEN);
}

#[tokio::test(flavor = "multi_thread")]
async fn guessing_codes_is_limited() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = active_campaign(&gm, "Devinettes").await;
    let guesser = server.lan_browser();

    for _ in 0..20 {
        guesser
            .post("/api/join/lookup", json!({ "code": "ZZZZ-ZZZZ" }))
            .await
            .expect(StatusCode::NOT_FOUND);
    }
    // Même le bon code est refusé tant que le quota est épuisé…
    guesser
        .post(
            "/api/join/lookup",
            json!({ "code": campaign.access_code.to_string() }),
        )
        .await
        .expect(StatusCode::TOO_MANY_REQUESTS);
    guesser
        .post("/api/auth/player/reconnect", json!({ "code": "ZZZZ-ZZZZ" }))
        .await
        .expect(StatusCode::TOO_MANY_REQUESTS);
    // … mais seulement pour cette adresse.
    server
        .lan_browser_at("192.168.1.30:50000")
        .post(
            "/api/join/lookup",
            json!({ "code": campaign.access_code.to_string() }),
        )
        .await
        .expect(StatusCode::OK);
}
