//! Tests de l'API HTTP, exécutés contre le vrai routeur et une vraie base SQLite
//! (en mémoire).

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use jdr_core::{Campaign, CampaignStatus};
use jdr_db::Database;
use jdr_server::{AppState, HostPolicy};
use jdr_shared::{ApiError, CampaignPublicSummary, ErrorCode, Health};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tower::ServiceExt;

async fn app() -> Router {
    let db = Database::in_memory().await.unwrap();
    jdr_server::local_router(AppState { db })
}

struct Reply {
    status: StatusCode,
    body: Vec<u8>,
}

impl Reply {
    fn json<T: DeserializeOwned>(&self) -> T {
        serde_json::from_slice(&self.body).unwrap_or_else(|error| {
            panic!(
                "réponse JSON inattendue ({error}) : {}",
                String::from_utf8_lossy(&self.body)
            )
        })
    }
}

async fn call_with_host(
    app: &Router,
    method: Method,
    uri: &str,
    body: Option<Value>,
    host: &str,
) -> Reply {
    let mut request = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, host);
    let body = match body {
        Some(json) => {
            request = request.header(header::CONTENT_TYPE, "application/json");
            Body::from(json.to_string())
        }
        None => Body::empty(),
    };

    let response = app
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = response
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec();
    Reply { status, body }
}

async fn call(app: &Router, method: Method, uri: &str, body: Option<Value>) -> Reply {
    call_with_host(app, method, uri, body, "127.0.0.1:7878").await
}

async fn create(app: &Router, name: &str) -> Campaign {
    let reply = call(
        app,
        Method::POST,
        "/api/campaigns",
        Some(json!({ "name": name })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    reply.json()
}

#[tokio::test]
async fn health_reports_name_and_version() {
    let app = app().await;
    let reply = call(&app, Method::GET, "/api/health", None).await;
    assert_eq!(reply.status, StatusCode::OK);
    let health: Health = reply.json();
    assert_eq!(health.name, "JDR Tool");
    assert_eq!(health.version, env!("CARGO_PKG_VERSION"));
}

#[tokio::test]
async fn campaign_lifecycle() {
    let app = app().await;

    // Liste vide au départ.
    let reply = call(&app, Method::GET, "/api/campaigns", None).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(reply.json::<Vec<Campaign>>().is_empty());

    // Création : la saisie est normalisée par le serveur.
    let reply = call(
        &app,
        Method::POST,
        "/api/campaigns",
        Some(json!({
            "name": "  Les  Terres d'Émeraude ",
            "description": " Une épopée. ",
            "universe": "Médiéval fantastique"
        })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let created: Campaign = reply.json();
    assert_eq!(created.name, "Les Terres d'Émeraude");
    assert_eq!(created.description, "Une épopée.");
    assert_eq!(created.status, CampaignStatus::Preparation);

    // Lecture.
    let uri = format!("/api/campaigns/{}", created.id);
    let reply = call(&app, Method::GET, &uri, None).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.json::<Campaign>(), created);

    // Modification.
    let reply = call(
        &app,
        Method::PUT,
        &uri,
        Some(json!({
            "name": "Les Terres d'Émeraude — Acte II",
            "description": "",
            "universe": "Médiéval fantastique",
            "status": "active"
        })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    let updated: Campaign = reply.json();
    assert_eq!(updated.name, "Les Terres d'Émeraude — Acte II");
    assert_eq!(updated.status, CampaignStatus::Active);
    assert_eq!(updated.access_code, created.access_code);

    // La liste reflète la modification.
    let reply = call(&app, Method::GET, "/api/campaigns", None).await;
    assert_eq!(reply.json::<Vec<Campaign>>(), vec![updated]);

    // Suppression, puis la campagne n'existe plus.
    let reply = call(&app, Method::DELETE, &uri, None).await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    let reply = call(&app, Method::GET, &uri, None).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    let reply = call(&app, Method::DELETE, &uri, None).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn invalid_campaigns_are_rejected_with_field_details() {
    let app = app().await;

    let reply = call(
        &app,
        Method::POST,
        "/api/campaigns",
        Some(json!({ "name": "   ", "universe": "x".repeat(121) })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let error: ApiError = reply.json();
    assert_eq!(error.code, ErrorCode::Validation);
    let fields: Vec<_> = error.fields.iter().map(|f| f.field.as_str()).collect();
    assert_eq!(fields, ["name", "universe"]);

    // Rien n'a été enregistré.
    let reply = call(&app, Method::GET, "/api/campaigns", None).await;
    assert!(reply.json::<Vec<Campaign>>().is_empty());
}

#[tokio::test]
async fn update_is_validated_like_creation() {
    let app = app().await;
    let created = create(&app, "Valide").await;
    let uri = format!("/api/campaigns/{}", created.id);

    let reply = call(
        &app,
        Method::PUT,
        &uri,
        Some(json!({ "name": "", "status": "active" })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Statut inconnu : requête mal formée.
    let reply = call(
        &app,
        Method::PUT,
        &uri,
        Some(json!({ "name": "Valide", "status": "en_feu" })),
    )
    .await;
    assert!(reply.status.is_client_error());
    assert_eq!(reply.json::<ApiError>().code, ErrorCode::BadRequest);

    // La campagne est intacte.
    let reply = call(&app, Method::GET, &uri, None).await;
    assert_eq!(reply.json::<Campaign>(), created);
}

#[tokio::test]
async fn malformed_requests_get_json_errors() {
    let app = app().await;

    // JSON invalide.
    let request = Request::builder()
        .method(Method::POST)
        .uri("/api/campaigns")
        .header(header::HOST, "localhost")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{pas du json"))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let error: ApiError = serde_json::from_slice(&body).unwrap();
    assert_eq!(error.code, ErrorCode::BadRequest);

    // Identifiant illisible et route inconnue.
    let reply = call(&app, Method::GET, "/api/campaigns/pas-un-uuid", None).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.json::<ApiError>().code, ErrorCode::NotFound);

    let reply = call(&app, Method::GET, "/api/inconnu", None).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.json::<ApiError>().code, ErrorCode::NotFound);
}

#[tokio::test]
async fn join_lookup_reveals_only_the_public_summary() {
    let app = app().await;
    let reply = call(
        &app,
        Method::POST,
        "/api/campaigns",
        Some(json!({ "name": "Secrète", "description": "Le traître est le chambellan." })),
    )
    .await;
    let campaign: Campaign = reply.json();

    // Le joueur saisit le code avec un tiret et en minuscules.
    let typed = campaign.access_code.to_string().to_lowercase();
    let reply = call(
        &app,
        Method::POST,
        "/api/join/lookup",
        Some(json!({ "code": typed })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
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
    assert_eq!(keys, ["name", "status", "universe"]);
    assert!(!String::from_utf8_lossy(&reply.body).contains("chambellan"));
}

#[tokio::test]
async fn join_lookup_rejects_unknown_and_malformed_codes() {
    let app = app().await;
    create(&app, "Existante").await;

    let reply = call(
        &app,
        Method::POST,
        "/api/join/lookup",
        Some(json!({ "code": "ABCD-EFGH" })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);

    let reply = call(
        &app,
        Method::POST,
        "/api/join/lookup",
        Some(json!({ "code": "trop court" })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn local_server_refuses_foreign_host_names() {
    let app = app().await;
    create(&app, "Privée").await;

    // Requête arrivant sur 127.0.0.1 mais adressée à un autre nom (DNS rebinding).
    for host in ["evil.example", "127.0.0.1.evil.example:7878"] {
        let reply = call_with_host(&app, Method::GET, "/api/campaigns", None, host).await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN, "{host}");
        assert_eq!(reply.json::<ApiError>().code, ErrorCode::Forbidden);
    }

    // Sans en-tête Host du tout.
    let request = Request::builder()
        .uri("/api/campaigns")
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    for host in ["localhost:7878", "127.0.0.1", "[::1]:7878"] {
        let reply = call_with_host(&app, Method::GET, "/api/campaigns", None, host).await;
        assert_eq!(reply.status, StatusCode::OK, "{host}");
    }
}

#[tokio::test]
async fn local_server_refuses_requests_from_foreign_pages() {
    let app = app().await;

    // Requête envoyée à 127.0.0.1 par une page d'un autre site.
    let from = |origin: &'static str| {
        let app = app.clone();
        async move {
            let request = Request::builder()
                .method(Method::POST)
                .uri("/api/campaigns")
                .header(header::HOST, "127.0.0.1:7878")
                .header(header::ORIGIN, origin)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"name":"Injectée"}"#))
                .unwrap();
            app.oneshot(request).await.unwrap().status()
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
    let reply = call(&app, Method::GET, "/api/campaigns", None).await;
    assert!(reply.json::<Vec<Campaign>>().is_empty());

    // L'interface elle-même, servie localement, est acceptée (y compris derrière
    // le relais de développement de Trunk, sur un autre port).
    for origin in ["http://127.0.0.1:7878", "http://localhost:8080"] {
        assert_eq!(from(origin).await, StatusCode::CREATED, "{origin}");
    }
}

#[tokio::test]
async fn writes_require_a_json_content_type() {
    // Un formulaire HTML d'un autre site peut envoyer du texte brut sans
    // contrôle préalable du navigateur : ce type de requête ne doit rien créer.
    let app = app().await;
    let request = Request::builder()
        .method(Method::POST)
        .uri("/api/campaigns")
        .header(header::HOST, "127.0.0.1:7878")
        .header(header::CONTENT_TYPE, "text/plain")
        .body(Body::from(r#"{"name":"Injectée"}"#))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert!(response.status().is_client_error(), "{}", response.status());

    let reply = call(&app, Method::GET, "/api/campaigns", None).await;
    assert!(reply.json::<Vec<Campaign>>().is_empty());
}

#[tokio::test]
async fn exposed_server_accepts_any_host_name() {
    let db = Database::in_memory().await.unwrap();
    let app = jdr_server::router(AppState { db }, HostPolicy::Any);
    let reply = call_with_host(&app, Method::GET, "/api/health", None, "jdr.example.org").await;
    assert_eq!(reply.status, StatusCode::OK);
}

#[tokio::test]
async fn non_api_paths_never_fall_into_the_api() {
    let app = app().await;

    // Un fichier statique absent est une vraie 404, pas la page d'entrée.
    let reply = call(&app, Method::GET, "/absent.js", None).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);

    // Une adresse d'écran renvoie la page d'entrée (ou l'avis « interface non
    // construite » si Trunk n'a pas encore tourné) — jamais une erreur d'API.
    let reply = call(&app, Method::GET, "/mj/campagnes", None).await;
    assert!(
        reply.status == StatusCode::OK || reply.status == StatusCode::SERVICE_UNAVAILABLE,
        "{}",
        reply.status
    );
    assert!(
        String::from_utf8_lossy(&reply.body).contains("<!doctype html>")
            || String::from_utf8_lossy(&reply.body).contains("<!DOCTYPE html>")
    );

    // Écrire sur une adresse d'écran est refusé.
    let reply = call(&app, Method::POST, "/mj/campagnes", Some(json!({}))).await;
    assert_eq!(reply.status, StatusCode::METHOD_NOT_ALLOWED);
}
