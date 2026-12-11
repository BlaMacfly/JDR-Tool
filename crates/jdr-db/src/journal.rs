//! Journal personnel des personnages et publications du MJ.
//!
//! Qui lit quoi est décidé ici, dans la requête même (voir
//! [`JournalReader`]) : une entrée qu'un lecteur n'a pas le droit de lire ne
//! sort jamais de la base pour lui.

use jdr_core::journal::{JOURNAL_CHARACTER_MAX, JOURNAL_TABLE_MAX};
use jdr_core::{
    CampaignId, CharacterId, JournalCategory, JournalEntry, JournalEntryDraft, JournalEntryId,
    JournalStatus, JournalVisibility, User, UserId,
};
use sqlx::AnyConnection;

use crate::convert::{corrupt, now, parse_id, parse_timestamp};
use crate::sql::{self, Flag};
use crate::{Database, DbError, DbResult};

/// Colonnes lues pour construire une [`JournalEntry`], et leur provenance.
macro_rules! journal_select {
    () => {
        "SELECT j.id, j.character_id, ch.name AS character_name, j.author_id, j.author_name, \
                j.by_game_master, j.category, j.title, j.body, j.visibility, j.status, \
                j.created_at, j.updated_at \
         FROM journal_entries j LEFT JOIN characters ch ON ch.id = j.character_id "
    };
}

#[derive(sqlx::FromRow)]
struct JournalRow {
    id: String,
    character_id: Option<String>,
    character_name: Option<String>,
    author_id: Option<String>,
    author_name: String,
    #[sqlx(try_from = "Flag")]
    by_game_master: bool,
    category: String,
    title: String,
    body: String,
    visibility: String,
    status: String,
    created_at: String,
    updated_at: String,
}

impl TryFrom<JournalRow> for JournalEntry {
    type Error = DbError;

    fn try_from(row: JournalRow) -> DbResult<Self> {
        Ok(Self {
            id: parse_id("journal_entries.id", &row.id)?,
            character: row
                .character_id
                .as_deref()
                .map(|id| parse_id("journal_entries.character_id", id))
                .transpose()?,
            character_name: row.character_name,
            author: row
                .author_id
                .as_deref()
                .map(|id| parse_id("journal_entries.author_id", id))
                .transpose()?,
            author_name: row.author_name,
            by_game_master: row.by_game_master,
            category: JournalCategory::from_code(&row.category)
                .ok_or_else(|| corrupt("journal_entries.category", &row.category))?,
            title: row.title,
            body: row.body,
            visibility: JournalVisibility::from_code(&row.visibility)
                .ok_or_else(|| corrupt("journal_entries.visibility", &row.visibility))?,
            status: JournalStatus::from_code(&row.status)
                .ok_or_else(|| corrupt("journal_entries.status", &row.status))?,
            created_at: parse_timestamp("journal_entries.created_at", &row.created_at)?,
            updated_at: parse_timestamp("journal_entries.updated_at", &row.updated_at)?,
        })
    }
}

/// Qui lit le journal d'une campagne.
#[derive(Debug, Clone, Copy)]
pub enum JournalReader {
    /// Le MJ : ses publications et les entrées publiques ; jamais les notes
    /// privées des joueurs.
    GameMaster,
    /// Un joueur : les entrées publiques (dont les publications pour toute la
    /// table) et, dans le journal des personnages qui lui sont confiés, ses
    /// propres notes et les publications du MJ.
    Player(UserId),
}

/// Entrée à écrire.
pub struct NewJournalEntry<'a> {
    pub campaign: CampaignId,
    pub author: &'a User,
    pub by_game_master: bool,
    /// Saisie déjà validée.
    pub draft: &'a JournalEntryDraft,
}

/// Le journal visé a de la place pour une entrée de plus (`except` : l'entrée
/// qu'on y déplace, déjà comptée si elle y est). `NotFound` si le personnage
/// n'est pas (ou plus) dans la campagne, `Conflict` si le journal est plein.
async fn check_room(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    character: Option<CharacterId>,
    except: Option<JournalEntryId>,
) -> DbResult<()> {
    let except = except.map(|id| id.to_string()).unwrap_or_default();
    let count: i64 = match character {
        Some(character) => {
            let found: Option<i64> =
                sql::query_scalar("SELECT 1 FROM characters WHERE id = ? AND campaign_id = ?")
                    .bind(character.to_string())
                    .bind(campaign.to_string())
                    .fetch_optional(&mut *conn)
                    .await?;
            if found.is_none() {
                return Err(DbError::NotFound);
            }
            sql::query_scalar(
                "SELECT COUNT(*) FROM journal_entries WHERE character_id = ? AND id <> ?",
            )
            .bind(character.to_string())
            .bind(&except)
            .fetch_one(&mut *conn)
            .await?
        }
        None => {
            sql::query_scalar(
                "SELECT COUNT(*) FROM journal_entries \
                 WHERE campaign_id = ? AND character_id IS NULL AND id <> ?",
            )
            .bind(campaign.to_string())
            .bind(&except)
            .fetch_one(&mut *conn)
            .await?
        }
    };
    let max = if character.is_some() {
        JOURNAL_CHARACTER_MAX
    } else {
        JOURNAL_TABLE_MAX
    };
    if count >= max as i64 {
        return Err(DbError::Conflict);
    }
    Ok(())
}

/// Le journal d'un personnage transféré le suit dans sa nouvelle campagne
/// (les deux sont au même MJ).
pub(crate) async fn carry_journal_over(
    conn: &mut AnyConnection,
    character: CharacterId,
    to: CampaignId,
) -> DbResult<()> {
    sql::query("UPDATE journal_entries SET campaign_id = ? WHERE character_id = ?")
        .bind(to.to_string())
        .bind(character.to_string())
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Ce que `reader` lit du journal de la campagne, du plus récent au plus
/// ancien, lu sur `conn`.
pub(crate) async fn journal_of(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    reader: JournalReader,
) -> DbResult<Vec<JournalEntry>> {
    let rows: Vec<JournalRow> = match reader {
        JournalReader::GameMaster => {
            sql::query_as(concat!(
                journal_select!(),
                "WHERE j.campaign_id = ? \
                       AND (j.by_game_master = TRUE OR j.visibility = 'public') \
                     ORDER BY j.id DESC"
            ))
            .bind(campaign.to_string())
            .fetch_all(&mut *conn)
            .await?
        }
        JournalReader::Player(player) => {
            sql::query_as(concat!(
                journal_select!(),
                "WHERE j.campaign_id = ?1 \
                       AND (j.visibility = 'public' \
                            OR (ch.campaign_id = ?1 AND ch.owner_id = ?2 \
                                AND (j.by_game_master = TRUE OR j.author_id = ?2))) \
                     ORDER BY j.id DESC"
            ))
            .bind(campaign.to_string())
            .bind(player.to_string())
            .fetch_all(&mut *conn)
            .await?
        }
    };
    rows.into_iter().map(JournalEntry::try_from).collect()
}

impl Database {
    /// Ce que `reader` lit du journal de la campagne, du plus récent au plus
    /// ancien.
    pub async fn journal(
        &self,
        campaign: CampaignId,
        reader: JournalReader,
    ) -> DbResult<Vec<JournalEntry>> {
        let mut conn = self.pool.acquire().await?;
        journal_of(&mut conn, campaign, reader).await
    }

    /// Une entrée du journal de la campagne, sans filtre : à l'appelant de
    /// vérifier qui la demande.
    pub async fn journal_entry(
        &self,
        campaign: CampaignId,
        id: JournalEntryId,
    ) -> DbResult<JournalEntry> {
        let row: JournalRow = sql::query_as(concat!(
            journal_select!(),
            "WHERE j.id = ? AND j.campaign_id = ?"
        ))
        .bind(id.to_string())
        .bind(campaign.to_string())
        .fetch_optional(&self.pool)
        .await?
        .ok_or(DbError::NotFound)?;
        row.try_into()
    }

    /// Écrit une entrée. `NotFound` si son personnage n'est pas (ou plus)
    /// dans la campagne, `Conflict` si le journal visé est plein.
    pub async fn create_journal_entry(&self, new: NewJournalEntry<'_>) -> DbResult<JournalEntry> {
        let id = JournalEntryId::new();
        let now = now();
        let draft = new.draft;
        let mut tx = self.pool.begin().await?;
        check_room(&mut tx, new.campaign, draft.character, None).await?;
        sql::query(
            "INSERT INTO journal_entries \
                 (id, campaign_id, character_id, author_id, author_name, by_game_master, \
                  category, title, body, visibility, status, created_at, updated_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id.to_string())
        .bind(new.campaign.to_string())
        .bind(draft.character.map(|character| character.to_string()))
        .bind(new.author.id.to_string())
        .bind(&new.author.display_name)
        .bind(new.by_game_master)
        .bind(draft.category.code())
        .bind(&draft.title)
        .bind(&draft.body)
        .bind(draft.visibility.code())
        .bind(draft.status.code())
        .bind(&now)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        self.journal_entry(new.campaign, id).await
    }

    /// Remplace le contenu d'une entrée (et, au besoin, le journal où elle
    /// figure). `NotFound` si elle ou son nouveau personnage ne sont pas dans
    /// la campagne, `Conflict` si le journal d'arrivée est plein.
    pub async fn update_journal_entry(
        &self,
        campaign: CampaignId,
        id: JournalEntryId,
        draft: &JournalEntryDraft,
    ) -> DbResult<JournalEntry> {
        let mut tx = self.pool.begin().await?;
        check_room(&mut tx, campaign, draft.character, Some(id)).await?;
        let result = sql::query(
            "UPDATE journal_entries SET character_id = ?, category = ?, title = ?, body = ?, \
                 visibility = ?, status = ?, updated_at = ? \
             WHERE id = ? AND campaign_id = ?",
        )
        .bind(draft.character.map(|character| character.to_string()))
        .bind(draft.category.code())
        .bind(&draft.title)
        .bind(&draft.body)
        .bind(draft.visibility.code())
        .bind(draft.status.code())
        .bind(now())
        .bind(id.to_string())
        .bind(campaign.to_string())
        .execute(&mut *tx)
        .await?;
        if result.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        tx.commit().await?;
        self.journal_entry(campaign, id).await
    }

    /// Supprime une entrée. `NotFound` si elle n'est pas dans la campagne.
    pub async fn delete_journal_entry(
        &self,
        campaign: CampaignId,
        id: JournalEntryId,
    ) -> DbResult<()> {
        let result = sql::query("DELETE FROM journal_entries WHERE id = ? AND campaign_id = ?")
            .bind(id.to_string())
            .bind(campaign.to_string())
            .execute(&self.pool)
            .await?;
        if result.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        Ok(())
    }
}
