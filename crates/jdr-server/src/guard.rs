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
    /// Serveur exposé volontairement sur le réseau.
    Any,
}

pub async fn check_origin(
    State(policy): State<HostPolicy>,
    request: Request,
    next: Next,
) -> Response {
    if policy == HostPolicy::LoopbackOnly && !is_local_request(request.headers()) {
        return AppError::Forbidden("Ce serveur n'accepte que les connexions locales.")
            .into_response();
    }
    next.run(request).await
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
    // quand il est présent, la page émettrice doit elle aussi être locale.
    match header(ORIGIN) {
        None => true,
        Some(Some(origin)) => origin_host(origin).is_some_and(is_loopback_name),
        Some(None) => false,
    }
}

/// Retire le port d'un en-tête `Host` (`127.0.0.1:7878`, `[::1]:7878`, `localhost`).
fn host_without_port(host: &str) -> &str {
    if let Some(rest) = host.strip_prefix('[') {
        // Adresse IPv6 entre crochets.
        return rest.split_once(']').map_or(host, |(address, _)| address);
    }
    host.rsplit_once(':').map_or(host, |(name, _)| name)
}

/// Nom d'hôte d'un en-tête `Origin` (`http://127.0.0.1:7878`). Les origines
/// opaques (`null`) ou sans schéma HTTP n'en ont pas.
fn origin_host(origin: &str) -> Option<&str> {
    let authority = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))?;
    if authority.contains(['/', '@', '?', '#']) {
        return None;
    }
    Some(host_without_port(authority))
}

fn is_loopback_name(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
