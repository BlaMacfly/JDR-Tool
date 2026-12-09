//! Journal personnel : ce que chaque personnage garde de la campagne
//! (découvertes, rencontres, objectifs, informations, notes, quêtes,
//! relations), et ce que le MJ y publie.
//!
//! Une entrée figure dans le journal d'un personnage, ou dans celui de toute
//! la table (publication du MJ adressée à tous). Elle est privée ou publique :
//!
//! - **privée**, seul son auteur la lit, et, pour une publication du MJ, le
//!   joueur du personnage à qui elle est adressée ;
//! - **publique**, toute la table la lit : le MJ et tous les joueurs acceptés.
//!
//! Le MJ ne lit donc pas les notes privées des joueurs. Une note appartient
//! à celui qui l'écrit : si le personnage change de joueur, le nouveau ne lit
//! pas les notes privées de l'ancien.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::validation::{Collector, collapse_spaces};
use crate::{CharacterId, JournalEntryId, UserId, ValidationErrors};

/// Entrées au plus dans le journal d'un personnage.
pub const JOURNAL_CHARACTER_MAX: usize = 500;
/// Publications au plus dans le journal de toute la table.
pub const JOURNAL_TABLE_MAX: usize = 500;
pub const JOURNAL_TITLE_MAX_CHARS: usize = 120;
pub const JOURNAL_BODY_MAX_CHARS: usize = 10_000;

coded_enum! {
    /// Ce que consigne une entrée.
    JournalCategory {
        Discovery => "discovery", "Découverte", "Découvertes";
        Encounter => "encounter", "Rencontre", "Rencontres";
        Objective => "objective", "Objectif", "Objectifs";
        Quest => "quest", "Quête", "Quêtes";
        Information => "information", "Information", "Informations";
        Relation => "relation", "Relation", "Relations";
        Note => "note", "Note", "Notes";
    }
}

impl JournalCategory {
    /// Les objectifs et les quêtes ont un état : en cours, réussite, échec.
    pub const fn has_status(self) -> bool {
        matches!(self, Self::Objective | Self::Quest)
    }
}

coded_enum! {
    /// Qui lit une entrée.
    JournalVisibility {
        Private => "private", "Privée", "Privées";
        Public => "public", "Publique", "Publiques";
    }
}

// Le macro ne sait pas marquer une variante `#[default]`.
#[allow(clippy::derivable_impls)]
impl Default for JournalVisibility {
    fn default() -> Self {
        Self::Private
    }
}

coded_enum! {
    /// Où en est un objectif ou une quête.
    JournalStatus {
        Open => "open", "En cours", "En cours";
        Succeeded => "succeeded", "Réussite", "Réussites";
        Failed => "failed", "Échec", "Échecs";
    }
}

// Le macro ne sait pas marquer une variante `#[default]`.
#[allow(clippy::derivable_impls)]
impl Default for JournalStatus {
    fn default() -> Self {
        Self::Open
    }
}

/// Une entrée de journal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalEntry {
    pub id: JournalEntryId,
    /// Journal où elle figure ; `None` : celui de toute la table.
    pub character: Option<CharacterId>,
    /// Nom actuel de ce personnage.
    pub character_name: Option<String>,
    /// Auteur, s'il existe encore.
    pub author: Option<UserId>,
    /// Nom de l'auteur au moment où il l'a écrite.
    pub author_name: String,
    /// Publiée par le MJ.
    pub by_game_master: bool,
    pub category: JournalCategory,
    pub title: String,
    pub body: String,
    pub visibility: JournalVisibility,
    pub status: JournalStatus,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl JournalEntry {
    /// Le MJ lit ses publications et les entrées publiques ; jamais les notes
    /// privées des joueurs.
    pub fn readable_by_game_master(&self) -> bool {
        self.by_game_master || self.visibility == JournalVisibility::Public
    }

    /// Un joueur lit les entrées publiques et, dans le journal des
    /// personnages qui lui sont confiés (`characters`), ses propres notes et
    /// les publications du MJ.
    pub fn readable_by_player(&self, player: UserId, characters: &[CharacterId]) -> bool {
        self.visibility == JournalVisibility::Public
            || (self
                .character
                .is_some_and(|character| characters.contains(&character))
                && (self.by_game_master || self.author == Some(player)))
    }

    /// Le MJ modifie ses propres publications, jamais les notes des joueurs.
    pub const fn editable_by_game_master(&self) -> bool {
        self.by_game_master
    }

    /// Le MJ retire ce qu'il lit : ses publications et les notes publiques
    /// des joueurs.
    pub fn removable_by_game_master(&self) -> bool {
        self.readable_by_game_master()
    }

    /// Un joueur modifie (et supprime) ses propres notes, tant que le
    /// personnage dans le journal duquel elles figurent lui est confié.
    pub fn editable_by_player(&self, player: UserId, characters: &[CharacterId]) -> bool {
        !self.by_game_master
            && self.author == Some(player)
            && self
                .character
                .is_some_and(|character| characters.contains(&character))
    }
}

/// Entrée saisie par un joueur ou par le MJ.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalEntryDraft {
    /// Journal où l'écrire ; `None` : celui de toute la table (publications
    /// du MJ seulement).
    #[serde(default)]
    pub character: Option<CharacterId>,
    pub category: JournalCategory,
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub visibility: JournalVisibility,
    #[serde(default)]
    pub status: JournalStatus,
}

impl JournalEntryDraft {
    pub fn new(character: Option<CharacterId>, category: JournalCategory) -> Self {
        Self {
            character,
            category,
            title: String::new(),
            body: String::new(),
            visibility: JournalVisibility::Private,
            status: JournalStatus::Open,
        }
    }

    /// Nettoie la saisie et la valide. Les erreurs portent sur `title` et
    /// `body`. Seuls les objectifs et les quêtes gardent un état ; une
    /// publication adressée à toute la table est publique.
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        let title = collapse_spaces(&self.title);
        if title.is_empty() {
            errors.push("title", "Donnez-lui un titre.");
        }
        errors.max_chars("title", &title, JOURNAL_TITLE_MAX_CHARS);
        errors.no_control("title", &title);
        let body = self.body.replace("\r\n", "\n").trim().to_owned();
        errors.max_chars("body", &body, JOURNAL_BODY_MAX_CHARS);
        errors.finish()?;
        Ok(Self {
            title,
            body,
            visibility: if self.character.is_none() {
                JournalVisibility::Public
            } else {
                self.visibility
            },
            status: if self.category.has_status() {
                self.status
            } else {
                JournalStatus::Open
            },
            ..self
        })
    }
}

impl From<&JournalEntry> for JournalEntryDraft {
    fn from(entry: &JournalEntry) -> Self {
        Self {
            character: entry.character,
            category: entry.category,
            title: entry.title.clone(),
            body: entry.body.clone(),
            visibility: entry.visibility,
            status: entry.status,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;
    use uuid::Uuid;

    fn uuid() -> Uuid {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Uuid::from_u128(u128::from(NEXT.fetch_add(1, Ordering::Relaxed)))
    }

    fn character() -> CharacterId {
        CharacterId::from_uuid(uuid())
    }

    fn user() -> UserId {
        UserId::from_uuid(uuid())
    }

    fn entry(by_game_master: bool, author: UserId, character: Option<CharacterId>) -> JournalEntry {
        JournalEntry {
            id: JournalEntryId::from_uuid(uuid()),
            character,
            character_name: None,
            author: Some(author),
            author_name: "Bruno".into(),
            by_game_master,
            category: JournalCategory::Note,
            title: "Une note".into(),
            body: String::new(),
            visibility: JournalVisibility::Private,
            status: JournalStatus::Open,
            created_at: DateTime::UNIX_EPOCH,
            updated_at: DateTime::UNIX_EPOCH,
        }
    }

    #[test]
    fn codes_round_trip() {
        for category in JournalCategory::ALL {
            assert_eq!(JournalCategory::from_code(category.code()), Some(category));
            assert_eq!(
                serde_json::to_string(&category).unwrap(),
                format!("\"{}\"", category.code())
            );
        }
        for visibility in JournalVisibility::ALL {
            assert_eq!(
                JournalVisibility::from_code(visibility.code()),
                Some(visibility)
            );
        }
        for status in JournalStatus::ALL {
            assert_eq!(JournalStatus::from_code(status.code()), Some(status));
        }
        assert_eq!(JournalCategory::ALL.len(), 7);
        assert_eq!(JournalCategory::from_code("secret"), None);
    }

    #[test]
    fn a_draft_is_cleaned_up() {
        let mut draft = JournalEntryDraft::new(Some(character()), JournalCategory::Discovery);
        draft.title = "  La   crypte  du baron ".into();
        draft.body = "\r\n Ligne une\r\nLigne deux \n".into();
        draft.status = JournalStatus::Succeeded;
        let draft = draft.normalized().unwrap();
        assert_eq!(draft.title, "La crypte du baron");
        assert_eq!(draft.body, "Ligne une\nLigne deux");
        // Une découverte n'a pas d'état.
        assert_eq!(draft.status, JournalStatus::Open);
        assert_eq!(draft.visibility, JournalVisibility::Private);
    }

    #[test]
    fn quests_and_objectives_keep_their_status() {
        for category in [JournalCategory::Quest, JournalCategory::Objective] {
            let mut draft = JournalEntryDraft::new(Some(character()), category);
            draft.title = "Retrouver le baron".into();
            draft.status = JournalStatus::Failed;
            assert_eq!(draft.normalized().unwrap().status, JournalStatus::Failed);
        }
    }

    #[test]
    fn a_publication_to_the_whole_table_is_public() {
        let mut draft = JournalEntryDraft::new(None, JournalCategory::Information);
        draft.title = "Le roi est mort".into();
        draft.visibility = JournalVisibility::Private;
        assert_eq!(
            draft.normalized().unwrap().visibility,
            JournalVisibility::Public
        );
    }

    #[test]
    fn invalid_drafts_are_refused() {
        let mut draft = JournalEntryDraft::new(Some(character()), JournalCategory::Note);
        draft.title = "   ".into();
        draft.body = "x".repeat(JOURNAL_BODY_MAX_CHARS + 1);
        let errors = draft.normalized().unwrap_err();
        let fields: Vec<_> = errors.fields.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(fields, ["title", "body"]);

        let mut draft = JournalEntryDraft::new(Some(character()), JournalCategory::Note);
        draft.title = "é".repeat(JOURNAL_TITLE_MAX_CHARS + 1);
        assert!(draft.normalized().is_err());
        let mut draft = JournalEntryDraft::new(Some(character()), JournalCategory::Note);
        draft.title = "é".repeat(JOURNAL_TITLE_MAX_CHARS);
        assert!(draft.normalized().is_ok());
        let mut draft = JournalEntryDraft::new(Some(character()), JournalCategory::Note);
        draft.title = "Deux\nlignes".into();
        // `collapse_spaces` remplace déjà le saut de ligne par une espace.
        assert_eq!(draft.normalized().unwrap().title, "Deux lignes");
        let mut draft = JournalEntryDraft::new(Some(character()), JournalCategory::Note);
        draft.title = "Bip\u{7}".into();
        assert!(draft.normalized().is_err());
    }

    #[test]
    fn who_may_change_an_entry() {
        let bruno = user();
        let claire = user();
        let elara = character();
        let other = character();

        let note = entry(false, bruno, Some(elara));
        assert!(note.editable_by_player(bruno, &[elara]));
        // Ni un autre joueur, ni l'auteur une fois le personnage rendu.
        assert!(!note.editable_by_player(claire, &[elara]));
        assert!(!note.editable_by_player(bruno, &[other]));
        // Le MJ ne modifie pas une note de joueur et ne retire que les
        // publiques.
        assert!(!note.editable_by_game_master());
        assert!(!note.removable_by_game_master());
        let public = JournalEntry {
            visibility: JournalVisibility::Public,
            ..note.clone()
        };
        assert!(public.removable_by_game_master());

        let publication = entry(true, claire, Some(elara));
        assert!(publication.editable_by_game_master());
        assert!(publication.removable_by_game_master());
        // Le joueur destinataire lit la publication, sans la modifier.
        assert!(!publication.editable_by_player(bruno, &[elara]));
        assert!(!entry(true, bruno, None).editable_by_player(bruno, &[elara]));
    }

    #[test]
    fn who_reads_an_entry() {
        let bruno = user();
        let claire = user();
        let elara = character();
        let kael = character();

        let note = entry(false, bruno, Some(elara));
        assert!(note.readable_by_player(bruno, &[elara]));
        assert!(!note.readable_by_player(claire, &[kael]));
        // Ni le nouveau joueur d'Elara, ni Bruno une fois Elara rendue.
        assert!(!note.readable_by_player(claire, &[elara]));
        assert!(!note.readable_by_player(bruno, &[]));
        assert!(!note.readable_by_game_master());

        let public = JournalEntry {
            visibility: JournalVisibility::Public,
            ..note
        };
        assert!(public.readable_by_player(claire, &[kael]));
        assert!(public.readable_by_game_master());

        let publication = entry(true, user(), Some(elara));
        assert!(publication.readable_by_game_master());
        assert!(publication.readable_by_player(claire, &[elara]));
        assert!(!publication.readable_by_player(bruno, &[kael]));
    }

    #[test]
    fn a_draft_reads_back_from_an_entry() {
        let elara = character();
        let note = entry(false, user(), Some(elara));
        let draft = JournalEntryDraft::from(&note);
        assert_eq!(draft.character, Some(elara));
        assert_eq!(draft.title, "Une note");
        assert_eq!(draft.clone().normalized().unwrap(), draft);
    }
}
