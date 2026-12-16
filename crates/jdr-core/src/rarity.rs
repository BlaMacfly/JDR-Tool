//! Raretés, variantes et qualités des objets.
//!
//! Une **rareté** n'est pas qu'une étiquette : elle porte deux multiplicateurs,
//! l'un pour les bonus d'un objet, l'autre pour son prix (qui monte plus vite).
//! Les raretés sont celles de la campagne, de la plus courante à la plus rare ;
//! le MJ les nomme, les colore, en ajoute et en retire.
//!
//! Un objet a une rareté de base, celle pour laquelle ses effets et sa valeur
//! sont saisis. Le MJ coche les autres raretés où il existe : chaque
//! **variante** se déduit de l'objet de base ([`ItemDefinition::at`]), sans
//! être un objet de plus au catalogue. Une règle qui demande « une Dague »
//! accepte donc une Dague rare.
//!
//! Une **qualité** (maudit, béni, antique…) appartient à un exemplaire, pas à
//! l'objet ni à sa rareté : une dague commune peut être maudite.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::inventory::{
    ITEM_EFFECTS_MAX, ITEM_NAME_MAX_CHARS, ITEM_TEXT_MAX_CHARS, ItemDefinition, MEASURE_MAX,
    Measure, RANK_SHIFT_MAX, StatModifier, normalize_modifiers,
};
use crate::stats::{INTERNAL_VALUE_MAX, normalize_color};
use crate::validation::{Collector, collapse_spaces};
use crate::{AbilityId, QualityId, RarityId, StatSheet, ValidationErrors};

/// Raretés au plus, dans une campagne.
pub const RARITIES_MAX: usize = 12;
/// Qualités d'exemplaire au plus, dans une campagne.
pub const QUALITIES_MAX: usize = 20;
/// Nom d'une rareté ou d'une qualité.
pub const TAG_NAME_MAX_CHARS: usize = 40;
pub const QUALITY_DESCRIPTION_MAX_CHARS: usize = 500;
/// Plus grand multiplicateur, en centièmes (×1000). Le plus petit est 0,01 :
/// un multiplicateur nul empêcherait de passer d'une rareté à l'autre.
pub const FACTOR_MAX_HUNDREDTHS: u64 = 100_000;

/// Plus grande fréquence d'une rareté.
pub const FREQUENCY_MAX: u32 = 10_000;

/// ×1.
const ONE: Measure = match Measure::from_hundredths(100) {
    Some(one) => one,
    None => Measure::ZERO,
};

fn one() -> Measure {
    ONE
}

/// Une rareté de la campagne.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rarity {
    pub id: RarityId,
    pub name: String,
    /// `#rrggbb`, ou vide.
    pub color: String,
    /// Multiplicateur des bonus d'un objet (jamais de ses malus).
    pub effects: Measure,
    /// Multiplicateur de la valeur d'un objet.
    pub price: Measure,
    /// Poids dans les tirages au sort, par rapport aux autres raretés ; 0 :
    /// n'en sort jamais.
    #[serde(default = "rare")]
    pub frequency: u32,
}

/// Fréquence d'une rareté qui n'en précise pas.
fn rare() -> u32 {
    1
}

/// Rareté saisie par le MJ. Sans identifiant (ou avec un identifiant
/// inconnu), c'est une nouvelle rareté.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RarityDraft {
    #[serde(default)]
    pub id: Option<RarityId>,
    pub name: String,
    #[serde(default)]
    pub color: String,
    #[serde(default = "one")]
    pub effects: Measure,
    #[serde(default = "one")]
    pub price: Measure,
    #[serde(default = "rare")]
    pub frequency: u32,
}

impl From<&Rarity> for RarityDraft {
    fn from(rarity: &Rarity) -> Self {
        Self {
            id: Some(rarity.id),
            name: rarity.name.clone(),
            color: rarity.color.clone(),
            effects: rarity.effects,
            price: rarity.price,
            frequency: rarity.frequency,
        }
    }
}

/// Toutes les raretés de la campagne, de la plus courante à la plus rare.
/// Celles qui manquent sont supprimées : les objets de cette rareté
/// deviennent de la première, leurs variantes disparaissent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RaritiesDraft {
    pub rarities: Vec<RarityDraft>,
}

/// Nom d'une rareté ou d'une qualité : présent, court, unique.
fn check_name(
    errors: &mut Collector,
    field: &str,
    name: &str,
    names: &mut HashSet<String>,
    (missing, twice): (&str, &str),
) -> String {
    let name = collapse_spaces(name);
    if name.is_empty() {
        errors.push(field, missing);
    } else if !names.insert(name.to_lowercase()) {
        errors.push(field, twice);
    }
    errors.max_chars(field, &name, TAG_NAME_MAX_CHARS);
    errors.no_control(field, &name);
    name
}

fn check_color(errors: &mut Collector, field: &str, color: &str) -> String {
    normalize_color(color).unwrap_or_else(|| {
        errors.push(field, "Une couleur au format #rrggbb, ou rien.");
        String::new()
    })
}

fn check_factor(errors: &mut Collector, field: &str, factor: Measure) {
    if !(1..=FACTOR_MAX_HUNDREDTHS).contains(&factor.hundredths()) {
        errors.push(field, "Un multiplicateur de 0,01 à 1000.");
    }
}

impl RaritiesDraft {
    /// Nettoie la saisie et la valide. Les erreurs portent sur `rarities` ou
    /// `rarities.<n>.<champ>`.
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        if self.rarities.is_empty() {
            errors.push("rarities", "Gardez au moins une rareté.");
        }
        if self.rarities.len() > RARITIES_MAX {
            errors.push("rarities", format!("{RARITIES_MAX} raretés au plus."));
        }
        if !self.rarities.is_empty() && self.rarities.iter().all(|r| r.frequency == 0) {
            errors.push(
                "rarities",
                "Donnez une fréquence à au moins une rareté : rien ne sortirait des tirages.",
            );
        }
        let mut names = HashSet::new();
        let mut ids = HashSet::new();
        let rarities = self
            .rarities
            .into_iter()
            .enumerate()
            .map(|(index, rarity)| {
                let field = |part: &str| format!("rarities.{index}.{part}");
                let name = check_name(
                    &mut errors,
                    &field("name"),
                    &rarity.name,
                    &mut names,
                    (
                        "Donnez un nom à cette rareté.",
                        "Deux raretés portent ce nom.",
                    ),
                );
                let color = check_color(&mut errors, &field("color"), &rarity.color);
                check_factor(&mut errors, &field("effects"), rarity.effects);
                check_factor(&mut errors, &field("price"), rarity.price);
                if rarity.frequency > FREQUENCY_MAX {
                    errors.push(&field("frequency"), format!("De 0 à {FREQUENCY_MAX}."));
                }
                RarityDraft {
                    id: rarity.id.filter(|id| ids.insert(*id)),
                    name,
                    color,
                    effects: rarity.effects,
                    price: rarity.price,
                    frequency: rarity.frequency,
                }
            })
            .collect();
        errors.finish()?;
        Ok(Self { rarities })
    }
}

/// Nom, couleur, multiplicateur des bonus et du prix (en centièmes),
/// fréquence : chacune deux fois moins fréquente que la précédente.
const DEFAULT_RARITIES: [(&str, &str, u64, u64, u32); 6] = [
    ("Commun", "#a9a6b6", 100, 100, 32),
    ("Peu commun", "#6fbf8e", 150, 300, 16),
    ("Rare", "#6ea8ff", 200, 800, 8),
    ("Épique", "#b39bff", 250, 2000, 4),
    ("Légendaire", "#e0b35a", 300, 5000, 2),
    ("Unique", "#e2725b", 400, 10_000, 1),
];

/// Les raretés créées avec chaque campagne.
pub fn default_rarities() -> Vec<RarityDraft> {
    DEFAULT_RARITIES
        .iter()
        .map(|&(name, color, effects, price, frequency)| RarityDraft {
            id: None,
            name: name.to_owned(),
            color: color.to_owned(),
            effects: Measure::from_hundredths(effects).unwrap_or(ONE),
            price: Measure::from_hundredths(price).unwrap_or(ONE),
            frequency,
        })
        .collect()
}

/// Qualité d'un exemplaire (maudit, béni, antique…).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemQuality {
    pub id: QualityId,
    pub name: String,
    /// `#rrggbb`, ou vide.
    pub color: String,
    pub description: String,
    /// Multiplicateur des bonus de l'objet (jamais de ses malus).
    pub effects: Measure,
    /// Multiplicateur de sa valeur.
    pub price: Measure,
    /// Effets qu'elle ajoute, tant que l'exemplaire est équipé (le malus d'un
    /// objet maudit).
    pub modifiers: Vec<StatModifier>,
}

/// Qualité saisie par le MJ. Sans identifiant (ou avec un identifiant
/// inconnu), c'est une nouvelle qualité.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QualityDraft {
    #[serde(default)]
    pub id: Option<QualityId>,
    pub name: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "one")]
    pub effects: Measure,
    #[serde(default = "one")]
    pub price: Measure,
    #[serde(default)]
    pub modifiers: Vec<StatModifier>,
}

impl QualityDraft {
    /// Une qualité vide, qui ne change rien.
    pub const fn new() -> Self {
        Self {
            id: None,
            name: String::new(),
            color: String::new(),
            description: String::new(),
            effects: ONE,
            price: ONE,
            modifiers: Vec::new(),
        }
    }
}

impl Default for QualityDraft {
    fn default() -> Self {
        Self::new()
    }
}

impl From<&ItemQuality> for QualityDraft {
    fn from(quality: &ItemQuality) -> Self {
        Self {
            id: Some(quality.id),
            name: quality.name.clone(),
            color: quality.color.clone(),
            description: quality.description.clone(),
            effects: quality.effects,
            price: quality.price,
            modifiers: quality.modifiers.clone(),
        }
    }
}

/// Toutes les qualités de la campagne, dans l'ordre d'affichage. Celles qui
/// manquent sont supprimées : les exemplaires qui les portaient redeviennent
/// ordinaires.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QualitiesDraft {
    pub qualities: Vec<QualityDraft>,
}

impl QualitiesDraft {
    /// Nettoie la saisie et la valide. Les erreurs portent sur `qualities`,
    /// `qualities.<n>.<champ>` ou `qualities.<n>.modifiers.<m>.<champ>`.
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        if self.qualities.len() > QUALITIES_MAX {
            errors.push("qualities", format!("{QUALITIES_MAX} qualités au plus."));
        }
        let mut names = HashSet::new();
        let mut ids = HashSet::new();
        let qualities = self
            .qualities
            .into_iter()
            .enumerate()
            .map(|(index, quality)| {
                let field = |part: &str| format!("qualities.{index}.{part}");
                let name = check_name(
                    &mut errors,
                    &field("name"),
                    &quality.name,
                    &mut names,
                    (
                        "Donnez un nom à cette qualité.",
                        "Deux qualités portent ce nom.",
                    ),
                );
                let color = check_color(&mut errors, &field("color"), &quality.color);
                let description = quality.description.trim().to_owned();
                errors.max_chars(
                    &field("description"),
                    &description,
                    QUALITY_DESCRIPTION_MAX_CHARS,
                );
                check_factor(&mut errors, &field("effects"), quality.effects);
                check_factor(&mut errors, &field("price"), quality.price);
                let mut inner = Collector::default();
                let modifiers = normalize_modifiers(&mut inner, quality.modifiers);
                errors.extend_under(&format!("qualities.{index}"), inner);
                QualityDraft {
                    id: quality.id.filter(|id| ids.insert(*id)),
                    name,
                    color,
                    description,
                    effects: quality.effects,
                    price: quality.price,
                    modifiers,
                }
            })
            .collect();
        errors.finish()?;
        Ok(Self { qualities })
    }

    /// Les statistiques désignées sont celles de la campagne. Les erreurs
    /// portent sur `qualities.<n>.modifiers.<m>.stat`.
    pub fn check_references(&self, sheet: &StatSheet) -> Result<(), ValidationErrors> {
        let mut errors = Collector::default();
        for (index, quality) in self.qualities.iter().enumerate() {
            check_stats(
                &mut errors,
                &format!("qualities.{index}."),
                &quality.modifiers,
                sheet,
            );
        }
        errors.finish()
    }
}

/// Des effets ne désignent que des statistiques de la campagne. Les erreurs
/// portent sur `<prefix>modifiers.<n>.stat`.
pub(crate) fn check_stats(
    errors: &mut Collector,
    prefix: &str,
    modifiers: &[StatModifier],
    sheet: &StatSheet,
) {
    for (index, modifier) in modifiers.iter().enumerate() {
        if sheet.stat(modifier.stat).is_none() {
            errors.push(
                &format!("{prefix}modifiers.{index}.stat"),
                "Cette statistique n'existe plus : choisissez-en une autre.",
            );
        }
    }
}

/// Un objet du catalogue à une autre rareté que la sienne. Tout ce qui n'est
/// pas précisé se déduit de l'objet de base.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemVariant {
    pub rarity: RarityId,
    /// Nom propre à cette rareté ; vide : celui de l'objet.
    #[serde(default)]
    pub name: String,
    /// Valeur fixée ; `None` : calculée.
    #[serde(default)]
    pub value: Option<Measure>,
    /// Effets supplémentaires, en texte.
    #[serde(default)]
    pub effects: String,
    /// Effets sur les statistiques, fixés ; `None` : calculés.
    #[serde(default)]
    pub modifiers: Option<Vec<StatModifier>>,
    /// Capacités conférées en plus de celles de l'objet.
    #[serde(default)]
    pub grants: Vec<AbilityId>,
}

impl ItemVariant {
    /// Une variante entièrement déduite de l'objet de base.
    pub const fn new(rarity: RarityId) -> Self {
        Self {
            rarity,
            name: String::new(),
            value: None,
            effects: String::new(),
            modifiers: None,
            grants: Vec::new(),
        }
    }
}

/// Nettoie et valide les variantes d'un objet : une par rareté, jamais la
/// rareté de base. Les erreurs portent sur `variants.<n>.<champ>`.
pub(crate) fn normalize_variants(
    errors: &mut Collector,
    base: Option<RarityId>,
    variants: Vec<ItemVariant>,
) -> Vec<ItemVariant> {
    let mut seen = HashSet::new();
    variants
        .into_iter()
        .enumerate()
        .filter(|(_, variant)| Some(variant.rarity) != base && seen.insert(variant.rarity))
        .map(|(index, variant)| {
            let field = |part: &str| format!("variants.{index}.{part}");
            let name = collapse_spaces(&variant.name);
            errors.max_chars(&field("name"), &name, ITEM_NAME_MAX_CHARS);
            errors.no_control(&field("name"), &name);
            let effects = variant.effects.trim().to_owned();
            errors.max_chars(&field("effects"), &effects, ITEM_TEXT_MAX_CHARS);
            let modifiers = variant.modifiers.map(|modifiers| {
                let mut inner = Collector::default();
                let modifiers = normalize_modifiers(&mut inner, modifiers);
                errors.extend_under(&format!("variants.{index}"), inner);
                modifiers
            });
            let mut granted = HashSet::new();
            let grants: Vec<AbilityId> = variant
                .grants
                .into_iter()
                .filter(|id| granted.insert(*id))
                .collect();
            if grants.len() > ITEM_EFFECTS_MAX {
                errors.push(
                    &field("grants"),
                    format!("{ITEM_EFFECTS_MAX} capacités conférées au plus."),
                );
            }
            ItemVariant {
                rarity: variant.rarity,
                name,
                value: variant.value,
                effects,
                modifiers,
                grants,
            }
        })
        .collect()
}

/// Produit de multiplicateurs, gardé en fraction : l'arrondi n'a lieu qu'une
/// fois, à la fin.
#[derive(Debug, Clone, Copy)]
struct Ratio {
    num: u128,
    den: u128,
}

impl Ratio {
    const ONE: Self = Self { num: 1, den: 1 };

    fn times(self, factor: Measure) -> Self {
        Self {
            num: self.num * u128::from(factor.hundredths()),
            den: self.den * 100,
        }
    }

    /// Division par un multiplicateur ; sans effet s'il est nul (une base
    /// abîmée ne doit pas faire échouer l'affichage).
    fn over(self, factor: Measure) -> Self {
        if factor.hundredths() == 0 {
            return self;
        }
        Self {
            num: self.num * 100,
            den: self.den * u128::from(factor.hundredths()),
        }
    }

    /// `value × self`, arrondi au plus proche.
    fn of(self, value: u64) -> u64 {
        u64::try_from((u128::from(value) * self.num + self.den / 2) / self.den).unwrap_or(u64::MAX)
    }

    /// Un bonus grandit, un malus reste ce qu'il est.
    fn bonus(self, value: i32, max: i32) -> i32 {
        match u64::try_from(value) {
            Ok(value) if value > 0 => i32::try_from(self.of(value)).unwrap_or(max).min(max),
            _ => value,
        }
    }
}

/// Ajoute des effets à d'autres : ceux de la même statistique se cumulent.
fn combine(modifiers: &mut Vec<StatModifier>, added: &[StatModifier]) {
    for extra in added {
        match modifiers.iter_mut().find(|m| m.stat == extra.stat) {
            Some(modifier) => {
                modifier.ranks =
                    (modifier.ranks + extra.ranks).clamp(-RANK_SHIFT_MAX, RANK_SHIFT_MAX);
                modifier.value = modifier
                    .value
                    .saturating_add(extra.value)
                    .clamp(-INTERNAL_VALUE_MAX, INTERNAL_VALUE_MAX);
            }
            None => modifiers.push(*extra),
        }
    }
    modifiers.retain(|modifier| modifier.ranks != 0 || modifier.value != 0);
}

impl ItemDefinition {
    /// L'objet tel qu'il est à une rareté et avec une qualité : nom, valeur,
    /// effets et capacités de cet exemplaire. Une rareté où il n'existe pas
    /// donne l'objet de base.
    ///
    /// Les bonus et la valeur saisis valent pour la rareté de base ; ils sont
    /// multipliés par le rapport entre les deux raretés. Les malus ne
    /// grandissent pas. Une valeur ou des effets fixés à la main remplacent le
    /// calcul de la rareté, pas celui de la qualité.
    #[must_use]
    pub fn at(
        &self,
        rarities: &[Rarity],
        rarity: Option<RarityId>,
        quality: Option<&ItemQuality>,
    ) -> Self {
        let variant = rarity
            .filter(|rarity| *rarity != self.rarity)
            .and_then(|rarity| self.variants.iter().find(|v| v.rarity == rarity));
        let find = |id: RarityId| rarities.iter().find(|rarity| rarity.id == id);
        let (mut effects, mut price) =
            match variant.and_then(|v| find(v.rarity)).zip(find(self.rarity)) {
                Some((to, from)) => (
                    Ratio::ONE.times(to.effects).over(from.effects),
                    Ratio::ONE.times(to.price).over(from.price),
                ),
                None => (Ratio::ONE, Ratio::ONE),
            };
        let fixed_modifiers = variant.and_then(|v| v.modifiers.as_ref());
        if fixed_modifiers.is_some() {
            effects = Ratio::ONE;
        }
        let fixed_value = variant.and_then(|v| v.value);
        if fixed_value.is_some() {
            price = Ratio::ONE;
        }
        if let Some(quality) = quality {
            effects = effects.times(quality.effects);
            price = price.times(quality.price);
        }
        let mut modifiers: Vec<StatModifier> = fixed_modifiers
            .unwrap_or(&self.modifiers)
            .iter()
            .map(|modifier| StatModifier {
                stat: modifier.stat,
                ranks: effects.bonus(modifier.ranks, RANK_SHIFT_MAX),
                value: effects.bonus(modifier.value, INTERNAL_VALUE_MAX),
            })
            .collect();
        combine(
            &mut modifiers,
            quality.map_or(&[], |quality| quality.modifiers.as_slice()),
        );
        let mut grants = self.grants.clone();
        for ability in variant.iter().flat_map(|v| &v.grants) {
            if !grants.contains(ability) {
                grants.push(*ability);
            }
        }
        let more = variant.map_or("", |v| v.effects.as_str());
        let text = match (self.effects.is_empty(), more.is_empty()) {
            (_, true) => self.effects.clone(),
            (true, false) => more.to_owned(),
            (false, false) => format!("{}\n{more}", self.effects),
        };
        Self {
            rarity: variant.map_or(self.rarity, |v| v.rarity),
            name: variant
                .map(|v| &v.name)
                .filter(|name| !name.is_empty())
                .unwrap_or(&self.name)
                .clone(),
            value: fixed_value.or(self.value).and_then(|value| {
                Measure::from_hundredths(price.of(value.hundredths()).min(MEASURE_MAX * 100))
            }),
            effects: text,
            modifiers,
            grants,
            variants: Vec::new(),
            ..self.clone()
        }
    }

    /// L'objet existe-t-il à cette rareté ?
    pub fn exists_at(&self, rarity: RarityId) -> bool {
        self.rarity == rarity || self.variants.iter().any(|v| v.rarity == rarity)
    }
}

/// Ce qu'un joueur voit d'une rareté ou d'une qualité : jamais les
/// multiplicateurs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemTag {
    pub name: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub description: String,
}

impl From<&Rarity> for ItemTag {
    fn from(rarity: &Rarity) -> Self {
        Self {
            name: rarity.name.clone(),
            color: rarity.color.clone(),
            description: String::new(),
        }
    }
}

impl From<&ItemQuality> for ItemTag {
    fn from(quality: &ItemQuality) -> Self {
        Self {
            name: quality.name.clone(),
            color: quality.color.clone(),
            description: quality.description.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::inventory::ItemCategory;
    use crate::{ItemDraft, ItemId, StatId};

    fn id(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    fn measure(text: &str) -> Measure {
        text.parse().unwrap()
    }

    fn rarities() -> Vec<Rarity> {
        default_rarities()
            .into_iter()
            .enumerate()
            .map(|(index, draft)| Rarity {
                id: RarityId::from_uuid(id(100 + index as u128)),
                name: draft.name,
                color: draft.color,
                effects: draft.effects,
                price: draft.price,
                frequency: draft.frequency,
            })
            .collect()
    }

    fn modifier(stat: u128, ranks: i32, value: i32) -> StatModifier {
        StatModifier {
            stat: StatId::from_uuid(id(stat)),
            ranks,
            value,
        }
    }

    /// Une dague commune, Force +1 (valeur +10), Agilité −1, 10 pièces, qui
    /// existe aussi rare et légendaire.
    fn dagger(rarities: &[Rarity]) -> ItemDefinition {
        let mut draft = ItemDraft::new(ItemCategory::Weapon);
        draft.name = "Dague".into();
        draft.rarity = Some(rarities[0].id);
        draft.value = Some(measure("10"));
        draft.effects = "Discrète.".into();
        draft.modifiers = vec![modifier(1, 1, 10), modifier(2, -1, 0)];
        draft.variants = vec![
            ItemVariant::new(rarities[2].id),
            ItemVariant {
                name: "Croc du Corbeau".into(),
                value: Some(measure("999,5")),
                effects: "Murmure la nuit.".into(),
                modifiers: Some(vec![modifier(1, 4, 0)]),
                grants: vec![AbilityId::from_uuid(id(50))],
                ..ItemVariant::new(rarities[4].id)
            },
        ];
        draft
            .normalized()
            .unwrap()
            .into_definition(ItemId::from_uuid(id(9)), None, rarities[0].id)
    }

    #[test]
    fn a_variant_follows_its_base_item() {
        let rarities = rarities();
        let dagger = dagger(&rarities);
        let rare = dagger.at(&rarities, Some(rarities[2].id), None);
        assert_eq!(rare.name, "Dague");
        assert_eq!(rare.rarity, rarities[2].id);
        // Bonus ×2, prix ×8 ; le malus ne grandit pas.
        assert_eq!(rare.modifiers, [modifier(1, 2, 20), modifier(2, -1, 0)]);
        assert_eq!(rare.value, Some(measure("80")));
        assert!(rare.variants.is_empty());

        // La base changée, la variante suit.
        let mut stronger = dagger.clone();
        stronger.modifiers[0].ranks = 3;
        let rare = stronger.at(&rarities, Some(rarities[2].id), None);
        assert_eq!(rare.modifiers[0].ranks, 6);
        // Jamais au-delà des bornes d'un effet.
        stronger.modifiers[0].ranks = 9;
        let rare = stronger.at(&rarities, Some(rarities[2].id), None);
        assert_eq!(rare.modifiers[0].ranks, RANK_SHIFT_MAX);

        // À sa rareté de base, ou à une rareté où il n'existe pas : lui-même.
        for same in [None, Some(rarities[0].id), Some(rarities[3].id)] {
            let base = dagger.at(&rarities, same, None);
            assert_eq!(base.modifiers, dagger.modifiers);
            assert_eq!(base.value, dagger.value);
            assert_eq!(base.rarity, dagger.rarity);
        }
        assert!(dagger.exists_at(rarities[4].id));
        assert!(!dagger.exists_at(rarities[3].id));
    }

    #[test]
    fn effects_are_those_of_the_base_rarity() {
        // Un objet saisi comme « Rare » (×2, prix ×8) et décliné en commun.
        let rarities = rarities();
        let mut dagger = dagger(&rarities);
        dagger.rarity = rarities[2].id;
        dagger.variants = vec![ItemVariant::new(rarities[0].id)];
        dagger.modifiers = vec![modifier(1, 4, 0), modifier(3, 1, 0)];
        let common = dagger.at(&rarities, Some(rarities[0].id), None);
        // 4 / 2 = 2 ; 1 / 2 s'arrondit à 1 (au plus proche, vers le haut).
        assert_eq!(common.modifiers, [modifier(1, 2, 0), modifier(3, 1, 0)]);
        assert_eq!(common.value, Some(measure("1,25")));
    }

    #[test]
    fn what_the_game_master_sets_by_hand_wins() {
        let rarities = rarities();
        let legend = dagger(&rarities).at(&rarities, Some(rarities[4].id), None);
        assert_eq!(legend.name, "Croc du Corbeau");
        assert_eq!(legend.value, Some(measure("999,5")));
        assert_eq!(legend.modifiers, [modifier(1, 4, 0)]);
        assert_eq!(legend.effects, "Discrète.\nMurmure la nuit.");
        assert_eq!(legend.grants.len(), 1);
    }

    #[test]
    fn a_quality_belongs_to_one_copy() {
        let rarities = rarities();
        let dagger = dagger(&rarities);
        let cursed = ItemQuality {
            id: QualityId::from_uuid(id(70)),
            name: "Maudit".into(),
            color: String::new(),
            description: String::new(),
            effects: measure("2"),
            price: measure("0,5"),
            modifiers: vec![modifier(2, -2, 0), modifier(4, -1, 0)],
        };
        // Une dague commune maudite : le bonus double, les malus s'ajoutent.
        let common = dagger.at(&rarities, None, Some(&cursed));
        assert_eq!(
            common.modifiers,
            [modifier(1, 2, 20), modifier(2, -3, 0), modifier(4, -1, 0)]
        );
        assert_eq!(common.value, Some(measure("5")));
        assert_eq!(common.rarity, rarities[0].id);
        // Elle s'applique aussi à ce qui est fixé à la main.
        let legend = dagger.at(&rarities, Some(rarities[4].id), Some(&cursed));
        assert_eq!(legend.modifiers[0], modifier(1, 8, 0));
        assert_eq!(legend.value, Some(measure("499,75")));
        // Un effet annulé disparaît.
        let mut light = cursed;
        light.effects = measure("1");
        light.modifiers = vec![modifier(1, -1, -10)];
        assert_eq!(
            dagger.at(&rarities, None, Some(&light)).modifiers,
            [modifier(2, -1, 0)]
        );
    }

    #[test]
    fn huge_prices_stay_within_bounds() {
        let rarities = rarities();
        let mut dagger = dagger(&rarities);
        dagger.value = Measure::from_hundredths(MEASURE_MAX * 100);
        let rare = dagger.at(&rarities, Some(rarities[2].id), None);
        assert_eq!(rare.value, dagger.value);
    }

    fn fields(error: ValidationErrors) -> Vec<String> {
        error.fields.into_iter().map(|f| f.field).collect()
    }

    #[test]
    fn rarities_are_named_once_and_multiply() {
        let draft = RaritiesDraft {
            rarities: default_rarities(),
        }
        .normalized()
        .unwrap();
        assert_eq!(draft.rarities.len(), 6);
        assert_eq!(draft.rarities[2].price, measure("8"));

        let mut bad = default_rarities();
        bad[1].name = " commun ".into();
        bad[2].name = " ".into();
        bad[2].color = "rouge".into();
        bad[3].effects = Measure::ZERO;
        bad[4].price = measure("1000,01");
        assert_eq!(
            fields(RaritiesDraft { rarities: bad }.normalized().unwrap_err()),
            [
                "rarities.1.name",
                "rarities.2.name",
                "rarities.2.color",
                "rarities.3.effects",
                "rarities.4.price"
            ]
        );
        let none = RaritiesDraft {
            rarities: Vec::new(),
        };
        assert_eq!(fields(none.normalized().unwrap_err()), ["rarities"]);
        // Une rareté peut ne jamais sortir des tirages, pas toutes.
        let mut never = default_rarities();
        never[5].frequency = 0;
        let draft = RaritiesDraft {
            rarities: never.clone(),
        };
        assert_eq!(draft.normalized().unwrap().rarities[5].frequency, 0);
        never[0].frequency = FREQUENCY_MAX + 1;
        let draft = RaritiesDraft {
            rarities: never.clone(),
        };
        assert_eq!(
            fields(draft.normalized().unwrap_err()),
            ["rarities.0.frequency"]
        );
        for rarity in &mut never {
            rarity.frequency = 0;
        }
        let draft = RaritiesDraft { rarities: never };
        assert_eq!(fields(draft.normalized().unwrap_err()), ["rarities"]);
        let crowd = (0..=RARITIES_MAX)
            .map(|n| RarityDraft {
                name: format!("Rareté {n}"),
                ..default_rarities()[0].clone()
            })
            .collect();
        assert_eq!(
            fields(RaritiesDraft { rarities: crowd }.normalized().unwrap_err()),
            ["rarities"]
        );
    }

    #[test]
    fn qualities_are_checked_with_their_effects() {
        let mut cursed = QualityDraft::new();
        cursed.name = "Maudit".into();
        cursed.modifiers = vec![modifier(1, -1, 0)];
        let draft = QualitiesDraft {
            qualities: vec![cursed.clone()],
        }
        .normalized()
        .unwrap();
        assert_eq!(
            fields(draft.check_references(&StatSheet::default()).unwrap_err()),
            ["qualities.0.modifiers.0.stat"]
        );
        let mut bad = cursed.clone();
        bad.modifiers = vec![modifier(1, 11, 0), modifier(2, 0, 0)];
        let both = QualitiesDraft {
            qualities: vec![cursed, bad],
        };
        assert_eq!(
            fields(both.normalized().unwrap_err()),
            [
                "qualities.1.name",
                "qualities.1.modifiers.0.ranks",
                "qualities.1.modifiers.1.ranks"
            ]
        );
    }

    #[test]
    fn a_variant_exists_once_per_rarity() {
        let rarities = rarities();
        let mut draft = ItemDraft::new(ItemCategory::Weapon);
        draft.name = "Dague".into();
        draft.rarity = Some(rarities[0].id);
        draft.variants = vec![
            ItemVariant::new(rarities[0].id),
            ItemVariant::new(rarities[1].id),
            ItemVariant {
                name: "Doublon".into(),
                ..ItemVariant::new(rarities[1].id)
            },
        ];
        let normalized = draft.clone().normalized().unwrap();
        assert_eq!(normalized.variants, [ItemVariant::new(rarities[1].id)]);

        draft.variants = vec![ItemVariant {
            name: "x".repeat(ITEM_NAME_MAX_CHARS + 1),
            modifiers: Some(vec![modifier(1, 0, 0)]),
            ..ItemVariant::new(rarities[1].id)
        }];
        assert_eq!(
            fields(draft.normalized().unwrap_err()),
            ["variants.0.name", "variants.0.modifiers.0.ranks"]
        );
    }
}
