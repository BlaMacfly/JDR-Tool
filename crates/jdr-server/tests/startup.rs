//! Tests du démarrage réel du serveur (socket TCP et fichier SQLite).
//!
//! Rien n'y écoute sur le réseau : seulement sur la machine locale (le partage
//! aussi, par `share_ip`). Une écoute sur `0.0.0.0` ferait apparaître, à chaque
//! nouvelle compilation des tests, une demande du pare-feu de Windows.

use std::net::SocketAddr;
use std::time::Duration;

use jdr_server::ServerConfig;
use jdr_shared::{NETWORK_DEFAULT_PORT, NetworkMode};

const LOCAL: std::net::IpAddr = std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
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
    persists_across_restarts(None).await;
}

/// Le même service sur une base PostgreSQL, si `JDR_TEST_POSTGRES_URL` en
/// désigne une ; sans elle, le test n'a rien à vérifier.
#[tokio::test]
async fn serves_from_postgres_and_persists_across_restarts() {
    let Ok(url) = std::env::var(jdr_db::TEST_POSTGRES_URL) else {
        eprintln!(
            "{} non définie : test sans objet",
            jdr_db::TEST_POSTGRES_URL
        );
        return;
    };
    let url = jdr_db::Database::test_schema(&url).await.unwrap();
    persists_across_restarts(Some(url)).await;
}

async fn persists_across_restarts(database_url: Option<String>) {
    let dir = tempfile::tempdir().unwrap();
    let on_postgres = database_url.is_some();
    let config = ServerConfig {
        bind: "127.0.0.1:0".parse().unwrap(),
        data_dir: dir.path().join("donnees"),
        database_url,
        local_gm_login: true,
        share_ip: LOCAL,
        tls: jdr_server::Tls::None,
        redirect_http: None,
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
    // Sous PostgreSQL, le dossier de données ne contient pas de base SQLite.
    assert_eq!(
        dir.path().join("donnees").join("jdr-tool.db").exists(),
        !on_postgres
    );
}

#[tokio::test]
async fn network_listener_keeps_gm_routes_closed() {
    let dir = tempfile::tempdir().unwrap();
    // Partagé sur le réseau, connexion locale du MJ désactivée (cas d'un
    // serveur derrière un relais inverse) : les garde-fous d'une écoute
    // ouverte au réseau s'appliquent.
    std::fs::write(
        dir.path().join(jdr_server::network::SETTINGS_FILE),
        format!(r#"{{"enabled":true,"port":{}}}"#, free_port()),
    )
    .unwrap();
    let server = jdr_server::start(ServerConfig {
        bind: "127.0.0.1:0".parse().unwrap(),
        data_dir: dir.path().to_path_buf(),
        database_url: None,
        local_gm_login: false,
        share_ip: LOCAL,
        tls: jdr_server::Tls::None,
        redirect_http: None,
    })
    .await
    .unwrap();
    let status = server.network_status().await;
    assert_eq!(status.mode, NetworkMode::Shared, "{status:?}");
    let addr: SocketAddr = (LOCAL, status.port).into();
    let host = "jdr.example.org";

    let response = http(addr, &health(host, None)).await;
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");

    let response = post(addr, host, "/api/campaigns", r#"{"name":"Intruse"}"#, "").await;
    assert!(response.starts_with("HTTP/1.1 401"), "{response}");

    let response = post(addr, "127.0.0.1", "/api/auth/gm/local", "{}", "").await;
    assert!(response.starts_with("HTTP/1.1 403"), "{response}");

    server.stop().await;
}

/// Comme dans l'application de bureau, la connexion locale du MJ est permise :
/// elle l'est sur l'écoute locale, jamais par le partage sur le réseau, même
/// pour une requête venue de 127.0.0.1 et adressée à `localhost` (ce que
/// produirait un tunnel SSH ou ngrok ouvert vers le partage).
#[tokio::test]
async fn the_network_share_never_grants_the_local_gm_login() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(jdr_server::network::SETTINGS_FILE),
        format!(r#"{{"enabled":true,"port":{}}}"#, free_port()),
    )
    .unwrap();
    let server = jdr_server::start(ServerConfig {
        bind: "127.0.0.1:0".parse().unwrap(),
        data_dir: dir.path().to_path_buf(),
        database_url: None,
        local_gm_login: true,
        share_ip: LOCAL,
        tls: jdr_server::Tls::None,
        redirect_http: None,
    })
    .await
    .unwrap();
    let status = server.network_status().await;
    assert_eq!(status.mode, NetworkMode::Shared, "{status:?}");
    let shared: SocketAddr = (LOCAL, status.port).into();

    for host in ["localhost", "127.0.0.1"] {
        let response = post(shared, host, "/api/auth/gm/local", "{}", "").await;
        assert!(response.starts_with("HTTP/1.1 403"), "{response}");
    }
    let response = post(server.addr(), "localhost", "/api/auth/gm/local", "{}", "").await;
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");

    server.stop().await;
}

#[tokio::test]
async fn gm_password_can_be_set_from_the_command_line() {
    let dir = tempfile::tempdir().unwrap();
    jdr_server::admin::set_gm_password(dir.path(), None, Some("court"))
        .await
        .unwrap_err();
    jdr_server::admin::set_gm_password(dir.path(), None, Some("la tour sombre veille"))
        .await
        .unwrap();

    let server = jdr_server::start(ServerConfig {
        bind: "127.0.0.1:0".parse().unwrap(),
        data_dir: dir.path().to_path_buf(),
        database_url: None,
        local_gm_login: false,
        share_ip: LOCAL,
        tls: jdr_server::Tls::None,
        redirect_http: None,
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
    jdr_server::admin::set_gm_password(dir.path(), None, None)
        .await
        .unwrap();
}

/// Requête quelconque, corps JSON facultatif, avec un éventuel cookie.
async fn send(
    addr: SocketAddr,
    method: &str,
    host: &str,
    path: &str,
    body: &str,
    cookie: &str,
) -> String {
    http(
        addr,
        &format!(
            "{method} {path} HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\n\
             Cookie: {cookie}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ),
    )
    .await
}

/// Corps JSON d'une réponse brute.
fn json_body(response: &str) -> serde_json::Value {
    let (_, body) = response
        .split_once("\r\n\r\n")
        .unwrap_or_else(|| panic!("réponse sans corps : {response}"));
    serde_json::from_str(body).unwrap_or_else(|error| panic!("{error} : {response}"))
}

/// Un port libre sur cette machine.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Vrai si plus rien n'écoute à cette adresse.
async fn closed(addr: SocketAddr) -> bool {
    matches!(
        tokio::time::timeout(Duration::from_secs(10), TcpStream::connect(addr)).await,
        Ok(Err(_)) | Err(_)
    )
}

fn health(host: &str, origin: Option<&str>) -> String {
    let origin = origin
        .map(|origin| format!("Origin: {origin}\r\n"))
        .unwrap_or_default();
    format!("GET /api/health HTTP/1.1\r\nHost: {host}\r\n{origin}Connection: close\r\n\r\n")
}

#[tokio::test]
async fn the_desktop_server_can_be_shared_on_the_network() {
    let dir = tempfile::tempdir().unwrap();
    let config = ServerConfig {
        bind: "127.0.0.1:0".parse().unwrap(),
        data_dir: dir.path().to_path_buf(),
        database_url: None,
        local_gm_login: true,
        share_ip: LOCAL,
        tls: jdr_server::Tls::None,
        redirect_http: None,
    };
    let server = jdr_server::start(config.clone()).await.unwrap();
    let addr = server.addr();
    let host = addr.to_string();
    let cookie = session_cookie(&post(addr, &host, "/api/auth/gm/local", "{}", "").await);

    // Fermé au départ, et réglable par le MJ seul.
    let status = json_body(&send(addr, "GET", &host, "/api/network", "", &cookie).await);
    assert_eq!(status["mode"], "local");
    assert_eq!(status["port"], NETWORK_DEFAULT_PORT);
    let response = send(addr, "GET", &host, "/api/network", "", "").await;
    assert!(response.starts_with("HTTP/1.1 401"), "{response}");

    let port = free_port();
    let open = format!(r#"{{"enabled":true,"port":{port}}}"#);
    let response = send(addr, "PUT", &host, "/api/network", &open, &cookie).await;
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    let status = json_body(&response);
    assert_eq!(status["mode"], "shared");
    assert_eq!(status["port"], port);

    // La seconde écoute sert l'application, avec les garde-fous d'un serveur
    // exposé : pages étrangères refusées, pas de connexion du MJ sans mot de
    // passe pour qui vient du réseau.
    let shared: SocketAddr = ([127, 0, 0, 1], port).into();
    let lan_host = format!("192.168.1.20:{port}");
    let response = http(shared, &health(&lan_host, None)).await;
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    let response = http(shared, &health(&lan_host, Some("http://evil.example"))).await;
    assert!(response.starts_with("HTTP/1.1 403"), "{response}");
    let response = post(shared, &lan_host, "/api/auth/gm/local", "{}", "").await;
    assert!(response.starts_with("HTTP/1.1 403"), "{response}");

    let journal = send(addr, "GET", &host, "/api/history", "", &cookie).await;
    assert!(journal.contains("network_opened"), "{journal}");

    // Le partage se ferme avec le serveur et se rouvre au lancement suivant.
    server.stop().await;
    assert!(closed(shared).await);
    let server = jdr_server::start(config.clone()).await.unwrap();
    assert_eq!(server.network_status().await.mode, NetworkMode::Shared);
    let response = http(shared, &health(&lan_host, None)).await;
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");

    // Fermeture : retenue elle aussi.
    let addr = server.addr();
    let host = addr.to_string();
    let close = format!(r#"{{"enabled":false,"port":{port}}}"#);
    let response = send(addr, "PUT", &host, "/api/network", &close, &cookie).await;
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert_eq!(json_body(&response)["mode"], "local");
    assert!(closed(shared).await);
    let journal = send(addr, "GET", &host, "/api/history", "", &cookie).await;
    assert!(journal.contains("network_closed"), "{journal}");
    server.stop().await;

    let server = jdr_server::start(config).await.unwrap();
    assert_eq!(server.network_status().await.mode, NetworkMode::Local);
    server.stop().await;
}

#[tokio::test]
async fn sharing_problems_are_explained() {
    let dir = tempfile::tempdir().unwrap();
    let config = ServerConfig {
        bind: "127.0.0.1:0".parse().unwrap(),
        data_dir: dir.path().to_path_buf(),
        database_url: None,
        local_gm_login: true,
        share_ip: LOCAL,
        tls: jdr_server::Tls::None,
        redirect_http: None,
    };
    let server = jdr_server::start(config.clone()).await.unwrap();
    let addr = server.addr();
    let host = addr.to_string();
    let cookie = session_cookie(&post(addr, &host, "/api/auth/gm/local", "{}", "").await);
    let open = |port: u16| format!(r#"{{"enabled":true,"port":{port}}}"#);

    // Port réservé au système.
    let response = send(addr, "PUT", &host, "/api/network", &open(80), &cookie).await;
    assert!(response.starts_with("HTTP/1.1 422"), "{response}");
    assert!(response.contains("1024"), "{response}");

    // Port déjà pris par un autre programme : refus expliqué, rien n'est ouvert.
    let busy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let busy_port = busy.local_addr().unwrap().port();
    let response = send(
        addr,
        "PUT",
        &host,
        "/api/network",
        &open(busy_port),
        &cookie,
    )
    .await;
    assert!(response.starts_with("HTTP/1.1 422"), "{response}");
    assert!(response.contains("déjà utilisé"), "{response}");
    assert_eq!(server.network_status().await.mode, NetworkMode::Local);
    drop(busy);

    // Port pris pendant que le serveur était arrêté : il démarre quand même, et
    // dit pourquoi le partage n'a pas pu se rouvrir.
    let port = free_port();
    let response = send(addr, "PUT", &host, "/api/network", &open(port), &cookie).await;
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    server.stop().await;
    let busy = std::net::TcpListener::bind((LOCAL, port)).unwrap();
    let server = jdr_server::start(config).await.unwrap();
    let status = server.network_status().await;
    assert_eq!(status.mode, NetworkMode::Local);
    assert!(
        status
            .problem
            .as_deref()
            .is_some_and(|problem| problem.contains("déjà utilisé")),
        "{status:?}"
    );
    server.stop().await;
    drop(busy);
}

/// Une nouvelle version du programme trouve une base laissée par la
/// précédente : elle en range une copie parmi les sauvegardes, visible du MJ
/// et inscrite à l'historique, avant de la mettre à jour.
#[tokio::test]
async fn an_older_database_is_saved_before_being_upgraded() {
    let dir = tempfile::tempdir().unwrap();
    let older = jdr_db::testing::migration_count() - 1;
    jdr_db::testing::create_older_database(&dir.path().join("jdr-tool.db"), older)
        .await
        .unwrap();
    let config = || ServerConfig {
        bind: "127.0.0.1:0".parse().unwrap(),
        data_dir: dir.path().to_path_buf(),
        database_url: None,
        local_gm_login: true,
        share_ip: LOCAL,
        tls: jdr_server::Tls::None,
        redirect_http: None,
    };
    let server = jdr_server::start(config()).await.unwrap();
    let addr = server.addr();
    let login = post(addr, "127.0.0.1", "/api/auth/gm/local", "{}", "").await;
    let cookie = session_cookie(&login);
    let get = |path: &str| {
        format!(
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: {cookie}\r\n\
             Connection: close\r\n\r\n"
        )
    };

    let backups = http(addr, &get("/api/backups")).await;
    assert!(backups.starts_with("HTTP/1.1 200"), "{backups}");
    assert!(backups.contains(r#""kind":"before_upgrade""#), "{backups}");
    let history = http(addr, &get("/api/history")).await;
    assert!(history.contains("Avant mise à jour"), "{history}");
    server.stop().await;

    // Au démarrage suivant, la base est à jour : pas de nouvelle copie.
    let server = jdr_server::start(config()).await.unwrap();
    server.stop().await;
    let copies = std::fs::read_dir(dir.path().join("sauvegardes"))
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .ends_with("-avant-mise-a-jour.db")
        })
        .count();
    assert_eq!(copies, 1);
}
