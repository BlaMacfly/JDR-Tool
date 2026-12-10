//! Cartes : fond en tuiles, échelle, grille, calques et éléments dessinés.
//!
//! Une carte a ses propres coordonnées, en pixels de son fond (ou fixées à la
//! création pour une carte vierge). Son fond est découpé en tuiles carrées à
//! plusieurs niveaux de détail : l'interface n'affiche que celles qui sont à
//! l'écran, à la résolution utile, et le serveur ne donne aux joueurs que
//! celles qu'ils ont le droit de voir (voir [`crate::fog`]).
//!
//! Les éléments (zones, routes, villes…) sont rangés dans des calques ; chacun
//! peut mener à un lieu de l'univers ou à une carte plus détaillée.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::inventory::Measure;
use crate::stats::normalize_color;
use crate::validation::{Collector, collapse_spaces};
use crate::{CharacterId, LocationId, MapElementId, MapId, MapLayerId, ValidationErrors};

/// Cartes au plus dans une campagne.
pub const MAPS_MAX: usize = 500;
pub const MAP_NAME_MAX_CHARS: usize = 120;
/// Côté minimal et maximal d'une carte, en pixels.
pub const MAP_SIDE_MIN: u32 = 64;
pub const MAP_SIDE_MAX: u32 = 16_384;
/// Côté d'une tuile du fond, en pixels.
pub const TILE_SIZE: u32 = 512;
pub const LAYERS_MAX: usize = 30;
pub const LAYER_NAME_MAX_CHARS: usize = 40;
/// Éléments au plus sur une carte.
pub const ELEMENTS_MAX: usize = 5000;
/// Points au plus dans un tracé.
pub const ELEMENT_POINTS_MAX: usize = 2000;
pub const ELEMENT_LABEL_MAX_CHARS: usize = 80;
pub const ELEMENT_DESCRIPTION_MAX_CHARS: usize = 2000;
/// Taille d'un symbole, épaisseur d'un trait ou corps d'un texte, en pixels
/// de la carte.
pub const ELEMENT_SIZE_MAX: f64 = 500.0;
pub const SCALE_UNIT_MAX_CHARS: usize = 20;
pub const GRID_SIZE_MIN: u32 = 8;
pub const GRID_SIZE_MAX: u32 = 1024;
/// Couleur d'une carte vierge : un parchemin.
pub const DEFAULT_BACKGROUND: &str = "#e8dcc0";

/// Point d'une carte, en pixels ; échangé comme `[x, y]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MapPoint(pub f64, pub f64);

/// Rectangle aligné sur les axes, en pixels de la carte.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    pub fn intersects(&self, other: &Rect) -> bool {
        self.x <= other.right()
            && other.x <= self.right()
            && self.y <= other.bottom()
            && other.y <= self.bottom()
    }

    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x <= self.right() && y >= self.y && y <= self.bottom()
    }

    /// Le plus petit rectangle qui contient ces points (vide : à l'origine).
    pub fn around(points: &[MapPoint]) -> Self {
        let Some(first) = points.first() else {
            return Self {
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
            };
        };
        let (mut left, mut top, mut right, mut bottom) = (first.0, first.1, first.0, first.1);
        for point in points {
            left = left.min(point.0);
            top = top.min(point.1);
            right = right.max(point.0);
            bottom = bottom.max(point.1);
        }
        Self {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        }
    }

    pub fn grown(&self, margin: f64) -> Self {
        Self {
            x: self.x - margin,
            y: self.y - margin,
            width: self.width + 2.0 * margin,
            height: self.height + 2.0 * margin,
        }
    }

    pub fn center(&self) -> MapPoint {
        MapPoint(self.x + self.width / 2.0, self.y + self.height / 2.0)
    }
}

coded_enum! {
    /// Grille facultative.
    GridKind {
        None => "none", "Sans grille", "Sans grille";
        Square => "square", "Carrés", "Carrés";
        Hex => "hex", "Hexagones", "Hexagones";
    }
}

/// Grille dessinée sur la carte.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapGrid {
    pub kind: GridKind,
    /// Côté d'une case (largeur d'un hexagone), en pixels.
    pub size: u32,
    pub color: String,
    /// Opacité, de 0 à 100.
    pub opacity: u8,
}

impl Default for MapGrid {
    fn default() -> Self {
        Self {
            kind: GridKind::None,
            size: 64,
            color: "#000000".into(),
            opacity: 35,
        }
    }
}

/// Échelle : ce que représente une case de la grille (`1.5` « km »).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MapScale {
    #[serde(default)]
    pub distance: Option<Measure>,
    #[serde(default)]
    pub unit: String,
}

/// État du fond d'une carte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundState {
    /// Pas d'image : la couleur de fond seule.
    None,
    /// Tuiles en cours d'envoi (un envoi interrompu reste dans cet état).
    Uploading,
    Ready,
}

impl BackgroundState {
    pub const fn code(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Uploading => "uploading",
            Self::Ready => "ready",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "none" => Some(Self::None),
            "uploading" => Some(Self::Uploading),
            "ready" => Some(Self::Ready),
            _ => None,
        }
    }
}

/// Une carte.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameMap {
    pub id: MapId,
    /// Lieu dont c'est la carte.
    pub location: Option<LocationId>,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub background: BackgroundState,
    pub background_color: String,
    pub grid: MapGrid,
    pub scale: MapScale,
    /// Les joueurs y ont accès (dans les limites du brouillard).
    pub shown_to_players: bool,
    /// Brouillard de guerre : les joueurs ne voient que ce qui est révélé.
    pub fog: bool,
}

/// Carte saisie par le MJ. Les dimensions ne changent pas tant qu'une image
/// de fond est posée : ce sont les siennes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapDraft {
    #[serde(default)]
    pub location: Option<LocationId>,
    pub name: String,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub background_color: String,
    #[serde(default)]
    pub grid: MapGrid,
    #[serde(default)]
    pub scale: MapScale,
    #[serde(default)]
    pub shown_to_players: bool,
    #[serde(default = "yes")]
    pub fog: bool,
}

fn yes() -> bool {
    true
}

impl MapDraft {
    pub fn new(name: &str, width: u32, height: u32) -> Self {
        Self {
            location: None,
            name: name.to_owned(),
            width,
            height,
            background_color: DEFAULT_BACKGROUND.into(),
            grid: MapGrid::default(),
            scale: MapScale::default(),
            shown_to_players: false,
            fog: true,
        }
    }

    /// Nettoie et valide. Erreurs sur `name`, `width`, `height`,
    /// `background_color`, `grid.size`, `grid.color`, `grid.opacity`,
    /// `scale.unit`.
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        let name = collapse_spaces(&self.name);
        if name.is_empty() {
            errors.push("name", "Donnez un nom à cette carte.");
        }
        errors.max_chars("name", &name, MAP_NAME_MAX_CHARS);
        errors.no_control("name", &name);
        for (field, side) in [("width", self.width), ("height", self.height)] {
            if !(MAP_SIDE_MIN..=MAP_SIDE_MAX).contains(&side) {
                errors.push(field, format!("De {MAP_SIDE_MIN} à {MAP_SIDE_MAX} pixels."));
            }
        }
        let background_color = match normalize_color(&self.background_color) {
            Some(color) if color.is_empty() => DEFAULT_BACKGROUND.to_owned(),
            Some(color) => color,
            None => {
                errors.push(
                    "background_color",
                    "Couleur attendue sous la forme #rrggbb.",
                );
                String::new()
            }
        };
        let mut grid = self.grid;
        if !(GRID_SIZE_MIN..=GRID_SIZE_MAX).contains(&grid.size) {
            errors.push(
                "grid.size",
                format!("Une case mesure de {GRID_SIZE_MIN} à {GRID_SIZE_MAX} pixels."),
            );
        }
        match normalize_color(&grid.color) {
            Some(color) if color.is_empty() => grid.color = "#000000".into(),
            Some(color) => grid.color = color,
            None => errors.push("grid.color", "Couleur attendue sous la forme #rrggbb."),
        }
        if grid.opacity > 100 {
            errors.push("grid.opacity", "De 0 à 100.");
        }
        let unit = collapse_spaces(&self.scale.unit);
        errors.max_chars("scale.unit", &unit, SCALE_UNIT_MAX_CHARS);
        errors.no_control("scale.unit", &unit);
        errors.finish()?;
        Ok(Self {
            name,
            background_color,
            grid,
            scale: MapScale {
                distance: self.scale.distance,
                unit,
            },
            ..self
        })
    }
}

/// Niveaux de détail du fond : le niveau 0 est en pleine résolution, chaque
/// niveau suivant divise les côtés par deux, jusqu'à tenir dans une tuile.
pub fn tile_levels(width: u32, height: u32) -> u8 {
    let mut levels = 1;
    let mut side = width.max(height).max(1);
    while side > TILE_SIZE {
        side = side.div_ceil(2);
        levels += 1;
    }
    levels
}

/// Nombre de tuiles d'un fond complet, tous niveaux confondus.
pub fn tile_count(width: u32, height: u32) -> usize {
    (0..tile_levels(width, height))
        .map(|level| {
            let (cols, rows) = tile_grid(width, height, level);
            cols as usize * rows as usize
        })
        .sum()
}

/// Taille de l'image entière au niveau `level`.
pub fn level_size(width: u32, height: u32, level: u8) -> (u32, u32) {
    let factor = 1u32 << level.min(31);
    (width.div_ceil(factor), height.div_ceil(factor))
}

/// Nombre de tuiles (colonnes, lignes) au niveau `level`.
pub fn tile_grid(width: u32, height: u32, level: u8) -> (u32, u32) {
    let (w, h) = level_size(width, height, level);
    (w.div_ceil(TILE_SIZE), h.div_ceil(TILE_SIZE))
}

/// Taille en pixels de la tuile (`x`, `y`) du niveau `level`, si elle existe.
pub fn tile_pixels(width: u32, height: u32, level: u8, x: u32, y: u32) -> Option<(u32, u32)> {
    if level >= tile_levels(width, height) {
        return None;
    }
    let (w, h) = level_size(width, height, level);
    let (cols, rows) = tile_grid(width, height, level);
    if x >= cols || y >= rows {
        return None;
    }
    Some((
        (w - x * TILE_SIZE).min(TILE_SIZE),
        (h - y * TILE_SIZE).min(TILE_SIZE),
    ))
}

/// Ce que couvre la tuile (`x`, `y`) du niveau `level`, en pixels de la
/// carte.
pub fn tile_bounds(width: u32, height: u32, level: u8, x: u32, y: u32) -> Rect {
    let span = f64::from(TILE_SIZE) * f64::from(1u32 << level.min(31));
    let left = f64::from(x) * span;
    let top = f64::from(y) * span;
    Rect {
        x: left,
        y: top,
        width: (left + span).min(f64::from(width)) - left,
        height: (top + span).min(f64::from(height)) - top,
    }
}

/// Une tuile du fond et l'image qui la porte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapTile {
    pub level: u8,
    pub x: u32,
    pub y: u32,
    pub asset: crate::AssetId,
}

coded_enum! {
    /// Nature d'un calque. Le brouillard de guerre a le sien, qui ne porte pas
    /// d'éléments : il règle l'affichage et le verrouillage du brouillard.
    LayerKind {
        Geography => "geography", "Géographie", "Géographie";
        Borders => "borders", "Frontières", "Frontières";
        Politics => "politics", "Politique", "Politique";
        Territories => "territories", "Territoires", "Territoires";
        Factions => "factions", "Factions", "Factions";
        Places => "places", "Lieux", "Lieux";
        Npcs => "npcs", "PNJ", "PNJ";
        Characters => "characters", "Personnages", "Personnages";
        Events => "events", "Événements", "Événements";
        Fog => "fog", "Brouillard de guerre", "Brouillard de guerre";
        Custom => "custom", "Calque libre", "Calques libres";
    }
}

/// Calque d'une carte.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapLayer {
    pub id: MapLayerId,
    pub kind: LayerKind,
    pub name: String,
    /// Affiché dans l'éditeur du MJ.
    pub visible: bool,
    /// Ses éléments ne se sélectionnent ni ne se modifient.
    pub locked: bool,
    /// Ses éléments sont montrés aux joueurs (dans les limites du
    /// brouillard).
    pub shown_to_players: bool,
}

/// Calque saisi ; `id` absent pour un nouveau.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayerDraft {
    #[serde(default)]
    pub id: Option<MapLayerId>,
    pub kind: LayerKind,
    pub name: String,
    #[serde(default = "yes")]
    pub visible: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default = "yes")]
    pub shown_to_players: bool,
}

/// La liste complète des calques, du dessous au-dessus.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LayersDraft {
    #[serde(default)]
    pub layers: Vec<LayerDraft>,
}

impl LayersDraft {
    /// Nettoie et valide : un calque de brouillard et un seul, noms
    /// obligatoires. Erreurs sur `layers` et `layers.{n}.name`.
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        if self.layers.is_empty() || self.layers.len() > LAYERS_MAX {
            errors.push("layers", format!("De 1 à {LAYERS_MAX} calques."));
        }
        let fogs = self
            .layers
            .iter()
            .filter(|l| l.kind == LayerKind::Fog)
            .count();
        if fogs != 1 {
            errors.push(
                "layers",
                "Une carte a un calque de brouillard de guerre, et un seul.",
            );
        }
        let mut ids = HashSet::new();
        let mut layers = Vec::with_capacity(self.layers.len());
        for (index, layer) in self.layers.into_iter().enumerate() {
            let field = format!("layers.{index}.name");
            let name = collapse_spaces(&layer.name);
            if name.is_empty() {
                errors.push(&field, "Donnez un nom à ce calque.");
            }
            errors.max_chars(&field, &name, LAYER_NAME_MAX_CHARS);
            errors.no_control(&field, &name);
            if let Some(id) = layer.id
                && !ids.insert(id)
            {
                errors.push(&field, "Ce calque figure deux fois dans la liste.");
            }
            layers.push(LayerDraft { name, ..layer });
        }
        errors.finish()?;
        Ok(Self { layers })
    }
}

/// Les calques d'une nouvelle carte : ceux du cahier des charges. PNJ et
/// événements sont cachés aux joueurs tant que le MJ ne les montre pas.
pub fn default_layers() -> Vec<LayerDraft> {
    [
        LayerKind::Geography,
        LayerKind::Borders,
        LayerKind::Politics,
        LayerKind::Territories,
        LayerKind::Factions,
        LayerKind::Places,
        LayerKind::Npcs,
        LayerKind::Characters,
        LayerKind::Events,
        LayerKind::Fog,
    ]
    .into_iter()
    .map(|kind| LayerDraft {
        id: None,
        kind,
        name: kind.label().to_owned(),
        visible: true,
        locked: false,
        shown_to_players: !matches!(kind, LayerKind::Npcs | LayerKind::Events),
    })
    .collect()
}

/// Forme d'un élément.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    /// Un symbole ou un texte, en un point.
    Point,
    /// Un tracé ouvert.
    Line,
    /// Une surface fermée.
    Area,
}

coded_enum! {
    /// Nature d'un élément de carte.
    ElementKind {
        Zone => "zone", "Zone", "Zones";
        Territory => "territory", "Territoire", "Territoires";
        Forest => "forest", "Forêt", "Forêts";
        Mountain => "mountain", "Montagnes", "Montagnes";
        Border => "border", "Frontière", "Frontières";
        Road => "road", "Route", "Routes";
        River => "river", "Rivière", "Rivières";
        City => "city", "Ville", "Villes";
        Village => "village", "Village", "Villages";
        Dungeon => "dungeon", "Donjon", "Donjons";
        Marker => "marker", "Marqueur", "Marqueurs";
        Character => "character", "Personnage", "Personnages";
        Label => "label", "Texte", "Textes";
    }
}

impl ElementKind {
    pub const fn shape(self) -> Shape {
        match self {
            Self::Zone | Self::Territory | Self::Forest | Self::Mountain => Shape::Area,
            Self::Border | Self::Road | Self::River => Shape::Line,
            Self::City
            | Self::Village
            | Self::Dungeon
            | Self::Marker
            | Self::Character
            | Self::Label => Shape::Point,
        }
    }

    pub const fn default_color(self) -> &'static str {
        match self {
            Self::Zone => "#8a6d3b",
            Self::Territory => "#b03a2e",
            Self::Forest => "#2e7d32",
            Self::Mountain => "#6d5d4b",
            Self::Border => "#7b1f1f",
            Self::Road => "#8d6e63",
            Self::River => "#1e88e5",
            Self::City => "#4a148c",
            Self::Village => "#5d4037",
            Self::Dungeon => "#212121",
            Self::Marker => "#c62828",
            Self::Character => "#00695c",
            Self::Label => "#2b2118",
        }
    }

    /// Taille du symbole, épaisseur du trait ou corps du texte.
    pub const fn default_size(self) -> f64 {
        match self {
            Self::Zone | Self::Territory | Self::Forest | Self::Mountain => 3.0,
            Self::Border => 4.0,
            Self::Road => 5.0,
            Self::River => 8.0,
            Self::City => 36.0,
            Self::Village => 24.0,
            Self::Dungeon | Self::Marker | Self::Character => 30.0,
            Self::Label => 28.0,
        }
    }

    /// Symbole d'un élément ponctuel.
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::City => "♜",
            Self::Village => "⌂",
            Self::Dungeon => "☠",
            Self::Marker => "⚑",
            Self::Character => "●",
            Self::Mountain => "▲",
            Self::Forest => "♣",
            _ => "",
        }
    }

    /// Calque où il se range par défaut.
    pub const fn default_layer(self) -> LayerKind {
        match self {
            Self::Zone | Self::Forest | Self::Mountain | Self::River | Self::Road => {
                LayerKind::Geography
            }
            Self::Territory => LayerKind::Territories,
            Self::Border => LayerKind::Borders,
            Self::City | Self::Village | Self::Dungeon => LayerKind::Places,
            Self::Marker | Self::Label => LayerKind::Events,
            Self::Character => LayerKind::Characters,
        }
    }
}

/// Élément dessiné sur une carte.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MapElement {
    pub id: MapElementId,
    pub layer: MapLayerId,
    pub kind: ElementKind,
    pub points: Vec<MapPoint>,
    pub label: String,
    pub description: String,
    pub color: String,
    pub size: f64,
    /// Rotation d'un symbole ou d'un texte, en degrés (0 à 360).
    pub rotation: f64,
    /// Opacité, de 0 à 100.
    pub opacity: u8,
    /// Lieu de l'univers qu'il représente.
    pub location: Option<LocationId>,
    /// Carte plus détaillée qu'il ouvre.
    pub target: Option<MapId>,
    /// Personnage qu'il représente (pion).
    pub character: Option<CharacterId>,
    /// Caché aux joueurs, quel que soit son calque.
    pub secret: bool,
}

/// Élément saisi.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ElementDraft {
    pub layer: MapLayerId,
    pub kind: ElementKind,
    pub points: Vec<MapPoint>,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub size: Option<f64>,
    #[serde(default)]
    pub rotation: f64,
    #[serde(default = "opaque")]
    pub opacity: u8,
    #[serde(default)]
    pub location: Option<LocationId>,
    #[serde(default)]
    pub target: Option<MapId>,
    #[serde(default)]
    pub character: Option<CharacterId>,
    #[serde(default)]
    pub secret: bool,
}

fn opaque() -> u8 {
    100
}

/// Arrondi au dixième de pixel : assez précis, et des fichiers lisibles.
fn tenth(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

impl ElementDraft {
    pub fn new(layer: MapLayerId, kind: ElementKind, points: Vec<MapPoint>) -> Self {
        Self {
            layer,
            kind,
            points,
            label: String::new(),
            description: String::new(),
            color: String::new(),
            size: None,
            rotation: 0.0,
            opacity: 100,
            location: None,
            target: None,
            character: None,
            secret: false,
        }
    }

    /// Nettoie et valide pour une carte de `width` × `height` : nombre de
    /// points selon la forme, points dans la carte, textes, couleur, taille.
    /// Le calque et les liens se vérifient contre la campagne. Erreurs sur
    /// `points`, `label`, `description`, `color`, `size`, `rotation`,
    /// `opacity`, `character`.
    pub fn normalized(self, width: u32, height: u32) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        let count = self.points.len();
        match self.kind.shape() {
            Shape::Point if count != 1 => errors.push("points", "Un symbole se pose en un point."),
            Shape::Line if count < 2 => {
                errors.push("points", "Un tracé compte au moins deux points.")
            }
            Shape::Area if count < 3 => {
                errors.push("points", "Une surface compte au moins trois points.");
            }
            _ => {}
        }
        if count > ELEMENT_POINTS_MAX {
            errors.push(
                "points",
                format!("{ELEMENT_POINTS_MAX} points au plus par tracé."),
            );
        }
        let (w, h) = (f64::from(width), f64::from(height));
        let inside = self.points.iter().all(|p| {
            p.0.is_finite()
                && p.1.is_finite()
                && (0.0..=w).contains(&p.0)
                && (0.0..=h).contains(&p.1)
        });
        if !inside {
            errors.push("points", "Chaque point doit être sur la carte.");
        }
        let points = self
            .points
            .iter()
            .map(|p| MapPoint(tenth(p.0), tenth(p.1)))
            .collect();
        let label = collapse_spaces(&self.label);
        errors.max_chars("label", &label, ELEMENT_LABEL_MAX_CHARS);
        errors.no_control("label", &label);
        let description = self.description.trim().to_owned();
        errors.max_chars("description", &description, ELEMENT_DESCRIPTION_MAX_CHARS);
        let color = match normalize_color(&self.color) {
            Some(color) if color.is_empty() => self.kind.default_color().to_owned(),
            Some(color) => color,
            None => {
                errors.push("color", "Couleur attendue sous la forme #rrggbb.");
                String::new()
            }
        };
        let size = self.size.unwrap_or(self.kind.default_size());
        if !size.is_finite() || !(1.0..=ELEMENT_SIZE_MAX).contains(&size) {
            errors.push("size", format!("De 1 à {ELEMENT_SIZE_MAX} pixels."));
        }
        if !self.rotation.is_finite() {
            errors.push("rotation", "Angle invalide.");
        }
        if self.opacity > 100 {
            errors.push("opacity", "De 0 à 100.");
        }
        if self.character.is_some() && self.kind != ElementKind::Character {
            errors.push("character", "Seul un pion représente un personnage.");
        }
        errors.finish()?;
        Ok(Self {
            points,
            label,
            description,
            color,
            size: Some(tenth(size)),
            rotation: tenth(self.rotation.rem_euclid(360.0)),
            ..self
        })
    }
}

impl MapElement {
    /// L'élément construit depuis une saisie validée.
    pub fn from_draft(id: MapElementId, draft: ElementDraft) -> Self {
        Self {
            id,
            layer: draft.layer,
            kind: draft.kind,
            size: draft.size.unwrap_or(draft.kind.default_size()),
            points: draft.points,
            label: draft.label,
            description: draft.description,
            color: draft.color,
            rotation: draft.rotation,
            opacity: draft.opacity,
            location: draft.location,
            target: draft.target,
            character: draft.character,
            secret: draft.secret,
        }
    }

    /// La saisie qui le recrée à l'identique.
    pub fn draft(&self) -> ElementDraft {
        ElementDraft {
            layer: self.layer,
            kind: self.kind,
            points: self.points.clone(),
            label: self.label.clone(),
            description: self.description.clone(),
            color: self.color.clone(),
            size: Some(self.size),
            rotation: self.rotation,
            opacity: self.opacity,
            location: self.location,
            target: self.target,
            character: self.character,
            secret: self.secret,
        }
    }

    /// Ce qu'il couvre, trait et symbole compris (le texte d'un symbole est
    /// estimé).
    pub fn bounds(&self) -> Rect {
        let rect = Rect::around(&self.points);
        match self.kind.shape() {
            Shape::Point => {
                let text = self.label.chars().count() as f64 * self.size * 0.3;
                let half = (self.size / 2.0).max(text);
                rect.grown(half).grown(if self.label.is_empty() {
                    0.0
                } else {
                    self.size * 0.6
                })
            }
            Shape::Line | Shape::Area => rect.grown(self.size / 2.0),
        }
    }

    /// Le point (`x`, `y`) touche-t-il l'élément, à `tolerance` près ?
    pub fn hit(&self, x: f64, y: f64, tolerance: f64) -> bool {
        match self.kind.shape() {
            Shape::Point => {
                let p = self.points[0];
                let reach = self.size / 2.0 + tolerance;
                (p.0 - x).hypot(p.1 - y) <= reach
            }
            Shape::Line => {
                distance_to_path(&self.points, x, y, false) <= self.size / 2.0 + tolerance
            }
            Shape::Area => {
                contains(&self.points, x, y)
                    || distance_to_path(&self.points, x, y, true) <= self.size / 2.0 + tolerance
            }
        }
    }
}

/// Le point est-il dans le polygone (règle pair-impair) ?
pub fn contains(polygon: &[MapPoint], x: f64, y: f64) -> bool {
    let mut inside = false;
    let n = polygon.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = (polygon[i].0, polygon[i].1);
        let (xj, yj) = (polygon[j].0, polygon[j].1);
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Distance du point au tracé (fermé si `closed`).
pub fn distance_to_path(points: &[MapPoint], x: f64, y: f64, closed: bool) -> f64 {
    let mut best = f64::INFINITY;
    let n = points.len();
    if n == 1 {
        return (points[0].0 - x).hypot(points[0].1 - y);
    }
    let segments = if closed { n } else { n.saturating_sub(1) };
    for i in 0..segments {
        let a = points[i];
        let b = points[(i + 1) % n];
        best = best.min(distance_to_segment(a, b, x, y));
    }
    best
}

fn distance_to_segment(a: MapPoint, b: MapPoint, x: f64, y: f64) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx * dx + dy * dy;
    let t = if length == 0.0 {
        0.0
    } else {
        (((x - a.0) * dx + (y - a.1) * dy) / length).clamp(0.0, 1.0)
    };
    (a.0 + t * dx - x).hypot(a.1 + t * dy - y)
}

/// Points déplacés de (`dx`, `dy`), gardés dans la carte.
pub fn moved(points: &[MapPoint], dx: f64, dy: f64, width: u32, height: u32) -> Vec<MapPoint> {
    let rect = Rect::around(points);
    // Le déplacement est réduit pour que tout l'élément reste sur la carte.
    let dx = dx.clamp(-rect.x, f64::from(width) - rect.right());
    let dy = dy.clamp(-rect.y, f64::from(height) - rect.bottom());
    points
        .iter()
        .map(|p| MapPoint(p.0 + dx, p.1 + dy))
        .collect()
}

/// Points tournés de `degrees` autour de `center`, gardés dans la carte.
pub fn rotated(
    points: &[MapPoint],
    center: MapPoint,
    degrees: f64,
    width: u32,
    height: u32,
) -> Vec<MapPoint> {
    let (sin, cos) = degrees.to_radians().sin_cos();
    clamp_points(
        points.iter().map(|p| {
            let (x, y) = (p.0 - center.0, p.1 - center.1);
            MapPoint(center.0 + x * cos - y * sin, center.1 + x * sin + y * cos)
        }),
        width,
        height,
    )
}

/// Points étirés de (`sx`, `sy`) depuis `origin`, gardés dans la carte.
pub fn scaled(
    points: &[MapPoint],
    origin: MapPoint,
    sx: f64,
    sy: f64,
    width: u32,
    height: u32,
) -> Vec<MapPoint> {
    clamp_points(
        points.iter().map(|p| {
            MapPoint(
                origin.0 + (p.0 - origin.0) * sx,
                origin.1 + (p.1 - origin.1) * sy,
            )
        }),
        width,
        height,
    )
}

fn clamp_points(points: impl Iterator<Item = MapPoint>, width: u32, height: u32) -> Vec<MapPoint> {
    points
        .map(|p| {
            MapPoint(
                p.0.clamp(0.0, f64::from(width)),
                p.1.clamp(0.0, f64::from(height)),
            )
        })
        .collect()
}

/// Ce qu'un élément peut désigner, pour vérifier ses liens.
pub struct ElementContext<'a> {
    /// La carte où il est posé.
    pub map: MapId,
    pub layers: &'a [MapLayer],
    pub locations: &'a HashSet<LocationId>,
    pub maps: &'a HashSet<MapId>,
    pub characters: &'a HashSet<CharacterId>,
}

/// Les liens d'une saisie sont valables : calque de la carte, modifiable et
/// qui n'est pas le brouillard ; lieu, carte (une autre) et personnage de la
/// campagne. Erreurs sur `layer`, `location`, `target` et `character`.
pub fn check_element_refs(
    draft: &ElementDraft,
    context: &ElementContext<'_>,
) -> Result<(), ValidationErrors> {
    let mut errors = Collector::default();
    match context.layers.iter().find(|l| l.id == draft.layer) {
        None => errors.push("layer", "Ce calque n'existe plus : rechargez la carte."),
        Some(layer) if layer.kind == LayerKind::Fog => {
            errors.push("layer", "Le calque du brouillard ne porte pas d'éléments.");
        }
        Some(layer) if layer.locked => errors.push(
            "layer",
            "Ce calque est verrouillé : déverrouillez-le pour le modifier.",
        ),
        Some(_) => {}
    }
    if let Some(location) = draft.location
        && !context.locations.contains(&location)
    {
        errors.push(
            "location",
            "Ce lieu n'existe plus : choisissez-en un autre.",
        );
    }
    if let Some(target) = draft.target {
        if target == context.map {
            errors.push("target", "Une carte ne mène pas à elle-même.");
        } else if !context.maps.contains(&target) {
            errors.push(
                "target",
                "Cette carte n'existe plus : choisissez-en une autre.",
            );
        }
    }
    if let Some(character) = draft.character
        && !context.characters.contains(&character)
    {
        errors.push(
            "character",
            "Ce personnage n'existe plus : choisissez-en un autre.",
        );
    }
    errors.finish()
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    #[test]
    fn element_links_must_stay_inside_the_campaign() {
        let id = |n: u128| Uuid::from_u128(n);
        let map = MapId::from_uuid(id(1));
        let other_map = MapId::from_uuid(id(2));
        let layer = |n, kind, locked| MapLayer {
            id: MapLayerId::from_uuid(id(n)),
            kind,
            name: "Calque".into(),
            visible: true,
            locked,
            shown_to_players: true,
        };
        let layers = [
            layer(10, LayerKind::Places, false),
            layer(11, LayerKind::Fog, false),
            layer(12, LayerKind::Geography, true),
        ];
        let port = LocationId::from_uuid(id(20));
        let elara = CharacterId::from_uuid(id(30));
        let locations = HashSet::from([port]);
        let maps = HashSet::from([map, other_map]);
        let characters = HashSet::from([elara]);
        let context = ElementContext {
            map,
            layers: &layers,
            locations: &locations,
            maps: &maps,
            characters: &characters,
        };
        let mut draft =
            ElementDraft::new(layers[0].id, ElementKind::City, vec![MapPoint(1.0, 1.0)]);
        draft.location = Some(port);
        draft.target = Some(other_map);
        assert!(check_element_refs(&draft, &context).is_ok());

        let fields = |draft: &ElementDraft| -> Vec<String> {
            check_element_refs(draft, &context)
                .unwrap_err()
                .fields
                .into_iter()
                .map(|e| e.field)
                .collect()
        };
        let mut wrong = draft.clone();
        wrong.layer = layers[1].id;
        assert_eq!(fields(&wrong), ["layer"]);
        wrong.layer = layers[2].id;
        assert_eq!(fields(&wrong), ["layer"]);
        wrong.layer = MapLayerId::from_uuid(id(99));
        wrong.target = Some(map);
        wrong.location = Some(LocationId::from_uuid(id(98)));
        wrong.character = Some(CharacterId::from_uuid(id(97)));
        assert_eq!(fields(&wrong), ["layer", "location", "target", "character"]);
        wrong = draft.clone();
        wrong.target = Some(MapId::from_uuid(id(96)));
        assert_eq!(fields(&wrong), ["target"]);
    }

    fn layer() -> MapLayerId {
        MapLayerId::from_uuid(Uuid::from_u128(1))
    }

    #[test]
    fn tiles_cover_the_whole_image_at_every_level() {
        assert_eq!(tile_levels(512, 300), 1);
        assert_eq!(tile_levels(513, 100), 2);
        assert_eq!(tile_levels(8000, 8000), 5);
        assert_eq!(tile_grid(8000, 8000, 0), (16, 16));
        assert_eq!(tile_grid(8000, 8000, 4), (1, 1));
        assert_eq!(level_size(8000, 6000, 4), (500, 375));
        assert_eq!(tile_pixels(8000, 6000, 0, 15, 11), Some((320, 368)));
        assert_eq!(tile_pixels(8000, 6000, 0, 16, 0), None);
        assert_eq!(tile_pixels(8000, 6000, 5, 0, 0), None);
        let last = tile_bounds(8000, 6000, 1, 7, 5);
        assert_eq!(last.right(), 8000.0);
        assert_eq!(last.bottom(), 6000.0);
        assert_eq!(last.x, 7168.0);
    }

    #[test]
    fn a_map_is_cleaned_and_checked() {
        let mut draft = MapDraft::new("  Royaume  d'Ost ", 4000, 3000);
        draft.background_color = "C8943A".into();
        draft.scale.unit = " lieues ".into();
        let draft = draft.normalized().unwrap();
        assert_eq!(draft.name, "Royaume d'Ost");
        assert_eq!(draft.background_color, "#c8943a");
        assert_eq!(draft.scale.unit, "lieues");

        let mut wrong = MapDraft::new(" ", 10, MAP_SIDE_MAX + 1);
        wrong.grid.size = 2;
        wrong.grid.color = "rouge".into();
        let errors = wrong.normalized().unwrap_err();
        let fields: Vec<&str> = errors.fields.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(
            fields,
            ["name", "width", "height", "grid.size", "grid.color"]
        );
    }

    #[test]
    fn layers_keep_exactly_one_fog() {
        let layers = default_layers();
        assert_eq!(layers.len(), 10);
        assert!(!layers[6].shown_to_players, "PNJ cachés par défaut");
        LayersDraft {
            layers: layers.clone(),
        }
        .normalized()
        .unwrap();
        let without_fog: Vec<LayerDraft> = layers
            .iter()
            .filter(|l| l.kind != LayerKind::Fog)
            .cloned()
            .collect();
        assert!(
            LayersDraft {
                layers: without_fog
            }
            .normalized()
            .is_err()
        );
    }

    #[test]
    fn elements_have_the_points_their_shape_needs() {
        let ok = ElementDraft::new(layer(), ElementKind::City, vec![MapPoint(10.04, 20.0)])
            .normalized(100, 100)
            .unwrap();
        assert_eq!(ok.points, [MapPoint(10.0, 20.0)]);
        assert_eq!(ok.color, ElementKind::City.default_color());
        assert_eq!(ok.size, Some(36.0));

        let line = ElementDraft::new(layer(), ElementKind::Road, vec![MapPoint(1.0, 1.0)]);
        assert!(line.normalized(100, 100).is_err());
        let outside = ElementDraft::new(
            layer(),
            ElementKind::Zone,
            vec![
                MapPoint(0.0, 0.0),
                MapPoint(50.0, 0.0),
                MapPoint(50.0, 150.0),
            ],
        );
        let errors = outside.normalized(100, 100).unwrap_err();
        assert_eq!(errors.fields[0].field, "points");
        let mut nan =
            ElementDraft::new(layer(), ElementKind::Marker, vec![MapPoint(f64::NAN, 1.0)]);
        nan.rotation = -90.0;
        assert!(nan.clone().normalized(100, 100).is_err());
        nan.points = vec![MapPoint(5.0, 5.0)];
        assert_eq!(nan.normalized(100, 100).unwrap().rotation, 270.0);
    }

    #[test]
    fn elements_are_hit_where_they_are_drawn() {
        let zone = MapElement::from_draft(
            MapElementId::from_uuid(Uuid::from_u128(2)),
            ElementDraft::new(
                layer(),
                ElementKind::Zone,
                vec![
                    MapPoint(0.0, 0.0),
                    MapPoint(100.0, 0.0),
                    MapPoint(0.0, 100.0),
                ],
            ),
        );
        assert!(zone.hit(10.0, 10.0, 0.0));
        assert!(!zone.hit(90.0, 90.0, 0.0));
        let road = MapElement::from_draft(
            MapElementId::from_uuid(Uuid::from_u128(3)),
            ElementDraft::new(
                layer(),
                ElementKind::Road,
                vec![MapPoint(0.0, 50.0), MapPoint(100.0, 50.0)],
            ),
        );
        assert!(road.hit(50.0, 53.0, 1.0));
        assert!(!road.hit(50.0, 60.0, 1.0));
        assert!(road.bounds().contains(100.0, 52.0));
    }

    #[test]
    fn transformations_keep_elements_on_the_map() {
        let points = [MapPoint(10.0, 10.0), MapPoint(30.0, 10.0)];
        assert_eq!(
            moved(&points, -50.0, 5.0, 100, 100),
            [MapPoint(0.0, 15.0), MapPoint(20.0, 15.0)]
        );
        let turned = rotated(&points, MapPoint(20.0, 10.0), 90.0, 100, 100);
        assert!((turned[0].0 - 20.0).abs() < 1e-9 && (turned[0].1).abs() < 1e-9);
        let grown = scaled(&points, MapPoint(10.0, 10.0), 10.0, 1.0, 100, 100);
        assert_eq!(grown[1], MapPoint(100.0, 10.0));
    }
}
