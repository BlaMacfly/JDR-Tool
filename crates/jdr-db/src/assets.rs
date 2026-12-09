//! Images importées (illustrations, portraits).
//!
//! Le contenu est rangé dans `asset_blobs`, une seule fois par contenu
//! identique ; chaque usage (l'illustration d'une campagne, le portrait d'un
//! personnage) a sa ligne dans `assets`. Une image n'a qu'un usage : la
//! remplacer ou supprimer ce qui l'utilise la supprime aussi, et son contenu
//! disparaît quand plus rien ne s'en sert.

use jdr_core::{AssetId, CampaignId, ImageFormat, ImageInfo};
use sqlx::SqliteConnection;

use crate::convert::{corrupt, now, parse_id};
use crate::{Database, DbError, DbResult};

/// Image validée, prête à être enregistrée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewImage {
    pub info: ImageInfo,
    /// Empreinte SHA-256 du contenu, en hexadécimal minuscule.
    pub sha256: String,
    pub data: Vec<u8>,
}

/// Image enregistrée (sans son contenu).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredImage {
    pub id: AssetId,
    pub campaign_id: CampaignId,
    pub info: ImageInfo,
    pub sha256: String,
}

#[derive(sqlx::FromRow)]
struct ImageRow {
    id: String,
    campaign_id: String,
    sha256: String,
    format: String,
    byte_size: i64,
    width: i64,
    height: i64,
}

impl TryFrom<ImageRow> for StoredImage {
    type Error = DbError;

    fn try_from(row: ImageRow) -> Result<Self, Self::Error> {
        let format = parse_format(&row.format)
            .ok_or_else(|| corrupt("assets.format", row.format.clone()))?;
        let dimension = |context, value: i64| {
            u32::try_from(value).map_err(|_| corrupt(context, value.to_string()))
        };
        Ok(StoredImage {
            id: parse_id("assets.id", &row.id)?,
            campaign_id: parse_id("assets.campaign_id", &row.campaign_id)?,
            info: ImageInfo {
                format,
                width: dimension("assets.width", row.width)?,
                height: dimension("assets.height", row.height)?,
                byte_size: u64::try_from(row.byte_size)
                    .map_err(|_| corrupt("assets.byte_size", row.byte_size.to_string()))?,
            },
            sha256: row.sha256,
        })
    }
}

/// Valeur stockée dans `assets.format`.
const fn format_code(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpeg",
        ImageFormat::Webp => "webp",
        ImageFormat::Gif => "gif",
    }
}

/// Format correspondant à une valeur de `assets.format`.
pub(crate) fn parse_format(code: &str) -> Option<ImageFormat> {
    ImageFormat::ALL
        .into_iter()
        .find(|format| format_code(*format) == code)
}

fn to_i64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

/// Enregistre une image pour une campagne et renvoie son identifiant.
pub(crate) async fn insert_image(
    conn: &mut SqliteConnection,
    campaign: CampaignId,
    image: &NewImage,
) -> DbResult<AssetId> {
    sqlx::query(
        "INSERT INTO asset_blobs (sha256, data) VALUES (?, ?) ON CONFLICT (sha256) DO NOTHING",
    )
    .bind(&image.sha256)
    .bind(&image.data)
    .execute(&mut *conn)
    .await?;

    let id = AssetId::new();
    sqlx::query(
        "INSERT INTO assets \
         (id, campaign_id, sha256, format, byte_size, width, height, created_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(campaign.to_string())
    .bind(&image.sha256)
    .bind(format_code(image.info.format))
    .bind(to_i64(image.info.byte_size))
    .bind(i64::from(image.info.width))
    .bind(i64::from(image.info.height))
    .bind(now())
    .execute(&mut *conn)
    .await?;
    Ok(id)
}

/// Supprime une image, et son contenu si plus rien ne s'en sert.
pub(crate) async fn delete_image(conn: &mut SqliteConnection, id: AssetId) -> DbResult<()> {
    sqlx::query("DELETE FROM assets WHERE id = ?")
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
    release_unused_blobs(conn).await
}

/// Supprime les contenus d'images que plus aucune image n'utilise.
pub(crate) async fn release_unused_blobs(conn: &mut SqliteConnection) -> DbResult<()> {
    sqlx::query(
        "DELETE FROM asset_blobs \
         WHERE NOT EXISTS (SELECT 1 FROM assets a WHERE a.sha256 = asset_blobs.sha256)",
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Lit un identifiant d'image facultatif stocké en base.
pub(crate) fn parse_asset_id(
    context: &'static str,
    value: Option<&str>,
) -> DbResult<Option<AssetId>> {
    value.map(|value| parse_id(context, value)).transpose()
}

impl Database {
    /// Une image par son identifiant (sans son contenu).
    pub async fn image(&self, id: AssetId) -> DbResult<StoredImage> {
        let row: Option<ImageRow> = sqlx::query_as(
            "SELECT id, campaign_id, sha256, format, byte_size, width, height \
             FROM assets WHERE id = ?",
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?;
        row.ok_or(DbError::NotFound)?.try_into()
    }

    /// Contenu d'une image.
    pub async fn image_data(&self, image: &StoredImage) -> DbResult<Vec<u8>> {
        let data: Option<Vec<u8>> =
            sqlx::query_scalar("SELECT data FROM asset_blobs WHERE sha256 = ?")
                .bind(&image.sha256)
                .fetch_optional(&self.pool)
                .await?;
        data.ok_or(DbError::NotFound)
    }

    /// Nombre de contenus d'images stockés (pour les tests et le diagnostic).
    pub async fn stored_image_blobs(&self) -> DbResult<u64> {
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM asset_blobs")
            .fetch_one(&self.pool)
            .await?;
        Ok(u64::try_from(count).unwrap_or_default())
    }
}
