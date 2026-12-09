//! Tests du démarrage réel du serveur (socket TCP et fichier SQLite).

use std::net::SocketAddr;

use jdr_server::ServerConfig;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// Envoie une requête HTTP/1.1 minimale et renvoie la réponse brute.
async fn http(addr: SocketAddr, request: &str) -> String {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    response
}

/// Requête POST JSON, avec un éventuel cookie.
async fn post(addr: SocketAddr, host: &str, path: &str, body: &str, cookie: &str) -> String {
    http(
        addr,
        &format!(
            "POST {path} HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\n\
             Cookie: {cookie}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ),
    )
    .await
}

/// Valeur `nom=valeur` du cookie de session posé par la réponse.
fn session_cookie(response: &str) -> String {
    response
        .lines()
        .find_map(|line| line.strip_prefix("set-cookie: "))
        .and_then(|value| value.split(';').next())
        .unwrap_or_else(|| panic!("aucun cookie posé : {response}"))
        .to_owned()
}

#[tokio::test]
async fn serves_over_tcp_and_persists_across_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let config = ServerConfig {
        bind: "127.0.0.1:0".parse().unwrap(),
        data_dir: dir.path().join("donnees"),
        local_gm_login: true,
    };

    // Premier lancement : le MJ se connecte (adresse réellement locale) et crée
    // une campagne.
    let server = jdr_server::start(config.clone()).await.unwrap();
    let addr = server.addr();
    assert_ne!(addr.port(), 0);

    let host = addr.to_string();
    let response = post(addr, &host, "/api/auth/gm/local", "{}", "").await;
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    let cookie = session_cookie(&response);

    let response = post(
        addr,
        &host,
        "/api/campaigns",
        r#"{"name":"Persistante"}"#,
        &cookie,
    )
    .await;
    assert!(response.starts_with("HTTP/1.1 201"), "{response}");
    server.stop().await;

    // À l'arrêt, les changements de la séance de travail sont sauvegardés.
    let backups = || {
        std::fs::read_dir(dir.path().join("donnees").join("sauvegardes"))
            .map(|entries| {
                entries
                    .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    let saved = backups();
    assert_eq!(saved.len(), 1, "{saved:?}");
    assert!(saved[0].ends_with("-auto.db"), "{saved:?}");

    // Second lancement sur le même dossier : la campagne et la session du MJ
    // sont toujours là.
    let server = jdr_server::start(config).await.unwrap();
    let addr = server.addr();
    let response = http(
        addr,
        &format!(
            "GET /api/campaigns HTTP/1.1\r\nHost: {addr}\r\nCookie: {cookie}\r\n\
             Connection: close\r\n\r\n"
        ),
    )
    .await;
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.contains("Persistante"), "{response}");
    server.stop().await;
    // Rien n'a changé depuis : pas de nouvelle sauvegarde.
    assert_eq!(backups(), saved);
}

#[tokio::test]
async fn network_server_keeps_gm_routes_closed() {
    let dir = tempfile::tempdir().unwrap();
    // Ouvert au réseau, connexion locale du MJ désactivée (cas d'un serveur
    // derrière un relais inverse).
    let server = jdr_server::start(ServerConfig {
        bind: "0.0.0.0:0".parse().unwrap(),
        data_dir: dir.path().to_path_buf(),
        local_gm_login: false,
    })
    .await
    .unwrap();
    let addr: SocketAddr = ([127, 0, 0, 1], server.addr().port()).into();
    let host = "jdr.example.org";

    let response = http(
        addr,
        &format!("GET /api/health HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"),
    )
    .await;
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");

    let response = post(addr, host, "/api/campaigns", r#"{"name":"Intruse"}"#, "").await;
    assert!(response.starts_with("HTTP/1.1 401"), "{response}");

    let response = post(addr, "127.0.0.1", "/api/auth/gm/local", "{}", "").await;
    assert!(response.starts_with("HTTP/1.1 403"), "{response}");

    server.stop().await;
}

#[tokio::test]
async fn gm_password_can_be_set_from_the_command_line() {
    let dir = tempfile::tempdir().unwrap();
    jdr_server::admin::set_gm_password(dir.path(), Some("court"))
        .await
        .unwrap_err();
    jdr_server::admin::set_gm_password(dir.path(), Some("la tour sombre veille"))
        .await
        .unwrap();

    let server = jdr_server::start(ServerConfig {
        bind: "127.0.0.1:0".parse().unwrap(),
        data_dir: dir.path().to_path_buf(),
        local_gm_login: false,
    })
    .await
    .unwrap();
    let addr = server.addr();
    let host = addr.to_string();

    let response = post(
        addr,
        &host,
        "/api/auth/gm/login",
        r#"{"password":"la tour sombre veille"}"#,
        "",
    )
    .await;
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    let cookie = session_cookie(&response);
    let response = http(
        addr,
        &format!(
            "GET /api/campaigns HTTP/1.1\r\nHost: {host}\r\nCookie: {cookie}\r\n\
             Connection: close\r\n\r\n"
        ),
    )
    .await;
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    server.stop().await;

    // Suppression : la connexion par mot de passe redevient impossible.
    jdr_server::admin::set_gm_password(dir.path(), None)
        .await
        .unwrap();
}
