//! Export et import de campagnes (format `jdr_core::export`).

use std::collections::HashMap;

use axum::Router;
use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use jdr_core::export::{ExportHeader, ExportedImage, IMPORT_MAX_BYTES, export_file_name};
use jdr_core::maps::tile_pixels;
use jdr_core::{Campaign, CampaignExport, ChangeAction, ImportError};
use jdr_db::{NewChange, NewImage};

use super::campaigns::{CAMPAIGN_NOT_FOUND, owned_campaign};
use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::Gm;
use crate::error::{AppError, field_error};
use crate::images::read_image;

/// Champ désigné par les refus d'import.
const FILE_FIELD: &str = "file";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/campaigns/{id}/export", get(export))
        .route(
            "/campaigns/import",
            post(import).layer(DefaultBodyLimit::max(IMPORT_MAX_BYTES as usize + 64 * 1024)),
        )
}

pub(super) fn generator() -> String {
    format!("JDR Tool {}", env!("CARGO_PKG_VERSION"))
}

async fn export(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let export = state
        .db
        .export_campaign(id, &generator())
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    let body = serde_json::to_vec_pretty(&export)
        .map_err(|error| AppError::Internal(format!("export : {error}")))?;
    // Nom réduit à des lettres, chiffres et tirets : sans risque dans l'en-tête.
    let file_name = export_file_name(&export.campaign.name);
    tracing::info!(%id, bytes = body.len(), "campagne exportée");
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::CampaignExported,
            &export.campaign.name,
        ))
        .await;
    Ok((
        [
            (CONTENT_TYPE, "application/json; charset=utf-8".to_owned()),
            (
                CONTENT_DISPOSITION,
                format!("attachment; filename=\"{file_name}\""),
            ),
            (CACHE_CONTROL, "no-store".to_owned()),
        ],
        body,
    )
        .into_response())
}

pub(super) fn import_error(error: ImportError) -> AppError {
    field_error(FILE_FIELD, &error.to_string())
}

/// Lit le fichier envoyé : un export de campagne, d'un format que ce programme
/// connaît.
fn parse(body: &[u8]) -> Result<CampaignExport, ImportError> {
    match serde_json::from_slice::<CampaignExport>(body) {
        Ok(export) => Ok(export),
        Err(error) => {
            // Le contenu ne correspond pas : l'en-tête dit pourquoi, s'il est
            // lisible (autre type de fichier, version plus récente…).
            let header = serde_json::from_slice::<ExportHeader>(body)
                .map_err(|_| ImportError::NotAnExport)?;
            header.check()?;
            Err(ImportError::Malformed(error.to_string()))
        }
    }
}

/// Vérifie les images utilisées par l'export : base64, empreinte, format réel.
fn checked_images(export: &CampaignExport) -> Result<HashMap<String, NewImage>, ImportError> {
    let used = export.used_images();
    decoded_images(&export.images, |sha256| used.contains(sha256))
}

/// Décode et vérifie les images `exported` utilisées (`used`).
pub(super) fn decoded_images(
    exported: &[ExportedImage],
    used: impl Fn(&str) -> bool,
) -> Result<HashMap<String, NewImage>, ImportError> {
    let mut images = HashMap::new();
    for exported in exported.iter().filter(|image| used(&image.sha256)) {
        let short = &exported.sha256[..12];
        let data = BASE64.decode(&exported.data).map_err(|_| {
            ImportError::Invalid(format!("Image {short}… : contenu base64 invalide."))
        })?;
        let image = read_image(data)
            .map_err(|error| ImportError::Invalid(format!("Image {short}… : {error}")))?;
        if image.sha256 != exported.sha256 {
            return Err(ImportError::Invalid(format!(
                "Image {short}… : le contenu ne correspond pas à son empreinte (fichier modifié ou abîmé)."
            )));
        }
        images.insert(exported.sha256.clone(), image);
    }
    Ok(images)
}

/// Chaque tuile d'un fond a exactement la taille que sa place lui donne,
/// comme à l'envoi depuis l'éditeur.
fn check_tiles(
    export: &CampaignExport,
    images: &HashMap<String, NewImage>,
) -> Result<(), ImportError> {
    let Some(world) = &export.world else {
        return Ok(());
    };
    for (index, map) in world.maps.iter().enumerate() {
        for tile in &map.tiles {
            let expected = tile_pixels(map.width, map.height, tile.level, tile.x, tile.y);
            let found = images
                .get(&tile.image)
                .map(|image| (image.info.width, image.info.height));
            if found.is_none() || found != expected {
                return Err(ImportError::Invalid(format!(
                    "Carte {} (« {} ») : la tuile du niveau {}, {} × {}, n'a pas la bonne taille.",
                    index + 1,
                    map.name,
                    tile.level,
                    tile.x,
                    tile.y
                )));
            }
        }
    }
    Ok(())
}

/// Le fichier JSON envoyé dans le corps d'une requête (export ou pack).
pub(super) fn json_file(
    headers: &HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> ApiResult<Bytes> {
    // Comme pour toute écriture : un type JSON, que le navigateur ne laisse pas
    // envoyer d'un autre site sans contrôle préalable.
    let is_json = headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|essence| essence.trim().eq_ignore_ascii_case("application/json"));
    if !is_json {
        return Err(AppError::BadRequest(
            "Envoyez le fichier (en-tête Content-Type: application/json).".into(),
        ));
    }
    body.map_err(|rejection| {
        if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
            field_error(
                FILE_FIELD,
                &format!(
                    "Le fichier dépasse {} Mo.",
                    IMPORT_MAX_BYTES / (1024 * 1024)
                ),
            )
        } else {
            AppError::BadRequest(format!("Fichier illisible : {}", rejection.body_text()))
        }
    })
}

async fn import(
    State(state): State<AppState>,
    Gm(gm): Gm,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> ApiResult<(StatusCode, ApiJson<Campaign>)> {
    let body = json_file(&headers, body)?;
    let export = parse(&body)
        .and_then(CampaignExport::validated)
        .map_err(import_error)?;
    let images = checked_images(&export).map_err(import_error)?;
    check_tiles(&export, &images).map_err(import_error)?;
    let campaign = state.db.import_campaign(&export, &images, &gm).await?;
    tracing::info!(
        id = %campaign.id,
        name = %campaign.name,
        characters = export.characters.len(),
        "campagne importée"
    );
    Ok((StatusCode::CREATED, ApiJson(campaign)))
}
