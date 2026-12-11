//! Tests du chiffrement intégré (HTTPS) : vraies connexions TLS sur la
//! machine locale, avec des certificats créés pour l'occasion.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use jdr_server::{ServerConfig, StartError, Tls};
use rustls::pki_types::{CertificateDer, ServerName, pem::PemObject};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const LOCAL: std::net::IpAddr = std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);

/// Certificat auto-signé pour `localhost`, écrit dans `dir` : renvoie les
/// chemins du certificat et de la clé, et le certificat en PEM.
fn new_certificate(dir: &Path, name: &str) -> (PathBuf, PathBuf, String) {
    let generated = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
    let pem = generated.cert.pem();
    let certificate = dir.join(format!("{name}-cert.pem"));
    let key = dir.join(format!("{name}-key.pem"));
    std::fs::write(&certificate, &pem).unwrap();
    std::fs::write(&key, generated.signing_key.serialize_pem()).unwrap();
    (certificate, key, pem)
}

fn config(data_dir: &Path, tls: Tls) -> ServerConfig {
    ServerConfig {
        bind: SocketAddr::new(LOCAL, 0),
        data_dir: data_dir.to_owned(),
        database_url: None,
        local_gm_login: true,
        share_ip: LOCAL,
        tls,
        redirect_http: None,
    }
}

/// Connexion TLS qui ne fait confiance qu'au certificat `trusted`.
async fn tls_connect(
    addr: SocketAddr,
    trusted: &str,
) -> tokio_rustls::client::TlsStream<TcpStream> {
    let mut roots = rustls::RootCertStore::empty();
    for certificate in CertificateDer::pem_slice_iter(trusted.as_bytes()) {
        roots.add(certificate.unwrap()).unwrap();
    }
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let client = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let connector = tokio_rustls::TlsConnector::from(Arc::new(client));
    let tcp = TcpStream::connect(addr).await.unwrap();
    let name = ServerName::try_from("localhost").unwrap();
    connector.connect(name, tcp).await.unwrap()
}

/// Envoie une requête HTTP/1.1 en HTTPS et renvoie la réponse brute.
async fn https(addr: SocketAddr, trusted: &str, request: &str) -> String {
    let mut stream = tls_connect(addr, trusted).await;
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = Vec::new();
    // Le serveur peut fermer sans `close_notify` après `Connection: close`.
    let _ = stream.read_to_end(&mut response).await;
    String::from_utf8_lossy(&response).into_owned()
}

fn get(path: &str, cookie: &str) -> String {
    format!(
        "GET {path} HTTP/1.1\r\nHost: localhost\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n"
    )
}

fn post(path: &str, body: &str) -> String {
    format!(
        "POST {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn header<'a>(response: &'a str, name: &str) -> Vec<&'a str> {
    response
        .lines()
        .take_while(|line| !line.is_empty())
        .filter_map(|line| {
            let (key, value) = line.split_once(": ")?;
            key.eq_ignore_ascii_case(name).then_some(value)
        })
        .collect()
}

#[tokio::test]
async fn serves_over_https_with_secure_cookies() {
    let dir = tempfile::tempdir().unwrap();
    let (certificate, key, pem) = new_certificate(dir.path(), "serveur");
    let data_dir = dir.path().join("donnees");
    let server = jdr_server::start(config(&data_dir, Tls::Files { certificate, key }))
        .await
        .unwrap();
    let addr = server.addr();
    assert_eq!(server.url(), format!("https://127.0.0.1:{}", addr.port()));

    let health = https(addr, &pem, &get("/api/health", "")).await;
    assert!(health.starts_with("HTTP/1.1 200"), "{health}");
    assert_eq!(
        header(&health, "strict-transport-security"),
        ["max-age=31536000"]
    );

    // Le cookie de session n'est envoyé par le navigateur qu'en HTTPS.
    let login = https(addr, &pem, &post("/api/auth/gm/local", "{}")).await;
    assert!(login.starts_with("HTTP/1.1 200"), "{login}");
    let cookies = header(&login, "set-cookie");
    assert_eq!(cookies.len(), 1, "{login}");
    assert!(cookies[0].ends_with("; Secure"), "{}", cookies[0]);
    assert!(cookies[0].contains("HttpOnly"), "{}", cookies[0]);

    let session = cookies[0].split(';').next().unwrap();
    let campaigns = https(addr, &pem, &get("/api/campaigns", session)).await;
    assert!(campaigns.starts_with("HTTP/1.1 200"), "{campaigns}");

    // Un client qui parle HTTP en clair sur le port HTTPS n'obtient rien.
    let mut plain = TcpStream::connect(addr).await.unwrap();
    plain
        .write_all(get("/api/health", "").as_bytes())
        .await
        .unwrap();
    let mut answer = Vec::new();
    let _ = plain.read_to_end(&mut answer).await;
    assert!(
        !String::from_utf8_lossy(&answer).contains("200 OK"),
        "réponse en clair : {answer:?}"
    );

    server.stop().await;
}

/// Le canal temps réel (WebSocket) passe lui aussi en HTTPS (`wss://`).
#[tokio::test(flavor = "multi_thread")]
async fn the_live_channel_works_over_https() {
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::Message;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    let dir = tempfile::tempdir().unwrap();
    let (certificate, key, pem) = new_certificate(dir.path(), "serveur");
    let server = jdr_server::start(config(
        &dir.path().join("donnees"),
        Tls::Files { certificate, key },
    ))
    .await
    .unwrap();
    let addr = server.addr();

    let login = https(addr, &pem, &post("/api/auth/gm/local", "{}")).await;
    let session = header(&login, "set-cookie")[0]
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    let with_cookie =
        |request: String| request.replacen("\r\n", &format!("\r\nCookie: {session}\r\n"), 1);
    let created = https(
        addr,
        &pem,
        &with_cookie(post("/api/campaigns", r#"{"name":"Les Brumes"}"#)),
    )
    .await;
    assert!(created.starts_with("HTTP/1.1 201"), "{created}");
    let body = created.split("\r\n\r\n").nth(1).unwrap();
    let campaign: serde_json::Value = serde_json::from_str(body).unwrap();
    let id = campaign["id"].as_str().unwrap();

    let mut request = format!("wss://localhost:{}/api/campaigns/{id}/live", addr.port())
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("cookie", session.parse().unwrap());
    let (mut live, _) = tokio_tungstenite::client_async(request, tls_connect(addr, &pem).await)
        .await
        .expect("canal temps réel refusé en HTTPS");
    let mut next = async || loop {
        let message = tokio::time::timeout(std::time::Duration::from_secs(5), live.next())
            .await
            .expect("aucun message en 5 s");
        if let Some(Ok(Message::Text(text))) = message {
            return serde_json::from_str::<serde_json::Value>(&text).unwrap();
        }
    };
    assert_eq!(next().await["type"], "hello");

    let written = https(
        addr,
        &pem,
        &with_cookie(post(
            &format!("/api/campaigns/{id}/journal"),
            r#"{"category":"note","title":"Arrivée"}"#,
        )),
    )
    .await;
    assert!(written.starts_with("HTTP/1.1 201"), "{written}");
    // Les avis de présence (le MJ vient d'ouvrir le canal) sont ignorés.
    let changed = loop {
        let message = next().await;
        if message["topics"] != serde_json::json!(["presence"]) {
            break message;
        }
    };
    assert_eq!(changed["type"], "changed", "{changed}");
    assert_eq!(changed["topics"], serde_json::json!(["journal"]));

    server.stop().await;
}

#[tokio::test]
async fn a_certificate_from_another_authority_is_refused_by_the_client() {
    let dir = tempfile::tempdir().unwrap();
    let (certificate, key, _) = new_certificate(dir.path(), "serveur");
    let (_, _, other) = new_certificate(dir.path(), "autre");
    let server = jdr_server::start(config(
        &dir.path().join("donnees"),
        Tls::Files { certificate, key },
    ))
    .await
    .unwrap();
    let mut roots = rustls::RootCertStore::empty();
    roots
        .add(CertificateDer::from_pem_slice(other.as_bytes()).unwrap())
        .unwrap();
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let client = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let tcp = TcpStream::connect(server.addr()).await.unwrap();
    let refused = tokio_rustls::TlsConnector::from(Arc::new(client))
        .connect(ServerName::try_from("localhost").unwrap(), tcp)
        .await;
    assert!(refused.is_err());
    server.stop().await;
}

#[tokio::test]
async fn http_is_redirected_to_https() {
    let dir = tempfile::tempdir().unwrap();
    let (certificate, key, _) = new_certificate(dir.path(), "serveur");
    let mut config = config(&dir.path().join("donnees"), Tls::Files { certificate, key });
    config.redirect_http = Some(SocketAddr::new(LOCAL, 0));
    let server = jdr_server::start(config).await.unwrap();
    let port = server.addr().port();
    let redirect = server.redirect_addr().expect("redirection ouverte");

    let mut stream = TcpStream::connect(redirect).await.unwrap();
    stream
        .write_all(
            format!(
                "GET /mj/campagnes?onglet=cartes HTTP/1.1\r\nHost: localhost:{}\r\n\
                 Connection: close\r\n\r\n",
                redirect.port()
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    assert!(response.starts_with("HTTP/1.1 308"), "{response}");
    assert_eq!(
        header(&response, "location"),
        [format!("https://localhost:{port}/mj/campagnes?onglet=cartes").as_str()]
    );

    // Un nom d'hôte piégé ne mène pas ailleurs.
    let mut stream = TcpStream::connect(redirect).await.unwrap();
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: evil.example/x\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    assert!(response.starts_with("HTTP/1.1 400"), "{response}");

    server.stop().await;
}

#[tokio::test]
async fn bad_certificates_are_refused_at_startup() {
    let dir = tempfile::tempdir().unwrap();
    let (certificate, _, _) = new_certificate(dir.path(), "serveur");
    let (_, other_key, _) = new_certificate(dir.path(), "autre");
    let data_dir = dir.path().join("donnees");

    let mismatch = jdr_server::start(config(
        &data_dir,
        Tls::Files {
            certificate: certificate.clone(),
            key: other_key,
        },
    ))
    .await
    .unwrap_err();
    assert_eq!(
        mismatch.to_string(),
        "HTTPS : la clé privée ne correspond pas au certificat"
    );

    let missing = jdr_server::start(config(
        &data_dir,
        Tls::Files {
            certificate: certificate.clone(),
            key: dir.path().join("absente.pem"),
        },
    ))
    .await
    .unwrap_err();
    assert!(
        missing.to_string().starts_with("HTTPS : lecture de "),
        "{missing}"
    );

    // Le certificat à la place de la clé.
    let swapped = jdr_server::start(config(
        &data_dir,
        Tls::Files {
            certificate: certificate.clone(),
            key: certificate,
        },
    ))
    .await
    .unwrap_err();
    assert!(
        swapped.to_string().contains("aucune clé privée lisible"),
        "{swapped}"
    );

    // Aucune base n'a été créée.
    assert!(!data_dir.join("jdr-tool.db").exists());
}

#[tokio::test]
async fn redirecting_needs_https() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = config(&dir.path().join("donnees"), Tls::None);
    config.redirect_http = Some(SocketAddr::new(LOCAL, 0));
    let error = jdr_server::start(config).await.unwrap_err();
    assert!(matches!(error, StartError::RedirectWithoutHttps), "{error}");
}

#[tokio::test]
async fn automatic_certificates_check_their_settings() {
    let dir = tempfile::tempdir().unwrap();
    let acme = |domains: &[&str], contact: Option<&str>| {
        Tls::Acme(jdr_server::Acme {
            domains: domains.iter().map(|domain| (*domain).to_owned()).collect(),
            contact: contact.map(str::to_owned),
            directory: jdr_server::tls::LETS_ENCRYPT_STAGING.to_owned(),
            directory_ca: None,
        })
    };
    let data_dir = dir.path().join("donnees");
    for (tls, expected) in [
        (
            acme(&[], None),
            "HTTPS : indiquez au moins un nom de domaine",
        ),
        (
            acme(&["127.0.0.1"], None),
            "HTTPS : nom de domaine invalide",
        ),
        (
            acme(&["jdr.exemple.fr"], Some("pas-une-adresse")),
            "HTTPS : adresse électronique invalide",
        ),
    ] {
        let error = jdr_server::start(config(&data_dir, tls)).await.unwrap_err();
        assert!(error.to_string().starts_with(expected), "{error}");
    }
}
