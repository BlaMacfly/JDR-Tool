//! Nœud pair à pair : clé persistante, relais et état du réseau.

use std::io;
use std::path::Path;
use std::time::Duration;

use iroh::endpoint::{Connection, QuicTransportConfig, presets};
use iroh::{Endpoint, RelayMode, RelayUrl, SecretKey, Watcher as _};
use jdr_shared::{NatReport, PeerLink, Route};

/// Relais utilisés quand la connexion directe échoue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Relays {
    /// Relais publics du projet iroh.
    Public,
    /// Relais auto-hébergés.
    Custom(Vec<RelayUrl>),
    /// Connexion directe seulement.
    Disabled,
}

#[derive(Debug, thiserror::Error)]
pub enum NetError {
    #[error("clé du nœud illisible ({path}) : {source}")]
    Key { path: String, source: io::Error },
    #[error("adresse de relais invalide : {0}")]
    RelayUrl(String),
    #[error("démarrage du réseau impossible : {0}")]
    Bind(String),
    #[error("code d'invitation invalide : {0}")]
    Invitation(String),
    #[error("serveur du MJ injoignable : {0}")]
    Connect(String),
    #[error("{0}")]
    Io(#[from] io::Error),
}

impl Relays {
    /// Lit les adresses de relais saisies par l'utilisateur.
    pub fn custom(urls: &[String]) -> Result<Self, NetError> {
        let parsed = urls
            .iter()
            .map(|url| url.trim())
            .filter(|url| !url.is_empty())
            .map(|url| {
                let parsed: RelayUrl = url
                    .parse()
                    .map_err(|_| NetError::RelayUrl(url.to_owned()))?;
                if !matches!(parsed.scheme(), "https" | "http") {
                    return Err(NetError::RelayUrl(url.to_owned()));
                }
                Ok(parsed)
            })
            .collect::<Result<Vec<_>, _>>()?;
        if parsed.is_empty() {
            return Err(NetError::RelayUrl("aucune adresse".into()));
        }
        Ok(Self::Custom(parsed))
    }

    fn mode(&self) -> RelayMode {
        match self {
            Self::Public => RelayMode::Default,
            Self::Custom(urls) => RelayMode::Custom(urls.iter().cloned().collect()),
            Self::Disabled => RelayMode::Disabled,
        }
    }
}

/// Lit la clé du nœud, ou la crée. Elle identifie ce poste auprès de ses
/// pairs : la perdre change l'adresse (et invalide les invitations données).
pub fn load_or_create_key(path: &Path) -> Result<SecretKey, NetError> {
    let error = |source| NetError::Key {
        path: path.display().to_string(),
        source,
    };
    match std::fs::read(path) {
        Ok(bytes) => {
            let bytes: [u8; 32] = bytes.try_into().map_err(|_| {
                error(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "la clé doit faire 32 octets",
                ))
            })?;
            Ok(SecretKey::from_bytes(&bytes))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let key = SecretKey::generate();
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(error)?;
            }
            write_private(path, &key.to_bytes()).map_err(error)?;
            Ok(key)
        }
        Err(e) => Err(error(e)),
    }
}

/// Écrit un fichier lisible par son seul propriétaire (Unix).
fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write as _;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Réglages QUIC : des connexions qui restent ouvertes pendant une partie
/// (signe de vie régulier) et des fenêtres assez larges pour les gros
/// transferts sur des liaisons lentes à répondre.
pub fn transport_config() -> QuicTransportConfig {
    QuicTransportConfig::builder()
        .keep_alive_interval(Duration::from_secs(10))
        .max_concurrent_bidi_streams(256u32.into())
        .stream_receive_window((8u32 * 1024 * 1024).into())
        .receive_window((32u32 * 1024 * 1024).into())
        .send_window(32 * 1024 * 1024)
        .build()
}

/// Démarre un nœud avec la clé et les relais donnés.
///
/// Les adresses sont publiées et résolues par le service DNS du projet iroh
/// (`iroh.link`), ce qui permet de joindre un nœud par sa seule clé.
pub async fn bind(key: SecretKey, relays: &Relays) -> Result<Endpoint, NetError> {
    Endpoint::builder(presets::N0)
        .secret_key(key)
        .relay_mode(relays.mode())
        .transport_config(transport_config())
        .bind()
        .await
        .map_err(|error| NetError::Bind(error.to_string()))
}

/// Relais de rattachement du nœud, et s'il est joint.
pub fn home_relay(endpoint: &Endpoint) -> (Option<String>, bool) {
    let statuses = endpoint.home_relay_status().get();
    let connected = statuses.iter().any(|s| s.is_connected());
    let url = statuses
        .iter()
        .find(|s| s.is_connected())
        .or(statuses.first())
        .map(|s| s.url().to_string());
    (url, connected)
}

/// Ce que le réseau du poste permet (premier diagnostic disponible).
pub fn nat_report(endpoint: &Endpoint) -> Option<NatReport> {
    let report = endpoint.net_report().get()?;
    Some(NatReport {
        udp: report.has_udp(),
        public_address: report
            .global_v4
            .map(|a| a.to_string())
            .or(report.global_v6.map(|a| a.to_string())),
        hard_nat: report.mapping_varies_by_dest(),
    })
}

/// État d'une connexion : chemin choisi, latence, volumes.
pub fn link(connection: &Connection) -> PeerLink {
    let paths = connection.paths();
    let selected = paths.iter().find(|p| p.is_selected());
    let route = match &selected {
        Some(path) if path.is_ip() => Route::Direct,
        Some(_) => Route::Relay,
        None => Route::Connecting,
    };
    let rtt_ms = selected.map(|p| u32::try_from(p.rtt().as_millis()).unwrap_or(u32::MAX));
    let stats = connection.stats();
    PeerLink {
        peer: crate::short_id(&connection.remote_id()),
        route,
        rtt_ms,
        bytes_sent: stats.udp_tx.bytes,
        bytes_received: stats.udp_rx.bytes,
    }
}
