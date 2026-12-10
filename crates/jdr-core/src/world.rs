//! L'univers d'une campagne : un arbre de lieux aux types libres.
//!
//! Le MJ définit ses types de lieux (« Univers », « Planète », « Cité
//! volante »…) et range ses lieux les uns dans les autres, sans hiérarchie
//! imposée : une pièce peut être posée directement dans un royaume. Chaque
//! lieu a une fiche ; le MJ décide si les joueurs connaissent le lieu, et
//! quelles rubriques de sa fiche ils en lisent.

use std::collections::{HashMap, HashSet};
use std::fmt;

use serde::de::{SeqAccess, Visitor};
use serde::ser::SerializeSeq;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::validation::{Collector, collapse_spaces};
use crate::{AssetId, LocationId, LocationTypeId, ValidationErrors};

/// Types de lieux au plus dans une campagne.
pub const LOCATION_TYPES_MAX: usize = 50;
pub const LOCATION_TYPE_NAME_MAX_CHARS: usize = 40;
/// Icône d'un type : un symbole ou un emoji.
pub const LOCATION_ICON_MAX_CHARS: usize = 4;
/// Lieux au plus dans une campagne.
pub const LOCATIONS_MAX: usize = 5000;
/// Profondeur maximale de l'arbre (un lieu à la racine est au niveau 1).
pub const LOCATION_DEPTH_MAX: usize = 30;
pub const LOCATION_NAME_MAX_CHARS: usize = 120;
/// Description et histoire.
pub const LOCATION_TEXT_MAX_CHARS: usize = 10_000;
/// Autres rubriques de la fiche.
pub const LOCATION_SHORT_TEXT_MAX_CHARS: usize = 2_000;
/// Lieux voisins au plus pour un lieu.
pub const LOCATION_NEIGHBORS_MAX: usize = 50;
pub const NEIGHBOR_NOTE_MAX_CHARS: usize = 200;

/// Type de lieu défini par le MJ.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocationType {
    pub id: LocationTypeId,
    pub name: String,
    #[serde(default)]
    pub icon: String,
}

/// Type de lieu saisi ; `id` absent pour un nouveau type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocationTypeDraft {
    #[serde(default)]
    pub id: Option<LocationTypeId>,
    pub name: String,
    #[serde(default)]
    pub icon: String,
}

/// La liste complète des types de lieux, dans l'ordre voulu.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LocationTypesDraft {
    #[serde(default)]
    pub types: Vec<LocationTypeDraft>,
}

impl LocationTypesDraft {
    /// Nettoie et valide : noms obligatoires et distincts (sans tenir compte
    /// des majuscules), icônes courtes. Erreurs sur `types` et
    /// `types.{n}.name`, `types.{n}.icon`.
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        if self.types.len() > LOCATION_TYPES_MAX {
            errors.push(
                "types",
                format!("{LOCATION_TYPES_MAX} types de lieux au plus."),
            );
        }
        let mut names = HashSet::new();
        let mut ids = HashSet::new();
        let mut types = Vec::with_capacity(self.types.len());
        for (index, draft) in self.types.into_iter().enumerate() {
            let field = |part: &str| format!("types.{index}.{part}");
            let name = collapse_spaces(&draft.name);
            if name.is_empty() {
                errors.push(&field("name"), "Donnez un nom à ce type de lieu.");
            } else if !names.insert(name.to_lowercase()) {
                errors.push(&field("name"), "Deux types de lieux portent ce nom.");
            }
            errors.max_chars(&field("name"), &name, LOCATION_TYPE_NAME_MAX_CHARS);
            errors.no_control(&field("name"), &name);
            let icon = draft.icon.trim().to_owned();
            errors.max_chars(&field("icon"), &icon, LOCATION_ICON_MAX_CHARS);
            errors.no_control(&field("icon"), &icon);
            if let Some(id) = draft.id
                && !ids.insert(id)
            {
                errors.push(&field("name"), "Ce type figure deux fois dans la liste.");
            }
            types.push(LocationTypeDraft {
                id: draft.id,
                name,
                icon,
            });
        }
        errors.finish()?;
        Ok(Self { types })
    }
}

/// Les types proposés à la création d'une campagne : la hiérarchie donnée en
/// exemple par le cahier des charges.
pub fn default_location_types() -> Vec<LocationTypeDraft> {
    [
        ("Univers", "🌌"),
        ("Dimension", "✴"),
        ("Planète", "🪐"),
        ("Continent", "🗺"),
        ("Pays", "⚑"),
        ("Royaume", "♛"),
        ("Région", "⛰"),
        ("Ville", "🏰"),
        ("Quartier", "▦"),
        ("Bâtiment", "🏠"),
        ("Pièce", "🚪"),
    ]
    .into_iter()
    .map(|(name, icon)| LocationTypeDraft {
        id: None,
        name: name.to_owned(),
        icon: icon.to_owned(),
    })
    .collect()
}

coded_enum! {
    /// Niveau de danger d'un lieu.
    DangerLevel {
        Safe => "safe", "Sûr", "Sûrs";
        Low => "low", "Faible", "Faibles";
        Moderate => "moderate", "Modéré", "Modérés";
        High => "high", "Élevé", "Élevés";
        Extreme => "extreme", "Extrême", "Extrêmes";
        Deadly => "deadly", "Mortel", "Mortels";
    }
}

coded_enum! {
    /// Rubrique de la fiche d'un lieu, que le MJ montre ou non aux joueurs.
    /// Le nom et le type d'un lieu connu sont toujours visibles.
    LocationField {
        Image => "image", "Image", "Images";
        Description => "description", "Description", "Descriptions";
        History => "history", "Histoire", "Histoires";
        Geography => "geography", "Géographie", "Géographies";
        Population => "population", "Population", "Populations";
        Government => "government", "Gouvernement", "Gouvernements";
        Faction => "faction", "Faction dominante", "Factions dominantes";
        Resources => "resources", "Ressources", "Ressources";
        Danger => "danger", "Niveau de danger", "Niveaux de danger";
        Npcs => "npcs", "PNJ présents", "PNJ présents";
        Events => "events", "Événements", "Événements";
        Neighbors => "neighbors", "Lieux voisins", "Lieux voisins";
    }
}

/// Rubriques montrées aux joueurs. Se lit et s'écrit comme une liste de
/// codes ; un code inconnu (version plus récente) est ignoré.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct LocationFields(u32);

impl LocationFields {
    pub const fn empty() -> Self {
        Self(0)
    }

    const fn bit(field: LocationField) -> u32 {
        1 << (field as u32)
    }

    /// Ce qu'un nouveau lieu montre : son image et sa description.
    pub fn presentation() -> Self {
        [LocationField::Image, LocationField::Description]
            .into_iter()
            .collect()
    }

    pub const fn contains(self, field: LocationField) -> bool {
        self.0 & Self::bit(field) != 0
    }

    pub fn set(&mut self, field: LocationField, on: bool) {
        if on {
            self.0 |= Self::bit(field);
        } else {
            self.0 &= !Self::bit(field);
        }
    }

    pub fn iter(self) -> impl Iterator<Item = LocationField> {
        LocationField::ALL
            .into_iter()
            .filter(move |field| self.contains(*field))
    }
}

impl FromIterator<LocationField> for LocationFields {
    fn from_iter<I: IntoIterator<Item = LocationField>>(iter: I) -> Self {
        let mut fields = Self::empty();
        for field in iter {
            fields.set(field, true);
        }
        fields
    }
}

impl fmt::Debug for LocationFields {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.iter().map(LocationField::code))
            .finish()
    }
}

impl Serialize for LocationFields {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(None)?;
        for field in self.iter() {
            seq.serialize_element(field.code())?;
        }
        seq.end()
    }
}

impl<'de> Deserialize<'de> for LocationFields {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Codes;

        impl<'de> Visitor<'de> for Codes {
            type Value = LocationFields;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("une liste de rubriques de lieu")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut fields = LocationFields::empty();
                while let Some(code) = seq.next_element::<String>()? {
                    if let Some(field) = LocationField::from_code(&code) {
                        fields.set(field, true);
                    }
                }
                Ok(fields)
            }
        }

        deserializer.deserialize_seq(Codes)
    }
}

/// Fiche d'un lieu, hors nom, type, image et voisins.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LocationDetails {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub history: String,
    #[serde(default)]
    pub geography: String,
    #[serde(default)]
    pub population: String,
    #[serde(default)]
    pub government: String,
    /// Faction dominante, en texte libre (les factions arrivent en phase 5).
    #[serde(default)]
    pub faction: String,
    #[serde(default)]
    pub resources: String,
    #[serde(default)]
    pub danger: Option<DangerLevel>,
    /// PNJ présents, en texte libre (les PNJ arrivent en phase 5).
    #[serde(default)]
    pub npcs: String,
    /// Événements, en texte libre (les événements arrivent en phase 5).
    #[serde(default)]
    pub events: String,
}

impl LocationDetails {
    /// Les rubriques textuelles : (code du champ, rubrique, texte).
    fn texts_mut(&mut self) -> [(&'static str, LocationField, &mut String); 9] {
        [
            (
                "description",
                LocationField::Description,
                &mut self.description,
            ),
            ("history", LocationField::History, &mut self.history),
            ("geography", LocationField::Geography, &mut self.geography),
            (
                "population",
                LocationField::Population,
                &mut self.population,
            ),
            (
                "government",
                LocationField::Government,
                &mut self.government,
            ),
            ("faction", LocationField::Faction, &mut self.faction),
            ("resources", LocationField::Resources, &mut self.resources),
            ("npcs", LocationField::Npcs, &mut self.npcs),
            ("events", LocationField::Events, &mut self.events),
        ]
    }

    /// Ce qu'en lisent les joueurs : les rubriques cachées sont vidées.
    pub fn shown(&self, fields: LocationFields) -> Self {
        let mut shown = self.clone();
        for (_, field, text) in shown.texts_mut() {
            if !fields.contains(field) {
                text.clear();
            }
        }
        if !fields.contains(LocationField::Danger) {
            shown.danger = None;
        }
        shown
    }
}

/// Lien vers un lieu voisin, avec une précision (« à deux jours de cheval »).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Neighbor {
    pub location: LocationId,
    #[serde(default)]
    pub note: String,
}

/// Un lieu, tel que le MJ le voit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    pub id: LocationId,
    /// Lieu qui le contient ; `None` : à la racine de l'univers.
    pub parent: Option<LocationId>,
    pub kind: Option<LocationTypeId>,
    pub name: String,
    pub image: Option<AssetId>,
    pub details: LocationDetails,
    /// Les joueurs connaissent ce lieu.
    pub revealed: bool,
    /// Rubriques qu'ils lisent alors.
    pub player_fields: LocationFields,
    pub neighbors: Vec<Neighbor>,
}

/// Lieu saisi par le MJ. Sa place dans l'arbre se change à part
/// ([`LocationMove`]) ; à la création, `parent` le range.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocationDraft {
    #[serde(default)]
    pub parent: Option<LocationId>,
    #[serde(default)]
    pub kind: Option<LocationTypeId>,
    pub name: String,
    #[serde(default)]
    pub details: LocationDetails,
    #[serde(default)]
    pub revealed: bool,
    #[serde(default = "LocationFields::presentation")]
    pub player_fields: LocationFields,
    #[serde(default)]
    pub neighbors: Vec<Neighbor>,
}

impl LocationDraft {
    pub fn new(name: &str) -> Self {
        Self {
            parent: None,
            kind: None,
            name: name.to_owned(),
            details: LocationDetails::default(),
            revealed: false,
            player_fields: LocationFields::presentation(),
            neighbors: Vec::new(),
        }
    }

    /// Nettoie et valide les textes et la liste des voisins (sans doublon, ni
    /// le lieu lui-même : `own` pour une modification). L'existence du type,
    /// du parent et des voisins se vérifie contre la campagne
    /// ([`check_location_refs`]).
    pub fn normalized(self, own: Option<LocationId>) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        let name = collapse_spaces(&self.name);
        if name.is_empty() {
            errors.push("name", "Donnez un nom à ce lieu.");
        }
        errors.max_chars("name", &name, LOCATION_NAME_MAX_CHARS);
        errors.no_control("name", &name);
        let mut details = self.details;
        for (code, field, text) in details.texts_mut() {
            *text = text.trim().to_owned();
            let max = match field {
                LocationField::Description | LocationField::History => LOCATION_TEXT_MAX_CHARS,
                _ => LOCATION_SHORT_TEXT_MAX_CHARS,
            };
            errors.max_chars(&format!("details.{code}"), text, max);
        }
        if self.neighbors.len() > LOCATION_NEIGHBORS_MAX {
            errors.push(
                "neighbors",
                format!("{LOCATION_NEIGHBORS_MAX} lieux voisins au plus."),
            );
        }
        let mut seen = HashSet::new();
        let mut neighbors = Vec::with_capacity(self.neighbors.len());
        for (index, neighbor) in self.neighbors.into_iter().enumerate() {
            let field = format!("neighbors.{index}");
            if Some(neighbor.location) == own {
                errors.push(&field, "Un lieu n'est pas son propre voisin.");
            } else if !seen.insert(neighbor.location) {
                errors.push(&field, "Ce voisin figure deux fois.");
            }
            let note = collapse_spaces(&neighbor.note);
            errors.max_chars(&field, &note, NEIGHBOR_NOTE_MAX_CHARS);
            errors.no_control(&field, &note);
            neighbors.push(Neighbor {
                location: neighbor.location,
                note,
            });
        }
        errors.finish()?;
        Ok(Self {
            name,
            details,
            neighbors,
            ..self
        })
    }
}

/// Place d'un lieu dans l'arbre : son parent et son rang parmi ses frères
/// (au-delà de leur nombre : en dernier).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocationMove {
    #[serde(default)]
    pub parent: Option<LocationId>,
    #[serde(default = "last_place")]
    pub index: usize,
}

fn last_place() -> usize {
    usize::MAX
}

/// Le lieu `id` (ou un nouveau lieu, `None`) peut-il être rangé sous
/// `parent` ? Le parent doit exister, ne pas être le lieu lui-même ni un de
/// ses descendants, et l'arbre ne pas dépasser [`LOCATION_DEPTH_MAX`].
/// `tree` : chaque lieu de la campagne et son parent.
pub fn check_parent(
    tree: &HashMap<LocationId, Option<LocationId>>,
    id: Option<LocationId>,
    parent: Option<LocationId>,
) -> Result<(), ValidationErrors> {
    let mut errors = Collector::default();
    let Some(parent) = parent else {
        return Ok(());
    };
    if !tree.contains_key(&parent) {
        errors.push("parent", "Ce lieu n'existe plus : rechargez la page.");
        return errors.finish();
    }
    // Remonte depuis le parent : on ne doit pas croiser le lieu déplacé.
    let mut depth = 1;
    let mut current = Some(parent);
    while let Some(here) = current {
        if Some(here) == id {
            errors.push(
                "parent",
                "Un lieu ne peut pas être rangé dans lui-même ni dans un de ses sous-lieux.",
            );
            return errors.finish();
        }
        depth += 1;
        if depth > LOCATIONS_MAX {
            break;
        }
        current = tree.get(&here).copied().flatten();
    }
    // Profondeur du sous-arbre déplacé.
    let below = id.map_or(0, |id| subtree_height(tree, id));
    if depth + below > LOCATION_DEPTH_MAX {
        errors.push(
            "parent",
            format!("L'univers compte {LOCATION_DEPTH_MAX} niveaux au plus."),
        );
    }
    errors.finish()
}

/// Nombre de niveaux sous `id` (0 : pas de sous-lieu).
fn subtree_height(tree: &HashMap<LocationId, Option<LocationId>>, id: LocationId) -> usize {
    let mut children: HashMap<LocationId, Vec<LocationId>> = HashMap::new();
    for (&child, &parent) in tree {
        if let Some(parent) = parent {
            children.entry(parent).or_default().push(child);
        }
    }
    let mut height = 0;
    let mut level = vec![id];
    while !level.is_empty() && height <= LOCATION_DEPTH_MAX {
        level = level
            .iter()
            .flat_map(|id| children.get(id).cloned().unwrap_or_default())
            .collect();
        if !level.is_empty() {
            height += 1;
        }
    }
    height
}

/// Le type et les voisins désignés sont bien de la campagne.
pub fn check_location_refs(
    draft: &LocationDraft,
    types: &[LocationType],
    locations: &HashSet<LocationId>,
) -> Result<(), ValidationErrors> {
    let mut errors = Collector::default();
    if let Some(kind) = draft.kind
        && !types.iter().any(|t| t.id == kind)
    {
        errors.push(
            "kind",
            "Ce type de lieu n'existe plus : choisissez-en un autre.",
        );
    }
    for (index, neighbor) in draft.neighbors.iter().enumerate() {
        if !locations.contains(&neighbor.location) {
            errors.push(
                &format!("neighbors.{index}"),
                "Ce lieu n'existe plus : rechargez la page.",
            );
        }
    }
    errors.finish()
}

/// Un lieu tel qu'un joueur le connaît.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerLocation {
    pub id: LocationId,
    /// Le plus proche lieu connu qui le contient : les niveaux que le joueur
    /// ne connaît pas sont sautés.
    pub parent: Option<LocationId>,
    pub kind: Option<LocationTypeId>,
    pub name: String,
    pub image: Option<AssetId>,
    /// Rubriques cachées vidées.
    pub details: LocationDetails,
    /// Rubriques que le MJ montre (une rubrique montrée peut être vide).
    pub fields: LocationFields,
    /// Voisins connus, si le MJ montre les voisins.
    pub neighbors: Vec<Neighbor>,
}

/// Les lieux connus des joueurs, dans l'ordre de `locations` (celui de
/// l'arbre).
pub fn player_locations(locations: &[Location]) -> Vec<PlayerLocation> {
    let by_id: HashMap<LocationId, &Location> = locations.iter().map(|l| (l.id, l)).collect();
    let known: HashSet<LocationId> = locations
        .iter()
        .filter(|l| l.revealed)
        .map(|l| l.id)
        .collect();
    locations
        .iter()
        .filter(|l| l.revealed)
        .map(|location| {
            let mut parent = location.parent;
            let mut steps = 0;
            while let Some(id) = parent
                && !known.contains(&id)
                && steps <= LOCATIONS_MAX
            {
                parent = by_id.get(&id).and_then(|l| l.parent);
                steps += 1;
            }
            let fields = location.player_fields;
            PlayerLocation {
                id: location.id,
                parent,
                kind: location.kind,
                name: location.name.clone(),
                image: location
                    .image
                    .filter(|_| fields.contains(LocationField::Image)),
                details: location.details.shown(fields),
                fields,
                neighbors: if fields.contains(LocationField::Neighbors) {
                    location
                        .neighbors
                        .iter()
                        .filter(|n| known.contains(&n.location))
                        .cloned()
                        .collect()
                } else {
                    Vec::new()
                },
            }
        })
        .collect()
}

/// Ordre de l'arbre : chaque lieu suivi de ses sous-lieux, frères dans
/// l'ordre de `siblings` (leur rang). Les lieux dont le parent manque
/// (incohérence) sont mis à la racine.
pub fn tree_order<T>(
    items: Vec<T>,
    id: impl Fn(&T) -> LocationId,
    parent: impl Fn(&T) -> Option<LocationId>,
) -> Vec<T> {
    let ids: HashSet<LocationId> = items.iter().map(&id).collect();
    let mut children: HashMap<Option<LocationId>, Vec<usize>> = HashMap::new();
    for (index, item) in items.iter().enumerate() {
        let parent = parent(item).filter(|p| ids.contains(p));
        children.entry(parent).or_default().push(index);
    }
    let mut order = Vec::with_capacity(items.len());
    let mut stack: Vec<usize> = children
        .get(&None)
        .map(|roots| roots.iter().rev().copied().collect())
        .unwrap_or_default();
    let mut placed = vec![false; items.len()];
    while let Some(index) = stack.pop() {
        if placed[index] {
            continue;
        }
        placed[index] = true;
        order.push(index);
        if let Some(kids) = children.get(&Some(id(&items[index]))) {
            stack.extend(kids.iter().rev().copied());
        }
    }
    // Un cycle (base incohérente) laisserait des lieux de côté : en dernier.
    order.extend((0..items.len()).filter(|&i| !placed[i]));
    let mut slots: Vec<Option<T>> = items.into_iter().map(Some).collect();
    order
        .into_iter()
        .filter_map(|index| slots[index].take())
        .collect()
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    fn id(n: u128) -> LocationId {
        LocationId::from_uuid(Uuid::from_u128(n))
    }

    fn place(n: u128, parent: Option<u128>, revealed: bool) -> Location {
        Location {
            id: id(n),
            parent: parent.map(id),
            kind: None,
            name: format!("Lieu {n}"),
            image: Some(AssetId::from_uuid(Uuid::from_u128(100 + n))),
            details: LocationDetails {
                description: "Visible".into(),
                history: "Secrète".into(),
                danger: Some(DangerLevel::High),
                ..LocationDetails::default()
            },
            revealed,
            player_fields: LocationFields::presentation(),
            neighbors: Vec::new(),
        }
    }

    #[test]
    fn default_types_follow_the_specification() {
        let types = default_location_types();
        assert_eq!(types.len(), 11);
        assert_eq!(types[0].name, "Univers");
        assert_eq!(types[10].name, "Pièce");
        LocationTypesDraft { types }.normalized().unwrap();
    }

    #[test]
    fn type_names_are_required_and_distinct() {
        let errors = LocationTypesDraft {
            types: vec![
                LocationTypeDraft {
                    id: None,
                    name: " Cité  volante ".into(),
                    icon: "☁".into(),
                },
                LocationTypeDraft {
                    id: None,
                    name: "cité volante".into(),
                    icon: String::new(),
                },
                LocationTypeDraft {
                    id: None,
                    name: " ".into(),
                    icon: "trop long".into(),
                },
            ],
        }
        .normalized()
        .unwrap_err();
        let fields: Vec<&str> = errors.fields.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(fields, ["types.1.name", "types.2.name", "types.2.icon"]);
    }

    #[test]
    fn a_location_is_cleaned_and_checked() {
        let mut draft = LocationDraft::new("  Port  Sombre ");
        draft.details.history = "  Fondé jadis.  ".into();
        draft.neighbors = vec![
            Neighbor {
                location: id(2),
                note: " à  l'est ".into(),
            },
            Neighbor {
                location: id(3),
                note: String::new(),
            },
        ];
        let draft = draft.normalized(Some(id(1))).unwrap();
        assert_eq!(draft.name, "Port Sombre");
        assert_eq!(draft.details.history, "Fondé jadis.");
        assert_eq!(draft.neighbors[0].note, "à l'est");

        let mut wrong = LocationDraft::new("");
        wrong.details.population = "x".repeat(LOCATION_SHORT_TEXT_MAX_CHARS + 1);
        wrong.neighbors = vec![
            Neighbor {
                location: id(1),
                note: String::new(),
            },
            Neighbor {
                location: id(2),
                note: String::new(),
            },
            Neighbor {
                location: id(2),
                note: String::new(),
            },
        ];
        let errors = wrong.normalized(Some(id(1))).unwrap_err();
        let fields: Vec<&str> = errors.fields.iter().map(|e| e.field.as_str()).collect();
        assert_eq!(
            fields,
            ["name", "details.population", "neighbors.0", "neighbors.2"]
        );
    }

    #[test]
    fn the_tree_refuses_cycles_and_excessive_depth() {
        // 1 ⊃ 2 ⊃ 3
        let tree: HashMap<_, _> = [(id(1), None), (id(2), Some(id(1))), (id(3), Some(id(2)))]
            .into_iter()
            .collect();
        check_parent(&tree, Some(id(3)), Some(id(1))).unwrap();
        check_parent(&tree, None, Some(id(3))).unwrap();
        assert!(check_parent(&tree, Some(id(1)), Some(id(3))).is_err());
        assert!(check_parent(&tree, Some(id(2)), Some(id(2))).is_err());
        assert!(check_parent(&tree, None, Some(id(9))).is_err());

        // Une chaîne déjà au maximum ne prend pas un niveau de plus.
        let deep: HashMap<_, _> = (1..=LOCATION_DEPTH_MAX as u128)
            .map(|n| (id(n), (n > 1).then(|| id(n - 1))))
            .collect();
        assert!(check_parent(&deep, None, Some(id(LOCATION_DEPTH_MAX as u128))).is_err());
        check_parent(&deep, None, Some(id(LOCATION_DEPTH_MAX as u128 - 1))).unwrap();
        // Ni un sous-arbre qui la dépasserait une fois déplacé.
        assert!(check_parent(&deep, Some(id(2)), Some(id(3))).is_err());
    }

    #[test]
    fn players_only_know_what_is_revealed() {
        // 1 (connu) ⊃ 2 (inconnu) ⊃ 3 (connu) ; 4 inconnu à la racine.
        let mut locations = vec![
            place(1, None, true),
            place(2, Some(1), false),
            place(3, Some(2), true),
            place(4, None, false),
        ];
        locations[0].neighbors = vec![
            Neighbor {
                location: id(3),
                note: "Au sud".into(),
            },
            Neighbor {
                location: id(4),
                note: "Secret".into(),
            },
        ];
        locations[0]
            .player_fields
            .set(LocationField::Neighbors, true);
        locations[2].player_fields = LocationFields::empty();

        let known = player_locations(&locations);
        assert_eq!(known.len(), 2);
        assert_eq!(known[0].details.description, "Visible");
        assert_eq!(known[0].details.history, "");
        assert_eq!(known[0].details.danger, None);
        assert!(known[0].image.is_some());
        assert_eq!(known[0].neighbors.len(), 1, "les lieux inconnus sont tus");
        assert_eq!(known[1].parent, Some(id(1)), "le niveau inconnu est sauté");
        assert_eq!(known[1].image, None);
        assert_eq!(known[1].details.description, "");
    }

    #[test]
    fn tree_order_puts_children_after_their_parent() {
        let items = vec![
            (id(3), Some(id(1))),
            (id(1), None),
            (id(2), None),
            (id(4), Some(id(3))),
            (id(5), Some(id(1))),
        ];
        let order: Vec<LocationId> = tree_order(items, |i| i.0, |i| i.1)
            .into_iter()
            .map(|i| i.0)
            .collect();
        assert_eq!(order, [id(1), id(3), id(4), id(5), id(2)]);
    }

    #[test]
    fn fields_round_trip_and_ignore_unknown_codes() {
        let fields: LocationFields =
            serde_json::from_str(r#"["history", "inconnu", "danger"]"#).unwrap();
        assert!(fields.contains(LocationField::History));
        assert!(fields.contains(LocationField::Danger));
        assert!(!fields.contains(LocationField::Image));
        assert_eq!(
            serde_json::to_string(&fields).unwrap(),
            r#"["history","danger"]"#
        );
    }
}
