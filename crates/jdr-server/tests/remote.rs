//! Connexion à distance et packs de ressources, de bout en bout : le vrai
//! routeur de JDR Tool servi à travers le tunnel pair à pair (relais local),
//! un joueur qui rejoint une campagne et reçoit ses packs.

mod common;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::http::{StatusCode, header};
use common::TestServer;
use http_body_util::{BodyExt as _, Full};
use hyper_util::rt::TokioIo;
use iroh::endpoint::presets;
use iroh::tls::CaTlsConfig;
use iroh::{Endpoint, RelayMode};
use jdr_net::Invitation;
use jdr_net::host::Host;
use jdr_net::tunnel::{Tunnel, TunnelOptions, loopback_ip};
use jdr_server::HostPolicy;
use jdr_shared::{
    CampaignPacks, PackManifest, PacksView, RemoteStatus, Route, SyncState, TunnelStatus, routes,
};
use serde_json::{Value, json};

/// Client HTTP minimal vers l'adresse locale du tunnel. Comme un navigateur,
/// il n'envoie un cookie qu'aux adresses sous son chemin (`Path=`).
struct Client {
    addr: SocketAddr,
    /// Nom → (valeur, chemin).
    cookies: HashMap<String, (String, String)>,
}

impl Client {
    async fn call(&mut self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Bytes) {
        let stream = tokio::net::TcpStream::connect(self.addr).await.unwrap();
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(connection);
        let mut request = hyper::Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, self.addr.to_string())
            .header(header::CONTENT_TYPE, "application/json");
        let jar: Vec<_> = self
            .cookies
            .iter()
            .filter(|(_, (_, path))| uri.starts_with(path.as_str()))
            .map(|(k, (v, _))| format!("{k}={v}"))
            .collect();
        if !jar.is_empty() {
            request = request.header(header::COOKIE, jar.join("; "));
        }
        let body = body
            .map(|b| serde_json::to_vec(&b).unwrap())
            .unwrap_or_default();
        let response = sender
            .send_request(request.body(Full::new(Bytes::from(body))).unwrap())
            .await
            .unwrap();
        for cookie in response.headers().get_all(header::SET_COOKIE) {
            let text = cookie.to_str().unwrap();
            let (name, value) = text.split(';').next().unwrap().split_once('=').unwrap();
            let path = text
                .split(';')
                .find_map(|part| part.trim().strip_prefix("Path="))
                .unwrap_or("/");
            self.cookies
                .insert(name.to_owned(), (value.to_owned(), path.to_owned()));
        }
        let status = response.status();
        (
            status,
            response.into_body().collect().await.unwrap().to_bytes(),
        )
    }
}

async fn endpoints() -> (
    Box<dyn std::any::Any + Send>,
    iroh::RelayUrl,
    Endpoint,
    Endpoint,
) {
    let (relay_map, relay_url, relay) = iroh::test_utils::run_relay_server().await.unwrap();
    let make = || {
        let relay_map = relay_map.clone();
        async move {
            let endpoint = Endpoint::builder(presets::Minimal)
                .relay_mode(RelayMode::Custom(relay_map))
                .ca_tls_config(CaTlsConfig::insecure_skip_verify())
                .transport_config(jdr_net::node::transport_config())
                .clear_ip_transports()
                .bind()
                .await
                .unwrap();
            endpoint.online().await;
            endpoint
        }
    };
    let host = make().await;
    let client = make().await;
    (Box::new(relay), relay_url, host, client)
}

#[tokio::test(flavor = "multi_thread")]
async fn joueur_a_distance_et_packs() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = gm.create_campaign("Les Brumes").await;
    gm.put(
        &routes::campaign(campaign.id),
        json!({ "name": "Les Brumes", "status": "active" }),
    )
    .await
    .expect(StatusCode::OK);
    gm.put(
        &routes::campaign_access(campaign.id),
        json!({ "join_policy": "open", "players_see_party": true }),
    )
    .await
    .expect(StatusCode::OK);

    // Le MJ dépose un pack dans son dossier et le relit.
    let pack_dir = server.dir.path().join("packs").join("Brumes");
    std::fs::create_dir_all(pack_dir.join("Sons")).unwrap();
    let music: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(pack_dir.join("Sons").join("Vent glacé.ogg"), &music).unwrap();
    std::fs::write(pack_dir.join("carte.png"), b"image").unwrap();
    let view: PacksView = gm
        .post(routes::PACKS_SCAN, json!({}))
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(view.packs.len(), 1);
    assert_eq!(view.packs[0].bytes, music.len() as u64 + 5);

    // Seuls les packs de la bibliothèque peuvent être demandés.
    gm.put(
        &routes::campaign_packs(campaign.id),
        json!({ "packs": ["Inconnu"] }),
    )
    .await
    .expect(StatusCode::UNPROCESSABLE_ENTITY);
    let packs: CampaignPacks = gm
        .put(
            &routes::campaign_packs(campaign.id),
            json!({ "packs": ["Brumes", "Brumes"] }),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(packs.packs, ["Brumes"]);

    // Hébergement : le routeur complet du serveur, servi par le tunnel.
    let (_relay, relay_url, host_endpoint, client_endpoint) = endpoints().await;
    let host = Host::start(
        host_endpoint.clone(),
        jdr_server::router(server.state.clone(), HostPolicy::Any),
    );
    let cache = tempfile::tempdir().unwrap();
    let tunnel = Tunnel::open(
        client_endpoint,
        &Invitation {
            node: host_endpoint.id(),
            relay: Some(relay_url),
        },
        TunnelOptions {
            bind_ip: loopback_ip(5),
            cache_dir: cache.path().to_path_buf(),
            home: None,
        },
    )
    .await
    .unwrap();
    let mut bruno = Client {
        addr: tunnel.addr(),
        cookies: HashMap::new(),
    };

    // À travers le tunnel, personne n'est « sur la machine du MJ » : pas de
    // connexion MJ sans mot de passe, même si la requête arrive par 127.x.
    let (code, me) = bruno.call("GET", routes::AUTH_ME, None).await;
    assert_eq!(code, StatusCode::OK);
    let me: Value = serde_json::from_slice(&me).unwrap();
    assert_eq!(me["local_gm_login"], json!(false));
    let (code, _) = bruno
        .call("POST", routes::AUTH_GM_LOCAL, Some(json!({})))
        .await;
    assert_eq!(code, StatusCode::FORBIDDEN);
    // L'interface web est servie elle aussi : la page d'entrée, ou la page
    // « Interface non construite » quand les tests passent avant
    // `trunk build` (cas de l'intégration continue).
    let (code, page) = bruno.call("GET", "/", None).await;
    let page = String::from_utf8_lossy(&page);
    assert!(
        code == StatusCode::OK
            || (code == StatusCode::SERVICE_UNAVAILABLE
                && page.contains("Interface non construite")),
        "{code} : {page}"
    );
    assert!(page.contains("<html"));

    // Le joueur crée son identité et rejoint la campagne, comme sur place.
    let (code, _) = bruno
        .call(
            "POST",
            routes::AUTH_PLAYER,
            Some(json!({ "display_name": "Bruno" })),
        )
        .await;
    assert_eq!(code, StatusCode::CREATED);
    assert!(bruno.cookies.contains_key("jdr_joueur"));
    let (code, _) = bruno
        .call(
            "POST",
            routes::JOIN,
            Some(json!({ "code": campaign.access_code.to_string() })),
        )
        .await;
    assert_eq!(code, StatusCode::OK);

    // Le canal temps réel traverse le tunnel lui aussi : le joueur à distance
    // apprend aussitôt ce que le MJ publie.
    {
        use futures_util::StreamExt;
        use tokio_tungstenite::tungstenite::Message;
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;

        let cookie = bruno
            .cookies
            .iter()
            .map(|(name, (value, _))| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join("; ");
        let mut request = format!(
            "ws://{}/api/player/campaigns/{}/live",
            tunnel.addr(),
            campaign.id
        )
        .into_client_request()
        .unwrap();
        request
            .headers_mut()
            .insert(header::COOKIE, cookie.parse().unwrap());
        let (mut live, _) = tokio_tungstenite::connect_async(request)
            .await
            .expect("canal temps réel refusé à travers le tunnel");
        let mut next = async || loop {
            let message = tokio::time::timeout(Duration::from_secs(10), live.next())
                .await
                .expect("aucun message en 10 s");
            if let Some(Ok(Message::Text(text))) = message {
                return serde_json::from_str::<Value>(&text).unwrap();
            }
        };
        assert_eq!(next().await["type"], "hello");
        gm.post(
            &format!("/api/campaigns/{}/journal", campaign.id),
            json!({ "category": "note", "title": "Brume sur le col" }),
        )
        .await
        .expect(StatusCode::CREATED);
        let changed = loop {
            let message = next().await;
            if message["topics"] != json!(["presence"]) {
                break message;
            }
        };
        assert_eq!(changed["type"], "changed", "{changed}");
        assert_eq!(changed["topics"], json!(["journal"]));
        let _ = live.close(None).await;
    }

    let (code, manifests) = bruno
        .call("GET", &routes::player_campaign_packs(campaign.id), None)
        .await;
    assert_eq!(code, StatusCode::OK);
    let manifests: Vec<PackManifest> = serde_json::from_slice(&manifests).unwrap();
    assert_eq!(manifests[0].files.len(), 2);

    // Le MJ voit le joueur connecté, par le relais.
    let peers = host.peers();
    assert_eq!(peers.len(), 1);
    assert_eq!(peers[0].route, Route::Relay);

    // Téléchargement automatique des packs.
    let (code, _) = bruno
        .call(
            "POST",
            routes::TUNNEL_SYNC,
            Some(json!({ "campaign": campaign.id })),
        )
        .await;
    assert_eq!(code, StatusCode::OK);
    let deadline = Instant::now() + Duration::from_secs(60);
    let status = loop {
        let (_, body) = bruno.call("GET", routes::TUNNEL_STATUS, None).await;
        let status: TunnelStatus = serde_json::from_slice(&body).unwrap();
        if status.sync.state != SyncState::Running {
            break status;
        }
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(
        status.sync.state,
        SyncState::Done,
        "{:?}",
        status.sync.error
    );
    assert_eq!(status.sync.files_done, 2);
    let received = cache
        .path()
        .join(host_endpoint.id().to_string())
        .join("Brumes")
        .join("Sons")
        .join("Vent glacé.ogg");
    assert_eq!(std::fs::read(received).unwrap(), music);

    tunnel.close().await;
    host.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn acces_aux_fichiers_de_packs() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = gm.create_campaign("Les Brumes").await;
    gm.put(
        &routes::campaign(campaign.id),
        json!({ "name": "Les Brumes", "status": "active" }),
    )
    .await
    .expect(StatusCode::OK);
    gm.put(
        &routes::campaign_access(campaign.id),
        json!({ "join_policy": "open", "players_see_party": true }),
    )
    .await
    .expect(StatusCode::OK);
    let pack_dir = server.dir.path().join("packs").join("Brumes");
    std::fs::create_dir_all(&pack_dir).unwrap();
    std::fs::write(pack_dir.join("lettre.txt"), b"0123456789").unwrap();
    std::fs::create_dir_all(server.dir.path().join("packs").join("Secret")).unwrap();
    std::fs::write(
        server
            .dir
            .path()
            .join("packs")
            .join("Secret")
            .join("plan.txt"),
        b"plan",
    )
    .unwrap();
    gm.put(
        &routes::campaign_packs(campaign.id),
        json!({ "packs": ["Brumes"] }),
    )
    .await
    .expect(StatusCode::OK);
    let url = routes::pack_file("Brumes", "lettre.txt");

    // Sans identité : refusé.
    server
        .lan_browser()
        .get(&url)
        .await
        .expect(StatusCode::UNAUTHORIZED);
    // Un joueur qui n'est pas dans la campagne : rien à voir.
    let stranger = server.player("Inconnu").await;
    stranger.get(&url).await.expect(StatusCode::NOT_FOUND);
    // Un joueur accepté : oui, avec reprise par plage.
    let alice = server.player("Alice").await;
    alice
        .post(
            routes::JOIN,
            json!({ "code": campaign.access_code.to_string() }),
        )
        .await
        .expect(StatusCode::OK);
    assert_eq!(
        alice.get(&url).await.expect(StatusCode::OK).text(),
        "0123456789"
    );
    let partial = alice
        .request_raw(
            axum::http::Method::GET,
            &url,
            None,
            Vec::new(),
            &[("range", "bytes=6-")],
        )
        .await;
    partial.expect(StatusCode::PARTIAL_CONTENT);
    assert_eq!(partial.text(), "6789");
    // Mais pas un pack que sa campagne ne demande pas, ni un chemin hors liste.
    alice
        .get(&routes::pack_file("Secret", "plan.txt"))
        .await
        .expect(StatusCode::NOT_FOUND);
    alice
        .get("/api/packs/Brumes/files/..%2F..%2Fjdr-tool.db")
        .await
        .expect(StatusCode::NOT_FOUND);
    // Le MJ voit tout.
    gm.get(&routes::pack_file("Secret", "plan.txt"))
        .await
        .expect(StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn reglages_de_la_connexion_a_distance() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let status: RemoteStatus = gm.get(routes::REMOTE).await.expect(StatusCode::OK).json();
    assert!(!status.settings.hosting);
    assert!(!status.online);

    // Relais personnalisé sans adresse, ou adresse invalide : refusés.
    gm.put(
        routes::REMOTE,
        json!({ "hosting": false, "relays": "custom", "custom_relays": [] }),
    )
    .await
    .expect(StatusCode::UNPROCESSABLE_ENTITY);
    gm.put(
        routes::REMOTE,
        json!({ "hosting": false, "relays": "custom", "custom_relays": ["ftp://relais"] }),
    )
    .await
    .expect(StatusCode::UNPROCESSABLE_ENTITY);

    // Un code d'invitation illisible est refusé sur le champ.
    gm.post(routes::REMOTE_JOINED, json!({ "invitation": "bonjour" }))
        .await
        .expect(StatusCode::UNPROCESSABLE_ENTITY);
    // Rejoindre ne se fait que depuis la machine elle-même.
    let remote_gm = server.lan_browser();
    remote_gm.set_cookie("jdr_mj", &gm.cookie("jdr_mj").unwrap());
    remote_gm
        .post(routes::REMOTE_JOINED, json!({ "invitation": "bonjour" }))
        .await
        .expect(StatusCode::FORBIDDEN);
    // Les joueurs n'ont pas accès à ces réglages.
    let alice = server.player("Alice").await;
    alice
        .get(routes::REMOTE)
        .await
        .expect(StatusCode::UNAUTHORIZED);
}
