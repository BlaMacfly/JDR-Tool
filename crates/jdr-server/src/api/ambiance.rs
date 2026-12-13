//! Musiques d'ambiance : le MJ apporte les siennes (fichiers de son
//! appareil), en diffuse une ou coupe la musique. Les joueurs acceptés
//! reçoivent celle qui est diffusée dans la vue de la campagne
//! (`PlayerCampaignView::ambiance`) et en lisent le fichier, tant qu'elle
//! est diffusée ; chacun règle son volume sur son appareil.
//!
//! Le choix de la musique diffusée n'est pas noté dans l'historique : il
//! change souvent en cours de partie et ne modifie rien de la campagne. L'ajout
//! et le retrait d'une musique le sont.

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::rejection::QueryRejection;
use axum::extract::{DefaultBodyLimit, FromRequest, Path, Query, Request, State};
use axum::http::header::{
    ACCEPT_RANGES, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, ETAG, IF_NONE_MATCH,
    RANGE, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, put};
use jdr_core::ambiance::{
    MUSIC_CAMPAIGN_MAX_BYTES, MUSIC_MAX_BYTES, MUSIC_PER_CAMPAIGN_MAX, check_music_size,
    validate_music_title,
};
use jdr_core::{Ambiance, AudioFormat, ChangeAction, MusicError, MusicId, MusicTrack, Role};
use jdr_db::{DbError, NewChange, NewMusic, StoredMusic};
use jdr_shared::{AmbianceChange, Empty, MusicRename};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::campaigns::owned_campaign;
use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::{Gm, hex, identity};
use crate::error::{AppError, field_error};

const MUSIC_NOT_FOUND: &str =
    "Cette musique n'existe pas, ou vous n'avez pas le droit de l'entendre.";

/// Limite du corps d'un envoi : le poids maximal d'une musique, plus une
/// marge pour que notre propre contrôle (et son message clair) passe avant
/// celui d'axum.
const UPLOAD_BODY_LIMIT: usize = MUSIC_MAX_BYTES as usize + 64 * 1024;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/campaigns/{id}/ambiance", get(current).put(change))
        .route(
            "/campaigns/{id}/music",
            get(list)
                .post(upload)
                .layer(DefaultBodyLimit::max(UPLOAD_BODY_LIMIT)),
        )
        .route("/campaigns/{id}/music/{music}", put(rename).delete(remove))
        .route("/music/{id}", get(serve))
}

async fn current(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<Option<Ambiance>>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    Ok(ApiJson(state.db.ambiance(id).await?))
}

async fn change(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(change): ApiJson<AmbianceChange>,
) -> ApiResult<ApiJson<Option<Ambiance>>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let ambiance = state
        .db
        .set_ambiance(id, change.music)
        .await
        .map_err(|e| AppError::from_db(e, MUSIC_NOT_FOUND))?;
    Ok(ApiJson(ambiance))
}

async fn list(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<Vec<MusicTrack>>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    Ok(ApiJson(state.db.music_tracks(id).await?))
}

#[derive(Debug, Deserialize)]
struct UploadQuery {
    title: Option<String>,
}

/// Musique envoyée dans le corps de la requête, telle quelle, avec son type
/// en `Content-Type`.
///
/// Comme pour les images, le type déclaré doit être un type audio : une page
/// d'un autre site ne peut pas en envoyer sans le contrôle préalable du
/// navigateur. Le format retenu est celui reconnu dans le contenu.
struct MusicUpload {
    format: AudioFormat,
    data: Vec<u8>,
}

impl<S: Send + Sync> FromRequest<S> for MusicUpload {
    type Rejection = AppError;

    async fn from_request(request: Request, state: &S) -> Result<Self, AppError> {
        let declared = request
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .and_then(AudioFormat::from_media_type);
        if declared.is_none() {
            return Err(AppError::BadRequest(
                "Envoyez un fichier audio (en-tête Content-Type).".into(),
            ));
        }
        let bytes = Bytes::from_request(request, state)
            .await
            .map_err(|rejection| {
                if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
                    music_error(MusicError::TooLarge)
                } else {
                    AppError::BadRequest(format!("Fichier illisible : {}", rejection.body_text()))
                }
            })?;
        check_music_size(bytes.len() as u64).map_err(music_error)?;
        let format =
            AudioFormat::sniff(&bytes).ok_or(music_error(MusicError::UnsupportedFormat))?;
        Ok(Self {
            format,
            data: bytes.to_vec(),
        })
    }
}

fn music_error(error: MusicError) -> AppError {
    field_error("file", &error.to_string())
}

fn full_campaign() -> AppError {
    AppError::Conflict(format!(
        "La campagne a déjà assez de musiques ({MUSIC_PER_CAMPAIGN_MAX} au plus, {} Mo en \
         tout) : retirez-en avant d'en ajouter.",
        MUSIC_CAMPAIGN_MAX_BYTES / (1024 * 1024)
    ))
}

async fn upload(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    query: Result<Query<UploadQuery>, QueryRejection>,
    upload: MusicUpload,
) -> ApiResult<ApiJson<MusicTrack>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let Query(query) = query.map_err(|rejection| AppError::BadRequest(rejection.body_text()))?;
    let title = validate_music_title(query.title.as_deref().unwrap_or("Musique"))?;
    let music = NewMusic {
        title,
        format: upload.format,
        sha256: hex(&Sha256::digest(&upload.data)),
        data: upload.data,
    };
    let track = state.db.add_music(id, &music).await.map_err(|e| match e {
        DbError::Conflict => full_campaign(),
        other => AppError::from(other),
    })?;
    tracing::info!(%id, bytes = track.byte_size, "musique d'ambiance ajoutée");
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::MusicAdded,
            &track.title,
        ))
        .await;
    Ok(ApiJson(track))
}

fn music_id(raw: &str) -> ApiResult<MusicId> {
    raw.parse().map_err(|_| AppError::NotFound(MUSIC_NOT_FOUND))
}

async fn rename(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, music)): Path<(String, String)>,
    ApiJson(rename): ApiJson<MusicRename>,
) -> ApiResult<ApiJson<MusicTrack>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let title = validate_music_title(&rename.title)?;
    let track = state
        .db
        .rename_music(id, music_id(&music)?, &title)
        .await
        .map_err(|e| AppError::from_db(e, MUSIC_NOT_FOUND))?;
    Ok(ApiJson(track))
}

async fn remove(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, music)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<Empty>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let title = state
        .db
        .remove_music(id, music_id(&music)?)
        .await
        .map_err(|e| AppError::from_db(e, MUSIC_NOT_FOUND))?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::MusicRemoved,
            &title,
        ))
        .await;
    Ok(ApiJson(Empty {}))
}

/// Le MJ de la campagne entend toutes ses musiques ; un joueur accepté,
/// celle qu'elle diffuse.
async fn may_hear(state: &AppState, headers: &HeaderMap, music: &StoredMusic) -> ApiResult<bool> {
    if let Some(gm) = identity(state, headers, Role::Gm).await?
        && state.db.is_campaign_gm(music.campaign_id, gm.id).await?
    {
        return Ok(true);
    }
    if let Some(player) = identity(state, headers, Role::Player).await? {
        return Ok(state
            .db
            .player_may_hear_music(player.id, music.track.id)
            .await?);
    }
    Ok(false)
}

/// Plage demandée par l'en-tête `Range` : `None` pour tout le fichier (pas
/// d'en-tête, ou une forme non prise en charge, comme plusieurs plages),
/// `Some(Err)` si elle est hors du fichier, sinon le premier et le dernier
/// octet.
fn requested_range(headers: &HeaderMap, size: u64) -> Option<Result<(u64, u64), ()>> {
    let value = headers.get(RANGE)?.to_str().ok()?.trim();
    let spec = value.strip_prefix("bytes=")?.trim();
    if spec.contains(',') {
        return None;
    }
    let (start, end) = spec.split_once('-')?;
    let (start, end) = (start.trim(), end.trim());
    let range = if start.is_empty() {
        // Les `n` derniers octets.
        let suffix: u64 = end.parse().ok()?;
        if suffix == 0 || size == 0 {
            return Some(Err(()));
        }
        (size.saturating_sub(suffix), size - 1)
    } else {
        let start: u64 = start.parse().ok()?;
        let end = if end.is_empty() {
            size.saturating_sub(1)
        } else {
            end.parse::<u64>().ok()?.min(size.saturating_sub(1))
        };
        if start >= size || end < start {
            return Some(Err(()));
        }
        (start, end)
    };
    Some(Ok(range))
}

/// Une musique est immuable (la remplacer en crée une autre) : le navigateur
/// la garde pour lui seul, et la relit par plages pour la lecture en continu.
async fn serve(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let id = music_id(&id)?;
    let music = state
        .db
        .music(id)
        .await
        .map_err(|e| AppError::from_db(e, MUSIC_NOT_FOUND))?;
    if !may_hear(&state, &headers, &music).await? {
        return Err(AppError::NotFound(MUSIC_NOT_FOUND));
    }
    let etag = format!("\"{}\"", music.sha256);
    let builder = Response::builder()
        .header(CACHE_CONTROL, "private, max-age=31536000, immutable")
        .header(ETAG, &etag)
        .header(ACCEPT_RANGES, "bytes")
        .header(X_CONTENT_TYPE_OPTIONS, "nosniff");
    let cached = headers
        .get(IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.split(',').any(|tag| tag.trim() == etag));
    if cached {
        return Ok(builder
            .status(StatusCode::NOT_MODIFIED)
            .body(Body::empty())
            .expect("en-têtes valides"));
    }
    let size = music.track.byte_size;
    let builder = builder.header(CONTENT_TYPE, music.track.format.media_type());
    let response = match requested_range(&headers, size) {
        Some(Err(())) => builder
            .status(StatusCode::RANGE_NOT_SATISFIABLE)
            .header(CONTENT_RANGE, format!("bytes */{size}"))
            .body(Body::empty()),
        Some(Ok((start, end))) => {
            let data = state
                .db
                .music_bytes(id, start, end - start + 1)
                .await
                .map_err(|e| AppError::from_db(e, MUSIC_NOT_FOUND))?;
            builder
                .status(StatusCode::PARTIAL_CONTENT)
                .header(CONTENT_RANGE, format!("bytes {start}-{end}/{size}"))
                .header(CONTENT_LENGTH, data.len())
                .body(Body::from(data))
        }
        None => {
            let data = state
                .db
                .music_bytes(id, 0, size)
                .await
                .map_err(|e| AppError::from_db(e, MUSIC_NOT_FOUND))?;
            builder
                .header(CONTENT_LENGTH, data.len())
                .body(Body::from(data))
        }
    };
    Ok(response.expect("en-têtes valides"))
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    fn range(value: &str, size: u64) -> Option<Result<(u64, u64), ()>> {
        let mut headers = HeaderMap::new();
        headers.insert(RANGE, HeaderValue::from_str(value).unwrap());
        requested_range(&headers, size)
    }

    #[test]
    fn ranges_are_read_like_browsers_send_them() {
        assert_eq!(requested_range(&HeaderMap::new(), 100), None);
        assert_eq!(range("bytes=0-", 100), Some(Ok((0, 99))));
        assert_eq!(range("bytes=10-19", 100), Some(Ok((10, 19))));
        assert_eq!(range("bytes=90-500", 100), Some(Ok((90, 99))));
        assert_eq!(range("bytes=-10", 100), Some(Ok((90, 99))));
        assert_eq!(range("bytes=-500", 100), Some(Ok((0, 99))));
        assert_eq!(range("bytes=100-", 100), Some(Err(())));
        assert_eq!(range("bytes=20-10", 100), Some(Err(())));
        assert_eq!(range("bytes=-0", 100), Some(Err(())));
        assert_eq!(range("bytes=0-1,5-6", 100), None);
        assert_eq!(range("items=0-1", 100), None);
        assert_eq!(range("bytes=a-b", 100), None);
    }
}
