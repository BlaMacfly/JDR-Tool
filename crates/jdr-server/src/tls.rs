//! Chiffrement des échanges (HTTPS), intégré au serveur.
//!
//! Deux façons d'obtenir un certificat :
//!
//! - [`Tls::Files`] : un certificat et sa clé au format PEM, fournis par le
//!   MJ (Let's Encrypt par `certbot`, autorité interne…). Les fichiers sont
//!   surveillés : un certificat renouvelé est pris en compte sans redémarrer.
//! - [`Tls::Acme`] : le serveur obtient lui-même un certificat auprès de
//!   Let's Encrypt (protocole ACME, validation `tls-alpn-01` sur le port 443)
//!   et le renouvelle avant son expiration. Le compte et les certificats sont
//!   gardés dans le dossier `acme` du dossier de données.
//!
//! Servies en HTTPS, les réponses portent des cookies `Secure` et l'en-tête
//! `Strict-Transport-Security`. Une écoute HTTP facultative renvoie vers
//! l'adresse HTTPS ([`redirect_router`]).

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use axum::Router;
use axum::http::header::{HOST, LOCATION, SET_COOKIE, STRICT_TRANSPORT_SECURITY};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum_server::tls_rustls::RustlsConfig;
use futures_util::StreamExt;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls_acme::caches::DirCache;
use rustls_acme::{AcmeConfig, EventOk};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::guard::host_without_port;

/// Annuaire ACME de Let's Encrypt (certificats reconnus par les navigateurs).
pub const LETS_ENCRYPT: &str = "https://acme-v02.api.letsencrypt.org/directory";
/// Annuaire d'essai de Let's Encrypt : limites plus larges, certificats non
/// reconnus par les navigateurs. Pour vérifier une installation.
pub const LETS_ENCRYPT_STAGING: &str = "https://acme-staging-v02.api.letsencrypt.org/directory";

/// Sous-dossier du dossier de données où sont gardés le compte ACME et les
/// certificats obtenus.
pub const ACME_DIR: &str = "acme";

/// Fréquence à laquelle les fichiers d'un certificat fourni sont surveillés.
pub(crate) const FILES_CHECK_EVERY: Duration = Duration::from_secs(10 * 60);

/// En-dessous de ce nombre de jours avant l'expiration, le journal avertit.
const EXPIRY_WARNING_DAYS: i64 = 14;

/// Durée de `Strict-Transport-Security` : un an, la valeur recommandée.
const HSTS: &str = "max-age=31536000";

/// Chiffrement des échanges.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Tls {
    /// HTTP simple : machine locale, réseau de confiance, ou relais HTTPS
    /// placé devant le serveur.
    #[default]
    None,
    /// Certificat et clé fournis (fichiers PEM), relus quand ils changent.
    Files {
        /// Certificat, suivi des certificats intermédiaires (`fullchain.pem`).
        certificate: PathBuf,
        /// Clé privée (PKCS #8, PKCS #1 ou SEC1).
        key: PathBuf,
    },
    /// Certificat obtenu et renouvelé automatiquement.
    Acme(Acme),
}

impl Tls {
    pub fn is_enabled(&self) -> bool {
        !matches!(self, Tls::None)
    }
}

/// Réglages du certificat automatique.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Acme {
    /// Noms de domaine du serveur (`jdr.exemple.fr`) ; chacun doit mener à
    /// cette machine, port 443.
    pub domains: Vec<String>,
    /// Adresse électronique transmise à l'autorité, qui s'en sert pour
    /// prévenir d'un problème de renouvellement. Facultative.
    pub contact: Option<String>,
    /// Annuaire ACME : [`LETS_ENCRYPT`] en temps normal.
    pub directory: String,
    /// Certificat racine (PEM) de l'annuaire, quand celui-ci n'est pas
    /// reconnu publiquement (autorité ACME interne). Il remplace alors les
    /// autorités publiques pour joindre l'annuaire.
    pub directory_ca: Option<PathBuf>,
}

#[derive(Debug, thiserror::Error)]
pub enum TlsError {
    #[error("lecture de {path} impossible : {source}")]
    Read { path: PathBuf, source: io::Error },
    #[error("aucun certificat lisible dans {0} (format PEM attendu : -----BEGIN CERTIFICATE-----)")]
    NoCertificate(PathBuf),
    #[error(
        "aucune clé privée lisible dans {0} (format PEM attendu : -----BEGIN PRIVATE KEY-----)"
    )]
    NoKey(PathBuf),
    #[error("la clé privée ne correspond pas au certificat")]
    KeyMismatch,
    #[error("certificat ou clé refusés : {0}")]
    Rejected(rustls::Error),
    #[error("nom de domaine invalide : « {0} »")]
    Domain(String),
    #[error("indiquez au moins un nom de domaine pour le certificat automatique")]
    NoDomain,
    #[error("adresse électronique invalide : « {0} »")]
    Contact(String),
    #[error("impossible de préparer le dossier {path} : {source}")]
    CacheDir { path: PathBuf, source: io::Error },
}

/// Fournisseur cryptographique *ring*, déjà employé par la connexion à
/// distance (iroh). rustls 0.23.48 le déclare déprécié faute d'échange de clés
/// post-quantique ; l'autre fournisseur (aws-lc-rs) demande CMake et NASM pour
/// compiler sur chaque plateforme, Android compris. TLS 1.3 avec X25519 reste
/// sûr contre les attaques actuelles ; à revoir quand *ring* ou un fournisseur
/// en Rust pur proposera ML-KEM.
#[allow(deprecated)]
pub(crate) fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

fn rejected(error: rustls::Error) -> TlsError {
    match error {
        rustls::Error::InconsistentKeys(_) => TlsError::KeyMismatch,
        error => TlsError::Rejected(error),
    }
}

fn read(path: &Path) -> Result<Vec<u8>, TlsError> {
    std::fs::read(path).map_err(|source| TlsError::Read {
        path: path.to_owned(),
        source,
    })
}

fn read_certificates(path: &Path) -> Result<Vec<CertificateDer<'static>>, TlsError> {
    let bytes = read(path)?;
    let chain = CertificateDer::pem_slice_iter(&bytes)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| TlsError::NoCertificate(path.to_owned()))?;
    if chain.is_empty() {
        return Err(TlsError::NoCertificate(path.to_owned()));
    }
    Ok(chain)
}

fn read_key(path: &Path) -> Result<PrivateKeyDer<'static>, TlsError> {
    PrivateKeyDer::from_pem_slice(&read(path)?).map_err(|_| TlsError::NoKey(path.to_owned()))
}

/// Seuls HTTP/1.1 est annoncé : le canal temps réel (WebSocket) n'a pas à
/// passer par HTTP/2.
fn http1_only(mut config: rustls::ServerConfig) -> Arc<rustls::ServerConfig> {
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Arc::new(config)
}

/// Charge un certificat et sa clé, et vérifie qu'ils vont ensemble.
fn load_files(certificate: &Path, key: &Path) -> Result<Arc<rustls::ServerConfig>, TlsError> {
    let chain = read_certificates(certificate)?;
    let key = read_key(key)?;
    report_expiry(&chain[0]);
    let config = rustls::ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(rejected)?
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .map_err(rejected)?;
    Ok(http1_only(config))
}

/// Inscrit au journal la date d'expiration du certificat, avec un
/// avertissement quand elle approche ou est passée.
fn report_expiry(certificate: &CertificateDer<'_>) {
    let Ok((_, parsed)) = x509_parser::parse_x509_certificate(certificate) else {
        return;
    };
    let not_after = parsed.validity().not_after.timestamp();
    let Some(expiry) = chrono::DateTime::from_timestamp(not_after, 0) else {
        return;
    };
    let days = (expiry - chrono::Utc::now()).num_days();
    let date = expiry.format("%d/%m/%Y");
    if days < 0 {
        tracing::error!("le certificat HTTPS a expiré le {date} : les navigateurs le refusent");
    } else if days < EXPIRY_WARNING_DAYS {
        tracing::warn!("le certificat HTTPS expire le {date}, dans {days} jours : renouvelez-le");
    } else {
        tracing::info!("certificat HTTPS valable jusqu'au {date}");
    }
}

fn modified(certificate: &Path, key: &Path) -> (Option<SystemTime>, Option<SystemTime>) {
    let time = |path: &Path| {
        std::fs::metadata(path)
            .and_then(|meta| meta.modified())
            .ok()
    };
    (time(certificate), time(key))
}

/// Recharge le certificat quand l'un des deux fichiers change. Un certificat
/// refusé (clé pas encore remplacée, par exemple) laisse l'ancien en service ;
/// il est réessayé au changement suivant.
async fn watch_files(config: RustlsConfig, certificate: PathBuf, key: PathBuf, every: Duration) {
    let mut seen = modified(&certificate, &key);
    let mut ticker = tokio::time::interval(every);
    ticker.tick().await;
    loop {
        ticker.tick().await;
        let now = modified(&certificate, &key);
        if now == seen {
            continue;
        }
        seen = now;
        match load_files(&certificate, &key) {
            Ok(new) => {
                config.reload_from_config(new);
                tracing::info!("certificat HTTPS rechargé");
            }
            Err(error) => {
                tracing::warn!(
                    "nouveau certificat HTTPS refusé, l'ancien reste en service : {error}"
                );
            }
        }
    }
}

fn check_domain(domain: &str) -> Result<String, TlsError> {
    let domain = domain.trim().trim_end_matches('.').to_ascii_lowercase();
    let label_ok = |label: &str| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    };
    let valid = domain.len() <= 253
        && domain.contains('.')
        && domain.split('.').all(label_ok)
        && domain.parse::<std::net::IpAddr>().is_err();
    if valid {
        Ok(domain)
    } else {
        Err(TlsError::Domain(domain))
    }
}

fn check_contact(contact: &str) -> Result<String, TlsError> {
    let contact = contact.trim();
    let valid = contact
        .split_once('@')
        .is_some_and(|(user, host)| !user.is_empty() && host.contains('.'))
        && !contact.contains([' ', ',', '<', '>', '?']);
    if valid {
        Ok(contact.to_owned())
    } else {
        Err(TlsError::Contact(contact.to_owned()))
    }
}

/// Le dossier `acme` contient des clés privées : il n'est lisible que par
/// le compte qui exécute le serveur.
fn prepare_cache_dir(path: &Path) -> Result<(), TlsError> {
    let error = |source| TlsError::CacheDir {
        path: path.to_owned(),
        source,
    };
    std::fs::create_dir_all(path).map_err(error)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).map_err(error)?;
    }
    Ok(())
}

/// Chiffrement prêt à servir, avec la tâche qui le tient à jour.
pub(crate) enum Encryption {
    Files(RustlsConfig),
    Acme(rustls_acme::axum::AxumAcceptor),
}

pub(crate) struct Prepared {
    pub(crate) encryption: Encryption,
    /// Surveillance des fichiers ou renouvellement automatique.
    pub(crate) upkeep: JoinHandle<()>,
    /// Noms de domaine du certificat automatique (vide sinon).
    pub(crate) domains: Vec<String>,
}

/// Prépare le chiffrement demandé : `None` pour du HTTP simple.
pub(crate) fn prepare(tls: &Tls, data_dir: &Path) -> Result<Option<Prepared>, TlsError> {
    match tls {
        Tls::None => Ok(None),
        Tls::Files { certificate, key } => {
            let config = RustlsConfig::from_config(load_files(certificate, key)?);
            let upkeep = tokio::spawn(watch_files(
                config.clone(),
                certificate.clone(),
                key.clone(),
                FILES_CHECK_EVERY,
            ));
            Ok(Some(Prepared {
                encryption: Encryption::Files(config),
                upkeep,
                domains: Vec::new(),
            }))
        }
        Tls::Acme(acme) => prepare_acme(acme, data_dir).map(Some),
    }
}

fn prepare_acme(acme: &Acme, data_dir: &Path) -> Result<Prepared, TlsError> {
    let domains = acme
        .domains
        .iter()
        .map(|domain| check_domain(domain))
        .collect::<Result<Vec<_>, _>>()?;
    if domains.is_empty() {
        return Err(TlsError::NoDomain);
    }
    let contact = acme.contact.as_deref().map(check_contact).transpose()?;
    let cache = data_dir.join(ACME_DIR);
    prepare_cache_dir(&cache)?;

    let config = match &acme.directory_ca {
        None => AcmeConfig::new_with_provider(&domains, provider()),
        Some(path) => {
            let mut roots = rustls::RootCertStore::empty();
            for certificate in read_certificates(path)? {
                roots.add(certificate).map_err(TlsError::Rejected)?;
            }
            let client = rustls::ClientConfig::builder_with_provider(provider())
                .with_safe_default_protocol_versions()
                .map_err(TlsError::Rejected)?
                .with_root_certificates(roots)
                .with_no_client_auth();
            AcmeConfig::new_with_client_config(&domains, Arc::new(client))
        }
    };
    let mut state = config
        .contact(contact.map(|contact| format!("mailto:{contact}")))
        .directory(&acme.directory)
        .cache(DirCache::new(cache))
        .state();
    let server = rustls::ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(TlsError::Rejected)?
        .with_no_client_auth()
        .with_cert_resolver(state.resolver());
    let acceptor = state.axum_acceptor(http1_only(server));

    let upkeep = tokio::spawn(async move {
        while let Some(event) = state.next().await {
            match event {
                Ok(EventOk::DeployedCachedCert) => {
                    tracing::info!("certificat HTTPS repris du dossier acme");
                }
                Ok(EventOk::DeployedNewCert) => {
                    tracing::info!("nouveau certificat HTTPS obtenu");
                }
                Ok(EventOk::CertCacheStore | EventOk::AccountCacheStore) => {}
                Err(error) => {
                    tracing::warn!(
                        "certificat HTTPS automatique : échec, nouvel essai plus tard ({error})"
                    );
                }
            }
        }
    });
    Ok(Prepared {
        encryption: Encryption::Acme(acceptor),
        upkeep,
        domains,
    })
}

type Served = Pin<Box<dyn Future<Output = io::Result<()>> + Send>>;

/// Sert `app` en HTTPS sur `listener` jusqu'au signal `shutdown`.
pub(crate) fn serve(
    listener: TcpListener,
    app: Router,
    encryption: Encryption,
    shutdown: oneshot::Receiver<()>,
) -> io::Result<Served> {
    let app = app
        .layer(axum::middleware::map_response(secure_response))
        .into_make_service_with_connect_info::<SocketAddr>();
    let handle = axum_server::Handle::new();
    tokio::spawn({
        let handle = handle.clone();
        async move {
            let _ = shutdown.await;
            handle.graceful_shutdown(None);
        }
    });
    let server = axum_server::from_tcp(listener.into_std()?)?.handle(handle);
    Ok(match encryption {
        Encryption::Files(config) => Box::pin(
            server
                .acceptor(axum_server::tls_rustls::RustlsAcceptor::new(config))
                .serve(app),
        ),
        Encryption::Acme(acceptor) => Box::pin(server.acceptor(acceptor).serve(app)),
    })
}

/// Réponse servie en HTTPS : cookies réservés à HTTPS (`Secure`) et
/// consigne au navigateur de ne plus employer que HTTPS pour ce nom.
async fn secure_response(mut response: Response) -> Response {
    let headers = response.headers_mut();
    let cookies: Vec<HeaderValue> = headers
        .get_all(SET_COOKIE)
        .iter()
        .map(|cookie| {
            let mut secure = cookie.as_bytes().to_vec();
            secure.extend_from_slice(b"; Secure");
            HeaderValue::from_bytes(&secure).unwrap_or_else(|_| cookie.clone())
        })
        .collect();
    if !cookies.is_empty() {
        headers.remove(SET_COOKIE);
        for cookie in cookies {
            headers.append(SET_COOKIE, cookie);
        }
    }
    headers.insert(STRICT_TRANSPORT_SECURITY, HeaderValue::from_static(HSTS));
    response
}

/// Adresse HTTPS d'un serveur : `https://nom` (port omis s'il vaut 443).
pub(crate) fn https_url(host: &str, port: u16) -> String {
    let host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    if port == 443 {
        format!("https://{host}")
    } else {
        format!("https://{host}:{port}")
    }
}

/// Écoute HTTP qui renvoie chaque requête vers la même adresse en HTTPS.
///
/// Le nom de destination est celui que le navigateur a demandé ; avec un
/// certificat automatique, un nom qui n'en fait pas partie est remplacé par
/// le premier domaine du certificat.
pub(crate) fn redirect_router(https_port: u16, domains: Vec<String>) -> Router {
    Router::new().fallback(move |headers: HeaderMap, uri: Uri| {
        let domains = domains.clone();
        async move {
            let requested = headers
                .get(HOST)
                .and_then(|host| host.to_str().ok())
                .map(host_without_port)
                .filter(|host| is_plain_host(host));
            let host = match (requested, domains.first()) {
                (Some(host), Some(first)) => domains
                    .iter()
                    .find(|domain| domain.eq_ignore_ascii_case(host))
                    .unwrap_or(first)
                    .clone(),
                (Some(host), None) => host.to_owned(),
                (None, Some(first)) => first.clone(),
                (None, None) => {
                    return (
                        StatusCode::BAD_REQUEST,
                        "Ce serveur n'accepte que HTTPS : utilisez une adresse en https://.",
                    )
                        .into_response();
                }
            };
            let path = uri.path_and_query().map_or("/", |path| path.as_str());
            let target = format!("{}{path}", https_url(&host, https_port));
            match HeaderValue::from_str(&target) {
                Ok(location) => {
                    (StatusCode::PERMANENT_REDIRECT, [(LOCATION, location)]).into_response()
                }
                Err(_) => StatusCode::BAD_REQUEST.into_response(),
            }
        }
    })
}

/// Nom d'hôte ou adresse IP sans caractère qui permettrait de détourner la
/// redirection vers un autre serveur.
fn is_plain_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b':'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domains_are_checked() {
        assert_eq!(check_domain(" JDR.Exemple.fr. ").unwrap(), "jdr.exemple.fr");
        for bad in [
            "",
            "localhost",
            "1.2.3.4",
            "-a.fr",
            "a..fr",
            "a_b.fr",
            "a.fr/x",
        ] {
            assert!(check_domain(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn contacts_are_checked() {
        assert!(check_contact("mj@exemple.fr").is_ok());
        for bad in ["", "mj", "@exemple.fr", "mj@local", "a@b.fr, c@d.fr"] {
            assert!(check_contact(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn https_urls_omit_the_default_port() {
        assert_eq!(https_url("jdr.exemple.fr", 443), "https://jdr.exemple.fr");
        assert_eq!(
            https_url("jdr.exemple.fr", 8443),
            "https://jdr.exemple.fr:8443"
        );
        assert_eq!(https_url("::1", 8443), "https://[::1]:8443");
    }

    fn generated() -> (String, String) {
        let generated = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
        (generated.cert.pem(), generated.signing_key.serialize_pem())
    }

    #[tokio::test]
    async fn renewed_certificates_are_reloaded_once_complete() {
        let dir = tempfile::tempdir().unwrap();
        let certificate = dir.path().join("fullchain.pem");
        let key = dir.path().join("privkey.pem");
        let (first_certificate, first_key) = generated();
        std::fs::write(&certificate, first_certificate).unwrap();
        std::fs::write(&key, first_key).unwrap();
        let config = RustlsConfig::from_config(load_files(&certificate, &key).unwrap());
        let first = config.get_inner();
        let watcher = tokio::spawn(watch_files(
            config.clone(),
            certificate.clone(),
            key.clone(),
            Duration::from_millis(20),
        ));
        tokio::time::sleep(Duration::from_millis(60)).await;

        // Le certificat est remplacé avant la clé : le couple ne va pas
        // ensemble, l'ancien certificat reste en service.
        let (second_certificate, second_key) = generated();
        std::fs::write(&certificate, second_certificate).unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(Arc::ptr_eq(&first, &config.get_inner()));

        // La clé suit : le nouveau certificat est servi.
        std::fs::write(&key, second_key).unwrap();
        let reloaded = async {
            while Arc::ptr_eq(&first, &config.get_inner()) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(5), reloaded)
            .await
            .expect("certificat non rechargé");
        watcher.abort();
    }

    #[test]
    fn redirect_hosts_are_plain_names() {
        assert!(is_plain_host("jdr.exemple.fr"));
        assert!(is_plain_host("::1"));
        for bad in ["", "evil.fr/x", "a@b", "a b", "x?y"] {
            assert!(!is_plain_host(bad), "{bad}");
        }
    }
}
