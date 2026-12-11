//! Serveurs JDR Tool ouverts par leur adresse depuis l'application.
//!
//! Un joueur dont le MJ héberge la partie sur un serveur (un VPS en HTTPS, un
//! poste du réseau local) saisit son adresse dans l'application. Le serveur
//! local de l'application vérifie d'abord que l'adresse mène bien à un serveur
//! JDR Tool joignable, au certificat valide : la fenêtre ne s'y rend qu'après,
//! si bien qu'une faute de frappe affiche un message clair au lieu d'une page
//! d'erreur du système, sans chemin de retour.
//!
//! Les serveurs ouverts sont gardés dans `serveurs.json` pour être rouverts
//! d'un geste.

use std::path::PathBuf;
use std::time::Duration;

use jdr_shared::{Health, KnownServer};
use reqwest::Url;
use reqwest::redirect::Policy;
use rustls::{ClientConfig, RootCertStore};
use tokio::sync::Mutex;

/// Liste des serveurs enregistrés, dans le dossier de données.
pub const SERVERS_FILE: &str = "serveurs.json";
/// Serveurs gardés, au plus (les plus anciens sont oubliés).
const SERVERS_MAX: usize = 20;
/// Délai accordé au serveur pour répondre.
const CHECK_TIMEOUT: Duration = Duration::from_secs(10);
/// Taille maximale de la réponse de `/api/health`.
const HEALTH_MAX_BYTES: usize = 16 * 1024;

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
struct Saved {
    next_id: u32,
    servers: Vec<KnownServer>,
}

/// Pourquoi un serveur n'a pas pu être ouvert.
#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    /// Adresse mal formée : à corriger par l'utilisateur.
    #[error("{0}")]
    Address(String),
    /// Serveur injoignable, ou qui n'est pas JDR Tool.
    #[error("{0}")]
    Check(String),
    #[error("enregistrement de la liste des serveurs impossible : {0}")]
    Io(#[from] std::io::Error),
}

/// Serveurs ouverts depuis ce poste.
#[derive(Debug)]
pub struct Servers {
    path: PathBuf,
    /// Adresse de l'application elle-même, qu'on ne s'ouvre pas.
    home: String,
    client: reqwest::Client,
    saved: Mutex<Saved>,
}

impl Servers {
    pub fn new(data_dir: PathBuf, home: String) -> Self {
        Self::with_roots(data_dir, home, webpki_roots())
    }

    fn with_roots(data_dir: PathBuf, home: String, roots: RootCertStore) -> Self {
        let path = data_dir.join(SERVERS_FILE);
        let saved = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            path,
            home,
            client: client(roots),
            saved: Mutex::new(saved),
        }
    }

    pub async fn list(&self) -> Vec<KnownServer> {
        self.saved.lock().await.servers.clone()
    }

    /// Vérifie l'adresse puis l'enregistre en tête de liste.
    pub async fn add(&self, address: &str) -> Result<KnownServer, ServerError> {
        let url = parse_address(address).map_err(ServerError::Address)?;
        if origin(&url) == self.home.trim_end_matches('/') {
            return Err(ServerError::Address(
                "C'est l'adresse de cette application-ci : indiquez celle du serveur de votre MJ."
                    .into(),
            ));
        }
        let (url, health) = check(&self.client, url).await?;

        let mut saved = self.saved.lock().await;
        saved.servers.retain(|server| server.url != url);
        saved.next_id += 1;
        let server = KnownServer {
            id: saved.next_id,
            url,
            version: health.version,
        };
        saved.servers.insert(0, server.clone());
        saved.servers.truncate(SERVERS_MAX);
        self.save(&saved)?;
        Ok(server)
    }

    /// Oublie un serveur ; faux s'il n'était pas dans la liste.
    pub async fn remove(&self, id: u32) -> Result<bool, ServerError> {
        let mut saved = self.saved.lock().await;
        let before = saved.servers.len();
        saved.servers.retain(|server| server.id != id);
        if saved.servers.len() == before {
            return Ok(false);
        }
        self.save(&saved)?;
        Ok(true)
    }

    fn save(&self, saved: &Saved) -> std::io::Result<()> {
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec_pretty(saved).map_err(std::io::Error::other)?,
        )?;
        std::fs::rename(&tmp, &self.path)
    }
}

/// Autorités reconnues : celles de Mozilla, comme la plupart des navigateurs.
fn webpki_roots() -> RootCertStore {
    RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    }
}

fn client(roots: RootCertStore) -> reqwest::Client {
    let tls = ClientConfig::builder_with_provider(crate::tls::provider())
        .with_safe_default_protocol_versions()
        .expect("versions de TLS par défaut")
        .with_root_certificates(roots)
        .with_no_client_auth();
    reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        .timeout(CHECK_TIMEOUT)
        // Un serveur lancé avec `--http-redirect` renvoie de HTTP vers HTTPS.
        .redirect(Policy::limited(3))
        .user_agent(concat!("JDR Tool/", env!("CARGO_PKG_VERSION")))
        .build()
        .expect("client HTTP")
}

/// Adresse saisie → origine du serveur. Sans protocole, HTTPS est supposé :
/// `jdr.exemple.fr` devient `https://jdr.exemple.fr`.
pub fn parse_address(input: &str) -> Result<Url, String> {
    let input = input.trim();
    if input.is_empty() {
        return Err("Indiquez l'adresse du serveur, par exemple https://jdr.exemple.fr.".into());
    }
    if input
        .get(..5)
        .is_some_and(|start| start.eq_ignore_ascii_case("jdr1-"))
    {
        return Err("Ceci est un code d'invitation, pas une adresse de serveur.".into());
    }
    let with_scheme = if input.contains("://") {
        input.to_owned()
    } else {
        format!("https://{input}")
    };
    let invalid = || format!("Adresse invalide : « {input} ». Exemple : https://jdr.exemple.fr");
    let url = Url::parse(&with_scheme).map_err(|_| invalid())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("Seules les adresses en http:// ou https:// sont acceptées.".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("L'adresse ne doit pas contenir d'identifiant ni de mot de passe.".into());
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err(invalid());
    }
    Ok(url)
}

/// `https://jdr.exemple.fr` (sans chemin ni barre finale, port par défaut omis).
fn origin(url: &Url) -> String {
    url.origin().ascii_serialization()
}

/// Interroge `/api/health` : renvoie l'origine finale (après une éventuelle
/// redirection vers HTTPS) et ce que le serveur annonce.
async fn check(client: &reqwest::Client, url: Url) -> Result<(String, Health), ServerError> {
    let target = url
        .join(jdr_shared::routes::HEALTH)
        .map_err(|_| ServerError::Address(format!("Adresse invalide : « {} ».", origin(&url))))?;
    let unreachable = |why: String| {
        ServerError::Check(format!(
            "{} est injoignable : {why}. Vérifiez l'adresse et que le serveur est démarré.",
            origin(&url)
        ))
    };
    let mut response = client
        .get(target)
        .send()
        .await
        .map_err(|error| unreachable(describe(&error)))?;
    let final_origin = origin(response.url());
    let not_jdr = || {
        ServerError::Check(format!(
            "{final_origin} répond, mais ce n'est pas un serveur JDR Tool."
        ))
    };
    if !response.status().is_success() {
        return Err(not_jdr());
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| unreachable(describe(&error)))?
    {
        body.extend_from_slice(&chunk);
        if body.len() > HEALTH_MAX_BYTES {
            return Err(not_jdr());
        }
    }
    let health: Health = serde_json::from_slice(&body).map_err(|_| not_jdr())?;
    if health.name != "JDR Tool" {
        return Err(not_jdr());
    }
    Ok((final_origin, health))
}

/// Cause lisible d'un échec de connexion.
fn describe(error: &reqwest::Error) -> String {
    if let Some(tls) = find_tls_error(error) {
        return match tls {
            rustls::Error::InvalidCertificate(why) => {
                format!(
                    "son certificat HTTPS n'est pas reconnu ({})",
                    certificate_problem(why)
                )
            }
            _ => "la connexion chiffrée a échoué".into(),
        };
    }
    if error.is_timeout() {
        "il ne répond pas (délai dépassé)".into()
    } else if error.is_redirect() {
        "trop de redirections".into()
    } else if error.is_connect() {
        "connexion impossible".into()
    } else {
        "échange interrompu".into()
    }
}

fn certificate_problem(error: &rustls::CertificateError) -> &'static str {
    use rustls::CertificateError as E;
    match error {
        E::UnknownIssuer => "autorité inconnue ; certificat auto-signé ?",
        E::Expired | E::ExpiredContext { .. } => "certificat expiré",
        E::NotValidYet | E::NotValidYetContext { .. } => "certificat pas encore valable",
        E::NotValidForName | E::NotValidForNameContext { .. } => {
            "certificat établi pour un autre nom"
        }
        E::Revoked => "certificat révoqué",
        _ => "certificat invalide",
    }
}

/// Erreur TLS à l'origine de l'échec, s'il y en a une. Elle arrive enveloppée
/// dans des `io::Error`, dont `source()` saute l'erreur enveloppée : on y
/// descend par `get_ref()`.
fn find_tls_error<'a>(error: &'a (dyn std::error::Error + 'static)) -> Option<&'a rustls::Error> {
    if let Some(tls) = error.downcast_ref::<rustls::Error>() {
        return Some(tls);
    }
    if let Some(inner) = error
        .downcast_ref::<std::io::Error>()
        .and_then(std::io::Error::get_ref)
        && let Some(tls) = find_tls_error(inner)
    {
        return Some(tls);
    }
    error.source().and_then(find_tls_error)
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, SocketAddr};
    use std::path::Path;

    use rustls::pki_types::CertificateDer;

    use super::*;
    use crate::{ServerConfig, Tls};

    /// Autorité de test et certificat de `localhost` signé par elle, écrits
    /// dans `dir` : renvoie l'autorité, à faire reconnaître par le client.
    fn authority_and_certificate(dir: &Path) -> CertificateDer<'static> {
        let ca_key = rcgen::KeyPair::generate().unwrap();
        let mut ca = rcgen::CertificateParams::new(Vec::<String>::new()).unwrap();
        ca.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        ca.key_usages = vec![
            rcgen::KeyUsagePurpose::KeyCertSign,
            rcgen::KeyUsagePurpose::CrlSign,
        ];
        let ca_certificate = ca.self_signed(&ca_key).unwrap();
        let key = rcgen::KeyPair::generate().unwrap();
        let leaf = rcgen::CertificateParams::new(vec!["localhost".to_owned()])
            .unwrap()
            .signed_by(&key, &rcgen::Issuer::from_params(&ca, &ca_key))
            .unwrap();
        std::fs::write(dir.join("cert.pem"), leaf.pem()).unwrap();
        std::fs::write(dir.join("key.pem"), key.serialize_pem()).unwrap();
        ca_certificate.der().clone()
    }

    #[tokio::test]
    async fn an_https_server_is_checked_and_remembered() {
        let vps = tempfile::tempdir().unwrap();
        let authority = authority_and_certificate(vps.path());
        let running = crate::start(ServerConfig {
            bind: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            data_dir: vps.path().to_owned(),
            database_url: None,
            local_gm_login: false,
            share_ip: Ipv4Addr::LOCALHOST.into(),
            tls: Tls::Files {
                certificate: vps.path().join("cert.pem"),
                key: vps.path().join("key.pem"),
            },
            redirect_http: Some(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))),
        })
        .await
        .unwrap();
        let https_port = running.addr().port();
        let http_port = running.redirect_addr().unwrap().port();

        let app = tempfile::tempdir().unwrap();
        let mut roots = RootCertStore::empty();
        roots.add(authority).unwrap();
        let home = "http://127.0.0.1:17878".to_owned();
        let servers = Servers::with_roots(app.path().to_owned(), home.clone(), roots);

        // Adresse saisie sans protocole : HTTPS.
        let first = servers
            .add(&format!("localhost:{https_port}"))
            .await
            .unwrap();
        assert_eq!(first.url, format!("https://localhost:{https_port}"));
        assert_eq!(first.version, env!("CARGO_PKG_VERSION"));

        // En HTTP, la redirection du serveur mène à HTTPS : c'est l'adresse
        // en HTTPS qui est gardée, une seule fois.
        let again = servers
            .add(&format!("http://localhost:{http_port}/joueur"))
            .await
            .unwrap();
        assert_eq!(again.url, first.url);
        assert_ne!(again.id, first.id);
        assert_eq!(servers.list().await, vec![again.clone()]);

        // La liste survit au redémarrage de l'application.
        let reopened = Servers::new(app.path().to_owned(), home);
        assert_eq!(reopened.list().await, vec![again.clone()]);
        // Sans l'autorité de test, le certificat n'est pas reconnu.
        let refused = reopened
            .add(&format!("https://localhost:{https_port}"))
            .await
            .unwrap_err()
            .to_string();
        assert!(
            refused.contains("certificat HTTPS n'est pas reconnu"),
            "{refused}"
        );

        assert!(reopened.remove(again.id).await.unwrap());
        assert!(!reopened.remove(again.id).await.unwrap());
        assert!(
            Servers::new(app.path().to_owned(), String::new())
                .list()
                .await
                .is_empty()
        );
        running.stop().await;
    }

    #[test]
    fn addresses_are_normalized() {
        let ok = |input: &str| origin(&parse_address(input).unwrap());
        assert_eq!(ok("jdr.exemple.fr"), "https://jdr.exemple.fr");
        assert_eq!(
            ok("  https://JDR.exemple.fr/joueur?x=1 "),
            "https://jdr.exemple.fr"
        );
        assert_eq!(ok("https://jdr.exemple.fr:443"), "https://jdr.exemple.fr");
        assert_eq!(ok("http://192.168.1.20:7878/"), "http://192.168.1.20:7878");
        assert_eq!(ok("192.168.1.20:7878"), "https://192.168.1.20:7878");
        assert_eq!(ok("[::1]:7878"), "https://[::1]:7878");
        assert_eq!(
            ok("https://jdr.éxemple.fr"),
            "https://jdr.xn--xemple-9ua.fr"
        );
        for bad in [
            "",
            "   ",
            "jdr1-abcdef",
            "JDR1-abcdef",
            "ftp://jdr.exemple.fr",
            "https://moi:secret@jdr.exemple.fr",
            "https://",
            "https:// espace.fr",
            "file:///etc/passwd",
        ] {
            assert!(parse_address(bad).is_err(), "{bad:?} devrait être refusée");
        }
    }
}
