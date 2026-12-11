//! Outils communs aux tests de l'API : un serveur de test (vrai routeur, vraie
//! base SQLite dans un dossier temporaire) et des « navigateurs » qui gardent
//! leurs cookies et se présentent depuis une adresse donnée.

#![allow(dead_code)]

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::connect_info::MockConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use jdr_core::{Campaign, User};
use jdr_db::Database;
use jdr_server::backups::Backups;
use jdr_server::network::{Network, SETTINGS_FILE};
use jdr_server::packs::Packs;
use jdr_server::remote::Remote;
use jdr_server::{AppState, HostPolicy};
use jdr_shared::Me;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tower::ServiceExt;

/// Adresse d'un navigateur ouvert sur la machine du serveur.
pub const LOCAL_PEER: &str = "127.0.0.1:50000";
/// Adresse d'un autre appareil du réseau local.
pub const LAN_PEER: &str = "192.168.1.20:50000";
/// Nom sous lequel les appareils du réseau joignent le serveur.
pub const LAN_HOST: &str = "192.168.1.10:7878";

pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn json<T: DeserializeOwned>(&self) -> T {
        serde_json::from_slice(&self.body).unwrap_or_else(|error| {
            panic!(
                "réponse JSON inattendue ({error}, statut {}) : {}",
                self.status,
                self.text()
            )
        })
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// Vérifie le statut, en montrant le corps en cas d'écart.
    #[track_caller]
    pub fn expect(&self, status: StatusCode) -> &Self {
        assert_eq!(self.status, status, "corps : {}", self.text());
        self
    }
}

/// Dossier temporaire d'un serveur de test : la base, les sauvegardes.
///
/// Il n'est effacé qu'une fois la base fermée. Effacé trop tôt, il resterait
/// sous Windows (un fichier ouvert ne s'efface pas) et casserait la base sous
/// Linux (le pool ouvre ses connexions à la demande, sur un fichier disparu).
///
/// Une connexion libérée retourne au pool par une tâche tokio : la base ne se
/// ferme que si ces tâches peuvent s'exécuter pendant qu'on attend ici, d'où
/// `#[tokio::test(flavor = "multi_thread")]` pour tout test qui s'en sert.
pub struct Scratch {
    path: PathBuf,
}

impl Scratch {
    fn new() -> Self {
        assert_eq!(
            tokio::runtime::Handle::current().runtime_flavor(),
            tokio::runtime::RuntimeFlavor::MultiThread,
            "un test qui utilise TestServer s'écrit \
             #[tokio::test(flavor = \"multi_thread\")] : voir Scratch"
        );
        Self {
            path: tempfile::tempdir().unwrap().keep(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Les connexions de la base se ferment chacune sur son propre fil,
        // juste après la disparition du pool : on leur en laisse le temps.
        for _ in 0..100 {
            match std::fs::remove_dir_all(&self.path) {
                Ok(()) => return,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
        eprintln!("dossier de test laissé : {}", self.path.display());
    }
}

/// Serveur de test. Ses navigateurs partagent la même base.
#[derive(Clone)]
pub struct TestServer {
    // Champs effacés dans l'ordre : la base avant son dossier.
    pub state: AppState,
    /// Dossier de la base et des sauvegardes, effacé quand plus aucun serveur
    /// ni navigateur ne s'en sert.
    pub dir: Arc<Scratch>,
}

impl TestServer {
    pub async fn new() -> Self {
        Self::with_local_login(true).await
    }

    pub async fn with_local_login(enabled: bool) -> Self {
        // Une vraie base sur disque, comme en service : les sauvegardes en
        // dépendent. Ou, si la variable `JDR_TEST_POSTGRES_URL` est définie, un
        // schéma neuf dans cette base PostgreSQL.
        let dir = Scratch::new();
        let db = if std::env::var(jdr_db::TEST_POSTGRES_URL).is_ok() {
            Database::in_memory().await.unwrap()
        } else {
            Database::open(&dir.path().join("jdr-tool.db"))
                .await
                .unwrap()
        };
        db.ensure_gm_account().await.unwrap();
        let backups = Backups::new(dir.path().join("sauvegardes"));
        let network = Network::new(
            dir.path().join(SETTINGS_FILE),
            "127.0.0.1:0".parse().unwrap(),
            "127.0.0.1".parse().unwrap(),
        );
        Self {
            state: AppState::new(
                db,
                enabled,
                backups,
                network,
                Remote::new(dir.path().to_path_buf(), "http://127.0.0.1:17878".into()),
                Packs::new(dir.path().join(jdr_server::packs::PACKS_DIR)),
            ),
            dir: Arc::new(dir),
        }
    }

    /// Navigateur ouvert sur la machine du serveur, en écoute locale.
    pub fn local_browser(&self) -> Browser {
        Browser::new(
            jdr_server::local_router(self.state.clone()),
            &self.dir,
            LOCAL_PEER,
            "127.0.0.1:7878",
        )
    }

    /// Navigateur d'un autre appareil, le serveur étant ouvert au réseau.
    pub fn lan_browser(&self) -> Browser {
        self.lan_browser_at(LAN_PEER)
    }

    pub fn lan_browser_at(&self, peer: &str) -> Browser {
        Browser::new(
            jdr_server::router(self.state.clone(), HostPolicy::Any),
            &self.dir,
            peer,
            LAN_HOST,
        )
    }

    /// Navigateur du MJ, connecté depuis la machine du serveur.
    pub async fn gm(&self) -> Browser {
        let browser = self.local_browser();
        browser.login_gm_locally().await;
        browser
    }

    /// Navigateur d'un joueur, avec son identité, depuis un autre appareil.
    pub async fn player(&self, name: &str) -> Browser {
        let browser = self.lan_browser();
        browser.create_player(name).await;
        browser
    }
}

/// Un navigateur : le routeur vu depuis une adresse, et ses cookies.
#[derive(Clone)]
pub struct Browser {
    // Champs effacés dans l'ordre : le routeur, et la base avec lui, avant le
    // dossier.
    app: Router,
    host: String,
    cookies: Arc<Mutex<HashMap<String, String>>>,
    /// Le serveur peut disparaître avant ses navigateurs
    /// (`TestServer::new().await.gm().await`) : son dossier reste.
    dir: Arc<Scratch>,
}

impl Browser {
    fn new(app: Router, dir: &Arc<Scratch>, peer: &str, host: &str) -> Self {
        let peer: SocketAddr = peer.parse().unwrap();
        Self {
            app: app.layer(MockConnectInfo(peer)),
            host: host.to_owned(),
            cookies: Arc::default(),
            dir: Arc::clone(dir),
        }
    }

    /// Même navigateur (mêmes cookies), joignant le serveur sous un autre nom.
    pub fn with_host(&self, host: &str) -> Self {
        Self {
            host: host.to_owned(),
            ..self.clone()
        }
    }

    pub fn cookie(&self, name: &str) -> Option<String> {
        self.cookies.lock().unwrap().get(name).cloned()
    }

    pub fn set_cookie(&self, name: &str, value: &str) {
        self.cookies
            .lock()
            .unwrap()
            .insert(name.to_owned(), value.to_owned());
    }

    /// En-tête `Cookie` que ce navigateur enverrait.
    pub fn cookie_header(&self) -> String {
        let cookies = self.cookies.lock().unwrap();
        cookies
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join("; ")
    }

    pub fn clear_cookies(&self) {
        self.cookies.lock().unwrap().clear();
    }

    /// Envoie une requête ; `body` est envoyé en JSON.
    pub async fn request(
        &self,
        method: Method,
        uri: &str,
        body: Option<Value>,
        extra_headers: &[(&str, &str)],
    ) -> Reply {
        let (content_type, body) = match body {
            Some(json) => (Some("application/json"), json.to_string().into_bytes()),
            None => (None, Vec::new()),
        };
        self.request_raw(method, uri, content_type, body, extra_headers)
            .await
    }

    /// Envoie un fichier tel quel (une image), avec son type.
    pub async fn upload(&self, uri: &str, content_type: &str, data: Vec<u8>) -> Reply {
        self.request_raw(Method::PUT, uri, Some(content_type), data, &[])
            .await
    }

    /// Envoie une requête avec les cookies du navigateur et un corps brut.
    pub async fn request_raw(
        &self,
        method: Method,
        uri: &str,
        content_type: Option<&str>,
        body: Vec<u8>,
        extra_headers: &[(&str, &str)],
    ) -> Reply {
        let mut request = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, &self.host);
        let cookie_header = self.cookie_header();
        if !cookie_header.is_empty() {
            request = request.header(header::COOKIE, cookie_header);
        }
        for (name, value) in extra_headers {
            request = request.header(*name, *value);
        }
        if let Some(content_type) = content_type {
            request = request.header(header::CONTENT_TYPE, content_type);
        }
        self.send(request.body(Body::from(body)).unwrap()).await
    }

    /// Envoie une requête déjà construite (cookies non ajoutés).
    pub async fn send(&self, request: Request<Body>) -> Reply {
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        for value in headers.get_all(header::SET_COOKIE) {
            let value = value.to_str().unwrap();
            let (pair, attributes) = value.split_once(';').unwrap_or((value, ""));
            let (name, content) = pair.split_once('=').unwrap();
            let mut cookies = self.cookies.lock().unwrap();
            if attributes.contains("Max-Age=0") {
                cookies.remove(name);
            } else {
                cookies.insert(name.to_owned(), content.to_owned());
            }
        }
        let body = response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec();
        Reply {
            status,
            headers,
            body,
        }
    }

    pub async fn get(&self, uri: &str) -> Reply {
        self.request(Method::GET, uri, None, &[]).await
    }

    pub async fn post(&self, uri: &str, body: Value) -> Reply {
        self.request(Method::POST, uri, Some(body), &[]).await
    }

    pub async fn put(&self, uri: &str, body: Value) -> Reply {
        self.request(Method::PUT, uri, Some(body), &[]).await
    }

    pub async fn delete(&self, uri: &str) -> Reply {
        self.request(Method::DELETE, uri, None, &[]).await
    }

    pub async fn delete_with(&self, uri: &str, body: Value) -> Reply {
        self.request(Method::DELETE, uri, Some(body), &[]).await
    }

    pub async fn me(&self) -> Me {
        self.get("/api/auth/me").await.expect(StatusCode::OK).json()
    }

    pub async fn login_gm_locally(&self) -> Me {
        self.post("/api/auth/gm/local", json!({}))
            .await
            .expect(StatusCode::OK)
            .json()
    }

    pub async fn create_player(&self, name: &str) -> User {
        let me: Me = self
            .post("/api/auth/player", json!({ "display_name": name }))
            .await
            .expect(StatusCode::CREATED)
            .json();
        me.player.expect("identité de joueur absente de la réponse")
    }

    pub async fn create_campaign(&self, name: &str) -> Campaign {
        self.post("/api/campaigns", json!({ "name": name }))
            .await
            .expect(StatusCode::CREATED)
            .json()
    }
}
