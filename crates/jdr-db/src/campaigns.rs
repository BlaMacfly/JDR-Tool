//! Accès aux campagnes.

use chrono::{DateTime, SecondsFormat, Utc};
use jdr_core::{AccessCode, Campaign, CampaignDraft, CampaignId, CampaignStatus, CampaignUpdate};
use rand::RngExt;

use crate::{Database, DbError, DbResult};

/// Nombre de tirages tentés avant d'abandonner la génération d'un code unique.
/// Avec 31^8 codes possibles, une seule collision est déjà hautement improbable.
const ACCESS_CODE_ATTEMPTS: usize = 8;

#[derive(sqlx::FromRow)]
struct CampaignRow {
    id: String,
    name: String,
    description: String,
    universe: String,
    access_code: String,
    status: String,
    created_at: String,
    updated_at: String,
}

impl TryFrom<CampaignRow> for Campaign {
    type Error = DbError;

    fn try_from(row: CampaignRow) -> Result<Self, Self::Error> {
        Ok(Campaign {
            id: row
                .id
                .parse()
                .map_err(|e| corrupt("campaigns.id", format!("{e} ({})", row.id)))?,
            name: row.name,
            description: row.description,
            universe: row.universe,
            access_code: AccessCode::parse(&row.access_code)
                .map_err(|e| corrupt("campaigns.access_code", e.to_string()))?,
            status: CampaignStatus::from_code(&row.status)
                .ok_or_else(|| corrupt("campaigns.status", row.status.clone()))?,
            created_at: parse_timestamp("campaigns.created_at", &row.created_at)?,
            updated_at: parse_timestamp("campaigns.updated_at", &row.updated_at)?,
        })
    }
}

fn corrupt(context: &'static str, detail: String) -> DbError {
    DbError::Corrupt { context, detail }
}

fn parse_timestamp(context: &'static str, value: &str) -> DbResult<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .map(|date| date.with_timezone(&Utc))
        .map_err(|e| corrupt(context, format!("{e} ({value})")))
}

/// Format de stockage des dates : RFC 3339, UTC, précision fixe à la
/// milliseconde, ce qui rend l'ordre lexicographique égal à l'ordre chronologique.
fn format_timestamp(date: DateTime<Utc>) -> String {
    date.to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn is_access_code_conflict(error: &sqlx::Error) -> bool {
    match error {
        sqlx::Error::Database(db) => {
            db.is_unique_violation() && db.message().contains("access_code")
        }
        _ => false,
    }
}

impl Database {
    /// Crée une campagne à partir d'un brouillon **déjà validé**
    /// (voir [`CampaignDraft::normalized`]).
    pub async fn create_campaign(&self, draft: &CampaignDraft) -> DbResult<Campaign> {
        let id = CampaignId::new();
        let now = format_timestamp(Utc::now());
        let status = CampaignStatus::default();

        for _ in 0..ACCESS_CODE_ATTEMPTS {
            let code = {
                let mut rng = rand::rng();
                AccessCode::generate_with(|n| rng.random_range(0..n))
            };

            let result = sqlx::query(
                "INSERT INTO campaigns \
                 (id, name, description, universe, access_code, status, created_at, updated_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(id.to_string())
            .bind(&draft.name)
            .bind(&draft.description)
            .bind(&draft.universe)
            .bind(code.as_str())
            .bind(status.as_str())
            .bind(&now)
            .bind(&now)
            .execute(&self.pool)
            .await;

            match result {
                Ok(_) => return self.campaign(id).await,
                Err(error) if is_access_code_conflict(&error) => continue,
                Err(error) => return Err(error.into()),
            }
        }

        Err(DbError::AccessCodeExhausted)
    }

    /// Toutes les campagnes, la plus récemment modifiée en premier.
    pub async fn campaigns(&self) -> DbResult<Vec<Campaign>> {
        let rows: Vec<CampaignRow> = sqlx::query_as(
            "SELECT id, name, description, universe, access_code, status, created_at, updated_at \
             FROM campaigns ORDER BY updated_at DESC, id DESC",
        )
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter().map(Campaign::try_from).collect()
    }

    /// Une campagne par son identifiant.
    pub async fn campaign(&self, id: CampaignId) -> DbResult<Campaign> {
        let row: Option<CampaignRow> = sqlx::query_as(
            "SELECT id, name, description, universe, access_code, status, created_at, updated_at \
             FROM campaigns WHERE id = ?",
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?;

        row.ok_or(DbError::NotFound)?.try_into()
    }

    /// Une campagne par son code d'accès.
    pub async fn campaign_by_access_code(&self, code: &AccessCode) -> DbResult<Campaign> {
        let row: Option<CampaignRow> = sqlx::query_as(
            "SELECT id, name, description, universe, access_code, status, created_at, updated_at \
             FROM campaigns WHERE access_code = ?",
        )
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
        let result = sqlx::query(
            "UPDATE campaigns \
             SET name = ?, description = ?, universe = ?, status = ?, updated_at = ? \
             WHERE id = ?",
        )
        .bind(&update.name)
        .bind(&update.description)
        .bind(&update.universe)
        .bind(update.status.as_str())
        .bind(format_timestamp(Utc::now()))
        .bind(id.to_string())
        .execute(&self.pool)
        .await?;

        if result.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        self.campaign(id).await
    }

    /// Supprime définitivement une campagne.
    pub async fn delete_campaign(&self, id: CampaignId) -> DbResult<()> {
        let result = sqlx::query("DELETE FROM campaigns WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;

        if result.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        Ok(())
    }
}
