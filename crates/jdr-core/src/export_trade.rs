//! Monnaies, bourses et étals dans un fichier d'export.
//!
//! Comme partout dans le fichier, une monnaie, un objet, une rareté ou un
//! personnage est désigné par sa place dans sa liste.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::export::{Catalog, ImportError, describe};
use crate::inventory::{ItemCategory, Measure};
use crate::trade::{
    COINS_MAX, CurrenciesDraft, Currency, CurrencyDraft, STOCK_MAX, StallOffer, StallSettings,
    StockDraft,
};
use crate::{CurrencyId, ItemId, RarityId};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedCurrency {
    pub name: String,
    pub symbol: String,
    /// Ce que vaut une pièce ; absent : hors du change.
    #[serde(default)]
    pub value: Option<Measure>,
}

impl From<&Currency> for ExportedCurrency {
    fn from(currency: &Currency) -> Self {
        Self {
            name: currency.name.clone(),
            symbol: currency.symbol.clone(),
            value: currency.value,
        }
    }
}

impl From<&ExportedCurrency> for CurrencyDraft {
    fn from(currency: &ExportedCurrency) -> Self {
        Self {
            id: None,
            name: currency.name.clone(),
            symbol: currency.symbol.clone(),
            value: currency.value,
        }
    }
}

/// Des pièces d'une bourse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedCoins {
    /// Place de la monnaie, parmi les monnaies des règles.
    pub currency: usize,
    pub coins: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedOffer {
    /// Place de l'objet.
    pub item: usize,
    pub max_quantity: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedStockLine {
    /// Place de l'objet.
    pub item: usize,
    /// Place de la rareté ; absente : celle de l'objet.
    #[serde(default)]
    pub rarity: Option<usize>,
    /// Place de la qualité.
    #[serde(default)]
    pub quality: Option<usize>,
    pub quantity: u32,
    /// Place du personnage qui l'a réservé.
    #[serde(default)]
    pub reserved_for: Option<usize>,
    /// Acompte versé.
    #[serde(default)]
    pub deposit: Measure,
}

/// Étal d'un PNJ. Un réglage absent prend sa valeur de départ.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportedStall {
    pub open: bool,
    pub slots: u32,
    pub adjustment: i32,
    /// Place de la rareté maximale.
    pub max_rarity: Option<usize>,
    pub buys: bool,
    pub buy_percent: u32,
    pub buy_categories: Vec<ItemCategory>,
    pub resells: bool,
    pub reserves: bool,
    pub deposit_percent: u32,
    pub offers: Vec<ExportedOffer>,
    pub stock: Vec<ExportedStockLine>,
    pub restocked_at: Option<DateTime<Utc>>,
}

impl Default for ExportedStall {
    fn default() -> Self {
        Self::of(&StallSettings::default())
    }
}

impl ExportedStall {
    /// Les réglages simples ; restent à remplir ceux qui désignent une chose
    /// de la campagne (rareté, catalogue) et le stock.
    pub fn of(settings: &StallSettings) -> Self {
        Self {
            open: settings.open,
            slots: settings.slots,
            adjustment: settings.adjustment,
            max_rarity: None,
            buys: settings.buys,
            buy_percent: settings.buy_percent,
            buy_categories: settings.buy_categories.clone(),
            resells: settings.resells,
            reserves: settings.reserves,
            deposit_percent: settings.deposit_percent,
            offers: Vec::new(),
            stock: Vec::new(),
            restocked_at: None,
        }
    }

    /// Les réglages décrits, la rareté et les objets étant désignés par
    /// `rarity` et `item` ; `None` si l'un d'eux est introuvable.
    pub fn settings(
        &self,
        rarity: impl Fn(usize) -> Option<RarityId>,
        item: impl Fn(usize) -> Option<ItemId>,
    ) -> Option<StallSettings> {
        Some(StallSettings {
            open: self.open,
            slots: self.slots,
            adjustment: self.adjustment,
            max_rarity: match self.max_rarity {
                Some(place) => Some(rarity(place)?),
                None => None,
            },
            buys: self.buys,
            buy_percent: self.buy_percent,
            buy_categories: self.buy_categories.clone(),
            resells: self.resells,
            reserves: self.reserves,
            deposit_percent: self.deposit_percent,
            offers: self
                .offers
                .iter()
                .map(|offer| {
                    Some(StallOffer {
                        item: item(offer.item)?,
                        max_quantity: offer.max_quantity,
                    })
                })
                .collect::<Option<_>>()?,
        })
    }
}

/// Monnaies du fichier, nettoyées, et les mêmes avec des identifiants
/// provisoires.
pub(crate) fn validate_currencies(
    currencies: Vec<ExportedCurrency>,
    mut next: impl FnMut() -> Uuid,
) -> Result<(Vec<ExportedCurrency>, Vec<Currency>), ImportError> {
    let draft = CurrenciesDraft {
        currencies: currencies.iter().map(Into::into).collect(),
    }
    .normalized()
    .map_err(|errors| ImportError::Invalid(format!("Monnaies — {}", describe(&errors))))?;
    let known: Vec<Currency> = draft
        .currencies
        .into_iter()
        .map(|currency| Currency {
            id: CurrencyId::from_uuid(next()),
            name: currency.name,
            symbol: currency.symbol,
            value: currency.value,
        })
        .collect();
    Ok((known.iter().map(Into::into).collect(), known))
}

/// Bourse d'un personnage : des monnaies du fichier, chacune une fois.
pub(crate) fn validate_purse(
    catalog: &Catalog,
    purse: Vec<ExportedCoins>,
) -> Result<Vec<ExportedCoins>, String> {
    let mut seen = HashSet::new();
    for (index, entry) in purse.iter().enumerate() {
        let Some(currency) = catalog.currencies.get(entry.currency) else {
            return Err(format!(
                "n° {} : monnaie introuvable dans le fichier.",
                index + 1
            ));
        };
        if !seen.insert(entry.currency) {
            return Err(format!("« {} » y figure deux fois.", currency.name));
        }
        if entry.coins > COINS_MAX {
            return Err(format!("trop de pièces (« {} »).", currency.name));
        }
    }
    Ok(purse.into_iter().filter(|entry| entry.coins > 0).collect())
}

/// Étal d'un PNJ : mêmes contrôles que la saisie.
pub(crate) fn validate_stall(
    catalog: &Catalog,
    stall: ExportedStall,
    characters: usize,
) -> Result<ExportedStall, String> {
    let rules = catalog.item_rules();
    let settings = stall
        .settings(
            |place| catalog.rarities.get(place).map(|rarity| rarity.id),
            |place| catalog.items.get(place).map(|item| item.id),
        )
        .ok_or("rareté ou objet introuvable dans le fichier.")?
        .checked(rules)
        .map_err(|errors| describe(&errors))?;
    if stall.stock.len() > STOCK_MAX {
        return Err(format!("{STOCK_MAX} lots au plus en stock."));
    }
    let mut stock = Vec::with_capacity(stall.stock.len());
    for (index, line) in stall.stock.into_iter().enumerate() {
        let missing =
            |what: &str| format!("lot {} : {what} introuvable dans le fichier.", index + 1);
        let rarity = match line.rarity {
            Some(place) => Some(
                catalog
                    .rarities
                    .get(place)
                    .ok_or_else(|| missing("rareté"))?
                    .id,
            ),
            None => None,
        };
        let quality = match line.quality {
            Some(place) => Some(
                catalog
                    .qualities
                    .get(place)
                    .ok_or_else(|| missing("qualité"))?
                    .id,
            ),
            None => None,
        };
        let draft = StockDraft {
            item: catalog
                .items
                .get(line.item)
                .ok_or_else(|| missing("objet"))?
                .id,
            rarity,
            quality,
            quantity: line.quantity,
        }
        .checked(rules)
        .map_err(|errors| format!("lot {} — {}", index + 1, describe(&errors)))?;
        if line.reserved_for.is_some_and(|place| place >= characters) {
            return Err(missing("personnage"));
        }
        if line.reserved_for.is_some() && line.quantity != 1 {
            return Err(format!(
                "lot {} : une réservation porte sur un seul exemplaire.",
                index + 1
            ));
        }
        stock.push(ExportedStockLine {
            item: line.item,
            rarity: draft.rarity.map(|rarity| catalog.rarity_at[&rarity]),
            quality: line.quality,
            quantity: draft.quantity,
            reserved_for: line.reserved_for,
            deposit: if line.reserved_for.is_some() {
                line.deposit
            } else {
                Measure::ZERO
            },
        });
    }
    Ok(ExportedStall {
        max_rarity: stall.max_rarity,
        offers: settings
            .offers
            .iter()
            .map(|offer| ExportedOffer {
                item: catalog.item_at[&offer.item],
                max_quantity: offer.max_quantity,
            })
            .collect(),
        stock,
        restocked_at: stall.restocked_at,
        ..ExportedStall::of(&settings)
    })
}
