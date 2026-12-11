//! Ouvrir un serveur JDR Tool par son adresse depuis l'application : la
//! vérification faite par le serveur local avant que la fenêtre s'y rende.

mod common;

use std::net::{Ipv4Addr, SocketAddr};

use axum::http::StatusCode;
use common::TestServer;
use jdr_server::{RunningServer, ServerConfig, Tls};
use jdr_shared::{ApiError, KnownServer, routes};
use serde_json::json;

const LOCAL: Ipv4Addr = Ipv4Addr::LOCALHOST;

/// Le serveur d'un MJ, joignable en HTTP sur la machine locale.
async fn gm_server(dir: &std::path::Path, tls: Tls) -> RunningServer {
    jdr_server::start(ServerConfig {
        bind: SocketAddr::from((LOCAL, 0)),
        data_dir: dir.to_owned(),
        database_url: None,
        local_gm_login: false,
        share_ip: LOCAL.into(),
        tls,
        redirect_http: None,
    })
    .await
    .unwrap()
}

fn message(reply: &common::Reply) -> String {
    reply.json::<ApiError>().message
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_is_opened_by_its_address() {
    let vps_dir = tempfile::tempdir().unwrap();
    let vps = gm_server(vps_dir.path(), Tls::None).await;
    let address = format!("http://127.0.0.1:{}", vps.addr().port());

    let app = TestServer::new().await;
    let gm = app.gm().await;
    let server: KnownServer = gm
        .post(
            routes::REMOTE_SERVERS,
            json!({ "address": format!("{address}/joueur") }),
        )
        .await
        .expect(StatusCode::CREATED)
        .json();
    assert_eq!(server.url, address);
    assert_eq!(server.version, env!("CARGO_PKG_VERSION"));
    let list: Vec<KnownServer> = gm
        .get(routes::REMOTE_SERVERS)
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(list, vec![server.clone()]);

    // Réservé à l'utilisateur de l'appareil : ni un appareil du réseau, ni
    // un joueur.
    let lan = app.lan_browser();
    let refused = lan
        .post(routes::REMOTE_SERVERS, json!({ "address": address }))
        .await;
    assert!(
        matches!(
            refused.status,
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        ),
        "{}",
        refused.status
    );
    let player = app.player("Bruno").await;
    let refused = player.get(routes::REMOTE_SERVERS).await;
    assert!(
        matches!(
            refused.status,
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        ),
        "{}",
        refused.status
    );

    let list: Vec<KnownServer> = gm
        .delete(&routes::remote_server(server.id))
        .await
        .expect(StatusCode::OK)
        .json();
    assert!(list.is_empty());
    gm.delete(&routes::remote_server(server.id))
        .await
        .expect(StatusCode::NOT_FOUND);
    vps.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn bad_addresses_get_a_clear_message() {
    let app = TestServer::new().await;
    let gm = app.gm().await;
    let field = |reply: &common::Reply| {
        let error = reply.json::<ApiError>();
        assert_eq!(error.fields.len(), 1, "{error:?}");
        assert_eq!(error.fields[0].field, "address");
        error.fields[0].message.clone()
    };

    for (address, expected) in [
        ("", "Indiquez l'adresse"),
        ("jdr1-abc", "code d'invitation"),
        ("ftp://jdr.exemple.fr", "http:// ou https://"),
        // L'application elle-même (adresse du serveur de test).
        ("http://127.0.0.1:17878", "cette application-ci"),
    ] {
        let reply = gm
            .post(routes::REMOTE_SERVERS, json!({ "address": address }))
            .await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{address}");
        let text = field(&reply);
        assert!(text.contains(expected), "{address} : {text}");
    }

    // Rien n'écoute à cette adresse.
    let closed = std::net::TcpListener::bind((LOCAL, 0)).unwrap();
    let port = closed.local_addr().unwrap().port();
    drop(closed);
    let reply = gm
        .post(
            routes::REMOTE_SERVERS,
            json!({ "address": format!("http://127.0.0.1:{port}") }),
        )
        .await;
    reply.expect(StatusCode::CONFLICT);
    assert!(
        message(&reply).contains("injoignable"),
        "{}",
        message(&reply)
    );

    // Un serveur web qui n'est pas JDR Tool.
    let other = tokio::net::TcpListener::bind((LOCAL, 0)).await.unwrap();
    let other_port = other.local_addr().unwrap().port();
    let other_task = tokio::spawn(async move {
        let app = axum::Router::new().route(
            "/api/health",
            axum::routing::get(|| async { axum::Json(json!({ "status": "ok" })) }),
        );
        axum::serve(other, app).await.unwrap();
    });
    let reply = gm
        .post(
            routes::REMOTE_SERVERS,
            json!({ "address": format!("http://127.0.0.1:{other_port}") }),
        )
        .await;
    reply.expect(StatusCode::CONFLICT);
    assert!(
        message(&reply).contains("pas un serveur JDR Tool"),
        "{}",
        message(&reply)
    );
    other_task.abort();

    // Un serveur JDR Tool en HTTPS, au certificat auto-signé : refusé, comme
    // le refuserait la fenêtre de l'application.
    let vps_dir = tempfile::tempdir().unwrap();
    let generated = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
    std::fs::write(vps_dir.path().join("cert.pem"), generated.cert.pem()).unwrap();
    std::fs::write(
        vps_dir.path().join("key.pem"),
        generated.signing_key.serialize_pem(),
    )
    .unwrap();
    let vps = gm_server(
        vps_dir.path(),
        Tls::Files {
            certificate: vps_dir.path().join("cert.pem"),
            key: vps_dir.path().join("key.pem"),
        },
    )
    .await;
    let port = vps.addr().port();
    let reply = gm
        .post(
            routes::REMOTE_SERVERS,
            json!({ "address": format!("localhost:{port}") }),
        )
        .await;
    reply.expect(StatusCode::CONFLICT);
    assert!(
        message(&reply).contains("certificat HTTPS n'est pas reconnu"),
        "{}",
        message(&reply)
    );
    // Et un serveur en HTTP qu'on croit en HTTPS (adresse sans protocole).
    let plain_dir = tempfile::tempdir().unwrap();
    let plain = gm_server(plain_dir.path(), Tls::None).await;
    let reply = gm
        .post(
            routes::REMOTE_SERVERS,
            json!({ "address": format!("127.0.0.1:{}", plain.addr().port()) }),
        )
        .await;
    reply.expect(StatusCode::CONFLICT);
    assert!(
        message(&reply).contains("injoignable"),
        "{}",
        message(&reply)
    );

    let list: Vec<KnownServer> = gm
        .get(routes::REMOTE_SERVERS)
        .await
        .expect(StatusCode::OK)
        .json();
    assert!(list.is_empty());
    vps.stop().await;
    plain.stop().await;
}
