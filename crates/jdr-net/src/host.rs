//! Hébergement : le serveur du MJ sert ses joueurs à distance.
//!
//! Chaque flux QUIC entrant est servi comme une connexion HTTP par le routeur
//! du serveur. L'appelant reçoit une **adresse virtuelle** propre à sa clé
//! (`fd4a:4452:…`, plage privée IPv6) : jamais une adresse locale, si bien que
//! les facilités réservées à la machine du MJ (connexion sans mot de passe) ne
//! s'appliquent pas à travers le tunnel, et que les limites par adresse
//! (tentatives de connexion) s'appliquent à chaque joueur séparément.

use std::collections::HashMap;
use std::net::{Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::ConnectInfo;
use hyper::body::Incoming;
use hyper::service::service_fn;
use iroh::endpoint::Connection;
use iroh::{Endpoint, EndpointId};
use jdr_shared::PeerLink;
use tokio::task::JoinHandle;
use tower::ServiceExt as _;

use crate::ALPN;
use crate::http::stream_io;

/// Adresse virtuelle d'un pair, dérivée de sa clé publique.
pub fn virtual_addr(id: &EndpointId) -> SocketAddr {
    let b = id.as_bytes();
    let segment = |i: usize| u16::from_be_bytes([b[i], b[i + 1]]);
    let ip = Ipv6Addr::new(
        0xfd4a,
        0x4452,
        segment(0),
        segment(2),
        segment(4),
        segment(6),
        segment(8),
        segment(10),
    );
    SocketAddr::from((ip, 0))
}

type Peers = Arc<Mutex<HashMap<EndpointId, Connection>>>;

/// Hébergement en cours.
#[derive(Debug)]
pub struct Host {
    endpoint: Endpoint,
    peers: Peers,
    task: JoinHandle<()>,
}

impl Host {
    /// Accepte les joueurs sur `endpoint` et sert leurs requêtes avec `router`.
    pub fn start(endpoint: Endpoint, router: Router) -> Self {
        endpoint.set_alpns(vec![ALPN.to_vec()]);
        let peers = Peers::default();
        let task = tokio::spawn({
            let endpoint = endpoint.clone();
            let peers = peers.clone();
            async move {
                while let Some(incoming) = endpoint.accept().await {
                    let router = router.clone();
                    let peers = peers.clone();
                    tokio::spawn(async move {
                        let connection = match incoming.accept() {
                            Ok(accepting) => accepting.await,
                            Err(error) => {
                                tracing::debug!(%error, "connexion entrante refusée");
                                return;
                            }
                        };
                        match connection {
                            Ok(connection) => serve_peer(connection, router, peers).await,
                            Err(error) => tracing::debug!(%error, "poignée de main échouée"),
                        }
                    });
                }
            }
        });
        Self {
            endpoint,
            peers,
            task,
        }
    }

    /// Joueurs connectés.
    pub fn peers(&self) -> Vec<PeerLink> {
        let peers = self.peers.lock().expect("pairs");
        let mut links: Vec<_> = peers.values().map(crate::node::link).collect();
        links.sort_by(|a, b| a.peer.cmp(&b.peer));
        links
    }

    /// Ferme les connexions et cesse d'accepter.
    pub async fn stop(self) {
        self.endpoint.set_alpns(vec![]);
        self.task.abort();
        let peers: Vec<_> = self.peers.lock().expect("pairs").drain().collect();
        for (_, connection) in peers {
            connection.close(
                0u32.into(),
                "le MJ a fermé la connexion à distance".as_bytes(),
            );
        }
    }
}

async fn serve_peer(connection: Connection, router: Router, peers: Peers) {
    if connection.alpn() != ALPN {
        connection.close(1u32.into(), b"protocole inconnu");
        return;
    }
    let id = connection.remote_id();
    let addr = virtual_addr(&id);
    tracing::info!(peer = %id.fmt_short(), "joueur connecté à distance");
    peers.lock().expect("pairs").insert(id, connection.clone());
    loop {
        let (send, recv) = match connection.accept_bi().await {
            Ok(streams) => streams,
            Err(error) => {
                tracing::info!(peer = %id.fmt_short(), %error, "joueur déconnecté");
                break;
            }
        };
        let router = router.clone();
        tokio::spawn(async move {
            let service = service_fn(move |mut request: hyper::Request<Incoming>| {
                request.extensions_mut().insert(ConnectInfo(addr));
                router.clone().oneshot(request)
            });
            let served = hyper::server::conn::http1::Builder::new()
                .serve_connection(stream_io(send, recv), service)
                .with_upgrades()
                .await;
            if let Err(error) = served {
                tracing::debug!(%error, "flux HTTP interrompu");
            }
        });
    }
    let mut peers = peers.lock().expect("pairs");
    // Une reconnexion a pu remplacer cette connexion entre-temps.
    if peers
        .get(&id)
        .is_some_and(|c| c.stable_id() == connection.stable_id())
    {
        peers.remove(&id);
    }
}
