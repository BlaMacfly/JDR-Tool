//! Inventaire et équipement : le catalogue d'objets de la campagne, les
//! emplacements d'équipement définis par le MJ, et l'inventaire de chaque
//! personnage.
//!
//! Le MJ décrit un objet une fois (« Épée longue », « Potion de soins »), puis
//! le donne aux personnages : chaque entrée d'inventaire désigne un objet du
//! catalogue, avec sa quantité, une note et l'emplacement où il est équipé.
//! Un objet équipé applique ses effets : rangs gagnés (ou perdus) dans des
//! statistiques, valeur interne, capacités conférées.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::rarity::{
    ItemQuality, ItemTag, ItemVariant, RARITIES_MAX, Rarity, check_stats, normalize_variants,
};
use crate::stats::{INTERNAL_VALUE_MAX, check_value};
use crate::validation::{Collector, collapse_spaces};
use crate::{
    AbilityDefinition, AbilityId, AbilityLine, AssetId, CharacterAbility, EquipmentSlotId,
    InventoryEntryId, ItemId, QualityId, RarityId, StatDefinition, StatId, StatSheet,
    ValidationErrors,
};

/// Objets au plus, dans le catalogue d'une campagne.
pub const ITEMS_MAX: usize = 1000;
/// Entrées au plus dans l'inventaire d'un personnage.
pub const INVENTORY_MAX: usize = 200;
/// Emplacements d'équipement au plus, dans une campagne.
pub const SLOTS_MAX: usize = 30;
pub const SLOT_NAME_MAX_CHARS: usize = 40;
/// Objets équipés au plus dans un même emplacement (« Accessoires »).
pub const SLOT_CAPACITY_MAX: u8 = 10;
pub const ITEM_NAME_MAX_CHARS: usize = 80;
pub const ITEM_DESCRIPTION_MAX_CHARS: usize = 4000;
/// Effets et conditions d'utilisation, en texte.
pub const ITEM_TEXT_MAX_CHARS: usize = 2000;
pub const ITEM_PROPERTIES_MAX: usize = 20;
pub const ITEM_PROPERTY_MAX_CHARS: usize = 40;
/// Effets sur les statistiques, et capacités conférées, au plus par objet.
pub const ITEM_EFFECTS_MAX: usize = 20;
/// Rangs gagnés ou perdus au plus par un effet.
pub const RANK_SHIFT_MAX: i32 = 10;
pub const QUANTITY_MAX: u32 = 1_000_000;
/// Charges d'un objet, au plus.
pub const CHARGES_MAX: u32 = 1000;
/// Note propre à une entrée (« gravée aux armes des Orme »).
pub const ENTRY_NOTE_MAX_CHARS: usize = 500;
/// Plus grand poids ou valeur, en unités.
pub const MEASURE_MAX: u64 = 1_000_000_000;

/// Nombre positif à deux décimales au plus (poids, valeur). Gardé en
/// centièmes pour que les totaux restent exacts ; échangé en JSON comme un
/// nombre (`1.5`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Measure(u64);

impl Measure {
    pub const ZERO: Self = Self(0);

    pub const fn from_hundredths(hundredths: u64) -> Option<Self> {
        if hundredths <= MEASURE_MAX * 100 {
            Some(Self(hundredths))
        } else {
            None
        }
    }

    pub const fn hundredths(self) -> u64 {
        self.0
    }

    /// Pour les totaux, qui peuvent dépasser [`MEASURE_MAX`].
    #[must_use]
    pub const fn saturating_add(self, other: Self) -> Self {
        Self(self.0.saturating_add(other.0))
    }

    #[must_use]
    pub const fn times(self, quantity: u32) -> Self {
        Self(self.0.saturating_mul(quantity as u64))
    }
}

impl fmt::Display for Measure {
    /// À la française : « 1 234,5 ».
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let units = (self.0 / 100).to_string();
        let mut grouped = String::with_capacity(units.len() + units.len() / 3 * 3);
        for (index, digit) in units.chars().enumerate() {
            if index > 0 && (units.len() - index).is_multiple_of(3) {
                grouped.push('\u{202F}');
            }
            grouped.push(digit);
        }
        match self.0 % 100 {
            0 => f.write_str(&grouped),
            cents if cents % 10 == 0 => write!(f, "{grouped},{}", cents / 10),
            cents => write!(f, "{grouped},{cents:02}"),
        }
    }
}

impl FromStr for Measure {
    type Err = &'static str;

    /// « 1,5 », « 1.5 », « 1 234,50 ».
    fn from_str(input: &str) -> Result<Self, Self::Err> {
        const INVALID: &str = "Un nombre positif, avec deux décimales au plus (par exemple 1,5).";
        let compact: String = input
            .chars()
            .filter(|c| !matches!(c, ' ' | '\u{A0}' | '\u{202F}'))
            .map(|c| if c == ',' { '.' } else { c })
            .collect();
        let (units, cents) = compact.split_once('.').unwrap_or((&compact, ""));
        let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
        if (units.is_empty() && cents.is_empty())
            || !digits(units)
            || !digits(cents)
            || cents.len() > 2
        {
            return Err(INVALID);
        }
        let units: u64 = if units.is_empty() {
            0
        } else {
            units.parse().map_err(|_| "Trop grand.")?
        };
        let cents: u64 = match cents.len() {
            0 => 0,
            1 => cents.parse::<u64>().map_err(|_| INVALID)? * 10,
            _ => cents.parse().map_err(|_| INVALID)?,
        };
        units
            .checked_mul(100)
            .and_then(|h| h.checked_add(cents))
            .and_then(Self::from_hundredths)
            .ok_or("Trop grand : 1 000 000 000 au plus.")
    }
}

impl Serialize for Measure {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_f64(self.0 as f64 / 100.0)
    }
}

impl<'de> Deserialize<'de> for Measure {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let number = f64::deserialize(deserializer)?;
        let hundredths = (number * 100.0).round();
        if !hundredths.is_finite() || hundredths < 0.0 || hundredths > (MEASURE_MAX * 100) as f64 {
            return Err(serde::de::Error::custom(
                "un poids ou une valeur va de 0 à 1 000 000 000",
            ));
        }
        Ok(Self(hundredths as u64))
    }
}

coded_enum! {
    /// Catégorie d'un objet.
    ItemCategory {
        Weapon => "weapon", "Arme", "Armes";
        Armor => "armor", "Armure", "Armures";
        Accessory => "accessory", "Accessoire", "Accessoires";
        Consumable => "consumable", "Consommable", "Consommables";
        Resource => "resource", "Ressource", "Ressources";
        Quest => "quest", "Objet de quête", "Objets de quête";
        Magic => "magic", "Objet magique", "Objets magiques";
        Material => "material", "Matériau", "Matériaux";
        Misc => "misc", "Divers", "Divers";
    }
}

/// Emplacement d'équipement de la campagne (Tête, Main principale…).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EquipmentSlot {
    pub id: EquipmentSlotId,
    pub name: String,
    /// Objets équipés au plus à cet emplacement.
    pub capacity: u8,
}

/// Emplacement saisi par le MJ. Sans identifiant (ou avec un identifiant
/// inconnu), c'est un nouvel emplacement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotDraft {
    #[serde(default)]
    pub id: Option<EquipmentSlotId>,
    pub name: String,
    #[serde(default = "one")]
    pub capacity: u8,
}

fn one() -> u8 {
    1
}

/// Tous les emplacements de la campagne, dans l'ordre d'affichage. Ceux qui
/// manquent sont supprimés : les objets qui y étaient équipés retournent dans
/// l'inventaire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotsDraft {
    pub slots: Vec<SlotDraft>,
}

impl SlotsDraft {
    /// Nettoie la saisie et la valide. Les erreurs portent sur `slots` ou
    /// `slots.<n>.<champ>`.
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        if self.slots.len() > SLOTS_MAX {
            errors.push("slots", format!("{SLOTS_MAX} emplacements au plus."));
        }
        let mut names = HashSet::new();
        let mut ids = HashSet::new();
        let slots = self
            .slots
            .into_iter()
            .enumerate()
            .map(|(index, slot)| {
                let field = |part: &str| format!("slots.{index}.{part}");
                let name = collapse_spaces(&slot.name);
                if name.is_empty() {
                    errors.push(&field("name"), "Donnez un nom à cet emplacement.");
                } else if !names.insert(name.to_lowercase()) {
                    errors.push(&field("name"), "Deux emplacements portent ce nom.");
                }
                errors.max_chars(&field("name"), &name, SLOT_NAME_MAX_CHARS);
                errors.no_control(&field("name"), &name);
                if !(1..=SLOT_CAPACITY_MAX).contains(&slot.capacity) {
                    errors.push(
                        &field("capacity"),
                        format!("De 1 à {SLOT_CAPACITY_MAX} objets."),
                    );
                }
                SlotDraft {
                    id: slot.id.filter(|id| ids.insert(*id)),
                    name,
                    capacity: slot.capacity,
                }
            })
            .collect();
        errors.finish()?;
        Ok(Self { slots })
    }
}

const DEFAULT_SLOTS: [(&str, u8); 8] = [
    ("Tête", 1),
    ("Torse", 1),
    ("Jambes", 1),
    ("Pieds", 1),
    ("Mains", 1),
    ("Main principale", 1),
    ("Main secondaire", 1),
    ("Accessoires", 4),
];

/// Les emplacements créés avec chaque campagne.
pub fn default_slots() -> Vec<SlotDraft> {
    DEFAULT_SLOTS
        .iter()
        .map(|&(name, capacity)| SlotDraft {
            id: None,
            name: name.to_owned(),
            capacity,
        })
        .collect()
}

/// Effet d'un objet équipé sur une statistique : des rangs gagnés (ou perdus)
/// dans son échelle, et une valeur interne ajoutée (système hybride, jamais
/// montrée aux joueurs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatModifier {
    pub stat: StatId,
    #[serde(default)]
    pub ranks: i32,
    #[serde(default)]
    pub value: i32,
}

/// Valide des effets sur les statistiques (objet, état) : une statistique
/// une fois (le dernier effet l'emporte). Les erreurs portent sur
/// `modifiers`, `modifiers.<n>.ranks` ou `modifiers.<n>.value`.
pub(crate) fn normalize_modifiers(
    errors: &mut Collector,
    input: Vec<StatModifier>,
) -> Vec<StatModifier> {
    let mut modifiers: Vec<StatModifier> = Vec::with_capacity(input.len());
    for (index, modifier) in input.into_iter().enumerate() {
        if modifier.ranks.unsigned_abs() > RANK_SHIFT_MAX.unsigned_abs() {
            errors.push(
                &format!("modifiers.{index}.ranks"),
                format!("De −{RANK_SHIFT_MAX} à +{RANK_SHIFT_MAX} rangs."),
            );
        }
        check_value(
            errors,
            &format!("modifiers.{index}.value"),
            Some(modifier.value),
        );
        if modifier.ranks == 0 && modifier.value == 0 {
            errors.push(
                &format!("modifiers.{index}.ranks"),
                "Cet effet ne change rien : donnez-lui des rangs ou une valeur.",
            );
        }
        modifiers.retain(|other| other.stat != modifier.stat);
        modifiers.push(modifier);
    }
    if modifiers.len() > ITEM_EFFECTS_MAX {
        errors.push(
            "modifiers",
            format!("{ITEM_EFFECTS_MAX} effets sur les statistiques au plus."),
        );
    }
    modifiers
}

/// Ajoute des effets aux bonus : `source` (le nom d'un objet, d'un état) est
/// noté comme leur origine.
pub(crate) fn add_modifiers(stats: &mut Vec<StatBonus>, modifiers: &[StatModifier], source: &str) {
    for modifier in modifiers {
        let bonus = match stats.iter_mut().position(|b| b.stat == modifier.stat) {
            Some(index) => &mut stats[index],
            None => {
                stats.push(StatBonus {
                    stat: modifier.stat,
                    ranks: 0,
                    value: 0,
                    sources: Vec::new(),
                });
                stats.last_mut().expect("ajouté juste avant")
            }
        };
        bonus.ranks = bonus.ranks.saturating_add(modifier.ranks);
        bonus.value = bonus
            .value
            .saturating_add(modifier.value)
            .clamp(-INTERNAL_VALUE_MAX, INTERNAL_VALUE_MAX);
        if !bonus.sources.iter().any(|s| s == source) {
            bonus.sources.push(source.to_owned());
        }
    }
}

/// Objet du catalogue de la campagne.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemDefinition {
    pub id: ItemId,
    pub category: ItemCategory,
    pub name: String,
    pub description: String,
    /// Illustration.
    pub image: Option<AssetId>,
    /// Rareté de base : celle pour laquelle valeur et effets sont donnés.
    pub rarity: RarityId,
    /// Poids d'un exemplaire.
    pub weight: Option<Measure>,
    /// Valeur d'un exemplaire.
    pub value: Option<Measure>,
    /// Charges d'un exemplaire neuf ; `None` : il ne s'use pas.
    #[serde(default)]
    pub charges: Option<u32>,
    /// Propriétés courtes (« Tranchant », « Deux mains »).
    pub properties: Vec<String>,
    /// Effets, décrits en texte.
    pub effects: String,
    /// Conditions d'utilisation.
    pub conditions: String,
    /// Emplacements où il s'équipe ; vide : il ne s'équipe pas.
    pub slots: Vec<EquipmentSlotId>,
    /// Effets sur les statistiques, tant qu'il est équipé.
    pub modifiers: Vec<StatModifier>,
    /// Capacités conférées, tant qu'il est équipé.
    pub grants: Vec<AbilityId>,
    /// Les autres raretés où il existe.
    #[serde(default)]
    pub variants: Vec<ItemVariant>,
}

impl ItemDefinition {
    /// La saisie qui le décrit, pour le modifier.
    pub fn draft(&self) -> ItemDraft {
        ItemDraft {
            category: self.category,
            name: self.name.clone(),
            description: self.description.clone(),
            rarity: Some(self.rarity),
            weight: self.weight,
            value: self.value,
            charges: self.charges,
            properties: self.properties.clone(),
            effects: self.effects.clone(),
            conditions: self.conditions.clone(),
            slots: self.slots.clone(),
            modifiers: self.modifiers.clone(),
            grants: self.grants.clone(),
            variants: self.variants.clone(),
        }
    }

    pub fn equippable(&self) -> bool {
        !self.slots.is_empty()
    }

    /// Charges qui restent à un exemplaire dont `used` sont dépensées.
    pub fn charges_left(&self, used: u32) -> Option<u32> {
        self.charges.map(|max| max.saturating_sub(used))
    }

    /// Ce qu'en voit un joueur : les effets sur les rangs, jamais les valeurs
    /// internes ni les autres raretés.
    pub fn for_players(&self) -> Self {
        Self {
            modifiers: self
                .modifiers
                .iter()
                .filter(|modifier| modifier.ranks != 0)
                .map(|modifier| StatModifier {
                    value: 0,
                    ..*modifier
                })
                .collect(),
            variants: Vec::new(),
            ..self.clone()
        }
    }
}

/// Objet saisi par le MJ.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemDraft {
    pub category: ItemCategory,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Rareté de base ; `None` : la plus courante.
    #[serde(default)]
    pub rarity: Option<RarityId>,
    #[serde(default)]
    pub weight: Option<Measure>,
    #[serde(default)]
    pub value: Option<Measure>,
    #[serde(default)]
    pub charges: Option<u32>,
    #[serde(default)]
    pub properties: Vec<String>,
    #[serde(default)]
    pub effects: String,
    #[serde(default)]
    pub conditions: String,
    #[serde(default)]
    pub slots: Vec<EquipmentSlotId>,
    #[serde(default)]
    pub modifiers: Vec<StatModifier>,
    #[serde(default)]
    pub grants: Vec<AbilityId>,
    #[serde(default)]
    pub variants: Vec<ItemVariant>,
}

impl ItemDraft {
    /// Un objet vide de la catégorie.
    pub fn new(category: ItemCategory) -> Self {
        Self {
            category,
            name: String::new(),
            description: String::new(),
            rarity: None,
            weight: None,
            value: None,
            charges: None,
            properties: Vec::new(),
            effects: String::new(),
            conditions: String::new(),
            slots: Vec::new(),
            modifiers: Vec::new(),
            grants: Vec::new(),
            variants: Vec::new(),
        }
    }

    /// Choisit la rareté la plus courante si le MJ n'en a pas choisi.
    #[must_use]
    pub fn with_default_rarity(mut self, rarities: &[Rarity]) -> Self {
        self.rarity = self
            .rarity
            .or_else(|| rarities.first().map(|rarity| rarity.id));
        self
    }

    /// L'objet que cette saisie décrit, sous l'identifiant `id`. `first` est
    /// la rareté la plus courante, pour une saisie qui n'en choisit pas.
    pub fn into_definition(
        self,
        id: ItemId,
        image: Option<AssetId>,
        first: RarityId,
    ) -> ItemDefinition {
        ItemDefinition {
            id,
            category: self.category,
            name: self.name,
            description: self.description,
            image,
            rarity: self.rarity.unwrap_or(first),
            weight: self.weight,
            value: self.value,
            charges: self.charges,
            properties: self.properties,
            effects: self.effects,
            conditions: self.conditions,
            slots: self.slots,
            modifiers: self.modifiers,
            grants: self.grants,
            variants: self.variants,
        }
    }

    /// Nettoie la saisie et la valide. Les erreurs portent sur `name`,
    /// `description`, `charges`, `properties`, `effects`, `conditions`,
    /// `modifiers`, `modifiers.<n>.ranks`, `grants`, `variants` ou
    /// `variants.<n>.<champ>`. Ce que désignent la rareté, les emplacements,
    /// effets et capacités est vérifié à part, contre la campagne
    /// ([`ItemDraft::check_references`]). Un même emplacement, une même
    /// statistique ou une même capacité n'est gardé qu'une fois (le dernier
    /// effet l'emporte).
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        let name = collapse_spaces(&self.name);
        if name.is_empty() {
            errors.push("name", "Donnez-lui un nom.");
        }
        errors.max_chars("name", &name, ITEM_NAME_MAX_CHARS);
        errors.no_control("name", &name);
        let description = self.description.trim().to_owned();
        errors.max_chars("description", &description, ITEM_DESCRIPTION_MAX_CHARS);
        let mut seen = HashSet::new();
        let properties: Vec<String> = self
            .properties
            .iter()
            .map(|property| collapse_spaces(property))
            .filter(|property| !property.is_empty() && seen.insert(property.to_lowercase()))
            .collect();
        if properties.len() > ITEM_PROPERTIES_MAX {
            errors.push(
                "properties",
                format!("{ITEM_PROPERTIES_MAX} propriétés au plus."),
            );
        }
        for property in &properties {
            if property.chars().count() > ITEM_PROPERTY_MAX_CHARS {
                errors.push(
                    "properties",
                    format!(
                        "« {property} » : {ITEM_PROPERTY_MAX_CHARS} caractères au plus par propriété."
                    ),
                );
            }
            errors.no_control("properties", property);
        }
        let effects = self.effects.trim().to_owned();
        errors.max_chars("effects", &effects, ITEM_TEXT_MAX_CHARS);
        let conditions = self.conditions.trim().to_owned();
        errors.max_chars("conditions", &conditions, ITEM_TEXT_MAX_CHARS);
        let modifiers = normalize_modifiers(&mut errors, self.modifiers);
        let mut seen = HashSet::new();
        let grants: Vec<AbilityId> = self
            .grants
            .into_iter()
            .filter(|id| seen.insert(*id))
            .collect();
        if grants.len() > ITEM_EFFECTS_MAX {
            errors.push(
                "grants",
                format!("{ITEM_EFFECTS_MAX} capacités conférées au plus."),
            );
        }
        let mut seen = HashSet::new();
        let slots: Vec<EquipmentSlotId> = self
            .slots
            .into_iter()
            .filter(|id| seen.insert(*id))
            .collect();
        if self
            .charges
            .is_some_and(|charges| !(1..=CHARGES_MAX).contains(&charges))
        {
            errors.push(
                "charges",
                format!("De 1 à {CHARGES_MAX} charges, ou rien s'il ne s'use pas."),
            );
        }
        if self.variants.len() > RARITIES_MAX {
            errors.push("variants", format!("{RARITIES_MAX} raretés au plus."));
        }
        let variants = normalize_variants(&mut errors, self.rarity, self.variants);
        errors.finish()?;
        Ok(Self {
            category: self.category,
            name,
            description,
            rarity: self.rarity,
            weight: self.weight,
            value: self.value,
            charges: self.charges,
            properties,
            effects,
            conditions,
            slots,
            modifiers,
            grants,
            variants,
        })
    }

    /// La rareté, les emplacements, statistiques et capacités désignés sont
    /// ceux de la campagne. Les erreurs portent sur `rarity`, `slots`,
    /// `modifiers.<n>.stat`, `grants` ou `variants.<n>.<champ>`.
    pub fn check_references(
        &self,
        rarities: &[Rarity],
        slots: &[EquipmentSlot],
        sheet: &StatSheet,
        abilities: &[AbilityDefinition],
    ) -> Result<(), ValidationErrors> {
        const RARITY_GONE: &str = "Cette rareté n'existe plus : rechargez la page.";
        const ABILITY_GONE: &str = "Une capacité choisie n'existe plus : rechargez la page.";
        let mut errors = Collector::default();
        let rarity_exists = |id: RarityId| rarities.iter().any(|rarity| rarity.id == id);
        let unknown_ability = |grants: &[AbilityId]| {
            grants
                .iter()
                .any(|id| !abilities.iter().any(|ability| ability.id == *id))
        };
        if self.rarity.is_some_and(|rarity| !rarity_exists(rarity)) {
            errors.push("rarity", RARITY_GONE);
        }
        if self
            .slots
            .iter()
            .any(|id| !slots.iter().any(|slot| slot.id == *id))
        {
            errors.push(
                "slots",
                "Un emplacement choisi n'existe plus : rechargez la page.",
            );
        }
        check_stats(&mut errors, "", &self.modifiers, sheet);
        if unknown_ability(&self.grants) {
            errors.push("grants", ABILITY_GONE);
        }
        for (index, variant) in self.variants.iter().enumerate() {
            if !rarity_exists(variant.rarity) {
                errors.push(&format!("variants.{index}.rarity"), RARITY_GONE);
            }
            check_stats(
                &mut errors,
                &format!("variants.{index}."),
                variant.modifiers.as_deref().unwrap_or_default(),
                sheet,
            );
            if unknown_ability(&variant.grants) {
                errors.push(&format!("variants.{index}.grants"), ABILITY_GONE);
            }
        }
        errors.finish()
    }
}

/// Ordre d'affichage du catalogue : par catégorie, puis par nom.
pub fn sort_items(catalog: &mut [ItemDefinition]) {
    catalog.sort_by(|a, b| {
        a.category
            .cmp(&b.category)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

/// Les objets d'une campagne, avec les raretés et les qualités qui disent ce
/// que vaut chaque exemplaire.
#[derive(Debug, Clone, Copy, Default)]
pub struct ItemRules<'a> {
    pub items: &'a [ItemDefinition],
    pub rarities: &'a [Rarity],
    pub qualities: &'a [ItemQuality],
}

impl<'a> ItemRules<'a> {
    pub fn item(&self, id: ItemId) -> Option<&'a ItemDefinition> {
        self.items.iter().find(|item| item.id == id)
    }

    pub fn rarity(&self, id: RarityId) -> Option<&'a Rarity> {
        self.rarities.iter().find(|rarity| rarity.id == id)
    }

    pub fn quality(&self, id: QualityId) -> Option<&'a ItemQuality> {
        self.qualities.iter().find(|quality| quality.id == id)
    }

    /// L'objet tel qu'est cet exemplaire ; `None` s'il n'est plus au
    /// catalogue.
    pub fn resolve(&self, pick: ItemPick) -> Option<ItemDefinition> {
        let quality = pick.quality.and_then(|id| self.quality(id));
        Some(
            self.item(pick.item)?
                .at(self.rarities, pick.rarity, quality),
        )
    }

    /// « Rare, Maudit » : ce qui distingue un exemplaire de l'objet de base.
    pub fn marks(&self, pick: ItemPick) -> String {
        let base = self.item(pick.item).map(|item| item.rarity);
        let rarity = pick
            .rarity
            .filter(|id| Some(*id) != base)
            .and_then(|id| self.rarity(id))
            .map(|rarity| rarity.name.as_str());
        let quality = pick
            .quality
            .and_then(|id| self.quality(id))
            .map(|quality| quality.name.as_str());
        rarity
            .into_iter()
            .chain(quality)
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Un exemplaire : un objet, sa rareté (`None` : celle de l'objet) et sa
/// qualité.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemPick {
    pub item: ItemId,
    pub rarity: Option<RarityId>,
    pub quality: Option<QualityId>,
}

impl From<ItemId> for ItemPick {
    fn from(item: ItemId) -> Self {
        Self {
            item,
            rarity: None,
            quality: None,
        }
    }
}

impl From<&InventoryEntry> for ItemPick {
    fn from(entry: &InventoryEntry) -> Self {
        Self {
            item: entry.item,
            rarity: entry.rarity,
            quality: entry.quality,
        }
    }
}

/// Une entrée de l'inventaire d'un personnage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InventoryEntry {
    pub id: InventoryEntryId,
    pub item: ItemId,
    /// Rareté de ces exemplaires ; `None` : celle de l'objet.
    #[serde(default)]
    pub rarity: Option<RarityId>,
    #[serde(default)]
    pub quality: Option<QualityId>,
    /// Charges dépensées, pour chacun des exemplaires.
    #[serde(default)]
    pub used: u32,
    pub quantity: u32,
    #[serde(default)]
    pub note: String,
    /// Emplacement où il est équipé ; `None` : dans le sac.
    #[serde(default)]
    pub slot: Option<EquipmentSlotId>,
}

/// Entrée saisie par le MJ, qui remplace tout l'inventaire du personnage,
/// dans l'ordre voulu. Sans identifiant (ou avec un identifiant inconnu),
/// c'est une nouvelle entrée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InventoryEntryDraft {
    #[serde(default)]
    pub id: Option<InventoryEntryId>,
    pub item: ItemId,
    #[serde(default)]
    pub rarity: Option<RarityId>,
    #[serde(default)]
    pub quality: Option<QualityId>,
    #[serde(default)]
    pub used: u32,
    #[serde(default = "one_u32")]
    pub quantity: u32,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub slot: Option<EquipmentSlotId>,
}

fn one_u32() -> u32 {
    1
}

impl From<&InventoryEntry> for InventoryEntryDraft {
    fn from(entry: &InventoryEntry) -> Self {
        Self {
            id: Some(entry.id),
            item: entry.item,
            rarity: entry.rarity,
            quality: entry.quality,
            used: entry.used,
            quantity: entry.quantity,
            note: entry.note.clone(),
            slot: entry.slot,
        }
    }
}

/// Ce que le joueur envoie : les entrées qu'il garde, dans son ordre, avec
/// leur quantité (jamais plus qu'avant), sa note et l'emplacement choisi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerInventoryEntry {
    pub id: InventoryEntryId,
    pub quantity: u32,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub slot: Option<EquipmentSlotId>,
}

/// Nettoie la saisie d'un inventaire : notes rognées, quantités bornées, un
/// identifiant repris deux fois traité comme une nouvelle entrée. Les erreurs
/// portent sur `inventory`, `inventory.<n>.quantity` ou `inventory.<n>.note`.
pub fn normalize_inventory(
    entries: Vec<InventoryEntryDraft>,
) -> Result<Vec<InventoryEntryDraft>, ValidationErrors> {
    let mut errors = Collector::default();
    if entries.len() > INVENTORY_MAX {
        errors.push(
            "inventory",
            format!("{INVENTORY_MAX} objets au plus dans un inventaire."),
        );
    }
    let mut ids = HashSet::new();
    let entries = entries
        .into_iter()
        .enumerate()
        .map(|(index, entry)| {
            if !(1..=QUANTITY_MAX).contains(&entry.quantity) {
                errors.push(
                    &format!("inventory.{index}.quantity"),
                    "De 1 à 1 000 000 exemplaires.",
                );
            }
            let note = entry.note.trim().to_owned();
            errors.max_chars(
                &format!("inventory.{index}.note"),
                &note,
                ENTRY_NOTE_MAX_CHARS,
            );
            InventoryEntryDraft {
                id: entry.id.filter(|id| ids.insert(*id)),
                note,
                ..entry
            }
        })
        .collect();
    errors.finish()?;
    Ok(entries)
}

/// Vérifie qu'un inventaire ne désigne que des objets du catalogue, à une
/// rareté où ils existent, avec une qualité de la campagne et pas plus de
/// charges dépensées qu'ils n'en ont, équipés à des emplacements qui les
/// acceptent et qui ne débordent pas. Les erreurs portent sur
/// `inventory.<n>.item`, `.rarity`, `.quality`, `.used` ou `.slot`.
pub fn check_inventory(
    rules: ItemRules<'_>,
    slots: &[EquipmentSlot],
    entries: &[InventoryEntryDraft],
) -> Result<(), ValidationErrors> {
    let mut errors = Collector::default();
    let mut filled: HashMap<EquipmentSlotId, u32> = HashMap::new();
    for (index, entry) in entries.iter().enumerate() {
        let Some(item) = rules.item(entry.item) else {
            errors.push(
                &format!("inventory.{index}.item"),
                "Cet objet n'existe plus dans la campagne : rechargez la page.",
            );
            continue;
        };
        if entry.rarity.is_some_and(|rarity| !item.exists_at(rarity)) {
            errors.push(
                &format!("inventory.{index}.rarity"),
                format!("« {} » n'existe pas à cette rareté.", item.name),
            );
        }
        if entry
            .quality
            .is_some_and(|quality| rules.quality(quality).is_none())
        {
            errors.push(
                &format!("inventory.{index}.quality"),
                "Cette qualité n'existe plus : rechargez la page.",
            );
        }
        if entry.used > item.charges.unwrap_or(0) {
            errors.push(
                &format!("inventory.{index}.used"),
                match item.charges {
                    Some(max) => format!("De 0 à {max} charges."),
                    None => format!("« {} » n'a pas de charges.", item.name),
                },
            );
        }
        let Some(slot_id) = entry.slot else {
            continue;
        };
        let field = format!("inventory.{index}.slot");
        let Some(slot) = slots.iter().find(|slot| slot.id == slot_id) else {
            errors.push(&field, "Cet emplacement n'existe plus : rechargez la page.");
            continue;
        };
        if !item.slots.contains(&slot_id) {
            errors.push(
                &field,
                format!(
                    "« {} » ne s'équipe pas à l'emplacement « {} ».",
                    item.name, slot.name
                ),
            );
            continue;
        }
        let count = filled.entry(slot_id).or_default();
        *count += 1;
        if *count > u32::from(slot.capacity) {
            let message = if slot.capacity == 1 {
                format!("L'emplacement « {} » est déjà occupé.", slot.name)
            } else {
                format!(
                    "L'emplacement « {} » ne reçoit que {} objets.",
                    slot.name, slot.capacity
                )
            };
            errors.push(&field, message);
        }
    }
    errors.finish()
}

/// Applique les changements d'un joueur à l'inventaire de son personnage. Il
/// réordonne, équipe, annote, consomme ou jette ; il ne reçoit rien de plus
/// (seul le MJ donne), et un objet de quête ne se jette ni ne s'entame. Les
/// erreurs portent sur `inventory` ou `inventory.<n>.<champ>` (dans l'ordre
/// de `proposed`). Les emplacements sont ensuite vérifiés par
/// [`check_inventory`].
pub fn merge_player_inventory(
    catalog: &[ItemDefinition],
    current: &[InventoryEntry],
    proposed: Vec<PlayerInventoryEntry>,
) -> Result<Vec<InventoryEntryDraft>, ValidationErrors> {
    let mut errors = Collector::default();
    let quest = |entry: &InventoryEntry| {
        catalog
            .iter()
            .any(|item| item.id == entry.item && item.category == ItemCategory::Quest)
    };
    let mut kept = HashSet::new();
    let mut merged = Vec::with_capacity(proposed.len());
    for (index, choice) in proposed.into_iter().enumerate() {
        let Some(entry) = current.iter().find(|entry| entry.id == choice.id) else {
            errors.push(
                &format!("inventory.{index}.id"),
                "Cet objet n'est plus dans votre inventaire : rechargez la page.",
            );
            continue;
        };
        if !kept.insert(choice.id) {
            continue;
        }
        if choice.quantity > entry.quantity {
            errors.push(
                &format!("inventory.{index}.quantity"),
                "Seul le maître du jeu peut vous en donner davantage.",
            );
        } else if choice.quantity < entry.quantity && quest(entry) {
            errors.push(
                &format!("inventory.{index}.quantity"),
                "Un objet de quête ne s'entame pas : voyez avec le maître du jeu.",
            );
        }
        merged.push(InventoryEntryDraft {
            id: Some(entry.id),
            item: entry.item,
            rarity: entry.rarity,
            quality: entry.quality,
            used: entry.used,
            quantity: choice.quantity,
            note: choice.note,
            slot: choice.slot,
        });
    }
    for entry in current.iter().filter(|entry| !kept.contains(&entry.id)) {
        if quest(entry) {
            let name = catalog
                .iter()
                .find(|item| item.id == entry.item)
                .map_or("Cet objet", |item| item.name.as_str());
            errors.push(
                "inventory",
                format!(
                    "« {name} » est un objet de quête : seul le maître du jeu peut le retirer."
                ),
            );
        }
    }
    errors.finish()?;
    normalize_inventory(merged)
}

/// Une entrée d'inventaire avec son objet, telle que le joueur la voit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InventoryLine {
    pub entry: InventoryEntry,
    /// L'objet tel qu'est cet exemplaire, rareté et qualité comprises.
    pub item: ItemDefinition,
    #[serde(default)]
    pub rarity: Option<ItemTag>,
    #[serde(default)]
    pub quality: Option<ItemTag>,
    /// Ce que fait l'objet équipé, en clair (« Force +1 rang »).
    #[serde(default)]
    pub effects: Vec<String>,
}

/// L'inventaire tel que le voit le joueur, dans son ordre ; les objets sans
/// définition (supprimés entre-temps) sont omis.
pub fn inventory_lines(
    rules: ItemRules<'_>,
    stats: &[StatDefinition],
    abilities: &[AbilityDefinition],
    entries: &[InventoryEntry],
) -> Vec<InventoryLine> {
    entries
        .iter()
        .filter_map(|entry| {
            let item = rules.resolve(entry.into())?;
            Some(InventoryLine {
                entry: entry.clone(),
                rarity: rules.rarity(item.rarity).map(Into::into),
                quality: entry
                    .quality
                    .and_then(|id| rules.quality(id))
                    .map(Into::into),
                effects: describe_item_effects(&item, stats, abilities, false),
                item: item.for_players(),
            })
        })
        .collect()
}

/// Un nombre avec son signe : « +2 », « −1 ».
pub fn signed(value: i32) -> String {
    if value < 0 {
        format!("\u{2212}{}", value.unsigned_abs())
    } else {
        format!("+{value}")
    }
}

fn describe_shift(name: &str, ranks: i32, value: i32, internal: bool) -> String {
    let mut parts = Vec::new();
    if ranks != 0 {
        let unit = if ranks.unsigned_abs() > 1 {
            "rangs"
        } else {
            "rang"
        };
        parts.push(format!("{} {unit}", signed(ranks)));
    }
    if internal && value != 0 {
        parts.push(format!("valeur interne {}", signed(value)));
    }
    format!("{name} {}", parts.join(", "))
}

/// Ce que fait un objet équipé, en clair : « Force +1 rang », « Confère
/// Vision nocturne ». Les valeurs internes ne figurent que si `internal`
/// (pour le MJ). Ce qui désigne une statistique ou une capacité disparue est
/// omis.
pub fn describe_item_effects(
    item: &ItemDefinition,
    stats: &[StatDefinition],
    abilities: &[AbilityDefinition],
    internal: bool,
) -> Vec<String> {
    let shifts = item.modifiers.iter().filter_map(|modifier| {
        let stat = stats.iter().find(|stat| stat.id == modifier.stat)?;
        (modifier.ranks != 0 || (internal && modifier.value != 0))
            .then(|| describe_shift(&stat.name, modifier.ranks, modifier.value, internal))
    });
    let grants = item.grants.iter().filter_map(|id| {
        let ability = abilities.iter().find(|ability| ability.id == *id)?;
        Some(format!("Confère « {} »", ability.name))
    });
    shifts.chain(grants).collect()
}

/// Les effets de tout l'équipement d'un personnage, en clair, avec les
/// objets qui les produisent (pour le MJ, valeurs internes comprises si
/// `internal`).
pub fn describe_equipment(
    effects: &EquipmentEffects,
    stats: &[StatDefinition],
    abilities: &[AbilityDefinition],
    internal: bool,
) -> Vec<String> {
    let shifts = effects.stats.iter().filter_map(|bonus| {
        let stat = stats.iter().find(|stat| stat.id == bonus.stat)?;
        (bonus.ranks != 0 || (internal && bonus.value != 0)).then(|| {
            format!(
                "{} ({})",
                describe_shift(&stat.name, bonus.ranks, bonus.value, internal),
                bonus.sources.join(", ")
            )
        })
    });
    let grants = effects.grants.iter().filter_map(|granted| {
        let ability = abilities
            .iter()
            .find(|ability| ability.id == granted.ability)?;
        Some(format!(
            "Confère « {} » ({})",
            ability.name,
            granted.sources.join(", ")
        ))
    });
    shifts.chain(grants).collect()
}

/// Poids et valeur de tout un inventaire (quantités comprises).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InventoryTotals {
    pub weight: Measure,
    pub value: Measure,
    pub count: u64,
}

impl InventoryTotals {
    pub fn of<'a>(lines: impl IntoIterator<Item = (&'a ItemDefinition, u32)>) -> Self {
        lines
            .into_iter()
            .fold(Self::default(), |totals, (item, quantity)| Self {
                weight: totals
                    .weight
                    .saturating_add(item.weight.unwrap_or_default().times(quantity)),
                value: totals
                    .value
                    .saturating_add(item.value.unwrap_or_default().times(quantity)),
                count: totals.count + u64::from(quantity),
            })
    }
}

/// Ce que l'équipement fait à une statistique, et quels objets le font.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatBonus {
    pub stat: StatId,
    pub ranks: i32,
    /// Valeur interne ajoutée (jamais montrée aux joueurs).
    pub value: i32,
    pub sources: Vec<String>,
}

/// Capacité conférée par l'équipement, et les objets qui la confèrent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantedAbility {
    pub ability: AbilityId,
    pub sources: Vec<String>,
}

/// Les effets de tout ce qu'un personnage a d'équipé.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EquipmentEffects {
    pub stats: Vec<StatBonus>,
    pub grants: Vec<GrantedAbility>,
}

impl EquipmentEffects {
    pub fn is_empty(&self) -> bool {
        self.stats.is_empty() && self.grants.is_empty()
    }
}

/// Additionne les effets des exemplaires équipés, à leur rareté et avec leur
/// qualité (une entrée compte une fois, quelle que soit sa quantité). Les
/// valeurs restent dans les bornes du système hybride.
pub fn equipment_effects(
    rules: ItemRules<'_>,
    equipped: impl IntoIterator<Item = ItemPick>,
) -> EquipmentEffects {
    let mut effects = EquipmentEffects::default();
    for pick in equipped {
        let Some(item) = rules.resolve(pick) else {
            continue;
        };
        add_modifiers(&mut effects.stats, &item.modifiers, &item.name);
        for ability in &item.grants {
            match effects.grants.iter_mut().find(|g| g.ability == *ability) {
                Some(granted) if !granted.sources.contains(&item.name) => {
                    granted.sources.push(item.name.clone());
                }
                Some(_) => {}
                None => effects.grants.push(GrantedAbility {
                    ability: *ability,
                    sources: vec![item.name.clone()],
                }),
            }
        }
    }
    effects
        .stats
        .retain(|bonus| bonus.ranks != 0 || bonus.value != 0);
    effects
}

/// Les capacités que l'équipement confère et que le personnage n'a pas déjà,
/// telles que le joueur les voit (`granted_by` : les objets).
pub fn granted_lines(
    catalog: &[AbilityDefinition],
    owned: &[CharacterAbility],
    effects: &EquipmentEffects,
) -> Vec<AbilityLine> {
    catalog
        .iter()
        .filter(|definition| !owned.iter().any(|entry| entry.ability == definition.id))
        .filter_map(|definition| {
            let granted = effects.grants.iter().find(|g| g.ability == definition.id)?;
            let mut line = AbilityLine::of(definition);
            line.granted_by.clone_from(&granted.sources);
            Some(line)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use uuid::Uuid;

    use super::*;
    use crate::{AbilityKind, Rank, RankId, RankScale, RankScaleId, StatDefinition};

    /// Identifiants distincts, sans générateur (le cœur n'en a pas en test).
    fn uuid() -> Uuid {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Uuid::from_u128(u128::from(NEXT.fetch_add(1, Ordering::Relaxed)))
    }

    fn slot(name: &str, capacity: u8) -> EquipmentSlot {
        EquipmentSlot {
            id: EquipmentSlotId::from_uuid(uuid()),
            name: name.into(),
            capacity,
        }
    }

    /// La rareté de tous les objets de ces tests.
    fn common() -> RarityId {
        RarityId::from_uuid(Uuid::from_u128(u128::MAX))
    }

    fn rules(items: &[ItemDefinition]) -> ItemRules<'_> {
        ItemRules {
            items,
            ..ItemRules::default()
        }
    }

    fn item(name: &str, category: ItemCategory, slots: &[&EquipmentSlot]) -> ItemDefinition {
        let mut draft = ItemDraft::new(category);
        draft.name = name.into();
        draft.slots = slots.iter().map(|slot| slot.id).collect();
        draft.into_definition(ItemId::from_uuid(uuid()), None, common())
    }

    fn entry(item: &ItemDefinition, quantity: u32, slot: Option<&EquipmentSlot>) -> InventoryEntry {
        InventoryEntry {
            id: InventoryEntryId::from_uuid(uuid()),
            item: item.id,
            rarity: None,
            quality: None,
            used: 0,
            quantity,
            note: String::new(),
            slot: slot.map(|slot| slot.id),
        }
    }

    fn fields(error: ValidationErrors) -> Vec<String> {
        error.fields.into_iter().map(|f| f.field).collect()
    }

    #[test]
    fn codes_are_stable() {
        for category in ItemCategory::ALL {
            assert_eq!(ItemCategory::from_code(category.code()), Some(category));
            let json = serde_json::to_string(&category).unwrap();
            assert_eq!(json, format!("\"{}\"", category.code()));
        }
        assert_eq!(ItemCategory::ALL.len(), 9);
    }

    #[test]
    fn measures_read_and_write_the_french_way() {
        let parse = |s: &str| s.parse::<Measure>();
        assert_eq!(parse("1,5").unwrap().hundredths(), 150);
        assert_eq!(parse("1.25").unwrap().hundredths(), 125);
        assert_eq!(parse(" 1 234,5 ").unwrap().hundredths(), 123_450);
        assert_eq!(parse(",5").unwrap().hundredths(), 50);
        assert_eq!(parse("12").unwrap().hundredths(), 1200);
        for bad in ["", "-1", "1,234", "1e3", "abc", "1,2,3", "2000000000"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        assert_eq!(parse("1234,5").unwrap().to_string(), "1\u{202F}234,5");
        assert_eq!(parse("0,05").unwrap().to_string(), "0,05");
        assert_eq!(parse("3").unwrap().to_string(), "3");
        // En JSON, un nombre ; les centièmes restent exacts.
        let measure = parse("0,1").unwrap();
        assert_eq!(serde_json::to_string(&measure).unwrap(), "0.1");
        let back: Measure = serde_json::from_str("0.1").unwrap();
        assert_eq!(back, measure);
        assert_eq!(measure.times(3).hundredths(), 30);
        assert!(serde_json::from_str::<Measure>("-2").is_err());
        assert!(serde_json::from_str::<Measure>("1e12").is_err());
    }

    #[test]
    fn slots_are_named_once_and_hold_a_few_items() {
        let draft = SlotsDraft {
            slots: vec![
                SlotDraft {
                    id: None,
                    name: "  Tête ".into(),
                    capacity: 1,
                },
                SlotDraft {
                    id: None,
                    name: "tête".into(),
                    capacity: 0,
                },
            ],
        };
        assert_eq!(
            fields(draft.normalized().unwrap_err()),
            ["slots.1.name", "slots.1.capacity"]
        );
        assert_eq!(default_slots().len(), 8);
        let normalized = SlotsDraft {
            slots: default_slots(),
        }
        .normalized()
        .unwrap();
        assert_eq!(normalized.slots[7].name, "Accessoires");
        assert_eq!(normalized.slots[7].capacity, 4);
    }

    #[test]
    fn item_drafts_are_cleaned_up() {
        let stat = StatId::from_uuid(uuid());
        let mut draft = ItemDraft::new(ItemCategory::Weapon);
        draft.name = "  Épée   longue ".into();
        draft.properties = vec!["Tranchant".into(), " tranchant ".into(), String::new()];
        draft.modifiers = vec![
            StatModifier {
                stat,
                ranks: 1,
                value: 0,
            },
            StatModifier {
                stat,
                ranks: 2,
                value: 5,
            },
        ];
        let draft = draft.normalized().unwrap();
        assert_eq!(draft.name, "Épée longue");
        assert_eq!(draft.properties, ["Tranchant"]);
        assert_eq!(draft.modifiers.len(), 1);
        assert_eq!(draft.modifiers[0].ranks, 2);

        let mut bad = ItemDraft::new(ItemCategory::Misc);
        bad.modifiers = vec![
            StatModifier {
                stat,
                ranks: 11,
                value: 0,
            },
            StatModifier {
                stat: StatId::from_uuid(uuid()),
                ranks: 0,
                value: 0,
            },
        ];
        bad.properties = vec!["x".repeat(41)];
        assert_eq!(
            fields(bad.normalized().unwrap_err()),
            [
                "name",
                "properties",
                "modifiers.0.ranks",
                "modifiers.1.ranks"
            ]
        );
    }

    #[test]
    fn item_references_must_exist() {
        let head = slot("Tête", 1);
        let sheet = StatSheet {
            internal_values: false,
            scales: Vec::new(),
            stats: vec![StatDefinition {
                id: StatId::from_uuid(uuid()),
                name: "Force".into(),
                description: String::new(),
                scale: RankScaleId::from_uuid(uuid()),
            }],
        };
        let mut draft = ItemDraft::new(ItemCategory::Armor);
        draft.name = "Heaume".into();
        draft.slots = vec![head.id];
        draft.modifiers = vec![StatModifier {
            stat: sheet.stats[0].id,
            ranks: 1,
            value: 0,
        }];
        assert!(
            draft
                .check_references(&[], std::slice::from_ref(&head), &sheet, &[])
                .is_ok()
        );
        draft.slots.push(EquipmentSlotId::from_uuid(uuid()));
        draft.modifiers.push(StatModifier {
            stat: StatId::from_uuid(uuid()),
            ranks: 1,
            value: 0,
        });
        draft.grants.push(AbilityId::from_uuid(uuid()));
        assert_eq!(
            fields(
                draft
                    .check_references(&[], &[head], &sheet, &[])
                    .unwrap_err()
            ),
            ["slots", "modifiers.1.stat", "grants"]
        );
    }

    #[test]
    fn equipment_goes_where_it_fits() {
        let head = slot("Tête", 1);
        let rings = slot("Accessoires", 2);
        let helm = item("Heaume", ItemCategory::Armor, &[&head]);
        let ring = item("Anneau", ItemCategory::Accessory, &[&rings]);
        let potion = item("Potion", ItemCategory::Consumable, &[]);
        let catalog = [helm.clone(), ring.clone(), potion.clone()];
        let slots = [head.clone(), rings.clone()];
        let draft = |item: &ItemDefinition, slot: Option<&EquipmentSlot>| InventoryEntryDraft {
            id: None,
            item: item.id,
            rarity: None,
            quality: None,
            used: 0,
            quantity: 1,
            note: String::new(),
            slot: slot.map(|slot| slot.id),
        };
        let fine = [
            draft(&helm, Some(&head)),
            draft(&ring, Some(&rings)),
            draft(&ring, Some(&rings)),
            draft(&potion, None),
        ];
        assert!(check_inventory(rules(&catalog), &slots, &fine).is_ok());
        let crowded = [
            draft(&helm, Some(&head)),
            draft(&helm, Some(&head)),
            draft(&potion, Some(&head)),
            draft(&ring, Some(&rings)),
            draft(&ring, Some(&rings)),
            draft(&ring, Some(&rings)),
        ];
        let errors = check_inventory(rules(&catalog), &slots, &crowded).unwrap_err();
        assert_eq!(
            fields(errors.clone()),
            ["inventory.1.slot", "inventory.2.slot", "inventory.5.slot"]
        );
        assert!(errors.fields[0].message.contains("déjà occupé"));
        assert!(errors.fields[2].message.contains("ne reçoit que 2"));
    }

    #[test]
    fn inventories_are_bounded() {
        let potion = item("Potion", ItemCategory::Consumable, &[]);
        let id = InventoryEntryId::from_uuid(uuid());
        let entries = vec![
            InventoryEntryDraft {
                id: Some(id),
                item: potion.id,
                rarity: None,
                quality: None,
                used: 0,
                quantity: 3,
                note: "  pour Elara ".into(),
                slot: None,
            },
            InventoryEntryDraft {
                id: Some(id),
                item: potion.id,
                rarity: None,
                quality: None,
                used: 0,
                quantity: 2,
                note: String::new(),
                slot: None,
            },
        ];
        let normalized = normalize_inventory(entries.clone()).unwrap();
        assert_eq!(normalized[0].note, "pour Elara");
        assert_eq!(normalized[1].id, None, "un identifiant repris deux fois");
        let mut bad = entries;
        bad[0].quantity = 0;
        bad[1].note = "x".repeat(501);
        assert_eq!(
            fields(normalize_inventory(bad).unwrap_err()),
            ["inventory.0.quantity", "inventory.1.note"]
        );
    }

    #[test]
    fn players_arrange_use_and_drop_but_never_gain() {
        let hand = slot("Main principale", 1);
        let sword = item("Épée", ItemCategory::Weapon, &[&hand]);
        let potion = item("Potion", ItemCategory::Consumable, &[]);
        let letter = item("Lettre scellée", ItemCategory::Quest, &[]);
        let catalog = [sword.clone(), potion.clone(), letter.clone()];
        let current = vec![
            entry(&sword, 1, None),
            entry(&potion, 3, None),
            entry(&letter, 1, None),
        ];
        let choice = |entry: &InventoryEntry, quantity: u32, slot: Option<&EquipmentSlot>| {
            PlayerInventoryEntry {
                id: entry.id,
                quantity,
                note: "à moi".into(),
                slot: slot.map(|slot| slot.id),
            }
        };
        // Réordonner, équiper, boire une potion.
        let merged = merge_player_inventory(
            &catalog,
            &current,
            vec![
                choice(&current[2], 1, None),
                choice(&current[0], 1, Some(&hand)),
                choice(&current[1], 2, None),
            ],
        )
        .unwrap();
        assert_eq!(merged[0].item, letter.id);
        assert_eq!(merged[1].slot, Some(hand.id));
        assert_eq!(merged[2].quantity, 2);
        assert_eq!(merged[2].note, "à moi");
        assert!(check_inventory(rules(&catalog), std::slice::from_ref(&hand), &merged).is_ok());

        // Jeter l'épée, pas la lettre.
        let errors = merge_player_inventory(&catalog, &current, vec![choice(&current[1], 3, None)])
            .unwrap_err();
        assert_eq!(fields(errors.clone()), ["inventory"]);
        assert!(errors.fields[0].message.contains("Lettre scellée"));

        // Jamais davantage ; un objet inconnu est refusé.
        let stranger = entry(&potion, 1, None);
        let errors = merge_player_inventory(
            &catalog,
            &current,
            vec![
                choice(&current[1], 4, None),
                choice(&stranger, 1, None),
                choice(&current[2], 1, None),
                choice(&current[0], 1, None),
            ],
        )
        .unwrap_err();
        assert_eq!(fields(errors), ["inventory.0.quantity", "inventory.1.id"]);
    }

    #[test]
    fn equipped_items_shift_ranks_and_grant_abilities() {
        let hand = slot("Main principale", 1);
        let strength = StatId::from_uuid(uuid());
        let night_sight = AbilityDefinition {
            id: AbilityId::from_uuid(uuid()),
            kind: AbilityKind::Racial,
            name: "Vision nocturne".into(),
            description: String::new(),
            scale: None,
            open_to_players: false,
        };
        let mut sword = item("Épée du Corbeau", ItemCategory::Weapon, &[&hand]);
        sword.modifiers = vec![StatModifier {
            stat: strength,
            ranks: 2,
            value: 10,
        }];
        sword.grants = vec![night_sight.id];
        let mut gloves = item("Gantelets", ItemCategory::Armor, &[]);
        gloves.modifiers = vec![StatModifier {
            stat: strength,
            ranks: -2,
            value: 0,
        }];
        let catalog = [sword.clone(), gloves.clone()];

        let effects = equipment_effects(rules(&catalog), [sword.id.into()]);
        assert_eq!(effects.stats.len(), 1);
        assert_eq!(effects.stats[0].ranks, 2);
        assert_eq!(effects.stats[0].value, 10);
        assert_eq!(effects.stats[0].sources, ["Épée du Corbeau"]);
        let granted = granted_lines(std::slice::from_ref(&night_sight), &[], &effects);
        assert_eq!(granted.len(), 1);
        assert_eq!(granted[0].granted_by, ["Épée du Corbeau"]);
        // Une capacité déjà possédée n'est pas répétée.
        let owned = CharacterAbility {
            ability: night_sight.id,
            rank: None,
            value: None,
            note: String::new(),
        };
        assert!(granted_lines(&[night_sight], &[owned], &effects).is_empty());

        let stats = [StatDefinition {
            id: strength,
            name: "Force".into(),
            description: String::new(),
            scale: RankScaleId::from_uuid(uuid()),
        }];
        let abilities = [AbilityDefinition {
            id: sword.grants[0],
            kind: AbilityKind::Racial,
            name: "Vision nocturne".into(),
            description: String::new(),
            scale: None,
            open_to_players: false,
        }];
        assert_eq!(
            describe_item_effects(&sword, &stats, &abilities, false),
            ["Force +2 rangs", "Confère « Vision nocturne »"]
        );
        assert_eq!(
            describe_item_effects(&sword, &stats, &abilities, true)[0],
            "Force +2 rangs, valeur interne +10"
        );
        assert_eq!(
            describe_equipment(&effects, &stats, &abilities, false),
            [
                "Force +2 rangs (Épée du Corbeau)",
                "Confère « Vision nocturne » (Épée du Corbeau)"
            ]
        );
        assert_eq!(
            describe_item_effects(&gloves, &stats, &abilities, false),
            ["Force \u{2212}2 rangs"]
        );

        // Les effets s'annulent : il ne reste que la valeur interne.
        let both = equipment_effects(rules(&catalog), [sword.id.into(), gloves.id.into()]);
        assert_eq!(both.stats[0].ranks, 0);
        assert_eq!(both.stats[0].value, 10);
        // Les joueurs ne voient pas les valeurs internes.
        assert_eq!(sword.for_players().modifiers[0].value, 0);
        assert!(gloves.for_players().modifiers[0].ranks < 0);
    }

    #[test]
    fn rank_bonuses_stay_within_the_scale() {
        let scale = RankScale {
            id: RankScaleId::from_uuid(uuid()),
            name: "Rangs".into(),
            ranks: ["Faible", "Moyen", "Fort"]
                .into_iter()
                .map(|name| Rank {
                    id: RankId::from_uuid(uuid()),
                    name: name.into(),
                    description: String::new(),
                    color: String::new(),
                    icon: String::new(),
                    progression: String::new(),
                    condition: None,
                    value: None,
                })
                .collect(),
        };
        let stat = StatDefinition {
            id: StatId::from_uuid(uuid()),
            name: "Force".into(),
            description: String::new(),
            scale: scale.id,
        };
        let sheet = StatSheet {
            internal_values: true,
            scales: vec![scale.clone()],
            stats: vec![stat.clone()],
        };
        let values = [crate::CharacterStat {
            stat: stat.id,
            rank: Some(scale.ranks[1].id),
            value: None,
        }];
        let bonus = |ranks| StatBonus {
            stat: stat.id,
            ranks,
            value: 0,
            sources: vec!["Gantelets".into()],
        };
        let up = sheet.lines_with(&values, &[bonus(5)]);
        assert_eq!(up[0].rank.as_ref().unwrap().name, "Fort");
        assert_eq!(up[0].bonus, 5);
        assert_eq!(up[0].bonus_sources, ["Gantelets"]);
        let down = sheet.lines_with(&values, &[bonus(-1)]);
        assert_eq!(down[0].rank.as_ref().unwrap().name, "Faible");
        let plain = sheet.lines(&values);
        assert_eq!(plain[0].rank.as_ref().unwrap().name, "Moyen");
        assert_eq!(plain[0].bonus, 0);
    }

    #[test]
    fn totals_count_every_copy() {
        let mut arrow = item("Flèche", ItemCategory::Resource, &[]);
        arrow.weight = Some("0,05".parse().unwrap());
        arrow.value = Some("0,1".parse().unwrap());
        let mut sword = item("Épée", ItemCategory::Weapon, &[]);
        sword.weight = Some("1,5".parse().unwrap());
        let totals = InventoryTotals::of([(&arrow, 20), (&sword, 1)]);
        assert_eq!(totals.weight.to_string(), "2,5");
        assert_eq!(totals.value.to_string(), "2");
        assert_eq!(totals.count, 21);
    }

    #[test]
    fn a_copy_carries_its_rarity_its_quality_and_its_charges() {
        let hand = slot("Main principale", 1);
        let strength = StatId::from_uuid(uuid());
        let rarity = |name: &str, effects: &str, price: &str| Rarity {
            id: RarityId::from_uuid(uuid()),
            name: name.into(),
            color: String::new(),
            effects: effects.parse().unwrap(),
            price: price.parse().unwrap(),
            frequency: 1,
        };
        let rarities = [rarity("Commun", "1", "1"), rarity("Rare", "2", "8")];
        let qualities = [ItemQuality {
            id: QualityId::from_uuid(uuid()),
            name: "Maudit".into(),
            color: "#aa0000".into(),
            description: "Il murmure.".into(),
            effects: "1,5".parse().unwrap(),
            price: "0,5".parse().unwrap(),
            modifiers: Vec::new(),
        }];
        let mut wand = item("Baguette", ItemCategory::Magic, &[&hand]);
        wand.rarity = rarities[0].id;
        wand.value = Some("10".parse().unwrap());
        wand.charges = Some(5);
        wand.modifiers = vec![StatModifier {
            stat: strength,
            ranks: 1,
            value: 0,
        }];
        wand.variants = vec![ItemVariant::new(rarities[1].id)];
        let items = [wand.clone()];
        let rules = ItemRules {
            items: &items,
            rarities: &rarities,
            qualities: &qualities,
        };
        let mut rare = entry(&wand, 1, Some(&hand));
        rare.rarity = Some(rarities[1].id);
        rare.quality = Some(qualities[0].id);
        rare.used = 2;
        assert_eq!(rules.marks((&rare).into()), "Rare, Maudit");
        assert_eq!(rules.marks(wand.id.into()), "");
        let slots = [hand];
        assert!(check_inventory(rules, &slots, &[(&rare).into()]).is_ok());

        // 1 × 2 × 1,5 = 3 rangs ; 10 × 8 × 0,5 = 40.
        let effects = equipment_effects(rules, [(&rare).into()]);
        assert_eq!(effects.stats[0].ranks, 3);
        let stats = [StatDefinition {
            id: strength,
            name: "Force".into(),
            description: String::new(),
            scale: RankScaleId::from_uuid(uuid()),
        }];
        let line = &inventory_lines(rules, &stats, &[], std::slice::from_ref(&rare))[0];
        assert_eq!(line.item.value, Some("40".parse().unwrap()));
        assert_eq!(line.item.charges_left(rare.used), Some(3));
        assert_eq!(line.effects, ["Force +3 rangs"]);
        assert_eq!(line.rarity.as_ref().unwrap().name, "Rare");
        assert_eq!(line.quality.as_ref().unwrap().description, "Il murmure.");
        assert!(
            line.item.variants.is_empty(),
            "les autres raretés restent au MJ"
        );

        // Le joueur range l'exemplaire sans en changer la nature.
        let kept = merge_player_inventory(
            &items,
            std::slice::from_ref(&rare),
            vec![PlayerInventoryEntry {
                id: rare.id,
                quantity: 1,
                note: String::new(),
                slot: None,
            }],
        )
        .unwrap();
        assert_eq!(
            (kept[0].rarity, kept[0].quality, kept[0].used),
            (rare.rarity, rare.quality, 2)
        );

        // Rareté où il n'existe pas, qualité inconnue, trop de charges.
        let mut wrong: InventoryEntryDraft = (&rare).into();
        wrong.rarity = Some(RarityId::from_uuid(uuid()));
        wrong.quality = Some(QualityId::from_uuid(uuid()));
        wrong.used = 6;
        assert_eq!(
            fields(check_inventory(rules, &slots, &[wrong]).unwrap_err()),
            [
                "inventory.0.rarity",
                "inventory.0.quality",
                "inventory.0.used"
            ]
        );
    }

    #[test]
    fn charges_are_bounded() {
        let mut wand = ItemDraft::new(ItemCategory::Magic);
        wand.name = "Baguette".into();
        for (charges, valid) in [
            (None, true),
            (Some(0), false),
            (Some(1000), true),
            (Some(1001), false),
        ] {
            wand.charges = charges;
            assert_eq!(wand.clone().normalized().is_ok(), valid, "{charges:?}");
        }
    }
}
