//! API HTTP (`/api/...`).
//!
//! Chaque route déclare qui peut l'appeler par les extracteurs qu'elle
//! demande : [`Gm`](crate::auth::Gm) pour le maître du jeu,
//! [`Player`](crate::auth::Player) pour un joueur, aucun pour les routes
//! publiques (santé du serveur, recherche d'une campagne par son code,
//! connexion). Les droits sont ainsi vérifiés par le serveur à chaque requête,
//! quelle que soit l'interface qui l'émet.

mod abilities;
mod ambiance;
mod auth;
mod backups;
mod campaigns;
mod characters;
pub(crate) mod chronicle;
mod content;
mod dice;
mod exchange;
mod history;
mod images;
mod items;
mod join;
mod journal;
mod live;
mod magic;
mod maps;
mod market;
mod members;
mod network;
mod packs;
mod player;
mod remote;
mod sessions;
mod society;
mod stats;
mod world;

use axum::extract::FromRequest;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use jdr_shared::Health;
use serde::Serialize;

use crate::AppState;
use crate::error::AppError;

/// Extracteur JSON dont les refus suivent le format d'erreur de l'API.
///
/// Il exige l'en-tête `Content-Type: application/json` : c'est ce qui empêche
/// une page d'un autre site d'écrire sur le serveur au moyen d'un simple
/// formulaire.
#[derive(FromRequest)]
#[from_request(via(Json), rejection(AppError))]
pub(crate) struct ApiJson<T>(pub T);

impl<T: Serialize> IntoResponse for ApiJson<T> {
    fn into_response(self) -> Response {
        Json(self.0).into_response()
    }
}

pub(crate) type ApiResult<T> = Result<T, AppError>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/health", get(health))
        // L'état du tunnel n'est servi que par le tunnel de l'application,
        // devant le serveur du MJ ; ici, il n'y en a pas. Une réponse vide
        // plutôt qu'un 404 : la page du joueur la demande à chaque visite.
        .route(
            "/tunnel/status",
            get(|| async { axum::http::StatusCode::NO_CONTENT }),
        )
        .merge(abilities::routes())
        .merge(items::routes())
        .merge(market::routes())
        .merge(journal::routes())
        .merge(live::routes())
        .merge(ambiance::routes())
        .merge(auth::routes())
        .merge(backups::routes())
        .merge(campaigns::routes())
        .merge(characters::routes())
        .merge(content::routes())
        .merge(dice::routes())
        .merge(exchange::routes())
        .merge(history::routes())
        .merge(images::routes())
        .merge(join::routes())
        .merge(members::routes())
        .merge(network::routes())
        .merge(remote::routes())
        .merge(packs::routes())
        .merge(player::routes())
        .merge(sessions::routes())
        .merge(stats::routes())
        .merge(world::routes())
        .merge(maps::routes())
        .merge(magic::routes())
        .merge(society::routes())
        .merge(chronicle::routes())
        .fallback(unknown_route)
}

async fn unknown_route() -> AppError {
    AppError::NotFound("Cette route de l'API n'existe pas.")
}

async fn health() -> ApiJson<Health> {
    ApiJson(Health {
        name: "JDR Tool".into(),
        version: env!("CARGO_PKG_VERSION").into(),
    })
}
