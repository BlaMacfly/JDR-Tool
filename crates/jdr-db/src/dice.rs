//! Lancers de dés et règles de lancer des campagnes.

use jdr_core::dice::DICE_ROLLS_KEPT;
use jdr_core::{
    CampaignId, Character, DiceRoll, DiceRollId, DiceRules, Role, RollVisibility, User, UserId,
};
use jdr_dice::Roll;

use crate::convert::{corrupt, now, parse_id, parse_timestamp};
use crate::sql::{self, Flag};
use crate::{Database, DbError, DbResult};

macro_rules! roll_columns {
    () => {
        "id, campaign_id, roller_id, roller_name, by_gm, character_id, character_name, \
         label, visibility, detail, shown_expression, created_at"
    };
}

#[derive(sqlx::FromRow)]
struct RollRow {
    id: String,
    campaign_id: String,
    roller_id: Option<String>,
    roller_name: String,
    #[sqlx(try_from = "Flag")]
    by_gm: bool,
    character_id: Option<String>,
    character_name: Option<String>,
    label: String,
    visibility: String,
    detail: String,
    shown_expression: Option<String>,
    created_at: String,
}

impl TryFrom<RollRow> for DiceRoll {
    type Error = DbError;

    fn try_from(row: RollRow) -> Result<Self, Self::Error> {
        Ok(DiceRoll {
            id: parse_id("dice_rolls.id", &row.id)?,
            campaign_id: parse_id("dice_rolls.campaign_id", &row.campaign_id)?,
            roller_id: row
                .roller_id
                .as_deref()
                .map(|id| parse_id("dice_rolls.roller_id", id))
                .transpose()?,
            roller_name: row.roller_name,
            by_gm: row.by_gm,
            character_id: row
                .character_id
                .as_deref()
                .map(|id| parse_id("dice_rolls.character_id", id))
                .transpose()?,
            character_name: row.character_name,
            label: row.label,
            visibility: RollVisibility::from_code(&row.visibility)
                .ok_or_else(|| corrupt("dice_rolls.visibility", row.visibility.clone()))?,
            roll: serde_json::from_str(&row.detail)
                .map_err(|e| corrupt("dice_rolls.detail", e.to_string()))?,
            shown_expression: row.shown_expression,
            created_at: parse_timestamp("dice_rolls.created_at", &row.created_at)?,
        })
    }
}

/// Lancer à enregistrer, déjà tiré.
pub struct NewRoll<'a> {
    pub campaign: CampaignId,
    pub roller: &'a User,
    /// Personnage pour qui l'on a lancé.
    pub character: Option<&'a Character>,
    /// Raison du lancer, déjà validée.
    pub label: &'a str,
    pub visibility: RollVisibility,
    pub roll: &'a Roll,
    /// Ce que verront les joueurs à la place du lancer résolu (voir
    /// [`DiceRoll::shown_expression`]).
    pub shown_expression: Option<&'a str>,
}

/// Qui consulte les lancers d'une campagne.
#[derive(Debug, Clone, Copy)]
pub enum RollViewer {
    /// Le MJ voit tout.
    Gm,
    /// Un joueur voit les lancers publics et les siens.
    Player(UserId),
}

/// Règles de lancer d'une campagne, lues sur `conn`.
pub(crate) async fn dice_rules_of(
    conn: &mut sqlx::AnyConnection,
    campaign: CampaignId,
) -> DbResult<DiceRules> {
    let stored: Option<String> = sql::query_scalar("SELECT dice_rules FROM campaigns WHERE id = ?")
        .bind(campaign.to_string())
        .fetch_optional(&mut *conn)
        .await?;
    let stored = stored.ok_or(DbError::NotFound)?;
    serde_json::from_str(&stored).map_err(|e| corrupt("campaigns.dice_rules", e.to_string()))
}

impl Database {
    /// Règles de lancer d'une campagne.
    pub async fn dice_rules(&self, campaign: CampaignId) -> DbResult<DiceRules> {
        let mut conn = self.pool.acquire().await?;
        dice_rules_of(&mut conn, campaign).await
    }

    /// Remplace les règles de lancer d'une campagne, **déjà validées** (voir
    /// [`DiceRules::normalized`]).
    pub async fn set_dice_rules(&self, campaign: CampaignId, rules: &DiceRules) -> DbResult<()> {
        let json = serde_json::to_string(rules)
            .map_err(|e| corrupt("campaigns.dice_rules", e.to_string()))?;
        let result = sql::query("UPDATE campaigns SET dice_rules = ?, updated_at = ? WHERE id = ?")
            .bind(json)
            .bind(now())
            .bind(campaign.to_string())
            .execute(&self.pool)
            .await?;
        if result.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        Ok(())
    }

    /// Enregistre un lancer. Au-delà de [`DICE_ROLLS_KEPT`] lancers dans la
    /// campagne, les plus anciens s'effacent.
    pub async fn record_roll(&self, new: NewRoll<'_>) -> DbResult<DiceRoll> {
        let id = DiceRollId::new();
        let detail = serde_json::to_string(new.roll)
            .map_err(|e| corrupt("dice_rolls.detail", e.to_string()))?;
        let mut tx = self.pool.begin().await?;
        sql::query(
            "INSERT INTO dice_rolls (id, campaign_id, roller_id, roller_name, by_gm, \
             character_id, character_name, label, visibility, expression, total, detail, \
             shown_expression, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id.to_string())
        .bind(new.campaign.to_string())
        .bind(new.roller.id.to_string())
        .bind(&new.roller.display_name)
        .bind(new.roller.role == Role::Gm)
        .bind(new.character.map(|character| character.id.to_string()))
        .bind(new.character.map(|character| character.name.as_str()))
        .bind(new.label)
        .bind(new.visibility.as_str())
        .bind(&new.roll.expression)
        .bind(new.roll.total)
        .bind(detail)
        .bind(new.shown_expression)
        .bind(now())
        .execute(&mut *tx)
        .await?;
        sql::query(
            "DELETE FROM dice_rolls WHERE campaign_id = ?1 AND id NOT IN \
             (SELECT id FROM dice_rolls WHERE campaign_id = ?1 ORDER BY id DESC LIMIT ?2)",
        )
        .bind(new.campaign.to_string())
        .bind(i64::from(DICE_ROLLS_KEPT))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        self.dice_roll(new.campaign, id).await
    }

    /// Un lancer d'une campagne.
    pub async fn dice_roll(&self, campaign: CampaignId, id: DiceRollId) -> DbResult<DiceRoll> {
        let row: Option<RollRow> = sql::query_as(concat!(
            "SELECT ",
            roll_columns!(),
            " FROM dice_rolls WHERE campaign_id = ? AND id = ?"
        ))
        .bind(campaign.to_string())
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?;
        row.ok_or(DbError::NotFound)?.try_into()
    }

    /// Lancers d'une campagne visibles de `viewer`, du plus récent au plus
    /// ancien, par pages.
    pub async fn dice_rolls(
        &self,
        campaign: CampaignId,
        viewer: RollViewer,
        before: Option<DiceRollId>,
        limit: u32,
    ) -> DbResult<Vec<DiceRoll>> {
        let player = match viewer {
            RollViewer::Gm => None,
            RollViewer::Player(id) => Some(id.to_string()),
        };
        let rows: Vec<RollRow> = sql::query_as(concat!(
            "SELECT ",
            roll_columns!(),
            " FROM dice_rolls WHERE campaign_id = ?1 AND (?2 IS NULL OR id < ?2) \
             AND (?4 IS NULL OR visibility = 'public' OR roller_id = ?4) \
             ORDER BY id DESC LIMIT ?3"
        ))
        .bind(campaign.to_string())
        .bind(before.map(|id| id.to_string()))
        .bind(i64::from(limit))
        .bind(player)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(DiceRoll::try_from).collect()
    }
}
