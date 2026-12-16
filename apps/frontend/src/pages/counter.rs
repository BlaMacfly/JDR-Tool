//! Le comptoir d'un marchand : acheter, vendre, réserver. Le joueur s'en sert
//! pour ses personnages, le MJ pour n'importe lequel ; les prix montrés sont
//! calculés par les règles qu'applique le serveur, qui les vérifie encore.

use jdr_core::{
    Buyback, CharacterId, Coinage, Currency, InventoryEntryId, InventoryLine, Measure, Purse,
    StockId,
};
use jdr_shared::{BuyItem, ReleaseItem, ReserveItem, SellItem, StallHold, StallLineView};
use leptos::prelude::*;
use serde::de::DeserializeOwned;

use crate::api::{self, ClientError};
use crate::pages::inventory::{ItemDetails, ItemThumb};
use crate::pages::rarities::TagView;

/// Une affaire avec un marchand, à la somme que montre l'interface.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Deal {
    Buy {
        line: StockId,
        quantity: u32,
        seen: Measure,
    },
    Sell {
        entry: InventoryEntryId,
        quantity: u32,
        seen: Measure,
    },
    /// `free` : sans acompte, quand le MJ l'offre.
    Reserve {
        line: StockId,
        free: bool,
        seen: Measure,
    },
    Release {
        line: StockId,
    },
}

impl Deal {
    /// Conclut l'affaire pour `character`. `stall` est l'adresse de l'étal ;
    /// le serveur renvoie le commerce tel qu'il est devenu.
    pub(crate) async fn conclude<V: DeserializeOwned>(
        self,
        stall: &str,
        character: CharacterId,
    ) -> Result<V, ClientError> {
        match self {
            Self::Buy {
                line,
                quantity,
                seen,
            } => {
                let body = BuyItem {
                    character,
                    line,
                    quantity,
                    seen: Some(seen),
                };
                api::post(&format!("{stall}/buy"), &body).await
            }
            Self::Sell {
                entry,
                quantity,
                seen,
            } => {
                let body = SellItem {
                    character,
                    entry,
                    quantity,
                    seen: Some(seen),
                };
                api::post(&format!("{stall}/sell"), &body).await
            }
            Self::Reserve { line, free, seen } => {
                let body = ReserveItem {
                    character,
                    line,
                    free,
                    seen: Some(seen),
                };
                api::post(&format!("{stall}/reserve"), &body).await
            }
            Self::Release { line } => {
                api::post(&format!("{stall}/release"), &ReleaseItem { line }).await
            }
        }
    }
}

/// Une somme dans les monnaies de la campagne.
pub(crate) fn price_text(currencies: &[Currency], amount: Measure) -> String {
    Coinage::of(currencies).map_or_else(|| amount.to_string(), |coinage| coinage.format(amount))
}

/// Ce que contient une bourse, ou « vide ».
pub(crate) fn purse_text(currencies: &[Currency], purse: &Purse) -> String {
    let text = purse.describe(currencies);
    if text.is_empty() {
        "vide".to_owned()
    } else {
        text
    }
}

/// Qui est au comptoir, et avec quoi.
#[derive(Clone, Copy)]
pub(crate) struct Counter {
    /// Le MJ tient la caisse : il voit et annule toutes les réservations.
    pub gm: bool,
    pub customer: Signal<Option<CharacterId>>,
    pub purse: Signal<Purse>,
    pub currencies: Signal<Vec<Currency>>,
    pub busy: Signal<bool>,
    /// Nom d'un personnage que l'interface peut nommer.
    pub name_of: Callback<CharacterId, String>,
    pub on_deal: Callback<Deal>,
}

impl Counter {
    fn price(self, amount: Measure) -> String {
        self.currencies
            .with(|currencies| price_text(currencies, amount))
    }

    fn affords(self, amount: Measure) -> bool {
        self.currencies.with(|currencies| {
            Coinage::of(currencies)
                .is_some_and(|coinage| self.purse.with(|purse| purse.affords(&coinage, amount)))
        })
    }
}

/// Un nombre d'exemplaires, de 1 à `max`.
fn read_quantity(text: &str, max: u32) -> Option<u32> {
    text.trim()
        .parse()
        .ok()
        .filter(|count| (1..=max).contains(count))
}

#[component]
fn QuantityInput(value: RwSignal<String>, max: u32, label: String) -> impl IntoView {
    view! {
        <input
            type="number"
            class="input deal-quantity"
            class:invalid=move || value.with(|text| read_quantity(text, max).is_none())
            min="1"
            max=max.to_string()
            aria-label=label
            title=format!("De 1 à {max}")
            bind:value=value
        />
    }
}

/// Un lot ou un objet porté : vignette, nom, étiquettes, et ce qu'on en sait.
#[component]
pub(crate) fn GoodsText(
    item: jdr_core::ItemDefinition,
    rarity: Option<jdr_core::ItemTag>,
    quality: Option<jdr_core::ItemTag>,
    effects: Vec<String>,
    quantity: u32,
    /// Sous le nom : prix, charges…
    #[prop(into)]
    meta: Signal<String>,
) -> impl IntoView {
    view! {
        <ItemThumb image=item.image category=item.category />
        <div class="item-text">
            <div class="item-title">
                <span class="item-name">
                    {item.name.clone()}
                    {(quantity > 1).then(|| format!(" \u{d7}{quantity}"))}
                </span>
                {rarity.map(|tag| view! { <TagView tag=tag /> })}
                {quality.clone().map(|tag| view! { <TagView tag=tag /> })}
            </div>
            <span class="item-meta">{move || meta.get()}</span>
            <details class="goods-details">
                <summary>"Détails"</summary>
                <ItemDetails item=item effects=effects quality=quality />
            </details>
        </div>
    }
}

/// Ce que le client peut faire d'un lot : l'acheter, le réserver, y renoncer.
/// Un lot à prix nul n'est pas en vente (le MJ seul en voit).
#[component]
pub(crate) fn BuyControls(
    line: StallLineView,
    counter: Counter,
    /// Le marchand accepte les réservations des joueurs.
    reserves: bool,
) -> impl IntoView {
    let quantity = RwSignal::new("1".to_owned());
    let giving_up = RwSignal::new(false);
    let StallLineView {
        id,
        price,
        deposit,
        hold,
        quantity: stock,
        ..
    } = line;
    let name = line.item.name;
    let priced = price != Measure::ZERO;

    let buy = move |count: Option<u32>, due: Measure| {
        let poor = move || count.is_some() && !counter.affords(due);
        view! {
            <button
                type="button"
                class="button button-small button-primary"
                disabled=move || counter.busy.get() || count.is_none() || poor()
                title=move || if poor() { "Pas assez d'argent dans la bourse." } else { "" }
                on:click=move |_| {
                    if let Some(quantity) = count {
                        counter.on_deal.run(Deal::Buy { line: id, quantity, seen: due });
                    }
                }
            >
                {move || format!("Acheter · {}", counter.price(due))}
            </button>
        }
    };

    match hold {
        StallHold::Other => view! { <p class="deal-hold">"Réservé"</p> }.into_any(),
        StallHold::Mine { character, deposit } => {
            let due =
                Measure::from_hundredths(price.hundredths().saturating_sub(deposit.hundredths()))
                    .unwrap_or(price);
            let paid = deposit != Measure::ZERO;
            let release = move |_| counter.on_deal.run(Deal::Release { line: id });
            view! {
                <p class="deal-hold">
                    {move || {
                        let who = counter.name_of.run(character);
                        if paid {
                            format!("Réservé pour {who} · {} d'acompte", counter.price(deposit))
                        } else {
                            format!("Réservé pour {who}")
                        }
                    }}
                </p>
                <div class="deal-actions">
                    <Show when=move || priced && counter.customer.get() == Some(character)>
                        {buy(Some(1), due)}
                    </Show>
                    {move || if giving_up.get() {
                        view! {
                            <span class="deal-warning">"L'acompte reste au marchand."</span>
                            <button
                                type="button"
                                class="button button-small button-danger"
                                disabled=move || counter.busy.get()
                                on:click=release
                            >
                                "Y renoncer"
                            </button>
                            <button type="button" class="button button-small" on:click=move |_| giving_up.set(false)>
                                "Garder"
                            </button>
                        }
                        .into_any()
                    } else if counter.gm {
                        view! {
                            <button
                                type="button"
                                class="button button-small"
                                disabled=move || counter.busy.get()
                                on:click=release
                            >
                                {if paid { "Annuler et rendre l'acompte" } else { "Annuler la réservation" }}
                            </button>
                        }
                        .into_any()
                    } else {
                        view! {
                            <button
                                type="button"
                                class="button button-small"
                                disabled=move || counter.busy.get()
                                on:click=move |ev| {
                                    // Sans acompte, rien à perdre.
                                    if paid { giving_up.set(true) } else { release(ev) }
                                }
                            >
                                {if paid { "Renoncer…" } else { "Renoncer" }}
                            </button>
                        }
                        .into_any()
                    }}
                </div>
            }
            .into_any()
        }
        StallHold::Free if !priced => view! {
            <p class="deal-hold">"Sans valeur : ne se vend pas."</p>
        }
        .into_any(),
        StallHold::Free => {
            let reserve = move |free: bool| {
                counter.on_deal.run(Deal::Reserve {
                    line: id,
                    free,
                    seen: deposit,
                });
            };
            let asks = deposit != Measure::ZERO;
            view! {
                <Show when=move || counter.customer.get().is_some()>
                    <div class="deal-actions">
                        {(stock > 1).then(|| view! {
                            <QuantityInput value=quantity max=stock label=format!("Combien de « {name} » acheter") />
                        })}
                        {move || {
                            let count = quantity.with(|text| read_quantity(text, stock));
                            let due = Measure::from_hundredths(price.times(count.unwrap_or(1)).hundredths());
                            buy(count.filter(|_| due.is_some()), due.unwrap_or(price))
                        }}
                        {(reserves || counter.gm).then(|| view! {
                            <button
                                type="button"
                                class="button button-small"
                                disabled=move || counter.busy.get() || !counter.affords(deposit)
                                title="Un exemplaire, mis de côté jusqu'à ce que vous l'achetiez ou y renonciez."
                                on:click=move |_| reserve(false)
                            >
                                {move || if asks {
                                    format!("Réserver · {} d'acompte", counter.price(deposit))
                                } else {
                                    "Réserver".to_owned()
                                }}
                            </button>
                        })}
                        {(counter.gm && asks).then(|| view! {
                            <button
                                type="button"
                                class="button button-small"
                                disabled=move || counter.busy.get()
                                title="Sans acompte"
                                on:click=move |_| reserve(true)
                            >
                                "Mettre de côté"
                            </button>
                        })}
                    </div>
                </Show>
            }
            .into_any()
        }
    }
}

/// Ce que le client peut vendre à ce marchand, et à quel prix.
#[component]
pub(crate) fn SellList(
    #[prop(into)] lines: Signal<Vec<InventoryLine>>,
    #[prop(into)] buyback: Signal<Option<Buyback>>,
    counter: Counter,
) -> impl IntoView {
    let row = move |line: InventoryLine| {
        let InventoryLine {
            entry,
            item,
            rarity,
            quality,
            effects,
        } = line;
        let held = entry.quantity;
        let id = entry.id;
        let quantity = RwSignal::new("1".to_owned());
        let name = item.name.clone();
        let goods = item.clone();
        let quote = StoredValue::new((item, entry));
        let offer = Memo::new(move |_| {
            let count = quantity.with(|text| read_quantity(text, held));
            let result = quote.with_value(|(item, entry)| {
                counter.currencies.with(|currencies| {
                    let coinage = Coinage::of(currencies)?;
                    buyback.with(|buyback| {
                        Some(
                            buyback
                                .as_ref()?
                                .quote(&coinage, item, entry, count.unwrap_or(1))
                                .map_err(|refusal| refusal.to_string()),
                        )
                    })
                })
            })?;
            Some(result.map(|gain| (count, gain)))
        });
        // Les charges déjà dépensées font baisser le prix : les dire.
        let meta = goods.charges.map_or_else(String::new, |charges| {
            let used = quote.with_value(|(_, entry)| entry.used);
            format!("{} charges sur {charges}", charges.saturating_sub(used))
        });
        let refused = move || offer.with(|offer| matches!(offer, Some(Err(_))));
        view! {
            <li class="stock-line" class:stock-line-dim=refused>
                <GoodsText item=goods rarity=rarity quality=quality effects=effects quantity=held meta=meta />
                <div class="deal">
                    {move || match offer.get() {
                        None => ().into_any(),
                        Some(Err(refusal)) => view! { <p class="deal-hold">{refusal}</p> }.into_any(),
                        Some(Ok((count, gain))) => view! {
                            <button
                                type="button"
                                class="button button-small"
                                disabled=move || counter.busy.get() || count.is_none()
                                on:click=move |_| {
                                    if let Some(quantity) = count {
                                        counter.on_deal.run(Deal::Sell { entry: id, quantity, seen: gain });
                                    }
                                }
                            >
                                {move || format!("Vendre · {}", counter.price(gain))}
                            </button>
                        }
                        .into_any(),
                    }}
                    <Show when=move || { held > 1 && !refused() }>
                        <QuantityInput value=quantity max=held label=format!("Combien de « {name} » vendre") />
                    </Show>
                </div>
            </li>
        }
    };
    view! {
        <Show
            when=move || !lines.with(Vec::is_empty)
            fallback=|| view! { <p class="muted">"Rien à vendre : l'inventaire est vide."</p> }
        >
            <ul class="stock-list">
                // La clé porte tout ce qui change l'offre : une ligne entamée
                // ou vendue en partie est redessinée, les autres restent.
                <For
                    each=move || lines.get()
                    key=|line| (
                        line.entry.id,
                        line.entry.quantity,
                        line.entry.used,
                        line.entry.slot,
                        line.item.value,
                        line.item.name.clone(),
                    )
                    children=row
                />
            </ul>
        </Show>
    }
}
