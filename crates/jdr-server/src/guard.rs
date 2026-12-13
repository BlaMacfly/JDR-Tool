//! Garde-fous réseau appliqués à toutes les requêtes.

use axum::extract::{Request, State};
use axum::http::HeaderMap;
use axum::http::header::{HOST, ORIGIN};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::error::AppError;

/// Provenances acceptées par le serveur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostPolicy {
    /// Serveur local : seules les requêtes adressées explicitement à la machine
    /// locale, et émises depuis une page elle-même locale, sont servies.
    ///
    /// Le serveur local n'a pas d'authentification : sans ces contrôles, une
    /// page web malveillante ouverte dans le navigateur du MJ pourrait lire ou
    /// modifier ses campagnes, soit en faisant pointer son propre nom de domaine
    /// vers 127.0.0.1 (« DNS rebinding », bloqué par l'en-tête `Host`), soit en
    /// envoyant directement des requêtes à 127.0.0.1 (bloqué par `Origin`).
    LoopbackOnly,
    /// Serveur exposé sur le réseau : tout nom d'hôte est accepté, mais une
    /// requête émise par une page web doit venir d'une page de ce même serveur
    /// (même origine).
    Any,
}

pub async fn check_origin(
    State(policy): State<HostPolicy>,
    request: Request,
    next: Next,
) -> Response {
    let headers = request.headers();
    match policy {
        HostPolicy::LoopbackOnly if !is_local_request(headers) => {
            AppError::Forbidden("Ce serveur n'accepte que les connexions locales.").into_response()
        }
        HostPolicy::Any if !is_same_origin(headers) => AppError::Forbidden(
            "Requête refusée : elle provient d'une page web étrangère à ce serveur.",
        )
        .into_response(),
        _ => next.run(request).await,
    }
}

/// Une requête portant un en-tête `Origin` doit venir d'une page servie par
/// ce même serveur. Sans cet en-tête (client autre qu'un navigateur, simple
/// navigation), il n'y a pas de page tierce en jeu.
fn is_same_origin(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(ORIGIN) else {
        return true;
    };
    let host = headers.get(HOST).and_then(|value| value.to_str().ok());
    match (origin.to_str().ok().and_then(origin_authority), host) {
        (Some(origin), Some(host)) => origin.eq_ignore_ascii_case(host),
        _ => false,
    }
}

fn is_local_request(headers: &HeaderMap) -> bool {
    let header = |name| headers.get(name).map(|value| value.to_str().ok());

    // `Host` est obligatoire et doit désigner la machine locale.
    let Some(Some(host)) = header(HOST) else {
        return false;
    };
    if !is_loopback_name(host_without_port(host)) {
        return false;
    }

    // `Origin` n'est envoyé par les navigateurs que pour certaines requêtes ;
    // quand il est présent, la page émettrice doit être ce serveur même : une
    // page servie par un autre programme local, sur un autre port, recevrait
    // sinon le cookie du MJ (`SameSite` ignore le port) et pourrait écrire.
    // En développement seulement, l'interface servie par `trunk serve` (port
    // 8080) relaie ses requêtes vers le serveur : le port peut différer.
    match header(ORIGIN) {
        None => true,
        Some(Some(origin)) => local_origin_accepted(origin, host, cfg!(debug_assertions)),
        Some(None) => false,
    }
}

fn local_origin_accepted(origin: &str, host: &str, any_local_port: bool) -> bool {
    if any_local_port {
        origin_host(origin).is_some_and(is_loopback_name)
    } else {
        origin_authority(origin).is_some_and(|origin| origin.eq_ignore_ascii_case(host))
    }
}

/// Retire le port d'un en-tête `Host` (`127.0.0.1:7878`, `[::1]:7878`, `localhost`).
pub(crate) fn host_without_port(host: &str) -> &str {
    if let Some(rest) = host.strip_prefix('[') {
        // Adresse IPv6 entre crochets.
        return rest.split_once(']').map_or(host, |(address, _)| address);
    }
    host.rsplit_once(':').map_or(host, |(name, _)| name)
}

/// Nom d'hôte d'un en-tête `Origin` (`http://127.0.0.1:7878`). Les origines
/// opaques (`null`) ou sans schéma HTTP n'en ont pas.
fn origin_host(origin: &str) -> Option<&str> {
    origin_authority(origin).map(host_without_port)
}

/// Nom d'hôte et port d'un en-tête `Origin` (`127.0.0.1:7878`).
fn origin_authority(origin: &str) -> Option<&str> {
    let authority = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))?;
    if authority.is_empty() || authority.contains(['/', '@', '?', '#']) {
        return None;
    }
    Some(authority)
}

pub(crate) fn is_loopback_name(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_origin_must_be_this_very_server() {
        let host = "127.0.0.1:7878";
        assert!(local_origin_accepted("http://127.0.0.1:7878", host, false));
        assert!(local_origin_accepted(
            "http://127.0.0.1:7878",
            "127.0.0.1:7878",
            false
        ));
        // Autre programme local, sur un autre port : refusé.
        assert!(!local_origin_accepted("http://127.0.0.1:9999", host, false));
        assert!(!local_origin_accepted("http://localhost:7878", host, false));
        assert!(!local_origin_accepted("null", host, false));
        // En développement (`trunk serve`), tout port local.
        assert!(local_origin_accepted("http://127.0.0.1:8080", host, true));
        assert!(!local_origin_accepted("http://exemple.fr", host, true));
    }

    #[test]
    fn strips_ports() {
        assert_eq!(host_without_port("127.0.0.1:7878"), "127.0.0.1");
        assert_eq!(host_without_port("localhost"), "localhost");
        assert_eq!(host_without_port("[::1]:7878"), "::1");
        assert_eq!(host_without_port("[::1]"), "::1");
    }

    #[test]
    fn recognises_only_loopback_names() {
        for host in ["localhost", "LOCALHOST", "127.0.0.1", "::1"] {
            assert!(is_loopback_name(host), "{host}");
        }
        for host in ["evil.example", "127.0.0.1.evil.example", "192.168.1.10", ""] {
            assert!(!is_loopback_name(host), "{host}");
        }
    }

    #[test]
    fn extracts_origin_hosts() {
        assert_eq!(origin_host("http://127.0.0.1:7878"), Some("127.0.0.1"));
        assert_eq!(origin_host("http://localhost"), Some("localhost"));
        assert_eq!(origin_host("https://evil.example"), Some("evil.example"));
        assert_eq!(origin_host("http://[::1]:8080"), Some("::1"));
        // Origines opaques ou malformées.
        assert_eq!(origin_host("null"), None);
        assert_eq!(origin_host("file://"), None);
        assert_eq!(origin_host("http://localhost@evil.example"), None);
        assert_eq!(origin_host("http://localhost/x"), None);
    }

    #[test]
    fn same_origin_compares_host_and_port() {
        let headers = |host: &str, origin: Option<&str>| {
            let mut headers = HeaderMap::new();
            headers.insert(HOST, host.parse().unwrap());
            if let Some(origin) = origin {
                headers.insert(ORIGIN, origin.parse().unwrap());
            }
            headers
        };
        assert!(is_same_origin(&headers("jdr.example.org", None)));
        assert!(is_same_origin(&headers(
            "jdr.example.org",
            Some("https://jdr.example.org")
        )));
        assert!(is_same_origin(&headers(
            "192.168.1.10:7878",
            Some("http://192.168.1.10:7878")
        )));
        assert!(!is_same_origin(&headers(
            "192.168.1.10:7878",
            Some("http://192.168.1.10:8080")
        )));
        assert!(!is_same_origin(&headers(
            "jdr.example.org",
            Some("https://evil.example")
        )));
        assert!(!is_same_origin(&headers("jdr.example.org", Some("null"))));
    }
}
