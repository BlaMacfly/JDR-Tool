//! Connexion à distance sans redirection de port (voir `jdr-net`).
//!
//! Deux usages, sur le même nœud pair à pair :
//!
//! - **héberger** : le MJ active la connexion à distance ; son serveur devient
//!   joignable par sa clé publique, et il transmet le code d'invitation à ses
//!   joueurs ;
//! - **rejoindre** : dans l'application d'un joueur, le code d'invitation ouvre
//!   un tunnel vers le serveur du MJ, dont l'interface s'affiche alors dans la
//!   fenêtre ; les packs de la campagne sont téléchargés dans `packs-recus/`.
//!
//! Le nœud démarre à la première de ces deux demandes. Sa clé est gardée dans
//! `cle-distance.key` (dans le dossier de données) : elle fait l'adresse du
//! serveur, si bien qu'un code d'invitation reste valable d'une séance à
//! l'autre. Les réglages sont gardés dans `distance.json`.

use std::path::PathBuf;

use jdr_net::host::Host;
use jdr_net::tunnel::{Tunnel, TunnelOptions, loopback_ip};
use jdr_net::{Endpoint, Invitation, NetError, Relays};
use jdr_shared::{JoinedRemote, RelayChoice, RemoteSettings, RemoteStatus};
use tokio::sync::Mutex;

use crate::servers::Servers;
use crate::{AppState, HostPolicy, router};

/// Réglages de la connexion à distance, dans le dossier de données.
pub const SETTINGS_FILE: &str = "distance.json";
/// Clé du nœud, dans le dossier de données.
pub const KEY_FILE: &str = "cle-distance.key";
/// Packs téléchargés depuis les serveurs des MJ, dans le dossier de données.
pub const RECEIVED_PACKS_DIR: &str = "packs-recus";
/// Parties rejointes en même temps, au plus.
const TUNNELS_MAX: usize = 8;

#[derive(Debug, Default)]
struct Inner {
    settings: RemoteSettings,
    endpoint: Option<Endpoint>,
    host: Option<Host>,
    tunnels: Vec<(u32, Tunnel)>,
    opened: u32,
    problem: Option<String>,
}

/// La connexion à distance d'un serveur.
#[derive(Debug)]
pub struct Remote {
    data_dir: PathBuf,
    /// Adresse de l'application locale (pour revenir d'une partie rejointe).
    home: String,
    inner: Mutex<Inner>,
    /// Serveurs ouverts par leur adresse.
    pub servers: Servers,
}

impl Remote {
    pub fn new(data_dir: PathBuf, home: String) -> Self {
        let settings = std::fs::read(data_dir.join(SETTINGS_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            servers: Servers::new(data_dir.clone(), home.clone()),
            data_dir,
            home,
            inner: Mutex::new(Inner {
                settings,
                ..Inner::default()
            }),
        }
    }

    /// Rétablit l'hébergement au démarrage, s'il était actif.
    pub async fn resume(&self, state: &AppState) {
        let mut inner = self.inner.lock().await;
        if inner.settings.hosting {
            self.start_hosting(&mut inner, state).await;
        }
    }

    pub async fn status(&self) -> RemoteStatus {
        let inner = self.inner.lock().await;
        let endpoint = inner.endpoint.as_ref();
        let (home_relay, relay_connected) =
            endpoint.map(jdr_net::node::home_relay).unwrap_or_default();
        let invitation = inner.host.as_ref().zip(endpoint).map(|(_, endpoint)| {
            Invitation {
                node: endpoint.id(),
                relay: relay_connected
                    .then(|| home_relay.as_ref()?.parse().ok())
                    .flatten(),
            }
            .to_string()
        });
        RemoteStatus {
            settings: inner.settings.clone(),
            online: endpoint.is_some(),
            node: endpoint.map(|e| e.id().to_string()),
            invitation,
            home_relay,
            relay_connected,
            nat: endpoint.and_then(jdr_net::node::nat_report),
            peers: inner.host.as_ref().map(Host::peers).unwrap_or_default(),
            problem: inner.problem.clone(),
        }
    }

    /// Applique de nouveaux réglages. Un changement de relais redémarre le
    /// nœud (et ferme les parties rejointes).
    pub async fn update(
        &self,
        state: &AppState,
        settings: RemoteSettings,
    ) -> Result<RemoteStatus, NetError> {
        let relays = relays_of(&settings)?;
        {
            let mut inner = self.inner.lock().await;
            let relays_changed = relays_of(&inner.settings).ok() != Some(relays);
            if relays_changed && inner.endpoint.is_some() {
                self.stop_everything(&mut inner).await;
            }
            inner.settings = settings.clone();
            inner.problem = None;
            self.save(&settings)?;
            match (settings.hosting, inner.host.is_some()) {
                (true, false) => self.start_hosting(&mut inner, state).await,
                (false, true) => {
                    if let Some(host) = inner.host.take() {
                        host.stop().await;
                    }
                }
                _ => {}
            }
        }
        Ok(self.status().await)
    }

    /// Rejoint la partie d'un MJ : renvoie l'adresse locale à ouvrir.
    pub async fn join(&self, invitation: &str) -> Result<JoinedRemote, NetError> {
        let invitation: Invitation = invitation.parse()?;
        let mut inner = self.inner.lock().await;
        if let Some((id, tunnel)) = inner
            .tunnels
            .iter()
            .find(|(_, t)| t.peer() == invitation.node)
        {
            return Ok(joined(*id, tunnel));
        }
        if inner.tunnels.len() >= TUNNELS_MAX {
            return Err(NetError::Connect(format!(
                "{TUNNELS_MAX} parties sont déjà ouvertes : quittez-en une d'abord"
            )));
        }
        let endpoint = self.endpoint(&mut inner).await?;
        if endpoint.id() == invitation.node {
            return Err(NetError::Invitation(
                "c'est le code de ce serveur-ci : donnez-le à vos joueurs".into(),
            ));
        }
        inner.opened += 1;
        let id = inner.opened;
        let tunnel = Tunnel::open(
            endpoint,
            &invitation,
            TunnelOptions {
                bind_ip: loopback_ip(id),
                cache_dir: self.data_dir.join(RECEIVED_PACKS_DIR),
                home: Some(self.home.clone()),
            },
        )
        .await?;
        let result = joined(id, &tunnel);
        inner.tunnels.push((id, tunnel));
        Ok(result)
    }

    pub async fn joined(&self) -> Vec<JoinedRemote> {
        let inner = self.inner.lock().await;
        inner.tunnels.iter().map(|(id, t)| joined(*id, t)).collect()
    }

    /// Quitte une partie rejointe.
    pub async fn leave(&self, id: u32) -> bool {
        let mut inner = self.inner.lock().await;
        let Some(position) = inner.tunnels.iter().position(|(n, _)| *n == id) else {
            return false;
        };
        let (_, tunnel) = inner.tunnels.remove(position);
        tunnel.close().await;
        true
    }

    /// Ferme tout, à l'arrêt du serveur.
    pub async fn shutdown(&self) {
        let mut inner = self.inner.lock().await;
        self.stop_everything(&mut inner).await;
    }

    async fn stop_everything(&self, inner: &mut Inner) {
        if let Some(host) = inner.host.take() {
            host.stop().await;
        }
        for (_, tunnel) in inner.tunnels.drain(..) {
            tunnel.close().await;
        }
        if let Some(endpoint) = inner.endpoint.take() {
            endpoint.close().await;
        }
    }

    async fn start_hosting(&self, inner: &mut Inner, state: &AppState) {
        match self.endpoint(inner).await {
            Ok(endpoint) => {
                inner.host = Some(Host::start(
                    endpoint,
                    router(state.clone(), HostPolicy::Any),
                ));
                inner.problem = None;
            }
            Err(error) => {
                tracing::error!(%error, "connexion à distance impossible");
                inner.problem = Some(error.to_string());
            }
        }
    }

    /// Nœud pair à pair, démarré à la première demande.
    async fn endpoint(&self, inner: &mut Inner) -> Result<Endpoint, NetError> {
        if let Some(endpoint) = &inner.endpoint {
            return Ok(endpoint.clone());
        }
        let key = jdr_net::node::load_or_create_key(&self.data_dir.join(KEY_FILE))?;
        let endpoint = jdr_net::node::bind(key, &relays_of(&inner.settings)?).await?;
        tracing::info!(node = %endpoint.id(), "nœud pair à pair démarré");
        inner.endpoint = Some(endpoint.clone());
        Ok(endpoint)
    }

    fn save(&self, settings: &RemoteSettings) -> Result<(), NetError> {
        let path = self.data_dir.join(SETTINGS_FILE);
        let tmp = self.data_dir.join(format!("{SETTINGS_FILE}.tmp"));
        std::fs::write(
            &tmp,
            serde_json::to_vec_pretty(settings).map_err(std::io::Error::other)?,
        )?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

fn relays_of(settings: &RemoteSettings) -> Result<Relays, NetError> {
    match settings.relays {
        RelayChoice::Public => Ok(Relays::Public),
        RelayChoice::Disabled => Ok(Relays::Disabled),
        RelayChoice::Custom => Relays::custom(&settings.custom_relays),
    }
}

fn joined(id: u32, tunnel: &Tunnel) -> JoinedRemote {
    JoinedRemote {
        id,
        peer: jdr_net::short_id(&tunnel.peer()),
        url: tunnel.url(),
        link: tunnel.link(),
    }
}
