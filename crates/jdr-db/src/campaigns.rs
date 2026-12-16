//! Accès aux campagnes.

use jdr_core::{
    AccessCode, Campaign, CampaignAccess, CampaignDraft, CampaignId, CampaignStatus,
    CampaignUpdate, JoinPolicy, SheetFields, UserId,
};
use rand::RngExt;

use crate::assets::{NewImage, delete_image, insert_image, parse_asset_id, release_unused_blobs};
use crate::convert::{corrupt, now, parse_id, parse_timestamp};
use crate::inventory::seed_default_slots;
use crate::magic::seed_default_schools;
use crate::rarities::seed_default_rarities;
use crate::sql::{self, Flag};
use crate::states::seed_default_states;
use crate::stats::seed_default_sheet;
use crate::trade::seed_default_currencies;
use crate::world::seed_default_location_types;
use crate::{Database, DbError, DbResult};

/// Nombre de tirages tentés avant d'abandonner la génération d'un code unique.
/// Avec 31^8 codes possibles, une seule collision est déjà hautement improbable.
const ACCESS_CODE_ATTEMPTS: usize = 8;

/// Colonnes lues pour construire une [`Campaign`], préfixées par `c.`.
///
/// Macro plutôt que constante : `concat!` produit ainsi des requêtes entièrement
/// statiques, que sqlx accepte sans audit d'injection.
macro_rules! campaign_columns {
    () => {
        "c.id, c.name, c.description, c.public_description, c.universe, c.access_code, \
         c.status, c.join_policy, c.players_see_party, c.players_choose_characters, \
         c.players_edit_characters, c.player_fields, c.illustration_id, c.created_at, \
         c.updated_at"
    };
}
pub(crate) use campaign_columns;

#[derive(sqlx::FromRow)]
pub(crate) struct CampaignRow {
    id: String,
    name: String,
    description: String,
    public_description: String,
    universe: String,
    access_code: String,
    status: String,
    join_policy: String,
    #[sqlx(try_from = "Flag")]
    players_see_party: bool,
    #[sqlx(try_from = "Flag")]
    players_choose_characters: bool,
    #[sqlx(try_from = "Flag")]
    players_edit_characters: bool,
    player_fields: String,
    illustration_id: Option<String>,
    created_at: String,
    updated_at: String,
}

impl TryFrom<CampaignRow> for Campaign {
    type Error = DbError;

    fn try_from(row: CampaignRow) -> Result<Self, Self::Error> {
        Ok(Campaign {
            id: parse_id("campaigns.id", &row.id)?,
            name: row.name,
            description: row.description,
            public_description: row.public_description,
            universe: row.universe,
            access_code: AccessCode::parse(&row.access_code)
                .map_err(|e| corrupt("campaigns.access_code", e.to_string()))?,
            status: CampaignStatus::from_code(&row.status)
                .ok_or_else(|| corrupt("campaigns.status", row.status.clone()))?,
            access: CampaignAccess {
                join_policy: JoinPolicy::from_code(&row.join_policy)
                    .ok_or_else(|| corrupt("campaigns.join_policy", row.join_policy.clone()))?,
                players_see_party: row.players_see_party,
                players_choose_characters: row.players_choose_characters,
                players_edit_characters: row.players_edit_characters,
                player_fields: serde_json::from_str(&row.player_fields)
                    .map_err(|e| corrupt("campaigns.player_fields", e.to_string()))?,
            },
            illustration: parse_asset_id(
                "campaigns.illustration_id",
                row.illustration_id.as_deref(),
            )?,
            created_at: parse_timestamp("campaigns.created_at", &row.created_at)?,
            updated_at: parse_timestamp("campaigns.updated_at", &row.updated_at)?,
        })
    }
}

pub(crate) fn is_unique_violation_on(error: &sqlx::Error, column: &str) -> bool {
    match error {
        sqlx::Error::Database(db) => db.is_unique_violation() && db.message().contains(column),
        _ => false,
    }
}

pub(crate) fn random_access_code() -> AccessCode {
    let mut rng = rand::rng();
    AccessCode::generate_with(|n| rng.random_range(0..n))
}

impl Database {
    /// Crée une campagne à partir d'un brouillon **déjà validé**
    /// (voir [`CampaignDraft::normalized`]) ; `gm` en devient le maître du jeu.
    pub async fn create_campaign(&self, draft: &CampaignDraft, gm: UserId) -> DbResult<Campaign> {
        let id = CampaignId::new();
        let now = now();
        let status = CampaignStatus::default();
        let mut tx = self.pool.begin().await?;

        let mut inserted = false;
        for _ in 0..ACCESS_CODE_ATTEMPTS {
            let result = sql::query(
                "INSERT INTO campaigns \
                 (id, name, description, universe, access_code, status, created_at, updated_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(id.to_string())
            .bind(&draft.name)
            .bind(&draft.description)
            .bind(&draft.universe)
            .bind(random_access_code().as_str())
            .bind(status.as_str())
            .bind(&now)
            .bind(&now)
            .execute(&mut *tx)
            .await;

            match result {
                Ok(_) => {
                    inserted = true;
                    break;
                }
                Err(error) if is_unique_violation_on(&error, "access_code") => continue,
                Err(error) => return Err(error.into()),
            }
        }
        if !inserted {
            return Err(DbError::AccessCodeExhausted);
        }

        sql::query(
            "INSERT INTO campaign_members \
             (campaign_id, user_id, role, status, requested_at, decided_at) \
             VALUES (?, ?, 'gm', 'approved', ?, ?)",
        )
        .bind(id.to_string())
        .bind(gm.to_string())
        .bind(&now)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        seed_default_sheet(&mut tx, id).await?;
        seed_default_slots(&mut tx, id).await?;
        seed_default_rarities(&mut tx, id).await?;
        seed_default_currencies(&mut tx, id).await?;
        seed_default_location_types(&mut tx, id).await?;
        seed_default_schools(&mut tx, id).await?;
        seed_default_states(&mut tx, id).await?;

        tx.commit().await?;
        self.campaign(id).await
    }

    /// Toutes les campagnes du serveur, la plus récemment modifiée en premier.
    pub async fn campaigns(&self) -> DbResult<Vec<Campaign>> {
        let rows: Vec<CampaignRow> = sql::query_as(concat!(
            "SELECT ",
            campaign_columns!(),
            " FROM campaigns c ORDER BY c.updated_at DESC, c.id DESC"
        ))
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter().map(Campaign::try_from).collect()
    }

    /// Les campagnes dont `gm` est le maître du jeu, la plus récemment modifiée
    /// en premier.
    pub async fn campaigns_of_gm(&self, gm: UserId) -> DbResult<Vec<Campaign>> {
        let rows: Vec<CampaignRow> = sql::query_as(concat!(
            "SELECT ",
            campaign_columns!(),
            " FROM campaigns c \
             JOIN campaign_members m ON m.campaign_id = c.id \
             WHERE m.user_id = ? AND m.role = 'gm' \
             ORDER BY c.updated_at DESC, c.id DESC"
        ))
        .bind(gm.to_string())
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter().map(Campaign::try_from).collect()
    }

    /// Vrai si `user` est le maître du jeu de la campagne.
    pub async fn is_campaign_gm(&self, campaign: CampaignId, user: UserId) -> DbResult<bool> {
        let found: Option<i64> = sql::query_scalar(
            "SELECT 1 FROM campaign_members \
             WHERE campaign_id = ? AND user_id = ? AND role = 'gm'",
        )
        .bind(campaign.to_string())
        .bind(user.to_string())
        .fetch_optional(&self.pool)
        .await?;
        Ok(found.is_some())
    }

    /// Une campagne par son identifiant.
    pub async fn campaign(&self, id: CampaignId) -> DbResult<Campaign> {
        let row: Option<CampaignRow> = sql::query_as(concat!(
            "SELECT ",
            campaign_columns!(),
            " FROM campaigns c WHERE c.id = ?"
        ))
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?;

        row.ok_or(DbError::NotFound)?.try_into()
    }

    /// Une campagne par son code d'accès.
    pub async fn campaign_by_access_code(&self, code: &AccessCode) -> DbResult<Campaign> {
        let row: Option<CampaignRow> = sql::query_as(concat!(
            "SELECT ",
            campaign_columns!(),
            " FROM campaigns c WHERE c.access_code = ?"
        ))
        .bind(code.as_str())
        .fetch_optional(&self.pool)
        .await?;

        row.ok_or(DbError::NotFound)?.try_into()
    }

    /// Applique une modification **déjà validée** (voir [`CampaignUpdate::normalized`]).
    pub async fn update_campaign(
        &self,
        id: CampaignId,
        update: &CampaignUpdate,
    ) -> DbResult<Campaign> {
        let result = sql::query(
            "UPDATE campaigns \
             SET name = ?, description = ?, public_description = ?, universe = ?, status = ?, \
                 updated_at = ? \
             WHERE id = ?",
        )
        .bind(&update.name)
        .bind(&update.description)
        .bind(&update.public_description)
        .bind(&update.universe)
        .bind(update.status.as_str())
        .bind(now())
        .bind(id.to_string())
        .execute(&self.pool)
        .await?;

        if result.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        self.campaign(id).await
    }

    /// Change les règles d'accès des joueurs.
    pub async fn update_campaign_access(
        &self,
        id: CampaignId,
        access: &CampaignAccess,
    ) -> DbResult<Campaign> {
        let result = sql::query(
            "UPDATE campaigns \
             SET join_policy = ?, players_see_party = ?, players_choose_characters = ?, \
                 players_edit_characters = ?, player_fields = ?, updated_at = ? \
             WHERE id = ?",
        )
        .bind(access.join_policy.as_str())
        .bind(access.players_see_party)
        .bind(access.players_choose_characters)
        .bind(access.players_edit_characters)
        .bind(fields_json(access.player_fields)?)
        .bind(now())
        .bind(id.to_string())
        .execute(&self.pool)
        .await?;

        if result.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        self.campaign(id).await
    }

    /// Remplace le code d'accès : l'ancien cesse aussitôt de fonctionner. Les
    /// joueurs déjà admis gardent leur place.
    pub async fn regenerate_access_code(&self, id: CampaignId) -> DbResult<Campaign> {
        for _ in 0..ACCESS_CODE_ATTEMPTS {
            let result =
                sql::query("UPDATE campaigns SET access_code = ?, updated_at = ? WHERE id = ?")
                    .bind(random_access_code().as_str())
                    .bind(now())
                    .bind(id.to_string())
                    .execute(&self.pool)
                    .await;

            match result {
                Ok(done) if done.rows_affected() == 0 => return Err(DbError::NotFound),
                Ok(_) => return self.campaign(id).await,
                Err(error) if is_unique_violation_on(&error, "access_code") => continue,
                Err(error) => return Err(error.into()),
            }
        }
        Err(DbError::AccessCodeExhausted)
    }

    /// Remplace (ou retire, avec `None`) l'illustration de la campagne.
    pub async fn set_campaign_illustration(
        &self,
        id: CampaignId,
        image: Option<&NewImage>,
    ) -> DbResult<Campaign> {
        let mut tx = self.pool.begin().await?;
        let previous: Option<Option<String>> =
            sql::query_scalar("SELECT illustration_id FROM campaigns WHERE id = ?")
                .bind(id.to_string())
                .fetch_optional(&mut *tx)
                .await?;
        let Some(previous) = previous else {
            return Err(DbError::NotFound);
        };

        let illustration = match image {
            Some(image) => Some(insert_image(&mut tx, id, image).await?),
            None => None,
        };
        sql::query("UPDATE campaigns SET illustration_id = ?, updated_at = ? WHERE id = ?")
            .bind(illustration.map(|id| id.to_string()))
            .bind(now())
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        if let Some(previous) = parse_asset_id("campaigns.illustration_id", previous.as_deref())? {
            delete_image(&mut tx, previous).await?;
        }
        tx.commit().await?;
        self.campaign(id).await
    }

    /// Supprime définitivement une campagne, avec tout ce qui lui appartient
    /// (joueurs, séances, personnages, images).
    pub async fn delete_campaign(&self, id: CampaignId) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        let result = sql::query("DELETE FROM campaigns WHERE id = ?")
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        if result.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        release_unused_blobs(&mut tx).await?;
        tx.commit().await?;
        Ok(())
    }
}

/// Champs ouverts aux joueurs, tels qu'ils sont rangés dans la base.
pub(crate) fn fields_json(fields: SheetFields) -> DbResult<String> {
    serde_json::to_string(&fields).map_err(|e| corrupt("campaigns.player_fields", e.to_string()))
}
