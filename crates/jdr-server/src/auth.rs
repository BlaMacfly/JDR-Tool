//! Identités, jetons de session et limitation des tentatives.
//!
//! Un jeton est une suite aléatoire de 256 bits remise au navigateur dans un
//! cookie `HttpOnly` (inaccessible au JavaScript de la page) et `SameSite=Strict`
//! (jamais envoyé par une requête venant d'un autre site). Le serveur n'en
//! conserve que l'empreinte SHA-256 : une copie de la base ne permet pas de se
//! faire passer pour quelqu'un.
//!
//! Le MJ et le joueur ont chacun leur cookie (`jdr_mj`, `jdr_joueur`). Un même
//! navigateur peut ainsi porter les deux identités — le MJ qui vérifie ce que
//! voient ses joueurs — sans que l'une ne prête jamais ses droits à l'autre :
//! chaque route lit le cookie du rôle qu'elle exige, et lui seul.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use axum::extract::FromRequestParts;
use axum::http::header::{COOKIE, HOST};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue};
use jdr_core::{AccessCode, Role, User};
use rand::RngExt;
use sha2::{Digest, Sha256};

use crate::AppState;
use crate::error::AppError;
use crate::guard::{host_without_port, is_loopback_name};

/// Nom du cookie de session d'un rôle.
pub const fn cookie_name(role: Role) -> &'static str {
    match role {
        Role::Gm => "jdr_mj",
        Role::Player => "jdr_joueur",
    }
}

/// Durée de vie d'une session sans activité. Celle d'un joueur est longue :
/// son identité tient tout entière dans ce jeton.
pub fn session_lifetime(role: Role) -> chrono::Duration {
    match role {
        Role::Gm => chrono::Duration::days(30),
        Role::Player => chrono::Duration::days(400),
    }
}

/// Nouveau jeton : 32 octets aléatoires, en hexadécimal.
pub fn new_token() -> String {
    hex(&rand::random::<[u8; 32]>())
}

/// Nouveau code de reconnexion : même forme qu'un code d'accès (8 caractères
/// sans ambiguïté de lecture), facile à dicter ou à recopier.
pub fn new_login_code() -> AccessCode {
    let mut rng = rand::rng();
    AccessCode::generate_with(|n| rng.random_range(0..n))
}

/// Empreinte d'un jeton, telle que stockée en base.
pub fn token_hash(token: &str) -> String {
    hex(&Sha256::digest(token.as_bytes()))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

/// Valeur d'un cookie de la requête.
pub fn read_cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value)
}

/// En-tête `Set-Cookie` remettant un jeton de session.
pub fn session_cookie(role: Role, token: &str) -> HeaderValue {
    cookie(role, token, session_lifetime(role).num_seconds())
}

/// En-tête `Set-Cookie` effaçant le cookie d'un rôle.
pub fn expired_cookie(role: Role) -> HeaderValue {
    cookie(role, "", 0)
}

fn cookie(role: Role, value: &str, max_age: i64) -> HeaderValue {
    // Le jeton est hexadécimal : la valeur est toujours un en-tête valide.
    HeaderValue::from_str(&format!(
        "{}={value}; Path=/api; HttpOnly; SameSite=Strict; Max-Age={max_age}",
        cookie_name(role)
    ))
    .expect("cookie de session mal formé")
}

/// Ouvre une session pour `user` et renvoie le cookie à poser.
pub async fn open_session(state: &AppState, user: &User) -> Result<HeaderValue, AppError> {
    let token = new_token();
    state
        .db
        .create_auth_session(user.id, &token_hash(&token), session_lifetime(user.role))
        .await?;
    Ok(session_cookie(user.role, &token))
}

/// Personne connectée dans le rôle donné, d'après le cookie de ce rôle.
pub async fn identity(
    state: &AppState,
    headers: &HeaderMap,
    role: Role,
) -> Result<Option<User>, AppError> {
    let Some(token) = read_cookie(headers, cookie_name(role)) else {
        return Ok(None);
    };
    let user = state.db.user_for_token(&token_hash(token)).await?;
    // Un jeton de joueur présenté dans le cookie du MJ ne vaut rien.
    Ok(user.filter(|user| user.role == role))
}

/// Maître du jeu connecté. Extracteur : une route qui le demande est refusée
/// (401) à quiconque n'a pas de session de MJ valide.
#[derive(Debug, Clone)]
pub struct Gm(pub User);

impl FromRequestParts<AppState> for Gm {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        identity(state, &parts.headers, Role::Gm)
            .await?
            .map(Self)
            .ok_or(AppError::Unauthorized(
                "Cette action est réservée au maître du jeu : connectez-vous en tant que MJ.",
            ))
    }
}

/// Joueur connecté (voir [`Gm`]).
#[derive(Debug, Clone)]
pub struct Player(pub User);

impl FromRequestParts<AppState> for Player {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        identity(state, &parts.headers, Role::Player)
            .await?
            .map(Self)
            .ok_or(AppError::Unauthorized(
                "Identité de joueur inconnue : rejoignez d'abord une campagne avec son code.",
            ))
    }
}

/// Vrai si la requête vient de la machine même qui exécute le serveur, sans
/// intermédiaire.
///
/// L'adresse de l'appelant doit être locale, la requête doit être adressée à
/// un nom local, et elle ne doit porter aucune trace d'un relais (un relais
/// inverse installé sur la même machine ferait sinon passer toutes les
/// requêtes d'Internet pour locales).
pub fn is_local_peer(peer: SocketAddr, headers: &HeaderMap) -> bool {
    let forwarded = [
        "forwarded",
        "x-forwarded-for",
        "x-forwarded-host",
        "x-real-ip",
    ]
    .iter()
    .any(|name| headers.contains_key(*name));
    let local_host = headers
        .get(HOST)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|host| is_loopback_name(host_without_port(host)));
    peer.ip().to_canonical().is_loopback() && local_host && !forwarded
}

/// Adresse de l'appelant, ramenée à IPv4 quand elle y correspond.
pub fn peer_ip(peer: SocketAddr) -> IpAddr {
    peer.ip().to_canonical()
}

/// Calculs Argon2 simultanés, au plus. Chacun réserve une vingtaine de
/// mégaoctets : sans limite, un afflux de tentatives de connexion (même
/// refusées ensuite par le quota) épuiserait la mémoire du serveur.
const ARGON2_CONCURRENCY: usize = 2;

async fn argon2_turn() -> Option<tokio::sync::SemaphorePermit<'static>> {
    static TURNS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(ARGON2_CONCURRENCY);
    TURNS.acquire().await.ok()
}

/// Calcule l'empreinte Argon2id d'un mot de passe (hors de la boucle des
/// requêtes : le calcul est volontairement coûteux).
pub async fn hash_password(password: String) -> Result<String, AppError> {
    let _turn = argon2_turn().await;
    tokio::task::spawn_blocking(move || hash_password_blocking(&password))
        .await
        .map_err(|error| AppError::Internal(format!("calcul d'empreinte interrompu : {error}")))?
}

/// Version bloquante de [`hash_password`], pour la ligne de commande.
pub fn hash_password_blocking(password: &str) -> Result<String, AppError> {
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|hash| hash.to_string())
        .map_err(|error| AppError::Internal(format!("calcul d'empreinte impossible : {error}")))
}

/// Vérifie un mot de passe contre son empreinte.
pub async fn verify_password(password: String, hash: String) -> Result<bool, AppError> {
    let _turn = argon2_turn().await;
    tokio::task::spawn_blocking(move || {
        let parsed = PasswordHash::new(&hash)
            .map_err(|error| AppError::Internal(format!("empreinte illisible : {error}")))?;
        Ok(Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok())
    })
    .await
    .map_err(|error| AppError::Internal(format!("vérification interrompue : {error}")))?
}

/// Quotas par adresse : au-delà de `max` événements dans la fenêtre
/// `period`, les tentatives suivantes sont refusées jusqu'à sa fin.
#[derive(Debug, Clone)]
pub struct RateLimiter {
    windows: Arc<Mutex<HashMap<IpAddr, Window>>>,
    max: u32,
    period: Duration,
}

#[derive(Debug, Clone, Copy)]
struct Window {
    count: u32,
    started: Instant,
}

/// Au-delà, les fenêtres terminées sont oubliées.
const RATE_LIMITER_MAX_ENTRIES: usize = 10_000;

impl RateLimiter {
    pub fn new(max: u32, period: Duration) -> Self {
        Self {
            windows: Arc::default(),
            max,
            period,
        }
    }

    /// Réserve une tentative pour cette adresse, ou refuse si son quota est
    /// épuisé.
    ///
    /// La tentative est comptée avant d'être jugée, en une seule opération :
    /// des requêtes simultanées ne peuvent pas toutes passer avant que le
    /// premier échec soit compté. Une tentative réussie se rend avec
    /// [`refund`](Self::refund) ou [`clear`](Self::clear).
    pub fn take(&self, ip: IpAddr) -> Result<(), AppError> {
        let key = limit_key(ip);
        let mut windows = self.windows.lock().unwrap_or_else(PoisonError::into_inner);
        if windows.len() >= RATE_LIMITER_MAX_ENTRIES {
            windows.retain(|_, window| window.started.elapsed() < self.period);
        }
        let window = windows.entry(key).or_insert(Window {
            count: 0,
            started: Instant::now(),
        });
        let elapsed = window.started.elapsed();
        if elapsed >= self.period {
            *window = Window {
                count: 0,
                started: Instant::now(),
            };
        } else if window.count >= self.max {
            let minutes = (self.period - elapsed).as_secs().div_ceil(60).max(1);
            return Err(AppError::TooManyRequests(format!(
                "Trop de tentatives depuis cette adresse. Réessayez dans {minutes} minute{}.",
                if minutes > 1 { "s" } else { "" }
            )));
        }
        window.count += 1;
        Ok(())
    }

    /// Rend une tentative réservée qui a réussi.
    pub fn refund(&self, ip: IpAddr) {
        let mut windows = self.windows.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(window) = windows.get_mut(&limit_key(ip)) {
            window.count = window.count.saturating_sub(1);
        }
    }

    /// Remet le compteur de cette adresse à zéro (connexion réussie).
    pub fn clear(&self, ip: IpAddr) {
        self.windows
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&limit_key(ip));
    }
}

/// Adresse comptée par les quotas : une adresse IPv6 est ramenée à son
/// préfixe /64, que son titulaire peut parcourir à volonté.
fn limit_key(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => {
            let mut segments = v6.segments();
            segments[4..].fill(0);
            IpAddr::V6(std::net::Ipv6Addr::from(segments))
        }
        v4 => v4,
    }
}

/// Quotas appliqués par le serveur.
#[derive(Debug, Clone)]
pub struct Limits {
    /// Échecs de connexion par mot de passe : 5 par quart d'heure.
    pub login_failures: RateLimiter,
    /// Créations d'identité de joueur : 30 par heure.
    pub new_identities: RateLimiter,
    /// Codes inconnus (accès à une campagne, reconnexion) : 20 par quart d'heure.
    pub code_failures: RateLimiter,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            login_failures: RateLimiter::new(5, Duration::from_secs(15 * 60)),
            new_identities: RateLimiter::new(30, Duration::from_secs(60 * 60)),
            code_failures: RateLimiter::new(20, Duration::from_secs(15 * 60)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attempts_are_counted_before_they_are_judged() {
        let limiter = RateLimiter::new(3, Duration::from_secs(60));
        let ip: IpAddr = "203.0.113.7".parse().unwrap();
        for _ in 0..3 {
            limiter.take(ip).unwrap();
        }
        // Les trois tentatives sont en cours ou ont échoué : la quatrième est
        // refusée sans attendre leur verdict.
        limiter.take(ip).unwrap_err();
        // Une réussite rend sa place.
        limiter.refund(ip);
        limiter.take(ip).unwrap();
        limiter.take(ip).unwrap_err();
        limiter.clear(ip);
        limiter.take(ip).unwrap();
    }

    #[test]
    fn an_ipv6_prefix_shares_one_quota() {
        let limiter = RateLimiter::new(2, Duration::from_secs(60));
        let first: IpAddr = "2001:db8:1:2::1".parse().unwrap();
        let sibling: IpAddr = "2001:db8:1:2:ffff:ffff:ffff:ffff".parse().unwrap();
        let other: IpAddr = "2001:db8:1:3::1".parse().unwrap();
        limiter.take(first).unwrap();
        limiter.take(sibling).unwrap();
        limiter.take(first).unwrap_err();
        limiter.take(other).unwrap();
    }

    #[test]
    fn tokens_are_random_and_hashes_stable() {
        let (a, b) = (new_token(), new_token());
        assert_ne!(a, b);
        assert_eq!(a.len(), 64);
        assert_eq!(token_hash(&a), token_hash(&a));
        assert_ne!(token_hash(&a), a);
        assert_eq!(
            token_hash("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn reads_the_right_cookie() {
        let mut headers = HeaderMap::new();
        headers.insert(
            COOKIE,
            "autre=1; jdr_mj=abc; jdr_joueur=def".parse().unwrap(),
        );
        assert_eq!(read_cookie(&headers, "jdr_mj"), Some("abc"));
        assert_eq!(read_cookie(&headers, "jdr_joueur"), Some("def"));
        assert_eq!(read_cookie(&headers, "jdr"), None);
    }

    #[test]
    fn session_cookies_are_protected() {
        let cookie = session_cookie(Role::Gm, "abc");
        let cookie = cookie.to_str().unwrap();
        assert!(cookie.starts_with("jdr_mj=abc;"));
        for attribute in ["HttpOnly", "SameSite=Strict", "Path=/api"] {
            assert!(cookie.contains(attribute), "{cookie}");
        }
        assert!(
            expired_cookie(Role::Player)
                .to_str()
                .unwrap()
                .contains("Max-Age=0")
        );
    }

    #[test]
    fn local_peers_must_be_direct() {
        let headers = |host: &str, forwarded: bool| {
            let mut headers = HeaderMap::new();
            headers.insert(HOST, host.parse().unwrap());
            if forwarded {
                headers.insert("x-forwarded-for", "203.0.113.7".parse().unwrap());
            }
            headers
        };
        let local: SocketAddr = "127.0.0.1:50000".parse().unwrap();
        let mapped: SocketAddr = "[::ffff:127.0.0.1]:50000".parse().unwrap();
        let remote: SocketAddr = "192.168.1.20:50000".parse().unwrap();

        assert!(is_local_peer(local, &headers("127.0.0.1:7878", false)));
        assert!(is_local_peer(mapped, &headers("localhost:7878", false)));
        assert!(!is_local_peer(remote, &headers("127.0.0.1:7878", false)));
        assert!(!is_local_peer(local, &headers("jdr.example.org", false)));
        assert!(!is_local_peer(local, &headers("127.0.0.1:7878", true)));
    }

    #[test]
    fn passwords_round_trip() {
        let hash = hash_password_blocking("une phrase de passe").unwrap();
        assert!(hash.starts_with("$argon2id$"));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        runtime.block_on(async {
            assert!(
                verify_password("une phrase de passe".into(), hash.clone())
                    .await
                    .unwrap()
            );
            assert!(!verify_password("autre chose".into(), hash).await.unwrap());
        });
    }

    #[test]
    fn rate_limiter_blocks_after_the_quota() {
        let limiter = RateLimiter::new(2, Duration::from_secs(60));
        let ip: IpAddr = "192.168.1.20".parse().unwrap();
        let other: IpAddr = "192.168.1.21".parse().unwrap();

        limiter.take(ip).unwrap();
        limiter.take(ip).unwrap();
        assert!(matches!(
            limiter.take(ip),
            Err(AppError::TooManyRequests(_))
        ));
        // Les autres adresses ne sont pas touchées.
        limiter.take(other).unwrap();
        // Une réussite efface l'ardoise.
        limiter.clear(ip);
        limiter.take(ip).unwrap();
    }
}
