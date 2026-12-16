//! Monnaie et marchands.
//!
//! Les **monnaies** sont celles de la campagne. Chaque pièce vaut un certain
//! nombre d'unités, les mêmes que la valeur des objets : avec une pièce d'or à
//! 1 et une pièce d'argent à 0,1, un objet de valeur 12,5 coûte douze pièces
//! d'or et cinq d'argent. Une monnaie sans valeur reste hors du change (des
//! jetons de guilde) : on la possède, aucun marchand ne l'accepte.
//!
//! Chaque personnage a une **bourse** ([`Purse`]). Payer rend la monnaie, ne
//! crée ni ne détruit rien ; sans les fonds, rien ne bouge.
//!
//! Un **étal** ([`Stall`]) appartient à un PNJ. Son catalogue dit ce qu'il peut
//! vendre, son stock ce qu'il vend maintenant : le réassort le tire au sort en
//! deux temps, la rareté puis l'objet ([`draw_stock`]), pour que les
//! fréquences soient respectées quel que soit le contenu du catalogue.
//!
//! Les règles viennent en bonne partie du projet de RemKiller. Les prix sont
//! calculés ici, par le serveur comme par l'interface ; seul le serveur fait
//! foi.

use std::collections::{BTreeMap, HashSet};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::inventory::{
    INVENTORY_MAX, ITEMS_MAX, InventoryEntry, ItemCategory, ItemDefinition, ItemPick, ItemRules,
    Measure, QUANTITY_MAX,
};
use crate::validation::{Collector, collapse_spaces};
use crate::{CharacterId, CurrencyId, ItemId, QualityId, RarityId, StockId, ValidationErrors};

/// Monnaies au plus, dans une campagne.
pub const CURRENCIES_MAX: usize = 10;
pub const CURRENCY_NAME_MAX_CHARS: usize = 40;
/// Abréviation d'une monnaie (« po »).
pub const CURRENCY_SYMBOL_MAX_CHARS: usize = 6;
/// Plus grande valeur d'une pièce, en unités.
pub const CURRENCY_VALUE_MAX: u64 = 1_000_000;
/// Pièces d'une même monnaie au plus dans une bourse.
pub const COINS_MAX: u64 = 1_000_000_000;
/// Objets différents tirés au plus à chaque réassort.
pub const STALL_SLOTS_MAX: u32 = 50;
/// Lots au plus sur un étal.
pub const STOCK_MAX: usize = 100;
/// Exemplaires tirés au plus d'un même objet, à chaque réassort.
pub const OFFER_QUANTITY_MAX: u32 = 1000;
/// Ajustement des prix d'un étal, en pour cent.
pub const ADJUSTMENT_MIN: i32 = -90;
pub const ADJUSTMENT_MAX: i32 = 1000;
/// Part de la valeur d'un objet qu'un marchand paie au plus, en pour cent.
pub const BUY_PERCENT_MAX: u32 = 200;

/// Une monnaie de la campagne.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Currency {
    pub id: CurrencyId,
    /// « Pièce d'or ».
    pub name: String,
    /// « po ».
    pub symbol: String,
    /// Ce que vaut une pièce, dans l'unité de la valeur des objets ; `None` :
    /// hors du change.
    pub value: Option<Measure>,
}

/// Monnaie saisie par le MJ. Sans identifiant (ou avec un identifiant
/// inconnu), c'est une nouvelle monnaie.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CurrencyDraft {
    #[serde(default)]
    pub id: Option<CurrencyId>,
    pub name: String,
    pub symbol: String,
    #[serde(default)]
    pub value: Option<Measure>,
}

impl From<&Currency> for CurrencyDraft {
    fn from(currency: &Currency) -> Self {
        Self {
            id: Some(currency.id),
            name: currency.name.clone(),
            symbol: currency.symbol.clone(),
            value: currency.value,
        }
    }
}

/// Toutes les monnaies de la campagne, dans l'ordre d'affichage. Celles qui
/// manquent sont supprimées, avec les pièces que les personnages en avaient.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CurrenciesDraft {
    pub currencies: Vec<CurrencyDraft>,
}

impl CurrenciesDraft {
    /// Nettoie la saisie et la valide. Les erreurs portent sur `currencies` ou
    /// `currencies.<n>.<champ>`.
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        if self.currencies.len() > CURRENCIES_MAX {
            errors.push("currencies", format!("{CURRENCIES_MAX} monnaies au plus."));
        }
        let smallest = self
            .currencies
            .iter()
            .filter_map(|currency| currency.value)
            .filter(|value| *value != Measure::ZERO)
            .min();
        let mut names = HashSet::new();
        let mut symbols = HashSet::new();
        let mut ids = HashSet::new();
        let currencies = self
            .currencies
            .into_iter()
            .enumerate()
            .map(|(index, currency)| {
                let field = |part: &str| format!("currencies.{index}.{part}");
                let name = collapse_spaces(&currency.name);
                if name.is_empty() {
                    errors.push(&field("name"), "Donnez un nom à cette monnaie.");
                } else if !names.insert(name.to_lowercase()) {
                    errors.push(&field("name"), "Deux monnaies portent ce nom.");
                }
                errors.max_chars(&field("name"), &name, CURRENCY_NAME_MAX_CHARS);
                errors.no_control(&field("name"), &name);
                let symbol = collapse_spaces(&currency.symbol);
                if symbol.is_empty() {
                    errors.push(&field("symbol"), "Donnez-lui une abréviation.");
                } else if !symbols.insert(symbol.to_lowercase()) {
                    errors.push(&field("symbol"), "Deux monnaies ont cette abréviation.");
                }
                errors.max_chars(&field("symbol"), &symbol, CURRENCY_SYMBOL_MAX_CHARS);
                errors.no_control(&field("symbol"), &symbol);
                if let Some(value) = currency.value {
                    let hundredths = value.hundredths();
                    if hundredths == 0 {
                        errors.push(
                            &field("value"),
                            "Une pièce vaut au moins 0,01 ; laissez vide pour la garder hors du \
                             change.",
                        );
                    } else if hundredths > CURRENCY_VALUE_MAX * 100 {
                        errors.push(&field("value"), "1 000 000 au plus.");
                    } else if let Some(smallest) = smallest
                        && !hundredths.is_multiple_of(smallest.hundredths())
                    {
                        errors.push(
                            &field("value"),
                            format!(
                                "Un multiple de la plus petite pièce ({smallest}) : sans cela, \
                                 un marchand ne pourrait pas rendre la monnaie."
                            ),
                        );
                    }
                }
                CurrencyDraft {
                    id: currency.id.filter(|id| ids.insert(*id)),
                    name,
                    symbol,
                    value: currency.value,
                }
            })
            .collect();
        errors.finish()?;
        Ok(Self { currencies })
    }
}

/// Nom, abréviation, valeur en centièmes.
const DEFAULT_CURRENCIES: [(&str, &str, u64); 3] = [
    ("Pièce d'or", "po", 100),
    ("Pièce d'argent", "pa", 10),
    ("Pièce de cuivre", "pc", 1),
];

/// Les monnaies créées avec chaque campagne.
pub fn default_currencies() -> Vec<CurrencyDraft> {
    DEFAULT_CURRENCIES
        .iter()
        .map(|&(name, symbol, value)| CurrencyDraft {
            id: None,
            name: name.to_owned(),
            symbol: symbol.to_owned(),
            value: Measure::from_hundredths(value),
        })
        .collect()
}

/// Les monnaies du change, de la plus grosse pièce à la plus petite.
#[derive(Debug, Clone)]
pub struct Coinage<'a> {
    /// Valeur en centièmes.
    coins: Vec<(&'a Currency, u64)>,
}

impl<'a> Coinage<'a> {
    /// `None` si aucune monnaie de la campagne ne participe au change : il n'y
    /// a alors pas de commerce.
    pub fn of(currencies: &'a [Currency]) -> Option<Self> {
        let mut coins: Vec<_> = currencies
            .iter()
            .filter_map(|currency| {
                let value = currency.value?.hundredths();
                (value > 0).then_some((currency, value))
            })
            .collect();
        coins.sort_by_key(|coin| std::cmp::Reverse(coin.1));
        (!coins.is_empty()).then_some(Self { coins })
    }

    /// Valeur de la plus petite pièce, en centièmes.
    fn smallest(&self) -> u64 {
        self.coins.last().map_or(1, |(_, value)| *value)
    }

    /// `amount / divisor` centièmes, arrondi à une somme qui se paie.
    fn payable(&self, amount: u128, divisor: u128, up: bool) -> Option<Measure> {
        let smallest = u128::from(self.smallest());
        let unit = divisor.checked_mul(smallest)?;
        let coins = if up {
            amount.div_ceil(unit)
        } else {
            amount / unit
        };
        Measure::from_hundredths(u64::try_from(coins.checked_mul(smallest)?).ok()?)
    }

    /// Une somme en pièces, les plus grosses d'abord. Le reste plus petit que
    /// la plus petite pièce est ignoré.
    fn split(&self, amount: u64) -> Vec<(&'a Currency, u64)> {
        let mut left = amount;
        self.coins
            .iter()
            .filter_map(|(currency, value)| {
                let count = left / value;
                left %= value;
                (count > 0).then_some((*currency, count))
            })
            .collect()
    }

    /// « 1 po 3 pa ».
    pub fn format(&self, amount: Measure) -> String {
        let parts = self.split(amount.hundredths());
        if parts.is_empty() {
            let symbol = self.coins.last().map_or("", |(c, _)| c.symbol.as_str());
            return format!("0 {symbol}");
        }
        parts
            .iter()
            .map(|(currency, count)| format!("{} {}", grouped(*count), currency.symbol))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// « 12 500 ».
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::with_capacity(digits.len() + digits.len() / 3 * 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push('\u{202F}');
        }
        text.push(digit);
    }
    text
}

/// Les pièces d'un personnage, par monnaie. Une monnaie absente compte pour
/// zéro.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Purse(BTreeMap<CurrencyId, u64>);

impl Purse {
    pub fn coins(&self, currency: CurrencyId) -> u64 {
        self.0.get(&currency).copied().unwrap_or(0)
    }

    pub fn set(&mut self, currency: CurrencyId, coins: u64) {
        if coins == 0 {
            self.0.remove(&currency);
        } else {
            self.0.insert(currency, coins);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.values().all(|coins| *coins == 0)
    }

    pub fn iter(&self) -> impl Iterator<Item = (CurrencyId, u64)> + '_ {
        self.0.iter().map(|(id, coins)| (*id, *coins))
    }

    /// Ne garde que des monnaies de la campagne, en nombre raisonnable. Les
    /// erreurs portent sur `purse`.
    pub fn checked(self, currencies: &[Currency]) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        let mut purse = Self::default();
        for (id, coins) in self.0 {
            if !currencies.iter().any(|currency| currency.id == id) {
                errors.push(
                    "purse",
                    "Une de ces monnaies n'existe plus : rechargez la page.",
                );
            }
            if coins > COINS_MAX {
                errors.push("purse", "1 000 000 000 de pièces au plus par monnaie.");
            }
            purse.set(id, coins);
        }
        errors.finish()?;
        Ok(purse)
    }

    /// Ce que valent les pièces du change, en centièmes.
    fn worth(&self, coinage: &Coinage<'_>) -> u128 {
        coinage
            .coins
            .iter()
            .map(|(currency, value)| u128::from(self.coins(currency.id)) * u128::from(*value))
            .sum()
    }

    /// Y a-t-il de quoi payer `price` ?
    pub fn affords(&self, coinage: &Coinage<'_>, price: Measure) -> bool {
        self.worth(coinage) >= u128::from(price.hundredths())
    }

    /// Ajoute des pièces ; refusé si la bourse déborde.
    pub fn add(&mut self, other: &Self) -> Result<(), TradeRefusal> {
        let mut next = self.clone();
        for (id, coins) in other.iter() {
            let total = next.coins(id).saturating_add(coins);
            if total > COINS_MAX {
                return Err(TradeRefusal::PurseFull);
            }
            next.set(id, total);
        }
        *self = next;
        Ok(())
    }

    /// Reçoit une somme, en pièces aussi grosses que possible.
    pub fn receive(&mut self, coinage: &Coinage<'_>, amount: Measure) -> Result<(), TradeRefusal> {
        let mut coins = Self::default();
        for (currency, count) in coinage.split(amount.hundredths()) {
            coins.set(currency.id, count);
        }
        self.add(&coins)
    }

    /// Paie `price` : d'abord les plus grosses pièces qui tiennent dans le
    /// prix ; s'il reste à payer, la plus petite pièce suffisante est changée
    /// et la monnaie rendue. En cas de refus, la bourse n'a pas bougé.
    pub fn pay(&mut self, coinage: &Coinage<'_>, price: Measure) -> Result<(), TradeRefusal> {
        let price = price.hundredths();
        if self.worth(coinage) < u128::from(price) {
            return Err(TradeRefusal::NotEnough);
        }
        let mut next = self.clone();
        let mut left = price;
        for (currency, value) in &coinage.coins {
            let owned = next.coins(currency.id);
            let spent = owned.min(left / value);
            next.set(currency.id, owned - spent);
            left -= spent * value;
        }
        if left > 0 {
            // Toute pièce encore là vaut plus que le reste à payer.
            let (currency, value) = coinage
                .coins
                .iter()
                .rev()
                .find(|(currency, value)| *value > left && next.coins(currency.id) > 0)
                .ok_or(TradeRefusal::NotEnough)?;
            next.set(currency.id, next.coins(currency.id) - 1);
            let change = Measure::from_hundredths(value - left).ok_or(TradeRefusal::TooMuch)?;
            next.receive(coinage, change)?;
        }
        *self = next;
        Ok(())
    }

    /// « 12 po 5 pa », dans l'ordre des monnaies ; vide si la bourse l'est.
    pub fn describe(&self, currencies: &[Currency]) -> String {
        currencies
            .iter()
            .filter_map(|currency| {
                let coins = self.coins(currency.id);
                (coins > 0).then(|| format!("{} {}", grouped(coins), currency.symbol))
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

impl FromIterator<(CurrencyId, u64)> for Purse {
    fn from_iter<T: IntoIterator<Item = (CurrencyId, u64)>>(iter: T) -> Self {
        let mut purse = Self::default();
        for (id, coins) in iter {
            purse.set(id, purse.coins(id).saturating_add(coins).min(COINS_MAX));
        }
        purse
    }
}

/// Des pièces venues d'une autre campagne ou d'un pack, dans les monnaies
/// d'ici : celles de même nom sont gardées, les autres changées à leur valeur
/// (arrondie à la plus petite pièce). Celles qui ne se changent pas sont
/// perdues.
pub fn convert_coins<'a>(
    coins: impl IntoIterator<Item = (&'a str, Option<Measure>, u64)>,
    currencies: &[Currency],
) -> Purse {
    let mut kept = Vec::new();
    let mut changed: u128 = 0;
    for (name, value, count) in coins {
        let name = name.to_lowercase();
        match currencies
            .iter()
            .find(|currency| currency.name.to_lowercase() == name)
        {
            Some(currency) => kept.push((currency.id, count)),
            None => {
                changed += u128::from(value.unwrap_or_default().hundredths()) * u128::from(count);
            }
        }
    }
    let mut purse: Purse = kept.into_iter().collect();
    if let Some(coinage) = Coinage::of(currencies) {
        for (currency, count) in coinage.split(u64::try_from(changed).unwrap_or(u64::MAX)) {
            let total = purse.coins(currency.id).saturating_add(count);
            purse.set(currency.id, total.min(COINS_MAX));
        }
    }
    purse
}

/// Pourquoi une affaire ne se fait pas.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TradeRefusal {
    #[error("Il n'y a pas assez d'argent dans la bourse.")]
    NotEnough,
    #[error("La bourse ne peut pas contenir autant de pièces.")]
    PurseFull,
    #[error("Cette somme est trop grande : réduisez la quantité.")]
    TooMuch,
    #[error("Aucune monnaie de la campagne ne permet de faire affaire.")]
    NoCurrency,
    #[error("Cet objet n'est plus sur l'étal.")]
    Gone,
    #[error("Cet objet n'a pas de prix : il ne se vend pas.")]
    Unpriced,
    #[error("Il n'en reste pas autant sur l'étal.")]
    NotInStock,
    #[error("Cet objet est déjà réservé.")]
    Reserved,
    #[error("Ce marchand ne réserve pas d'objets.")]
    NoReservation,
    #[error("Cet objet n'est pas réservé.")]
    NotReserved,
    #[error("L'étal est plein.")]
    StallFull,
    #[error("Ce marchand ne rachète rien.")]
    BuysNothing,
    #[error("Ce marchand ne rachète pas ce genre d'objet.")]
    WrongCategory,
    #[error("Cet objet n'est plus dans l'inventaire : rechargez la page.")]
    NotCarried,
    #[error("Cet objet est équipé : rangez-le d'abord dans le sac.")]
    Equipped,
    #[error("Un objet de quête ne se vend pas.")]
    Quest,
    #[error("Le personnage n'en a pas autant.")]
    NotSoMany,
    #[error("Ce marchand n'en donnerait rien.")]
    Worthless,
    #[error("L'inventaire est plein ({INVENTORY_MAX} objets) : faites-y de la place d'abord.")]
    InventoryFull,
    #[error("Le prix vient de changer : vérifiez-le avant de recommencer.")]
    PriceChanged,
}

/// Un objet que l'étal peut proposer, et combien d'exemplaires au plus à la
/// fois.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StallOffer {
    pub item: ItemId,
    #[serde(default = "one")]
    pub max_quantity: u32,
}

fn one() -> u32 {
    1
}

/// Réglages de l'étal d'un PNJ, tels que le MJ les saisit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StallSettings {
    /// Les joueurs y font affaire (si le PNJ leur est connu).
    pub open: bool,
    /// Objets différents tirés à chaque réassort.
    pub slots: u32,
    /// Ajustement des prix de vente, en pour cent.
    pub adjustment: i32,
    /// Rien de plus rare ; `None` : pas de plafond.
    pub max_rarity: Option<RarityId>,
    /// Le marchand rachète des objets.
    pub buys: bool,
    /// Part de la valeur qu'il en donne, en pour cent.
    pub buy_percent: u32,
    /// Catégories qu'il rachète ; vide : toutes.
    pub buy_categories: Vec<ItemCategory>,
    /// Ce qu'il rachète rejoint l'étal.
    pub resells: bool,
    /// Les joueurs peuvent réserver un objet.
    pub reserves: bool,
    /// Acompte, en pour cent du prix.
    pub deposit_percent: u32,
    /// Son catalogue, sans doublon.
    pub offers: Vec<StallOffer>,
}

impl Default for StallSettings {
    fn default() -> Self {
        Self {
            open: false,
            slots: 6,
            adjustment: 0,
            max_rarity: None,
            buys: true,
            buy_percent: 50,
            buy_categories: Vec::new(),
            resells: true,
            reserves: true,
            deposit_percent: 10,
            offers: Vec::new(),
        }
    }
}

impl StallSettings {
    /// Valide les réglages ; les objets et la rareté doivent être de la
    /// campagne. Les erreurs portent sur le nom du champ ou sur
    /// `offers.<n>.max_quantity`.
    pub fn checked(self, rules: ItemRules<'_>) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        if !(1..=STALL_SLOTS_MAX).contains(&self.slots) {
            errors.push("slots", format!("De 1 à {STALL_SLOTS_MAX} objets."));
        }
        if !(ADJUSTMENT_MIN..=ADJUSTMENT_MAX).contains(&self.adjustment) {
            errors.push("adjustment", "De −90 à +1000 %.");
        }
        if !(1..=BUY_PERCENT_MAX).contains(&self.buy_percent) {
            errors.push("buy_percent", format!("De 1 à {BUY_PERCENT_MAX} %."));
        }
        if self.deposit_percent > 100 {
            errors.push("deposit_percent", "De 0 à 100 %.");
        }
        if self
            .max_rarity
            .is_some_and(|rarity| rules.rarity(rarity).is_none())
        {
            errors.push(
                "max_rarity",
                "Cette rareté n'existe plus : rechargez la page.",
            );
        }
        if self.offers.len() > ITEMS_MAX {
            errors.push("offers", format!("{ITEMS_MAX} objets au plus."));
        }
        let mut seen = HashSet::new();
        let mut offers = Vec::with_capacity(self.offers.len());
        for (index, offer) in self.offers.into_iter().enumerate() {
            let Some(item) = rules.item(offer.item) else {
                errors.push(
                    "offers",
                    "Un de ces objets n'existe plus : rechargez la page.",
                );
                continue;
            };
            if !(1..=OFFER_QUANTITY_MAX).contains(&offer.max_quantity) {
                errors.push(
                    &format!("offers.{index}.max_quantity"),
                    format!(
                        "« {} » : de 1 à {OFFER_QUANTITY_MAX} exemplaires.",
                        item.name
                    ),
                );
            }
            if seen.insert(offer.item) {
                offers.push(offer);
            }
        }
        let mut buy_categories = self.buy_categories;
        buy_categories.sort_unstable();
        buy_categories.dedup();
        errors.finish()?;
        Ok(Self {
            buy_categories,
            offers,
            ..self
        })
    }

    /// Prix de vente d'un exemplaire, arrondi au supérieur ; `None` si
    /// l'objet n'a pas de valeur.
    pub fn sale_price(&self, coinage: &Coinage<'_>, item: &ItemDefinition) -> Option<Measure> {
        let value = item.value.filter(|value| *value != Measure::ZERO)?;
        let percent = u128::try_from(100 + self.adjustment.max(ADJUSTMENT_MIN)).ok()?;
        coinage.payable(u128::from(value.hundredths()) * percent, 100, true)
    }

    /// Acompte pour réserver un objet de ce prix : arrondi au supérieur, une
    /// pièce au moins, sauf si le marchand n'en demande pas.
    pub fn deposit(&self, coinage: &Coinage<'_>, price: Measure) -> Measure {
        coinage
            .payable(
                u128::from(price.hundredths()) * u128::from(self.deposit_percent),
                100,
                true,
            )
            .unwrap_or(price)
            .min(price)
    }

    /// Ce que le marchand rachète ; `None` : rien.
    pub fn buyback(&self) -> Option<Buyback> {
        self.buys.then(|| Buyback {
            percent: self.buy_percent,
            categories: self.buy_categories.clone(),
        })
    }

    /// Ce que le marchand donne de `quantity` exemplaires portés par un
    /// personnage.
    pub fn quote_sale(
        &self,
        rules: ItemRules<'_>,
        coinage: &Coinage<'_>,
        entry: &InventoryEntry,
        quantity: u32,
    ) -> Result<Measure, TradeRefusal> {
        let buyback = self.buyback().ok_or(TradeRefusal::BuysNothing)?;
        let item = rules
            .resolve(entry.into())
            .ok_or(TradeRefusal::NotCarried)?;
        buyback.quote(coinage, &item, entry, quantity)
    }
}

/// Conditions de rachat d'un marchand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Buyback {
    /// Part de la valeur qu'il donne, en pour cent.
    pub percent: u32,
    /// Catégories rachetées ; vide : toutes.
    #[serde(default)]
    pub categories: Vec<ItemCategory>,
}

impl Buyback {
    /// Ce qu'il donne de `quantity` exemplaires de `item` (rareté et qualité
    /// comprises), arrondi à l'inférieur. Un objet entamé vaut la part des
    /// charges qui lui restent. L'ajustement des prix ne joue pas ici.
    pub fn quote(
        &self,
        coinage: &Coinage<'_>,
        item: &ItemDefinition,
        entry: &InventoryEntry,
        quantity: u32,
    ) -> Result<Measure, TradeRefusal> {
        if item.category == ItemCategory::Quest {
            return Err(TradeRefusal::Quest);
        }
        if !self.categories.is_empty() && !self.categories.contains(&item.category) {
            return Err(TradeRefusal::WrongCategory);
        }
        if entry.slot.is_some() {
            return Err(TradeRefusal::Equipped);
        }
        if quantity == 0 || quantity > entry.quantity {
            return Err(TradeRefusal::NotSoMany);
        }
        let value = item
            .value
            .filter(|value| *value != Measure::ZERO)
            .ok_or(TradeRefusal::Unpriced)?;
        let (left, charges) = match item.charges {
            Some(charges) => (charges.saturating_sub(entry.used), charges.max(1)),
            None => (1, 1),
        };
        let amount = u128::from(value.hundredths())
            * u128::from(quantity)
            * u128::from(left)
            * u128::from(self.percent);
        let gain = coinage
            .payable(amount, 100 * u128::from(charges), false)
            .ok_or(TradeRefusal::TooMuch)?;
        if gain == Measure::ZERO {
            return Err(TradeRefusal::Worthless);
        }
        Ok(gain)
    }
}

/// Pour qui un exemplaire est mis de côté.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reservation {
    pub character: CharacterId,
    /// Acompte versé, déduit du prix à l'achat.
    #[serde(default)]
    pub deposit: Measure,
}

/// Un lot sur l'étal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StockLine {
    pub id: StockId,
    pub item: ItemId,
    /// Rareté de ces exemplaires ; `None` : celle de l'objet.
    #[serde(default)]
    pub rarity: Option<RarityId>,
    #[serde(default)]
    pub quality: Option<QualityId>,
    pub quantity: u32,
    /// Un lot réservé ne compte qu'un exemplaire.
    #[serde(default)]
    pub reserved: Option<Reservation>,
}

impl From<&StockLine> for ItemPick {
    fn from(line: &StockLine) -> Self {
        Self {
            item: line.item,
            rarity: line.rarity,
            quality: line.quality,
        }
    }
}

/// Ce que coûte un achat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Purchase {
    /// Prix des exemplaires.
    pub price: Measure,
    /// Ce qui reste à payer, acompte déduit.
    pub due: Measure,
}

/// L'étal d'un PNJ.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stall {
    /// Le marchand.
    pub character: CharacterId,
    pub settings: StallSettings,
    pub stock: Vec<StockLine>,
    /// Dernier réassort.
    #[serde(default)]
    pub restocked_at: Option<DateTime<Utc>>,
}

impl Stall {
    pub fn line(&self, id: StockId) -> Option<&StockLine> {
        self.stock.iter().find(|line| line.id == id)
    }

    /// Prix d'achat de `quantity` exemplaires d'un lot par `buyer`. Un
    /// exemplaire réservé ne se vend qu'à celui qui l'a réservé.
    pub fn quote_purchase(
        &self,
        rules: ItemRules<'_>,
        coinage: &Coinage<'_>,
        line: &StockLine,
        buyer: CharacterId,
        quantity: u32,
    ) -> Result<Purchase, TradeRefusal> {
        if line
            .reserved
            .is_some_and(|reservation| reservation.character != buyer)
        {
            return Err(TradeRefusal::Reserved);
        }
        if quantity == 0 || quantity > line.quantity {
            return Err(TradeRefusal::NotInStock);
        }
        let item = rules.resolve(line.into()).ok_or(TradeRefusal::Gone)?;
        let unit = self
            .settings
            .sale_price(coinage, &item)
            .ok_or(TradeRefusal::Unpriced)?;
        let price = Measure::from_hundredths(unit.times(quantity).hundredths())
            .ok_or(TradeRefusal::TooMuch)?;
        let deposit = line.reserved.map_or(Measure::ZERO, |r| r.deposit);
        let due = Measure::from_hundredths(price.hundredths().saturating_sub(deposit.hundredths()))
            .ok_or(TradeRefusal::TooMuch)?;
        Ok(Purchase { price, due })
    }

    /// Acompte à verser pour mettre de côté un exemplaire d'un lot.
    pub fn quote_reservation(
        &self,
        rules: ItemRules<'_>,
        coinage: &Coinage<'_>,
        line: &StockLine,
    ) -> Result<Measure, TradeRefusal> {
        if line.reserved.is_some() {
            return Err(TradeRefusal::Reserved);
        }
        let item = rules.resolve(line.into()).ok_or(TradeRefusal::Gone)?;
        let price = self
            .settings
            .sale_price(coinage, &item)
            .ok_or(TradeRefusal::Unpriced)?;
        Ok(self.settings.deposit(coinage, price))
    }
}

/// Un lot tiré au sort.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrawnLot {
    pub item: ItemId,
    /// `None` : la rareté de l'objet.
    pub rarity: Option<RarityId>,
    pub quantity: u32,
}

/// Le nouveau stock d'un étal, tiré de son catalogue : une rareté d'abord,
/// selon les fréquences, puis un objet de cette rareté, à chances égales.
/// Jamais deux fois le même objet, ni au-dessus du plafond, ni sans prix.
/// `pick(n)` tire un nombre de 0 à `n` − 1.
pub fn draw_stock(
    rules: ItemRules<'_>,
    settings: &StallSettings,
    mut pick: impl FnMut(u32) -> u32,
) -> Vec<DrawnLot> {
    let ceiling = settings
        .max_rarity
        .and_then(|max| rules.rarities.iter().position(|rarity| rarity.id == max))
        .unwrap_or(usize::MAX);
    // Les objets possibles à chaque rareté, avec leur quantité.
    let mut shelves: Vec<(u32, RarityId, Vec<StallOffer>)> = rules
        .rarities
        .iter()
        .enumerate()
        .filter(|(place, rarity)| *place <= ceiling && rarity.frequency > 0)
        .map(|(_, rarity)| {
            let offers = settings
                .offers
                .iter()
                .filter(|offer| {
                    offer.max_quantity > 0
                        && rules
                            .item(offer.item)
                            .is_some_and(|item| item.exists_at(rarity.id))
                        && rules
                            .resolve(ItemPick {
                                item: offer.item,
                                rarity: Some(rarity.id),
                                quality: None,
                            })
                            .and_then(|item| item.value)
                            .is_some_and(|value| value != Measure::ZERO)
                })
                .copied()
                .collect();
            (rarity.frequency, rarity.id, offers)
        })
        .collect();
    let mut draw = |n: u32| pick(n).min(n.saturating_sub(1));
    let mut lots = Vec::new();
    for _ in 0..settings.slots {
        let total: u32 = shelves
            .iter()
            .filter(|(_, _, offers)| !offers.is_empty())
            .map(|(frequency, _, _)| frequency)
            .sum();
        if total == 0 {
            break;
        }
        let mut at = draw(total);
        let Some((_, rarity, offers)) = shelves
            .iter()
            .filter(|(_, _, offers)| !offers.is_empty())
            .find(|(frequency, _, _)| match at.checked_sub(*frequency) {
                Some(rest) => {
                    at = rest;
                    false
                }
                None => true,
            })
        else {
            break;
        };
        let offer = offers[draw(u32::try_from(offers.len()).unwrap_or(u32::MAX)) as usize];
        let base = rules.item(offer.item).map(|item| item.rarity);
        lots.push(DrawnLot {
            item: offer.item,
            rarity: Some(*rarity).filter(|rarity| Some(*rarity) != base),
            quantity: 1 + draw(offer.max_quantity),
        });
        for (_, _, offers) in &mut shelves {
            offers.retain(|other| other.item != offer.item);
        }
    }
    lots
}

/// Lot ajouté à la main par le MJ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StockDraft {
    pub item: ItemId,
    #[serde(default)]
    pub rarity: Option<RarityId>,
    #[serde(default)]
    pub quality: Option<QualityId>,
    #[serde(default = "one")]
    pub quantity: u32,
}

impl StockDraft {
    /// Vérifie que l'exemplaire existe. Les erreurs portent sur `item`,
    /// `rarity`, `quality` ou `quantity`.
    pub fn checked(self, rules: ItemRules<'_>) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        let item = rules.item(self.item);
        if item.is_none() {
            errors.push("item", "Cet objet n'existe plus : rechargez la page.");
        }
        let mut rarity = self.rarity;
        if let (Some(item), Some(wanted)) = (item, rarity) {
            if item.rarity == wanted {
                rarity = None;
            } else if !item.exists_at(wanted) {
                errors.push(
                    "rarity",
                    format!("« {} » n'existe pas à cette rareté.", item.name),
                );
            }
        }
        if self
            .quality
            .is_some_and(|quality| rules.quality(quality).is_none())
        {
            errors.push(
                "quality",
                "Cette qualité n'existe plus : rechargez la page.",
            );
        }
        if !(1..=QUANTITY_MAX).contains(&self.quantity) {
            errors.push("quantity", "De 1 à 1 000 000 exemplaires.");
        }
        errors.finish()?;
        Ok(Self { rarity, ..self })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::ItemDraft;
    use crate::rarity::{ItemVariant, Rarity};
    use uuid::Uuid;

    fn measure(text: &str) -> Measure {
        text.parse().unwrap()
    }

    fn currency(n: u128, symbol: &str, value: Option<&str>) -> Currency {
        Currency {
            id: CurrencyId::from_uuid(Uuid::from_u128(n)),
            name: format!("Monnaie {symbol}"),
            symbol: symbol.into(),
            value: value.map(measure),
        }
    }

    fn metals() -> Vec<Currency> {
        vec![
            currency(1, "po", Some("1")),
            currency(2, "pa", Some("0,1")),
            currency(3, "pc", Some("0,01")),
            currency(4, "jeton", None),
        ]
    }

    fn purse(currencies: &[Currency], coins: &[u64]) -> Purse {
        currencies
            .iter()
            .zip(coins)
            .map(|(currency, coins)| (currency.id, *coins))
            .collect()
    }

    fn rarity(n: u128, frequency: u32) -> Rarity {
        Rarity {
            id: RarityId::from_uuid(Uuid::from_u128(n)),
            name: format!("Rareté {n}"),
            color: String::new(),
            effects: measure("1"),
            price: measure(&n.to_string()),
            frequency,
        }
    }

    fn item(n: u128, rarity: RarityId, value: Option<&str>) -> ItemDefinition {
        let mut draft = ItemDraft::new(ItemCategory::Weapon);
        draft.name = format!("Objet {n}");
        draft.rarity = Some(rarity);
        draft.value = value.map(measure);
        draft.into_definition(ItemId::from_uuid(Uuid::from_u128(n)), None, rarity)
    }

    fn hero() -> CharacterId {
        CharacterId::from_uuid(Uuid::from_u128(900))
    }

    fn carried(item: ItemId, quantity: u32) -> InventoryEntry {
        InventoryEntry {
            id: crate::InventoryEntryId::from_uuid(Uuid::from_u128(1)),
            item,
            rarity: None,
            quality: None,
            used: 0,
            quantity,
            note: String::new(),
            slot: None,
        }
    }

    /// Générateur déterministe, assez bon pour des fréquences.
    fn generator() -> impl FnMut(u32) -> u32 {
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        move |n| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (((state >> 32) * u64::from(n)) >> 32) as u32
        }
    }

    #[test]
    fn amounts_read_in_coins() {
        let currencies = metals();
        let coinage = Coinage::of(&currencies).unwrap();
        assert_eq!(coinage.format(measure("12,35")), "12 po 3 pa 5 pc");
        assert_eq!(coinage.format(measure("0,2")), "2 pa");
        assert_eq!(coinage.format(Measure::ZERO), "0 pc");
        assert_eq!(coinage.format(measure("1500")), "1\u{202F}500 po");
        assert!(Coinage::of(&currencies[3..]).is_none());
    }

    #[test]
    fn paying_gives_change_and_keeps_the_total() {
        let currencies = metals();
        let coinage = Coinage::of(&currencies).unwrap();
        // Une pièce d'or pour 3 pa 5 pc : rendu 6 pa 5 pc.
        let mut coins = purse(&currencies, &[1, 0, 0, 7]);
        coins.pay(&coinage, measure("0,35")).unwrap();
        assert_eq!(coins, purse(&currencies, &[0, 6, 5, 7]));
        // Les grosses pièces d'abord, la petite monnaie ensuite.
        let mut coins = purse(&currencies, &[2, 15, 0]);
        coins.pay(&coinage, measure("2,5")).unwrap();
        assert_eq!(coins, purse(&currencies, &[0, 10, 0]));
        // La plus petite pièce suffisante est changée, pas l'or.
        let mut coins = purse(&currencies, &[3, 1, 2]);
        coins.pay(&coinage, measure("0,05")).unwrap();
        assert_eq!(coins, purse(&currencies, &[3, 0, 7]));
    }

    #[test]
    fn payments_never_create_nor_destroy_value() {
        // Des pièces qui ne s'emboîtent pas (3 unités et 2 unités).
        let odd = vec![
            currency(1, "grand", Some("3")),
            currency(2, "moyen", Some("2")),
            currency(3, "petit", Some("1")),
        ];
        for currencies in [metals(), odd] {
            let coinage = Coinage::of(&currencies).unwrap();
            let mut pick = generator();
            for _ in 0..2000 {
                let before = purse(
                    &currencies,
                    &[pick(5).into(), pick(8).into(), pick(8).into()],
                );
                let price = coinage
                    .payable(u128::from(pick(900)), 1, true)
                    .unwrap_or_default();
                let mut after = before.clone();
                match after.pay(&coinage, price) {
                    Ok(()) => assert_eq!(
                        before.worth(&coinage),
                        after.worth(&coinage) + u128::from(price.hundredths())
                    ),
                    Err(refusal) => {
                        assert_eq!(refusal, TradeRefusal::NotEnough);
                        assert_eq!(before, after);
                        assert!(before.worth(&coinage) < u128::from(price.hundredths()));
                    }
                }
            }
        }
    }

    #[test]
    fn a_purse_has_limits() {
        let currencies = metals();
        let mut full = purse(&currencies, &[COINS_MAX]);
        let one = purse(&currencies, &[1]);
        assert_eq!(full.add(&one), Err(TradeRefusal::PurseFull));
        assert_eq!(full, purse(&currencies, &[COINS_MAX]));
        assert!(
            Purse::from_iter([(CurrencyId::from_uuid(Uuid::nil()), 1)])
                .checked(&currencies)
                .is_err()
        );
        assert_eq!(
            purse(&currencies, &[12, 0, 5, 2]).describe(&currencies),
            "12 po 5 pc 2 jeton"
        );
        let json = serde_json::to_string(&one).unwrap();
        assert_eq!(serde_json::from_str::<Purse>(&json).unwrap(), one);
    }

    #[test]
    fn coins_from_elsewhere_are_matched_then_changed() {
        let currencies = metals();
        let coins = convert_coins(
            [
                ("MONNAIE PO", Some(measure("50")), 3),
                ("Couronne", Some(measure("2,5")), 2),
                ("Coquillage", None, 40),
            ],
            &currencies,
        );
        assert_eq!(coins, purse(&currencies, &[8]));
    }

    #[test]
    fn currencies_must_allow_change() {
        let draft = |values: &[Option<&str>]| CurrenciesDraft {
            currencies: values
                .iter()
                .enumerate()
                .map(|(n, value)| CurrencyDraft {
                    id: None,
                    name: format!(" Monnaie  {n} "),
                    symbol: format!("m{n}"),
                    value: value.map(measure),
                })
                .collect(),
        };
        let fine = draft(&[Some("10"), Some("2"), None]).normalized().unwrap();
        assert_eq!(fine.currencies[0].name, "Monnaie 0");
        assert!(draft(&[]).normalized().is_ok());
        let errors = draft(&[Some("5"), Some("2")]).normalized().unwrap_err();
        assert!(errors.message_for("currencies.0.value").is_some());
        let errors = draft(&[Some("0")]).normalized().unwrap_err();
        assert!(errors.message_for("currencies.0.value").is_some());
        let mut twice = draft(&[None, None]);
        twice.currencies[1].name = "monnaie 0".into();
        twice.currencies[1].symbol = "M0".into();
        let errors = twice.normalized().unwrap_err();
        assert!(errors.message_for("currencies.1.name").is_some());
        assert!(errors.message_for("currencies.1.symbol").is_some());
        assert!(
            CurrenciesDraft {
                currencies: default_currencies()
            }
            .normalized()
            .is_ok()
        );
    }

    #[test]
    fn rounding_favours_the_merchant() {
        let currencies = [currency(1, "po", Some("1"))];
        let coinage = Coinage::of(&currencies).unwrap();
        let rarities = [rarity(1, 1)];
        let items = [item(1, rarities[0].id, Some("15"))];
        let rules = ItemRules {
            items: &items,
            rarities: &rarities,
            qualities: &[],
        };
        let settings = StallSettings {
            adjustment: 10,
            ..StallSettings::default()
        };
        // 16,5 → 17 ; rachat 7,5 → 7 ; acompte 1,7 → 2.
        let price = settings.sale_price(&coinage, &items[0]).unwrap();
        assert_eq!(price, measure("17"));
        assert_eq!(settings.deposit(&coinage, price), measure("2"));
        assert_eq!(
            settings.quote_sale(rules, &coinage, &carried(items[0].id, 3), 1),
            Ok(measure("7"))
        );
        assert_eq!(
            settings.quote_sale(rules, &coinage, &carried(items[0].id, 3), 3),
            Ok(measure("22"))
        );
        let free = StallSettings {
            deposit_percent: 0,
            ..settings
        };
        assert_eq!(free.deposit(&coinage, price), Measure::ZERO);
    }

    #[test]
    fn a_merchant_refuses_what_he_does_not_buy() {
        let currencies = metals();
        let coinage = Coinage::of(&currencies).unwrap();
        let rarities = [rarity(1, 1)];
        let mut wand = item(1, rarities[0].id, Some("10"));
        wand.charges = Some(4);
        let mut relic = item(2, rarities[0].id, Some("10"));
        relic.category = ItemCategory::Quest;
        let items = [
            wand,
            relic,
            item(3, rarities[0].id, None),
            item(4, rarities[0].id, Some("0,01")),
        ];
        let rules = ItemRules {
            items: &items,
            rarities: &rarities,
            qualities: &[],
        };
        let settings = StallSettings::default();
        let sale = |settings: &StallSettings, entry: &InventoryEntry, quantity| {
            settings.quote_sale(rules, &coinage, entry, quantity)
        };
        let entry = carried(items[0].id, 2);
        assert_eq!(sale(&settings, &entry, 1), Ok(measure("5")));
        // Une charge sur quatre : un quart du prix ; vide : plus rien.
        let mut used = entry.clone();
        used.used = 3;
        assert_eq!(sale(&settings, &used, 1), Ok(measure("1,25")));
        used.used = 4;
        assert_eq!(sale(&settings, &used, 1), Err(TradeRefusal::Worthless));
        let mut worn = entry.clone();
        worn.slot = Some(crate::EquipmentSlotId::from_uuid(Uuid::nil()));
        assert_eq!(sale(&settings, &worn, 1), Err(TradeRefusal::Equipped));
        assert_eq!(sale(&settings, &entry, 3), Err(TradeRefusal::NotSoMany));
        assert_eq!(sale(&settings, &entry, 0), Err(TradeRefusal::NotSoMany));
        for (index, refusal) in [
            (1, TradeRefusal::Quest),
            (2, TradeRefusal::Unpriced),
            (3, TradeRefusal::Worthless),
        ] {
            assert_eq!(
                sale(&settings, &carried(items[index].id, 1), 1),
                Err(refusal)
            );
        }
        let closed = StallSettings {
            buys: false,
            ..StallSettings::default()
        };
        assert_eq!(sale(&closed, &entry, 1), Err(TradeRefusal::BuysNothing));
        let herbalist = StallSettings {
            buy_categories: vec![ItemCategory::Consumable],
            ..StallSettings::default()
        };
        assert_eq!(
            sale(&herbalist, &entry, 1),
            Err(TradeRefusal::WrongCategory)
        );
    }

    #[test]
    fn a_reserved_copy_only_sells_to_whoever_reserved_it() {
        let currencies = metals();
        let coinage = Coinage::of(&currencies).unwrap();
        let rarities = [rarity(1, 1)];
        let items = [item(1, rarities[0].id, Some("20"))];
        let rules = ItemRules {
            items: &items,
            rarities: &rarities,
            qualities: &[],
        };
        let mut line = StockLine {
            id: StockId::from_uuid(Uuid::from_u128(1)),
            item: items[0].id,
            rarity: None,
            quality: None,
            quantity: 3,
            reserved: None,
        };
        let stall = Stall {
            character: CharacterId::from_uuid(Uuid::nil()),
            settings: StallSettings::default(),
            stock: vec![line.clone()],
            restocked_at: None,
        };
        let buy = |line: &StockLine, buyer, quantity| {
            stall.quote_purchase(rules, &coinage, line, buyer, quantity)
        };
        assert_eq!(
            buy(&line, hero(), 3).unwrap(),
            Purchase {
                price: measure("60"),
                due: measure("60")
            }
        );
        assert_eq!(buy(&line, hero(), 4), Err(TradeRefusal::NotInStock));
        assert_eq!(buy(&line, hero(), 0), Err(TradeRefusal::NotInStock));
        let deposit = stall.quote_reservation(rules, &coinage, &line).unwrap();
        assert_eq!(deposit, measure("2"));
        line.quantity = 1;
        line.reserved = Some(Reservation {
            character: hero(),
            deposit,
        });
        assert_eq!(buy(&line, hero(), 1).unwrap().due, measure("18"));
        let other = CharacterId::from_uuid(Uuid::from_u128(901));
        assert_eq!(buy(&line, other, 1), Err(TradeRefusal::Reserved));
        assert_eq!(
            stall.quote_reservation(rules, &coinage, &line),
            Err(TradeRefusal::Reserved)
        );
    }

    #[test]
    fn a_restock_respects_frequencies_whatever_the_catalog() {
        // Cinquante objets rares, trois communs : le commun sort tout de même
        // quatre fois sur cinq.
        let rarities = [rarity(1, 4), rarity(2, 1)];
        let items: Vec<_> = (1..=53)
            .map(|n| item(n, rarities[usize::from(n > 3)].id, Some("1")))
            .collect();
        let rules = ItemRules {
            items: &items,
            rarities: &rarities,
            qualities: &[],
        };
        let settings = StallSettings {
            slots: 1,
            offers: items
                .iter()
                .map(|item| StallOffer {
                    item: item.id,
                    max_quantity: 1,
                })
                .collect(),
            ..StallSettings::default()
        };
        let mut pick = generator();
        let common = (0..10_000)
            .filter(|_| {
                let lots = draw_stock(rules, &settings, &mut pick);
                let drawn = rules.item(lots[0].item).unwrap();
                drawn.rarity == rarities[0].id
            })
            .count();
        assert!((7800..8200).contains(&common), "{common} communs sur 10000");
    }

    #[test]
    fn a_restock_never_repeats_exceeds_the_ceiling_nor_gives_away() {
        let rarities = [rarity(1, 10), rarity(2, 10), rarity(3, 10), rarity(4, 0)];
        let mut items: Vec<_> = (1..=4)
            .map(|n| item(n, rarities[0].id, Some("2")))
            .collect();
        // Il existe en rare et au-delà ; un autre n'a pas de prix ; un
        // troisième est au-dessus du plafond ; le dernier ne sort jamais.
        items[0].variants = vec![
            ItemVariant::new(rarities[1].id),
            ItemVariant::new(rarities[2].id),
        ];
        items[1].value = None;
        items[2].rarity = rarities[2].id;
        items[3].rarity = rarities[3].id;
        let rules = ItemRules {
            items: &items,
            rarities: &rarities,
            qualities: &[],
        };
        let settings = StallSettings {
            slots: 10,
            max_rarity: Some(rarities[1].id),
            offers: items
                .iter()
                .map(|item| StallOffer {
                    item: item.id,
                    max_quantity: 5,
                })
                .collect(),
            ..StallSettings::default()
        };
        let mut pick = generator();
        let mut seen = HashSet::new();
        for _ in 0..500 {
            let lots = draw_stock(rules, &settings, &mut pick);
            assert_eq!(lots.len(), 1, "{lots:?}");
            assert_eq!(lots[0].item, items[0].id);
            assert!((1..=5).contains(&lots[0].quantity));
            seen.insert((lots[0].rarity, lots[0].quantity));
        }
        // Commun (la rareté de l'objet) et rare, de 1 à 5 exemplaires.
        assert_eq!(seen.len(), 10);
        assert!(
            seen.iter()
                .all(|(rarity, _)| rarity.is_none_or(|r| r == rarities[1].id))
        );
        // Sans plafond, deux objets différents.
        let open = StallSettings {
            max_rarity: None,
            ..settings
        };
        let lots = draw_stock(rules, &open, &mut pick);
        assert_eq!(lots.len(), 2);
        assert_ne!(lots[0].item, lots[1].item);
        assert!(draw_stock(rules, &StallSettings::default(), &mut pick).is_empty());
    }

    #[test]
    fn stall_settings_are_checked() {
        let rarities = [rarity(1, 1)];
        let items = [item(1, rarities[0].id, Some("2"))];
        let rules = ItemRules {
            items: &items,
            rarities: &rarities,
            qualities: &[],
        };
        let offer = StallOffer {
            item: items[0].id,
            max_quantity: 2,
        };
        let settings = StallSettings {
            offers: vec![offer, offer],
            buy_categories: vec![
                ItemCategory::Armor,
                ItemCategory::Weapon,
                ItemCategory::Armor,
            ],
            ..StallSettings::default()
        }
        .checked(rules)
        .unwrap();
        assert_eq!(settings.offers.len(), 1);
        assert_eq!(
            settings.buy_categories,
            [ItemCategory::Weapon, ItemCategory::Armor]
        );
        let errors = StallSettings {
            slots: 0,
            adjustment: -91,
            buy_percent: 0,
            deposit_percent: 101,
            max_rarity: Some(RarityId::from_uuid(Uuid::nil())),
            offers: vec![
                StallOffer {
                    max_quantity: 0,
                    ..offer
                },
                StallOffer {
                    item: ItemId::from_uuid(Uuid::nil()),
                    max_quantity: 1,
                },
            ],
            ..StallSettings::default()
        }
        .checked(rules)
        .unwrap_err();
        for field in [
            "slots",
            "adjustment",
            "buy_percent",
            "deposit_percent",
            "max_rarity",
            "offers",
            "offers.0.max_quantity",
        ] {
            assert!(errors.message_for(field).is_some(), "{field}");
        }
        let lot = StockDraft {
            item: items[0].id,
            rarity: Some(rarities[0].id),
            quality: None,
            quantity: 1,
        };
        assert_eq!(lot.checked(rules).unwrap().rarity, None);
        assert!(
            StockDraft { quantity: 0, ..lot }
                .checked(rules)
                .unwrap_err()
                .message_for("quantity")
                .is_some()
        );
    }
}
