//! Partage du serveur sur le réseau local, réglé par le maître du jeu.

use axum::Router;
use axum::extract::State;
use axum::routing::get;
use jdr_core::ChangeAction;
use jdr_db::NewChange;
use jdr_shared::{NETWORK_PORT_MIN, NetworkMode, NetworkStatus, NetworkUpdate};

use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::Gm;
use crate::error::{AppError, field_error};
use crate::network::{NetworkError, explain};

pub fn routes() -> Router<AppState> {
    Router::new().route("/network", get(status).put(update))
}

async fn status(State(state): State<AppState>, Gm(_): Gm) -> ApiJson<NetworkStatus> {
    ApiJson(state.network.status().await)
}

async fn update(
    State(state): State<AppState>,
    Gm(gm): Gm,
    ApiJson(request): ApiJson<NetworkUpdate>,
) -> ApiResult<ApiJson<NetworkStatus>> {
    let before = state.network.status().await;
    let after = state
        .network
        .update(&state, request.enabled, request.port)
        .await
        .map_err(|error| match error {
            NetworkError::AlreadyExposed => AppError::Conflict(
                "Ce serveur écoute déjà sur le réseau : il n'y a rien à ouvrir.".into(),
            ),
            NetworkError::InvalidPort(_) => field_error(
                "port",
                &format!("Choisissez un port entre {NETWORK_PORT_MIN} et 65535."),
            ),
            NetworkError::Unavailable { port, source } => {
                field_error("port", &explain(port, &source))
            }
        })?;

    // Historique du serveur : seulement quand le partage change vraiment.
    let was_open = before.mode == NetworkMode::Shared;
    let is_open = after.mode == NetworkMode::Shared;
    if is_open && (!was_open || before.port != after.port) {
        let subject = format!("port {}", after.port);
        state
            .record(NewChange::on_server(
                Some(&gm),
                ChangeAction::NetworkOpened,
                &subject,
            ))
            .await;
    } else if was_open && !is_open {
        let subject = format!("port {}", before.port);
        state
            .record(NewChange::on_server(
                Some(&gm),
                ChangeAction::NetworkClosed,
                &subject,
            ))
            .await;
    }
    Ok(ApiJson(after))
}
