//! Codes d'invitation : l'adresse du serveur du MJ, à transmettre aux joueurs.
//!
//! Un code contient la clé publique du nœud et, s'il est connu, son relais de
//! rattachement (pour le joindre même sans le service de résolution). Il ne
//! contient ni adresse IP ni secret : il permet de *joindre* le serveur, pas
//! d'y entrer (il faut encore le code de la campagne, ou un compte).

use std::fmt;
use std::str::FromStr;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use iroh::{EndpointAddr, EndpointId, RelayUrl};
use serde::{Deserialize, Serialize};

use crate::NetError;

const PREFIX: &str = "jdr1-";

/// Adresse d'un serveur de MJ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invitation {
    pub node: EndpointId,
    pub relay: Option<RelayUrl>,
}

#[derive(Serialize, Deserialize)]
struct Wire {
    n: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    r: Option<String>,
}

impl Invitation {
    pub fn addr(&self) -> EndpointAddr {
        let addr = EndpointAddr::new(self.node);
        match &self.relay {
            Some(relay) => addr.with_relay_url(relay.clone()),
            None => addr,
        }
    }
}

impl fmt::Display for Invitation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let wire = Wire {
            n: self.node.to_string(),
            r: self.relay.as_ref().map(|r| r.to_string()),
        };
        let json = serde_json::to_vec(&wire).map_err(|_| fmt::Error)?;
        write!(f, "{PREFIX}{}", URL_SAFE_NO_PAD.encode(json))
    }
}

impl FromStr for Invitation {
    type Err = NetError;

    /// Accepte un code `jdr1-…` (espaces et retours à la ligne d'un
    /// copier-coller ignorés) ou la clé publique seule.
    fn from_str(text: &str) -> Result<Self, NetError> {
        let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        let invalid = |why: &str| NetError::Invitation(why.to_owned());
        if compact.is_empty() {
            return Err(invalid("le code est vide"));
        }
        let Some(body) = compact
            .get(..PREFIX.len())
            .filter(|p| p.eq_ignore_ascii_case(PREFIX))
            .map(|_| &compact[PREFIX.len()..])
        else {
            let node = compact
                .parse()
                .map_err(|_| invalid("ce n'est pas un code JDR Tool"))?;
            return Ok(Self { node, relay: None });
        };
        let json = URL_SAFE_NO_PAD
            .decode(body)
            .map_err(|_| invalid("code tronqué ou altéré"))?;
        let wire: Wire =
            serde_json::from_slice(&json).map_err(|_| invalid("code tronqué ou altéré"))?;
        let node = wire
            .n
            .parse()
            .map_err(|_| invalid("identifiant du serveur illisible"))?;
        let relay = wire
            .r
            .map(|r| r.parse())
            .transpose()
            .map_err(|_| invalid("adresse de relais illisible"))?;
        Ok(Self { node, relay })
    }
}

#[cfg(test)]
mod tests {
    use iroh::SecretKey;

    use super::*;

    #[test]
    fn round_trip() {
        let node = SecretKey::generate().public();
        let relay: RelayUrl = "https://relais.example.org".parse().unwrap();
        for invitation in [
            Invitation { node, relay: None },
            Invitation {
                node,
                relay: Some(relay),
            },
        ] {
            let text = invitation.to_string();
            assert!(text.starts_with("jdr1-"));
            assert_eq!(text.parse::<Invitation>().unwrap(), invitation);
            // Copier-coller coupé en plusieurs lignes, préfixe en majuscules.
            let mangled = format!(" JDR1-{}\n{} ", &text[5..20], &text[20..]);
            assert_eq!(mangled.parse::<Invitation>().unwrap(), invitation);
        }
        // Clé seule.
        assert_eq!(
            node.to_string().parse::<Invitation>().unwrap(),
            Invitation { node, relay: None }
        );
    }

    #[test]
    fn rejects_garbage() {
        for text in ["", "jdr1-", "jdr1-!!!", "bonjour", "jdr1-eyJ4IjoxfQ"] {
            assert!(text.parse::<Invitation>().is_err(), "{text:?}");
        }
    }
}
