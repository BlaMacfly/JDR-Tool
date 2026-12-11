//! Cartes : fond en tuiles, calques, éléments et brouillard de guerre.

use jdr_core::maps::{ELEMENTS_MAX, MAPS_MAX, default_layers};
use jdr_core::{
    AssetId, BackgroundState, CampaignId, ElementDraft, ElementKind, FogChange, FogGrid, FogMask,
    GameMap, LayerKind, LayersDraft, MapDraft, MapElement, MapElementId, MapFog, MapId, MapLayer,
    MapLayerId, MapPoint, MapTile, PlayerFog, UserId,
};
use sqlx::AnyConnection;

use crate::assets::{NewImage, insert_image, release_unused_blobs};
use crate::convert::{corrupt, now, parse_id};
use crate::sql::{self, Flag};
use crate::{Database, DbError, DbResult};

#[derive(sqlx::FromRow)]
struct MapRow {
    id: String,
    location_id: Option<String>,
    name: String,
    width: i64,
    height: i64,
    background: String,
    background_color: String,
    grid: String,
    scale: String,
    #[sqlx(try_from = "Flag")]
    shown_to_players: bool,
    #[sqlx(try_from = "Flag")]
    fog: bool,
}

macro_rules! map_columns {
    () => {
        "id, location_id, name, width, height, background, background_color, grid, scale, \
         shown_to_players, fog"
    };
}

fn side(context: &'static str, value: i64) -> DbResult<u32> {
    u32::try_from(value).map_err(|_| corrupt(context, value.to_string()))
}

impl TryFrom<MapRow> for GameMap {
    type Error = DbError;

    fn try_from(row: MapRow) -> DbResult<Self> {
        Ok(Self {
            id: parse_id("maps.id", &row.id)?,
            location: row
                .location_id
                .as_deref()
                .map(|l| parse_id("maps.location_id", l))
                .transpose()?,
            name: row.name,
            width: side("maps.width", row.width)?,
            height: side("maps.height", row.height)?,
            background: BackgroundState::from_code(&row.background)
                .ok_or_else(|| corrupt("maps.background", row.background.clone()))?,
            background_color: row.background_color,
            grid: serde_json::from_str(&row.grid)
                .map_err(|e| corrupt("maps.grid", e.to_string()))?,
            scale: serde_json::from_str(&row.scale)
                .map_err(|e| corrupt("maps.scale", e.to_string()))?,
            shown_to_players: row.shown_to_players,
            fog: row.fog,
        })
    }
}

#[derive(sqlx::FromRow)]
struct LayerRow {
    id: String,
    kind: String,
    name: String,
    #[sqlx(try_from = "Flag")]
    visible: bool,
    #[sqlx(try_from = "Flag")]
    locked: bool,
    #[sqlx(try_from = "Flag")]
    shown_to_players: bool,
}

impl TryFrom<LayerRow> for MapLayer {
    type Error = DbError;

    fn try_from(row: LayerRow) -> DbResult<Self> {
        Ok(Self {
            id: parse_id("map_layers.id", &row.id)?,
            kind: LayerKind::from_code(&row.kind)
                .ok_or_else(|| corrupt("map_layers.kind", row.kind.clone()))?,
            name: row.name,
            visible: row.visible,
            locked: row.locked,
            shown_to_players: row.shown_to_players,
        })
    }
}

#[derive(sqlx::FromRow)]
struct ElementRow {
    id: String,
    layer_id: String,
    kind: String,
    points: String,
    label: String,
    description: String,
    color: String,
    size: f64,
    rotation: f64,
    opacity: i64,
    location_id: Option<String>,
    target_map_id: Option<String>,
    character_id: Option<String>,
    #[sqlx(try_from = "Flag")]
    secret: bool,
}

macro_rules! element_columns {
    () => {
        "e.id, e.layer_id, e.kind, e.points, e.label, e.description, e.color, e.size, \
         e.rotation, e.opacity, e.location_id, e.target_map_id, e.character_id, e.secret"
    };
}

impl TryFrom<ElementRow> for MapElement {
    type Error = DbError;

    fn try_from(row: ElementRow) -> DbResult<Self> {
        Ok(Self {
            id: parse_id("map_elements.id", &row.id)?,
            layer: parse_id("map_elements.layer_id", &row.layer_id)?,
            kind: ElementKind::from_code(&row.kind)
                .ok_or_else(|| corrupt("map_elements.kind", row.kind.clone()))?,
            points: serde_json::from_str::<Vec<MapPoint>>(&row.points)
                .map_err(|e| corrupt("map_elements.points", e.to_string()))?,
            label: row.label,
            description: row.description,
            color: row.color,
            size: row.size,
            rotation: row.rotation,
            opacity: u8::try_from(row.opacity)
                .map_err(|_| corrupt("map_elements.opacity", row.opacity.to_string()))?,
            location: optional("map_elements.location_id", row.location_id)?,
            target: optional("map_elements.target_map_id", row.target_map_id)?,
            character: optional("map_elements.character_id", row.character_id)?,
            secret: row.secret,
        })
    }
}

fn optional<T: std::str::FromStr>(
    context: &'static str,
    value: Option<String>,
) -> DbResult<Option<T>>
where
    T::Err: std::fmt::Display,
{
    value.as_deref().map(|v| parse_id(context, v)).transpose()
}

fn json<T: serde::Serialize>(context: &'static str, value: &T) -> DbResult<String> {
    serde_json::to_string(value).map_err(|e| corrupt(context, e.to_string()))
}

pub(crate) async fn maps_of(
    conn: &mut AnyConnection,
    campaign: CampaignId,
) -> DbResult<Vec<GameMap>> {
    let rows: Vec<MapRow> = sql::query_as(concat!(
        "SELECT ",
        map_columns!(),
        " FROM maps WHERE campaign_id = ? ORDER BY lower(name), id"
    ))
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    rows.into_iter().map(GameMap::try_from).collect()
}

pub(crate) async fn map_of(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    id: MapId,
) -> DbResult<GameMap> {
    let row: Option<MapRow> = sql::query_as(concat!(
        "SELECT ",
        map_columns!(),
        " FROM maps WHERE id = ? AND campaign_id = ?"
    ))
    .bind(id.to_string())
    .bind(campaign.to_string())
    .fetch_optional(&mut *conn)
    .await?;
    row.ok_or(DbError::NotFound)?.try_into()
}

pub(crate) async fn layers_of(conn: &mut AnyConnection, map: MapId) -> DbResult<Vec<MapLayer>> {
    let rows: Vec<LayerRow> = sql::query_as(
        "SELECT id, kind, name, visible, locked, shown_to_players FROM map_layers \
         WHERE map_id = ? ORDER BY position, id",
    )
    .bind(map.to_string())
    .fetch_all(&mut *conn)
    .await?;
    rows.into_iter().map(MapLayer::try_from).collect()
}

/// Les éléments, dans l'ordre d'affichage (calque par calque, puis ordre de
/// création).
pub(crate) async fn elements_of(conn: &mut AnyConnection, map: MapId) -> DbResult<Vec<MapElement>> {
    let rows: Vec<ElementRow> = sql::query_as(concat!(
        "SELECT ",
        element_columns!(),
        " FROM map_elements e JOIN map_layers l ON l.id = e.layer_id \
         WHERE e.map_id = ? ORDER BY l.position, e.position, e.id"
    ))
    .bind(map.to_string())
    .fetch_all(&mut *conn)
    .await?;
    rows.into_iter().map(MapElement::try_from).collect()
}

pub(crate) async fn tiles_of(conn: &mut AnyConnection, map: MapId) -> DbResult<Vec<MapTile>> {
    let rows: Vec<(i64, i64, i64, String)> = sql::query_as(
        "SELECT level, x, y, asset_id FROM map_tiles WHERE map_id = ? ORDER BY level, y, x",
    )
    .bind(map.to_string())
    .fetch_all(&mut *conn)
    .await?;
    rows.into_iter()
        .map(|(level, x, y, asset)| {
            Ok(MapTile {
                level: u8::try_from(level)
                    .map_err(|_| corrupt("map_tiles.level", level.to_string()))?,
                x: side("map_tiles.x", x)?,
                y: side("map_tiles.y", y)?,
                asset: parse_id("map_tiles.asset_id", &asset)?,
            })
        })
        .collect()
}

fn mask(context: &'static str, len: usize, bytes: &[u8]) -> DbResult<FogMask> {
    if bytes.is_empty() {
        return Ok(FogMask::empty(len));
    }
    FogMask::from_bytes(len, bytes)
        .ok_or_else(|| corrupt(context, format!("{} octets", bytes.len())))
}

pub(crate) async fn fog_of(conn: &mut AnyConnection, map: &GameMap) -> DbResult<MapFog> {
    let grid = FogGrid::of(map.width, map.height);
    let group: Vec<u8> = sql::query_scalar("SELECT fog_group FROM maps WHERE id = ?")
        .bind(map.id.to_string())
        .fetch_one(&mut *conn)
        .await?;
    let rows: Vec<(String, Vec<u8>, Vec<u8>)> = sql::query_as(
        "SELECT user_id, revealed, hidden FROM map_fog_players WHERE map_id = ? ORDER BY user_id",
    )
    .bind(map.id.to_string())
    .fetch_all(&mut *conn)
    .await?;
    Ok(MapFog {
        grid,
        group: mask("maps.fog_group", grid.len(), &group)?,
        players: rows
            .into_iter()
            .map(|(user, revealed, hidden)| {
                Ok(PlayerFog {
                    player: parse_id("map_fog_players.user_id", &user)?,
                    revealed: mask("map_fog_players.revealed", grid.len(), &revealed)?,
                    hidden: mask("map_fog_players.hidden", grid.len(), &hidden)?,
                })
            })
            .collect::<DbResult<_>>()?,
    })
}

pub(crate) async fn write_fog(conn: &mut AnyConnection, map: MapId, fog: &MapFog) -> DbResult<()> {
    sql::query("UPDATE maps SET fog_group = ? WHERE id = ?")
        .bind(fog.group.to_bytes())
        .bind(map.to_string())
        .execute(&mut *conn)
        .await?;
    sql::query("DELETE FROM map_fog_players WHERE map_id = ?")
        .bind(map.to_string())
        .execute(&mut *conn)
        .await?;
    for player in &fog.players {
        sql::query(
            "INSERT INTO map_fog_players (map_id, user_id, revealed, hidden) VALUES (?, ?, ?, ?)",
        )
        .bind(map.to_string())
        .bind(player.player.to_string())
        .bind(player.revealed.to_bytes())
        .bind(player.hidden.to_bytes())
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Supprime des cartes et les images de leurs fonds.
pub(crate) async fn delete_maps(conn: &mut AnyConnection, maps: &[MapId]) -> DbResult<()> {
    for map in maps {
        sql::query(
            "DELETE FROM assets WHERE id IN (SELECT asset_id FROM map_tiles WHERE map_id = ?)",
        )
        .bind(map.to_string())
        .execute(&mut *conn)
        .await?;
        sql::query("DELETE FROM maps WHERE id = ?")
            .bind(map.to_string())
            .execute(&mut *conn)
            .await?;
    }
    if !maps.is_empty() {
        release_unused_blobs(conn).await?;
    }
    Ok(())
}

/// Supprime les tuiles du fond d'une carte et leurs images.
async fn clear_tiles(conn: &mut AnyConnection, map: MapId) -> DbResult<()> {
    sql::query("DELETE FROM assets WHERE id IN (SELECT asset_id FROM map_tiles WHERE map_id = ?)")
        .bind(map.to_string())
        .execute(&mut *conn)
        .await?;
    sql::query("DELETE FROM map_tiles WHERE map_id = ?")
        .bind(map.to_string())
        .execute(&mut *conn)
        .await?;
    release_unused_blobs(conn).await
}

/// Insère une carte et ses calques (par défaut si `layers` est vide).
pub(crate) async fn insert_map(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    id: MapId,
    draft: &MapDraft,
    layers: &LayersDraft,
) -> DbResult<Vec<MapLayerId>> {
    let now = now();
    let grid = FogGrid::of(draft.width, draft.height);
    sql::query(
        "INSERT INTO maps \
         (id, campaign_id, location_id, name, width, height, background_color, grid, scale, \
          shown_to_players, fog, fog_group, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(campaign.to_string())
    .bind(draft.location.map(|l| l.to_string()))
    .bind(&draft.name)
    .bind(i64::from(draft.width))
    .bind(i64::from(draft.height))
    .bind(&draft.background_color)
    .bind(json("maps.grid", &draft.grid)?)
    .bind(json("maps.scale", &draft.scale)?)
    .bind(draft.shown_to_players)
    .bind(draft.fog)
    .bind(FogMask::empty(grid.len()).to_bytes())
    .bind(&now)
    .bind(&now)
    .execute(&mut *conn)
    .await?;
    let defaults;
    let layers = if layers.layers.is_empty() {
        defaults = default_layers();
        &defaults
    } else {
        &layers.layers
    };
    let mut ids = Vec::with_capacity(layers.len());
    for (position, layer) in layers.iter().enumerate() {
        let layer_id = MapLayerId::new();
        insert_layer(conn, id, position, layer_id, layer).await?;
        ids.push(layer_id);
    }
    Ok(ids)
}

async fn insert_layer(
    conn: &mut AnyConnection,
    map: MapId,
    position: usize,
    id: MapLayerId,
    layer: &jdr_core::LayerDraft,
) -> DbResult<()> {
    sql::query(
        "INSERT INTO map_layers (id, map_id, position, kind, name, visible, locked, \
             shown_to_players) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(map.to_string())
    .bind(position as i64)
    .bind(layer.kind.code())
    .bind(&layer.name)
    .bind(layer.visible)
    .bind(layer.locked)
    .bind(layer.shown_to_players)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Écrit un élément déjà validé, en fin d'ordre d'affichage.
pub(crate) async fn insert_element(
    conn: &mut AnyConnection,
    map: MapId,
    id: MapElementId,
    draft: &ElementDraft,
) -> DbResult<()> {
    let position: i64 = sql::query_scalar(
        "SELECT COALESCE(MAX(position) + 1, 0) FROM map_elements WHERE map_id = ?",
    )
    .bind(map.to_string())
    .fetch_one(&mut *conn)
    .await?;
    let now = now();
    sql::query(
        "INSERT INTO map_elements \
         (id, map_id, layer_id, position, kind, points, label, description, color, size, \
          rotation, opacity, location_id, target_map_id, character_id, secret, created_at, \
          updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(map.to_string())
    .bind(draft.layer.to_string())
    .bind(position)
    .bind(draft.kind.code())
    .bind(json("map_elements.points", &draft.points)?)
    .bind(&draft.label)
    .bind(&draft.description)
    .bind(&draft.color)
    .bind(draft.size.unwrap_or(draft.kind.default_size()))
    .bind(draft.rotation)
    .bind(i64::from(draft.opacity))
    .bind(draft.location.map(|l| l.to_string()))
    .bind(draft.target.map(|t| t.to_string()))
    .bind(draft.character.map(|c| c.to_string()))
    .bind(draft.secret)
    .bind(&now)
    .bind(&now)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Insère une tuile (remplace celle qui occupait la place).
pub(crate) async fn insert_tile(
    conn: &mut AnyConnection,
    campaign: CampaignId,
    map: MapId,
    tile: (u8, u32, u32),
    image: &NewImage,
) -> DbResult<AssetId> {
    let (level, x, y) = tile;
    let old: Option<String> = sql::query_scalar(
        "SELECT asset_id FROM map_tiles WHERE map_id = ? AND level = ? AND x = ? AND y = ?",
    )
    .bind(map.to_string())
    .bind(i64::from(level))
    .bind(i64::from(x))
    .bind(i64::from(y))
    .fetch_optional(&mut *conn)
    .await?;
    let asset = insert_image(conn, campaign, image).await?;
    sql::query(
        "INSERT INTO map_tiles (map_id, level, x, y, asset_id) VALUES (?, ?, ?, ?, ?) \
         ON CONFLICT (map_id, level, x, y) DO UPDATE SET asset_id = excluded.asset_id",
    )
    .bind(map.to_string())
    .bind(i64::from(level))
    .bind(i64::from(x))
    .bind(i64::from(y))
    .bind(asset.to_string())
    .execute(&mut *conn)
    .await?;
    if let Some(old) = old {
        sql::query("DELETE FROM assets WHERE id = ?")
            .bind(old)
            .execute(&mut *conn)
            .await?;
        release_unused_blobs(conn).await?;
    }
    Ok(asset)
}

/// Tous les éléments tiennent dans une carte de `width` × `height`.
async fn elements_fit(
    conn: &mut AnyConnection,
    map: MapId,
    width: u32,
    height: u32,
) -> DbResult<bool> {
    let (w, h) = (f64::from(width), f64::from(height));
    Ok(elements_of(conn, map)
        .await?
        .iter()
        .all(|element| element.points.iter().all(|p| p.0 <= w && p.1 <= h)))
}

/// Nouvelles dimensions : le brouillard repart à zéro (tout caché), ses
/// cellules n'ayant plus la même taille.
async fn resize(conn: &mut AnyConnection, map: &GameMap, width: u32, height: u32) -> DbResult<()> {
    if (width, height) == (map.width, map.height) {
        return Ok(());
    }
    if !elements_fit(conn, map.id, width, height).await? {
        return Err(DbError::Conflict);
    }
    let grid = FogGrid::of(width, height);
    sql::query("UPDATE maps SET width = ?, height = ?, fog_group = ? WHERE id = ?")
        .bind(i64::from(width))
        .bind(i64::from(height))
        .bind(FogMask::empty(grid.len()).to_bytes())
        .bind(map.id.to_string())
        .execute(&mut *conn)
        .await?;
    sql::query("DELETE FROM map_fog_players WHERE map_id = ?")
        .bind(map.id.to_string())
        .execute(&mut *conn)
        .await?;
    Ok(())
}

impl Database {
    /// Les cartes de la campagne, par nom.
    pub async fn maps(&self, campaign: CampaignId) -> DbResult<Vec<GameMap>> {
        let mut conn = self.pool.acquire().await?;
        maps_of(&mut conn, campaign).await
    }

    /// Une carte de la campagne ; `NotFound` sinon.
    pub async fn map(&self, campaign: CampaignId, id: MapId) -> DbResult<GameMap> {
        let mut conn = self.pool.acquire().await?;
        map_of(&mut conn, campaign, id).await
    }

    pub async fn map_layers(&self, map: MapId) -> DbResult<Vec<MapLayer>> {
        let mut conn = self.pool.acquire().await?;
        layers_of(&mut conn, map).await
    }

    pub async fn map_elements(&self, map: MapId) -> DbResult<Vec<MapElement>> {
        let mut conn = self.pool.acquire().await?;
        elements_of(&mut conn, map).await
    }

    pub async fn map_tiles(&self, map: MapId) -> DbResult<Vec<MapTile>> {
        let mut conn = self.pool.acquire().await?;
        tiles_of(&mut conn, map).await
    }

    pub async fn map_fog(&self, map: &GameMap) -> DbResult<MapFog> {
        let mut conn = self.pool.acquire().await?;
        fog_of(&mut conn, map).await
    }

    /// Crée une carte **déjà validée** (lieu de la campagne), avec les calques
    /// par défaut, tout cachée. `Conflict` au-delà de [`MAPS_MAX`] cartes.
    pub async fn create_map(&self, campaign: CampaignId, draft: &MapDraft) -> DbResult<GameMap> {
        let id = MapId::new();
        let mut tx = self.pool.begin().await?;
        let count: i64 = sql::query_scalar("SELECT COUNT(*) FROM maps WHERE campaign_id = ?")
            .bind(campaign.to_string())
            .fetch_one(&mut *tx)
            .await?;
        if count >= MAPS_MAX as i64 {
            return Err(DbError::Conflict);
        }
        insert_map(&mut tx, campaign, id, draft, &LayersDraft::default()).await?;
        let map = map_of(&mut tx, campaign, id).await?;
        tx.commit().await?;
        Ok(map)
    }

    /// Modifie une carte **déjà validée**. Ses dimensions ne changent pas
    /// tant qu'elle a un fond ; changées, elles doivent contenir tous les
    /// éléments (`Conflict` sinon) et le brouillard repart à zéro.
    pub async fn update_map(
        &self,
        campaign: CampaignId,
        id: MapId,
        draft: &MapDraft,
    ) -> DbResult<GameMap> {
        let mut tx = self.pool.begin().await?;
        let map = map_of(&mut tx, campaign, id).await?;
        let resized = (draft.width, draft.height) != (map.width, map.height);
        if resized && map.background != BackgroundState::None {
            return Err(DbError::Conflict);
        }
        resize(&mut tx, &map, draft.width, draft.height).await?;
        sql::query(
            "UPDATE maps SET location_id = ?, name = ?, background_color = ?, grid = ?, \
                 scale = ?, shown_to_players = ?, fog = ?, updated_at = ? \
             WHERE id = ?",
        )
        .bind(draft.location.map(|l| l.to_string()))
        .bind(&draft.name)
        .bind(&draft.background_color)
        .bind(json("maps.grid", &draft.grid)?)
        .bind(json("maps.scale", &draft.scale)?)
        .bind(draft.shown_to_players)
        .bind(draft.fog)
        .bind(now())
        .bind(id.to_string())
        .execute(&mut *tx)
        .await?;
        let map = map_of(&mut tx, campaign, id).await?;
        tx.commit().await?;
        Ok(map)
    }

    /// Supprime une carte et son fond. Les éléments qui l'ouvraient restent,
    /// sans lien.
    pub async fn delete_map(&self, campaign: CampaignId, id: MapId) -> DbResult<GameMap> {
        let mut tx = self.pool.begin().await?;
        let map = map_of(&mut tx, campaign, id).await?;
        delete_maps(&mut tx, &[id]).await?;
        tx.commit().await?;
        Ok(map)
    }

    /// Commence un nouveau fond de `width` × `height` : l'ancien est effacé,
    /// les tuiles s'envoient ensuite une à une. Les éléments doivent tenir
    /// dans les nouvelles dimensions (`Conflict` sinon).
    pub async fn begin_map_background(
        &self,
        campaign: CampaignId,
        id: MapId,
        width: u32,
        height: u32,
    ) -> DbResult<GameMap> {
        let mut tx = self.pool.begin().await?;
        let map = map_of(&mut tx, campaign, id).await?;
        resize(&mut tx, &map, width, height).await?;
        clear_tiles(&mut tx, id).await?;
        sql::query("UPDATE maps SET background = 'uploading', updated_at = ? WHERE id = ?")
            .bind(now())
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        let map = map_of(&mut tx, campaign, id).await?;
        tx.commit().await?;
        Ok(map)
    }

    /// Enregistre une tuile du fond en cours d'envoi (taille déjà vérifiée).
    /// `Conflict` si aucun envoi n'est en cours.
    pub async fn put_map_tile(
        &self,
        campaign: CampaignId,
        id: MapId,
        tile: (u8, u32, u32),
        image: &NewImage,
    ) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        let map = map_of(&mut tx, campaign, id).await?;
        if map.background != BackgroundState::Uploading {
            return Err(DbError::Conflict);
        }
        insert_tile(&mut tx, campaign, id, tile, image).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Termine l'envoi du fond : `expected` tuiles doivent être là
    /// (`Conflict` sinon, avec le fond toujours en cours d'envoi).
    pub async fn finish_map_background(
        &self,
        campaign: CampaignId,
        id: MapId,
        expected: usize,
    ) -> DbResult<GameMap> {
        let mut tx = self.pool.begin().await?;
        let map = map_of(&mut tx, campaign, id).await?;
        if map.background != BackgroundState::Uploading {
            return Err(DbError::Conflict);
        }
        let count: i64 = sql::query_scalar("SELECT COUNT(*) FROM map_tiles WHERE map_id = ?")
            .bind(id.to_string())
            .fetch_one(&mut *tx)
            .await?;
        if count != expected as i64 {
            return Err(DbError::Conflict);
        }
        sql::query("UPDATE maps SET background = 'ready', updated_at = ? WHERE id = ?")
            .bind(now())
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        let map = map_of(&mut tx, campaign, id).await?;
        tx.commit().await?;
        Ok(map)
    }

    /// Retire le fond : la carte redevient vierge, à ses dimensions.
    pub async fn remove_map_background(
        &self,
        campaign: CampaignId,
        id: MapId,
    ) -> DbResult<GameMap> {
        let mut tx = self.pool.begin().await?;
        map_of(&mut tx, campaign, id).await?;
        clear_tiles(&mut tx, id).await?;
        sql::query("UPDATE maps SET background = 'none', updated_at = ? WHERE id = ?")
            .bind(now())
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        let map = map_of(&mut tx, campaign, id).await?;
        tx.commit().await?;
        Ok(map)
    }

    /// La tuile portée par une image, s'il s'agit d'une tuile de carte :
    /// (campagne, carte, tuile).
    pub async fn tile_of_asset(
        &self,
        asset: AssetId,
    ) -> DbResult<Option<(CampaignId, MapId, MapTile)>> {
        let row: Option<(String, String, i64, i64, i64)> = sql::query_as(
            "SELECT m.campaign_id, t.map_id, t.level, t.x, t.y FROM map_tiles t \
             JOIN maps m ON m.id = t.map_id WHERE t.asset_id = ?",
        )
        .bind(asset.to_string())
        .fetch_optional(&self.pool)
        .await?;
        row.map(|(campaign, map, level, x, y)| {
            Ok((
                parse_id("maps.campaign_id", &campaign)?,
                parse_id("map_tiles.map_id", &map)?,
                MapTile {
                    level: u8::try_from(level)
                        .map_err(|_| corrupt("map_tiles.level", level.to_string()))?,
                    x: side("map_tiles.x", x)?,
                    y: side("map_tiles.y", y)?,
                    asset,
                },
            ))
        })
        .transpose()
    }

    /// Remplace les calques par une saisie **déjà validée** (un seul calque de
    /// brouillard). Les éléments d'un calque retiré sont supprimés.
    pub async fn set_map_layers(
        &self,
        campaign: CampaignId,
        id: MapId,
        draft: &LayersDraft,
    ) -> DbResult<Vec<MapLayer>> {
        let mut tx = self.pool.begin().await?;
        map_of(&mut tx, campaign, id).await?;
        let existing: Vec<String> = sql::query_scalar("SELECT id FROM map_layers WHERE map_id = ?")
            .bind(id.to_string())
            .fetch_all(&mut *tx)
            .await?;
        let kept: Vec<String> = draft
            .layers
            .iter()
            .filter_map(|layer| layer.id.map(|id| id.to_string()))
            .filter(|layer| existing.contains(layer))
            .collect();
        for layer in existing.iter().filter(|layer| !kept.contains(layer)) {
            sql::query("DELETE FROM map_layers WHERE id = ?")
                .bind(layer)
                .execute(&mut *tx)
                .await?;
        }
        for (position, layer) in draft.layers.iter().enumerate() {
            match layer
                .id
                .map(|id| id.to_string())
                .filter(|layer| kept.contains(layer))
            {
                Some(layer_id) => {
                    // Un calque qui porte des éléments ne devient pas le
                    // brouillard.
                    if layer.kind == LayerKind::Fog {
                        let used: i64 = sql::query_scalar(
                            "SELECT COUNT(*) FROM map_elements WHERE layer_id = ?",
                        )
                        .bind(&layer_id)
                        .fetch_one(&mut *tx)
                        .await?;
                        if used > 0 {
                            return Err(DbError::Conflict);
                        }
                    }
                    sql::query(
                        "UPDATE map_layers SET position = ?, kind = ?, name = ?, visible = ?, \
                             locked = ?, shown_to_players = ? WHERE id = ?",
                    )
                    .bind(position as i64)
                    .bind(layer.kind.code())
                    .bind(&layer.name)
                    .bind(layer.visible)
                    .bind(layer.locked)
                    .bind(layer.shown_to_players)
                    .bind(layer_id)
                    .execute(&mut *tx)
                    .await?;
                }
                None => insert_layer(&mut tx, id, position, MapLayerId::new(), layer).await?,
            }
        }
        sql::query("UPDATE maps SET updated_at = ? WHERE id = ?")
            .bind(now())
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        let layers = layers_of(&mut tx, id).await?;
        tx.commit().await?;
        Ok(layers)
    }

    /// Ajoute un élément **déjà validé** (calque de la carte, liens de la
    /// campagne). `Conflict` au-delà de [`ELEMENTS_MAX`] éléments.
    pub async fn create_map_element(
        &self,
        campaign: CampaignId,
        map: MapId,
        draft: &ElementDraft,
    ) -> DbResult<MapElement> {
        let id = MapElementId::new();
        let mut tx = self.pool.begin().await?;
        map_of(&mut tx, campaign, map).await?;
        let count: i64 = sql::query_scalar("SELECT COUNT(*) FROM map_elements WHERE map_id = ?")
            .bind(map.to_string())
            .fetch_one(&mut *tx)
            .await?;
        if count >= ELEMENTS_MAX as i64 {
            return Err(DbError::Conflict);
        }
        insert_element(&mut tx, map, id, draft).await?;
        tx.commit().await?;
        Ok(MapElement::from_draft(id, draft.clone()))
    }

    /// Remplace un élément par une saisie **déjà validée**.
    pub async fn update_map_element(
        &self,
        campaign: CampaignId,
        map: MapId,
        id: MapElementId,
        draft: &ElementDraft,
    ) -> DbResult<MapElement> {
        let mut tx = self.pool.begin().await?;
        map_of(&mut tx, campaign, map).await?;
        let updated = sql::query(
            "UPDATE map_elements SET layer_id = ?, kind = ?, points = ?, label = ?, \
                 description = ?, color = ?, size = ?, rotation = ?, opacity = ?, \
                 location_id = ?, target_map_id = ?, character_id = ?, secret = ?, \
                 updated_at = ? \
             WHERE id = ? AND map_id = ?",
        )
        .bind(draft.layer.to_string())
        .bind(draft.kind.code())
        .bind(json("map_elements.points", &draft.points)?)
        .bind(&draft.label)
        .bind(&draft.description)
        .bind(&draft.color)
        .bind(draft.size.unwrap_or(draft.kind.default_size()))
        .bind(draft.rotation)
        .bind(i64::from(draft.opacity))
        .bind(draft.location.map(|l| l.to_string()))
        .bind(draft.target.map(|t| t.to_string()))
        .bind(draft.character.map(|c| c.to_string()))
        .bind(draft.secret)
        .bind(now())
        .bind(id.to_string())
        .bind(map.to_string())
        .execute(&mut *tx)
        .await?;
        if updated.rows_affected() == 0 {
            return Err(DbError::NotFound);
        }
        tx.commit().await?;
        Ok(MapElement::from_draft(id, draft.clone()))
    }

    /// Supprime un élément ; renvoie ce qu'il était (pour l'annulation).
    pub async fn delete_map_element(
        &self,
        campaign: CampaignId,
        map: MapId,
        id: MapElementId,
    ) -> DbResult<MapElement> {
        let mut tx = self.pool.begin().await?;
        map_of(&mut tx, campaign, map).await?;
        let element = elements_of(&mut tx, map)
            .await?
            .into_iter()
            .find(|e| e.id == id)
            .ok_or(DbError::NotFound)?;
        sql::query("DELETE FROM map_elements WHERE id = ?")
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(element)
    }

    /// Applique un changement de brouillard **déjà vérifié** (forme valable,
    /// joueur de la campagne).
    pub async fn change_map_fog(
        &self,
        campaign: CampaignId,
        id: MapId,
        change: &FogChange,
    ) -> DbResult<MapFog> {
        let mut tx = self.pool.begin().await?;
        let map = map_of(&mut tx, campaign, id).await?;
        let mut fog = fog_of(&mut tx, &map).await?;
        fog.apply(change);
        write_fog(&mut tx, id, &fog).await?;
        tx.commit().await?;
        Ok(fog)
    }

    /// Ce que voit un joueur d'une carte embrumée.
    pub async fn visible_fog(&self, map: &GameMap, player: UserId) -> DbResult<FogMask> {
        Ok(self.map_fog(map).await?.visible_for(player))
    }
}
