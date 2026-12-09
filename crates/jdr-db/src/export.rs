//! Export et import d'une campagne (format décrit dans `jdr_core::export`).

use std::collections::HashMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use jdr_core::export::{
    EXPORT_FORMAT, EXPORT_VERSION, ExportedCampaign, ExportedChange, ExportedCharacter,
    ExportedImage, ExportedSession,
};
use jdr_core::{
    Campaign, CampaignExport, CampaignId, ChangeAction, CharacterId, GameSessionId,
    GameSessionStatus, User,
};
use sqlx::SqliteConnection;

use crate::assets::{NewImage, insert_image, parse_format};
use crate::campaigns::{
    CampaignRow, campaign_columns, fields_json, is_unique_violation_on, random_access_code,
};
use crate::characters::sheet_json;
use crate::convert::{corrupt, format_timestamp, now, parse_optional_timestamp, parse_timestamp};
use crate::history::{NewChange, insert_change, known_actions};
use crate::inventory::seed_default_slots;
use crate::stats::seed_default_sheet;
use crate::{Database, DbError, DbResult};

/// Tentatives de tirage d'un code d'accès libre.
const ACCESS_CODE_ATTEMPTS: usize = 8;

#[derive(sqlx::FromRow)]
struct CharacterExportRow {
    name: String,
    concept: String,
    description: String,
    gm_notes: String,
    portrait_id: Option<String>,
    owner_name: Option<String>,
    sheet: String,
    created_at: String,
}

#[derive(sqlx::FromRow)]
struct SessionExportRow {
    number: i64,
    title: String,
    status: String,
    scheduled_for: Option<String>,
    opened_at: Option<String>,
    closed_at: Option<String>,
    created_at: String,
}

#[derive(sqlx::FromRow)]
struct ChangeExportRow {
    actor_name: Option<String>,
    action: String,
    subject: String,
    detail: String,
    created_at: String,
}

#[derive(sqlx::FromRow)]
struct ImageExportRow {
    id: String,
    sha256: String,
    format: String,
    data: Vec<u8>,
}

/// Images d'une campagne, indexées par identifiant : (empreinte, format, contenu).
struct CampaignImages {
    by_id: HashMap<String, (String, String, Vec<u8>)>,
    exported: Vec<ExportedImage>,
}

impl CampaignImages {
    /// Empreinte de l'image `id`, ajoutée à la liste exportée si besoin.
    fn reference(&mut self, id: Option<&str>) -> DbResult<Option<String>> {
        let Some(id) = id else { return Ok(None) };
        let (sha256, format, data) = self
            .by_id
            .get(id)
            .ok_or_else(|| corrupt("assets.id", id.to_owned()))?;
        if !self.exported.iter().any(|image| &image.sha256 == sha256) {
            self.exported.push(ExportedImage {
                sha256: sha256.clone(),
                format: parse_format(format).ok_or_else(|| corrupt("assets.format", format))?,
                data: BASE64.encode(data),
            });
        }
        Ok(Some(sha256.clone()))
    }
}

impl Database {
    /// Export complet d'une campagne, lu dans une même transaction (donc
    /// cohérent même si la campagne change pendant la lecture).
    pub async fn export_campaign(
        &self,
        id: CampaignId,
        generator: &str,
    ) -> DbResult<CampaignExport> {
        let mut tx = self.pool.begin().await?;
        let campaign: Campaign = sqlx::query_as::<_, CampaignRow>(concat!(
            "SELECT ",
            campaign_columns!(),
            " FROM campaigns c WHERE c.id = ?"
        ))
        .bind(id.to_string())
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(DbError::NotFound)?
        .try_into()?;

        let image_rows: Vec<ImageExportRow> = sqlx::query_as(
            "SELECT a.id, a.sha256, a.format, b.data FROM assets a \
             JOIN asset_blobs b ON b.sha256 = a.sha256 WHERE a.campaign_id = ?",
        )
        .bind(id.to_string())
        .fetch_all(&mut *tx)
        .await?;
        let mut images = CampaignImages {
            by_id: image_rows
                .into_iter()
                .map(|row| (row.id, (row.sha256, row.format, row.data)))
                .collect(),
            exported: Vec::new(),
        };

        let illustration =
            images.reference(campaign.illustration.map(|id| id.to_string()).as_deref())?;

        let character_rows: Vec<CharacterExportRow> = sqlx::query_as(
            "SELECT c.name, c.concept, c.description, c.gm_notes, c.portrait_id, \
             u.display_name AS owner_name, c.sheet, c.created_at \
             FROM characters c LEFT JOIN users u ON u.id = c.owner_id \
             WHERE c.campaign_id = ? ORDER BY c.created_at, c.id",
        )
        .bind(id.to_string())
        .fetch_all(&mut *tx)
        .await?;
        let mut characters = Vec::with_capacity(character_rows.len());
        for row in character_rows {
            characters.push(ExportedCharacter {
                portrait: images.reference(row.portrait_id.as_deref())?,
                name: row.name,
                concept: row.concept,
                description: row.description,
                gm_notes: row.gm_notes,
                player: row.owner_name,
                sheet: serde_json::from_str(&row.sheet)
                    .map_err(|e| corrupt("characters.sheet", e.to_string()))?,
                created_at: parse_timestamp("characters.created_at", &row.created_at)?,
            });
        }

        let session_rows: Vec<SessionExportRow> = sqlx::query_as(
            "SELECT number, title, status, scheduled_for, opened_at, closed_at, created_at \
             FROM game_sessions WHERE campaign_id = ? ORDER BY number",
        )
        .bind(id.to_string())
        .fetch_all(&mut *tx)
        .await?;
        let sessions = session_rows
            .into_iter()
            .map(|row| {
                Ok(ExportedSession {
                    number: u32::try_from(row.number)
                        .map_err(|_| corrupt("game_sessions.number", row.number.to_string()))?,
                    title: row.title,
                    status: GameSessionStatus::from_code(&row.status)
                        .ok_or_else(|| corrupt("game_sessions.status", row.status.clone()))?,
                    scheduled_for: parse_optional_timestamp(
                        "game_sessions.scheduled_for",
                        row.scheduled_for.as_deref(),
                    )?,
                    opened_at: parse_optional_timestamp(
                        "game_sessions.opened_at",
                        row.opened_at.as_deref(),
                    )?,
                    closed_at: parse_optional_timestamp(
                        "game_sessions.closed_at",
                        row.closed_at.as_deref(),
                    )?,
                    created_at: parse_timestamp("game_sessions.created_at", &row.created_at)?,
                })
            })
            .collect::<DbResult<Vec<_>>>()?;

        let change_rows: Vec<ChangeExportRow> = sqlx::query_as(
            "SELECT actor_name, action, subject, detail, created_at \
             FROM change_log WHERE campaign_id = ? \
             AND action IN (SELECT value FROM json_each(?)) ORDER BY id",
        )
        .bind(id.to_string())
        .bind(known_actions())
        .fetch_all(&mut *tx)
        .await?;
        let history = change_rows
            .into_iter()
            .map(|row| {
                Ok(ExportedChange {
                    actor: row.actor_name,
                    action: ChangeAction::from_code(&row.action)
                        .ok_or_else(|| corrupt("change_log.action", row.action.clone()))?,
                    subject: row.subject,
                    detail: row.detail,
                    created_at: parse_timestamp("change_log.created_at", &row.created_at)?,
                })
            })
            .collect::<DbResult<Vec<_>>>()?;
        tx.commit().await?;

        Ok(CampaignExport {
            format: EXPORT_FORMAT.into(),
            version: EXPORT_VERSION,
            exported_at: chrono::Utc::now(),
            generator: generator.into(),
            campaign: ExportedCampaign {
                name: campaign.name,
                description: campaign.description,
                public_description: campaign.public_description,
                universe: campaign.universe,
                status: campaign.status,
                access: campaign.access,
                illustration,
                created_at: campaign.created_at,
            },
            characters,
            sessions,
            history,
            images: images.exported,
        })
    }

    /// Crée une campagne à partir d'un export **déjà validé**
    /// ([`CampaignExport::validated`]) dont les images ont été vérifiées
    /// (`images`, par empreinte). `gm` en devient le maître du jeu.
    ///
    /// Tout est écrit dans une seule transaction : un import qui échoue ne
    /// laisse rien derrière lui. Les personnages arrivent libres ; un nouveau
    /// code d'accès est tiré.
    pub async fn import_campaign(
        &self,
        export: &CampaignExport,
        images: &HashMap<String, NewImage>,
        gm: &User,
    ) -> DbResult<Campaign> {
        let id = CampaignId::new();
        let now = now();
        let mut tx = self.pool.begin().await?;
        let source = &export.campaign;

        let mut inserted = false;
        for _ in 0..ACCESS_CODE_ATTEMPTS {
            let result = sqlx::query(
                "INSERT INTO campaigns \
                 (id, name, description, public_description, universe, access_code, status, \
                  join_policy, players_see_party, players_choose_characters, \
                  players_edit_characters, player_fields, created_at, updated_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(id.to_string())
            .bind(&source.name)
            .bind(&source.description)
            .bind(&source.public_description)
            .bind(&source.universe)
            .bind(random_access_code().as_str())
            .bind(source.status.as_str())
            .bind(source.access.join_policy.as_str())
            .bind(source.access.players_see_party)
            .bind(source.access.players_choose_characters)
            .bind(source.access.players_edit_characters)
            .bind(fields_json(source.access.player_fields)?)
            .bind(format_timestamp(source.created_at))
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

        sqlx::query(
            "INSERT INTO campaign_members \
             (campaign_id, user_id, role, status, requested_at, decided_at) \
             VALUES (?, ?, 'gm', 'approved', ?, ?)",
        )
        .bind(id.to_string())
        .bind(gm.id.to_string())
        .bind(&now)
        .bind(&now)
        .execute(&mut *tx)
        .await?;

        if let Some(key) = &source.illustration {
            let asset = insert_image(&mut tx, id, image_for(images, key)?).await?;
            sqlx::query("UPDATE campaigns SET illustration_id = ? WHERE id = ?")
                .bind(asset.to_string())
                .bind(id.to_string())
                .execute(&mut *tx)
                .await?;
        }

        for character in &export.characters {
            let portrait = match &character.portrait {
                Some(key) => Some(insert_image(&mut tx, id, image_for(images, key)?).await?),
                None => None,
            };
            sqlx::query(
                "INSERT INTO characters \
                 (id, campaign_id, name, concept, description, gm_notes, portrait_id, \
                  sheet, created_at, updated_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(CharacterId::new().to_string())
            .bind(id.to_string())
            .bind(&character.name)
            .bind(&character.concept)
            .bind(&character.description)
            .bind(&character.gm_notes)
            .bind(portrait.map(|asset| asset.to_string()))
            .bind(sheet_json(&character.sheet)?)
            .bind(format_timestamp(character.created_at))
            .bind(&now)
            .execute(&mut *tx)
            .await?;
        }

        for session in &export.sessions {
            sqlx::query(
                "INSERT INTO game_sessions \
                 (id, campaign_id, number, title, status, scheduled_for, opened_at, closed_at, \
                  created_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(GameSessionId::new().to_string())
            .bind(id.to_string())
            .bind(i64::from(session.number))
            .bind(&session.title)
            .bind(session.status.as_str())
            .bind(session.scheduled_for.map(format_timestamp))
            .bind(session.opened_at.map(format_timestamp))
            .bind(session.closed_at.map(format_timestamp))
            .bind(format_timestamp(session.created_at))
            .execute(&mut *tx)
            .await?;
        }

        for change in &export.history {
            let entry = NewChange {
                campaign: Some(id),
                actor: None,
                action: change.action,
                subject: &change.subject,
                detail: &change.detail,
            };
            insert_change(
                &mut tx,
                &entry,
                change.actor.as_deref(),
                &format_timestamp(change.created_at),
            )
            .await?;
        }
        // Le format d'export ne porte pas encore les statistiques : la
        // campagne importée reçoit celles par défaut.
        seed_default_sheet(&mut tx, id).await?;
        seed_default_slots(&mut tx, id).await?;
        record_import(&mut tx, id, gm, &source.name, &now).await?;

        tx.commit().await?;
        self.campaign(id).await
    }
}

fn image_for<'a>(images: &'a HashMap<String, NewImage>, key: &str) -> DbResult<&'a NewImage> {
    images
        .get(key)
        .ok_or_else(|| corrupt("image importée", key.to_owned()))
}

async fn record_import(
    conn: &mut SqliteConnection,
    campaign: CampaignId,
    gm: &User,
    name: &str,
    at: &str,
) -> DbResult<()> {
    let entry = NewChange::in_campaign(campaign, gm, ChangeAction::CampaignImported, name);
    insert_change(conn, &entry, Some(&gm.display_name), at).await?;
    Ok(())
}
