//! Format d'export d'une campagne.
//!
//! Un export est un document JSON autonome (images comprises, encodées en
//! base64) qui permet de déplacer une campagne d'un serveur à un autre, ou de la
//! garder à part. Le format est décrit dans `docs/EXPORT_FORMAT.md` ; toute
//! évolution incompatible augmente [`EXPORT_VERSION`].
//!
//! Ce qui n'est **pas** exporté : les joueurs (leurs identités n'ont de sens que
//! sur leur serveur) et le code d'accès (un nouveau est tiré à l'import).

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};

use crate::campaign::{CampaignStatus, CampaignUpdate};
use crate::character::{CharacterDraft, CharacterProfile};
use crate::history::ChangeAction;
use crate::image::ImageFormat;
use crate::membership::CampaignAccess;
use crate::session::{GameSessionDraft, GameSessionStatus, default_session_title};
use crate::sheet::CharacterSheet;
use crate::validation::ValidationErrors;

/// Valeur du champ `format` d'un export de campagne.
pub const EXPORT_FORMAT: &str = "jdr-tool/campagne";
/// Version du format écrite par ce programme, et la plus récente qu'il lit.
pub const EXPORT_VERSION: u32 = 1;
/// Suffixe proposé pour les fichiers d'export.
pub const EXPORT_FILE_SUFFIX: &str = ".jdrtool.json";
/// Taille maximale d'un fichier importé.
pub const IMPORT_MAX_BYTES: u64 = 200 * 1024 * 1024;
pub const IMPORT_MAX_CHARACTERS: usize = 5_000;
pub const IMPORT_MAX_SESSIONS: usize = 5_000;
pub const IMPORT_MAX_HISTORY: usize = 100_000;
/// Longueur maximale des textes d'une entrée d'historique importée.
pub const IMPORT_HISTORY_TEXT_MAX_CHARS: usize = 300;

/// Export complet d'une campagne.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CampaignExport {
    /// Toujours [`EXPORT_FORMAT`].
    pub format: String,
    /// Version du format ([`EXPORT_VERSION`] à l'écriture).
    pub version: u32,
    pub exported_at: DateTime<Utc>,
    /// Programme qui a produit le fichier (« JDR Tool 0.1.0 »), à titre
    /// indicatif.
    #[serde(default)]
    pub generator: String,
    pub campaign: ExportedCampaign,
    #[serde(default)]
    pub characters: Vec<ExportedCharacter>,
    #[serde(default)]
    pub sessions: Vec<ExportedSession>,
    /// Historique de la campagne, du plus ancien au plus récent. Les entrées
    /// dont l'action est inconnue de cette version (ajoutée par une version
    /// plus récente) sont ignorées à la lecture.
    #[serde(default, deserialize_with = "known_changes")]
    pub history: Vec<ExportedChange>,
    /// Images utilisées par la campagne, chacune une seule fois.
    #[serde(default)]
    pub images: Vec<ExportedImage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedCampaign {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub public_description: String,
    #[serde(default)]
    pub universe: String,
    pub status: CampaignStatus,
    #[serde(default)]
    pub access: CampaignAccess,
    /// Empreinte de l'illustration, parmi [`CampaignExport::images`].
    #[serde(default)]
    pub illustration: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedCharacter {
    pub name: String,
    #[serde(default)]
    pub concept: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub gm_notes: String,
    /// Empreinte du portrait, parmi [`CampaignExport::images`].
    #[serde(default)]
    pub portrait: Option<String>,
    /// Nom du joueur à qui le personnage était confié, à titre indicatif : à
    /// l'import, le personnage est libre.
    #[serde(default)]
    pub player: Option<String>,
    /// Fiche complète (identité détaillée, progression, état). Absente des
    /// fichiers antérieurs : fiche vide.
    #[serde(default)]
    pub sheet: CharacterSheet,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedSession {
    pub number: u32,
    #[serde(default)]
    pub title: String,
    pub status: GameSessionStatus,
    #[serde(default)]
    pub scheduled_for: Option<DateTime<Utc>>,
    #[serde(default)]
    pub opened_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub closed_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedChange {
    #[serde(default)]
    pub actor: Option<String>,
    pub action: ChangeAction,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub detail: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedImage {
    /// Empreinte SHA-256 du contenu, en hexadécimal minuscule.
    pub sha256: String,
    pub format: ImageFormat,
    /// Contenu du fichier, en base64 (alphabet standard, avec remplissage).
    pub data: String,
}

fn known_changes<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<ExportedChange>, D::Error> {
    #[derive(Deserialize)]
    struct AnyChange {
        #[serde(default)]
        actor: Option<String>,
        action: String,
        #[serde(default)]
        subject: String,
        #[serde(default)]
        detail: String,
        created_at: DateTime<Utc>,
    }
    let changes = Vec::<AnyChange>::deserialize(deserializer)?;
    Ok(changes
        .into_iter()
        .filter_map(|change| {
            Some(ExportedChange {
                action: ChangeAction::from_code(&change.action)?,
                actor: change.actor,
                subject: change.subject,
                detail: change.detail,
                created_at: change.created_at,
            })
        })
        .collect())
}

/// Raison du refus d'un fichier d'import.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ImportError {
    #[error("Ce fichier n'est pas un export de campagne de JDR Tool.")]
    NotAnExport,
    #[error(
        "Ce fichier vient d'une version plus récente de JDR Tool (format {found}, cette \
         version lit jusqu'au format {supported}) : mettez l'application à jour."
    )]
    TooRecent { found: u32, supported: u32 },
    #[error("Le fichier est illisible : {0}")]
    Malformed(String),
    #[error("{0}")]
    Invalid(String),
}

/// Juste l'en-tête d'un export, pour expliquer un refus.
#[derive(Debug, Deserialize)]
pub struct ExportHeader {
    pub format: String,
    pub version: u32,
}

impl ExportHeader {
    /// Vérifie que le fichier est un export lisible par ce programme.
    pub fn check(&self) -> Result<(), ImportError> {
        if self.format != EXPORT_FORMAT || self.version == 0 {
            return Err(ImportError::NotAnExport);
        }
        if self.version > EXPORT_VERSION {
            return Err(ImportError::TooRecent {
                found: self.version,
                supported: EXPORT_VERSION,
            });
        }
        Ok(())
    }
}

/// Libellé d'un champ technique, pour les messages de refus.
fn field_label(field: &str) -> &str {
    match field {
        "name" => "nom",
        "description" => "description",
        "public_description" => "présentation",
        "universe" => "univers",
        "concept" => "concept",
        "gm_notes" => "notes du MJ",
        "title" => "titre",
        other => other,
    }
}

fn describe(errors: &ValidationErrors) -> String {
    errors
        .fields
        .iter()
        .map(|error| format!("{} : {}", field_label(&error.field), error.message))
        .collect::<Vec<_>>()
        .join(" ; ")
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl CampaignExport {
    /// Vérifie l'export et en normalise les textes, avec les mêmes règles que la
    /// saisie dans l'application. Le contenu des images (base64, empreinte,
    /// format réel) est vérifié par le serveur.
    pub fn validated(self) -> Result<Self, ImportError> {
        ExportHeader {
            format: self.format.clone(),
            version: self.version,
        }
        .check()?;

        let invalid = |message: String| Err(ImportError::Invalid(message));
        if self.characters.len() > IMPORT_MAX_CHARACTERS {
            return invalid(format!(
                "Trop de personnages ({} au plus).",
                IMPORT_MAX_CHARACTERS
            ));
        }
        if self.sessions.len() > IMPORT_MAX_SESSIONS {
            return invalid(format!(
                "Trop de séances ({} au plus).",
                IMPORT_MAX_SESSIONS
            ));
        }
        if self.history.len() > IMPORT_MAX_HISTORY {
            return invalid(format!(
                "Historique trop long ({} entrées au plus).",
                IMPORT_MAX_HISTORY
            ));
        }

        // Images : empreintes bien formées, sans doublon.
        let mut keys = HashSet::new();
        for image in &self.images {
            if !is_sha256(&image.sha256) {
                return invalid(format!(
                    "Empreinte d'image mal formée : « {} ».",
                    image.sha256
                ));
            }
            if !keys.insert(image.sha256.as_str()) {
                return invalid(format!("Image en double : {}.", image.sha256));
            }
        }
        let known_image = |key: &Option<String>, owner: &str| match key {
            Some(key) if !keys.contains(key.as_str()) => Err(ImportError::Invalid(format!(
                "{owner} : image introuvable dans le fichier ({key})."
            ))),
            _ => Ok(()),
        };

        // Campagne.
        let source = self.campaign;
        known_image(&source.illustration, "Illustration de la campagne")?;
        let update = CampaignUpdate {
            name: source.name,
            description: source.description,
            public_description: source.public_description,
            universe: source.universe,
            status: source.status,
        }
        .normalized()
        .map_err(|errors| ImportError::Invalid(format!("Campagne — {}", describe(&errors))))?;
        let campaign = ExportedCampaign {
            name: update.name,
            description: update.description,
            public_description: update.public_description,
            universe: update.universe,
            status: update.status,
            access: source.access,
            illustration: source.illustration,
            created_at: source.created_at,
        };

        // Personnages.
        let mut characters = Vec::with_capacity(self.characters.len());
        for (index, character) in self.characters.into_iter().enumerate() {
            let label = format!("Personnage {} (« {} »)", index + 1, character.name.trim());
            known_image(&character.portrait, &label)?;
            let draft = CharacterDraft {
                profile: CharacterProfile {
                    name: character.name,
                    concept: character.concept,
                    description: character.description,
                    sheet: character.sheet,
                },
                gm_notes: character.gm_notes,
            }
            .normalized()
            .map_err(|errors| ImportError::Invalid(format!("{label} — {}", describe(&errors))))?;
            characters.push(ExportedCharacter {
                name: draft.profile.name,
                concept: draft.profile.concept,
                description: draft.profile.description,
                gm_notes: draft.gm_notes,
                portrait: character.portrait,
                player: character
                    .player
                    .map(|name| name.trim().chars().take(60).collect::<String>())
                    .filter(|name| !name.is_empty()),
                sheet: draft.profile.sheet,
                created_at: character.created_at,
            });
        }

        // Séances : numéros distincts, une seule commencée.
        let mut numbers = HashSet::new();
        let mut live = 0;
        let mut sessions = Vec::with_capacity(self.sessions.len());
        for session in self.sessions {
            if session.number == 0 || !numbers.insert(session.number) {
                return invalid(format!(
                    "Séance numéro {} : numéro nul ou en double.",
                    session.number
                ));
            }
            if session.status.is_live() {
                live += 1;
            }
            let draft = GameSessionDraft {
                title: session.title,
                scheduled_for: session.scheduled_for,
            }
            .normalized()
            .map_err(|errors| {
                ImportError::Invalid(format!(
                    "Séance numéro {} — {}",
                    session.number,
                    describe(&errors)
                ))
            })?;
            sessions.push(ExportedSession {
                title: if draft.title.is_empty() {
                    default_session_title(session.number)
                } else {
                    draft.title
                },
                scheduled_for: draft.scheduled_for,
                ..session
            });
        }
        if live > 1 {
            return invalid("Plusieurs séances sont commencées : une seule peut l'être.".into());
        }

        // Historique : textes courts, rien d'autre à vérifier.
        let clip =
            |text: String| -> String { text.chars().take(IMPORT_HISTORY_TEXT_MAX_CHARS).collect() };
        let history = self
            .history
            .into_iter()
            .map(|change| ExportedChange {
                actor: change.actor.map(clip),
                subject: clip(change.subject),
                detail: clip(change.detail),
                ..change
            })
            .collect();

        Ok(Self {
            format: self.format,
            version: self.version,
            exported_at: self.exported_at,
            generator: self.generator,
            campaign,
            characters,
            sessions,
            history,
            images: self.images,
        })
    }

    /// Empreintes des images réellement utilisées (illustration, portraits).
    pub fn used_images(&self) -> HashSet<&str> {
        self.campaign
            .illustration
            .iter()
            .chain(self.characters.iter().filter_map(|c| c.portrait.as_ref()))
            .map(String::as_str)
            .collect()
    }
}

/// Nom de fichier proposé pour l'export d'une campagne : lettres et chiffres
/// sans accent, tirets ailleurs.
pub fn export_file_name(campaign_name: &str) -> String {
    let mut stem = String::new();
    for c in campaign_name.chars() {
        let c = fold_accent(c);
        if c.is_ascii_alphanumeric() {
            stem.push(c.to_ascii_lowercase());
        } else if !stem.ends_with('-') && !stem.is_empty() {
            stem.push('-');
        }
    }
    let stem = stem.trim_end_matches('-');
    let stem: String = stem.chars().take(60).collect();
    let stem = stem.trim_end_matches('-');
    if stem.is_empty() {
        format!("campagne{EXPORT_FILE_SUFFIX}")
    } else {
        format!("{stem}{EXPORT_FILE_SUFFIX}")
    }
}

/// Lettre sans son accent, pour les lettres latines courantes.
fn fold_accent(c: char) -> char {
    match c {
        'à' | 'â' | 'ä' | 'á' | 'ã' | 'å' | 'À' | 'Â' | 'Ä' | 'Á' => 'a',
        'ç' | 'Ç' => 'c',
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
        'î' | 'ï' | 'í' | 'ì' | 'Î' | 'Ï' => 'i',
        'ô' | 'ö' | 'ó' | 'ò' | 'õ' | 'Ô' | 'Ö' => 'o',
        'ù' | 'û' | 'ü' | 'ú' | 'Ù' | 'Û' | 'Ü' => 'u',
        'ÿ' | 'ý' => 'y',
        'ñ' | 'Ñ' => 'n',
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::membership::JoinPolicy;

    const KEY: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0";

    fn sample() -> CampaignExport {
        CampaignExport {
            format: EXPORT_FORMAT.into(),
            version: EXPORT_VERSION,
            exported_at: DateTime::UNIX_EPOCH,
            generator: "JDR Tool".into(),
            campaign: ExportedCampaign {
                name: "  La   Marche grise ".into(),
                description: "Notes".into(),
                public_description: String::new(),
                universe: "Fantasy".into(),
                status: CampaignStatus::Active,
                access: CampaignAccess {
                    join_policy: JoinPolicy::Open,
                    ..CampaignAccess::default()
                },
                illustration: Some(KEY.into()),
                created_at: DateTime::UNIX_EPOCH,
            },
            characters: vec![ExportedCharacter {
                name: " Elara ".into(),
                concept: String::new(),
                description: String::new(),
                gm_notes: "secret".into(),
                portrait: Some(KEY.into()),
                player: Some("Alice".into()),
                sheet: CharacterSheet {
                    race: " Elfe ".into(),
                    titles: vec!["Exilée".into()],
                    ..CharacterSheet::default()
                },
                created_at: DateTime::UNIX_EPOCH,
            }],
            sessions: vec![
                ExportedSession {
                    number: 1,
                    title: String::new(),
                    status: GameSessionStatus::Closed,
                    scheduled_for: None,
                    opened_at: None,
                    closed_at: None,
                    created_at: DateTime::UNIX_EPOCH,
                },
                ExportedSession {
                    number: 2,
                    title: "La tour".into(),
                    status: GameSessionStatus::Open,
                    scheduled_for: None,
                    opened_at: None,
                    closed_at: None,
                    created_at: DateTime::UNIX_EPOCH,
                },
            ],
            history: vec![ExportedChange {
                actor: Some("MJ".into()),
                action: ChangeAction::CampaignCreated,
                subject: "x".repeat(400),
                detail: String::new(),
                created_at: DateTime::UNIX_EPOCH,
            }],
            images: vec![ExportedImage {
                sha256: KEY.into(),
                format: ImageFormat::Png,
                data: String::new(),
            }],
        }
    }

    #[test]
    fn a_valid_export_is_normalized() {
        let export = sample().validated().unwrap();
        assert_eq!(export.campaign.name, "La Marche grise");
        assert_eq!(export.characters[0].name, "Elara");
        assert_eq!(export.characters[0].sheet.race, "Elfe");
        assert_eq!(export.characters[0].sheet.titles, ["Exilée"]);
        assert_eq!(export.sessions[0].title, "Séance 1");
        assert_eq!(export.sessions[1].title, "La tour");
        assert_eq!(
            export.history[0].subject.chars().count(),
            IMPORT_HISTORY_TEXT_MAX_CHARS
        );
        assert_eq!(export.used_images().len(), 1);
    }

    #[test]
    fn history_from_a_newer_version_is_read_without_its_unknown_actions() {
        let mut json = serde_json::to_value(sample()).unwrap();
        json["history"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "actor": "MJ",
                "action": "action_d_une_version_future",
                "subject": "Carte du monde",
                "created_at": "2026-12-09T10:00:00Z",
            }));
        let export: CampaignExport = serde_json::from_value(json).unwrap();
        assert_eq!(export.history.len(), 1);
        assert_eq!(export.history[0].action, ChangeAction::CampaignCreated);

        // Et ce que ce programme écrit, il le relit.
        let text = serde_json::to_string(&sample()).unwrap();
        assert_eq!(
            serde_json::from_str::<CampaignExport>(&text).unwrap(),
            sample()
        );
    }

    #[test]
    fn the_format_and_version_are_checked() {
        let mut other = sample();
        other.format = "autre".into();
        assert_eq!(other.validated(), Err(ImportError::NotAnExport));

        let mut future = sample();
        future.version = EXPORT_VERSION + 1;
        assert!(matches!(
            future.validated(),
            Err(ImportError::TooRecent { .. })
        ));
    }

    #[test]
    fn inconsistent_content_is_refused() {
        let mut missing = sample();
        missing.images.clear();
        assert!(
            matches!(missing.validated(), Err(ImportError::Invalid(m)) if m.contains("introuvable"))
        );

        let mut twice = sample();
        twice.sessions[1].number = 1;
        assert!(matches!(twice.validated(), Err(ImportError::Invalid(m)) if m.contains("double")));

        let mut two_live = sample();
        two_live.sessions[0].status = GameSessionStatus::Paused;
        assert!(
            matches!(two_live.validated(), Err(ImportError::Invalid(m)) if m.contains("une seule"))
        );

        let mut nameless = sample();
        nameless.characters[0].name = "   ".into();
        assert!(
            matches!(nameless.validated(), Err(ImportError::Invalid(m)) if m.starts_with("Personnage 1"))
        );

        let mut bad_key = sample();
        bad_key.images[0].sha256 = "ABC".into();
        assert!(
            matches!(bad_key.validated(), Err(ImportError::Invalid(m)) if m.contains("mal formée"))
        );
    }

    #[test]
    fn file_names_are_portable() {
        assert_eq!(
            export_file_name("La Marche grise : Épisode 2"),
            "la-marche-grise-episode-2.jdrtool.json"
        );
        assert_eq!(export_file_name("???"), "campagne.jdrtool.json");
    }
}
