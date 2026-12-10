//! Brouillard de guerre.
//!
//! La carte est découpée en cellules carrées (256 au plus sur son grand
//! côté). Ce qu'un joueur voit est un ensemble de cellules :
//!
//! - ce que le MJ révèle **au groupe**, que tous voient ;
//! - plus ce qu'il révèle **à ce joueur**,
//! - moins ce qu'il **masque à ce joueur** en particulier.
//!
//! Révéler ou masquer s'applique à une forme (rectangle, ellipse, polygone
//! — un territoire entier, par exemple — ou toute la carte) : une cellule est
//! touchée si son centre est dans la forme. Le serveur ne donne à un joueur
//! que les tuiles du fond et les éléments qui touchent une cellule visible.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::maps::{MapPoint, Rect};
use crate::validation::Collector;
use crate::{UserId, ValidationErrors};

/// Cellules au plus sur le grand côté d'une carte.
pub const FOG_SIDE_CELLS: u32 = 256;
/// Côté minimal d'une cellule, en pixels.
pub const FOG_CELL_MIN: u32 = 8;
/// Points au plus dans un polygone de brouillard.
pub const FOG_POLYGON_POINTS_MAX: usize = 2000;

/// Découpage d'une carte en cellules de brouillard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FogGrid {
    /// Côté d'une cellule, en pixels de la carte.
    pub cell: u32,
    pub cols: u32,
    pub rows: u32,
}

impl FogGrid {
    pub fn of(width: u32, height: u32) -> Self {
        let side = width.max(height).max(1);
        let cell = side.div_ceil(FOG_SIDE_CELLS).max(FOG_CELL_MIN);
        Self {
            cell,
            cols: width.max(1).div_ceil(cell),
            rows: height.max(1).div_ceil(cell),
        }
    }

    pub fn len(&self) -> usize {
        self.cols as usize * self.rows as usize
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn index(&self, col: u32, row: u32) -> usize {
        row as usize * self.cols as usize + col as usize
    }

    /// Cellules (colonnes, lignes) qui touchent `rect`, bornées à la carte.
    fn span(&self, rect: &Rect) -> Option<(u32, u32, u32, u32)> {
        let cell = f64::from(self.cell);
        let last_col = f64::from(self.cols - 1);
        let last_row = f64::from(self.rows - 1);
        if rect.right() < 0.0 || rect.bottom() < 0.0 {
            return None;
        }
        let first_col = (rect.x / cell).floor().clamp(0.0, last_col) as u32;
        let first_row = (rect.y / cell).floor().clamp(0.0, last_row) as u32;
        if rect.x / cell > last_col + 1.0 || rect.y / cell > last_row + 1.0 {
            return None;
        }
        let end_col = (rect.right() / cell).floor().clamp(0.0, last_col) as u32;
        let end_row = (rect.bottom() / cell).floor().clamp(0.0, last_row) as u32;
        Some((first_col, first_row, end_col, end_row))
    }

    fn center(&self, col: u32, row: u32) -> (f64, f64) {
        let cell = f64::from(self.cell);
        ((f64::from(col) + 0.5) * cell, (f64::from(row) + 0.5) * cell)
    }
}

/// Ensemble de cellules. Échangé en JSON comme des longueurs de plages
/// alternées, en commençant par une plage de cellules **absentes** :
/// `{"cells": 6, "runs": [2, 3, 1]}` contient les cellules 2, 3 et 4.
#[derive(Clone, PartialEq, Eq)]
pub struct FogMask {
    len: usize,
    words: Vec<u64>,
}

impl FogMask {
    pub fn empty(len: usize) -> Self {
        Self {
            len,
            words: vec![0; len.div_ceil(64)],
        }
    }

    pub fn full(len: usize) -> Self {
        let mut mask = Self::empty(len);
        for index in 0..len {
            mask.set(index, true);
        }
        mask
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.words.iter().all(|w| *w == 0)
    }

    pub fn get(&self, index: usize) -> bool {
        index < self.len && self.words[index / 64] & (1 << (index % 64)) != 0
    }

    pub fn set(&mut self, index: usize, on: bool) {
        if index >= self.len {
            return;
        }
        let bit = 1u64 << (index % 64);
        if on {
            self.words[index / 64] |= bit;
        } else {
            self.words[index / 64] &= !bit;
        }
    }

    pub fn count(&self) -> usize {
        self.words.iter().map(|w| w.count_ones() as usize).sum()
    }

    pub fn union(&mut self, other: &FogMask) {
        for (word, other) in self.words.iter_mut().zip(&other.words) {
            *word |= other;
        }
    }

    pub fn subtract(&mut self, other: &FogMask) {
        for (word, other) in self.words.iter_mut().zip(&other.words) {
            *word &= !other;
        }
    }

    /// Une cellule de `rect` en fait-elle partie ?
    pub fn touches(&self, grid: &FogGrid, rect: &Rect) -> bool {
        let Some((c0, r0, c1, r1)) = grid.span(rect) else {
            return false;
        };
        (r0..=r1).any(|row| (c0..=c1).any(|col| self.get(grid.index(col, row))))
    }

    /// Contenu brut, un bit par cellule (pour la base).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes: Vec<u8> = self.words.iter().flat_map(|w| w.to_le_bytes()).collect();
        bytes.truncate(self.len.div_ceil(8));
        bytes
    }

    /// Relit [`FogMask::to_bytes`] ; `None` si la taille ne correspond pas.
    pub fn from_bytes(len: usize, bytes: &[u8]) -> Option<Self> {
        if bytes.len() != len.div_ceil(8) {
            return None;
        }
        let mut mask = Self::empty(len);
        for (index, chunk) in bytes.chunks(8).enumerate() {
            let mut word = [0u8; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            mask.words[index] = u64::from_le_bytes(word);
        }
        // Les bits au-delà de `len` sont ignorés.
        if !len.is_multiple_of(64)
            && let Some(last) = mask.words.last_mut()
        {
            *last &= (1u64 << (len % 64)) - 1;
        }
        Some(mask)
    }

    fn runs(&self) -> Vec<u32> {
        let mut runs = Vec::new();
        let mut current = false;
        let mut length = 0u32;
        for index in 0..self.len {
            if self.get(index) == current {
                length += 1;
            } else {
                runs.push(length);
                current = !current;
                length = 1;
            }
        }
        if length > 0 {
            runs.push(length);
        }
        runs
    }

    fn from_runs(len: usize, runs: &[u32]) -> Option<Self> {
        let mut mask = Self::empty(len);
        let mut index = 0usize;
        let mut on = false;
        for &run in runs {
            let end = index.checked_add(run as usize)?;
            if end > len {
                return None;
            }
            if on {
                for cell in index..end {
                    mask.set(cell, true);
                }
            }
            index = end;
            on = !on;
        }
        (index == len).then_some(mask)
    }
}

impl std::fmt::Debug for FogMask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "FogMask({} / {})", self.count(), self.len)
    }
}

#[derive(Serialize, Deserialize)]
struct FogMaskJson {
    cells: usize,
    runs: Vec<u32>,
}

impl Serialize for FogMask {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        FogMaskJson {
            cells: self.len,
            runs: self.runs(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for FogMask {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let json = FogMaskJson::deserialize(deserializer)?;
        if json.cells > (FOG_SIDE_CELLS * FOG_SIDE_CELLS) as usize {
            return Err(serde::de::Error::custom("brouillard trop grand"));
        }
        FogMask::from_runs(json.cells, &json.runs)
            .ok_or_else(|| serde::de::Error::custom("plages de brouillard incohérentes"))
    }
}

/// Forme à révéler ou masquer, en pixels de la carte.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FogShape {
    All,
    Rect {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    },
    Ellipse {
        cx: f64,
        cy: f64,
        rx: f64,
        ry: f64,
    },
    Polygon {
        points: Vec<MapPoint>,
    },
}

impl FogShape {
    /// Nombres finis, tailles positives, polygone d'au moins trois points.
    pub fn check(&self) -> Result<(), ValidationErrors> {
        let mut errors = Collector::default();
        let finite = |values: &[f64]| values.iter().all(|v| v.is_finite());
        let ok = match self {
            Self::All => true,
            Self::Rect {
                x,
                y,
                width,
                height,
            } => finite(&[*x, *y, *width, *height]) && *width >= 0.0 && *height >= 0.0,
            Self::Ellipse { cx, cy, rx, ry } => {
                finite(&[*cx, *cy, *rx, *ry]) && *rx >= 0.0 && *ry >= 0.0
            }
            Self::Polygon { points } => {
                (3..=FOG_POLYGON_POINTS_MAX).contains(&points.len())
                    && points.iter().all(|p| p.0.is_finite() && p.1.is_finite())
            }
        };
        if !ok {
            errors.push("shape", "Cette forme n'est pas valable.");
        }
        errors.finish()
    }

    fn bounds(&self) -> Option<Rect> {
        match self {
            Self::All => None,
            Self::Rect {
                x,
                y,
                width,
                height,
            } => Some(Rect {
                x: *x,
                y: *y,
                width: *width,
                height: *height,
            }),
            Self::Ellipse { cx, cy, rx, ry } => Some(Rect {
                x: cx - rx,
                y: cy - ry,
                width: 2.0 * rx,
                height: 2.0 * ry,
            }),
            Self::Polygon { points } => Some(Rect::around(points)),
        }
    }
}

/// Les cellules dont le centre est dans la forme. Une forme trop petite pour
/// contenir un centre touche au moins la cellule où elle se trouve.
pub fn cells_in(grid: &FogGrid, shape: &FogShape) -> FogMask {
    let mut mask = FogMask::empty(grid.len());
    let Some(bounds) = shape.bounds() else {
        return FogMask::full(grid.len());
    };
    let Some((c0, r0, c1, r1)) = grid.span(&bounds) else {
        return mask;
    };
    match shape {
        FogShape::All => unreachable!("traité plus haut"),
        FogShape::Rect { .. } => {
            for row in r0..=r1 {
                for col in c0..=c1 {
                    let (x, y) = grid.center(col, row);
                    if bounds.contains(x, y) {
                        mask.set(grid.index(col, row), true);
                    }
                }
            }
        }
        FogShape::Ellipse { cx, cy, rx, ry } => {
            for row in r0..=r1 {
                for col in c0..=c1 {
                    let (x, y) = grid.center(col, row);
                    let nx = if *rx > 0.0 {
                        (x - cx) / rx
                    } else {
                        f64::INFINITY
                    };
                    let ny = if *ry > 0.0 {
                        (y - cy) / ry
                    } else {
                        f64::INFINITY
                    };
                    if nx * nx + ny * ny <= 1.0 {
                        mask.set(grid.index(col, row), true);
                    }
                }
            }
        }
        FogShape::Polygon { points } => {
            // Balayage par ligne : intersections du polygone avec la ligne
            // des centres, puis remplissage entre paires.
            let n = points.len();
            for row in r0..=r1 {
                let (_, y) = grid.center(0, row);
                let mut crossings: Vec<f64> = Vec::new();
                let mut j = n - 1;
                for i in 0..n {
                    let (a, b) = (points[i], points[j]);
                    if (a.1 > y) != (b.1 > y) {
                        crossings.push(a.0 + (y - a.1) * (b.0 - a.0) / (b.1 - a.1));
                    }
                    j = i;
                }
                crossings.sort_by(f64::total_cmp);
                for pair in crossings.as_chunks::<2>().0 {
                    for col in c0..=c1 {
                        let (x, _) = grid.center(col, row);
                        if x >= pair[0] && x <= pair[1] {
                            mask.set(grid.index(col, row), true);
                        }
                    }
                }
            }
        }
    }
    if mask.is_empty() {
        let center = bounds.center();
        if let Some((col, row, _, _)) = grid.span(&Rect {
            x: center.0,
            y: center.1,
            width: 0.0,
            height: 0.0,
        }) {
            mask.set(grid.index(col, row), true);
        }
    }
    mask
}

coded_enum! {
    /// Révéler ou masquer.
    FogAction {
        Reveal => "reveal", "Révéler", "Révéler";
        Hide => "hide", "Masquer", "Masquer";
    }
}

/// À qui s'applique un changement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "audience", rename_all = "snake_case")]
pub enum FogAudience {
    Group,
    Player { player: UserId },
}

/// Changement demandé par le MJ.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FogChange {
    #[serde(flatten)]
    pub audience: FogAudience,
    pub action: FogAction,
    pub shape: FogShape,
}

/// Ce qui est révélé ou masqué pour un joueur, en plus du groupe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerFog {
    pub player: UserId,
    pub revealed: FogMask,
    pub hidden: FogMask,
}

/// Le brouillard d'une carte.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapFog {
    pub grid: FogGrid,
    /// Révélé à tout le groupe.
    pub group: FogMask,
    /// Différences propres à certains joueurs.
    pub players: Vec<PlayerFog>,
}

impl MapFog {
    /// Tout caché.
    pub fn new(grid: FogGrid) -> Self {
        Self {
            grid,
            group: FogMask::empty(grid.len()),
            players: Vec::new(),
        }
    }

    /// Applique un changement du MJ. Un joueur sans différence avec le groupe
    /// est retiré de la liste.
    pub fn apply(&mut self, change: &FogChange) {
        let cells = cells_in(&self.grid, &change.shape);
        match change.audience {
            FogAudience::Group => match change.action {
                FogAction::Reveal => self.group.union(&cells),
                FogAction::Hide => self.group.subtract(&cells),
            },
            FogAudience::Player { player } => {
                let len = self.grid.len();
                let index = match self.players.iter().position(|p| p.player == player) {
                    Some(index) => index,
                    None => {
                        self.players.push(PlayerFog {
                            player,
                            revealed: FogMask::empty(len),
                            hidden: FogMask::empty(len),
                        });
                        self.players.len() - 1
                    }
                };
                let own = &mut self.players[index];
                match change.action {
                    FogAction::Reveal => {
                        own.revealed.union(&cells);
                        own.hidden.subtract(&cells);
                    }
                    FogAction::Hide => {
                        own.hidden.union(&cells);
                        own.revealed.subtract(&cells);
                    }
                }
                if own.revealed.is_empty() && own.hidden.is_empty() {
                    self.players.remove(index);
                }
            }
        }
    }

    /// Ce que voit `player`.
    pub fn visible_for(&self, player: UserId) -> FogMask {
        let mut visible = self.group.clone();
        if let Some(own) = self.players.iter().find(|p| p.player == player) {
            visible.union(&own.revealed);
            visible.subtract(&own.hidden);
        }
        visible
    }

    /// Les différences par joueur, indexées.
    pub fn by_player(&self) -> HashMap<UserId, &PlayerFog> {
        self.players.iter().map(|p| (p.player, p)).collect()
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    fn player(n: u128) -> UserId {
        UserId::from_uuid(Uuid::from_u128(n))
    }

    #[test]
    fn the_grid_has_at_most_256_cells_per_side() {
        let grid = FogGrid::of(8000, 6000);
        assert_eq!(grid.cell, 32);
        assert_eq!((grid.cols, grid.rows), (250, 188));
        let small = FogGrid::of(100, 64);
        assert_eq!(small.cell, FOG_CELL_MIN);
        assert_eq!((small.cols, small.rows), (13, 8));
        assert_eq!(FogGrid::of(16_384, 16_384).cols, 256);
    }

    #[test]
    fn masks_round_trip_through_bytes_and_json() {
        let grid = FogGrid::of(800, 600);
        let mask = cells_in(
            &grid,
            &FogShape::Ellipse {
                cx: 400.0,
                cy: 300.0,
                rx: 120.0,
                ry: 80.0,
            },
        );
        assert!(mask.count() > 0);
        assert_eq!(
            FogMask::from_bytes(mask.len(), &mask.to_bytes()),
            Some(mask.clone())
        );
        assert_eq!(FogMask::from_bytes(mask.len(), &[0, 1]), None);
        let json = serde_json::to_string(&mask).unwrap();
        let back: FogMask = serde_json::from_str(&json).unwrap();
        assert_eq!(back, mask);
        assert!(serde_json::from_str::<FogMask>(r#"{"cells": 4, "runs": [1, 9]}"#).is_err());
        let few: FogMask = serde_json::from_str(r#"{"cells": 6, "runs": [2, 3, 1]}"#).unwrap();
        assert_eq!(
            (0..6).map(|i| few.get(i)).collect::<Vec<_>>(),
            [false, false, true, true, true, false]
        );
    }

    #[test]
    fn shapes_cover_the_cells_whose_center_they_contain() {
        let grid = FogGrid::of(80, 80); // 10 × 10 cellules de 8 px
        let rect = cells_in(
            &grid,
            &FogShape::Rect {
                x: 0.0,
                y: 0.0,
                width: 18.0,
                height: 8.0,
            },
        );
        assert_eq!(rect.count(), 2, "centres à 4 et 12 px");
        let triangle = cells_in(
            &grid,
            &FogShape::Polygon {
                points: vec![MapPoint(0.0, 0.0), MapPoint(80.0, 0.0), MapPoint(0.0, 80.0)],
            },
        );
        // Les cellules sous la diagonale, bord compris : 10 + 9 + … + 1.
        assert_eq!(triangle.count(), 55);
        let dot = cells_in(
            &grid,
            &FogShape::Rect {
                x: 41.0,
                y: 41.0,
                width: 1.0,
                height: 1.0,
            },
        );
        assert_eq!(dot.count(), 1, "une petite forme touche sa cellule");
        assert!(dot.get(grid.index(5, 5)));
        assert_eq!(cells_in(&grid, &FogShape::All).count(), 100);
        assert!(
            cells_in(
                &grid,
                &FogShape::Rect {
                    x: 200.0,
                    y: 0.0,
                    width: 5.0,
                    height: 5.0
                }
            )
            .is_empty()
        );
    }

    #[test]
    fn players_see_the_group_plus_their_own_differences() {
        let grid = FogGrid::of(80, 80);
        let mut fog = MapFog::new(grid);
        let left = FogShape::Rect {
            x: 0.0,
            y: 0.0,
            width: 40.0,
            height: 80.0,
        };
        let corner = FogShape::Rect {
            x: 0.0,
            y: 0.0,
            width: 16.0,
            height: 16.0,
        };
        let right = FogShape::Rect {
            x: 40.0,
            y: 0.0,
            width: 40.0,
            height: 80.0,
        };
        fog.apply(&FogChange {
            audience: FogAudience::Group,
            action: FogAction::Reveal,
            shape: left,
        });
        fog.apply(&FogChange {
            audience: FogAudience::Player { player: player(1) },
            action: FogAction::Hide,
            shape: corner.clone(),
        });
        fog.apply(&FogChange {
            audience: FogAudience::Player { player: player(2) },
            action: FogAction::Reveal,
            shape: right,
        });
        assert_eq!(fog.visible_for(player(1)).count(), 50 - 4);
        assert_eq!(fog.visible_for(player(2)).count(), 100);
        assert_eq!(fog.visible_for(player(3)).count(), 50);

        // Révéler à nouveau ce qui lui était masqué efface la différence.
        fog.apply(&FogChange {
            audience: FogAudience::Player { player: player(1) },
            action: FogAction::Reveal,
            shape: corner,
        });
        assert_eq!(fog.visible_for(player(1)).count(), 50);
        assert_eq!(fog.players.len(), 2, "révéler ajoute une différence propre");

        let visible = fog.visible_for(player(3));
        assert!(visible.touches(
            &grid,
            &Rect {
                x: 30.0,
                y: 30.0,
                width: 20.0,
                height: 5.0
            }
        ));
        assert!(!visible.touches(
            &grid,
            &Rect {
                x: 50.0,
                y: 30.0,
                width: 20.0,
                height: 5.0
            }
        ));
    }

    #[test]
    fn changes_are_exchanged_in_json() {
        let change: FogChange = serde_json::from_str(
            r#"{"audience": "player", "player": "00000000-0000-0000-0000-000000000001",
                "action": "hide", "shape": {"type": "rect", "x": 0, "y": 0, "width": 5, "height": 5}}"#,
        )
        .unwrap();
        assert_eq!(change.audience, FogAudience::Player { player: player(1) });
        assert_eq!(change.action, FogAction::Hide);
        assert!(change.shape.check().is_ok());
        assert!(
            FogShape::Polygon {
                points: vec![MapPoint(0.0, 0.0)]
            }
            .check()
            .is_err()
        );
    }
}
