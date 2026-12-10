//! Partage du serveur sur le réseau local.
//!
//! L'application de bureau — ou `jdr-server` lancé sans `--bind` — n'écoute que
//! sur sa machine. Depuis ses réglages, le MJ peut ouvrir une **seconde écoute**,
//! sur toutes les cartes réseau, qui applique les garde-fous d'un serveur exposé
//! ([`HostPolicy::Any`]) ; l'écoute locale, et la connexion du MJ sans mot de
//! passe qu'elle permet, ne changent pas. Le choix est gardé dans
//! `reseau.json`, dans le dossier de données, et rétabli au démarrage suivant.

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};

use jdr_shared::{
    AddressKind, NETWORK_DEFAULT_PORT, NETWORK_PORT_MIN, NetworkAddress, NetworkMode, NetworkStatus,
};
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio::sync::Mutex;

use crate::{AppState, HostPolicy, Serving, router};

/// Fichier des réglages du partage, dans le dossier de données.
pub const SETTINGS_FILE: &str = "reseau.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Settings {
    enabled: bool,
    port: u16,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            port: NETWORK_DEFAULT_PORT,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum NetworkError {
    #[error("le serveur écoute déjà sur le réseau")]
    AlreadyExposed,
    #[error("port {0} réservé au système")]
    InvalidPort(u16),
    #[error("impossible d'écouter sur le port {port} : {source}")]
    Unavailable { port: u16, source: io::Error },
}

/// Le partage sur le réseau d'un serveur.
#[derive(Debug)]
pub struct Network {
    settings_path: PathBuf,
    /// Adresse de l'écoute principale, si elle est déjà ouverte au réseau.
    exposed: Option<SocketAddr>,
    /// Adresse d'écoute du partage (toutes les cartes en temps normal).
    share_ip: IpAddr,
    inner: Mutex<Inner>,
}

#[derive(Debug)]
struct Inner {
    settings: Settings,
    /// Écoute de partage en cours, et son port.
    running: Option<(u16, Serving)>,
    /// Pourquoi le partage demandé n'a pas pu se rouvrir au démarrage.
    problem: Option<String>,
}

impl Network {
    /// `main` est l'adresse de l'écoute principale du serveur, `share_ip`
    /// celle sur laquelle s'ouvre le partage.
    pub fn new(settings_path: PathBuf, main: SocketAddr, share_ip: IpAddr) -> Self {
        let settings = read_settings(&settings_path);
        Self {
            settings_path,
            exposed: (!main.ip().is_loopback()).then_some(main),
            share_ip,
            inner: Mutex::new(Inner {
                settings,
                running: None,
                problem: None,
            }),
        }
    }

    /// Rouvre le partage s'il était ouvert à la dernière fermeture. Un échec
    /// (port pris entre-temps) n'empêche pas le serveur de démarrer : il est
    /// signalé dans l'état du partage.
    pub(crate) async fn resume(&self, state: &AppState) {
        let mut inner = self.inner.lock().await;
        if self.exposed.is_some() || !inner.settings.enabled {
            return;
        }
        let port = inner.settings.port;
        match bind(self.share_ip, port).await {
            Ok(listener) => {
                tracing::info!("partage sur le réseau rouvert, port {port}");
                inner.running = Some((port, serve(listener, state)));
            }
            Err(error) => {
                tracing::warn!(%error, "partage sur le réseau impossible à rouvrir, port {port}");
                inner.problem = Some(explain(port, &error));
            }
        }
    }

    pub async fn status(&self) -> NetworkStatus {
        let inner = self.inner.lock().await;
        self.status_of(&inner)
    }

    fn status_of(&self, inner: &Inner) -> NetworkStatus {
        if let Some(main) = self.exposed {
            return NetworkStatus {
                mode: NetworkMode::Exposed,
                port: main.port(),
                addresses: addresses_of(main),
                problem: None,
            };
        }
        match &inner.running {
            Some((port, _)) => NetworkStatus {
                mode: NetworkMode::Shared,
                port: *port,
                addresses: addresses_of(SocketAddr::new(self.share_ip, *port)),
                problem: None,
            },
            None => NetworkStatus {
                mode: NetworkMode::Local,
                port: inner.settings.port,
                addresses: Vec::new(),
                problem: inner.problem.clone(),
            },
        }
    }

    /// Ouvre, déplace ou ferme le partage, et retient le choix.
    pub async fn update(
        &self,
        state: &AppState,
        enabled: bool,
        port: u16,
    ) -> Result<NetworkStatus, NetworkError> {
        if self.exposed.is_some() {
            return Err(NetworkError::AlreadyExposed);
        }
        if port < NETWORK_PORT_MIN {
            return Err(NetworkError::InvalidPort(port));
        }
        let mut inner = self.inner.lock().await;
        let current = inner.running.as_ref().map(|(port, _)| *port);
        if enabled && current != Some(port) {
            // Le nouveau port est réservé avant de fermer l'ancien : en cas
            // d'échec, le partage en cours continue.
            let listener = bind(self.share_ip, port)
                .await
                .map_err(|source| NetworkError::Unavailable { port, source })?;
            if let Some((_, previous)) = inner.running.take() {
                previous.stop().await;
            }
            inner.running = Some((port, serve(listener, state)));
            tracing::info!("partage sur le réseau ouvert, port {port}");
        } else if !enabled && let Some((previous_port, previous)) = inner.running.take() {
            previous.stop().await;
            tracing::info!("partage sur le réseau fermé, port {previous_port}");
        }
        inner.problem = None;
        inner.settings = Settings { enabled, port };
        save_settings(&self.settings_path, &inner.settings);
        Ok(self.status_of(&inner))
    }

    /// Ferme le partage (arrêt du serveur), sans changer le choix retenu.
    pub(crate) async fn shutdown(&self) {
        let running = self.inner.lock().await.running.take();
        if let Some((_, serving)) = running {
            serving.stop().await;
        }
    }
}

async fn bind(ip: IpAddr, port: u16) -> io::Result<TcpListener> {
    TcpListener::bind((ip, port)).await
}

fn serve(listener: TcpListener, state: &AppState) -> Serving {
    Serving::spawn(listener, router(state.clone(), HostPolicy::Any))
}

/// Raison d'un échec d'ouverture, pour le MJ.
pub fn explain(port: u16, error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::AddrInUse => format!(
            "Le port {port} est déjà utilisé par un autre programme : choisissez-en un autre."
        ),
        io::ErrorKind::PermissionDenied => {
            format!("Le système refuse d'ouvrir le port {port} : choisissez-en un autre.")
        }
        _ => format!("Impossible d'ouvrir le port {port} : {error}."),
    }
}

fn read_settings(path: &Path) -> Settings {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|error| {
            tracing::warn!(%error, "réglages du partage illisibles : partage fermé");
            Settings::default()
        }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Settings::default(),
        Err(error) => {
            tracing::warn!(%error, "réglages du partage illisibles : partage fermé");
            Settings::default()
        }
    }
}

/// Enregistre les réglages (fichier temporaire puis renommage : un arrêt en
/// cours d'écriture ne laisse pas un fichier tronqué). Un échec est journalisé :
/// le partage fonctionne, il ne sera simplement pas rétabli au prochain
/// démarrage.
fn save_settings(path: &Path, settings: &Settings) {
    let write = || -> io::Result<()> {
        let temporary = path.with_extension("json.tmp");
        let text = serde_json::to_string_pretty(settings).map_err(io::Error::other)?;
        std::fs::write(&temporary, text)?;
        std::fs::rename(&temporary, path)
    };
    if let Err(error) = write() {
        tracing::warn!(%error, "réglages du partage impossibles à enregistrer");
    }
}

/// Adresses où un serveur écoutant sur toutes les cartes est joignable.
fn addresses(port: u16) -> Vec<NetworkAddress> {
    let interfaces = match if_addrs::get_if_addrs() {
        Ok(interfaces) => interfaces,
        Err(error) => {
            tracing::warn!(%error, "liste des cartes réseau indisponible");
            return Vec::new();
        }
    };
    let mut list: Vec<NetworkAddress> = interfaces
        .into_iter()
        .filter_map(|interface| {
            // Carte débranchée ou désactivée (Wi-Fi coupé, Hamachi hors ligne).
            if matches!(
                interface.oper_status,
                if_addrs::IfOperStatus::Down | if_addrs::IfOperStatus::NotPresent
            ) {
                return None;
            }
            let IpAddr::V4(ip) = interface.ip() else {
                return None;
            };
            if ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() {
                return None;
            }
            let (kind, label) = classify(&interface.name, ip);
            Some(NetworkAddress {
                url: format!("http://{ip}:{port}"),
                interface: interface.name,
                kind,
                label: label.to_owned(),
            })
        })
        .collect();
    list.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| a.url.cmp(&b.url)));
    list.dedup_by(|a, b| a.url == b.url);
    list
}

/// Adresses d'une écoute : celles de toutes les cartes si elle les écoute
/// toutes, la sienne sinon.
fn addresses_of(listening: SocketAddr) -> Vec<NetworkAddress> {
    if listening.ip().is_unspecified() {
        return addresses(listening.port());
    }
    let url = format!("http://{listening}");
    let known = addresses(listening.port())
        .into_iter()
        .find(|address| address.url == url);
    vec![known.unwrap_or_else(|| NetworkAddress {
        url,
        interface: String::new(),
        kind: AddressKind::Other,
        label: "Adresse d'écoute".into(),
    })]
}

/// Nature d'une carte réseau, d'après son nom et son adresse. Sous Windows, le
/// nom est celui affiché dans les paramètres réseau (« Wi-Fi », « Ethernet 2 »),
/// qui ne dit pas toujours de quoi il s'agit : les plages d'adresses connues
/// complètent.
fn classify(interface: &str, ip: Ipv4Addr) -> (AddressKind, &'static str) {
    let name = interface.to_lowercase();
    let [first, second, third, _] = ip.octets();
    if name.contains("hamachi") || first == 25 {
        // Hamachi attribue ses adresses dans 25.0.0.0/8.
        (AddressKind::Vpn, "Hamachi")
    } else if name.contains("zerotier") || name.starts_with("zt") {
        (AddressKind::Vpn, "ZeroTier")
    } else if name.contains("tailscale") || (first == 100 && (64..128).contains(&second)) {
        // Tailscale : 100.64.0.0/10.
        (AddressKind::Vpn, "Tailscale")
    } else if [
        "vethernet",
        "virtualbox",
        "vmware",
        "wsl",
        "docker",
        "vbox",
        "virbr",
        "br-",
    ]
    .iter()
    .any(|virtual_name| name.contains(virtual_name))
        // Réseau « hôte uniquement » de VirtualBox, par défaut.
        || (first == 192 && second == 168 && third == 56)
    {
        (AddressKind::Other, "Machine virtuelle")
    } else if ip.is_private() {
        (AddressKind::Local, "Réseau local")
    } else {
        (AddressKind::Other, "Autre réseau")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backups::Backups;
    use jdr_db::Database;

    #[tokio::test]
    async fn an_exposed_server_has_nothing_more_to_share() {
        // Écoute principale déjà ouverte au réseau (`--bind 0.0.0.0:7878`) :
        // rien n'est ouvert ici, l'adresse est seulement décrite.
        let dir = tempfile::tempdir().unwrap();
        let network = Network::new(
            dir.path().join(SETTINGS_FILE),
            "0.0.0.0:7878".parse().unwrap(),
            Ipv4Addr::LOCALHOST.into(),
        );
        let status = network.status().await;
        assert_eq!(status.mode, NetworkMode::Exposed);
        assert_eq!(status.port, 7878);

        let state = AppState::new(
            Database::in_memory().await.unwrap(),
            true,
            Backups::new(dir.path().join("sauvegardes")),
            network,
            crate::remote::Remote::new(dir.path().to_path_buf(), String::new()),
            crate::packs::Packs::new(dir.path().join("packs")),
        );
        assert!(matches!(
            state.network.update(&state, true, 18000).await,
            Err(NetworkError::AlreadyExposed)
        ));
        assert!(!dir.path().join(SETTINGS_FILE).exists());
    }

    #[test]
    fn interfaces_are_recognised() {
        let ip = |text: &str| text.parse::<Ipv4Addr>().unwrap();
        assert_eq!(
            classify("Wi-Fi", ip("192.168.1.20")),
            (AddressKind::Local, "Réseau local")
        );
        assert_eq!(classify("eth0", ip("10.0.0.5")).0, AddressKind::Local);
        assert_eq!(
            classify("Hamachi", ip("25.12.34.56")),
            (AddressKind::Vpn, "Hamachi")
        );
        assert_eq!(classify("ham0", ip("25.1.2.3")).1, "Hamachi");
        assert_eq!(classify("ztabcdef12", ip("10.147.17.4")).1, "ZeroTier");
        assert_eq!(classify("tailscale0", ip("100.101.102.103")).1, "Tailscale");
        assert_eq!(
            classify("vEthernet (WSL)", ip("172.20.80.1")),
            (AddressKind::Other, "Machine virtuelle")
        );
        assert_eq!(classify("docker0", ip("172.17.0.1")).0, AddressKind::Other);
        assert_eq!(
            classify("Ethernet 2", ip("192.168.56.1")),
            (AddressKind::Other, "Machine virtuelle")
        );
        assert_eq!(classify("eth1", ip("203.0.113.9")).1, "Autre réseau");
    }

    #[test]
    fn settings_survive_a_restart_and_bad_files_close_the_share() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(SETTINGS_FILE);
        assert_eq!(read_settings(&path), Settings::default());

        let open = Settings {
            enabled: true,
            port: 18000,
        };
        save_settings(&path, &open);
        assert_eq!(read_settings(&path), open);

        std::fs::write(&path, "{ pas du json").unwrap();
        assert_eq!(read_settings(&path), Settings::default());
    }
}
