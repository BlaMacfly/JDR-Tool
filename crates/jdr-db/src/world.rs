//! Univers : types de lieux et arbre des lieux d'une campagne.

use std::collections::{HashMap, HashSet};

use jdr_core::world::{LOCATIONS_MAX, default_location_types, tree_order};
use jdr_core::{
    AssetId, CampaignId, Location, LocationDetails, LocationDraft, LocationFields, LocationId,
    LocationMove, LocationType, LocationTypeId, LocationTypesDraft, MapId, Neighbor,
};
use sqlx::AnyConnection;

use crate::assets::{NewImage, delete_image, insert_image};
use crate::convert::{corrupt, now, parse_id};
use crate::maps::delete_maps;
use crate::sql::{self, Flag};
use crate::{Database, DbError, DbResult};

#[derive(sqlx::FromRow)]
struct TypeRow {
    id: String,
    name: String,
    icon: String,
}

#[derive(sqlx::FromRow)]
struct LocationRow {
    id: String,
    parent_id: Option<String>,
    type_id: Option<String>,
    name: String,
    image_id: Option<String>,
    details: String,
    #[sqlx(try_from = "Flag")]
    revealed: bool,
    player_fields: String,
}

pub(crate) async fn insert_location_type(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    position: usize,
    name: &str,
    icon: &str,
) -> DbResult<LocationTypeId> {
    let id = LocationTypeId::new();
    let now = now();
    sql::query(
        "INSERT INTO location_types \
         (id, campaign_id, position, name, icon, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(campaign.to_string())
    .bind(position as i64)
    .bind(name)
    .bind(icon)
    .bind(&now)
    .bind(&now)
    .execute(&mut *conn)
    .await?;
    Ok(id)
}

/// Les types de lieux du cahier des charges, pour une nouvelle campagne.
pub(crate) async fn seed_default_location_types(
    conn: &mut AnyConnection,
    campaign: CampaignId,
) -> DbResult<()> {
    for (position, kind) in default_location_types().iter().enumerate() {
        insert_location_type(conn, campaign, position, &kind.name, &kind.icon).await?;
    }
    Ok(())
}

pub(crate) async fn location_types_of(
    conn: &mut AnyConnection,
    campaign: CampaignId,
) -> DbResult<Vec<LocationType>> {
    let rows: Vec<TypeRow> = sql::query_as(
        "SELECT id, name, icon FROM location_types WHERE campaign_id = ? ORDER BY position, id",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    rows.into_iter()
        .map(|row| {
            Ok(LocationType {
                id: parse_id("location_types.id", &row.id)?,
                name: row.name,
                icon: row.icon,
            })
        })
        .collect()
}

/// Tous les lieux de la campagne, dans l'ordre de l'arbre, voisins compris.
pub(crate) async fn locations_of(
    conn: &mut AnyConnection,
    campaign: CampaignId,
) -> DbResult<Vec<Location>> {
    let rows: Vec<LocationRow> = sql::query_as(
        "SELECT id, parent_id, type_id, name, image_id, details, revealed, player_fields \
         FROM locations WHERE campaign_id = ? ORDER BY position, id",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    let links: Vec<(String, String, String)> = sql::query_as(
        "SELECT n.location_a, n.location_b, n.note FROM location_neighbors n \
         JOIN locations l ON l.id = n.location_a WHERE l.campaign_id = ?",
    )
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    let mut neighbors: HashMap<LocationId, Vec<Neighbor>> = HashMap::new();
    for (a, b, note) in links {
        let a: LocationId = parse_id("location_neighbors.location_a", &a)?;
        let b: LocationId = parse_id("location_neighbors.location_b", &b)?;
        neighbors.entry(a).or_default().push(Neighbor {
            location: b,
            note: note.clone(),
        });
        neighbors
            .entry(b)
            .or_default()
            .push(Neighbor { location: a, note });
    }
    let locations = rows
        .into_iter()
        .map(|row| {
            let id: LocationId = parse_id("locations.id", &row.id)?;
            Ok(Location {
                id,
                parent: row
                    .parent_id
                    .as_deref()
                    .map(|p| parse_id("locations.parent_id", p))
                    .transpose()?,
                kind: row
                    .type_id
                    .as_deref()
                    .map(|t| parse_id("locations.type_id", t))
                    .transpose()?,
                name: row.name,
                image: row
                    .image_id
                    .as_deref()
                    .map(|i| parse_id("locations.image_id", i))
                    .transpose()?,
                details: serde_json::from_str(&row.details)
                    .map_err(|e| corrupt("locations.details", e.to_string()))?,
                revealed: row.revealed,
                player_fields: serde_json::from_str(&row.player_fields)
                    .map_err(|e| corrupt("locations.player_fields", e.to_string()))?,
                neighbors: neighbors.remove(&id).unwrap_or_default(),
            })
        })
        .collect::<DbResult<Vec<_>>>()?;
    Ok(tree_order(locations, |l| l.id, |l| l.parent))
}

/// Chaque lieu de la campagne et son parent.
pub(crate) async fn location_tree(
    conn: &mut AnyConnection,
    campaign: CampaignId,
) -> DbResult<HashMap<LocationId, Option<LocationId>>> {
    let rows: Vec<(String, Option<String>)> =
        sql::query_as("SELECT id, parent_id FROM locations WHERE campaign_id = ?")
            .bind(campaign.to_string())
            .fetch_all(&mut *conn)
            .await?;
    rows.into_iter()
        .map(|(id, parent)| {
            Ok((
                parse_id("locations.id", &id)?,
                parent
                    .as_deref()
                    .map(|p| parse_id("locations.parent_id", p))
                    .transpose()?,
            ))
        })
        .collect()
}

fn details_json(details: &LocationDetails) -> DbResult<String> {
    serde_json::to_string(details).map_err(|e| corrupt("locations.details", e.to_string()))
}

fn fields_json(fields: LocationFields) -> DbResult<String> {
    serde_json::to_string(&fields).map_err(|e| corrupt("locations.player_fields", e.to_string()))
}

/// Ordonne une paire de voisins comme la table l'exige.
fn pair(a: LocationId, b: LocationId) -> (String, String) {
    let (a, b) = (a.to_string(), b.to_string());
    if a < b { (a, b) } else { (b, a) }
}

/// Ajoute un lien de voisinage, s'il n'existe pas déjà (import).
pub(crate) async fn insert_neighbor(
    conn: &mut AnyConnection,
    a: LocationId,
    b: LocationId,
    note: &str,
) -> DbResult<()> {
    let (a, b) = pair(a, b);
    sql::query(
        "INSERT INTO location_neighbors (location_a, location_b, note) VALUES (?, ?, ?)          ON CONFLICT (location_a, location_b) DO NOTHING",
    )
    .bind(a)
    .bind(b)
    .bind(note)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Remplace les voisins de `id` (déjà validés et de la campagne).
pub(crate) async fn write_neighbors(
    conn: &mut AnyConnection,
    id: LocationId,
    neighbors: &[Neighbor],
) -> DbResult<()> {
    sql::query("DELETE FROM location_neighbors WHERE location_a = ? OR location_b = ?")
        .bind(id.to_string())
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
    for neighbor in neighbors {
        let (a, b) = pair(id, neighbor.location);
        sql::query(
            "INSERT INTO location_neighbors (location_a, location_b, note) VALUES (?, ?, ?) \
             ON CONFLICT (location_a, location_b) DO UPDATE SET note = excluded.note",
        )
        .bind(a)
        .bind(b)
        .bind(&neighbor.note)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Insère un lieu en dernier parmi ses frères (sans ses voisins).
pub(crate) async fn insert_location(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    id: LocationId,
    draft: &LocationDraft,
) -> DbResult<()> {
    let position: i64 = sql::query_scalar(
        "SELECT COALESCE(MAX(position) + 1, 0) FROM locations \
         WHERE campaign_id = ? AND parent_id IS NOT DISTINCT FROM ?",
    )
    .bind(campaign.to_string())
    .bind(draft.parent.map(|p| p.to_string()))
    .fetch_one(&mut *conn)
    .await?;
    let now = now();
    sql::query(
        "INSERT INTO locations \
         (id, campaign_id, parent_id, position, type_id, name, details, revealed, \
          player_fields, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(campaign.to_string())
    .bind(draft.parent.map(|p| p.to_string()))
    .bind(position)
    .bind(draft.kind.map(|k| k.to_string()))
    .bind(&draft.name)
    .bind(details_json(&draft.details)?)
    .bind(draft.revealed)
    .bind(fields_json(draft.player_fields)?)
    .bind(&now)
    .bind(&now)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Le lieu et tous ses sous-lieux.
async fn subtree(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    id: LocationId,
) -> DbResult<Vec<String>> {
    Ok(sql::query_scalar(
        "WITH RECURSIVE below (id) AS ( \
             SELECT id FROM locations WHERE id = ? AND campaign_id = ? \
             UNION SELECT l.id FROM locations l JOIN below b ON l.parent_id = b.id \
         ) SELECT id FROM below",
    )
    .bind(id.to_string())
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?)
}

impl Database {
    /// Les types de lieux de la campagne, dans leur ordre.
    pub async fn location_types(&self, campaign: CampaignId) -> DbResult<Vec<LocationType>> {
        let mut conn = self.pool.acquire().await?;
        location_types_of(&mut conn, campaign).await
    }

    /// Remplace les types de lieux par une saisie **déjà validée**. Les lieux
    /// d'un type retiré restent, sans type.
    pub async fn set_location_types(
        &self,
        campaign: CampaignId,
        draft: &LocationTypesDraft,
    ) -> DbResult<Vec<LocationType>> {
        let mut tx = self.pool.begin().await?;
        let existing: Vec<String> =
            sql::query_scalar("SELECT id FROM location_types WHERE campaign_id = ?")
                .bind(campaign.to_string())
                .fetch_all(&mut *tx)
                .await?;
        let kept: Vec<String> = draft
            .types
            .iter()
            .filter_map(|kind| kind.id.map(|id| id.to_string()))
            .filter(|id| existing.contains(id))
            .collect();
        for id in existing.iter().filter(|id| !kept.contains(id)) {
            sql::query("DELETE FROM location_types WHERE id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        for (position, kind) in draft.types.iter().enumerate() {
            match kind
                .id
                .map(|id| id.to_string())
                .filter(|id| kept.contains(id))
            {
                Some(id) => {
                    sql::query(
                        "UPDATE location_types SET position = ?, name = ?, icon = ?, \
                             updated_at = ? WHERE id = ?",
                    )
                    .bind(position as i64)
                    .bind(&kind.name)
                    .bind(&kind.icon)
                    .bind(now())
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                }
                None => {
                    insert_location_type(&mut tx, campaign, position, &kind.name, &kind.icon)
                        .await?;
                }
            }
        }
        let types = location_types_of(&mut tx, campaign).await?;
        tx.commit().await?;
        Ok(types)
    }

    /// Les lieux de la campagne, dans l'ordre de l'arbre.
    pub async fn locations(&self, campaign: CampaignId) -> DbResult<Vec<Location>> {
        let mut conn = self.pool.acquire().await?;
        locations_of(&mut conn, campaign).await
    }

    /// Un lieu de la campagne ; `NotFound` sinon.
    pub async fn location(&self, campaign: CampaignId, id: LocationId) -> DbResult<Location> {
        self.locations(campaign)
            .await?
            .into_iter()
            .find(|l| l.id == id)
            .ok_or(DbError::NotFound)
    }

    /// Chaque lieu de la campagne et son parent (pour vérifier un
    /// déplacement).
    pub async fn location_tree(
        &self,
        campaign: CampaignId,
    ) -> DbResult<HashMap<LocationId, Option<LocationId>>> {
        let mut conn = self.pool.acquire().await?;
        location_tree(&mut conn, campaign).await
    }

    /// Ajoute un lieu **déjà validé** (type, parent et voisins de la
    /// campagne), en dernier parmi ses frères. `Conflict` si la campagne a
    /// déjà [`LOCATIONS_MAX`] lieux.
    pub async fn create_location(
        &self,
        campaign: CampaignId,
        draft: &LocationDraft,
    ) -> DbResult<Location> {
        let id = LocationId::new();
        let mut tx = self.pool.begin().await?;
        let count: i64 = sql::query_scalar("SELECT COUNT(*) FROM locations WHERE campaign_id = ?")
            .bind(campaign.to_string())
            .fetch_one(&mut *tx)
            .await?;
        if count >= LOCATIONS_MAX as i64 {
            return Err(DbError::Conflict);
        }
        insert_location(&mut tx, campaign, id, draft).await?;
        write_neighbors(&mut tx, id, &draft.neighbors).await?;
        tx.commit().await?;
        self.location(campaign, id).await
    }

    /// Modifie la fiche d'un lieu (pas sa place : [`Database::move_location`]).
    pub async fn update_location(
        &self,
        campaign: CampaignId,
        id: LocationId,
        draft: &LocationDraft,
    ) -> DbResult<Location> {
        let mut tx = self.pool.begin().await?;
        let updated = sql::query(
            "UPDATE locations SET type_id = ?, name = ?, details = ?, revealed = ?, \
                 player_fields = ?, updated_at = ? \
             WHERE id = ? AND campaign_id = ?",
        )
        .bind(draft.kind.map(|k| k.to_string()))
        .bind(&draft.name)
        .bind(details_json(&draft.details)?)
        .bind(draft.revealed)
        .bind(fields_json(draft.player_fields)?)
        .bind(now())
        .bind(id.to_string())
        .bind(campaign.to_string())
        .execute(&mut *tx)
        .await?;
        if updated.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        write_neighbors(&mut tx, id, &draft.neighbors).await?;
        tx.commit().await?;
        self.location(campaign, id).await
    }

    /// Range un lieu sous `parent` (déjà vérifié), au rang demandé parmi ses
    /// nouveaux frères.
    pub async fn move_location(
        &self,
        campaign: CampaignId,
        id: LocationId,
        place: LocationMove,
    ) -> DbResult<Location> {
        let mut tx = self.pool.begin().await?;
        let mut siblings: Vec<String> = sql::query_scalar(
            "SELECT id FROM locations WHERE campaign_id = ? AND parent_id IS NOT DISTINCT FROM ? AND id <> ? \
             ORDER BY position, id",
        )
        .bind(campaign.to_string())
        .bind(place.parent.map(|p| p.to_string()))
        .bind(id.to_string())
        .fetch_all(&mut *tx)
        .await?;
        let moved = sql::query(
            "UPDATE locations SET parent_id = ?, updated_at = ? WHERE id = ? AND campaign_id = ?",
        )
        .bind(place.parent.map(|p| p.to_string()))
        .bind(now())
        .bind(id.to_string())
        .bind(campaign.to_string())
        .execute(&mut *tx)
        .await?;
        if moved.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        siblings.insert(place.index.min(siblings.len()), id.to_string());
        for (position, sibling) in siblings.iter().enumerate() {
            sql::query("UPDATE locations SET position = ? WHERE id = ?")
                .bind(position as i64)
                .bind(sibling)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        self.location(campaign, id).await
    }

    /// Supprime un lieu, ses sous-lieux, leurs images et leurs cartes. Renvoie
    /// le nom du lieu et le nombre de lieux supprimés.
    pub async fn delete_location(
        &self,
        campaign: CampaignId,
        id: LocationId,
    ) -> DbResult<(String, usize)> {
        let mut tx = self.pool.begin().await?;
        let name: Option<String> =
            sql::query_scalar("SELECT name FROM locations WHERE id = ? AND campaign_id = ?")
                .bind(id.to_string())
                .bind(campaign.to_string())
                .fetch_optional(&mut *tx)
                .await?;
        let name = name.ok_or(DbError::NotFound)?;
        let below = subtree(&mut tx, campaign, id).await?;
        let mut images: Vec<AssetId> = Vec::new();
        let mut maps: Vec<MapId> = Vec::new();
        for location in &below {
            let image: Option<String> =
                sql::query_scalar("SELECT image_id FROM locations WHERE id = ?")
                    .bind(location)
                    .fetch_one(&mut *tx)
                    .await?;
            if let Some(image) = image {
                images.push(parse_id("locations.image_id", &image)?);
            }
            let ids: Vec<String> = sql::query_scalar("SELECT id FROM maps WHERE location_id = ?")
                .bind(location)
                .fetch_all(&mut *tx)
                .await?;
            for map in ids {
                maps.push(parse_id("maps.id", &map)?);
            }
        }
        delete_maps(&mut tx, &maps).await?;
        sql::query("DELETE FROM locations WHERE id = ?")
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        for image in images {
            delete_image(&mut tx, image).await?;
        }
        tx.commit().await?;
        Ok((name, below.len()))
    }

    /// Pose ou retire l'image d'un lieu.
    pub async fn set_location_image(
        &self,
        campaign: CampaignId,
        id: LocationId,
        image: Option<&NewImage>,
    ) -> DbResult<Location> {
        let mut tx = self.pool.begin().await?;
        let old: Option<Option<String>> =
            sql::query_scalar("SELECT image_id FROM locations WHERE id = ? AND campaign_id = ?")
                .bind(id.to_string())
                .bind(campaign.to_string())
                .fetch_optional(&mut *tx)
                .await?;
        let old = old.ok_or(DbError::NotFound)?;
        let new = match image {
            Some(image) => Some(insert_image(&mut tx, campaign, image).await?),
            None => None,
        };
        sql::query("UPDATE locations SET image_id = ?, updated_at = ? WHERE id = ?")
            .bind(new.map(|asset| asset.to_string()))
            .bind(now())
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        if let Some(old) = old {
            delete_image(&mut tx, parse_id("locations.image_id", &old)?).await?;
        }
        tx.commit().await?;
        self.location(campaign, id).await
    }

    /// Identifiants des lieux de la campagne.
    pub async fn location_ids(&self, campaign: CampaignId) -> DbResult<HashSet<LocationId>> {
        Ok(self.location_tree(campaign).await?.into_keys().collect())
    }
}
