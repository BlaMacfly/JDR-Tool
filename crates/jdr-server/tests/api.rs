//! Tests de l'API HTTP, exécutés contre le vrai routeur et une vraie base SQLite
//! (en mémoire).

mod common;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::TestServer;
use jdr_core::{Campaign, CampaignStatus};
use jdr_shared::{ApiError, CampaignPublicSummary, ErrorCode, Health};
use serde_json::{Value, json};

#[tokio::test(flavor = "multi_thread")]
async fn health_reports_name_and_version() {
    let server = TestServer::new().await;
    let reply = server.local_browser().get("/api/health").await;
    reply.expect(StatusCode::OK);
    let health: Health = reply.json();
    assert_eq!(health.name, "JDR Tool");
    assert_eq!(health.version, env!("CARGO_PKG_VERSION"));
}

/// Sans tunnel de l'application devant lui, le serveur répond « rien » à
/// l'état du tunnel, plutôt qu'une erreur 404 dans la console du joueur.
#[tokio::test(flavor = "multi_thread")]
async fn tunnel_status_is_empty_without_a_tunnel() {
    let server = TestServer::new().await;
    let reply = server
        .local_browser()
        .get(jdr_shared::routes::TUNNEL_STATUS)
        .await;
    reply.expect(StatusCode::NO_CONTENT);
}

#[tokio::test(flavor = "multi_thread")]
async fn campaign_lifecycle() {
    let gm = TestServer::new().await.gm().await;

    // Liste vide au départ.
    let reply = gm.get("/api/campaigns").await;
    reply.expect(StatusCode::OK);
    assert!(reply.json::<Vec<Campaign>>().is_empty());

    // Création : la saisie est normalisée par le serveur.
    let reply = gm
        .post(
            "/api/campaigns",
            json!({
                "name": "  Les  Terres d'Émeraude ",
                "description": " Une épopée. ",
                "universe": "Médiéval fantastique"
            }),
        )
        .await;
    reply.expect(StatusCode::CREATED);
    let created: Campaign = reply.json();
    assert_eq!(created.name, "Les Terres d'Émeraude");
    assert_eq!(created.description, "Une épopée.");
    assert_eq!(created.status, CampaignStatus::Preparation);

    // Lecture.
    let uri = format!("/api/campaigns/{}", created.id);
    let reply = gm.get(&uri).await;
    reply.expect(StatusCode::OK);
    assert_eq!(reply.json::<Campaign>(), created);

    // Modification.
    let reply = gm
        .put(
            &uri,
            json!({
                "name": "Les Terres d'Émeraude — Acte II",
                "description": "",
                "universe": "Médiéval fantastique",
                "status": "active"
            }),
        )
        .await;
    reply.expect(StatusCode::OK);
    let updated: Campaign = reply.json();
    assert_eq!(updated.name, "Les Terres d'Émeraude — Acte II");
    assert_eq!(updated.status, CampaignStatus::Active);
    assert_eq!(updated.access_code, created.access_code);

    // La liste reflète la modification.
    let reply = gm.get("/api/campaigns").await;
    assert_eq!(reply.json::<Vec<Campaign>>(), vec![updated]);

    // Suppression, puis la campagne n'existe plus.
    gm.delete(&uri).await.expect(StatusCode::NO_CONTENT);
    gm.get(&uri).await.expect(StatusCode::NOT_FOUND);
    gm.delete(&uri).await.expect(StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread")]
async fn invalid_campaigns_are_rejected_with_field_details() {
    let gm = TestServer::new().await.gm().await;

    let reply = gm
        .post(
            "/api/campaigns",
            json!({ "name": "   ", "universe": "x".repeat(121) }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    let error: ApiError = reply.json();
    assert_eq!(error.code, ErrorCode::Validation);
    let fields: Vec<_> = error.fields.iter().map(|f| f.field.as_str()).collect();
    assert_eq!(fields, ["name", "universe"]);

    // Rien n'a été enregistré.
    let reply = gm.get("/api/campaigns").await;
    assert!(reply.json::<Vec<Campaign>>().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn update_is_validated_like_creation() {
    let gm = TestServer::new().await.gm().await;
    let created = gm.create_campaign("Valide").await;
    let uri = format!("/api/campaigns/{}", created.id);

    gm.put(&uri, json!({ "name": "", "status": "active" }))
        .await
        .expect(StatusCode::UNPROCESSABLE_ENTITY);

    // Statut inconnu : requête mal formée.
    let reply = gm
        .put(&uri, json!({ "name": "Valide", "status": "en_feu" }))
        .await;
    assert!(reply.status.is_client_error());
    assert_eq!(reply.json::<ApiError>().code, ErrorCode::BadRequest);

    // La campagne est intacte.
    assert_eq!(gm.get(&uri).await.json::<Campaign>(), created);
}

#[tokio::test(flavor = "multi_thread")]
async fn malformed_requests_get_json_errors() {
    let gm = TestServer::new().await.gm().await;

    // JSON invalide.
    let request = Request::builder()
        .method(Method::POST)
        .uri("/api/campaigns")
        .header(header::HOST, "localhost")
        .header(
            header::COOKIE,
            format!("jdr_mj={}", gm.cookie("jdr_mj").unwrap()),
        )
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{pas du json"))
        .unwrap();
    let reply = gm.send(request).await;
    reply.expect(StatusCode::BAD_REQUEST);
    assert_eq!(reply.json::<ApiError>().code, ErrorCode::BadRequest);

    // Identifiant illisible et route inconnue.
    let reply = gm.get("/api/campaigns/pas-un-uuid").await;
    reply.expect(StatusCode::NOT_FOUND);
    assert_eq!(reply.json::<ApiError>().code, ErrorCode::NotFound);

    let reply = gm.get("/api/inconnu").await;
    reply.expect(StatusCode::NOT_FOUND);
    assert_eq!(reply.json::<ApiError>().code, ErrorCode::NotFound);
}

#[tokio::test(flavor = "multi_thread")]
async fn join_lookup_reveals_only_the_public_summary() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign: Campaign = gm
        .post(
            "/api/campaigns",
            json!({ "name": "Secrète", "description": "Le traître est le chambellan." }),
        )
        .await
        .json();

    // Le joueur, sans aucune identité, saisit le code avec un tiret et en minuscules.
    let visitor = server.lan_browser();
    let typed = campaign.access_code.to_string().to_lowercase();
    let reply = visitor
        .post("/api/join/lookup", json!({ "code": typed }))
        .await;
    reply.expect(StatusCode::OK);
    let summary: CampaignPublicSummary = reply.json();
    assert_eq!(summary.name, "Secrète");
    assert_eq!(summary.status, CampaignStatus::Preparation);

    // Ni la description (notes du MJ), ni l'identifiant, ni le code ne fuient.
    let raw: Value = reply.json();
    let keys: Vec<_> = raw
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    // La liste des champs est figée ici : en ajouter un doit être une décision.
    assert_eq!(
        keys,
        [
            "gm_name",
            "join_policy",
            "membership",
            "name",
            "public_description",
            "status",
            "universe"
        ]
    );
    assert!(!reply.text().contains("chambellan"));
}

#[tokio::test(flavor = "multi_thread")]
async fn join_lookup_rejects_unknown_and_malformed_codes() {
    let server = TestServer::new().await;
    server.gm().await.create_campaign("Existante").await;
    let visitor = server.lan_browser();

    visitor
        .post("/api/join/lookup", json!({ "code": "ABCD-EFGH" }))
        .await
        .expect(StatusCode::NOT_FOUND);
    visitor
        .post("/api/join/lookup", json!({ "code": "trop court" }))
        .await
        .expect(StatusCode::BAD_REQUEST);
}

#[tokio::test(flavor = "multi_thread")]
async fn local_server_refuses_foreign_host_names() {
    let gm = TestServer::new().await.gm().await;
    gm.create_campaign("Privée").await;

    // Requête arrivant sur 127.0.0.1 mais adressée à un autre nom (DNS rebinding).
    for host in ["evil.example", "127.0.0.1.evil.example:7878"] {
        let reply = gm.with_host(host).get("/api/campaigns").await;
        reply.expect(StatusCode::FORBIDDEN);
        assert_eq!(reply.json::<ApiError>().code, ErrorCode::Forbidden);
    }

    // Sans en-tête Host du tout.
    let request = Request::builder()
        .uri("/api/health")
        .body(Body::empty())
        .unwrap();
    gm.send(request).await.expect(StatusCode::FORBIDDEN);

    for host in ["localhost:7878", "127.0.0.1", "[::1]:7878"] {
        gm.with_host(host)
            .get("/api/campaigns")
            .await
            .expect(StatusCode::OK);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn local_server_refuses_requests_from_foreign_pages() {
    let gm = TestServer::new().await.gm().await;

    // Requête envoyée à 127.0.0.1 par une page d'un autre site.
    let from = |origin: &'static str| {
        let gm = gm.clone();
        async move {
            gm.request(
                Method::POST,
                "/api/campaigns",
                Some(json!({ "name": "Injectée" })),
                &[("origin", origin)],
            )
            .await
            .status
        }
    };

    for origin in [
        "https://evil.example",
        "null",
        "http://127.0.0.1.evil.example",
    ] {
        assert_eq!(from(origin).await, StatusCode::FORBIDDEN, "{origin}");
    }
    // Rien n'a été créé.
    assert!(
        gm.get("/api/campaigns")
            .await
            .json::<Vec<Campaign>>()
            .is_empty()
    );

    // L'interface elle-même, servie localement, est acceptée (y compris derrière
    // le relais de développement de Trunk, sur un autre port).
    for origin in ["http://127.0.0.1:7878", "http://localhost:8080"] {
        assert_eq!(from(origin).await, StatusCode::CREATED, "{origin}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn writes_require_a_json_content_type() {
    // Un formulaire HTML d'un autre site peut envoyer du texte brut sans
    // contrôle préalable du navigateur : ce type de requête ne doit rien créer.
    let gm = TestServer::new().await.gm().await;
    let request = Request::builder()
        .method(Method::POST)
        .uri("/api/campaigns")
        .header(header::HOST, "127.0.0.1:7878")
        .header(
            header::COOKIE,
            format!("jdr_mj={}", gm.cookie("jdr_mj").unwrap()),
        )
        .header(header::CONTENT_TYPE, "text/plain")
        .body(Body::from(r#"{"name":"Injectée"}"#))
        .unwrap();
    let reply = gm.send(request).await;
    assert!(reply.status.is_client_error(), "{}", reply.status);

    assert!(
        gm.get("/api/campaigns")
            .await
            .json::<Vec<Campaign>>()
            .is_empty()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn exposed_server_accepts_any_host_name() {
    let server = TestServer::new().await;
    server
        .lan_browser()
        .with_host("jdr.example.org")
        .get("/api/health")
        .await
        .expect(StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn non_api_paths_never_fall_into_the_api() {
    let browser = TestServer::new().await.local_browser();

    // Un fichier statique absent est une vraie 404, pas la page d'entrée.
    browser
        .get("/absent.js")
        .await
        .expect(StatusCode::NOT_FOUND);

    // Une adresse d'écran renvoie la page d'entrée (ou l'avis « interface non
    // construite » si Trunk n'a pas encore tourné) — jamais une erreur d'API.
    let reply = browser.get("/mj/campagnes").await;
    assert!(
        reply.status == StatusCode::OK || reply.status == StatusCode::SERVICE_UNAVAILABLE,
        "{}",
        reply.status
    );
    assert!(reply.text().to_lowercase().contains("<!doctype html>"));

    // Écrire sur une adresse d'écran est refusé.
    browser
        .post("/mj/campagnes", json!({}))
        .await
        .expect(StatusCode::METHOD_NOT_ALLOWED);
}

/// Les fichiers de l'interface partent compressés (gzip en HTTP, Brotli pour
/// les navigateurs qui l'annoncent), avec un ETag propre à chaque version, et
/// se décompressent à l'identique.
#[tokio::test(flavor = "multi_thread")]
async fn interface_files_are_served_compressed() {
    use std::io::Read;

    let server = TestServer::new().await;
    let browser = server.local_browser();
    let plain = browser.get("/").await;
    if plain.status == StatusCode::SERVICE_UNAVAILABLE {
        // Interface non compilée (intégration continue) : rien à compresser.
        return;
    }
    plain.expect(StatusCode::OK);
    assert!(plain.headers.get(header::CONTENT_ENCODING).is_none());
    assert_eq!(plain.headers[header::VARY], "accept-encoding");
    let plain_etag = plain.headers[header::ETAG].to_str().unwrap().to_owned();

    // La compression se fait en arrière-plan : les premières réponses peuvent
    // partir telles quelles.
    let fetch = |encoding: &'static str| {
        let browser = browser.clone();
        async move {
            for _ in 0..100 {
                let reply = browser
                    .request(Method::GET, "/", None, &[("accept-encoding", encoding)])
                    .await;
                if reply.headers.contains_key(header::CONTENT_ENCODING) {
                    return reply;
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            panic!("jamais compressé en {encoding}");
        }
    };

    let gzip = fetch("gzip, deflate").await;
    assert_eq!(gzip.headers[header::CONTENT_ENCODING], "gzip");
    let mut decoded = Vec::new();
    flate2::read::GzDecoder::new(&gzip.body[..])
        .read_to_end(&mut decoded)
        .unwrap();
    assert_eq!(decoded, plain.body);
    let gzip_etag = gzip.headers[header::ETAG].to_str().unwrap().to_owned();
    assert_ne!(gzip_etag, plain_etag);

    let brotli = fetch("gzip, deflate, br").await;
    assert_eq!(brotli.headers[header::CONTENT_ENCODING], "br");
    let mut decoded = Vec::new();
    brotli::Decompressor::new(&brotli.body[..], 4096)
        .read_to_end(&mut decoded)
        .unwrap();
    assert_eq!(decoded, plain.body);

    // La revalidation reconnaît la version déjà reçue.
    let again = browser
        .request(
            Method::GET,
            "/",
            None,
            &[("accept-encoding", "gzip"), ("if-none-match", &gzip_etag)],
        )
        .await;
    again.expect(StatusCode::NOT_MODIFIED);
}
