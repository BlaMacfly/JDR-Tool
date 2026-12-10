//! Packs de ressources : bibliothèque du MJ, packs des campagnes, et service
//! des fichiers (avec reprise par plages) aux joueurs.

use std::collections::HashSet;

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, Request, State};
use axum::http::{HeaderValue, header};
use axum::response::Response;
use axum::routing::{get, post};
use jdr_core::{ChangeAction, Role};
use jdr_db::{CAMPAIGN_PACKS_MAX, NewChange};
use jdr_shared::{CampaignPacks, PackManifest, PacksView, valid_pack_component};
use tower::ServiceExt as _;
use tower_http::services::ServeFile;

use super::campaigns::owned_campaign;
use super::player::approved_campaign;
use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::{Gm, Player, identity};
use crate::error::{AppError, field_error};

const NOT_FOUND: &str = "Ce fichier n'existe pas, ou vous n'y avez pas accès.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/packs", get(library))
        .route("/packs/scan", post(scan))
        .route("/packs/{pack}/files/{*path}", get(file))
        .route(
            "/campaigns/{id}/packs",
            get(campaign_packs).put(set_campaign_packs),
        )
        .route("/player/campaigns/{id}/packs", get(player_packs))
}

fn unreadable(error: std::io::Error) -> AppError {
    AppError::Internal(format!("dossier des packs illisible : {error}"))
}

async fn library(State(state): State<AppState>, Gm(_): Gm) -> ApiResult<ApiJson<PacksView>> {
    Ok(ApiJson(state.packs.view().await.map_err(unreadable)?))
}

async fn scan(State(state): State<AppState>, Gm(_): Gm) -> ApiResult<ApiJson<PacksView>> {
    state.packs.scan().await.map_err(unreadable)?;
    Ok(ApiJson(state.packs.view().await.map_err(unreadable)?))
}

async fn campaign_packs(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<CampaignPacks>> {
    let campaign = owned_campaign(&state, &gm, &id).await?;
    Ok(ApiJson(CampaignPacks {
        packs: state.db.campaign_packs(campaign).await?,
    }))
}

async fn set_campaign_packs(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(request): ApiJson<CampaignPacks>,
) -> ApiResult<ApiJson<CampaignPacks>> {
    let campaign = owned_campaign(&state, &gm, &id).await?;
    let known: HashSet<String> = state
        .packs
        .manifests()
        .await
        .map_err(unreadable)?
        .into_iter()
        .map(|m| m.name)
        .collect();
    let mut seen = HashSet::new();
    let mut packs = Vec::new();
    for name in request.packs {
        if !valid_pack_component(&name) || !known.contains(&name) {
            return Err(field_error(
                "packs",
                &format!(
                    "Le pack « {name} » n'est pas dans la bibliothèque : relisez le dossier des packs."
                ),
            ));
        }
        if seen.insert(name.clone()) {
            packs.push(name);
        }
    }
    if packs.len() > CAMPAIGN_PACKS_MAX {
        return Err(field_error(
            "packs",
            &format!("Une campagne demande au plus {CAMPAIGN_PACKS_MAX} packs."),
        ));
    }
    let before = state.db.campaign_packs(campaign).await?;
    state.db.set_campaign_packs(campaign, &packs).await?;
    if before != packs {
        let subject = if packs.is_empty() {
            "aucun pack".to_owned()
        } else {
            packs.join(", ")
        };
        state
            .record(NewChange::in_campaign(
                campaign,
                &gm,
                ChangeAction::PacksChanged,
                &subject,
            ))
            .await;
    }
    Ok(ApiJson(CampaignPacks { packs }))
}

/// Manifestes des packs de la campagne : ce que l'application du joueur
/// télécharge en rejoignant la partie.
async fn player_packs(
    State(state): State<AppState>,
    Player(player): Player,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<Vec<PackManifest>>> {
    let campaign = approved_campaign(&state, &player, &id).await?;
    let wanted = state.db.campaign_packs(campaign.id).await?;
    let manifests = state.packs.manifests().await.map_err(unreadable)?;
    Ok(ApiJson(
        wanted
            .iter()
            .filter_map(|name| manifests.iter().find(|m| &m.name == name).cloned())
            .collect(),
    ))
}

/// Un fichier de pack : au MJ, ou à un joueur accepté dans une campagne qui
/// demande ce pack. Les requêtes `Range` permettent de reprendre un
/// téléchargement interrompu.
async fn file(
    State(state): State<AppState>,
    Path((pack, path)): Path<(String, String)>,
    request: Request,
) -> ApiResult<Response> {
    let headers = request.headers();
    let allowed = if identity(&state, headers, Role::Gm).await?.is_some() {
        true
    } else if let Some(player) = identity(&state, headers, Role::Player).await? {
        state.db.player_may_read_pack(player.id, &pack).await?
    } else {
        return Err(AppError::Unauthorized(
            "Connectez-vous à la campagne pour recevoir ses ressources.",
        ));
    };
    if !allowed {
        return Err(AppError::NotFound(NOT_FOUND));
    }
    let Some(file) = state.packs.file(&pack, &path).await.map_err(unreadable)? else {
        return Err(AppError::NotFound(NOT_FOUND));
    };
    let response = match ServeFile::new(file).oneshot(request).await {
        Ok(response) => response,
        Err(never) => match never {},
    };
    let (mut parts, body) = response.into_parts();
    parts.headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-cache"),
    );
    Ok(Response::from_parts(parts, Body::new(body)))
}
