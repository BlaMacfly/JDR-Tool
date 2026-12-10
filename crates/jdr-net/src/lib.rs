//! Connexion à distance de JDR Tool, sans redirection de port.
//!
//! Chaque installation possède une **clé** dont la partie publique est son
//! adresse, stable, indépendante de l'adresse IP. Les connexions sont des
//! connexions QUIC chiffrées de bout en bout ([iroh]) :
//!
//! 1. les deux extrémités se joignent d'abord par un **relais** (public, ou
//!    auto-hébergé) qui ne voit passer que des paquets chiffrés ;
//! 2. elles échangent leurs adresses et tentent de **percer leurs NAT** (envoi
//!    simultané de paquets UDP), en s'aidant de l'UPnP, du NAT-PMP ou du PCP
//!    quand la box les propose ;
//! 3. si la connexion directe aboutit, le trafic la prend ; sinon il reste sur
//!    le relais, sans interruption.
//!
//! Par-dessus, ce module transporte **HTTP** : le serveur du MJ sert son API
//! et son interface à ses joueurs ([`host`]) comme s'ils étaient sur le même
//! réseau, et l'application du joueur ouvre une adresse locale qui y mène
//! ([`tunnel`]), où elle télécharge aussi les packs de ressources de la
//! campagne ([`sync`]).
//!
//! [iroh]: https://www.iroh.computer

pub mod host;
mod http;
pub mod node;
pub mod sync;
pub mod ticket;
pub mod tunnel;

pub use iroh::{Endpoint, EndpointId, SecretKey};
pub use node::{NetError, Relays};
pub use ticket::Invitation;

/// Protocole applicatif annoncé lors de la poignée de main QUIC : HTTP/1.1,
/// une connexion HTTP par flux bidirectionnel.
pub const ALPN: &[u8] = b"jdr-tool/http/1";

/// Identifiant abrégé, pour l'affichage.
pub fn short_id(id: &EndpointId) -> String {
    id.fmt_short().to_string()
}
