//! Historique, sauvegardes, export et import, de bout en bout à travers l'API.

mod common;

use std::time::Duration;

use axum::http::{StatusCode, header};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use common::{Browser, TestServer};
use jdr_core::{Campaign, ChangeAction, Character, GameSession};
use jdr_shared::{
    ApiError, BackupInfo, BackupKind, BackupOverview, GmCharacter, HistoryPage, ItemCatalogView,
    JournalView, routes,
};
use serde_json::{Value, json};

/// PNG de 1 × 1 pixel.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
    0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

fn png(tag: &str) -> Vec<u8> {
    let mut data = PNG.to_vec();
    data.extend_from_slice(tag.as_bytes());
    data
}

async fn active_campaign(gm: &Browser, name: &str) -> Campaign {
    let campaign = gm.create_campaign(name).await;
    gm.put(
        &format!("/api/campaigns/{}", campaign.id),
        json!({ "name": name, "description": "Notes du MJ", "status": "active" }),
    )
    .await
    .expect(StatusCode::OK)
    .json()
}

async fn create_character(gm: &Browser, campaign: &Campaign, name: &str) -> Character {
    gm.post(
        &format!("/api/campaigns/{}/characters", campaign.id),
        json!({ "name": name, "concept": "Rôdeuse", "gm_notes": "Secret" }),
    )
    .await
    .expect(StatusCode::CREATED)
    .json()
}

async fn history(gm: &Browser, campaign: &Campaign) -> HistoryPage {
    gm.get(&format!("/api/campaigns/{}/history", campaign.id))
        .await
        .expect(StatusCode::OK)
        .json()
}

fn descriptions(page: &HistoryPage) -> Vec<String> {
    page.entries
        .iter()
        .map(|entry| {
            format!(
                "{} : {}",
                entry.actor.as_deref().unwrap_or("serveur"),
                entry.description()
            )
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn history_records_who_did_what() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = active_campaign(&gm, "La Marche grise").await;
    gm.put(
        &format!("/api/campaigns/{}/access", campaign.id),
        json!({ "join_policy": "open", "players_see_party": true, "players_choose_characters": true }),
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
    let elara = create_character(&gm, &campaign, "Elara").await;
    alice
        .post(
            &format!(
                "/api/player/campaigns/{}/characters/{}/claim",
                campaign.id, elara.id
            ),
            json!({}),
        )
        .await
        .expect(StatusCode::OK);
    let session: GameSession = gm
        .post(
            &format!("/api/campaigns/{}/sessions", campaign.id),
            json!({ "title": "La tour" }),
        )
        .await
        .expect(StatusCode::CREATED)
        .json();
    let status_uri = format!(
        "/api/campaigns/{}/sessions/{}/status",
        campaign.id, session.id
    );
    for status in ["open", "paused", "open", "closed"] {
        gm.post(&status_uri, json!({ "status": status }))
            .await
            .expect(StatusCode::OK);
    }
    // Une modification sans effet n'est pas notée.
    gm.put(
        &format!("/api/campaigns/{}", campaign.id),
        json!({ "name": "La Marche grise", "description": "Notes du MJ", "status": "active" }),
    )
    .await
    .expect(StatusCode::OK);

    let page = history(&gm, &campaign).await;
    assert!(!page.more);
    assert_eq!(
        descriptions(&page),
        [
            "Maître du jeu : La tour — séance terminée",
            "Maître du jeu : La tour — séance reprise",
            "Maître du jeu : La tour — séance mise en pause",
            "Maître du jeu : La tour — séance commencée",
            "Maître du jeu : La tour — séance prévue",
            "Alice : Elara — choisi par Alice",
            "Maître du jeu : Elara — personnage créé",
            "Alice : Alice — entre dans la campagne",
            "Maître du jeu : La Marche grise — règles d'accès modifiées",
            "Maître du jeu : La Marche grise — état de la campagne changé : En cours",
            "Maître du jeu : La Marche grise — informations modifiées",
            "Maître du jeu : La Marche grise — campagne créée",
        ]
    );

    // L'historique est l'affaire du MJ.
    alice
        .get(&format!("/api/campaigns/{}/history", campaign.id))
        .await
        .expect(StatusCode::UNAUTHORIZED);
    alice
        .get("/api/history")
        .await
        .expect(StatusCode::UNAUTHORIZED);

    // Une campagne supprimée laisse une trace dans l'historique du serveur.
    gm.delete_with(&format!("/api/campaigns/{}", campaign.id), json!({}))
        .await
        .expect(StatusCode::NO_CONTENT);
    let server_page: HistoryPage = gm.get("/api/history").await.expect(StatusCode::OK).json();
    assert_eq!(
        descriptions(&server_page),
        ["Maître du jeu : La Marche grise — campagne supprimée"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn history_is_served_page_by_page() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = gm.create_campaign("Longue").await;
    for n in 0..60 {
        create_character(&gm, &campaign, &format!("Figurant {n}")).await;
    }
    let first = history(&gm, &campaign).await;
    assert_eq!(first.entries.len(), 50);
    assert!(first.more);
    assert_eq!(first.entries[0].subject, "Figurant 59");

    let last_id = first.entries.last().unwrap().id;
    let second: HistoryPage = gm
        .get(&format!(
            "/api/campaigns/{}/history?before={last_id}",
            campaign.id
        ))
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(second.entries.len(), 11);
    assert!(!second.more);
    assert_eq!(
        second.entries.last().unwrap().action,
        ChangeAction::CampaignCreated
    );

    gm.get(&format!(
        "/api/campaigns/{}/history?before=pas-un-identifiant",
        campaign.id
    ))
    .await
    .expect(StatusCode::BAD_REQUEST);
}

async fn backups(gm: &Browser) -> BackupOverview {
    gm.get("/api/backups").await.expect(StatusCode::OK).json()
}

#[tokio::test(flavor = "multi_thread")]
async fn backups_are_created_restored_and_deleted() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let kept = gm.create_campaign("Avant").await;
    assert!(backups(&gm).await.backups.is_empty());

    let backup: BackupInfo = gm
        .post("/api/backups", json!({}))
        .await
        .expect(StatusCode::CREATED)
        .json();
    assert_eq!(backup.kind, BackupKind::Manual);
    assert!(backup.byte_size > 0);
    let overview = backups(&gm).await;
    assert_eq!(overview.backups, vec![backup.clone()]);
    assert_eq!(overview.automatic_every_hours, 6);
    assert_eq!(overview.automatic_kept, 10);

    // Le fichier se télécharge : c'est une base SQLite.
    let file = gm.get(&format!("/api/backups/{}/file", backup.name)).await;
    file.expect(StatusCode::OK);
    assert!(file.body.starts_with(b"SQLite format 3\0"));
    assert_eq!(
        file.headers[header::CONTENT_DISPOSITION],
        format!("attachment; filename=\"{}\"", backup.name).as_str()
    );

    // Un changement à annuler.
    let later = gm.create_campaign("Après").await;
    gm.delete_with(&format!("/api/campaigns/{}", kept.id), json!({}))
        .await
        .expect(StatusCode::NO_CONTENT);

    let safety: BackupInfo = gm
        .post(&format!("/api/backups/{}/restore", backup.name), json!({}))
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(safety.kind, BackupKind::BeforeRestore);

    // Le MJ est toujours connecté, et retrouve l'état sauvegardé.
    let campaigns: Vec<Value> = gm.get("/api/campaigns").await.expect(StatusCode::OK).json();
    let names: Vec<_> = campaigns
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Avant"]);
    gm.get(&format!("/api/campaigns/{}", later.id))
        .await
        .expect(StatusCode::NOT_FOUND);
    let journal: HistoryPage = gm.get("/api/history").await.expect(StatusCode::OK).json();
    assert_eq!(journal.entries[0].action, ChangeAction::BackupRestored);
    assert_eq!(journal.entries[0].subject, backup.name);

    // La restauration s'annule avec la sauvegarde d'avant.
    gm.post(&format!("/api/backups/{}/restore", safety.name), json!({}))
        .await
        .expect(StatusCode::OK);
    let campaigns: Vec<Value> = gm.get("/api/campaigns").await.expect(StatusCode::OK).json();
    let names: Vec<_> = campaigns
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Après"]);

    gm.delete_with(&format!("/api/backups/{}", backup.name), json!({}))
        .await
        .expect(StatusCode::NO_CONTENT);
    gm.delete_with(&format!("/api/backups/{}", backup.name), json!({}))
        .await
        .expect(StatusCode::NOT_FOUND);
    gm.post(&format!("/api/backups/{}/restore", backup.name), json!({}))
        .await
        .expect(StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread")]
async fn backups_are_for_the_game_master_only() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    gm.create_campaign("Secrète").await;
    let backup: BackupInfo = gm
        .post("/api/backups", json!({}))
        .await
        .expect(StatusCode::CREATED)
        .json();
    let player = server.player("Curieux").await;
    player
        .get("/api/backups")
        .await
        .expect(StatusCode::UNAUTHORIZED);
    player
        .get(&format!("/api/backups/{}/file", backup.name))
        .await
        .expect(StatusCode::UNAUTHORIZED);
    player
        .post("/api/backups", json!({}))
        .await
        .expect(StatusCode::UNAUTHORIZED);
    player
        .post(&format!("/api/backups/{}/restore", backup.name), json!({}))
        .await
        .expect(StatusCode::UNAUTHORIZED);

    // Les écritures exigent du JSON, comme partout.
    gm.request_raw(
        axum::http::Method::POST,
        "/api/backups",
        None,
        Vec::new(),
        &[],
    )
    .await
    .expect(StatusCode::BAD_REQUEST);

    // Seuls les noms de sauvegarde désignent un fichier : rien d'autre du
    // dossier de données n'est accessible.
    for name in ["..%2Fjdr-tool.db", "jdr-tool.db", "..", "x"] {
        gm.get(&format!("/api/backups/{name}/file"))
            .await
            .expect(StatusCode::NOT_FOUND);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unusable_file_is_not_restored() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    gm.create_campaign("Intacte").await;
    let folder = server.state.backups.dir().to_path_buf();
    std::fs::create_dir_all(&folder).unwrap();
    let name = "jdr-tool-20260101-000000-000-manuelle.db";
    std::fs::write(folder.join(name), "ceci n'est pas une base").unwrap();

    let listed = backups(&gm).await.backups;
    assert_eq!(listed.len(), 1);
    let refusal: ApiError = gm
        .post(&format!("/api/backups/{name}/restore"), json!({}))
        .await
        .expect(StatusCode::CONFLICT)
        .json();
    assert!(
        refusal.message.contains("pas une base de données"),
        "{}",
        refusal.message
    );
    // Aucune sauvegarde de sécurité inutile, et rien n'a changé.
    assert_eq!(backups(&gm).await.backups.len(), 1);
    let campaigns: Vec<Value> = gm.get("/api/campaigns").await.expect(StatusCode::OK).json();
    assert_eq!(campaigns.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn automatic_backups_follow_their_rule() {
    let server = TestServer::new().await;
    let db = &server.state.db;
    let store = &server.state.backups;
    let gm = server.gm().await;

    // Rien à sauvegarder tant qu'il n'y a pas de campagne.
    assert!(
        store
            .automatic_if_due(db, Duration::ZERO)
            .await
            .unwrap()
            .is_none()
    );

    let campaign = gm.create_campaign("Première").await;
    let first = store.automatic_if_due(db, Duration::ZERO).await.unwrap();
    assert_eq!(first.unwrap().kind, BackupKind::Automatic);
    // Pas de nouveau changement : pas de nouvelle sauvegarde.
    assert!(
        store
            .automatic_if_due(db, Duration::ZERO)
            .await
            .unwrap()
            .is_none()
    );

    create_character(&gm, &campaign, "Elara").await;
    // Un changement, mais la dernière sauvegarde est trop récente.
    assert!(
        store
            .automatic_if_due(db, Duration::from_secs(3600))
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        store
            .automatic_if_due(db, Duration::ZERO)
            .await
            .unwrap()
            .is_some()
    );

    // Seules les dix dernières sauvegardes automatiques sont gardées.
    gm.post("/api/backups", json!({}))
        .await
        .expect(StatusCode::CREATED);
    for _ in 0..12 {
        store.create(db, BackupKind::Automatic).await.unwrap();
    }
    let listed = backups(&gm).await.backups;
    let automatic = listed
        .iter()
        .filter(|b| b.kind == BackupKind::Automatic)
        .count();
    assert_eq!(automatic, 10);
    assert_eq!(
        listed
            .iter()
            .filter(|b| b.kind == BackupKind::Manual)
            .count(),
        1
    );
}

async fn export(gm: &Browser, campaign: &Campaign) -> Value {
    let reply = gm
        .get(&format!("/api/campaigns/{}/export", campaign.id))
        .await;
    reply.expect(StatusCode::OK);
    assert!(
        reply.headers[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .starts_with("attachment; filename=\"")
    );
    assert_eq!(reply.headers[header::CACHE_CONTROL], "no-store");
    reply.json()
}

async fn import(gm: &Browser, file: &Value) -> common::Reply {
    gm.request_raw(
        axum::http::Method::POST,
        "/api/campaigns/import",
        Some("application/json"),
        serde_json::to_vec(file).unwrap(),
        &[],
    )
    .await
}

fn refusal(reply: &common::Reply) -> String {
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    let error: ApiError = reply.json();
    error.fields[0].message.clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_campaign_moves_through_an_export_file() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = active_campaign(&gm, "La Marche grise").await;
    gm.upload(
        &format!("/api/campaigns/{}/illustration", campaign.id),
        "image/png",
        png("carte"),
    )
    .await
    .expect(StatusCode::OK);
    let elara = create_character(&gm, &campaign, "Elara").await;
    gm.upload(
        &format!(
            "/api/campaigns/{}/characters/{}/portrait",
            campaign.id, elara.id
        ),
        "image/png",
        png("elara"),
    )
    .await
    .expect(StatusCode::OK);

    let file = export(&gm, &campaign).await;
    assert_eq!(file["format"], "jdr-tool/campagne");
    assert_eq!(file["version"], 1);
    assert_eq!(file["images"].as_array().unwrap().len(), 2);
    assert_eq!(file["characters"][0]["gm_notes"], "Secret");

    let imported: Campaign = import(&gm, &file).await.expect(StatusCode::CREATED).json();
    assert_ne!(imported.id, campaign.id);
    assert_ne!(imported.access_code, campaign.access_code);
    assert_eq!(imported.name, "La Marche grise");
    let characters: Vec<GmCharacter> = gm
        .get(&format!("/api/campaigns/{}/characters", imported.id))
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(characters.len(), 1);
    let portrait = characters[0].character.portrait.unwrap();
    let served = gm.get(&format!("/api/assets/{portrait}")).await;
    served.expect(StatusCode::OK);
    assert_eq!(served.body, png("elara"));

    let source_history = history(&gm, &campaign).await;
    assert_eq!(
        source_history.entries[0].action,
        ChangeAction::CampaignExported
    );
    let imported_history = history(&gm, &imported).await;
    assert_eq!(
        imported_history.entries[0].action,
        ChangeAction::CampaignImported
    );
    // L'historique d'origine suit la campagne.
    assert!(
        imported_history
            .entries
            .iter()
            .any(|e| e.action == ChangeAction::CampaignCreated)
    );

    // Les joueurs n'exportent ni n'importent rien.
    let player = server.player("Alice").await;
    player
        .get(&format!("/api/campaigns/{}/export", campaign.id))
        .await
        .expect(StatusCode::UNAUTHORIZED);
    import(&player, &file)
        .await
        .expect(StatusCode::UNAUTHORIZED);
}

#[tokio::test(flavor = "multi_thread")]
async fn unsuitable_import_files_are_explained() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = gm.create_campaign("Source").await;
    let elara = create_character(&gm, &campaign, "Elara").await;
    gm.upload(
        &format!(
            "/api/campaigns/{}/characters/{}/portrait",
            campaign.id, elara.id
        ),
        "image/png",
        png("elara"),
    )
    .await
    .expect(StatusCode::OK);
    let file = export(&gm, &campaign).await;
    let count = || async {
        gm.get("/api/campaigns")
            .await
            .expect(StatusCode::OK)
            .json::<Vec<Value>>()
            .len()
    };
    let before = count().await;

    // Pas du JSON déclaré.
    gm.request_raw(
        axum::http::Method::POST,
        "/api/campaigns/import",
        Some("text/plain"),
        serde_json::to_vec(&file).unwrap(),
        &[],
    )
    .await
    .expect(StatusCode::BAD_REQUEST);

    let message = refusal(&import(&gm, &json!({ "bonjour": 1 })).await);
    assert!(message.contains("n'est pas un export"), "{message}");

    let mut future = file.clone();
    future["version"] = json!(99);
    let message = refusal(&import(&gm, &future).await);
    assert!(message.contains("plus récente"), "{message}");

    let mut broken = file.clone();
    broken["campaign"].as_object_mut().unwrap().remove("name");
    let message = refusal(&import(&gm, &broken).await);
    assert!(message.contains("illisible"), "{message}");

    let mut nameless = file.clone();
    nameless["characters"][0]["name"] = json!("  ");
    let message = refusal(&import(&gm, &nameless).await);
    assert!(message.starts_with("Personnage 1"), "{message}");

    // Contenu remplacé par une autre image : l'empreinte ne correspond plus.
    let mut swapped = file.clone();
    swapped["images"][0]["data"] = json!(BASE64.encode(png("autre")));
    let message = refusal(&import(&gm, &swapped).await);
    assert!(message.contains("empreinte"), "{message}");

    let mut not_base64 = file.clone();
    not_base64["images"][0]["data"] = json!("%%%");
    let message = refusal(&import(&gm, &not_base64).await);
    assert!(message.contains("base64"), "{message}");

    // Un texte déguisé en image, avec sa vraie empreinte : refusé quand même.
    let text = b"<svg onload='alert(1)'/>".to_vec();
    let sha = {
        use sha2::{Digest, Sha256};
        Sha256::digest(&text)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    };
    let mut disguised = file.clone();
    disguised["images"][0]["data"] = json!(BASE64.encode(&text));
    disguised["images"][0]["sha256"] = json!(sha);
    disguised["characters"][0]["portrait"] = json!(sha);
    let message = refusal(&import(&gm, &disguised).await);
    assert!(message.starts_with("Image"), "{message}");

    assert_eq!(
        count().await,
        before,
        "aucun import refusé ne laisse de trace"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_export_file_carries_rules_sheets_and_journal() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = active_campaign(&gm, "La Marche grise").await;
    gm.put(
        &routes::campaign_access(campaign.id),
        json!({ "join_policy": "open", "players_see_party": false }),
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
    let elara = create_character(&gm, &campaign, "Elara").await;
    gm.put(
        &routes::campaign_character_owner(campaign.id, elara.id),
        json!({ "owner": alice.me().await.player.unwrap().id }),
    )
    .await
    .expect(StatusCode::OK);

    // Un objet illustré dans l'inventaire d'Elara.
    let catalog: ItemCatalogView = gm
        .post(
            &routes::campaign_items(campaign.id),
            json!({ "category": "magic", "name": "Anneau du Héron" }),
        )
        .await
        .expect(StatusCode::CREATED)
        .json();
    let ring = catalog.items[0].id;
    gm.upload(
        &routes::campaign_item_image(campaign.id, ring),
        "image/png",
        png("anneau"),
    )
    .await
    .expect(StatusCode::OK);
    gm.put(
        &routes::campaign_character_inventory(campaign.id, elara.id),
        json!([{ "item": ring, "quantity": 1, "note": "Hérité" }]),
    )
    .await
    .expect(StatusCode::OK);

    // Journal : une publication du MJ, une note publique et une note privée
    // d'Alice.
    gm.post(
        &routes::campaign_journal(campaign.id),
        json!({ "category": "note", "title": "Le bal approche", "visibility": "public" }),
    )
    .await
    .expect(StatusCode::CREATED);
    for (title, visibility) in [("Le meunier ment", "public"), ("Mon secret", "private")] {
        alice
            .post(
                &routes::player_journal(campaign.id),
                json!({
                    "character": elara.id, "category": "note", "title": title,
                    "visibility": visibility
                }),
            )
            .await
            .expect(StatusCode::CREATED);
    }

    let file = export(&gm, &campaign).await;
    let text = serde_json::to_string(&file).unwrap();
    assert!(!text.contains("Mon secret"), "jamais les notes privées");
    let titles: Vec<&str> = file["journal"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["Le bal approche", "Le meunier ment"]);
    assert_eq!(file["rules"]["items"][0]["name"], "Anneau du Héron");
    let picture = file["rules"]["items"][0]["image"].clone();
    assert!(
        file["images"]
            .as_array()
            .unwrap()
            .iter()
            .any(|image| image["sha256"] == picture)
    );
    assert_eq!(file["characters"][0]["inventory"][0]["item"], 0);
    assert_eq!(file["rules"]["slots"].as_array().unwrap().len(), 8);
    assert_eq!(file["rules"]["stats"].as_array().unwrap().len(), 13);

    let imported: Campaign = import(&gm, &file).await.expect(StatusCode::CREATED).json();
    let catalog: ItemCatalogView = gm
        .get(&routes::campaign_items(imported.id))
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(catalog.slots.len(), 8);
    assert_eq!(catalog.items.len(), 1);
    let image = catalog.items[0].image.unwrap();
    let served = gm.get(&format!("/api/assets/{image}")).await;
    served.expect(StatusCode::OK);
    assert_eq!(served.body, png("anneau"));
    let characters: Vec<GmCharacter> = gm
        .get(&format!("/api/campaigns/{}/characters", imported.id))
        .await
        .expect(StatusCode::OK)
        .json();
    let inventory: Value = gm
        .get(&routes::campaign_character_inventory(
            imported.id,
            characters[0].character.id,
        ))
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(inventory[0]["note"], "Hérité");
    let journal: JournalView = gm
        .get(&routes::campaign_journal(imported.id))
        .await
        .expect(StatusCode::OK)
        .json();
    let titles: Vec<&str> = journal
        .entries
        .iter()
        .map(|entry| entry.title.as_str())
        .collect();
    assert_eq!(titles, ["Le meunier ment", "Le bal approche"]);

    // Fichiers truqués : refusés, sans trace.
    let count = || async {
        gm.get("/api/campaigns")
            .await
            .expect(StatusCode::OK)
            .json::<Vec<Value>>()
            .len()
    };
    let before = count().await;
    let mut smuggled = file.clone();
    smuggled["journal"].as_array_mut().unwrap().push(json!({
        "character": 0, "author": "Alice", "by_game_master": false, "category": "note",
        "title": "Glissée", "body": "", "visibility": "private", "status": "open",
        "created_at": "2026-01-01T00:00:00Z", "updated_at": "2026-01-01T00:00:00Z"
    }));
    let message = refusal(&import(&gm, &smuggled).await);
    assert!(message.contains("notes privées"), "{message}");

    let mut dangling = file.clone();
    dangling["characters"][0]["inventory"][0]["item"] = json!(5);
    let message = refusal(&import(&gm, &dangling).await);
    assert!(message.starts_with("Personnage 1"), "{message}");

    let mut missing = file.clone();
    missing["images"] = json!([]);
    let message = refusal(&import(&gm, &missing).await);
    assert!(message.contains("image"), "{message}");
    assert_eq!(count().await, before);
}
