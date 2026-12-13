//! Musiques d'ambiance : chaque campagne a les siennes, apportées par le MJ
//! (fichiers de son appareil), et en diffuse une à toute la table.
//!
//! JDR Tool ne fournit aucune musique : le MJ choisit les siennes, et répond
//! du droit de les faire entendre. Chacun les entend au volume réglé sur son
//! appareil.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::MusicId;
use crate::validation::{Collector, ValidationErrors, collapse_spaces};

/// Poids maximal d'une musique : 50 Mo (une heure en MP3 à 112 kbit/s, une
/// dizaine de minutes en FLAC).
pub const MUSIC_MAX_BYTES: u64 = 50 * 1024 * 1024;

/// Nombre maximal de musiques dans une campagne.
pub const MUSIC_PER_CAMPAIGN_MAX: usize = 100;

/// Poids maximal de toutes les musiques d'une campagne : 300 Mo. Elles sont
/// dans la base, donc dans chaque sauvegarde (dix gardées).
pub const MUSIC_CAMPAIGN_MAX_BYTES: u64 = 300 * 1024 * 1024;

/// Longueur maximale du titre d'une musique.
pub const MUSIC_TITLE_MAX: usize = 80;

/// Formats acceptés à l'envoi, tels qu'on les présente à l'utilisateur.
pub const MUSIC_FORMATS_LABEL: &str = "MP3, OGG, Opus, WAV, FLAC, M4A ou WebM";

/// Attribut `accept` du choix de fichier.
pub const MUSIC_ACCEPT: &str = "audio/*,.mp3,.ogg,.oga,.opus,.wav,.flac,.m4a,.aac,.mp4,.webm,.weba";

coded_enum! {
    /// Format d'un fichier de musique, reconnu à son contenu.
    AudioFormat {
        Mp3 => "mp3", "MP3", "MP3";
        Ogg => "ogg", "Ogg (Vorbis ou Opus)", "Ogg";
        Wav => "wav", "WAV", "WAV";
        Flac => "flac", "FLAC", "FLAC";
        M4a => "m4a", "M4A (AAC)", "M4A";
        Webm => "webm", "WebM", "WebM";
    }
}

impl AudioFormat {
    /// Type MIME servi aux navigateurs.
    pub const fn media_type(self) -> &'static str {
        match self {
            Self::Mp3 => "audio/mpeg",
            Self::Ogg => "audio/ogg",
            Self::Wav => "audio/wav",
            Self::Flac => "audio/flac",
            Self::M4a => "audio/mp4",
            Self::Webm => "audio/webm",
        }
    }

    /// Format annoncé par un type MIME (en-tête `Content-Type`, type d'un
    /// fichier choisi dans le navigateur).
    pub fn from_media_type(value: &str) -> Option<Self> {
        let essence = value.split(';').next()?.trim().to_ascii_lowercase();
        Some(match essence.as_str() {
            "audio/mpeg" | "audio/mp3" | "audio/mpeg3" | "audio/x-mpeg" | "audio/x-mp3" => {
                Self::Mp3
            }
            "audio/ogg" | "audio/opus" | "audio/vorbis" | "application/ogg" => Self::Ogg,
            "audio/wav" | "audio/wave" | "audio/x-wav" | "audio/vnd.wave" => Self::Wav,
            "audio/flac" | "audio/x-flac" => Self::Flac,
            "audio/mp4" | "audio/x-m4a" | "audio/m4a" | "audio/aac" | "audio/x-aac" => Self::M4a,
            "audio/webm" | "video/webm" => Self::Webm,
            _ => return None,
        })
    }

    /// Format probable d'un fichier d'après son extension, quand le système
    /// n'en donne pas le type.
    pub fn from_file_name(name: &str) -> Option<Self> {
        let (_, extension) = name.rsplit_once('.')?;
        Some(match extension.to_ascii_lowercase().as_str() {
            "mp3" => Self::Mp3,
            "ogg" | "oga" | "opus" => Self::Ogg,
            "wav" | "wave" => Self::Wav,
            "flac" => Self::Flac,
            "m4a" | "aac" | "mp4" => Self::M4a,
            "webm" | "weba" => Self::Webm,
            _ => return None,
        })
    }

    /// Reconnaît le format au début du fichier. Le format retenu est toujours
    /// celui du contenu, jamais celui annoncé.
    pub fn sniff(data: &[u8]) -> Option<Self> {
        let starts = |prefix: &[u8]| data.starts_with(prefix);
        if starts(b"ID3") {
            return Some(Self::Mp3);
        }
        if starts(b"OggS") {
            return Some(Self::Ogg);
        }
        if starts(b"fLaC") {
            return Some(Self::Flac);
        }
        if starts(b"RIFF") && data.get(8..12) == Some(b"WAVE") {
            return Some(Self::Wav);
        }
        if starts(&[0x1A, 0x45, 0xDF, 0xA3]) {
            return Some(Self::Webm);
        }
        if data.get(4..8) == Some(b"ftyp") {
            return Some(Self::M4a);
        }
        // MP3 sans étiquette ID3 : mot de synchronisation d'une trame MPEG
        // couche III (11 bits à 1, version connue, couche 01).
        if let [first, second, ..] = data
            && *first == 0xFF
            && second & 0xE0 == 0xE0
            && (second >> 3) & 0b11 != 0b01
            && (second >> 1) & 0b11 == 0b01
        {
            return Some(Self::Mp3);
        }
        None
    }
}

/// Pourquoi une musique est refusée.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MusicError {
    #[error("Le fichier est vide.")]
    Empty,
    #[error("Une musique ne doit pas dépasser 50 Mo.")]
    TooLarge,
    #[error("Format non reconnu : envoyez un fichier MP3, OGG, Opus, WAV, FLAC, M4A ou WebM.")]
    UnsupportedFormat,
}

/// Vérifie le poids d'une musique avant même de l'envoyer.
pub fn check_music_size(byte_size: u64) -> Result<(), MusicError> {
    match byte_size {
        0 => Err(MusicError::Empty),
        size if size > MUSIC_MAX_BYTES => Err(MusicError::TooLarge),
        _ => Ok(()),
    }
}

/// Titre proposé pour un fichier : son nom sans l'extension, les `_` changés
/// en espaces.
pub fn music_title_from_file(name: &str) -> String {
    let stem = match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() && AudioFormat::from_file_name(name).is_some() => stem,
        _ => name,
    };
    let title: String = collapse_spaces(&stem.replace('_', " "))
        .chars()
        .filter(|c| !c.is_control())
        .take(MUSIC_TITLE_MAX)
        .collect();
    let title = title.trim().to_owned();
    if title.is_empty() {
        "Musique".to_owned()
    } else {
        title
    }
}

/// Vérifie le titre d'une musique et le renvoie nettoyé.
pub fn validate_music_title(title: &str) -> Result<String, ValidationErrors> {
    let title = collapse_spaces(title);
    let mut errors = Collector::default();
    if title.is_empty() {
        errors.push("title", "Donnez un titre à la musique.");
    }
    errors.max_chars("title", &title, MUSIC_TITLE_MAX);
    errors.no_control("title", &title);
    errors.finish().map(|()| title)
}

/// Une musique de la campagne (sans son contenu).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MusicTrack {
    pub id: MusicId,
    pub title: String,
    pub format: AudioFormat,
    pub byte_size: u64,
    pub created_at: DateTime<Utc>,
}

/// La musique que diffuse une campagne, et depuis quand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ambiance {
    pub music: MusicId,
    pub title: String,
    pub started_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_are_recognised_by_their_content() {
        let wav = [b"RIFF".as_slice(), &[0, 0, 0, 0], b"WAVE"].concat();
        let m4a = [[0u8, 0, 0, 0x20].as_slice(), b"ftypM4A "].concat();
        let cases: [(&[u8], Option<AudioFormat>); 9] = [
            (b"ID3\x04\x00", Some(AudioFormat::Mp3)),
            (&[0xFF, 0xFB, 0x90, 0x64], Some(AudioFormat::Mp3)),
            (b"OggS\x00\x02", Some(AudioFormat::Ogg)),
            (b"fLaC\x00", Some(AudioFormat::Flac)),
            (&wav, Some(AudioFormat::Wav)),
            (&[0x1A, 0x45, 0xDF, 0xA3, 0x01], Some(AudioFormat::Webm)),
            (&m4a, Some(AudioFormat::M4a)),
            (b"\x89PNG\r\n\x1a\n", None),
            (b"RIFF\x00\x00\x00\x00AVI ", None),
        ];
        for (data, expected) in cases {
            assert_eq!(AudioFormat::sniff(data), expected, "{data:?}");
        }
        // Une trame MPEG d'une autre couche n'est pas du MP3.
        assert_eq!(AudioFormat::sniff(&[0xFF, 0xFD, 0x90]), None);
        assert_eq!(AudioFormat::sniff(&[]), None);
    }

    #[test]
    fn media_types_and_extensions() {
        for format in AudioFormat::ALL {
            assert_eq!(
                AudioFormat::from_media_type(format.media_type()),
                Some(format)
            );
        }
        assert_eq!(
            AudioFormat::from_media_type("Audio/MPEG; charset=binary"),
            Some(AudioFormat::Mp3)
        );
        assert_eq!(AudioFormat::from_media_type("text/plain"), None);
        assert_eq!(
            AudioFormat::from_file_name("Thème.OPUS"),
            Some(AudioFormat::Ogg)
        );
        assert_eq!(AudioFormat::from_file_name("sans extension"), None);
    }

    #[test]
    fn titles_come_from_file_names() {
        assert_eq!(
            music_title_from_file("Taverne_du_port.mp3"),
            "Taverne du port"
        );
        assert_eq!(
            music_title_from_file("  Combat final .flac"),
            "Combat final"
        );
        assert_eq!(music_title_from_file(".mp3"), ".mp3");
        assert_eq!(
            music_title_from_file("Thème v1.2 remix"),
            "Thème v1.2 remix"
        );
        assert_eq!(music_title_from_file("Thème v1.2.ogg"), "Thème v1.2");
        assert_eq!(music_title_from_file("___.mp3"), "Musique");
        assert_eq!(
            music_title_from_file(&format!("{}.mp3", "a".repeat(200)))
                .chars()
                .count(),
            MUSIC_TITLE_MAX
        );
    }

    #[test]
    fn titles_and_sizes_are_checked() {
        assert_eq!(
            validate_music_title("  Forêt   la nuit "),
            Ok("Forêt la nuit".to_owned())
        );
        assert!(validate_music_title("   ").is_err());
        assert!(validate_music_title(&"a".repeat(MUSIC_TITLE_MAX + 1)).is_err());
        assert!(validate_music_title("deux\u{7}lignes").is_err());
        assert_eq!(check_music_size(0), Err(MusicError::Empty));
        assert_eq!(check_music_size(MUSIC_MAX_BYTES), Ok(()));
        assert_eq!(
            check_music_size(MUSIC_MAX_BYTES + 1),
            Err(MusicError::TooLarge)
        );
    }
}
