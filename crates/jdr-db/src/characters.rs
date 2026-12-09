//! Personnages d'une campagne.

use jdr_core::{
    CampaignId, Character, CharacterDraft, CharacterId, CharacterProfile, CharacterSheet, UserId,
};
use sqlx::SqliteConnection;

use crate::abilities::carry_abilities_over;
use crate::assets::{NewImage, delete_image, insert_image, parse_asset_id};
use crate::convert::{corrupt, now, parse_id, parse_timestamp};
use crate::inventory::carry_inventory_over;
use crate::journal::carry_journal_over;
use crate::stats::carry_stats_over;
use crate::{Database, DbError, DbResult};

/// Colonnes lues pour construire un [`Character`], préfixées par `ch.`.
macro_rules! character_columns {
    () => {
        "ch.id, ch.campaign_id, ch.name, ch.concept, ch.description, ch.gm_notes, \
         ch.portrait_id, ch.owner_id, ch.sheet, ch.created_at, ch.updated_at"
    };
}

/// Condition SQL : l'utilisateur lié au premier paramètre `?` suivant est un
/// joueur accepté de la campagne liée au second.
macro_rules! approved_player {
    () => {
        "EXISTS (SELECT 1 FROM campaign_members m \
                 WHERE m.user_id = ? AND m.campaign_id = ? \
                   AND m.role = 'player' AND m.status = 'approved')"
    };
}

/// Un personnage et le nom du joueur à qui il est confié.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedCharacter {
    pub character: Character,
    pub owner_name: Option<String>,
}

#[derive(sqlx::FromRow)]
struct CharacterRow {
    id: String,
    campaign_id: String,
    name: String,
    concept: String,
    description: String,
    gm_notes: String,
    portrait_id: Option<String>,
    owner_id: Option<String>,
    sheet: String,
    created_at: String,
    updated_at: String,
}

impl TryFrom<CharacterRow> for Character {
    type Error = DbError;

    fn try_from(row: CharacterRow) -> Result<Self, Self::Error> {
        Ok(Character {
            id: parse_id("characters.id", &row.id)?,
            campaign_id: parse_id("characters.campaign_id", &row.campaign_id)?,
            name: row.name,
            concept: row.concept,
            description: row.description,
            gm_notes: row.gm_notes,
            portrait: parse_asset_id("characters.portrait_id", row.portrait_id.as_deref())?,
            owner: row
                .owner_id
                .as_deref()
                .map(|id| parse_id("characters.owner_id", id))
                .transpose()?,
            sheet: serde_json::from_str(&row.sheet)
                .map_err(|e| corrupt("characters.sheet", e.to_string()))?,
            created_at: parse_timestamp("characters.created_at", &row.created_at)?,
            updated_at: parse_timestamp("characters.updated_at", &row.updated_at)?,
        })
    }
}

/// Reprend les personnages confiés à un joueur qui quitte la campagne (retrait,
/// exclusion, départ) : ils redeviennent libres.
pub(crate) async fn release_characters_of(
    conn: &mut SqliteConnection,
    campaign: CampaignId,
    player: UserId,
) -> DbResult<()> {
    sqlx::query(
        "UPDATE characters SET owner_id = NULL, updated_at = ? \
         WHERE campaign_id = ? AND owner_id = ?",
    )
    .bind(now())
    .bind(campaign.to_string())
    .bind(player.to_string())
    .execute(&mut *conn)
    .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct OwnedCharacterRow {
    #[sqlx(flatten)]
    character: CharacterRow,
    owner_name: Option<String>,
}

impl Database {
    /// Crée un personnage à partir d'une saisie **déjà validée** (voir
    /// [`CharacterDraft::normalized`]).
    pub async fn create_character(
        &self,
        campaign: CampaignId,
        draft: &CharacterDraft,
    ) -> DbResult<Character> {
        let id = CharacterId::new();
        let now = now();
        sqlx::query(
            "INSERT INTO characters \
             (id, campaign_id, name, concept, description, gm_notes, sheet, created_at, \
              updated_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id.to_string())
        .bind(campaign.to_string())
        .bind(&draft.profile.name)
        .bind(&draft.profile.concept)
        .bind(&draft.profile.description)
        .bind(&draft.gm_notes)
        .bind(sheet_json(&draft.profile.sheet)?)
        .bind(&now)
        .bind(&now)
        .execute(&self.pool)
        .await?;
        self.character(campaign, id).await
    }

    /// Les personnages d'une campagne, par ordre alphabétique, avec le nom du
    /// joueur à qui chacun est confié.
    pub async fn characters(&self, campaign: CampaignId) -> DbResult<Vec<OwnedCharacter>> {
        let rows: Vec<OwnedCharacterRow> = sqlx::query_as(concat!(
            "SELECT ",
            character_columns!(),
            ", u.display_name AS owner_name \
             FROM characters ch LEFT JOIN users u ON u.id = ch.owner_id \
             WHERE ch.campaign_id = ? ORDER BY ch.name, ch.id"
        ))
        .bind(campaign.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|row| {
                Ok(OwnedCharacter {
                    character: row.character.try_into()?,
                    owner_name: row.owner_name,
                })
            })
            .collect()
    }

    /// Un personnage de la campagne.
    pub async fn character(&self, campaign: CampaignId, id: CharacterId) -> DbResult<Character> {
        let row: Option<CharacterRow> = sqlx::query_as(concat!(
            "SELECT ",
            character_columns!(),
            " FROM characters ch WHERE ch.id = ? AND ch.campaign_id = ?"
        ))
        .bind(id.to_string())
        .bind(campaign.to_string())
        .fetch_optional(&self.pool)
        .await?;
        row.ok_or(DbError::NotFound)?.try_into()
    }

    /// Les personnages confiés à un joueur dans la campagne.
    pub async fn characters_of_player(
        &self,
        campaign: CampaignId,
        player: UserId,
    ) -> DbResult<Vec<Character>> {
        let rows: Vec<CharacterRow> = sqlx::query_as(concat!(
            "SELECT ",
            character_columns!(),
            " FROM characters ch WHERE ch.campaign_id = ? AND ch.owner_id = ? \
             ORDER BY ch.name, ch.id"
        ))
        .bind(campaign.to_string())
        .bind(player.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(Character::try_from).collect()
    }

    /// Les personnages que le MJ n'a confiés à personne.
    pub async fn unassigned_characters(&self, campaign: CampaignId) -> DbResult<Vec<Character>> {
        let rows: Vec<CharacterRow> = sqlx::query_as(concat!(
            "SELECT ",
            character_columns!(),
            " FROM characters ch WHERE ch.campaign_id = ? AND ch.owner_id IS NULL \
             ORDER BY ch.name, ch.id"
        ))
        .bind(campaign.to_string())
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(Character::try_from).collect()
    }

    /// Modification par le MJ, **déjà validée**.
    pub async fn update_character(
        &self,
        campaign: CampaignId,
        id: CharacterId,
        draft: &CharacterDraft,
    ) -> DbResult<Character> {
        let result = sqlx::query(
            "UPDATE characters \
             SET name = ?, concept = ?, description = ?, gm_notes = ?, sheet = ?, \
                 updated_at = ? \
             WHERE id = ? AND campaign_id = ?",
        )
        .bind(&draft.profile.name)
        .bind(&draft.profile.concept)
        .bind(&draft.profile.description)
        .bind(&draft.gm_notes)
        .bind(sheet_json(&draft.profile.sheet)?)
        .bind(now())
        .bind(id.to_string())
        .bind(campaign.to_string())
        .execute(&self.pool)
        .await?;
        if result.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        self.character(campaign, id).await
    }

    /// Modification de sa présentation par le joueur à qui le personnage est
    /// confié (`NotFound` s'il ne l'est pas, ou plus).
    pub async fn update_character_profile(
        &self,
        campaign: CampaignId,
        id: CharacterId,
        owner: UserId,
        profile: &CharacterProfile,
    ) -> DbResult<Character> {
        let result = sqlx::query(
            "UPDATE characters \
             SET name = ?, concept = ?, description = ?, sheet = ?, updated_at = ? \
             WHERE id = ? AND campaign_id = ? AND owner_id = ?",
        )
        .bind(&profile.name)
        .bind(&profile.concept)
        .bind(&profile.description)
        .bind(sheet_json(&profile.sheet)?)
        .bind(now())
        .bind(id.to_string())
        .bind(campaign.to_string())
        .bind(owner.to_string())
        .execute(&self.pool)
        .await?;
        if result.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        self.character(campaign, id).await
    }

    /// Supprime un personnage et son portrait.
    pub async fn delete_character(&self, campaign: CampaignId, id: CharacterId) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        let portrait: Option<Option<String>> = sqlx::query_scalar(
            "SELECT portrait_id FROM characters WHERE id = ? AND campaign_id = ?",
        )
        .bind(id.to_string())
        .bind(campaign.to_string())
        .fetch_optional(&mut *tx)
        .await?;
        let Some(portrait) = portrait else {
            return Err(DbError::NotFound);
        };
        sqlx::query("DELETE FROM characters WHERE id = ?")
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        if let Some(portrait) = parse_asset_id("characters.portrait_id", portrait.as_deref())? {
            delete_image(&mut tx, portrait).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Confie le personnage à un joueur accepté de la campagne, ou le reprend
    /// (`None`). `NotFound` si le personnage n'existe pas ou si le joueur n'est
    /// pas (ou plus) accepté.
    pub async fn set_character_owner(
        &self,
        campaign: CampaignId,
        id: CharacterId,
        owner: Option<UserId>,
    ) -> DbResult<Character> {
        let result = match owner {
            Some(owner) => {
                sqlx::query(concat!(
                    "UPDATE characters SET owner_id = ?, updated_at = ? \
                     WHERE id = ? AND campaign_id = ? AND ",
                    approved_player!()
                ))
                .bind(owner.to_string())
                .bind(now())
                .bind(id.to_string())
                .bind(campaign.to_string())
                .bind(owner.to_string())
                .bind(campaign.to_string())
                .execute(&self.pool)
                .await?
            }
            None => {
                sqlx::query(
                    "UPDATE characters SET owner_id = NULL, updated_at = ? \
                     WHERE id = ? AND campaign_id = ?",
                )
                .bind(now())
                .bind(id.to_string())
                .bind(campaign.to_string())
                .execute(&self.pool)
                .await?
            }
        };
        if result.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        self.character(campaign, id).await
    }

    /// Un joueur accepté qui n'a pas encore de personnage choisit l'un de ceux
    /// que le MJ n'a confiés à personne. Faux si ce n'est plus possible (pris
    /// entre-temps, joueur déjà pourvu…).
    pub async fn claim_character(
        &self,
        campaign: CampaignId,
        id: CharacterId,
        player: UserId,
    ) -> DbResult<bool> {
        let result = sqlx::query(concat!(
            "UPDATE characters SET owner_id = ?, updated_at = ? \
             WHERE id = ? AND campaign_id = ? AND owner_id IS NULL \
               AND NOT EXISTS (SELECT 1 FROM characters other \
                               WHERE other.campaign_id = ? AND other.owner_id = ?) \
               AND ",
            approved_player!()
        ))
        .bind(player.to_string())
        .bind(now())
        .bind(id.to_string())
        .bind(campaign.to_string())
        .bind(campaign.to_string())
        .bind(player.to_string())
        .bind(player.to_string())
        .bind(campaign.to_string())
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    /// Le joueur rend un personnage qui lui était confié. Faux s'il ne l'était
    /// pas.
    pub async fn release_character(
        &self,
        campaign: CampaignId,
        id: CharacterId,
        player: UserId,
    ) -> DbResult<bool> {
        let result = sqlx::query(
            "UPDATE characters SET owner_id = NULL, updated_at = ? \
             WHERE id = ? AND campaign_id = ? AND owner_id = ?",
        )
        .bind(now())
        .bind(id.to_string())
        .bind(campaign.to_string())
        .bind(player.to_string())
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    /// Transfère un personnage (et son portrait) vers une autre campagne. Il
    /// reste confié à son joueur si celui-ci est accepté dans la nouvelle
    /// campagne ; sinon il redevient libre.
    pub async fn transfer_character(
        &self,
        from: CampaignId,
        id: CharacterId,
        to: CampaignId,
    ) -> DbResult<Character> {
        let mut tx = self.pool.begin().await?;
        // Les expressions de `SET` lisent la ligne avant modification :
        // `characters.owner_id` est le joueur actuel.
        let result = sqlx::query(
            "UPDATE characters \
             SET campaign_id = ?, updated_at = ?, \
                 owner_id = CASE WHEN EXISTS ( \
                     SELECT 1 FROM campaign_members m \
                     WHERE m.user_id = characters.owner_id AND m.campaign_id = ? \
                       AND m.role = 'player' AND m.status = 'approved' \
                 ) THEN owner_id ELSE NULL END \
             WHERE id = ? AND campaign_id = ?",
        )
        .bind(to.to_string())
        .bind(now())
        .bind(to.to_string())
        .bind(id.to_string())
        .bind(from.to_string())
        .execute(&mut *tx)
        .await?;
        if result.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        sqlx::query(
            "UPDATE assets SET campaign_id = ? \
             WHERE id = (SELECT portrait_id FROM characters WHERE id = ?)",
        )
        .bind(to.to_string())
        .bind(id.to_string())
        .execute(&mut *tx)
        .await?;
        carry_stats_over(&mut tx, id, from, to).await?;
        carry_abilities_over(&mut tx, id, from, to).await?;
        carry_inventory_over(&mut tx, id, from, to).await?;
        carry_journal_over(&mut tx, id, to).await?;
        tx.commit().await?;
        self.character(to, id).await
    }

    /// Remplace (ou retire, avec `None`) le portrait d'un personnage.
    pub async fn set_character_portrait(
        &self,
        campaign: CampaignId,
        id: CharacterId,
        image: Option<&NewImage>,
    ) -> DbResult<Character> {
        let mut tx = self.pool.begin().await?;
        let previous: Option<Option<String>> = sqlx::query_scalar(
            "SELECT portrait_id FROM characters WHERE id = ? AND campaign_id = ?",
        )
        .bind(id.to_string())
        .bind(campaign.to_string())
        .fetch_optional(&mut *tx)
        .await?;
        let Some(previous) = previous else {
            return Err(DbError::NotFound);
        };
        let portrait = match image {
            Some(image) => Some(insert_image(&mut tx, campaign, image).await?),
            None => None,
        };
        sqlx::query("UPDATE characters SET portrait_id = ?, updated_at = ? WHERE id = ?")
            .bind(portrait.map(|id| id.to_string()))
            .bind(now())
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        if let Some(previous) = parse_asset_id("characters.portrait_id", previous.as_deref())? {
            delete_image(&mut tx, previous).await?;
        }
        tx.commit().await?;
        self.character(campaign, id).await
    }
}

/// Fiche complète, telle qu'elle est rangée dans la base.
pub(crate) fn sheet_json(sheet: &CharacterSheet) -> DbResult<String> {
    serde_json::to_string(sheet).map_err(|e| corrupt("characters.sheet", e.to_string()))
}
