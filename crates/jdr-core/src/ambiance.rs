//! Banque de musiques d'ambiance fournie avec JDR Tool, et ce qu'une campagne
//! diffuse.
//!
//! Chaque piste est un fichier de l'interface
//! (`apps/frontend/assets/sounds/ambiance/<code>.mp3`), bouclé sans couture.
//! Le MJ en choisit une ; chacun l'entend au volume réglé sur son appareil.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::validation::{Collector, ValidationErrors};

coded_enum! {
    /// Genre d'une piste, pour ranger la banque.
    AmbianceStyle {
        Fantasy => "fantasy", "Médiéval fantastique", "Médiéval fantastique";
        Horror => "horror", "Horreur", "Horreur";
        ScienceFiction => "science_fiction", "Science-fiction", "Science-fiction";
        Cyberpunk => "cyberpunk", "Cyberpunk", "Cyberpunk";
        PostApocalyptic => "post_apocalyptic", "Post-apocalyptique", "Post-apocalyptique";
    }
}

/// Une piste de la banque.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AmbianceTrack {
    /// Code stable : nom du fichier, et valeur enregistrée en base.
    pub code: &'static str,
    pub title: &'static str,
    pub style: AmbianceStyle,
    /// Ce qu'on y entend.
    pub description: &'static str,
}

/// Toute la banque, dans l'ordre d'affichage.
pub const AMBIANCE_TRACKS: [AmbianceTrack; 8] = [
    AmbianceTrack {
        code: "tavern",
        title: "Taverne animée",
        style: AmbianceStyle::Fantasy,
        description: "Luth, violon, flûte et tambour sur un air de danse.",
    },
    AmbianceTrack {
        code: "forest",
        title: "Forêt paisible",
        style: AmbianceStyle::Fantasy,
        description: "Harpe, flûte de bois et cordes, calme et mystérieux.",
    },
    AmbianceTrack {
        code: "dungeon",
        title: "Donjon",
        style: AmbianceStyle::Fantasy,
        description: "Cordes graves, percussions lointaines, chœurs inquiétants.",
    },
    AmbianceTrack {
        code: "battle",
        title: "Bataille épique",
        style: AmbianceStyle::Fantasy,
        description: "Orchestre, tambours et cuivres, rythme soutenu.",
    },
    AmbianceTrack {
        code: "haunted-manor",
        title: "Manoir hanté",
        style: AmbianceStyle::Horror,
        description: "Cordes dissonantes, boîte à musique désaccordée, grondements.",
    },
    AmbianceTrack {
        code: "starship",
        title: "Vaisseau spatial",
        style: AmbianceStyle::ScienceFiction,
        description: "Nappes de synthétiseur, arpèges lents, ronronnement grave.",
    },
    AmbianceTrack {
        code: "neon-city",
        title: "Ville néon",
        style: AmbianceStyle::Cyberpunk,
        description: "Basse synthétique pulsée, batterie électronique, tension.",
    },
    AmbianceTrack {
        code: "wasteland",
        title: "Terres désolées",
        style: AmbianceStyle::PostApocalyptic,
        description: "Guitare slide solitaire, bourdons poussiéreux, mélancolie.",
    },
];

impl AmbianceTrack {
    /// La piste qui porte ce code.
    pub fn find(code: &str) -> Option<&'static Self> {
        AMBIANCE_TRACKS.iter().find(|track| track.code == code)
    }

    /// Les pistes d'un genre, dans l'ordre d'affichage.
    pub fn of_style(style: AmbianceStyle) -> impl Iterator<Item = &'static Self> {
        AMBIANCE_TRACKS
            .iter()
            .filter(move |track| track.style == style)
    }

    /// Adresse du fichier, servi avec l'interface.
    pub fn path(&self) -> String {
        format!("/assets/sounds/ambiance/{}.mp3", self.code)
    }

    /// Vérifie un code reçu (champ `track`).
    pub fn validate(code: &str) -> Result<&'static Self, ValidationErrors> {
        Self::find(code).ok_or_else(|| {
            let mut errors = Collector::default();
            errors.push("track", "Cette musique n'existe pas dans la banque.");
            errors
                .finish()
                .expect_err("une erreur vient d'être ajoutée")
        })
    }
}

/// La musique que diffuse une campagne, et depuis quand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ambiance {
    /// Code de la piste ([`AmbianceTrack::code`]).
    pub track: String,
    pub started_at: DateTime<Utc>,
}

impl Ambiance {
    /// La piste diffusée, si elle existe encore dans la banque.
    pub fn track(&self) -> Option<&'static AmbianceTrack> {
        AmbianceTrack::find(&self.track)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::Path;

    use super::*;

    #[test]
    fn every_track_has_a_unique_code_and_a_file() {
        let codes: HashSet<_> = AMBIANCE_TRACKS.iter().map(|track| track.code).collect();
        assert_eq!(codes.len(), AMBIANCE_TRACKS.len());
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/frontend/assets");
        for track in &AMBIANCE_TRACKS {
            assert!(
                track
                    .code
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c == '-'),
                "{}",
                track.code
            );
            let file = folder.join(track.path().trim_start_matches("/assets/"));
            assert!(file.is_file(), "fichier manquant : {}", file.display());
        }
    }

    #[test]
    fn every_style_has_tracks() {
        for style in AmbianceStyle::ALL {
            assert!(AmbianceTrack::of_style(style).next().is_some(), "{style:?}");
        }
        assert_eq!(
            AmbianceStyle::ALL
                .iter()
                .map(|style| AmbianceTrack::of_style(*style).count())
                .sum::<usize>(),
            AMBIANCE_TRACKS.len()
        );
    }

    #[test]
    fn codes_are_checked() {
        assert_eq!(
            AmbianceTrack::validate("tavern").unwrap().title,
            "Taverne animée"
        );
        let errors = AmbianceTrack::validate("../secret").unwrap_err();
        assert!(errors.message_for("track").is_some());
        assert!(AmbianceTrack::find("").is_none());
    }

    #[test]
    fn an_ambiance_names_its_track() {
        let ambiance = |track: &str| Ambiance {
            track: track.into(),
            started_at: DateTime::UNIX_EPOCH,
        };
        assert_eq!(ambiance("forest").track().unwrap().title, "Forêt paisible");
        // Piste retirée d'une version ultérieure de la banque.
        assert_eq!(ambiance("old-track").track(), None);
    }
}
