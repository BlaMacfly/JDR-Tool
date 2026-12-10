//! Côté joueur : une adresse locale qui mène au serveur du MJ.
//!
//! [`Tunnel::open`] joint le serveur du MJ, puis écoute sur une adresse de
//! bouclage propre à ce tunnel (`127.77.0.x`) : l'interface du MJ s'y ouvre
//! comme un site ordinaire, chaque requête HTTP (WebSocket compris) traversant
//! la connexion pair à pair. Une adresse distincte de `127.0.0.1` garde les
//! cookies de la partie distante séparés de ceux de l'application locale.
//!
//! Le tunnel ajoute deux choses :
//!
//! - `/api/tunnel/status` et `/api/tunnel/sync`, servis localement : état
//!   de la connexion, et téléchargement des packs de la campagne ([`crate::sync`]) ;
//! - les fichiers de packs déjà téléchargés et vérifiés sont servis depuis le
//!   disque, sans repasser par le réseau.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::body::Body;
use axum::extract::{Path, Request, State};
use axum::http::header::{COOKIE, HOST, UPGRADE};
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use hyper::body::Incoming;
use hyper_util::rt::TokioIo;
use iroh::endpoint::Connection;
use iroh::{Endpoint, EndpointAddr, EndpointId};
use jdr_shared::{PackSyncRequest, PeerLink, TunnelStatus, routes};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tower::ServiceExt as _;
use tower_http::services::ServeFile;

use crate::sync::Progress;
use crate::{ALPN, Invitation, NetError};

/// Délai pour joindre le serveur du MJ (le relais, puis la clé).
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// Réglages d'un tunnel.
#[derive(Debug, Clone)]
pub struct TunnelOptions {
    /// Adresse de bouclage où écouter ; `127.0.0.1` si elle est indisponible.
    pub bind_ip: IpAddr,
    /// Dossier des packs téléchargés (un sous-dossier par serveur de MJ).
    pub cache_dir: PathBuf,
    /// Adresse de l'application locale, pour revenir à ses campagnes.
    pub home: Option<String>,
}

/// Adresse de bouclage du `n`-ième tunnel ouvert (`127.77.0.n`).
pub fn loopback_ip(n: u32) -> IpAddr {
    let [_, _, high, low] = n.clamp(1, 65_000).to_be_bytes();
    IpAddr::V4(Ipv4Addr::new(127, 77, high, low))
}

/// État partagé par les requêtes d'un tunnel.
#[derive(Debug)]
pub(crate) struct Shared {
    endpoint: Endpoint,
    target: EndpointAddr,
    pub(crate) peer: EndpointId,
    connection: tokio::sync::Mutex<Option<Connection>>,
    /// Valeur attendue de l'en-tête `Host`.
    authority: String,
    home: Option<String>,
    /// Dossier des packs de ce serveur.
    pub(crate) cache: PathBuf,
    /// Fichiers de packs disponibles localement : clé [`file_key`].
    pub(crate) files: RwLock<HashMap<String, PathBuf>>,
    pub(crate) progress: Mutex<Progress>,
    sync_task: Mutex<Option<JoinHandle<()>>>,
}

/// Clé d'un fichier de pack dans [`Shared::files`].
pub(crate) fn file_key(pack: &str, path: &str) -> String {
    format!("{pack}\n{path}")
}

impl Shared {
    /// Connexion au serveur du MJ, rétablie si elle a été perdue.
    pub(crate) async fn connection(&self) -> Result<Connection, String> {
        let mut current = self.connection.lock().await;
        if let Some(connection) = current.as_ref()
            && connection.close_reason().is_none()
        {
            return Ok(connection.clone());
        }
        let connection = tokio::time::timeout(
            CONNECT_TIMEOUT,
            self.endpoint.connect(self.target.clone(), ALPN),
        )
        .await
        .map_err(|_| "délai dépassé".to_owned())?
        .map_err(|error| error.to_string())?;
        tracing::info!(peer = %self.peer.fmt_short(), "connecté au serveur du MJ");
        *current = Some(connection.clone());
        Ok(connection)
    }

    /// Envoie une requête au serveur du MJ.
    pub(crate) async fn send<B>(
        &self,
        request: hyper::Request<B>,
    ) -> Result<hyper::Response<Incoming>, String>
    where
        B: hyper::body::Body + Send + 'static,
        B::Data: Send,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let connection = self.connection().await?;
        crate::http::send(&connection, request).await
    }

    /// En-tête `Host` à mettre sur les requêtes émises par le tunnel lui-même.
    pub(crate) fn authority(&self) -> &str {
        &self.authority
    }

    fn link(&self) -> Option<PeerLink> {
        let current = self.connection.try_lock().ok()?;
        current
            .as_ref()
            .filter(|c| c.close_reason().is_none())
            .map(crate::node::link)
    }

    fn status(&self) -> TunnelStatus {
        TunnelStatus {
            peer: crate::short_id(&self.peer),
            link: self.link(),
            home: self.home.clone(),
            sync: self.progress.lock().expect("progression").status(),
        }
    }
}

/// Tunnel ouvert vers le serveur d'un MJ.
#[derive(Debug)]
pub struct Tunnel {
    addr: SocketAddr,
    shared: Arc<Shared>,
    task: JoinHandle<()>,
}

impl Tunnel {
    /// Joint le serveur du MJ et ouvre l'adresse locale qui y mène.
    pub async fn open(
        endpoint: Endpoint,
        invitation: &Invitation,
        options: TunnelOptions,
    ) -> Result<Self, NetError> {
        let listener = match TcpListener::bind((options.bind_ip, 0)).await {
            Ok(listener) => listener,
            Err(error) => {
                tracing::warn!(%error, ip = %options.bind_ip, "adresse de bouclage indisponible : repli sur 127.0.0.1");
                TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?
            }
        };
        let addr = listener.local_addr()?;
        let shared = Arc::new(Shared {
            endpoint,
            target: invitation.addr(),
            peer: invitation.node,
            connection: tokio::sync::Mutex::new(None),
            authority: addr.to_string(),
            home: options.home,
            cache: options.cache_dir.join(invitation.node.to_string()),
            files: RwLock::new(HashMap::new()),
            progress: Mutex::new(Progress::default()),
            sync_task: Mutex::new(None),
        });
        shared.connection().await.map_err(NetError::Connect)?;
        crate::sync::load_cached(&shared).await;

        let app = Router::new()
            .route(routes::TUNNEL_STATUS, get(status))
            .route(routes::TUNNEL_SYNC, get(sync_status).post(start_sync))
            .route("/api/packs/{pack}/files/{*path}", get(pack_file))
            .fallback(proxy)
            .layer(middleware::from_fn_with_state(shared.clone(), check_host))
            .with_state(shared.clone());
        let task = tokio::spawn(async move {
            if let Err(error) = axum::serve(listener, app).await {
                tracing::error!(%error, "le tunnel s'est arrêté sur une erreur");
            }
        });
        tracing::info!(%addr, peer = %invitation.node.fmt_short(), "tunnel ouvert");
        Ok(Self { addr, shared, task })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Adresse à ouvrir dans la fenêtre.
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn peer(&self) -> EndpointId {
        self.shared.peer
    }

    pub fn link(&self) -> Option<PeerLink> {
        self.shared.link()
    }

    pub fn status(&self) -> TunnelStatus {
        self.shared.status()
    }

    /// Ferme l'adresse locale et la connexion.
    pub async fn close(self) {
        self.task.abort();
        if let Some(task) = self.shared.sync_task.lock().expect("tâche").take() {
            task.abort();
        }
        if let Some(connection) = self.shared.connection.lock().await.take() {
            connection.close(0u32.into(), b"partie quittee");
        }
    }
}

/// Refuse les requêtes adressées à un autre nom que l'adresse du tunnel : une
/// page web malveillante ne peut pas s'en servir en faisant pointer son propre
/// nom de domaine sur `127.77.0.x` (« DNS rebinding »).
async fn check_host(State(shared): State<Arc<Shared>>, request: Request, next: Next) -> Response {
    let host = request
        .headers()
        .get(HOST)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if !host.eq_ignore_ascii_case(&shared.authority) {
        return (StatusCode::FORBIDDEN, "Adresse inattendue pour ce tunnel.").into_response();
    }
    next.run(request).await
}

async fn status(State(shared): State<Arc<Shared>>) -> Json<TunnelStatus> {
    Json(shared.status())
}

async fn sync_status(State(shared): State<Arc<Shared>>) -> Json<TunnelStatus> {
    Json(shared.status())
}

/// Lance le téléchargement des packs d'une campagne, avec l'identité (cookie)
/// du joueur qui le demande.
async fn start_sync(
    State(shared): State<Arc<Shared>>,
    headers: axum::http::HeaderMap,
    Json(request): Json<PackSyncRequest>,
) -> Json<TunnelStatus> {
    let cookie = headers.get(COOKIE).cloned();
    {
        let mut task = shared.sync_task.lock().expect("tâche");
        let running = task.as_ref().is_some_and(|t| !t.is_finished());
        if !running {
            shared.progress.lock().expect("progression").start();
            let worker = shared.clone();
            *task = Some(tokio::spawn(async move {
                crate::sync::run(worker, request.campaign, cookie).await;
            }));
        }
    }
    Json(shared.status())
}

/// Fichier de pack : depuis le disque s'il a été téléchargé, sinon du MJ.
async fn pack_file(
    State(shared): State<Arc<Shared>>,
    Path((pack, path)): Path<(String, String)>,
    request: Request,
) -> Response {
    let local = shared
        .files
        .read()
        .expect("fichiers")
        .get(&file_key(&pack, &path))
        .cloned();
    match local {
        Some(file) => match ServeFile::new(file).oneshot(request).await {
            Ok(response) => {
                let (mut parts, body) = response.into_parts();
                parts.headers.insert(
                    header::CACHE_CONTROL,
                    header::HeaderValue::from_static("private, max-age=3600"),
                );
                Response::from_parts(parts, Body::new(body))
            }
            Err(never) => match never {},
        },
        None => proxy(State(shared), request).await,
    }
}

/// Transmet la requête au serveur du MJ.
async fn proxy(State(shared): State<Arc<Shared>>, mut request: Request) -> Response {
    let client_upgrade = request
        .headers()
        .contains_key(UPGRADE)
        .then(|| hyper::upgrade::on(&mut request));
    let mut response = match shared.send(request).await {
        Ok(response) => response,
        Err(error) => {
            tracing::warn!(%error, "requête vers le MJ impossible");
            return (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({
                    "error": format!("Serveur du MJ injoignable : {error}. Nouvel essai à la prochaine action.")
                })),
            )
                .into_response();
        }
    };
    if response.status() == StatusCode::SWITCHING_PROTOCOLS
        && let Some(client_upgrade) = client_upgrade
    {
        let server_upgrade = hyper::upgrade::on(&mut response);
        tokio::spawn(async move {
            let (Ok(client), Ok(server)) = tokio::join!(client_upgrade, server_upgrade) else {
                return;
            };
            let _ =
                tokio::io::copy_bidirectional(&mut TokioIo::new(client), &mut TokioIo::new(server))
                    .await;
        });
    }
    response.map(Body::new)
}
