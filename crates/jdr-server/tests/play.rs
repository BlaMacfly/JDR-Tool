//! Séances, personnages et images : droits du MJ et des joueurs, de bout en
//! bout à travers l'API.

mod common;

use axum::http::{StatusCode, header};
use common::{Browser, TestServer};
use jdr_core::{Campaign, Character, GameSession, GameSessionStatus, User};
use jdr_shared::{ApiError, GmCharacter, OwnCharacter, PlayerCampaignView};
use serde_json::{Value, json};

/// PNG de 1 × 1 pixel.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
    0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

/// Une image PNG distincte des autres (octets ajoutés après la fin du PNG,
/// que les lecteurs ignorent).
fn png(tag: &str) -> Vec<u8> {
    let mut data = PNG.to_vec();
    data.extend_from_slice(tag.as_bytes());
    data
}

/// Campagne « En cours », notes secrètes du MJ comprises.
async fn active_campaign(gm: &Browser, name: &str) -> Campaign {
    let campaign = gm.create_campaign(name).await;
    gm.put(
        &format!("/api/campaigns/{}", campaign.id),
        json!({
            "name": name,
            "description": "Notes secrètes du MJ",
            "status": "active"
        }),
    )
    .await
    .expect(StatusCode::OK)
    .json()
}

/// Règles d'accès : les réglages absents de `access` sont désactivés.
async fn set_access(gm: &Browser, campaign: &Campaign, access: Value) {
    let mut full = json!({ "players_see_party": false });
    full.as_object_mut()
        .unwrap()
        .extend(access.as_object().unwrap().clone());
    gm.put(&format!("/api/campaigns/{}/access", campaign.id), full)
        .await
        .expect(StatusCode::OK);
}

/// Un joueur qui entre dans la campagne (ouverte à tous le temps de l'entrée).
async fn joined_player(server: &TestServer, campaign: &Campaign, name: &str) -> (Browser, User) {
    let browser = server.player(name).await;
    let user = browser.me().await.player.unwrap();
    browser
        .post(
            "/api/join",
            json!({ "code": campaign.access_code.to_string() }),
        )
        .await
        .expect(StatusCode::OK);
    (browser, user)
}

async fn view(player: &Browser, campaign: &Campaign) -> PlayerCampaignView {
    player
        .get(&format!("/api/player/campaigns/{}", campaign.id))
        .await
        .expect(StatusCode::OK)
        .json()
}

fn sessions_uri(campaign: &Campaign) -> String {
    format!("/api/campaigns/{}/sessions", campaign.id)
}

async fn plan_session(gm: &Browser, campaign: &Campaign, title: &str) -> GameSession {
    gm.post(&sessions_uri(campaign), json!({ "title": title }))
        .await
        .expect(StatusCode::CREATED)
        .json()
}

async fn set_status(
    gm: &Browser,
    campaign: &Campaign,
    session: &GameSession,
    status: &str,
) -> common::Reply {
    gm.post(
        &format!("{}/{}/status", sessions_uri(campaign), session.id),
        json!({ "status": status }),
    )
    .await
}

fn characters_uri(campaign: &Campaign) -> String {
    format!("/api/campaigns/{}/characters", campaign.id)
}

async fn create_character(gm: &Browser, campaign: &Campaign, name: &str) -> Character {
    gm.post(
        &characters_uri(campaign),
        json!({
            "name": name,
            "concept": "Aventurier",
            "description": "Visible par son joueur.",
            "gm_notes": "Secret du MJ : traître à la couronne."
        }),
    )
    .await
    .expect(StatusCode::CREATED)
    .json()
}

async fn assign(gm: &Browser, campaign: &Campaign, character: &Character, owner: Option<&User>) {
    gm.put(
        &format!("{}/{}/owner", characters_uri(campaign), character.id),
        json!({ "owner": owner.map(|user| user.id) }),
    )
    .await
    .expect(StatusCode::OK);
}

fn player_character_uri(campaign: &Campaign, character: impl std::fmt::Display) -> String {
    format!(
        "/api/player/campaigns/{}/characters/{character}",
        campaign.id
    )
}

fn first_field(reply: &common::Reply) -> String {
    let error: ApiError = reply.json();
    error.fields[0].field.clone()
}

// ---------------------------------------------------------------- séances

#[tokio::test(flavor = "multi_thread")]
async fn sessions_are_planned_opened_and_closed_by_the_game_master() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = active_campaign(&gm, "La Marche grise").await;
    set_access(&gm, &campaign, json!({ "join_policy": "open" })).await;
    let (alice, _) = joined_player(&server, &campaign, "Alice").await;

    let first = plan_session(&gm, &campaign, "").await;
    assert_eq!((first.number, first.title.as_str()), (1, "Séance 1"));
    let too_long = "x".repeat(121);
    let reply = gm
        .post(&sessions_uri(&campaign), json!({ "title": too_long }))
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(first_field(&reply), "title");

    let seen = view(&alice, &campaign).await;
    assert_eq!(seen.live_session, None);
    assert_eq!(seen.next_session.map(|s| s.number), Some(1));

    let opened: GameSession = set_status(&gm, &campaign, &first, "open")
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(opened.status, GameSessionStatus::Open);

    // Une seule séance à la fois, et des transitions dans l'ordre.
    let second = plan_session(&gm, &campaign, "Le bal des masques").await;
    let reply = set_status(&gm, &campaign, &second, "open").await;
    reply.expect(StatusCode::CONFLICT);
    assert!(reply.text().contains("déjà commencée"), "{}", reply.text());
    set_status(&gm, &campaign, &second, "paused")
        .await
        .expect(StatusCode::CONFLICT);
    gm.delete_with(
        &format!("{}/{}", sessions_uri(&campaign), first.id),
        json!({}),
    )
    .await
    .expect(StatusCode::CONFLICT);

    // Le joueur voit la séance en cours et la suivante.
    let seen = view(&alice, &campaign).await;
    let live = seen.live_session.expect("séance en cours");
    assert_eq!((live.number, live.status), (1, GameSessionStatus::Open));
    assert_eq!(
        seen.next_session.map(|s| s.title),
        Some("Le bal des masques".into())
    );

    set_status(&gm, &campaign, &first, "paused")
        .await
        .expect(StatusCode::OK);
    assert_eq!(
        view(&alice, &campaign).await.live_session.map(|s| s.status),
        Some(GameSessionStatus::Paused)
    );
    set_status(&gm, &campaign, &first, "closed")
        .await
        .expect(StatusCode::OK);
    assert_eq!(view(&alice, &campaign).await.live_session, None);
    gm.delete_with(
        &format!("{}/{}", sessions_uri(&campaign), first.id),
        json!({}),
    )
    .await
    .expect(StatusCode::NO_CONTENT);
    let left: Vec<GameSession> = gm.get(&sessions_uri(&campaign)).await.json();
    assert_eq!(left.len(), 1);

    // Les séances sont l'affaire du MJ.
    alice
        .get(&sessions_uri(&campaign))
        .await
        .expect(StatusCode::UNAUTHORIZED);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_is_played_only_in_an_active_campaign() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = gm.create_campaign("En préparation").await;
    let session = plan_session(&gm, &campaign, "").await;
    let reply = set_status(&gm, &campaign, &session, "open").await;
    reply.expect(StatusCode::CONFLICT);
    assert!(reply.text().contains("En cours"), "{}", reply.text());
}

// ---------------------------------------------------------------- personnages

#[tokio::test(flavor = "multi_thread")]
async fn players_see_their_characters_but_never_the_game_master_notes() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = active_campaign(&gm, "La Marche grise").await;
    set_access(
        &gm,
        &campaign,
        json!({ "join_policy": "open", "players_see_party": true }),
    )
    .await;
    let (alice, alice_user) = joined_player(&server, &campaign, "Alice").await;
    let (bruno, _) = joined_player(&server, &campaign, "Bruno").await;

    let elara = create_character(&gm, &campaign, "Elara").await;
    assert_eq!(elara.gm_notes, "Secret du MJ : traître à la couronne.");
    let reply = gm
        .post(&characters_uri(&campaign), json!({ "name": "   " }))
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(first_field(&reply), "name");

    assign(&gm, &campaign, &elara, Some(&alice_user)).await;
    let listed: Vec<GmCharacter> = gm.get(&characters_uri(&campaign)).await.json();
    assert_eq!(listed[0].owner_name.as_deref(), Some("Alice"));

    // Alice voit son personnage, sans les notes du MJ ; Bruno le voit dans le
    // groupe, réduit à son nom, son concept et son portrait.
    let raw = alice
        .get(&format!("/api/player/campaigns/{}", campaign.id))
        .await;
    assert!(!raw.text().contains("Secret du MJ"), "{}", raw.text());
    assert!(!raw.text().contains("Notes secrètes"), "{}", raw.text());
    let seen: PlayerCampaignView = raw.json();
    assert_eq!(seen.my_characters.len(), 1);
    assert_eq!(seen.my_characters[0].description, "Visible par son joueur.");
    let seen_by_bruno = bruno
        .get(&format!("/api/player/campaigns/{}", campaign.id))
        .await;
    assert!(!seen_by_bruno.text().contains("Visible par son joueur"));
    let seen_by_bruno: PlayerCampaignView = seen_by_bruno.json();
    let party = seen_by_bruno.party.expect("groupe visible");
    let alice_entry = party.iter().find(|m| m.name == "Alice").unwrap();
    assert_eq!(alice_entry.characters[0].name, "Elara");
    assert!(seen_by_bruno.my_characters.is_empty());

    // Le MJ ne confie un personnage qu'à un joueur accepté.
    let stranger = server.player("Inconnu").await.me().await.player.unwrap();
    let reply = gm
        .put(
            &format!("{}/{}/owner", characters_uri(&campaign), elara.id),
            json!({ "owner": stranger.id }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(first_field(&reply), "owner");

    // Sans permission du MJ, le joueur ne modifie rien.
    let profile = json!({ "name": "Elara la Grise", "concept": "Rôdeuse", "description": "" });
    let reply = alice
        .put(&player_character_uri(&campaign, elara.id), profile.clone())
        .await;
    reply.expect(StatusCode::FORBIDDEN);
    assert!(!view(&alice, &campaign).await.can_edit_characters);

    set_access(
        &gm,
        &campaign,
        json!({ "join_policy": "open", "players_see_party": true, "players_edit_characters": true }),
    )
    .await;
    assert!(view(&alice, &campaign).await.can_edit_characters);
    let edited: OwnCharacter = alice
        .put(&player_character_uri(&campaign, elara.id), profile.clone())
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(edited.name, "Elara la Grise");
    // Bruno ne touche pas au personnage d'Alice.
    bruno
        .put(&player_character_uri(&campaign, elara.id), profile)
        .await
        .expect(StatusCode::FORBIDDEN);
    // Les notes du MJ n'ont pas bougé.
    let listed: Vec<GmCharacter> = gm.get(&characters_uri(&campaign)).await.json();
    assert_eq!(
        listed[0].character.gm_notes,
        "Secret du MJ : traître à la couronne."
    );

    // Exclue, Alice perd son personnage.
    gm.put(
        &format!("/api/campaigns/{}/members/{}", campaign.id, alice_user.id),
        json!({ "status": "banned" }),
    )
    .await
    .expect(StatusCode::OK);
    let listed: Vec<GmCharacter> = gm.get(&characters_uri(&campaign)).await.json();
    assert_eq!(listed[0].character.owner, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn players_pick_a_free_character_when_allowed() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = active_campaign(&gm, "La Marche grise").await;
    set_access(&gm, &campaign, json!({ "join_policy": "open" })).await;
    let (alice, _) = joined_player(&server, &campaign, "Alice").await;
    let (bruno, _) = joined_player(&server, &campaign, "Bruno").await;
    let elara = create_character(&gm, &campaign, "Elara").await;
    let gorm = create_character(&gm, &campaign, "Gorm").await;

    // Par défaut, le MJ attribue lui-même les personnages.
    assert_eq!(view(&alice, &campaign).await.available_characters, None);
    alice
        .post(
            &format!("{}/claim", player_character_uri(&campaign, elara.id)),
            json!({}),
        )
        .await
        .expect(StatusCode::FORBIDDEN);

    set_access(
        &gm,
        &campaign,
        json!({ "join_policy": "open", "players_choose_characters": true }),
    )
    .await;
    let free = view(&alice, &campaign).await.available_characters.unwrap();
    assert_eq!(free.len(), 2);
    let raw = alice
        .get(&format!("/api/player/campaigns/{}", campaign.id))
        .await;
    assert!(!raw.text().contains("Secret du MJ"));

    let claimed: OwnCharacter = alice
        .post(
            &format!("{}/claim", player_character_uri(&campaign, elara.id)),
            json!({}),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(claimed.name, "Elara");
    // Un personnage par joueur, et pas celui d'un autre.
    assert_eq!(view(&alice, &campaign).await.available_characters, None);
    alice
        .post(
            &format!("{}/claim", player_character_uri(&campaign, gorm.id)),
            json!({}),
        )
        .await
        .expect(StatusCode::CONFLICT);
    bruno
        .post(
            &format!("{}/claim", player_character_uri(&campaign, elara.id)),
            json!({}),
        )
        .await
        .expect(StatusCode::CONFLICT);
    bruno
        .post(
            &format!("{}/release", player_character_uri(&campaign, elara.id)),
            json!({}),
        )
        .await
        .expect(StatusCode::FORBIDDEN);

    alice
        .post(
            &format!("{}/release", player_character_uri(&campaign, elara.id)),
            json!({}),
        )
        .await
        .expect(StatusCode::NO_CONTENT);
    assert_eq!(
        view(&bruno, &campaign)
            .await
            .available_characters
            .unwrap()
            .len(),
        2
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn characters_move_between_campaigns_of_the_same_game_master() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let source = active_campaign(&gm, "La Marche grise").await;
    let target = active_campaign(&gm, "Les Terres d'Émeraude").await;
    let elara = create_character(&gm, &source, "Elara").await;

    let reply = gm
        .post(
            &format!("{}/{}/transfer", characters_uri(&source), elara.id),
            json!({ "campaign": source.id }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(first_field(&reply), "campaign");

    let moved: Character = gm
        .post(
            &format!("{}/{}/transfer", characters_uri(&source), elara.id),
            json!({ "campaign": target.id }),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(moved.campaign_id, target.id);
    let left: Vec<GmCharacter> = gm.get(&characters_uri(&source)).await.json();
    assert!(left.is_empty());
    let arrived: Vec<GmCharacter> = gm.get(&characters_uri(&target)).await.json();
    assert_eq!(arrived[0].character.name, "Elara");
}

// ---------------------------------------------------------------- images

#[tokio::test(flavor = "multi_thread")]
async fn images_are_checked_on_upload() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = gm.create_campaign("Illustrée").await;
    let uri = format!("/api/campaigns/{}/illustration", campaign.id);

    // Le type doit être déclaré : un formulaire d'un autre site ne passe pas.
    gm.upload(&uri, "text/plain", png("a"))
        .await
        .expect(StatusCode::BAD_REQUEST);
    gm.upload(&uri, "multipart/form-data; boundary=x", png("a"))
        .await
        .expect(StatusCode::BAD_REQUEST);

    // Le contenu fait foi, pas le type déclaré.
    let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>";
    let reply = gm.upload(&uri, "image/png", svg.to_vec()).await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(first_field(&reply), "image");
    gm.upload(&uri, "image/png", Vec::new())
        .await
        .expect(StatusCode::UNPROCESSABLE_ENTITY);

    // Trop lourde : refusée par notre contrôle, ou dès la lecture du corps.
    for size in [10 * 1024 * 1024 + 1, 12 * 1024 * 1024] {
        let mut big = PNG.to_vec();
        big.resize(size, 0);
        let reply = gm.upload(&uri, "image/png", big).await;
        reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
        assert!(reply.text().contains("10 Mo"), "{}", reply.text());
    }

    // Une vraie image, déclarée sous un autre type d'image : servie comme PNG.
    let updated: Campaign = gm
        .upload(&uri, "image/webp", png("a"))
        .await
        .expect(StatusCode::OK)
        .json();
    let asset = updated.illustration.expect("illustration");
    let reply = gm.get(&format!("/api/assets/{asset}")).await;
    reply.expect(StatusCode::OK);
    assert_eq!(reply.headers[header::CONTENT_TYPE], "image/png");
    assert_eq!(reply.body, png("a"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_image_is_served_only_to_those_who_may_see_it() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = active_campaign(&gm, "La Marche grise").await;
    set_access(&gm, &campaign, json!({ "join_policy": "open" })).await;
    let (alice, alice_user) = joined_player(&server, &campaign, "Alice").await;
    let (bruno, _) = joined_player(&server, &campaign, "Bruno").await;
    set_access(&gm, &campaign, json!({ "join_policy": "approval" })).await;
    let pending = server.player("Chloé").await;
    pending
        .post(
            "/api/join",
            json!({ "code": campaign.access_code.to_string() }),
        )
        .await
        .expect(StatusCode::OK);
    let outsider = server.player("Dimitri").await;

    let illustration = gm
        .upload(
            &format!("/api/campaigns/{}/illustration", campaign.id),
            "image/png",
            png("illustration"),
        )
        .await
        .expect(StatusCode::OK)
        .json::<Campaign>()
        .illustration
        .unwrap();
    let elara = create_character(&gm, &campaign, "Elara").await;
    assign(&gm, &campaign, &elara, Some(&alice_user)).await;
    let portrait = gm
        .upload(
            &format!("{}/{}/portrait", characters_uri(&campaign), elara.id),
            "image/png",
            png("portrait"),
        )
        .await
        .expect(StatusCode::OK)
        .json::<Character>()
        .portrait
        .unwrap();
    let illustration_uri = format!("/api/assets/{illustration}");
    let portrait_uri = format!("/api/assets/{portrait}");

    // Le MJ voit tout, avec un cache privé et une empreinte.
    let reply = gm.get(&portrait_uri).await;
    reply.expect(StatusCode::OK);
    assert_eq!(
        reply.headers[header::CACHE_CONTROL],
        "private, max-age=31536000, immutable"
    );
    assert_eq!(reply.headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    let etag = reply.headers[header::ETAG].to_str().unwrap().to_owned();
    gm.request(
        axum::http::Method::GET,
        &portrait_uri,
        None,
        &[("if-none-match", &etag)],
    )
    .await
    .expect(StatusCode::NOT_MODIFIED);

    // Les joueurs acceptés voient l'illustration ; Alice, son portrait.
    alice.get(&illustration_uri).await.expect(StatusCode::OK);
    alice.get(&portrait_uri).await.expect(StatusCode::OK);
    bruno.get(&illustration_uri).await.expect(StatusCode::OK);
    // Bruno ne voit pas le groupe : le portrait d'Elara lui est caché.
    bruno.get(&portrait_uri).await.expect(StatusCode::NOT_FOUND);
    set_access(
        &gm,
        &campaign,
        json!({ "join_policy": "approval", "players_see_party": true }),
    )
    .await;
    bruno.get(&portrait_uri).await.expect(StatusCode::OK);

    // Une demande en attente voit l'illustration (comme avant d'entrer), pas
    // les portraits ; les inconnus et les anonymes, rien.
    pending.get(&illustration_uri).await.expect(StatusCode::OK);
    pending
        .get(&portrait_uri)
        .await
        .expect(StatusCode::NOT_FOUND);
    outsider
        .get(&illustration_uri)
        .await
        .expect(StatusCode::NOT_FOUND);
    let anonymous = server.lan_browser();
    anonymous
        .get(&illustration_uri)
        .await
        .expect(StatusCode::NOT_FOUND);
    anonymous
        .get("/api/assets/pas-un-identifiant")
        .await
        .expect(StatusCode::NOT_FOUND);

    // Exclue, Alice ne voit plus rien.
    gm.put(
        &format!("/api/campaigns/{}/members/{}", campaign.id, alice_user.id),
        json!({ "status": "banned" }),
    )
    .await
    .expect(StatusCode::OK);
    alice
        .get(&illustration_uri)
        .await
        .expect(StatusCode::NOT_FOUND);

    // Une image remplacée ou retirée n'est plus servie.
    gm.delete_with(
        &format!("/api/campaigns/{}/illustration", campaign.id),
        json!({}),
    )
    .await
    .expect(StatusCode::OK);
    gm.get(&illustration_uri)
        .await
        .expect(StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread")]
async fn players_change_their_portrait_only_when_allowed() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = active_campaign(&gm, "La Marche grise").await;
    set_access(&gm, &campaign, json!({ "join_policy": "open" })).await;
    let (alice, alice_user) = joined_player(&server, &campaign, "Alice").await;
    let elara = create_character(&gm, &campaign, "Elara").await;
    assign(&gm, &campaign, &elara, Some(&alice_user)).await;
    let uri = format!("{}/portrait", player_character_uri(&campaign, elara.id));

    alice
        .upload(&uri, "image/png", png("alice"))
        .await
        .expect(StatusCode::FORBIDDEN);
    set_access(
        &gm,
        &campaign,
        json!({ "join_policy": "open", "players_edit_characters": true }),
    )
    .await;
    let updated: OwnCharacter = alice
        .upload(&uri, "image/png", png("alice"))
        .await
        .expect(StatusCode::OK)
        .json();
    let portrait = updated.portrait.unwrap();
    alice
        .get(&format!("/api/assets/{portrait}"))
        .await
        .expect(StatusCode::OK);

    let removed: OwnCharacter = alice
        .delete_with(&uri, json!({}))
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(removed.portrait, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_full_sheet_is_kept_and_shown_to_its_player() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = active_campaign(&gm, "La Marche grise").await;
    set_access(&gm, &campaign, json!({ "join_policy": "open" })).await;
    let (alice, alice_user) = joined_player(&server, &campaign, "Alice").await;
    let elara = create_character(&gm, &campaign, "Elara").await;
    assign(&gm, &campaign, &elara, Some(&alice_user)).await;
    let uri = format!("{}/{}", characters_uri(&campaign), elara.id);

    // Une fiche invalide : chaque champ fautif est désigné.
    let reply = gm
        .put(
            &uri,
            json!({ "name": "Elara", "sheet": { "level": -2, "race": "r".repeat(121) } }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    let error: ApiError = reply.json();
    let fields: Vec<&str> = error.fields.iter().map(|f| f.field.as_str()).collect();
    assert_eq!(fields, ["sheet.race", "sheet.level"]);

    let updated: Character = gm
        .put(
            &uri,
            json!({
                "name": "Elara",
                "gm_notes": "Sa sœur est vivante.",
                "sheet": {
                    "race": " Elfe ",
                    "class": "Rôdeuse",
                    "level": 4,
                    "titles": ["Lame d'Orme", "lame d'orme"],
                    "health": "Légèrement blessée",
                    "curses": ["Marque du Corbeau"]
                }
            }),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(updated.sheet.race, "Elfe");
    assert_eq!(updated.sheet.titles, ["Lame d'Orme"]);

    // Le joueur voit toute la fiche, sauf les notes du MJ ; il ne peut rien
    // modifier tant que le MJ ne le permet pas.
    let reply = alice
        .get(&format!("/api/player/campaigns/{}", campaign.id))
        .await;
    assert!(!reply.text().contains("Sa sœur"));
    let seen: PlayerCampaignView = reply.json();
    let mine = &seen.my_characters[0];
    assert_eq!(mine.sheet.level, Some(4));
    assert_eq!(mine.sheet.curses, ["Marque du Corbeau"]);
    assert!(!seen.can_edit_characters);
    assert!(seen.editable_fields.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn players_change_only_the_fields_the_game_master_opens() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = active_campaign(&gm, "La Marche grise").await;
    set_access(&gm, &campaign, json!({ "join_policy": "open" })).await;
    let (alice, alice_user) = joined_player(&server, &campaign, "Alice").await;
    let elara = create_character(&gm, &campaign, "Elara").await;
    assign(&gm, &campaign, &elara, Some(&alice_user)).await;
    gm.put(
        &format!("{}/{}", characters_uri(&campaign), elara.id),
        json!({ "name": "Elara", "sheet": { "level": 4, "health": "Indemne" } }),
    )
    .await
    .expect(StatusCode::OK);

    // Le MJ ouvre l'état de santé et les titres, rien d'autre.
    set_access(
        &gm,
        &campaign,
        json!({
            "join_policy": "open",
            "players_edit_characters": true,
            "player_fields": ["health", "titles", "inconnu"]
        }),
    )
    .await;
    let seen = view(&alice, &campaign).await;
    assert!(seen.can_edit_characters);
    assert_eq!(
        seen.editable_fields
            .iter()
            .map(|f| f.code())
            .collect::<Vec<_>>(),
        ["titles", "health"]
    );

    let mine: OwnCharacter = alice
        .put(
            &player_character_uri(&campaign, elara.id),
            json!({
                "name": "Elara la Grande",
                "sheet": { "level": 99, "health": "Épuisée", "titles": ["Survivante"] }
            }),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(mine.name, "Elara");
    assert_eq!(mine.sheet.level, Some(4));
    assert_eq!(mine.sheet.health, "Épuisée");
    assert_eq!(mine.sheet.titles, ["Survivante"]);
    // La réponse garde les rangs des statistiques.
    assert_eq!(mine.stats.len(), 13);

    // Le portrait n'est pas ouvert.
    alice
        .upload(
            &format!("{}/portrait", player_character_uri(&campaign, elara.id)),
            "image/png",
            png("alice"),
        )
        .await
        .expect(StatusCode::FORBIDDEN);

    // Sans le droit de modifier, plus rien n'est ouvert, même si la liste
    // reste enregistrée.
    set_access(
        &gm,
        &campaign,
        json!({
            "join_policy": "open",
            "players_edit_characters": false,
            "player_fields": ["health"]
        }),
    )
    .await;
    alice
        .put(
            &player_character_uri(&campaign, elara.id),
            json!({ "name": "Elara", "sheet": { "health": "Indemne" } }),
        )
        .await
        .expect(StatusCode::FORBIDDEN);
}

#[tokio::test(flavor = "multi_thread")]
async fn simultaneous_edits_keep_both_sides_or_name_the_conflict() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = active_campaign(&gm, "Saisies croisées").await;
    set_access(&gm, &campaign, json!({ "join_policy": "open" })).await;
    let (alice, alice_user) = joined_player(&server, &campaign, "Alice").await;
    let elara = create_character(&gm, &campaign, "Elara").await;
    assign(&gm, &campaign, &elara, Some(&alice_user)).await;
    set_access(
        &gm,
        &campaign,
        json!({ "join_policy": "open", "players_edit_characters": true, "player_fields": ["health"] }),
    )
    .await;
    let gm_uri = format!("{}/{}", characters_uri(&campaign), elara.id);
    let base_sheet = json!({ "level": 4, "health": "Indemne" });
    let gm_base = json!({
        "name": "Elara", "concept": "Aventurier", "description": "Visible par son joueur.",
        "gm_notes": "Secret du MJ : traître à la couronne.", "sheet": base_sheet
    });
    gm.put(&gm_uri, gm_base.clone())
        .await
        .expect(StatusCode::OK);
    let player_base = json!({
        "name": "Elara", "concept": "Aventurier", "description": "Visible par son joueur.",
        "sheet": base_sheet
    });

    // Les deux ouvrent la fiche. Le MJ monte le niveau et enregistre.
    let mut gm_edit = gm_base.clone();
    gm_edit["sheet"]["level"] = json!(5);
    gm_edit["base"] = gm_base.clone();
    gm.put(&gm_uri, gm_edit).await.expect(StatusCode::OK);

    // Alice enregistre ensuite sa santé, partie de l'ancienne version : les
    // deux changements tiennent.
    let mut alice_edit = player_base.clone();
    alice_edit["sheet"]["health"] = json!("Blessée");
    alice_edit["base"] = player_base.clone();
    let mine: OwnCharacter = alice
        .put(&player_character_uri(&campaign, elara.id), alice_edit)
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(mine.sheet.level, Some(5));
    assert_eq!(mine.sheet.health, "Blessée");

    // Le MJ, toujours parti de la première version, change aussi la santé :
    // refusé, le champ est nommé, rien n'est enregistré.
    let mut clash = gm_base.clone();
    clash["sheet"]["health"] = json!("Mourante");
    clash["concept"] = json!("Héroïne");
    clash["base"] = gm_base.clone();
    let reply = gm.put(&gm_uri, clash).await;
    reply.expect(StatusCode::CONFLICT);
    assert!(reply.text().contains("« Santé »"), "{}", reply.text());
    let list: Vec<GmCharacter> = gm.get(&characters_uri(&campaign)).await.json();
    let now = &list
        .iter()
        .find(|c| c.character.id == elara.id)
        .unwrap()
        .character;
    assert_eq!(now.sheet.health, "Blessée");
    assert_eq!(now.concept, "Aventurier");

    // Il garde sa version en repartant de l'actuelle.
    let mut fresh = gm_base.clone();
    fresh["sheet"] = json!({ "level": 5, "health": "Blessée" });
    let mut keep = fresh.clone();
    keep["sheet"]["health"] = json!("Mourante");
    keep["base"] = fresh;
    let kept: Character = gm.put(&gm_uri, keep).await.expect(StatusCode::OK).json();
    assert_eq!(kept.sheet.health, "Mourante");
    assert_eq!(kept.sheet.level, Some(5));
}
