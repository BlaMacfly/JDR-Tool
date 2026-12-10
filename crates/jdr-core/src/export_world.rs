//! Univers et cartes dans l'export d'une campagne (bloc `world`).
//!
//! Comme dans le reste du format, un élément en désigne un autre par sa place
//! dans sa liste, à partir de 0 : un lieu désigne son parent et son type, une
//! carte son lieu, un élément de carte son calque, son lieu, la carte qu'il
//! ouvre et le personnage qu'il représente.
//!
//! Ce qui n'est **pas** exporté : le brouillard propre à chaque joueur (les
//! joueurs ne quittent pas leur serveur ; seul celui du groupe voyage) et un
//! fond de carte dont l'envoi n'était pas terminé.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::export::{ImportError, check_image, describe, invalid};
use crate::fog::{FogGrid, FogMask};
use crate::id::{CharacterId, LocationId, MapId, MapLayerId};
use crate::maps::{
    ELEMENTS_MAX, ElementDraft, ElementKind, LayerDraft, LayerKind, LayersDraft, MAPS_MAX,
    MapDraft, MapGrid, MapPoint, MapScale, tile_count, tile_pixels,
};
use crate::world::{
    LOCATION_DEPTH_MAX, LOCATION_NEIGHBORS_MAX, LOCATIONS_MAX, LocationDetails, LocationDraft,
    LocationFields, LocationTypeDraft, LocationTypesDraft, Neighbor,
};

/// Univers d'une campagne : types de lieux, arbre des lieux, cartes.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ExportedWorld {
    #[serde(default)]
    pub location_types: Vec<ExportedLocationType>,
    /// Lieux dans l'ordre de l'arbre : un parent précède ses enfants, les
    /// frères gardent leur ordre.
    #[serde(default)]
    pub locations: Vec<ExportedLocation>,
    #[serde(default)]
    pub maps: Vec<ExportedMap>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedLocationType {
    pub name: String,
    #[serde(default)]
    pub icon: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedLocation {
    /// Place du lieu qui le contient, plus haut dans la liste.
    #[serde(default)]
    pub parent: Option<usize>,
    /// Place de son type dans `location_types`.
    #[serde(default)]
    pub kind: Option<usize>,
    pub name: String,
    /// Empreinte de son image, parmi les images de l'export.
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub details: LocationDetails,
    #[serde(default)]
    pub revealed: bool,
    #[serde(default = "LocationFields::presentation")]
    pub player_fields: LocationFields,
    /// Voisins ; la relation est symétrique, un voisin peut figurer des deux
    /// côtés.
    #[serde(default)]
    pub neighbors: Vec<ExportedNeighbor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedNeighbor {
    pub location: usize,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportedMap {
    pub name: String,
    /// Place du lieu dont c'est la carte.
    #[serde(default)]
    pub location: Option<usize>,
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
    /// Cellules révélées à tout le groupe ; absent : rien de révélé.
    #[serde(default)]
    pub fog_group: Option<FogMask>,
    /// Tuiles du fond : toutes, ou aucune (carte vierge).
    #[serde(default)]
    pub tiles: Vec<ExportedTile>,
    /// Calques, du dessous au-dessus.
    pub layers: Vec<ExportedLayer>,
    /// Éléments, dans l'ordre d'affichage.
    #[serde(default)]
    pub elements: Vec<ExportedElement>,
}

fn yes() -> bool {
    true
}

fn opaque() -> u8 {
    100
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedTile {
    pub level: u8,
    pub x: u32,
    pub y: u32,
    /// Empreinte de l'image, parmi les images de l'export.
    pub image: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedLayer {
    pub kind: LayerKind,
    pub name: String,
    #[serde(default = "yes")]
    pub visible: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default = "yes")]
    pub shown_to_players: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportedElement {
    /// Place de son calque dans `layers`.
    pub layer: usize,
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
    /// Place du lieu qu'il représente.
    #[serde(default)]
    pub location: Option<usize>,
    /// Place de la carte qu'il ouvre.
    #[serde(default)]
    pub target: Option<usize>,
    /// Place du personnage (pion) dans les personnages de l'export.
    #[serde(default)]
    pub character: Option<usize>,
    #[serde(default)]
    pub secret: bool,
}

impl ExportedWorld {
    /// Empreintes des images utilisées : images des lieux, tuiles des fonds.
    pub fn used_images(&self) -> impl Iterator<Item = &str> {
        let locations = self.locations.iter().filter_map(|l| l.image.as_deref());
        let tiles = self
            .maps
            .iter()
            .flat_map(|m| m.tiles.iter().map(|t| t.image.as_str()));
        locations.chain(tiles)
    }
}

/// Identifiant provisoire tiré d'une place, le temps d'une vérification.
fn provisional(place: usize) -> Uuid {
    Uuid::from_u128(place as u128 + 1)
}

fn short(name: &str) -> String {
    let name = name.trim();
    if name.chars().count() > 40 {
        format!("{}…", name.chars().take(40).collect::<String>())
    } else {
        name.to_owned()
    }
}

/// Vérifie le bloc `world` et en normalise les textes, avec les règles de la
/// saisie. `keys` : empreintes des images du fichier ; `characters` : nombre
/// de personnages de l'export.
pub(crate) fn validate_world(
    world: ExportedWorld,
    keys: &HashSet<&str>,
    characters: usize,
) -> Result<ExportedWorld, ImportError> {
    // Types de lieux.
    let types = LocationTypesDraft {
        types: world
            .location_types
            .into_iter()
            .map(|t| LocationTypeDraft {
                id: None,
                name: t.name,
                icon: t.icon,
            })
            .collect(),
    }
    .normalized()
    .map_err(|errors| ImportError::Invalid(format!("Types de lieux — {}", describe(&errors))))?;
    let location_types: Vec<ExportedLocationType> = types
        .types
        .into_iter()
        .map(|t| ExportedLocationType {
            name: t.name,
            icon: t.icon,
        })
        .collect();

    // Lieux.
    let count = world.locations.len();
    if count > LOCATIONS_MAX {
        return invalid(format!("Trop de lieux ({LOCATIONS_MAX} au plus)."));
    }
    let mut depth = vec![0usize; count];
    let mut pairs: HashMap<(usize, usize), String> = HashMap::new();
    let mut locations = Vec::with_capacity(count);
    for (index, location) in world.locations.into_iter().enumerate() {
        let label = format!("Lieu {} (« {} »)", index + 1, short(&location.name));
        depth[index] = match location.parent {
            None => 1,
            Some(parent) if parent < index => depth[parent] + 1,
            Some(_) => {
                return invalid(format!(
                    "{label} : le lieu qui le contient doit le précéder dans la liste."
                ));
            }
        };
        if depth[index] > LOCATION_DEPTH_MAX {
            return invalid(format!(
                "{label} : l'univers compte {LOCATION_DEPTH_MAX} niveaux au plus."
            ));
        }
        if location
            .kind
            .is_some_and(|kind| kind >= location_types.len())
        {
            return invalid(format!("{label} : type de lieu introuvable."));
        }
        check_image(keys, location.image.as_ref(), &label)?;
        if let Some(neighbor) = location.neighbors.iter().find(|n| n.location >= count) {
            return invalid(format!(
                "{label} : voisin introuvable (n° {}).",
                neighbor.location + 1
            ));
        }
        let draft = LocationDraft {
            parent: None,
            kind: None,
            name: location.name,
            details: location.details,
            revealed: location.revealed,
            player_fields: location.player_fields,
            neighbors: location
                .neighbors
                .iter()
                .map(|n| Neighbor {
                    location: LocationId::from_uuid(provisional(n.location)),
                    note: n.note.clone(),
                })
                .collect(),
        }
        .normalized(Some(LocationId::from_uuid(provisional(index))))
        .map_err(|errors| ImportError::Invalid(format!("{label} — {}", describe(&errors))))?;
        let neighbors: Vec<ExportedNeighbor> = location
            .neighbors
            .iter()
            .zip(&draft.neighbors)
            .map(|(n, normalized)| ExportedNeighbor {
                location: n.location,
                note: normalized.note.clone(),
            })
            .collect();
        for neighbor in &neighbors {
            let key = (index.min(neighbor.location), index.max(neighbor.location));
            pairs.entry(key).or_insert_with(|| neighbor.note.clone());
        }
        locations.push(ExportedLocation {
            parent: location.parent,
            kind: location.kind,
            name: draft.name,
            image: location.image,
            details: draft.details,
            revealed: draft.revealed,
            player_fields: draft.player_fields,
            neighbors,
        });
    }
    // La relation est symétrique : chaque lieu compte aussi les voisins qui
    // le désignent.
    let mut degree = vec![0usize; count];
    for (a, b) in pairs.keys() {
        degree[*a] += 1;
        degree[*b] += 1;
    }
    if let Some(index) = degree.iter().position(|d| *d > LOCATION_NEIGHBORS_MAX) {
        return invalid(format!(
            "Lieu {} (« {} ») : {LOCATION_NEIGHBORS_MAX} lieux voisins au plus.",
            index + 1,
            short(&locations[index].name)
        ));
    }

    // Cartes.
    let map_count = world.maps.len();
    if map_count > MAPS_MAX {
        return invalid(format!("Trop de cartes ({MAPS_MAX} au plus)."));
    }
    let mut maps = Vec::with_capacity(map_count);
    for (index, map) in world.maps.into_iter().enumerate() {
        maps.push(validate_map(
            index, map, keys, count, map_count, characters,
        )?);
    }

    Ok(ExportedWorld {
        location_types,
        locations,
        maps,
    })
}

fn validate_map(
    index: usize,
    map: ExportedMap,
    keys: &HashSet<&str>,
    locations: usize,
    maps: usize,
    characters: usize,
) -> Result<ExportedMap, ImportError> {
    let label = format!("Carte {} (« {} »)", index + 1, short(&map.name));
    if map.location.is_some_and(|place| place >= locations) {
        return invalid(format!("{label} : lieu introuvable."));
    }
    let draft = MapDraft {
        location: None,
        name: map.name,
        width: map.width,
        height: map.height,
        background_color: map.background_color,
        grid: map.grid,
        scale: map.scale,
        shown_to_players: map.shown_to_players,
        fog: map.fog,
    }
    .normalized()
    .map_err(|errors| ImportError::Invalid(format!("{label} — {}", describe(&errors))))?;
    let (width, height) = (draft.width, draft.height);

    // Brouillard du groupe : une cellule par case de la grille de la carte.
    let grid = FogGrid::of(width, height);
    if let Some(mask) = &map.fog_group
        && mask.len() != grid.len()
    {
        return invalid(format!(
            "{label} : le brouillard ne correspond pas aux dimensions de la carte."
        ));
    }

    // Fond : toutes les tuiles de tous les niveaux, chacune une fois.
    if !map.tiles.is_empty() {
        let mut seen = HashSet::new();
        for tile in &map.tiles {
            let place = (tile.level, tile.x, tile.y);
            if tile_pixels(width, height, tile.level, tile.x, tile.y).is_none() {
                return invalid(format!(
                    "{label} : tuile hors du fond (niveau {}, {} × {}).",
                    tile.level, tile.x, tile.y
                ));
            }
            if !seen.insert(place) {
                return invalid(format!(
                    "{label} : tuile en double (niveau {}, {} × {}).",
                    tile.level, tile.x, tile.y
                ));
            }
            check_image(keys, Some(&tile.image), &label)?;
        }
        if seen.len() != tile_count(width, height) {
            return invalid(format!(
                "{label} : le fond est incomplet ({} tuiles sur {}).",
                seen.len(),
                tile_count(width, height)
            ));
        }
    }

    // Calques.
    let layers = LayersDraft {
        layers: map
            .layers
            .into_iter()
            .map(|l| LayerDraft {
                id: None,
                kind: l.kind,
                name: l.name,
                visible: l.visible,
                locked: l.locked,
                shown_to_players: l.shown_to_players,
            })
            .collect(),
    }
    .normalized()
    .map_err(|errors| ImportError::Invalid(format!("{label} — calques — {}", describe(&errors))))?;
    let layers: Vec<ExportedLayer> = layers
        .layers
        .into_iter()
        .map(|l| ExportedLayer {
            kind: l.kind,
            name: l.name,
            visible: l.visible,
            locked: l.locked,
            shown_to_players: l.shown_to_players,
        })
        .collect();

    // Éléments.
    if map.elements.len() > ELEMENTS_MAX {
        return invalid(format!(
            "{label} : {ELEMENTS_MAX} éléments au plus par carte."
        ));
    }
    let mut elements = Vec::with_capacity(map.elements.len());
    for (place, element) in map.elements.into_iter().enumerate() {
        let what = format!("{label}, élément {}", place + 1);
        match layers.get(element.layer) {
            None => return invalid(format!("{what} : calque introuvable.")),
            Some(layer) if layer.kind == LayerKind::Fog => {
                return invalid(format!(
                    "{what} : le calque du brouillard ne porte pas d'éléments."
                ));
            }
            Some(_) => {}
        }
        if element.location.is_some_and(|l| l >= locations) {
            return invalid(format!("{what} : lieu introuvable."));
        }
        if let Some(target) = element.target {
            if target == index {
                return invalid(format!("{what} : une carte ne mène pas à elle-même."));
            }
            if target >= maps {
                return invalid(format!("{what} : carte introuvable."));
            }
        }
        if element.character.is_some_and(|c| c >= characters) {
            return invalid(format!("{what} : personnage introuvable."));
        }
        let draft = ElementDraft {
            layer: MapLayerId::from_uuid(provisional(element.layer)),
            kind: element.kind,
            points: element.points,
            label: element.label,
            description: element.description,
            color: element.color,
            size: element.size,
            rotation: element.rotation,
            opacity: element.opacity,
            location: None,
            target: element.target.map(|t| MapId::from_uuid(provisional(t))),
            character: element
                .character
                .map(|c| CharacterId::from_uuid(provisional(c))),
            secret: element.secret,
        }
        .normalized(width, height)
        .map_err(|errors| ImportError::Invalid(format!("{what} — {}", describe(&errors))))?;
        elements.push(ExportedElement {
            layer: element.layer,
            kind: draft.kind,
            points: draft.points,
            label: draft.label,
            description: draft.description,
            color: draft.color,
            size: draft.size,
            rotation: draft.rotation,
            opacity: draft.opacity,
            location: element.location,
            target: element.target,
            character: element.character,
            secret: draft.secret,
        });
    }

    Ok(ExportedMap {
        name: draft.name,
        location: map.location,
        width,
        height,
        background_color: draft.background_color,
        grid: draft.grid,
        scale: draft.scale,
        shown_to_players: draft.shown_to_players,
        fog: draft.fog,
        fog_group: map.fog_group,
        tiles: map.tiles,
        layers,
        elements,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maps::default_layers;

    fn layers() -> Vec<ExportedLayer> {
        default_layers()
            .into_iter()
            .map(|l| ExportedLayer {
                kind: l.kind,
                name: l.name,
                visible: l.visible,
                locked: l.locked,
                shown_to_players: l.shown_to_players,
            })
            .collect()
    }

    fn map(name: &str) -> ExportedMap {
        ExportedMap {
            name: name.into(),
            location: None,
            width: 1000,
            height: 800,
            background_color: String::new(),
            grid: MapGrid::default(),
            scale: MapScale::default(),
            shown_to_players: false,
            fog: true,
            fog_group: None,
            tiles: Vec::new(),
            layers: layers(),
            elements: Vec::new(),
        }
    }

    fn location(name: &str, parent: Option<usize>) -> ExportedLocation {
        ExportedLocation {
            parent,
            kind: Some(0),
            name: name.into(),
            image: None,
            details: LocationDetails::default(),
            revealed: false,
            player_fields: LocationFields::presentation(),
            neighbors: Vec::new(),
        }
    }

    fn world() -> ExportedWorld {
        let mut port = location("  Port-Sombre ", Some(0));
        port.neighbors.push(ExportedNeighbor {
            location: 2,
            note: " à  deux jours ".into(),
        });
        let mut kingdom = map("Royaume");
        kingdom.location = Some(0);
        let mut city = ElementDraft::new(
            MapLayerId::from_uuid(Uuid::nil()),
            ElementKind::City,
            vec![MapPoint(100.0, 100.0)],
        );
        city.label = "Port-Sombre".into();
        kingdom.elements.push(ExportedElement {
            layer: 5,
            kind: city.kind,
            points: city.points,
            label: city.label,
            description: String::new(),
            color: String::new(),
            size: None,
            rotation: 0.0,
            opacity: 100,
            location: Some(1),
            target: Some(1),
            character: None,
            secret: false,
        });
        kingdom.elements.push(ExportedElement {
            layer: 7,
            kind: ElementKind::Character,
            points: vec![MapPoint(300.0, 200.0)],
            label: String::new(),
            description: String::new(),
            color: String::new(),
            size: None,
            rotation: 0.0,
            opacity: 100,
            location: None,
            target: None,
            character: Some(0),
            secret: false,
        });
        ExportedWorld {
            location_types: vec![ExportedLocationType {
                name: "Royaume".into(),
                icon: "♛".into(),
            }],
            locations: vec![
                location("Ithar", None),
                port,
                location("Brume-Haute", Some(0)),
            ],
            maps: vec![kingdom, map("Port-Sombre")],
        }
    }

    fn check(world: ExportedWorld) -> Result<ExportedWorld, String> {
        validate_world(world, &HashSet::new(), 1).map_err(|e| e.to_string())
    }

    #[test]
    fn a_valid_world_is_normalized() {
        let world = check(world()).unwrap();
        assert_eq!(world.locations[1].name, "Port-Sombre");
        assert_eq!(world.locations[1].neighbors[0].note, "à deux jours");
        assert_eq!(
            world.maps[0].background_color,
            crate::maps::DEFAULT_BACKGROUND
        );
        assert_eq!(world.maps[0].elements[0].target, Some(1));
    }

    #[test]
    fn references_must_exist() {
        let mut bad = world();
        bad.locations[2].parent = Some(2);
        assert!(check(bad).unwrap_err().contains("précéder"));

        let mut bad = world();
        bad.locations[0].kind = Some(3);
        assert!(check(bad).unwrap_err().contains("type de lieu"));

        let mut bad = world();
        bad.locations[1].neighbors[0].location = 9;
        assert!(check(bad).unwrap_err().contains("voisin"));

        let mut bad = world();
        bad.maps[0].elements[0].target = Some(0);
        assert!(check(bad).unwrap_err().contains("elle-même"));

        let mut bad = world();
        bad.maps[0].elements[1].character = Some(1);
        assert!(check(bad).unwrap_err().contains("personnage"));

        let mut bad = world();
        let fog = bad.maps[0]
            .layers
            .iter()
            .position(|l| l.kind == LayerKind::Fog)
            .unwrap();
        bad.maps[0].elements[0].layer = fog;
        assert!(check(bad).unwrap_err().contains("brouillard"));

        let mut bad = world();
        bad.maps[0].location = Some(7);
        assert!(check(bad).unwrap_err().contains("lieu introuvable"));
    }

    #[test]
    fn a_background_is_complete_or_absent() {
        let key = "a".repeat(64);
        let mut partial = world();
        partial.maps[0].tiles.push(ExportedTile {
            level: 0,
            x: 0,
            y: 0,
            image: key.clone(),
        });
        // Image absente du fichier.
        assert!(
            check(partial.clone())
                .unwrap_err()
                .contains("image introuvable")
        );
        // Une tuile sur plusieurs.
        let keys: HashSet<&str> = [key.as_str()].into_iter().collect();
        let error = validate_world(partial.clone(), &keys, 1)
            .unwrap_err()
            .to_string();
        assert!(error.contains("incomplet"), "{error}");
        // Toutes les tuiles : 1000 × 800 donne 2 × 2 puis 1 × 1.
        let mut complete = partial;
        complete.maps[0].tiles = [(0, 0, 0), (0, 1, 0), (0, 0, 1), (0, 1, 1), (1, 0, 0)]
            .into_iter()
            .map(|(level, x, y)| ExportedTile {
                level,
                x,
                y,
                image: key.clone(),
            })
            .collect();
        assert!(validate_world(complete.clone(), &keys, 1).is_ok());
        complete.maps[0].tiles[4].level = 2;
        assert!(
            validate_world(complete, &keys, 1)
                .unwrap_err()
                .to_string()
                .contains("hors du fond")
        );
    }

    #[test]
    fn the_fog_matches_the_map() {
        let mut bad = world();
        bad.maps[0].fog_group = Some(FogMask::empty(3));
        assert!(check(bad).unwrap_err().contains("brouillard"));

        let mut good = world();
        let grid = FogGrid::of(1000, 800);
        good.maps[0].fog_group = Some(FogMask::full(grid.len()));
        assert!(check(good).is_ok());
    }

    #[test]
    fn a_tree_too_deep_is_refused() {
        let mut deep = world();
        deep.locations = (0..=LOCATION_DEPTH_MAX)
            .map(|i| location(&format!("L{i}"), i.checked_sub(1)))
            .collect();
        deep.maps.clear();
        assert!(check(deep).unwrap_err().contains("niveaux"));
    }
}
