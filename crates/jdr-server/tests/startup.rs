//! Tests du démarrage réel du serveur (socket TCP et fichier SQLite).

use std::net::SocketAddr;

use jdr_server::{ServerConfig, StartError};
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

#[tokio::test]
async fn refuses_remote_bind_without_explicit_opt_in() {
    let dir = tempfile::tempdir().unwrap();
    let result = jdr_server::start(ServerConfig {
        bind: "0.0.0.0:0".parse().unwrap(),
        data_dir: dir.path().to_path_buf(),
        allow_remote: false,
    })
    .await;

    assert!(matches!(result, Err(StartError::RemoteBindRefused(_))));
    // Refusé avant toute création de fichier.
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn serves_over_tcp_and_persists_across_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let config = ServerConfig {
        bind: "127.0.0.1:0".parse().unwrap(),
        data_dir: dir.path().join("donnees"),
        allow_remote: false,
    };

    // Premier lancement : création d'une campagne.
    let server = jdr_server::start(config.clone()).await.unwrap();
    let addr = server.addr();
    assert_ne!(addr.port(), 0);

    let body = r#"{"name":"Persistante"}"#;
    let response = http(
        addr,
        &format!(
            "POST /api/campaigns HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ),
    )
    .await;
    assert!(response.starts_with("HTTP/1.1 201"), "{response}");
    server.stop().await;

    // Second lancement sur le même dossier : la campagne est toujours là.
    let server = jdr_server::start(config).await.unwrap();
    let addr = server.addr();
    let response = http(
        addr,
        &format!("GET /api/campaigns HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"),
    )
    .await;
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.contains("Persistante"), "{response}");
    server.stop().await;
}
