//! Images importées (illustrations, portraits) : formats acceptés et limites.
//!
//! L'interface s'en sert pour prévenir l'utilisateur avant l'envoi ; le
//! serveur, qui seul fait foi, reconnaît le format au contenu du fichier et non
//! à son nom.

use serde::{Deserialize, Serialize};

/// Taille maximale d'une image importée.
pub const IMAGE_MAX_BYTES: u64 = 10 * 1024 * 1024;

/// Largeur ou hauteur maximale, en pixels. Au-delà, l'image pèserait trop
/// lourd une fois décodée par les navigateurs des joueurs.
pub const IMAGE_MAX_SIDE: u32 = 8192;

/// Formats d'image acceptés.
///
/// SVG est volontairement absent : un fichier SVG peut contenir des scripts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageFormat {
    Png,
    Jpeg,
    Webp,
    Gif,
}

impl ImageFormat {
    pub const ALL: [Self; 4] = [Self::Png, Self::Jpeg, Self::Webp, Self::Gif];

    /// Type de média (`Content-Type`).
    pub const fn media_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
            Self::Gif => "image/gif",
        }
    }

    pub fn from_media_type(media_type: &str) -> Option<Self> {
        let essence = media_type.split(';').next().unwrap_or_default().trim();
        Self::ALL
            .into_iter()
            .find(|format| format.media_type().eq_ignore_ascii_case(essence))
    }

    /// Liste des types acceptés, pour l'attribut `accept` d'un champ de fichier.
    pub fn accept_attribute() -> String {
        Self::ALL.map(Self::media_type).join(",")
    }
}

/// Description d'une image valide, telle que le serveur l'a lue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageInfo {
    pub format: ImageFormat,
    pub width: u32,
    pub height: u32,
    pub byte_size: u64,
}

/// Raison du refus d'une image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ImageError {
    #[error("Le fichier est vide.")]
    Empty,
    #[error("L'image dépasse 10 Mo.")]
    TooLarge,
    #[error("Format non pris en charge : choisissez une image PNG, JPEG, WebP ou GIF.")]
    UnsupportedFormat,
    #[error("L'image dépasse 8192 pixels de côté.")]
    TooManyPixels,
    #[error("Le fichier n'est pas une image lisible.")]
    Unreadable,
}

/// Vérifie la taille annoncée d'un fichier avant de l'envoyer.
pub fn check_byte_size(byte_size: u64) -> Result<(), ImageError> {
    match byte_size {
        0 => Err(ImageError::Empty),
        size if size > IMAGE_MAX_BYTES => Err(ImageError::TooLarge),
        _ => Ok(()),
    }
}

/// Vérifie les dimensions d'une image.
pub fn check_dimensions(width: u32, height: u32) -> Result<(), ImageError> {
    if width == 0 || height == 0 {
        return Err(ImageError::Unreadable);
    }
    if width > IMAGE_MAX_SIDE || height > IMAGE_MAX_SIDE {
        return Err(ImageError::TooManyPixels);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_types_round_trip() {
        for format in ImageFormat::ALL {
            assert_eq!(
                ImageFormat::from_media_type(format.media_type()),
                Some(format)
            );
        }
        assert_eq!(
            ImageFormat::from_media_type("IMAGE/PNG; charset=binary"),
            Some(ImageFormat::Png)
        );
        assert_eq!(ImageFormat::from_media_type("image/svg+xml"), None);
        assert_eq!(ImageFormat::from_media_type("application/json"), None);
        assert_eq!(
            ImageFormat::accept_attribute(),
            "image/png,image/jpeg,image/webp,image/gif"
        );
    }

    #[test]
    fn sizes_are_bounded() {
        assert_eq!(check_byte_size(0), Err(ImageError::Empty));
        assert_eq!(check_byte_size(IMAGE_MAX_BYTES), Ok(()));
        assert_eq!(
            check_byte_size(IMAGE_MAX_BYTES + 1),
            Err(ImageError::TooLarge)
        );
        assert_eq!(check_dimensions(IMAGE_MAX_SIDE, 1), Ok(()));
        assert_eq!(
            check_dimensions(IMAGE_MAX_SIDE + 1, 1),
            Err(ImageError::TooManyPixels)
        );
        assert_eq!(check_dimensions(0, 10), Err(ImageError::Unreadable));
    }
}
