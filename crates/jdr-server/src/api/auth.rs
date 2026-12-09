//! Connexion du maître du jeu, identités des joueurs, déconnexion.

use std::net::SocketAddr;

use axum::Router;
use axum::extract::{ConnectInfo, State};
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::routing::{get, post, put};
use jdr_core::user::{check_new_password, normalize_display_name};
use jdr_core::{AccessCode, Role, User};
use jdr_shared::{
    DisplayNameRequest, Empty, GmLoginRequest, GmPasswordChange, GmPasswordRemoval, LoginCode,
    LogoutRequest, Me, ReconnectRequest,
};

use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::{
    Gm, Player, cookie_name, expired_cookie, hash_password, identity, is_local_peer,
    new_login_code, open_session, peer_ip, read_cookie, token_hash, verify_password,
};
use crate::error::{AppError, field_error};

/// Réponse qui pose (ou efface) un cookie.
type WithCookie<T> = ([(HeaderName, HeaderValue); 1], T);

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/auth/me", get(me))
        .route("/auth/gm/local", post(gm_local_login))
        .route("/auth/gm/login", post(gm_password_login))
        .route(
            "/auth/gm/password",
            put(set_gm_password).delete(remove_gm_password),
        )
        .route("/auth/player", post(create_player))
        .route("/auth/player/code", post(own_login_code))
        .route("/auth/player/reconnect", post(reconnect_player))
        .route("/auth/name", put(rename))
        .route("/auth/logout", post(logout))
}

/// Décrit les identités portées par la requête.
async fn describe(
    state: &AppState,
    peer: SocketAddr,
    headers: &HeaderMap,
    gm: Option<User>,
    player: Option<User>,
) -> ApiResult<Me> {
    let account = state.db.gm_account().await?;
    Ok(Me {
        gm,
        player,
        local_gm_login: state.local_gm_login && is_local_peer(peer, headers),
        gm_password_set: state.db.password_hash(account.id).await?.is_some(),
    })
}

async fn me(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> ApiResult<ApiJson<Me>> {
    let gm = identity(&state, &headers, Role::Gm).await?;
    let player = identity(&state, &headers, Role::Player).await?;
    Ok(ApiJson(describe(&state, peer, &headers, gm, player).await?))
}

/// Connexion du MJ sans mot de passe, depuis la machine qui exécute le serveur.
///
/// C'est le fonctionnement normal de l'application de bureau : le MJ est la
/// personne assise devant l'ordinateur où vivent ses campagnes.
async fn gm_local_login(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<WithCookie<ApiJson<Me>>> {
    if !state.local_gm_login {
        return Err(AppError::Forbidden(
            "La connexion automatique du MJ est désactivée sur ce serveur : \
             utilisez le mot de passe du MJ.",
        ));
    }
    if !is_local_peer(peer, &headers) {
        return Err(AppError::Forbidden(
            "La connexion sans mot de passe n'est possible que depuis la machine \
             qui exécute le serveur.",
        ));
    }

    let gm = state.db.gm_account().await?;
    let cookie = open_session(&state, &gm).await?;
    let player = identity(&state, &headers, Role::Player).await?;
    let me = describe(&state, peer, &headers, Some(gm), player).await?;
    Ok(([(SET_COOKIE, cookie)], ApiJson(me)))
}

/// Connexion du MJ par mot de passe, depuis n'importe quel appareil.
async fn gm_password_login(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    ApiJson(request): ApiJson<GmLoginRequest>,
) -> ApiResult<WithCookie<ApiJson<Me>>> {
    let ip = peer_ip(peer);
    state.limits.login_failures.check(ip)?;

    let gm = state.db.gm_account().await?;
    let Some(hash) = state.db.password_hash(gm.id).await? else {
        return Err(AppError::Forbidden(
            "Le MJ n'a pas défini de mot de passe : la connexion n'est possible que \
             depuis la machine qui exécute le serveur.",
        ));
    };
    if !verify_password(request.password, hash).await? {
        state.limits.login_failures.hit(ip);
        tracing::warn!(%ip, "échec de connexion du MJ");
        return Err(AppError::Unauthorized("Mot de passe incorrect."));
    }
    state.limits.login_failures.clear(ip);
    tracing::info!(%ip, "connexion du MJ par mot de passe");

    let cookie = open_session(&state, &gm).await?;
    let player = identity(&state, &headers, Role::Player).await?;
    let me = describe(&state, peer, &headers, Some(gm), player).await?;
    Ok(([(SET_COOKIE, cookie)], ApiJson(me)))
}

/// Vérifie le mot de passe actuel de `user`, s'il en a un.
async fn check_current_password(state: &AppState, user: &User, given: &str) -> ApiResult<()> {
    if let Some(hash) = state.db.password_hash(user.id).await?
        && !verify_password(given.to_owned(), hash).await?
    {
        return Err(field_error(
            "current_password",
            "Le mot de passe actuel est incorrect.",
        ));
    }
    Ok(())
}

/// Déconnecte les autres appareils du MJ, en gardant la session en cours.
async fn revoke_other_gm_sessions(
    state: &AppState,
    gm: &User,
    headers: &HeaderMap,
) -> ApiResult<()> {
    let current = read_cookie(headers, cookie_name(Role::Gm)).map(token_hash);
    let revoked = state
        .db
        .delete_user_sessions(gm.id, current.as_deref())
        .await?;
    if revoked > 0 {
        tracing::info!(revoked, "sessions du MJ fermées sur les autres appareils");
    }
    Ok(())
}

async fn set_gm_password(
    State(state): State<AppState>,
    Gm(gm): Gm,
    headers: HeaderMap,
    ApiJson(request): ApiJson<GmPasswordChange>,
) -> ApiResult<StatusCode> {
    check_new_password("new_password", &request.new_password)?;
    check_current_password(&state, &gm, &request.current_password).await?;

    let hash = hash_password(request.new_password).await?;
    state.db.set_password_hash(gm.id, Some(&hash)).await?;
    revoke_other_gm_sessions(&state, &gm, &headers).await?;
    tracing::info!("mot de passe du MJ enregistré");
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_gm_password(
    State(state): State<AppState>,
    Gm(gm): Gm,
    headers: HeaderMap,
    ApiJson(request): ApiJson<GmPasswordRemoval>,
) -> ApiResult<StatusCode> {
    if state.db.password_hash(gm.id).await?.is_none() {
        return Err(AppError::Conflict(
            "Aucun mot de passe n'est défini.".into(),
        ));
    }
    check_current_password(&state, &gm, &request.current_password).await?;

    state.db.set_password_hash(gm.id, None).await?;
    revoke_other_gm_sessions(&state, &gm, &headers).await?;
    tracing::info!("mot de passe du MJ supprimé");
    Ok(StatusCode::NO_CONTENT)
}

/// Crée l'identité de joueur de ce navigateur.
async fn create_player(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    ApiJson(request): ApiJson<DisplayNameRequest>,
) -> ApiResult<(StatusCode, WithCookie<ApiJson<Me>>)> {
    if let Some(existing) = identity(&state, &headers, Role::Player).await? {
        return Err(AppError::Conflict(format!(
            "Ce navigateur a déjà une identité de joueur : « {} ».",
            existing.display_name
        )));
    }
    let name = normalize_display_name(&request.display_name)?;

    let ip = peer_ip(peer);
    state.limits.new_identities.check(ip)?;
    let player = state.db.create_player(&name).await?;
    state.limits.new_identities.hit(ip);
    tracing::info!(id = %player.id, name = %player.display_name, "identité de joueur créée");

    let cookie = open_session(&state, &player).await?;
    let gm = identity(&state, &headers, Role::Gm).await?;
    let me = describe(&state, peer, &headers, gm, Some(player)).await?;
    Ok((StatusCode::CREATED, ([(SET_COOKIE, cookie)], ApiJson(me))))
}

/// Le joueur demande un code pour retrouver son identité sur un autre appareil.
async fn own_login_code(
    State(state): State<AppState>,
    Player(player): Player,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<LoginCode>> {
    let code = new_login_code();
    let expires_at = state
        .db
        .create_login_code(player.id, &token_hash(code.as_str()))
        .await?;
    tracing::info!(player = %player.id, "code de reconnexion demandé par le joueur");
    Ok(ApiJson(LoginCode {
        code: code.to_string(),
        expires_at,
    }))
}

/// Le joueur retrouve son identité grâce à un code de reconnexion.
///
/// L'identité de joueur que portait éventuellement ce navigateur est remplacée
/// (elle reste valable sur les autres appareils qui la portent).
async fn reconnect_player(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    ApiJson(request): ApiJson<ReconnectRequest>,
) -> ApiResult<WithCookie<ApiJson<Me>>> {
    let code = AccessCode::parse(&request.code).map_err(|e| AppError::BadRequest(e.to_string()))?;
    let ip = peer_ip(peer);
    state.limits.code_failures.check(ip)?;

    let player = match state
        .db
        .consume_login_code(&token_hash(code.as_str()))
        .await?
    {
        Some(user) if user.role == Role::Player => user,
        _ => {
            state.limits.code_failures.hit(ip);
            return Err(AppError::NotFound(
                "Ce code de reconnexion est inconnu, déjà utilisé ou expiré.",
            ));
        }
    };
    tracing::info!(player = %player.id, %ip, "joueur reconnecté par code");

    let cookie = open_session(&state, &player).await?;
    let gm = identity(&state, &headers, Role::Gm).await?;
    let me = describe(&state, peer, &headers, gm, Some(player)).await?;
    Ok(([(SET_COOKIE, cookie)], ApiJson(me)))
}

/// Change le nom affiché de l'identité indiquée.
async fn rename(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiJson(request): ApiJson<DisplayNameRequest>,
) -> ApiResult<ApiJson<User>> {
    let Some(user) = identity(&state, &headers, request.role).await? else {
        return Err(AppError::Unauthorized(
            "Vous n'êtes pas connecté dans ce rôle.",
        ));
    };
    let name = normalize_display_name(&request.display_name)?;
    Ok(ApiJson(state.db.rename_user(user.id, &name).await?))
}

/// Ferme la session du rôle indiqué sur ce navigateur.
async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiJson(request): ApiJson<LogoutRequest>,
) -> ApiResult<(StatusCode, WithCookie<()>)> {
    if let Some(token) = read_cookie(&headers, cookie_name(request.role)) {
        state.db.delete_auth_session(&token_hash(token)).await?;
    }
    Ok((
        StatusCode::NO_CONTENT,
        ([(SET_COOKIE, expired_cookie(request.role))], ()),
    ))
}
