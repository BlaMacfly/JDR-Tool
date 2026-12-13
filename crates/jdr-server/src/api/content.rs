//! Packs de contenu ([`jdr_core::pack`]) : bibliothèque du serveur, ajout
//! d'un pack à une campagne, campagne neuve à partir d'un pack, pack fait
//! d'une campagne. Réservé au MJ.

use std::collections::HashMap;

use axum::Router;
use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use jdr_core::export::IMPORT_MAX_BYTES;
use jdr_core::pack::{ContentPack, PackHeader, PackManifest, pack_file_name};
use jdr_core::{Campaign, ChangeAction, ImportError};
use jdr_db::{NewChange, NewImage, PackError};
use jdr_shared::{AppliedPack, ApplyPackRequest, LibraryPack, PackExportRequest, PackReport};
use uuid::Uuid;

use super::campaigns::{CAMPAIGN_NOT_FOUND, owned_campaign};
use super::exchange::{decoded_images, generator, import_error, json_file};
use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::Gm;
use crate::error::{AppError, field_error};

const PACK_NOT_FOUND: &str = "Ce pack n'est pas dans la bibliothèque.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/library",
            get(library)
                .post(install)
                .layer(DefaultBodyLimit::max(IMPORT_MAX_BYTES as usize + 64 * 1024)),
        )
        .route("/library/{id}", delete(remove))
        .route("/library/{id}/file", get(file))
        .route("/library/{id}/campaign", post(new_campaign))
        .route("/campaigns/{id}/content", get(applied).post(apply))
        .route("/campaigns/{id}/content/pack", post(make_pack))
}

/// Lit un pack : un fichier de ce format, d'une version que ce programme
/// connaît, entièrement valide.
fn parse(body: &[u8]) -> Result<ContentPack, ImportError> {
    let pack = match serde_json::from_slice::<ContentPack>(body) {
        Ok(pack) => pack,
        Err(error) => {
            // Le contenu ne correspond pas : l'en-tête dit pourquoi, s'il est
            // lisible (export de campagne, version plus récente…).
            let header = serde_json::from_slice::<PackHeader>(body).map_err(|_| {
                ImportError::Invalid("Ce fichier n'est pas un pack de contenu de JDR Tool.".into())
            })?;
            header.check()?;
            return Err(ImportError::Malformed(error.to_string()));
        }
    };
    pack.validated()
}

fn images_of(pack: &ContentPack) -> Result<HashMap<String, NewImage>, ImportError> {
    let used = pack.used_images();
    decoded_images(&pack.images, |sha256| used.contains(sha256))
}

fn pack_id(raw: &str) -> ApiResult<Uuid> {
    raw.parse().map_err(|_| AppError::NotFound(PACK_NOT_FOUND))
}

fn pack_error(error: PackError) -> AppError {
    match error {
        PackError::Refused(message) => AppError::Conflict(message),
        PackError::Db(error) => AppError::from_db(error, PACK_NOT_FOUND),
    }
}

/// Le pack rangé dans la bibliothèque, relu et revérifié (il a pu être
/// rangé par une version antérieure).
async fn stored_pack(state: &AppState, id: Uuid) -> ApiResult<ContentPack> {
    let data = state
        .db
        .content_pack_file(id)
        .await
        .map_err(|e| AppError::from_db(e, PACK_NOT_FOUND))?;
    parse(&data).map_err(|error| {
        AppError::Conflict(format!(
            "Le pack rangé dans la bibliothèque est illisible : {error}"
        ))
    })
}

async fn library(
    State(state): State<AppState>,
    Gm(_gm): Gm,
) -> ApiResult<ApiJson<Vec<LibraryPack>>> {
    Ok(ApiJson(state.db.content_packs().await?))
}

async fn install(
    State(state): State<AppState>,
    Gm(gm): Gm,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> ApiResult<(StatusCode, ApiJson<LibraryPack>)> {
    let body = json_file(&headers, body)?;
    let pack = parse(&body).map_err(import_error)?;
    images_of(&pack).map_err(import_error)?;
    let installed = state
        .db
        .install_content_pack(&pack, &body, &gm)
        .await
        .map_err(pack_error)?;
    tracing::info!(id = %pack.pack.id, name = %pack.pack.name, "pack de contenu ajouté à la bibliothèque");
    Ok((StatusCode::CREATED, ApiJson(installed)))
}

async fn remove(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let id = pack_id(&id)?;
    state
        .db
        .remove_content_pack(id, &gm)
        .await
        .map_err(|e| AppError::from_db(e, PACK_NOT_FOUND))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn file(
    State(state): State<AppState>,
    Gm(_gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let id = pack_id(&id)?;
    let pack = state
        .db
        .content_pack(id)
        .await
        .map_err(|e| AppError::from_db(e, PACK_NOT_FOUND))?;
    let data = state
        .db
        .content_pack_file(id)
        .await
        .map_err(|e| AppError::from_db(e, PACK_NOT_FOUND))?;
    // Nom réduit à des lettres, chiffres et tirets : sans risque dans l'en-tête.
    let file_name = pack_file_name(&pack.manifest.name);
    Ok((
        [
            (CONTENT_TYPE, "application/json; charset=utf-8".to_owned()),
            (
                CONTENT_DISPOSITION,
                format!("attachment; filename=\"{file_name}\""),
            ),
            (CACHE_CONTROL, "no-store".to_owned()),
        ],
        data,
    )
        .into_response())
}

/// Une campagne neuve faite du pack seul : ses règles et ses personnages.
async fn new_campaign(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<(StatusCode, ApiJson<Campaign>)> {
    let id = pack_id(&id)?;
    let pack = stored_pack(&state, id).await?;
    let images = images_of(&pack).map_err(import_error)?;
    let manifest = pack.pack.clone();
    let campaign = state
        .db
        .import_campaign(&pack.into_campaign(), &images, &gm)
        .await?;
    state.db.note_content_pack(campaign.id, &manifest).await?;
    tracing::info!(id = %campaign.id, pack = %manifest.id, "campagne créée à partir d'un pack");
    Ok((StatusCode::CREATED, ApiJson(campaign)))
}

async fn applied(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<Vec<AppliedPack>>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    Ok(ApiJson(state.db.applied_content_packs(id).await?))
}

async fn apply(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(request): ApiJson<ApplyPackRequest>,
) -> ApiResult<ApiJson<PackReport>> {
    let campaign = owned_campaign(&state, &gm, &id).await?;
    let pack = stored_pack(&state, request.pack).await?;
    let images = images_of(&pack).map_err(|error| {
        AppError::Conflict(format!(
            "Le pack rangé dans la bibliothèque est illisible : {error}"
        ))
    })?;
    let report = state
        .db
        .apply_content_pack(campaign, &pack, &images, &gm)
        .await
        .map_err(|error| match error {
            PackError::Db(error) => AppError::from_db(error, CAMPAIGN_NOT_FOUND),
            refused => pack_error(refused),
        })?;
    tracing::info!(%campaign, pack = %pack.pack.id, "pack de contenu ajouté à la campagne");
    Ok(ApiJson(report))
}

/// Un pack fait des règles de la campagne et des personnages choisis, rangé
/// dans la bibliothèque.
async fn make_pack(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(request): ApiJson<PackExportRequest>,
) -> ApiResult<(StatusCode, ApiJson<LibraryPack>)> {
    let campaign = owned_campaign(&state, &gm, &id).await?;
    let manifest = PackManifest {
        id: request.id.unwrap_or_else(Uuid::now_v7),
        name: request.name.trim().to_owned(),
        version: request.version.trim().to_owned(),
        author: request.author.trim().to_owned(),
        description: request.description.trim().to_owned(),
        license: request.license.trim().to_owned(),
    };
    let pack = state
        .db
        .export_content_pack(campaign, manifest, &request.characters, &generator())
        .await
        .map_err(|error| match error {
            PackError::Db(error) => AppError::from_db(error, CAMPAIGN_NOT_FOUND),
            refused => pack_error(refused),
        })?
        .validated()
        .map_err(|error| field_error("pack", &error.to_string()))?;
    let data = serde_json::to_vec_pretty(&pack)
        .map_err(|error| AppError::Internal(format!("pack : {error}")))?;
    let installed = state
        .db
        .install_content_pack(&pack, &data, &gm)
        .await
        .map_err(pack_error)?;
    state
        .record(NewChange::in_campaign(
            campaign,
            &gm,
            ChangeAction::CampaignExported,
            &format!("pack « {} » {}", pack.pack.name, pack.pack.version),
        ))
        .await;
    Ok((StatusCode::CREATED, ApiJson(installed)))
}
