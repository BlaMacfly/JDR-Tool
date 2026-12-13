//! Identités et permissions : qui peut faire quoi, vérifié par le serveur.

mod common;

use axum::http::{Method, StatusCode};
use common::TestServer;
use jdr_core::Role;
use jdr_shared::{ApiError, ErrorCode, Me};
use serde_json::json;

/// Routes réservées au MJ, avec un corps valide pour chacune.
fn gm_only_requests(campaign: &str) -> Vec<(Method, String, Option<serde_json::Value>)> {
    vec![
        (Method::GET, "/api/campaigns".into(), None),
        (
            Method::POST,
            "/api/campaigns".into(),
            Some(json!({ "name": "Intruse" })),
        ),
        (Method::GET, format!("/api/campaigns/{campaign}"), None),
        (
            Method::PUT,
            format!("/api/campaigns/{campaign}"),
            Some(json!({ "name": "Piratée", "status": "active" })),
        ),
        (Method::DELETE, format!("/api/campaigns/{campaign}"), None),
        (
            Method::PUT,
            "/api/auth/gm/password".into(),
            Some(json!({ "new_password": "une phrase de passe" })),
        ),
    ]
}

#[tokio::test(flavor = "multi_thread")]
async fn gm_routes_refuse_anonymous_visitors_and_players() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = gm.create_campaign("Réservée").await;
    let campaign_id = campaign.id.to_string();

    let anonymous_local = server.local_browser();
    let anonymous_lan = server.lan_browser();
    let player = server.player("Aria").await;

    for browser in [&anonymous_local, &anonymous_lan, &player] {
        for (method, uri, body) in gm_only_requests(&campaign_id) {
            let reply = browser.request(method.clone(), &uri, body, &[]).await;
            assert_eq!(
                reply.status,
                StatusCode::UNAUTHORIZED,
                "{method} {uri} : {}",
                reply.text()
            );
            assert_eq!(reply.json::<ApiError>().code, ErrorCode::Unauthorized);
        }
    }

    // Rien n'a bougé.
    let reply = gm.get(&format!("/api/campaigns/{campaign_id}")).await;
    assert_eq!(reply.json::<jdr_core::Campaign>(), campaign);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_player_token_is_worthless_as_a_gm_token() {
    let server = TestServer::new().await;
    server.gm().await.create_campaign("Réservée").await;

    // Le joueur recopie son jeton dans le cookie du MJ.
    let player = server.player("Malin").await;
    let token = player.cookie("jdr_joueur").unwrap();
    player.set_cookie("jdr_mj", &token);

    player
        .get("/api/campaigns")
        .await
        .expect(StatusCode::UNAUTHORIZED);
    let me = player.me().await;
    assert!(me.gm.is_none());
    assert!(me.player.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn forged_or_unknown_tokens_are_refused() {
    let server = TestServer::new().await;
    let browser = server.local_browser();
    browser.set_cookie("jdr_mj", &"0".repeat(64));
    browser
        .get("/api/campaigns")
        .await
        .expect(StatusCode::UNAUTHORIZED);
    browser.set_cookie("jdr_mj", "pas-un-jeton; autre=1");
    browser
        .get("/api/campaigns")
        .await
        .expect(StatusCode::UNAUTHORIZED);
}

#[tokio::test(flavor = "multi_thread")]
async fn local_gm_login_works_only_from_the_server_machine() {
    let server = TestServer::new().await;

    // Sur la machine du serveur : connexion sans mot de passe.
    let local = server.local_browser();
    assert!(local.me().await.local_gm_login);
    let me = local.login_gm_locally().await;
    assert_eq!(me.gm.unwrap().role, Role::Gm);
    local.get("/api/campaigns").await.expect(StatusCode::OK);

    // Depuis un autre appareil du réseau : refusé.
    let lan = server.lan_browser();
    assert!(!lan.me().await.local_gm_login);
    lan.post("/api/auth/gm/local", json!({}))
        .await
        .expect(StatusCode::FORBIDDEN);

    // Depuis la machine, mais à travers un relais inverse : refusé.
    let reply = server
        .local_browser()
        .request(
            Method::POST,
            "/api/auth/gm/local",
            Some(json!({})),
            &[("x-forwarded-for", "203.0.113.7")],
        )
        .await;
    reply.expect(StatusCode::FORBIDDEN);

    // Depuis la machine, mais en visant son adresse réseau : refusé aussi.
    server
        .lan_browser_at("192.168.1.10:50000")
        .post("/api/auth/gm/local", json!({}))
        .await
        .expect(StatusCode::FORBIDDEN);
}

#[tokio::test(flavor = "multi_thread")]
async fn local_gm_login_can_be_disabled() {
    let server = TestServer::with_local_login(false).await;
    let local = server.local_browser();
    assert!(!local.me().await.local_gm_login);
    local
        .post("/api/auth/gm/local", json!({}))
        .await
        .expect(StatusCode::FORBIDDEN);
}

#[tokio::test(flavor = "multi_thread")]
async fn gm_password_lifecycle() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let lan = server.lan_browser();

    // Sans mot de passe défini, la connexion à distance est impossible.
    assert!(!lan.me().await.gm_password_set);
    lan.post(
        "/api/auth/gm/login",
        json!({ "password": "n'importe quoi" }),
    )
    .await
    .expect(StatusCode::FORBIDDEN);

    // Mot de passe trop court : refusé, champ désigné.
    let reply = gm
        .put("/api/auth/gm/password", json!({ "new_password": "court" }))
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.json::<ApiError>().fields[0].field, "new_password");

    gm.put(
        "/api/auth/gm/password",
        json!({ "new_password": "la tour sombre veille" }),
    )
    .await
    .expect(StatusCode::NO_CONTENT);
    assert!(lan.me().await.gm_password_set);

    // Connexion depuis un autre appareil.
    lan.post("/api/auth/gm/login", json!({ "password": "mauvais" }))
        .await
        .expect(StatusCode::UNAUTHORIZED);
    let me: Me = lan
        .post(
            "/api/auth/gm/login",
            json!({ "password": "la tour sombre veille" }),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert!(me.gm.is_some());
    lan.get("/api/campaigns").await.expect(StatusCode::OK);

    // Changer le mot de passe exige l'actuel, et déconnecte les autres appareils.
    gm.put(
        "/api/auth/gm/password",
        json!({ "current_password": "faux", "new_password": "le dragon dort encore" }),
    )
    .await
    .expect(StatusCode::UNPROCESSABLE_ENTITY);
    gm.put(
        "/api/auth/gm/password",
        json!({
            "current_password": "la tour sombre veille",
            "new_password": "le dragon dort encore"
        }),
    )
    .await
    .expect(StatusCode::NO_CONTENT);
    gm.get("/api/campaigns").await.expect(StatusCode::OK);
    lan.get("/api/campaigns")
        .await
        .expect(StatusCode::UNAUTHORIZED);

    // Suppression : exige aussi l'actuel.
    gm.delete_with(
        "/api/auth/gm/password",
        json!({ "current_password": "la tour sombre veille" }),
    )
    .await
    .expect(StatusCode::UNPROCESSABLE_ENTITY);
    gm.delete_with(
        "/api/auth/gm/password",
        json!({ "current_password": "le dragon dort encore" }),
    )
    .await
    .expect(StatusCode::NO_CONTENT);
    assert!(!gm.me().await.gm_password_set);
    gm.delete_with("/api/auth/gm/password", json!({ "current_password": "" }))
        .await
        .expect(StatusCode::CONFLICT);
}

#[tokio::test(flavor = "multi_thread")]
async fn password_guessing_is_slowed_down() {
    let server = TestServer::new().await;
    server
        .gm()
        .await
        .put(
            "/api/auth/gm/password",
            json!({ "new_password": "la tour sombre veille" }),
        )
        .await
        .expect(StatusCode::NO_CONTENT);

    let attacker = server.lan_browser_at("192.168.1.66:50000");
    for _ in 0..5 {
        attacker
            .post("/api/auth/gm/login", json!({ "password": "essai" }))
            .await
            .expect(StatusCode::UNAUTHORIZED);
    }
    // Même le bon mot de passe est refusé tant que la fenêtre n'est pas passée.
    let reply = attacker
        .post(
            "/api/auth/gm/login",
            json!({ "password": "la tour sombre veille" }),
        )
        .await;
    reply.expect(StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(reply.json::<ApiError>().code, ErrorCode::TooManyRequests);

    // Un autre appareil n'est pas pénalisé.
    server
        .lan_browser_at("192.168.1.21:50000")
        .post(
            "/api/auth/gm/login",
            json!({ "password": "la tour sombre veille" }),
        )
        .await
        .expect(StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn player_identities() {
    let server = TestServer::new().await;
    let browser = server.lan_browser();
    assert!(browser.me().await.player.is_none());

    // Nom invalide.
    browser
        .post("/api/auth/player", json!({ "display_name": "  " }))
        .await
        .expect(StatusCode::UNPROCESSABLE_ENTITY);

    let player = browser.create_player("  Aria   la Rôdeuse ").await;
    assert_eq!(player.display_name, "Aria la Rôdeuse");
    assert_eq!(player.role, Role::Player);
    assert_eq!(browser.me().await.player, Some(player.clone()));

    // Une seule identité par navigateur.
    browser
        .post("/api/auth/player", json!({ "display_name": "Autre" }))
        .await
        .expect(StatusCode::CONFLICT);

    // Changement de nom.
    let renamed: jdr_core::User = browser
        .put(
            "/api/auth/name",
            json!({ "role": "player", "display_name": "Aria" }),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(renamed.display_name, "Aria");
    assert_eq!(renamed.id, player.id);
    // Pas d'identité de MJ : renommer le MJ est refusé.
    browser
        .put(
            "/api/auth/name",
            json!({ "role": "gm", "display_name": "Usurpateur" }),
        )
        .await
        .expect(StatusCode::UNAUTHORIZED);

    // Déconnexion : le cookie est effacé et le jeton ne vaut plus rien.
    let token = browser.cookie("jdr_joueur").unwrap();
    browser
        .post("/api/auth/logout", json!({ "role": "player" }))
        .await
        .expect(StatusCode::NO_CONTENT);
    assert!(browser.cookie("jdr_joueur").is_none());
    browser.set_cookie("jdr_joueur", &token);
    assert!(browser.me().await.player.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn identity_creation_is_rate_limited() {
    let server = TestServer::new().await;
    for index in 0..30 {
        server
            .lan_browser()
            .create_player(&format!("Joueur {index}"))
            .await;
    }
    server
        .lan_browser()
        .post("/api/auth/player", json!({ "display_name": "Un de trop" }))
        .await
        .expect(StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test(flavor = "multi_thread")]
async fn one_browser_can_be_gm_and_player_independently() {
    let server = TestServer::new().await;
    let browser = server.local_browser();
    browser.login_gm_locally().await;
    browser.create_player("Testeur").await;

    let me = browser.me().await;
    assert!(me.gm.is_some() && me.player.is_some());

    // Se déconnecter du rôle de MJ ne laisse que l'identité de joueur, qui
    // n'ouvre pas les routes du MJ.
    browser
        .post("/api/auth/logout", json!({ "role": "gm" }))
        .await
        .expect(StatusCode::NO_CONTENT);
    let me = browser.me().await;
    assert!(me.gm.is_none() && me.player.is_some());
    browser
        .get("/api/campaigns")
        .await
        .expect(StatusCode::UNAUTHORIZED);
}

#[tokio::test(flavor = "multi_thread")]
async fn exposed_server_refuses_writes_from_foreign_pages() {
    let server = TestServer::new().await;
    let lan = server.lan_browser();

    let reply = lan
        .request(
            Method::POST,
            "/api/auth/player",
            Some(json!({ "display_name": "Piégé" })),
            &[("origin", "http://evil.example")],
        )
        .await;
    reply.expect(StatusCode::FORBIDDEN);

    // Même hôte, autre port : autre origine, refusée elle aussi.
    lan.request(
        Method::POST,
        "/api/auth/player",
        Some(json!({ "display_name": "Piégé" })),
        &[("origin", "http://192.168.1.10:8080")],
    )
    .await
    .expect(StatusCode::FORBIDDEN);

    // La page servie par le serveur lui-même est acceptée.
    lan.request(
        Method::POST,
        "/api/auth/player",
        Some(json!({ "display_name": "Légitime" })),
        &[("origin", "http://192.168.1.10:7878")],
    )
    .await
    .expect(StatusCode::CREATED);
}

/// Routes de l'API, lues dans le code du serveur : `(méthode, chemin)`.
///
/// Lire le code plutôt que tenir une liste à la main : une route ajoutée plus
/// tard est vérifiée d'office.
fn declared_routes() -> Vec<(Method, String)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/api");
    let mut routes = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let source = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        let mut rest = source.as_str();
        while let Some(start) = rest.find(".route(") {
            rest = &rest[start + ".route(".len()..];
            let open = rest.find('"').unwrap();
            let close = open + 1 + rest[open + 1..].find('"').unwrap();
            let path = rest[open + 1..close].to_owned();
            // Les méthodes : jusqu'à la parenthèse qui ferme `.route(`.
            let mut depth = 1;
            let mut end = close + 1;
            for (offset, c) in rest[close + 1..].char_indices() {
                match c {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ => {}
                }
                if depth == 0 {
                    end = close + 1 + offset;
                    break;
                }
            }
            let handlers = &rest[close + 1..end];
            for (name, method) in [
                ("get(", Method::GET),
                ("post(", Method::POST),
                ("put(", Method::PUT),
                ("delete(", Method::DELETE),
            ] {
                let called = handlers.match_indices(name).any(|(at, _)| {
                    !handlers[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_')
                });
                if called {
                    routes.push((method, path.clone()));
                }
            }
            rest = &rest[end..];
        }
    }
    routes
}

/// Toute route de l'espace MJ refuse un joueur, même membre de la campagne
/// visée, et un visiteur anonyme ; et rien n'est modifié.
#[tokio::test(flavor = "multi_thread")]
async fn every_gm_route_refuses_players_and_visitors() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = gm.create_campaign("Réservée").await;
    gm.put(
        &format!("/api/campaigns/{}", campaign.id),
        json!({ "name": "Réservée", "status": "active" }),
    )
    .await
    .expect(StatusCode::OK);
    gm.put(
        &format!("/api/campaigns/{}/access", campaign.id),
        json!({ "join_policy": "open", "players_see_party": true }),
    )
    .await
    .expect(StatusCode::OK);
    let member = server.player("Membre").await;
    member
        .post(
            "/api/join",
            json!({ "code": campaign.access_code.to_string() }),
        )
        .await
        .expect(StatusCode::OK);
    let anonymous = server.lan_browser();

    let gm_space = [
        "/campaigns",
        "/backups",
        "/library",
        "/network",
        "/remote",
        "/history",
        "/packs",
    ];
    let routes: Vec<_> = declared_routes()
        .into_iter()
        .filter(|(_, path)| {
            gm_space
                .iter()
                .any(|prefix| path == prefix || path.starts_with(&format!("{prefix}/")))
                // Fichiers d'un pack : servis aussi aux joueurs de la campagne.
                && !path.starts_with("/packs/{pack}/files/")
        })
        .collect();
    assert!(routes.len() > 120, "{} routes seulement", routes.len());

    // Un identifiant valide, qui ne désigne rien.
    let other = "6f1c0e2a-9b7d-4c3e-8a5f-1d2e3f4a5b6c";
    for (method, path) in &routes {
        let uri = format!(
            "/api{}",
            path.replace("{id}", &campaign.id.to_string())
                .replace("{name}", "sauvegarde.zip")
                .split('/')
                .map(|segment| if segment.starts_with('{') {
                    other
                } else {
                    segment
                })
                .collect::<Vec<_>>()
                .join("/")
        );
        for browser in [&member, &anonymous] {
            let body = (*method != Method::GET && *method != Method::DELETE).then(|| json!({}));
            let reply = browser.request(method.clone(), &uri, body, &[]).await;
            assert_eq!(
                reply.status,
                StatusCode::UNAUTHORIZED,
                "{method} {uri} : {}",
                reply.text()
            );
        }
    }

    // Rien n'a bougé.
    let reply = gm.get(&format!("/api/campaigns/{}", campaign.id)).await;
    assert_eq!(reply.json::<jdr_core::Campaign>().name, "Réservée");
}
