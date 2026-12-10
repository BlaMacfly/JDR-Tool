//! Tunnel de bout en bout : un relais local, un serveur de « MJ » et un
//! « joueur », sur cette machine.
//!
//! - relais seul (adresses IP retirées) : la connexion directe est impossible,
//!   tout passe par le relais ;
//! - connexion directe permise : la connexion commence par le relais puis
//!   bascule sur le chemin direct.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{ConnectInfo, Path as UrlPath, Request};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use http_body_util::{BodyExt as _, Full};
use hyper_util::rt::TokioIo;
use iroh::endpoint::presets;
use iroh::tls::CaTlsConfig;
use iroh::{Endpoint, RelayMode, RelayUrl};
use jdr_net::Invitation;
use jdr_net::host::Host;
use jdr_net::tunnel::{Tunnel, TunnelOptions, loopback_ip};
use jdr_shared::{PackFile, PackManifest, Route, SyncState, TunnelStatus};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tower::ServiceExt as _;
use tower_http::services::ServeFile;

const COOKIE: &str = "jdr_joueur=jeton-de-test";

struct Setup {
    _relay: iroh_relay_guard::Guard,
    relay_url: RelayUrl,
    host_endpoint: Endpoint,
    client_endpoint: Endpoint,
}

mod iroh_relay_guard {
    /// Garde le relais de test en vie.
    pub struct Guard(#[allow(dead_code)] pub Box<dyn std::any::Any + Send>);
}

async fn setup(relay_only: bool) -> Setup {
    let (relay_map, relay_url, relay) = iroh::test_utils::run_relay_server().await.unwrap();
    let endpoint = |relay_only: bool| {
        let relay_map = relay_map.clone();
        async move {
            let mut builder = Endpoint::builder(presets::Minimal)
                .relay_mode(RelayMode::Custom(relay_map))
                .ca_tls_config(CaTlsConfig::insecure_skip_verify())
                .transport_config(jdr_net::node::transport_config());
            // Relais seul : aucun transport IP, la connexion directe est
            // impossible. Sinon, la seule adresse est 127.0.0.1.
            builder = if relay_only {
                builder.clear_ip_transports()
            } else {
                builder.bind_addr((Ipv4Addr::LOCALHOST, 0)).unwrap()
            };
            let endpoint = builder.bind().await.unwrap();
            endpoint.online().await;
            endpoint
        }
    };
    Setup {
        _relay: iroh_relay_guard::Guard(Box::new(relay)),
        relay_url,
        host_endpoint: endpoint(relay_only).await,
        client_endpoint: endpoint(relay_only).await,
    }
}

/// Serveur de test : identité de l'appelant, manifestes, fichiers, écho,
/// et une « montée de protocole » (comme WebSocket) qui renvoie ce qu'elle reçoit.
fn router(packs: PathBuf, manifests: Vec<PackManifest>) -> Router {
    let authorized = |headers: &HeaderMap| {
        headers
            .get(header::COOKIE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.contains(COOKIE))
    };
    Router::new()
        .route(
            "/api/whoami",
            get(|ConnectInfo(addr): ConnectInfo<SocketAddr>| async move { addr.ip().to_string() }),
        )
        .route(
            "/api/player/campaigns/{id}/packs",
            get(move |headers: HeaderMap| {
                let manifests = manifests.clone();
                async move {
                    if !authorized(&headers) {
                        return StatusCode::UNAUTHORIZED.into_response();
                    }
                    axum::Json(manifests).into_response()
                }
            }),
        )
        .route(
            "/api/packs/{pack}/files/{*path}",
            get(
                move |UrlPath((pack, path)): UrlPath<(String, String)>, request: Request| {
                    let packs = packs.clone();
                    async move {
                        if !authorized(request.headers()) {
                            return StatusCode::UNAUTHORIZED.into_response();
                        }
                        let file = packs.join(pack).join(path);
                        ServeFile::new(file)
                            .oneshot(request)
                            .await
                            .unwrap()
                            .map(Body::new)
                    }
                },
            ),
        )
        .route(
            "/api/echo",
            post(|body: Bytes| async move { body })
                .layer(axum::extract::DefaultBodyLimit::disable()),
        )
        .route("/api/upgrade", get(upgrade_echo))
}

async fn upgrade_echo(mut request: Request) -> Response {
    let upgrade = hyper::upgrade::on(&mut request);
    tokio::spawn(async move {
        let mut io = TokioIo::new(upgrade.await.unwrap());
        let mut buffer = [0; 64];
        let n = io.read(&mut buffer).await.unwrap();
        io.write_all(&buffer[..n]).await.unwrap();
        io.flush().await.unwrap();
    });
    Response::builder()
        .status(StatusCode::SWITCHING_PROTOCOLS)
        .header(header::CONNECTION, "upgrade")
        .header(header::UPGRADE, "echo")
        .body(Body::empty())
        .unwrap()
}

/// Requête HTTP vers l'adresse locale du tunnel.
async fn call(
    addr: SocketAddr,
    method: &str,
    path: &str,
    host: Option<&str>,
    cookie: bool,
    body: Vec<u8>,
) -> (StatusCode, Bytes) {
    let stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    tokio::spawn(connection);
    let mut request = hyper::Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, host.map_or(addr.to_string(), str::to_owned))
        .header(header::CONTENT_TYPE, "application/json");
    if cookie {
        request = request.header(header::COOKIE, COOKIE);
    }
    let response = sender
        .send_request(request.body(Full::new(Bytes::from(body))).unwrap())
        .await
        .unwrap();
    let status = response.status();
    (
        status,
        response.into_body().collect().await.unwrap().to_bytes(),
    )
}

async fn status(addr: SocketAddr) -> TunnelStatus {
    let (code, body) = call(addr, "GET", "/api/tunnel/status", None, false, vec![]).await;
    assert_eq!(code, StatusCode::OK);
    serde_json::from_slice(&body).unwrap()
}

/// Lance le téléchargement des packs et attend la fin.
async fn sync(addr: SocketAddr) -> TunnelStatus {
    let request = serde_json::json!({ "campaign": "00000000-0000-0000-0000-000000000001" });
    let (code, _) = call(
        addr,
        "POST",
        "/api/tunnel/sync",
        None,
        true,
        serde_json::to_vec(&request).unwrap(),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let current = status(addr).await;
        if current.sync.state != SyncState::Running {
            return current;
        }
        assert!(Instant::now() < deadline, "téléchargement trop long");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Contenu pseudo-aléatoire reproductible.
fn content(size: usize, seed: u8) -> Vec<u8> {
    let mut state = u64::from(seed) | 1;
    (0..size)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect()
}

/// Écrit un pack et renvoie son manifeste.
fn write_pack(root: &Path, name: &str, files: &[(&str, Vec<u8>)]) -> PackManifest {
    let mut manifest = PackManifest {
        name: name.into(),
        files: vec![],
    };
    for (path, bytes) in files {
        let file = root.join(name).join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, bytes).unwrap();
        manifest.files.push(PackFile {
            path: (*path).into(),
            size: bytes.len() as u64,
            hash: blake3::hash(bytes).to_hex().to_string(),
        });
    }
    manifest
}

fn cached(cache: &Path, setup: &Setup, pack: &str, path: &str) -> PathBuf {
    cache
        .join(setup.host_endpoint.id().to_string())
        .join(pack)
        .join(path)
}

async fn open(setup: &Setup, cache: &Path, n: u32) -> Tunnel {
    let invitation = Invitation {
        node: setup.host_endpoint.id(),
        relay: Some(setup.relay_url.clone()),
    };
    // Le code d'invitation fait l'aller-retour en texte, comme entre deux personnes.
    let invitation: Invitation = invitation.to_string().parse().unwrap();
    Tunnel::open(
        setup.client_endpoint.clone(),
        &invitation,
        TunnelOptions {
            bind_ip: loopback_ip(n),
            cache_dir: cache.to_path_buf(),
            home: Some("http://127.0.0.1:17878".into()),
        },
    )
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn relais_seul_telechargement_et_reprise() {
    let setup = setup(true).await;
    let server_dir = tempfile::tempdir().unwrap();
    let cache_dir = tempfile::tempdir().unwrap();
    let big = content(24 * 1024 * 1024 + 123, 7);
    let manifests = vec![
        write_pack(
            server_dir.path(),
            "Forêt d'été",
            &[
                ("Musiques/Thème du bois.ogg", big.clone()),
                ("Images/clairière.png", content(70_000, 3)),
            ],
        ),
        write_pack(server_dir.path(), "Vide", &[("vide.txt", vec![])]),
    ];
    let host = Host::start(
        setup.host_endpoint.clone(),
        router(server_dir.path().to_path_buf(), manifests),
    );
    let tunnel = open(&setup, cache_dir.path(), 1).await;
    assert_eq!(tunnel.addr().ip(), loopback_ip(1));

    // Le MJ voit une adresse virtuelle, jamais une adresse locale.
    let (code, ip) = call(tunnel.addr(), "GET", "/api/whoami", None, false, vec![]).await;
    assert_eq!(code, StatusCode::OK);
    let ip = String::from_utf8(ip.to_vec()).unwrap();
    assert!(ip.starts_with("fd4a:4452:"), "{ip}");
    assert_eq!(
        ip.parse::<std::net::IpAddr>().unwrap(),
        jdr_net::host::virtual_addr(&setup.client_endpoint.id()).ip()
    );

    // Relais seul : le chemin choisi est le relais, des deux côtés.
    assert_eq!(
        status(tunnel.addr()).await.link.unwrap().route,
        Route::Relay
    );
    let peers = host.peers();
    assert_eq!(peers.len(), 1);
    assert_eq!(peers[0].route, Route::Relay);

    // Montée de protocole (WebSocket) à travers le tunnel.
    let stream = tokio::net::TcpStream::connect(tunnel.addr()).await.unwrap();
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    tokio::spawn(connection.with_upgrades());
    let request = hyper::Request::get("/api/upgrade")
        .header(header::HOST, tunnel.addr().to_string())
        .header(header::CONNECTION, "upgrade")
        .header(header::UPGRADE, "echo")
        .body(Full::new(Bytes::new()))
        .unwrap();
    let response = sender.send_request(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::SWITCHING_PROTOCOLS);
    let mut io = TokioIo::new(hyper::upgrade::on(response).await.unwrap());
    io.write_all(b"bonjour").await.unwrap();
    let mut echo = [0; 7];
    io.read_exact(&mut echo).await.unwrap();
    assert_eq!(&echo, b"bonjour");

    // Sans le cookie du joueur, le MJ refuse le manifeste.
    let (code, _) = call(
        tunnel.addr(),
        "GET",
        "/api/player/campaigns/x/packs",
        None,
        false,
        vec![],
    )
    .await;
    assert_eq!(code, StatusCode::UNAUTHORIZED);

    // Premier téléchargement : tout passe par le réseau.
    let total = big.len() as u64 + 70_000;
    let first = sync(tunnel.addr()).await;
    assert_eq!(first.sync.state, SyncState::Done, "{:?}", first.sync.error);
    assert_eq!(first.sync.files_total, 3);
    assert_eq!(first.sync.files_done, 3);
    assert_eq!(first.sync.bytes_total, total);
    assert_eq!(first.sync.bytes_done, total);
    assert_eq!(first.sync.bytes_transferred, total);
    let big_file = cached(
        cache_dir.path(),
        &setup,
        "Forêt d'été",
        "Musiques/Thème du bois.ogg",
    );
    assert_eq!(std::fs::read(&big_file).unwrap(), big);
    assert!(cached(cache_dir.path(), &setup, "Vide", "vide.txt").is_file());

    // Le fichier est ensuite servi par le tunnel lui-même, plages comprises.
    let url = jdr_shared::routes::pack_file("Forêt d'été", "Images/clairière.png");
    let (code, body) = call(tunnel.addr(), "GET", &url, None, false, vec![]).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(body.as_ref(), content(70_000, 3).as_slice());

    // Deuxième passage : rien à retransférer.
    let second = sync(tunnel.addr()).await;
    assert_eq!(second.sync.state, SyncState::Done);
    assert_eq!(second.sync.bytes_transferred, 0);

    // Coupure simulée : il ne reste que 10 Mio reçus dans `.part`.
    let part = big_file.with_file_name("Thème du bois.ogg.part");
    std::fs::rename(&big_file, &part).unwrap();
    let file = std::fs::OpenOptions::new().write(true).open(&part).unwrap();
    file.set_len(10 * 1024 * 1024).unwrap();
    drop(file);
    // Et une image abîmée sur le disque (même taille, autre contenu).
    let image = cached(
        cache_dir.path(),
        &setup,
        "Forêt d'été",
        "Images/clairière.png",
    );
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(&image, content(70_000, 99)).unwrap();

    let resumed = sync(tunnel.addr()).await;
    assert_eq!(
        resumed.sync.state,
        SyncState::Done,
        "{:?}",
        resumed.sync.error
    );
    assert_eq!(
        resumed.sync.bytes_transferred,
        big.len() as u64 - 10 * 1024 * 1024 + 70_000,
        "seule la fin du gros fichier et l'image sont retransférées"
    );
    assert_eq!(std::fs::read(&big_file).unwrap(), big);
    assert_eq!(std::fs::read(&image).unwrap(), content(70_000, 3));
    assert!(!part.exists());

    // Un `.part` corrompu (début altéré) est détecté par l'empreinte et
    // retéléchargé entièrement.
    std::fs::rename(&big_file, &part).unwrap();
    let mut bytes = std::fs::read(&part).unwrap();
    bytes.truncate(5 * 1024 * 1024);
    bytes[1000] ^= 0xFF;
    std::fs::write(&part, bytes).unwrap();
    let repaired = sync(tunnel.addr()).await;
    assert_eq!(
        repaired.sync.state,
        SyncState::Done,
        "{:?}",
        repaired.sync.error
    );
    assert_eq!(std::fs::read(&big_file).unwrap(), big);

    // Tout est bien passé par le relais, jusqu'au bout.
    assert_eq!(
        status(tunnel.addr()).await.link.unwrap().route,
        Route::Relay
    );

    tunnel.close().await;
    host.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn connexion_directe_et_reconnexion() {
    let setup = setup(false).await;
    let server_dir = tempfile::tempdir().unwrap();
    let cache_dir = tempfile::tempdir().unwrap();
    let router = router(server_dir.path().to_path_buf(), vec![]);
    let host = Host::start(setup.host_endpoint.clone(), router.clone());
    let tunnel = open(&setup, cache_dir.path(), 2).await;

    // La connexion bascule du relais vers le chemin direct.
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let (code, _) = call(tunnel.addr(), "GET", "/api/whoami", None, false, vec![]).await;
        assert_eq!(code, StatusCode::OK);
        if status(tunnel.addr()).await.link.unwrap().route == Route::Direct {
            break;
        }
        assert!(Instant::now() < deadline, "pas de chemin direct");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    // Un gros envoi (dans les deux sens) arrive intact.
    let payload = content(16 * 1024 * 1024, 5);
    let (code, echo) = call(
        tunnel.addr(),
        "POST",
        "/api/echo",
        None,
        false,
        payload.clone(),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert!(echo.as_ref() == payload.as_slice());

    // Le MJ ferme puis rouvre : le tunnel se reconnecte de lui-même.
    host.stop().await;
    let host = Host::start(setup.host_endpoint.clone(), router);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let (code, _) = call(tunnel.addr(), "GET", "/api/whoami", None, false, vec![]).await;
        if code == StatusCode::OK {
            break;
        }
        assert_eq!(code, StatusCode::BAD_GATEWAY);
        assert!(Instant::now() < deadline, "pas de reconnexion");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    tunnel.close().await;
    host.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn chemins_et_hotes_refuses() {
    let setup = setup(true).await;
    let server_dir = tempfile::tempdir().unwrap();
    let cache_dir = tempfile::tempdir().unwrap();
    let evil = vec![PackManifest {
        name: "Piège".into(),
        files: vec![PackFile {
            path: "../../evade.txt".into(),
            size: 4,
            hash: blake3::hash(b"evil").to_hex().to_string(),
        }],
    }];
    let host = Host::start(
        setup.host_endpoint.clone(),
        router(server_dir.path().to_path_buf(), evil),
    );
    let tunnel = open(&setup, cache_dir.path(), 3).await;

    // Un serveur malveillant ne peut pas faire écrire hors du dossier des packs.
    let outcome = sync(tunnel.addr()).await;
    assert_eq!(outcome.sync.state, SyncState::Failed);
    assert!(outcome.sync.error.unwrap().contains("refusé"));
    assert!(!cache_dir.path().join("evade.txt").exists());
    assert!(
        std::fs::read_dir(cache_dir.path())
            .unwrap()
            .next()
            .is_none()
    );

    // Une page qui ferait pointer son propre nom sur le tunnel est refusée.
    let (code, _) = call(
        tunnel.addr(),
        "GET",
        "/api/whoami",
        Some("attaquant.example:80"),
        false,
        vec![],
    )
    .await;
    assert_eq!(code, StatusCode::FORBIDDEN);

    tunnel.close().await;
    host.stop().await;
}

/// Mesure de débit sur un gros pack (non lancée par défaut) :
/// `JDR_NET_BENCH_MB=2048 cargo test -p jdr-net --release -- --ignored --nocapture`.
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn debit_gros_pack() {
    let megabytes: usize = std::env::var("JDR_NET_BENCH_MB")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(512);
    for relay_only in [false, true] {
        let setup = setup(relay_only).await;
        let server_dir = tempfile::tempdir().unwrap();
        let cache_dir = tempfile::tempdir().unwrap();
        // Quatre fichiers, pour que les flux parallèles servent.
        let files: Vec<(String, Vec<u8>)> = (0..4)
            .map(|i| {
                (
                    format!("morceau-{i}.bin"),
                    content(megabytes * 1024 * 1024 / 4, i as u8 + 1),
                )
            })
            .collect();
        let refs: Vec<(&str, Vec<u8>)> =
            files.iter().map(|(n, b)| (n.as_str(), b.clone())).collect();
        let manifest = write_pack(server_dir.path(), "Gros", &refs);
        drop(refs);
        drop(files);
        let host = Host::start(
            setup.host_endpoint.clone(),
            router(server_dir.path().to_path_buf(), vec![manifest]),
        );
        let tunnel = open(&setup, cache_dir.path(), 9).await;
        let started = Instant::now();
        let done = sync(tunnel.addr()).await;
        let seconds = started.elapsed().as_secs_f64();
        assert_eq!(done.sync.state, SyncState::Done, "{:?}", done.sync.error);
        println!(
            "{} : {} Mio en {seconds:.1} s, {:.0} Mio/s (chemin {:?})",
            if relay_only {
                "relais seul"
            } else {
                "direct permis"
            },
            megabytes,
            megabytes as f64 / seconds,
            done.link.map(|l| l.route)
        );
        tunnel.close().await;
        host.stop().await;
    }
}
