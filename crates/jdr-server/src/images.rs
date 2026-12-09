//! Réception et envoi des images (illustrations, portraits).

use axum::body::{Body, Bytes};
use axum::extract::{FromRequest, Request};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use jdr_core::image::{IMAGE_MAX_BYTES, check_byte_size, check_dimensions};
use jdr_core::{ImageError, ImageFormat, ImageInfo};
use jdr_db::{NewImage, StoredImage};
use sha2::{Digest, Sha256};

use crate::auth::hex;
use crate::error::{AppError, field_error};

/// Limite du corps des requêtes d'envoi d'image : la taille maximale d'une
/// image, plus une marge pour que notre propre contrôle (et son message clair)
/// passe avant celui d'axum.
pub const UPLOAD_BODY_LIMIT: usize = IMAGE_MAX_BYTES as usize + 64 * 1024;

/// Nom du champ désigné par les erreurs de validation d'une image.
const IMAGE_FIELD: &str = "image";

/// Image envoyée dans le corps de la requête, telle quelle (pas de formulaire
/// `multipart`), avec son type en `Content-Type`.
///
/// Comme pour le JSON, le type déclaré doit être un type d'image : une page
/// d'un autre site ne peut pas en envoyer sans le contrôle préalable du
/// navigateur. Le format réellement retenu est celui reconnu dans le contenu.
pub struct ImageUpload(pub NewImage);

impl<S: Send + Sync> FromRequest<S> for ImageUpload {
    type Rejection = AppError;

    async fn from_request(request: Request, state: &S) -> Result<Self, AppError> {
        let declared = request
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .and_then(ImageFormat::from_media_type);
        if declared.is_none() {
            return Err(AppError::BadRequest(
                "Envoyez une image PNG, JPEG, WebP ou GIF (en-tête Content-Type).".into(),
            ));
        }
        let bytes = Bytes::from_request(request, state)
            .await
            .map_err(|rejection| {
                if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
                    image_error(ImageError::TooLarge)
                } else {
                    AppError::BadRequest(format!("Image illisible : {}", rejection.body_text()))
                }
            })?;
        read_image(bytes.to_vec()).map(Self).map_err(image_error)
    }
}

fn image_error(error: ImageError) -> AppError {
    field_error(IMAGE_FIELD, &error.to_string())
}

/// Vérifie une image et calcule son empreinte.
pub fn read_image(data: Vec<u8>) -> Result<NewImage, ImageError> {
    let byte_size = u64::try_from(data.len()).unwrap_or(u64::MAX);
    check_byte_size(byte_size)?;
    let format = match imagesize::image_type(&data) {
        Ok(imagesize::ImageType::Png) => ImageFormat::Png,
        Ok(imagesize::ImageType::Jpeg) => ImageFormat::Jpeg,
        Ok(imagesize::ImageType::Webp) => ImageFormat::Webp,
        Ok(imagesize::ImageType::Gif) => ImageFormat::Gif,
        Ok(_) | Err(imagesize::ImageError::NotSupported) => {
            return Err(ImageError::UnsupportedFormat);
        }
        Err(_) => return Err(ImageError::Unreadable),
    };
    let size = imagesize::blob_size(&data).map_err(|_| ImageError::Unreadable)?;
    let side = |value: usize| u32::try_from(value).map_err(|_| ImageError::TooManyPixels);
    let (width, height) = (side(size.width)?, side(size.height)?);
    check_dimensions(width, height)?;

    Ok(NewImage {
        info: ImageInfo {
            format,
            width,
            height,
            byte_size,
        },
        sha256: hex(&Sha256::digest(&data)),
        data,
    })
}

/// Valeur de l'en-tête `ETag` d'une image : l'empreinte de son contenu.
fn etag(image: &StoredImage) -> String {
    format!("\"{}\"", image.sha256)
}

/// Vrai si le navigateur a déjà cette image (en-tête `If-None-Match`).
pub fn is_cached(headers: &HeaderMap, image: &StoredImage) -> bool {
    let etag = etag(image);
    headers
        .get(IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.split(',').any(|tag| tag.trim() == etag))
}

/// Réponse portant une image, ou `304` si le navigateur l'a déjà (`data` vide).
///
/// Une image ne change jamais : en remplacer une en crée une autre, sous un
/// autre identifiant. Le navigateur peut donc la garder indéfiniment — pour
/// lui seul (`private`), puisqu'elle n'est servie qu'à qui a le droit de la voir.
pub fn image_response(image: &StoredImage, data: Option<Vec<u8>>) -> Response {
    let builder = Response::builder()
        .header(CACHE_CONTROL, "private, max-age=31536000, immutable")
        .header(ETAG, etag(image))
        .header(X_CONTENT_TYPE_OPTIONS, "nosniff");
    match data {
        None => builder.status(StatusCode::NOT_MODIFIED).body(Body::empty()),
        Some(data) => builder
            .header(CONTENT_TYPE, image.info.format.media_type())
            .body(Body::from(data)),
    }
    .expect("en-têtes statiques valides")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PNG de 1 × 1 pixel.
    const PNG: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8,
        0xCF, 0xC0, 0xF0, 0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];

    #[test]
    fn reads_a_png() {
        let image = read_image(PNG.to_vec()).unwrap();
        assert_eq!(image.info.format, ImageFormat::Png);
        assert_eq!((image.info.width, image.info.height), (1, 1));
        assert_eq!(image.info.byte_size, PNG.len() as u64);
        assert_eq!(image.sha256.len(), 64);
    }

    #[test]
    fn rejects_what_is_not_an_accepted_image() {
        assert_eq!(read_image(vec![]).unwrap_err(), ImageError::Empty);
        assert_eq!(
            read_image(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>".to_vec()).unwrap_err(),
            ImageError::UnsupportedFormat
        );
        assert_eq!(
            read_image(b"pas une image du tout".to_vec()).unwrap_err(),
            ImageError::UnsupportedFormat
        );
        // Un en-tête PNG tronqué.
        assert_eq!(
            read_image(PNG[..12].to_vec()).unwrap_err(),
            ImageError::Unreadable
        );
    }

    #[test]
    fn rejects_huge_dimensions() {
        let mut png = PNG.to_vec();
        // Largeur (octets 16 à 19 de l'en-tête IHDR) : 9000 pixels.
        png[16..20].copy_from_slice(&9000u32.to_be_bytes());
        assert_eq!(read_image(png).unwrap_err(), ImageError::TooManyPixels);
    }
}
