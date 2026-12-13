//! Connexion à distance : hébergement par le MJ, parties rejointes.

use std::net::SocketAddr;

use axum::Router;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{delete, get};
use jdr_core::ChangeAction;
use jdr_db::NewChange;
use jdr_net::NetError;
use jdr_shared::{
    AddServerRequest, JoinRemoteRequest, JoinedRemote, KnownServer, RelayChoice, RemoteSettings,
    RemoteStatus,
};

use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::{Gm, is_local_peer};
use crate::error::{AppError, field_error};
use crate::servers::ServerError;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/remote", get(status).put(update))
        .route("/remote/joined", get(joined).post(join))
        .route("/remote/joined/{id}", delete(leave))
        .route("/remote/servers", get(servers).post(add_server))
        .route("/remote/servers/{id}", delete(remove_server))
}

async fn status(State(state): State<AppState>, Gm(_): Gm) -> ApiJson<RemoteStatus> {
    ApiJson(state.remote.status().await)
}

async fn update(
    State(state): State<AppState>,
    Gm(gm): Gm,
    ApiJson(mut settings): ApiJson<RemoteSettings>,
) -> ApiResult<ApiJson<RemoteStatus>> {
    settings.custom_relays = settings
        .custom_relays
        .iter()
        .map(|url| url.trim().to_owned())
        .filter(|url| !url.is_empty())
        .take(8)
        .collect();
    if settings.relays == RelayChoice::Custom && settings.custom_relays.is_empty() {
        return Err(field_error(
            "custom_relays",
            "Indiquez l'adresse d'au moins un relais (https://…).",
        ));
    }
    let was_hosting = state.remote.status().await.settings.hosting;
    let status = state
        .remote
        .update(&state, settings)
        .await
        .map_err(|error| match error {
            NetError::RelayUrl(url) => field_error(
                "custom_relays",
                &format!("Adresse de relais invalide : {url}. Exemple : https://relais.exemple.fr"),
            ),
            other => AppError::Conflict(other.to_string()),
        })?;
    let action = match (was_hosting, status.settings.hosting) {
        (false, true) => Some(ChangeAction::RemoteOpened),
        (true, false) => Some(ChangeAction::RemoteClosed),
        _ => None,
    };
    if let Some(action) = action {
        state
            .record(NewChange::on_server(
                Some(&gm),
                action,
                "sans redirection de port",
            ))
            .await;
    }
    Ok(ApiJson(status))
}

async fn joined(State(state): State<AppState>, Gm(_): Gm) -> ApiJson<Vec<JoinedRemote>> {
    ApiJson(state.remote.joined().await)
}

/// Rejoindre une partie ouvre un tunnel depuis cette machine : réservé à
/// l'utilisateur de la machine elle-même, pas à un MJ connecté à distance.
/// Jamais par une écoute ouverte au réseau (voir [`crate::router`]).
fn local_only(state: &AppState, peer: SocketAddr, headers: &HeaderMap) -> ApiResult<()> {
    if state.local_gm_login && is_local_peer(peer, headers) {
        Ok(())
    } else {
        Err(AppError::Forbidden(
            "Rejoindre une partie à distance se fait depuis l'application, sur ce poste.",
        ))
    }
}

async fn join(
    State(state): State<AppState>,
    Gm(_): Gm,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    ApiJson(request): ApiJson<JoinRemoteRequest>,
) -> ApiResult<(StatusCode, ApiJson<JoinedRemote>)> {
    local_only(&state, peer, &headers)?;
    let joined = state
        .remote
        .join(&request.invitation)
        .await
        .map_err(|error| match error {
            NetError::Invitation(why) => field_error(
                "invitation",
                &format!("Code d'invitation invalide : {why}."),
            ),
            other => AppError::Conflict(format!(
                "{other}. Vérifiez que le MJ a bien activé la connexion à distance et que \
                 son application est ouverte."
            )),
        })?;
    Ok((StatusCode::CREATED, ApiJson(joined)))
}

async fn leave(
    State(state): State<AppState>,
    Gm(_): Gm,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(id): Path<u32>,
) -> ApiResult<ApiJson<Vec<JoinedRemote>>> {
    local_only(&state, peer, &headers)?;
    if !state.remote.leave(id).await {
        return Err(AppError::NotFound("Cette partie n'est plus ouverte."));
    }
    Ok(ApiJson(state.remote.joined().await))
}

async fn servers(State(state): State<AppState>, Gm(_): Gm) -> ApiJson<Vec<KnownServer>> {
    ApiJson(state.remote.servers.list().await)
}

/// Vérifie qu'une adresse mène à un serveur JDR Tool, puis l'enregistre :
/// l'interface ouvre ensuite ce serveur dans la fenêtre de l'application.
async fn add_server(
    State(state): State<AppState>,
    Gm(_): Gm,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    ApiJson(request): ApiJson<AddServerRequest>,
) -> ApiResult<(StatusCode, ApiJson<KnownServer>)> {
    local_only(&state, peer, &headers)?;
    let server = state
        .remote
        .servers
        .add(&request.address)
        .await
        .map_err(server_error)?;
    Ok((StatusCode::CREATED, ApiJson(server)))
}

async fn remove_server(
    State(state): State<AppState>,
    Gm(_): Gm,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(id): Path<u32>,
) -> ApiResult<ApiJson<Vec<KnownServer>>> {
    local_only(&state, peer, &headers)?;
    if !state
        .remote
        .servers
        .remove(id)
        .await
        .map_err(server_error)?
    {
        return Err(AppError::NotFound("Ce serveur n'est plus dans la liste."));
    }
    Ok(ApiJson(state.remote.servers.list().await))
}

fn server_error(error: ServerError) -> AppError {
    match error {
        ServerError::Address(why) => field_error("address", &why),
        ServerError::Check(why) => AppError::Conflict(why),
        ServerError::Io(error) => AppError::Internal(error.to_string()),
    }
}
