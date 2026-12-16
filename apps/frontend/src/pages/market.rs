//! Commerce, côté MJ (onglet « Marchands ») : les monnaies de la campagne, les
//! bourses des personnages, et les étals des PNJ. Le MJ y fait aussi affaire
//! pour le compte d'un personnage.

use std::collections::HashSet;
use std::str::FromStr;

use jdr_core::inventory::{describe_item_effects, inventory_lines};
use jdr_core::trade::{CURRENCIES_MAX, STOCK_MAX, default_currencies};
use jdr_core::{
    CampaignId, CharacterId, Coinage, CurrenciesDraft, Currency, CurrencyDraft, CurrencyId,
    FieldError, InventoryEntry, InventoryLine, ItemCategory, ItemId, Measure, Purse, QualityId,
    RarityId, Stall, StallOffer, StallSettings, StockDraft, StockId, StockLine,
};
use jdr_shared::{
    Empty, GiveCoins, GmCharacter, ItemCatalogView, MarketView, StallHold, StallLineView,
    StockQuantity, routes,
};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::{self, ClientError};
use crate::auth::{Auth, use_auth};
use crate::components::{ErrorNotice, Loading, Portrait};
use crate::js;
use crate::live::{Topics, refresh_on};
use crate::pages::counter::{
    BuyControls, Counter, Deal, GoodsText, SellList, price_text, purse_text,
};
use crate::pages::rarities::{FormState, RowKeeper, TagView, next_key, read_measure, shift_row};
use crate::pages::stats::{error_on, plural};

/// Ce qu'a donné une action, et à quel étal (`None` : à tous).
type Outcome = (Option<CharacterId>, Result<String, ClientError>);

/// Ce que partagent les volets de l'onglet.
#[derive(Clone, Copy)]
struct Shop {
    campaign: CampaignId,
    auth: Auth,
    market: RwSignal<Option<MarketView>>,
    catalog: RwSignal<Option<ItemCatalogView>>,
    characters: RwSignal<Vec<GmCharacter>>,
    /// Le personnage pour qui le MJ fait affaire, et ce qu'il porte.
    customer: RwSignal<Option<CharacterId>>,
    bag: RwSignal<Vec<InventoryEntry>>,
    busy: RwSignal<bool>,
    failure: RwSignal<Option<ClientError>>,
    /// Ce qu'a donné la dernière action.
    outcome: RwSignal<Option<Outcome>>,
}

impl Shop {
    fn new(campaign: CampaignId) -> Self {
        Self {
            campaign,
            auth: use_auth(),
            market: RwSignal::new(None),
            catalog: RwSignal::new(None),
            characters: RwSignal::new(Vec::new()),
            customer: RwSignal::new(None),
            bag: RwSignal::new(Vec::new()),
            busy: RwSignal::new(false),
            failure: RwSignal::new(None),
            outcome: RwSignal::new(None),
        }
    }

    fn path(self, rest: &str) -> String {
        routes::market(self.campaign, rest)
    }

    fn stall_path(self, merchant: CharacterId, rest: &str) -> String {
        self.path(&format!("/stalls/{merchant}{rest}"))
    }

    fn load(self) {
        spawn_local(async move {
            let loaded = async {
                let market = api::get::<MarketView>(&self.path("")).await?;
                let catalog =
                    api::get::<ItemCatalogView>(&routes::campaign_items(self.campaign)).await?;
                let characters =
                    api::get::<Vec<GmCharacter>>(&routes::campaign_characters(self.campaign))
                        .await?;
                Ok::<_, ClientError>((market, catalog, characters))
            }
            .await;
            match loaded {
                Ok((market, catalog, characters)) => {
                    let _ = self.failure.try_set(None);
                    set_changed(self.characters, characters);
                    set_changed(self.catalog, Some(catalog));
                    set_changed(self.market, Some(market));
                }
                Err(error) => {
                    self.auth.handle(&error);
                    let _ = self.failure.try_set(Some(error));
                }
            }
        });
    }

    /// Mène une action sur un étal (ou sur tous) et dit ce qu'elle a donné.
    fn act(
        self,
        at: Option<CharacterId>,
        done: String,
        work: impl Future<Output = Result<MarketView, ClientError>> + 'static,
    ) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.outcome.set(None);
        spawn_local(async move {
            match work.await {
                Ok(view) => {
                    self.market.set(Some(view));
                    self.outcome
                        .set((!done.is_empty()).then_some((at, Ok(done))));
                }
                Err(error) => {
                    self.auth.handle(&error);
                    self.outcome.set(Some((at, Err(error))));
                    // Stock ou prix changés entre-temps : montrer les vrais.
                    self.load();
                }
            }
            self.busy.set(false);
        });
    }

    fn name_of(self, id: CharacterId) -> String {
        self.characters.with(|list| {
            list.iter()
                .find(|c| c.character.id == id)
                .map_or_else(String::new, |c| c.character.name.clone())
        })
    }

    fn purse_of(self, id: CharacterId) -> Purse {
        self.market.with(|m| {
            m.as_ref()
                .and_then(|m| m.purses.get(&id).cloned())
                .unwrap_or_default()
        })
    }

    fn currencies(self) -> Vec<Currency> {
        self.market
            .with(|m| m.as_ref().map(|m| m.currencies.clone()).unwrap_or_default())
    }

    /// Ce qu'a donné la dernière action sur cet étal.
    fn outcome_view(self, at: Option<CharacterId>) -> impl IntoView {
        move || {
            self.outcome
                .get()
                .filter(|(place, _)| *place == at)
                .map(|(_, result)| match result {
                    Ok(text) => {
                        view! { <p class="notice notice-info" role="status">{text}</p> }.into_any()
                    }
                    Err(error) => view! { <ErrorNotice error=error /> }.into_any(),
                })
        }
    }
}

/// Ne réveille l'écran que si quelque chose a changé.
fn set_changed<T: PartialEq + Send + Sync + 'static>(signal: RwSignal<T>, value: T) {
    if signal
        .try_with_untracked(|now| *now != value)
        .unwrap_or(false)
    {
        signal.set(value);
    }
}

/// Un nombre entier saisi, avec ou sans « % ».
fn read_number<T: FromStr + Default>(text: &str, field: &str, errors: &mut Vec<FieldError>) -> T {
    let cleaned: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '%' | '+'))
        .map(|c| if c == '\u{2212}' { '-' } else { c })
        .collect();
    cleaned.parse().unwrap_or_else(|_| {
        errors.push(FieldError {
            field: field.into(),
            message: "Un nombre entier.".into(),
        });
        T::default()
    })
}

/// Le lot tel que le montre le comptoir ; un prix nul dit qu'il n'est pas en
/// vente.
fn counter_line(
    catalog: &ItemCatalogView,
    currencies: &[Currency],
    settings: &StallSettings,
    line: &StockLine,
) -> Option<StallLineView> {
    let rules = catalog.rules();
    let item = rules.resolve(line.into())?;
    let coinage = Coinage::of(currencies);
    let price = coinage
        .as_ref()
        .and_then(|coinage| settings.sale_price(coinage, &item));
    let deposit = coinage
        .as_ref()
        .zip(price)
        .map(|(coinage, price)| settings.deposit(coinage, price));
    Some(StallLineView {
        id: line.id,
        rarity: rules.rarity(item.rarity).map(Into::into),
        quality: line
            .quality
            .and_then(|id| rules.quality(id))
            .map(Into::into),
        effects: describe_item_effects(
            &item,
            &catalog.stats,
            &catalog.abilities,
            catalog.internal_values,
        ),
        item,
        quantity: line.quantity,
        price: price.unwrap_or(Measure::ZERO),
        deposit: deposit.unwrap_or(Measure::ZERO),
        hold: line
            .reserved
            .map_or(StallHold::Free, |hold| StallHold::Mine {
                character: hold.character,
                deposit: hold.deposit,
            }),
    })
}

/// Onglet « Marchands » de la campagne, côté MJ.
#[component]
pub fn MarketPanel(
    campaign: CampaignId,
    /// Faux tant que l'onglet n'est pas affiché.
    #[prop(into)]
    active: Signal<bool>,
) -> impl IntoView {
    let shop = Shop::new(campaign);
    Effect::new(move |_| {
        if active.get() {
            shop.load();
        }
    });
    refresh_on(
        Topics::Only(&[
            "market",
            "items",
            "rarities",
            "item-qualities",
            "characters",
        ]),
        move || {
            if active.get_untracked() {
                shop.load();
            }
        },
    );

    // Ce que porte le client, relu après chaque affaire.
    Effect::new(move |_| {
        shop.market.track();
        shop.characters.track();
        let Some(character) = shop.customer.get() else {
            shop.bag.set(Vec::new());
            return;
        };
        spawn_local(async move {
            let path = routes::campaign_character_inventory(campaign, character);
            let loaded = api::get::<Vec<InventoryEntry>>(&path).await;
            // Un autre client a pu être choisi entre-temps.
            if shop.customer.try_get_untracked().flatten() != Some(character) {
                return;
            }
            match loaded {
                Ok(entries) => set_changed(shop.bag, entries),
                Err(error) => {
                    shop.auth.handle(&error);
                    shop.bag.set(Vec::new());
                }
            }
        });
    });

    view! {
        {move || shop.failure.get().map(|error| view! { <ErrorNotice error=error /> })}
        <Show when=move || shop.market.with(Option::is_none) && shop.failure.with(Option::is_none)>
            <Loading />
        </Show>
        <Show when=move || shop.market.with(Option::is_some)>
            <div class="campaign-layout">
                <div class="campaign-main">
                    <StallsSection shop=shop />
                </div>
                <aside class="campaign-side">
                    <PursesSection shop=shop />
                    <CurrenciesEditor shop=shop />
                </aside>
            </div>
        </Show>
    }
}

/// Les personnages rangés pour un menu : ceux des joueurs, puis les autres.
/// Les modèles n'ont ni bourse ni inventaire à eux.
fn customer_groups(characters: &[GmCharacter]) -> [(&'static str, Vec<(CharacterId, String)>); 2] {
    let pick = |playable: bool| {
        characters
            .iter()
            .filter(|c| !c.character.role.template && c.character.role.playable() == playable)
            .map(|c| (c.character.id, c.character.name.clone()))
            .collect()
    };
    [
        ("Personnages joueurs", pick(true)),
        ("PNJ et créatures", pick(false)),
    ]
}

/// Un menu de personnages, dont le premier choix dit l'absence de choix.
#[component]
fn CharacterOptions(
    shop: Shop,
    blank: &'static str,
    #[prop(into)] selected: Signal<Option<CharacterId>>,
) -> impl IntoView {
    view! {
        <option value="" selected=move || selected.get().is_none()>{blank}</option>
        {move || shop.characters.with(|list| customer_groups(list)).map(|(label, group)| {
            (!group.is_empty()).then(|| view! {
                <optgroup label=label>
                    {group.into_iter().map(|(id, name)| view! {
                        <option value=id.to_string() selected=move || selected.get() == Some(id)>{name}</option>
                    }).collect_view()}
                </optgroup>
            })
        }).collect_view()}
    }
}

/// Les étals de la campagne.
#[component]
fn StallsSection(shop: Shop) -> impl IntoView {
    let editing = RwSignal::new(None::<CharacterId>);
    let confirm_all = RwSignal::new(false);
    let merchants = Memo::new(move |_| {
        shop.market.with(|m| {
            m.iter()
                .flat_map(|m| &m.stalls)
                .map(|stall| stall.character)
                .collect::<Vec<_>>()
        })
    });
    let stocked = Memo::new(move |_| {
        shop.market.with(|m| {
            m.iter()
                .flat_map(|m| &m.stalls)
                .any(|stall| !stall.settings.offers.is_empty())
        })
    });
    // PNJ qui n'ont pas encore d'étal.
    let free = Memo::new(move |_| {
        merchants.with(|merchants| {
            shop.characters.with(|list| {
                list.iter()
                    .filter(|c| {
                        c.character.role.kind != jdr_core::CharacterKind::Player
                            && !merchants.contains(&c.character.id)
                    })
                    .map(|c| {
                        let name = &c.character.name;
                        let label = if c.character.role.template {
                            format!("{name} (modèle)")
                        } else {
                            name.clone()
                        };
                        (c.character.id, label)
                    })
                    .collect::<Vec<_>>()
            })
        })
    });
    let open = move |merchant: CharacterId| {
        let path = shop.stall_path(merchant, "");
        shop.act(None, String::new(), async move {
            let view = api::put::<_, MarketView>(&path, &StallSettings::default()).await?;
            editing.set(Some(merchant));
            Ok(view)
        });
    };

    view! {
        <section class="panel market">
            <div class="panel-heading">
                <h2>"Étals"</h2>
                <Show when=move || stocked.get()>
                    {move || if confirm_all.get() {
                        view! {
                            <span class="inline-confirm">
                                <button
                                    type="button"
                                    class="button button-small button-primary"
                                    disabled=move || shop.busy.get()
                                    on:click=move |_| {
                                        confirm_all.set(false);
                                        let path = shop.path("/restock");
                                        shop.act(None, "Étals réassortis.".into(), async move {
                                            api::post(&path, &Empty {}).await
                                        });
                                    }
                                >
                                    "Renouveler tous les stocks"
                                </button>
                                <button type="button" class="button button-small" on:click=move |_| confirm_all.set(false)>
                                    "Garder"
                                </button>
                            </span>
                        }
                        .into_any()
                    } else {
                        view! {
                            <button type="button" class="button button-small" on:click=move |_| confirm_all.set(true)>
                                "Réassortir tous les étals…"
                            </button>
                        }
                        .into_any()
                    }}
                </Show>
            </div>
            <p class="muted">
                "Tenez la boutique d'un PNJ : son catalogue dit ce qu'il peut proposer, chaque "
                "réassort tire au sort ce qu'il a ce jour-là. Les objets réservés restent."
            </p>
            {shop.outcome_view(None)}
            <div class="market-bar">
                <label class="field">
                    <span class="field-label">"Nouvel étal"</span>
                    <select
                        class="input"
                        name="new-stall"
                        disabled=move || shop.busy.get() || free.with(Vec::is_empty)
                        on:change=move |ev| {
                            if let Ok(id) = event_target_value(&ev).parse() {
                                open(id);
                            }
                            event_target::<web_sys::HtmlSelectElement>(&ev).set_value("");
                        }
                    >
                        <option value="" selected=true>
                            {move || if free.with(Vec::is_empty) { "Aucun PNJ sans étal" } else { "Choisir le marchand…" }}
                        </option>
                        {move || free.get().into_iter().map(|(id, label)| view! {
                            <option value=id.to_string()>{label}</option>
                        }).collect_view()}
                    </select>
                </label>
                <Show when=move || !merchants.with(Vec::is_empty)>
                    <label class="field">
                        <span class="field-label">"Faire affaire pour"</span>
                        <select
                            class="input"
                            name="customer"
                            on:change=move |ev| shop.customer.set(event_target_value(&ev).parse().ok())
                        >
                            <CharacterOptions shop=shop blank="Personne" selected=shop.customer />
                        </select>
                        {move || shop.customer.get().map(|id| view! {
                            <span class="field-hint">
                                {format!("Bourse : {}", purse_text(&shop.currencies(), &shop.purse_of(id)))}
                            </span>
                        })}
                    </label>
                </Show>
            </div>
            <Show
                when=move || !merchants.with(Vec::is_empty)
                fallback=move || view! {
                    <p class="muted">
                        {move || if free.with(Vec::is_empty) {
                            "Créez d'abord un PNJ dans l'onglet « Personnages »."
                        } else {
                            "Aucun étal pour l'instant."
                        }}
                    </p>
                }
            >
                <div class="stalls">
                    <For
                        each=move || merchants.get()
                        key=|id| *id
                        children=move |merchant| view! { <StallCard shop=shop merchant=merchant editing=editing /> }
                    />
                </div>
            </Show>
        </section>
    }
}

/// L'étal d'un PNJ : son stock, et ce que le MJ peut en faire.
#[component]
fn StallCard(
    shop: Shop,
    merchant: CharacterId,
    editing: RwSignal<Option<CharacterId>>,
) -> impl IntoView {
    let stall = Memo::new(move |_| {
        shop.market.with(|m| {
            m.as_ref()
                .and_then(|m| m.stalls.iter().find(|s| s.character == merchant).cloned())
        })
    });
    let adding = RwSignal::new(false);
    let confirm = RwSignal::new(false);
    let settings = Memo::new(move |_| {
        stall.with(|s| s.as_ref().map(|s| s.settings.clone()).unwrap_or_default())
    });
    let role = Memo::new(move |_| {
        shop.characters.with(|list| {
            list.iter()
                .find(|c| c.character.id == merchant)
                .map(|c| (c.character.portrait, c.character.role.clone()))
        })
    });
    let name = Signal::derive(move || shop.name_of(merchant));
    let portrait = Signal::derive(move || role.with(|r| r.as_ref().and_then(|r| r.0)));
    let ids = Memo::new(move |_| {
        stall.with(|s| {
            s.iter()
                .flat_map(|s| &s.stock)
                .map(|line| line.id)
                .collect::<Vec<_>>()
        })
    });
    // Un réassort remplace ce qui n'est pas réservé.
    let replaceable = move || {
        stall.with(|s| {
            s.iter()
                .flat_map(|s| &s.stock)
                .any(|line| line.reserved.is_none())
        })
    };
    let meta = move || {
        let mut parts = vec![
            match u32::try_from(ids.with(Vec::len)).unwrap_or(u32::MAX) {
                0 => "étal vide".to_owned(),
                n => plural(n, "lot", "lots"),
            },
        ];
        parts.push(
            match settings.with(|s| u32::try_from(s.offers.len()).unwrap_or(u32::MAX)) {
                0 => "pas de catalogue".to_owned(),
                n => format!("catalogue de {}", plural(n, "objet", "objets")),
            },
        );
        if let Some(at) = stall.with(|s| s.as_ref().and_then(|s| s.restocked_at)) {
            parts.push(format!(
                "réassorti le {}",
                js::format_date(&at.to_rfc3339())
            ));
        }
        parts.join(" · ")
    };
    let restock = move || {
        confirm.set(false);
        let path = shop.stall_path(merchant, "/restock");
        shop.act(Some(merchant), "Étal réassorti.".into(), async move {
            api::post(&path, &Empty {}).await
        });
    };
    let toggle_open = move |_| {
        let mut settings = settings.get_untracked();
        settings.open = !settings.open;
        let path = shop.stall_path(merchant, "");
        shop.act(Some(merchant), String::new(), async move {
            api::put(&path, &settings).await
        });
    };
    let counter = Counter {
        gm: true,
        customer: shop.customer.into(),
        purse: Signal::derive(move || {
            shop.customer
                .get()
                .map(|id| shop.purse_of(id))
                .unwrap_or_default()
        }),
        currencies: Signal::derive(move || shop.currencies()),
        busy: shop.busy.into(),
        name_of: Callback::new(move |id| shop.name_of(id)),
        on_deal: Callback::new(move |deal: Deal| {
            // Lever une réservation ne demande pas de client.
            let character = match (shop.customer.get_untracked(), deal) {
                (Some(character), _) => character,
                (None, Deal::Release { .. }) => merchant,
                (None, _) => return,
            };
            let who = untrack(|| shop.name_of(character));
            let done = match deal {
                Deal::Buy { .. } => format!("Vendu à {who}."),
                Deal::Sell { .. } => format!("Acheté à {who}."),
                Deal::Reserve { .. } => format!("Réservé pour {who}."),
                Deal::Release { .. } => "Réservation annulée.".to_owned(),
            };
            let path = shop.stall_path(merchant, "");
            shop.act(Some(merchant), done, async move {
                deal.conclude(&path, character).await
            });
        }),
    };
    let bag = Memo::new(move |_| {
        shop.catalog.with(|catalog| {
            let Some(catalog) = catalog else {
                return Vec::<InventoryLine>::new();
            };
            shop.bag.with(|entries| {
                inventory_lines(catalog.rules(), &catalog.stats, &catalog.abilities, entries)
            })
        })
    });
    let buyback = Memo::new(move |_| settings.with(StallSettings::buyback));
    let line_view = move |id: StockId| {
        let line = Memo::new(move |_| {
            shop.catalog.with(|catalog| {
                let catalog = catalog.as_ref()?;
                stall.with(|stall| {
                    let stall = stall.as_ref()?;
                    let currencies = shop.currencies();
                    counter_line(catalog, &currencies, &stall.settings, stall.line(id)?)
                })
            })
        });
        view! {
            <li class="stock-line">
                {move || line.get().map(|line| view! { <GmLine shop=shop merchant=merchant line=line counter=counter /> })}
            </li>
        }
    };

    let body = move || {
        view! {
            <div class="stall-head">
                <Portrait image=portrait name=name size="portrait-small" />
                <div class="stall-title">
                    <div class="item-title">
                        <span class="stall-name">{name}</span>
                        {move || if settings.with(|s| s.open) {
                            view! { <span class="badge badge-active">"Ouvert"</span> }
                        } else {
                            view! { <span class="badge badge-archived">"Fermé"</span> }
                        }}
                    </div>
                    <span class="item-meta">{meta}</span>
                </div>
                <div class="item-actions">
                    <button type="button" class="button button-small" disabled=move || shop.busy.get() on:click=toggle_open>
                        {move || if settings.with(|s| s.open) { "Fermer" } else { "Ouvrir aux joueurs" }}
                    </button>
                    <Show when=move || settings.with(|s| !s.offers.is_empty())>
                        {move || if confirm.get() {
                            view! {
                                <span class="inline-confirm">
                                    <button
                                        type="button"
                                        class="button button-small button-primary"
                                        disabled=move || shop.busy.get()
                                        on:click=move |_| restock()
                                    >
                                        "Remplacer le stock"
                                    </button>
                                    <button type="button" class="button button-small" on:click=move |_| confirm.set(false)>
                                        "Garder"
                                    </button>
                                </span>
                            }
                            .into_any()
                        } else {
                            view! {
                                <button
                                    type="button"
                                    class="button button-small"
                                    disabled=move || shop.busy.get()
                                    on:click=move |_| if untrack(replaceable) { confirm.set(true) } else { restock() }
                                >
                                    "Réassortir"
                                </button>
                            }
                            .into_any()
                        }}
                    </Show>
                    <button type="button" class="button button-small" on:click=move |_| editing.set(Some(merchant))>
                        "Réglages"
                    </button>
                </div>
            </div>
            {move || {
                let hidden = settings.with(|s| s.open)
                    && role.with(|r| r.as_ref().is_some_and(|(_, role)| !role.shown_as_npc()));
                hidden.then(|| {
                    let template = role.with(|r| r.as_ref().is_some_and(|(_, role)| role.template));
                    view! {
                        <p class="notice notice-info">
                            {if template {
                                "C'est un modèle : seuls les PNJ créés d'après lui tiendront boutique."
                            } else {
                                "Les joueurs ne connaissent pas encore ce PNJ : pour qu'ils voient l'étal, cochez \
                                 « Connu des joueurs » sur sa fiche."
                            }}
                        </p>
                    }
                })
            }}
            <Show when=move || !ids.with(Vec::is_empty)>
                <ul class="stock-list">
                    <For each=move || ids.get() key=|id| *id children=line_view />
                </ul>
            </Show>
            <Show
                when=move || adding.get()
                fallback=move || view! {
                    <div class="form-actions">
                        <button
                            type="button"
                            class="button button-small"
                            disabled={move || {
                                ids.with(Vec::len) >= STOCK_MAX
                                    || shop.catalog.with(|c| c.as_ref().is_none_or(|c| c.items.is_empty()))
                            }}
                            on:click=move |_| adding.set(true)
                        >
                            "Mettre un objet en vente…"
                        </button>
                    </div>
                }
            >
                <StockForm shop=shop merchant=merchant on_close=move || adding.set(false) />
            </Show>
            <Show when=move || buyback.with(Option::is_some) && shop.customer.get().is_some()>
                <details class="advanced">
                    <summary>
                        {move || format!(
                            "Ce que {} peut lui vendre",
                            shop.customer.get().map(|id| shop.name_of(id)).unwrap_or_default(),
                        )}
                    </summary>
                    <SellList lines=bag buyback=buyback counter=counter />
                </details>
            </Show>
        }
    };

    view! {
        <article class="stall">
            <div class="stall-body">
                {shop.outcome_view(Some(merchant))}
                <Show when=move || editing.get() == Some(merchant) fallback=body>
                    <StallEditor
                        shop=shop
                        merchant=merchant
                        stall=stall
                        on_close=move || editing.set(None)
                    />
                </Show>
            </div>
        </article>
    }
}

/// Un lot, vu par le MJ : il en change la quantité, le retire, ou le vend au
/// client choisi.
#[component]
fn GmLine(
    shop: Shop,
    merchant: CharacterId,
    line: StallLineView,
    counter: Counter,
) -> impl IntoView {
    let shown = line.clone();
    let id = line.id;
    let held = line.hold != StallHold::Free;
    let name = line.item.name.clone();
    let paid = matches!(line.hold, StallHold::Mine { deposit, .. } if deposit != Measure::ZERO);
    let quantity = line.quantity;
    let price = line.price;
    // Suit les monnaies : elles peuvent changer sans que le lot ne bouge.
    let meta = Signal::derive(move || {
        if price == Measure::ZERO {
            return "sans valeur : les joueurs ne le voient pas".to_owned();
        }
        let unit = price_text(&shop.currencies(), price);
        if quantity > 1 {
            format!("{unit} l'unité")
        } else {
            unit
        }
    });
    let set_quantity = move |ev: leptos::ev::Event| {
        let text = event_target_value(&ev);
        let Some(count) = text.trim().parse::<u32>().ok().filter(|n| *n >= 1) else {
            event_target::<web_sys::HtmlInputElement>(&ev).set_value(&quantity.to_string());
            return;
        };
        let path = shop.stall_path(merchant, &format!("/stock/{id}"));
        shop.act(Some(merchant), String::new(), async move {
            api::put(&path, &StockQuantity { quantity: count }).await
        });
    };
    let remove = move |_| {
        let path = shop.stall_path(merchant, &format!("/stock/{id}"));
        shop.act(Some(merchant), String::new(), async move {
            api::delete_returning(&path, &Empty {}).await
        });
    };
    view! {
        <GoodsText
            item=shown.item
            rarity=shown.rarity
            quality=shown.quality
            effects=shown.effects
            quantity=1
            meta=meta
        />
        <div class="stock-tools">
            {(!held).then(|| view! {
                <input
                    type="number"
                    class="input deal-quantity"
                    min="1"
                    aria-label=format!("Exemplaires de « {name} » en vente")
                    title="Exemplaires en vente"
                    prop:value=quantity.to_string()
                    disabled=move || shop.busy.get()
                    on:change=set_quantity
                />
            })}
            <button
                type="button"
                class="icon-button"
                title=if paid { "Retirer de l'étal (l'acompte est rendu)" } else { "Retirer de l'étal" }
                aria-label=format!("Retirer « {name} » de l'étal")
                disabled=move || shop.busy.get()
                on:click=remove
            >
                "\u{2715}"
            </button>
        </div>
        <div class="deal">
            <BuyControls line=line counter=counter reserves=true />
        </div>
    }
}

/// Mettre soi-même un objet en vente, à la rareté et à la qualité voulues.
#[component]
fn StockForm(
    shop: Shop,
    merchant: CharacterId,
    on_close: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let item = RwSignal::new(None::<ItemId>);
    let rarity = RwSignal::new(None::<RarityId>);
    let quality = RwSignal::new(None::<QualityId>);
    let quantity = RwSignal::new("1".to_owned());
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);

    // Les raretés où l'objet choisi existe ; rien s'il n'en a qu'une.
    let rarities = Memo::new(move |_| {
        shop.catalog.with(|c| {
            let c = c.as_ref()?;
            let item = c.items.iter().find(|found| Some(found.id) == item.get())?;
            (!item.variants.is_empty()).then(|| {
                c.rarities
                    .iter()
                    .filter(|rarity| item.exists_at(rarity.id))
                    .map(|rarity| (rarity.id, rarity.name.clone(), rarity.id == item.rarity))
                    .collect::<Vec<_>>()
            })
        })
    });
    let qualities = Memo::new(move |_| {
        shop.catalog.with(|c| {
            c.iter()
                .flat_map(|c| &c.qualities)
                .map(|quality| (quality.id, quality.name.clone()))
                .collect::<Vec<_>>()
        })
    });
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        let mut local = Vec::new();
        let count = read_number(&quantity.get_untracked(), "quantity", &mut local);
        let Some(chosen) = item.get_untracked() else {
            local.push(FieldError {
                field: "item".into(),
                message: "Choisissez un objet.".into(),
            });
            errors.set(local);
            return;
        };
        if !local.is_empty() {
            errors.set(local);
            return;
        }
        errors.set(Vec::new());
        busy.set(true);
        let draft = StockDraft {
            item: chosen,
            rarity: rarity.get_untracked(),
            quality: quality.get_untracked(),
            quantity: count,
        };
        spawn_local(async move {
            let path = shop.stall_path(merchant, "/stock");
            match api::post::<_, MarketView>(&path, &draft).await {
                Ok(view) => {
                    shop.market.set(Some(view));
                    on_close();
                }
                Err(error) => {
                    shop.auth.handle(&error);
                    errors.set(error.fields.clone());
                    if error.fields.is_empty() {
                        failure.set(Some(error));
                    }
                    busy.set(false);
                }
            }
        });
    };
    let error = move |field: &'static str| {
        move || {
            error_on(errors, field.into())
                .map(|message| view! { <span class="field-error">{message}</span> })
        }
    };

    view! {
        <form class="give-form" on:submit=submit novalidate>
            <label class="field">
                <span class="field-label">"Objet"</span>
                <select
                    class="input"
                    name="item"
                    class:invalid=move || error_on(errors, "item".into()).is_some()
                    on:change=move |ev| {
                        rarity.set(None);
                        item.set(event_target_value(&ev).parse().ok());
                    }
                >
                    <option value="" selected=true>"Choisir dans le catalogue…"</option>
                    {move || items_by_category(shop, &HashSet::new()).into_iter().map(|(category, items)| view! {
                        <optgroup label=category.plural()>
                            {items.into_iter().map(|(id, name)| view! {
                                <option value=id.to_string()>{name}</option>
                            }).collect_view()}
                        </optgroup>
                    }).collect_view()}
                </select>
                {error("item")}
            </label>
            {move || rarities.get().map(|rarities| view! {
                <label class="field give-choice">
                    <span class="field-label">"Rareté"</span>
                    <select class="input" name="rarity" on:change=move |ev| rarity.set(event_target_value(&ev).parse().ok())>
                        {rarities.into_iter().map(|(id, label, base)| view! {
                            <option value=id.to_string() selected=base>{label}</option>
                        }).collect_view()}
                    </select>
                    {error("rarity")}
                </label>
            })}
            <Show when=move || !qualities.with(Vec::is_empty)>
                <label class="field give-choice">
                    <span class="field-label">"Qualité"</span>
                    <select class="input" name="quality" on:change=move |ev| quality.set(event_target_value(&ev).parse().ok())>
                        <option value="" selected=true>"Ordinaire"</option>
                        {move || qualities.get().into_iter().map(|(id, label)| view! {
                            <option value=id.to_string()>{label}</option>
                        }).collect_view()}
                    </select>
                    {error("quality")}
                </label>
            </Show>
            <label class="field give-quantity">
                <span class="field-label">"Quantité"</span>
                <input
                    type="number"
                    class="input"
                    class:invalid=move || error_on(errors, "quantity".into()).is_some()
                    min="1"
                    bind:value=quantity
                />
                {error("quantity")}
            </label>
            <div class="form-actions">
                <button type="submit" class="button button-primary button-small" disabled=move || busy.get()>
                    "Mettre en vente"
                </button>
                <button type="button" class="button button-small" on:click=move |_| on_close()>"Annuler"</button>
            </div>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
        </form>
    }
}

/// Les objets de la campagne par catégorie, sans ceux de `except`.
fn items_by_category(
    shop: Shop,
    except: &HashSet<ItemId>,
) -> Vec<(ItemCategory, Vec<(ItemId, String)>)> {
    shop.catalog.with(|c| {
        ItemCategory::ALL
            .into_iter()
            .filter_map(|category| {
                let items: Vec<_> = c
                    .iter()
                    .flat_map(|c| &c.items)
                    .filter(|item| item.category == category && !except.contains(&item.id))
                    .map(|item| (item.id, item.name.clone()))
                    .collect();
                (!items.is_empty()).then_some((category, items))
            })
            .collect()
    })
}

/// Un objet du catalogue d'un marchand, en cours de saisie.
#[derive(Debug, Clone, Copy)]
struct OfferRow {
    item: ItemId,
    max: RwSignal<String>,
}

/// Combien en proposer au plus, sauf avis contraire : ce qui se consomme se
/// vend par lots.
fn usual_quantity(category: ItemCategory) -> u32 {
    match category {
        ItemCategory::Consumable | ItemCategory::Resource | ItemCategory::Material => 5,
        _ => 1,
    }
}

/// Les réglages d'un étal et son catalogue. Créé à l'ouverture : la saisie
/// n'est pas effacée par les rafraîchissements de la page.
#[component]
fn StallEditor(
    shop: Shop,
    merchant: CharacterId,
    #[prop(into)] stall: Signal<Option<Stall>>,
    on_close: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let keeper = RowKeeper::provide();
    let form = FormState::new();
    let initial = stall.with_untracked(|s| s.as_ref().map(|s| s.settings.clone()));
    let initial = initial.unwrap_or_default();
    let open = RwSignal::new(initial.open);
    let slots = RwSignal::new(initial.slots.to_string());
    let adjustment = RwSignal::new(initial.adjustment.to_string());
    let max_rarity = RwSignal::new(initial.max_rarity);
    let buys = RwSignal::new(initial.buys);
    let buy_percent = RwSignal::new(initial.buy_percent.to_string());
    let buy_categories = RwSignal::new(initial.buy_categories);
    let resells = RwSignal::new(initial.resells);
    let reserves = RwSignal::new(initial.reserves);
    let deposit_percent = RwSignal::new(initial.deposit_percent.to_string());
    let offers = RwSignal::new(
        initial
            .offers
            .iter()
            .map(|offer| OfferRow {
                item: offer.item,
                max: RwSignal::new(offer.max_quantity.to_string()),
            })
            .collect::<Vec<_>>(),
    );
    let removing = RwSignal::new(false);

    let name = untrack(|| shop.name_of(merchant));
    // Un objet supprimé entre-temps quitte le catalogue.
    Effect::new(move |_| {
        let known: HashSet<ItemId> = shop
            .catalog
            .with(|c| c.iter().flat_map(|c| &c.items).map(|i| i.id).collect());
        if shop.catalog.with_untracked(Option::is_some)
            && offers.with_untracked(|rows| rows.iter().any(|row| !known.contains(&row.item)))
        {
            offers.update(|rows| rows.retain(|row| known.contains(&row.item)));
        }
    });
    let chosen = Memo::new(move |_| {
        offers.with(|rows| rows.iter().map(|row| row.item).collect::<HashSet<_>>())
    });
    let add = move |items: Vec<(ItemId, ItemCategory)>| {
        keeper.keep(|| {
            offers.update(|rows| {
                rows.extend(items.into_iter().map(|(item, category)| OfferRow {
                    item,
                    max: RwSignal::new(usual_quantity(category).to_string()),
                }));
            });
        });
        form.mark();
    };
    let pick = move |value: String| {
        let wanted: Vec<(ItemId, ItemCategory)> = shop.catalog.with_untracked(|c| {
            chosen.with_untracked(|chosen| {
                c.iter()
                    .flat_map(|c| &c.items)
                    .filter(|item| !chosen.contains(&item.id))
                    .filter(|item| item.id.to_string() == value || item.category.code() == value)
                    .map(|item| (item.id, item.category))
                    .collect()
            })
        });
        if !wanted.is_empty() {
            add(wanted);
        }
    };

    // Le prix courant d'un objet du catalogue, à sa rareté de base.
    let number = move |signal: RwSignal<String>| {
        signal.with(|text| read_number::<i32>(text, "", &mut Vec::new()))
    };
    let shelf_price = move |item: ItemId| {
        shop.catalog.with(|c| {
            let item = c.as_ref()?.items.iter().find(|found| found.id == item)?;
            let currencies = shop.currencies();
            let coinage = Coinage::of(&currencies)?;
            let settings = StallSettings {
                adjustment: number(adjustment),
                ..StallSettings::default()
            };
            settings
                .sale_price(&coinage, item)
                .map(|price| coinage.format(price))
        })
    };
    // Racheter plus cher qu'on ne vend ferait la fortune des joueurs.
    let generous = move || buys.get() && number(buy_percent) > 100 + number(adjustment);

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if form.busy.get_untracked() {
            return;
        }
        let mut local = Vec::new();
        let settings = untrack(|| StallSettings {
            open: open.get(),
            slots: read_number(&slots.get(), "slots", &mut local),
            adjustment: read_number(&adjustment.get(), "adjustment", &mut local),
            max_rarity: max_rarity.get(),
            buys: buys.get(),
            buy_percent: read_number(&buy_percent.get(), "buy_percent", &mut local),
            buy_categories: buy_categories.get(),
            resells: resells.get(),
            reserves: reserves.get(),
            deposit_percent: read_number(&deposit_percent.get(), "deposit_percent", &mut local),
            offers: offers.with(|rows| {
                rows.iter()
                    .enumerate()
                    .map(|(n, row)| StallOffer {
                        item: row.item,
                        max_quantity: read_number(
                            &row.max.get(),
                            &format!("offers.{n}.max_quantity"),
                            &mut local,
                        ),
                    })
                    .collect()
            }),
        });
        if !local.is_empty() {
            form.errors.set(local);
            return;
        }
        let checked = shop
            .catalog
            .with_untracked(|c| Some(settings.checked(c.as_ref()?.rules())));
        match checked {
            Some(Ok(settings)) => {
                form.send(
                    shop.stall_path(merchant, ""),
                    settings,
                    move |view: MarketView| {
                        shop.market.set(Some(view));
                        on_close();
                    },
                );
            }
            Some(Err(invalid)) => form.errors.set(invalid.fields),
            None => {}
        }
    };
    let remove = move |_| {
        let path = shop.stall_path(merchant, "");
        on_close();
        shop.act(None, "Étal retiré.".into(), async move {
            api::delete_returning(&path, &Empty {}).await
        });
    };

    let number_field = move |label: &'static str,
                             hint: &'static str,
                             field: &'static str,
                             value: RwSignal<String>| {
        view! {
            <label class="field">
                <span class="field-label">{label}</span>
                <input
                    type="text"
                    inputmode="numeric"
                    class="input"
                    name=field
                    class:invalid=move || error_on(form.errors, field.into()).is_some()
                    autocomplete="off"
                    on:input=move |_| form.mark()
                    bind:value=value
                />
                {(!hint.is_empty()).then(|| view! { <span class="field-hint">{hint}</span> })}
                {move || error_on(form.errors, field.into()).map(|message| view! { <span class="field-error">{message}</span> })}
            </label>
        }
    };
    let check = move |label: &'static str, value: RwSignal<bool>| {
        view! {
            <label class="field-picker-choice">
                <input
                    type="checkbox"
                    prop:checked=move || value.get()
                    on:change=move |ev| {
                        value.set(event_target_checked(&ev));
                        form.mark();
                    }
                />
                <span>{label}</span>
            </label>
        }
    };
    let offer_view = move |row: OfferRow| {
        let item = Memo::new(move |_| {
            shop.catalog.with(|c| {
                let c = c.as_ref()?;
                let item = c.items.iter().find(|item| item.id == row.item)?;
                let mut tags: Vec<jdr_core::ItemTag> = Vec::new();
                for rarity in c.rarities.iter().filter(|rarity| item.exists_at(rarity.id)) {
                    tags.push(rarity.into());
                }
                Some((item.name.clone(), tags))
            })
        });
        let error = move || {
            let index = offers.with(|rows| rows.iter().position(|r| r.item == row.item))?;
            error_on(form.errors, format!("offers.{index}.max_quantity"))
        };
        view! {
            <li class="offer-row">
                <div class="offer-text">
                    {move || item.get().map(|(name, tags)| view! {
                        <span class="item-name">{name}</span>
                        {tags.into_iter().map(|tag| view! { <TagView tag=tag /> }).collect_view()}
                    })}
                    <span class="item-meta">
                        {move || shelf_price(row.item).unwrap_or_else(|| "sans valeur : jamais proposé".to_owned())}
                    </span>
                </div>
                <label class="offer-max">
                    <span>"Jusqu'à"</span>
                    <input
                        type="number"
                        class="input deal-quantity"
                        class:invalid=move || error().is_some()
                        min="1"
                        on:input=move |_| form.mark()
                        bind:value=row.max
                    />
                </label>
                <button
                    type="button"
                    class="icon-button"
                    title="Retirer du catalogue"
                    aria-label=move || format!("Retirer {} du catalogue", item.get().map(|i| i.0).unwrap_or_default())
                    on:click=move |_| {
                        offers.update(|rows| rows.retain(|r| r.item != row.item));
                        form.mark();
                    }
                >
                    "\u{2715}"
                </button>
                {move || error().map(|message| view! { <span class="field-error offer-error">{message}</span> })}
            </li>
        }
    };

    view! {
        <form class="form stall-editor" on:submit=submit novalidate>
            <h3>{format!("Étal : {name}")}</h3>
            {check("Ouvert aux joueurs", open)}
            <fieldset class="item-fieldset">
                <legend>"Ce qu'il vend"</legend>
                <div class="item-editor-grid">
                    {number_field("Objets par réassort", "", "slots", slots)}
                    {number_field("Ajustement des prix (%)", "20 : plus cher d'un cinquième ; −20 : moins cher.", "adjustment", adjustment)}
                    <label class="field">
                        <span class="field-label">"Rareté maximale"</span>
                        <select
                            class="input"
                            name="max_rarity"
                            class:invalid=move || error_on(form.errors, "max_rarity".into()).is_some()
                            on:change=move |ev| {
                                max_rarity.set(event_target_value(&ev).parse().ok());
                                form.mark();
                            }
                        >
                            <option value="" selected=move || max_rarity.get().is_none()>"Aucune limite"</option>
                            {move || shop.catalog.with(|c| c.iter().flat_map(|c| &c.rarities).map(|r| (r.id, r.name.clone())).collect::<Vec<_>>())
                                .into_iter()
                                .map(|(id, label)| view! {
                                    <option value=id.to_string() selected=move || max_rarity.get() == Some(id)>{label}</option>
                                })
                                .collect_view()}
                        </select>
                        {move || error_on(form.errors, "max_rarity".into()).map(|message| view! { <span class="field-error">{message}</span> })}
                    </label>
                </div>
                <p class="field-hint">
                    "À chaque réassort, une rareté est tirée selon sa fréquence (onglet « Objets »), puis "
                    "un objet de cette rareté ; « jusqu'à » est le plus grand nombre d'exemplaires."
                </p>
                <label class="field item-grant-add">
                    <span class="field-label">"Ajouter au catalogue"</span>
                    <select
                        class="input"
                        name="offer"
                        on:change=move |ev| {
                            pick(event_target_value(&ev));
                            event_target::<web_sys::HtmlSelectElement>(&ev).set_value("");
                        }
                    >
                        <option value="" selected=true>"Un objet, ou toute une catégorie…"</option>
                        {move || chosen.with(|chosen| items_by_category(shop, chosen)).into_iter().map(|(category, items)| view! {
                            <optgroup label=category.plural()>
                                <option value=category.code()>
                                    {format!("Tout ajouter : {} ({})", category.plural().to_lowercase(), items.len())}
                                </option>
                                {items.into_iter().map(|(id, name)| view! {
                                    <option value=id.to_string()>{name}</option>
                                }).collect_view()}
                            </optgroup>
                        }).collect_view()}
                    </select>
                </label>
                <Show
                    when=move || !offers.with(Vec::is_empty)
                    fallback=|| view! { <p class="muted">"Catalogue vide : l'étal se garnit à la main."</p> }
                >
                    <ul class="offer-rows">
                        <For each=move || offers.get() key=|row| row.item children=offer_view />
                    </ul>
                    <div class="form-actions">
                        <button
                            type="button"
                            class="button button-small"
                            on:click=move |_| {
                                offers.set(Vec::new());
                                form.mark();
                            }
                        >
                            "Vider le catalogue"
                        </button>
                    </div>
                </Show>
                {move || error_on(form.errors, "offers".into()).map(|message| view! { <span class="field-error">{message}</span> })}
            </fieldset>
            <fieldset class="item-fieldset">
                <legend>"Ce qu'il rachète"</legend>
                {check("Il rachète des objets", buys)}
                <Show when=move || buys.get()>
                    <div class="item-editor-grid">
                        {number_field("Part de la valeur (%)", "Sans l'ajustement des prix ; un objet entamé vaut ce qui lui reste de charges.", "buy_percent", buy_percent)}
                    </div>
                    {check("Ce qu'il rachète rejoint l'étal", resells)}
                    <div>
                        <span class="field-label">"Catégories (aucune cochée : toutes)"</span>
                        <div class="item-slot-choices">
                            {ItemCategory::ALL.into_iter().filter(|c| *c != ItemCategory::Quest).map(|category| view! {
                                <label class="field-picker-choice">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || buy_categories.with(|list| list.contains(&category))
                                        on:change=move |ev| {
                                            let wanted = event_target_checked(&ev);
                                            buy_categories.update(|list| {
                                                list.retain(|c| *c != category);
                                                if wanted {
                                                    list.push(category);
                                                }
                                            });
                                            form.mark();
                                        }
                                    />
                                    <span>{category.plural()}</span>
                                </label>
                            }).collect_view()}
                        </div>
                    </div>
                    <Show when=generous>
                        <p class="notice notice-info" role="status">
                            "Il rachète plus cher qu'il ne vend : un joueur pourrait s'enrichir en "
                            "achetant puis revendant le même objet."
                        </p>
                    </Show>
                </Show>
            </fieldset>
            <fieldset class="item-fieldset">
                <legend>"Réservations"</legend>
                {check("Les joueurs peuvent réserver un objet", reserves)}
                <div class="item-editor-grid">
                    {number_field("Acompte (% du prix)", "Déduit à l'achat, perdu si le joueur renonce. 0 : pas d'acompte.", "deposit_percent", deposit_percent)}
                </div>
            </fieldset>
            {form.footer("Enregistrer l'étal")}
            <div class="form-actions">
                <button type="button" class="button button-small" on:click=move |_| on_close()>"Fermer les réglages"</button>
                {move || if removing.get() {
                    view! {
                        <span class="inline-confirm">
                            <button type="button" class="button button-danger button-small" disabled=move || shop.busy.get() on:click=remove>
                                "Retirer l'étal (acomptes rendus)"
                            </button>
                            <button type="button" class="button button-small" on:click=move |_| removing.set(false)>"Garder"</button>
                        </span>
                    }
                    .into_any()
                } else {
                    view! {
                        <button type="button" class="button button-small" on:click=move |_| removing.set(true)>"Retirer l'étal…"</button>
                    }
                    .into_any()
                }}
            </div>
        </form>
    }
}

/// Des pièces en cours de saisie, une case par monnaie.
#[derive(Clone)]
struct CoinFields(Vec<(Currency, RwSignal<String>)>);

impl CoinFields {
    fn new(currencies: Vec<Currency>, purse: &Purse) -> Self {
        Self(
            currencies
                .into_iter()
                .map(|currency| {
                    let text = match purse.coins(currency.id) {
                        0 => String::new(),
                        coins => coins.to_string(),
                    };
                    (currency, RwSignal::new(text))
                })
                .collect(),
        )
    }

    fn read(&self) -> Result<Purse, FieldError> {
        let mut purse = Purse::default();
        for (currency, text) in &self.0 {
            let text: String =
                text.with_untracked(|text| text.chars().filter(|c| !c.is_whitespace()).collect());
            if text.is_empty() {
                continue;
            }
            let coins = text.parse().map_err(|_| FieldError {
                field: "purse".into(),
                message: format!("{} : un nombre entier de pièces.", currency.name),
            })?;
            purse.set(currency.id, coins);
        }
        Ok(purse)
    }

    fn inputs(&self) -> impl IntoView + use<> {
        self.0
            .iter()
            .map(|(currency, text)| {
                let text = *text;
                view! {
                    <label class="coin-field" title=currency.name.clone()>
                        <input
                            type="text"
                            inputmode="numeric"
                            class="input"
                            placeholder="0"
                            aria-label=currency.name.clone()
                            autocomplete="off"
                            bind:value=text
                        />
                        <span>{currency.symbol.clone()}</span>
                    </label>
                }
            })
            .collect_view()
    }
}

/// Les bourses des personnages, et de quoi les remplir.
#[component]
fn PursesSection(shop: Shop) -> impl IntoView {
    let editing = RwSignal::new(None::<CharacterId>);
    let giving = RwSignal::new(false);
    // Les personnages joueurs, et les autres dès qu'ils ont une pièce.
    let shown = Memo::new(move |_| {
        shop.characters.with(|list| {
            let mut ids: Vec<(bool, CharacterId)> = list
                .iter()
                .filter(|c| !c.character.role.template)
                .map(|c| (!c.character.role.playable(), c.character.id))
                .filter(|(other, id)| !other || !shop.purse_of(*id).is_empty())
                .collect();
            ids.sort_by_key(|(other, _)| *other);
            ids.into_iter().map(|(_, id)| id).collect::<Vec<_>>()
        })
    });
    let coined = move || !shop.currencies().is_empty();
    let row = move |id: CharacterId| {
        view! {
            <li class="purse-row">
                <div class="purse-line">
                    <span>{move || shop.name_of(id)}</span>
                    <span class="purse-amount">{move || purse_text(&shop.currencies(), &shop.purse_of(id))}</span>
                    <button
                        type="button"
                        class="button button-small"
                        disabled=move || !coined()
                        on:click=move |_| editing.update(|now| *now = (*now != Some(id)).then_some(id))
                    >
                        "Modifier"
                    </button>
                </div>
                <Show when=move || editing.get() == Some(id)>
                    <PurseForm shop=shop character=id on_close=move || editing.set(None) />
                </Show>
            </li>
        }
    };
    // Un PNJ sans pièces, choisi dans le menu, se modifie sous la liste.
    let outsider = move || {
        editing
            .get()
            .filter(|id| !shown.with(|shown| shown.contains(id)))
    };
    view! {
        <section class="panel purses-panel">
            <h2>"Bourses"</h2>
            <Show
                when=move || !shown.with(Vec::is_empty)
                fallback=|| view! { <p class="muted">"Aucun personnage joueur pour l'instant."</p> }
            >
                <ul class="purse-rows">
                    <For each=move || shown.get() key=|id| *id children=row />
                </ul>
            </Show>
            {move || outsider().map(|id| view! {
                <div class="purse-row">
                    <strong>{move || shop.name_of(id)}</strong>
                    <PurseForm shop=shop character=id on_close=move || editing.set(None) />
                </div>
            })}
            <Show when=coined fallback=|| view! { <p class="muted">"Créez d'abord une monnaie."</p> }>
                <Show
                    when=move || giving.get()
                    fallback=move || view! {
                        <div class="form-actions">
                            <button
                                type="button"
                                class="button button-small"
                                disabled=move || shop.characters.with(Vec::is_empty)
                                on:click=move |_| giving.set(true)
                            >
                                "Donner de l'argent…"
                            </button>
                        </div>
                    }
                >
                    <GiveCoinsForm shop=shop on_close=move || giving.set(false) />
                </Show>
                <label class="field">
                    <span class="field-label">"Bourse d'un autre personnage"</span>
                    <select
                        class="input"
                        on:change=move |ev| {
                            if let Ok(id) = event_target_value(&ev).parse() {
                                editing.set(Some(id));
                            }
                            event_target::<web_sys::HtmlSelectElement>(&ev).set_value("");
                        }
                    >
                        <option value="" selected=true>"Choisir…"</option>
                        {move || shop.characters.with(|list| {
                            let shown = shown.get();
                            list.iter()
                                .filter(|c| !c.character.role.template && !shown.contains(&c.character.id))
                                .map(|c| view! {
                                    <option value=c.character.id.to_string()>{c.character.name.clone()}</option>
                                })
                                .collect_view()
                        })}
                    </select>
                </label>
            </Show>
        </section>
    }
}

/// Envoi d'un petit formulaire de pièces ; les erreurs de champ se lisent
/// d'un bloc.
#[derive(Clone, Copy)]
struct CoinForm {
    shop: Shop,
    error: RwSignal<Option<String>>,
    busy: RwSignal<bool>,
}

impl CoinForm {
    fn new(shop: Shop) -> Self {
        Self {
            shop,
            error: RwSignal::new(None),
            busy: RwSignal::new(false),
        }
    }

    fn send(
        self,
        work: impl Future<Output = Result<MarketView, ClientError>> + 'static,
        on_close: impl Fn() + 'static,
    ) {
        self.error.set(None);
        self.busy.set(true);
        spawn_local(async move {
            match work.await {
                Ok(view) => {
                    self.shop.market.set(Some(view));
                    on_close();
                }
                Err(error) => {
                    self.shop.auth.handle(&error);
                    let field = error.fields.first().map(|field| field.message.clone());
                    self.error.set(Some(field.unwrap_or(error.message)));
                    self.busy.set(false);
                }
            }
        });
    }

    fn footer(
        self,
        label: &'static str,
        on_close: impl Fn() + Copy + Send + 'static,
    ) -> impl IntoView {
        view! {
            {move || self.error.get().map(|message| view! { <p class="field-error" role="alert">{message}</p> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary button-small" disabled=move || self.busy.get()>
                    {label}
                </button>
                <button type="button" class="button button-small" on:click=move |_| on_close()>"Annuler"</button>
            </div>
        }
    }
}

/// Fixer ce que contient une bourse.
#[component]
fn PurseForm(
    shop: Shop,
    character: CharacterId,
    on_close: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let form = CoinForm::new(shop);
    let fields = untrack(|| CoinFields::new(shop.currencies(), &shop.purse_of(character)));
    let inputs = fields.inputs();
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if form.busy.get_untracked() {
            return;
        }
        match fields.read() {
            Ok(purse) => {
                let path = shop.path(&format!("/purses/{character}"));
                form.send(async move { api::put(&path, &purse).await }, on_close);
            }
            Err(error) => form.error.set(Some(error.message)),
        }
    };
    view! {
        <form class="coin-form" on:submit=submit novalidate>
            <div class="coin-fields">{inputs}</div>
            {form.footer("Enregistrer", on_close)}
        </form>
    }
}

/// Donner la même somme à plusieurs personnages : récompense, butin partagé.
#[component]
fn GiveCoinsForm(shop: Shop, on_close: impl Fn() + Copy + Send + Sync + 'static) -> impl IntoView {
    let form = CoinForm::new(shop);
    let fields = untrack(|| CoinFields::new(shop.currencies(), &Purse::default()));
    let inputs = fields.inputs();
    let groups = shop.characters.with_untracked(|list| customer_groups(list));
    // Le plus souvent, c'est pour tout le groupe.
    let chosen = RwSignal::new(groups[0].1.iter().map(|(id, _)| *id).collect::<Vec<_>>());
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if form.busy.get_untracked() {
            return;
        }
        let coins = match fields.read() {
            Ok(coins) => coins,
            Err(error) => {
                form.error.set(Some(error.message));
                return;
            }
        };
        let gift = GiveCoins {
            characters: chosen.get_untracked(),
            coins,
        };
        let path = shop.path("/give");
        form.send(async move { api::post(&path, &gift).await }, on_close);
    };
    view! {
        <form class="coin-form" on:submit=submit novalidate>
            <span class="field-label">"Chacun reçoit"</span>
            <div class="coin-fields">{inputs}</div>
            {groups.into_iter().filter(|(_, group)| !group.is_empty()).map(|(label, group)| view! {
                <fieldset class="item-fieldset">
                    <legend>{label}</legend>
                    <div class="item-slot-choices">
                        {group.into_iter().map(|(id, name)| view! {
                            <label class="field-picker-choice">
                                <input
                                    type="checkbox"
                                    prop:checked=move || chosen.with(|chosen| chosen.contains(&id))
                                    on:change=move |ev| {
                                        let wanted = event_target_checked(&ev);
                                        chosen.update(|chosen| {
                                            chosen.retain(|c| *c != id);
                                            if wanted {
                                                chosen.push(id);
                                            }
                                        });
                                    }
                                />
                                <span>{name}</span>
                            </label>
                        }).collect_view()}
                    </div>
                </fieldset>
            }).collect_view()}
            {form.footer("Donner", on_close)}
        </form>
    }
}

/// Une monnaie en cours de saisie.
#[derive(Debug, Clone, Copy)]
struct CurrencyRow {
    key: u32,
    id: Option<CurrencyId>,
    name: RwSignal<String>,
    symbol: RwSignal<String>,
    value: RwSignal<String>,
}

impl CurrencyRow {
    fn new(currency: CurrencyDraft) -> Self {
        Self {
            key: next_key(),
            id: currency.id,
            name: RwSignal::new(currency.name),
            symbol: RwSignal::new(currency.symbol),
            value: RwSignal::new(currency.value.map(|v| v.to_string()).unwrap_or_default()),
        }
    }
}

fn currency_rows(currencies: &[Currency]) -> Vec<CurrencyRow> {
    currencies
        .iter()
        .map(|currency| CurrencyRow::new(currency.into()))
        .collect()
}

/// Les monnaies de la campagne et leurs taux.
#[component]
fn CurrenciesEditor(shop: Shop) -> impl IntoView {
    let keeper = RowKeeper::provide();
    let form = FormState::new();
    let rows = RwSignal::new(Vec::<CurrencyRow>::new());
    let stored = Memo::new(move |_| shop.currencies());
    // Suit ce qui est enregistré, sans effacer une saisie en cours.
    Effect::new(move |_| {
        let stored = stored.get();
        if !form.dirty.get_untracked() {
            rows.set(keeper.keep(|| currency_rows(&stored)));
        }
    });

    // Personnages qui perdraient des pièces.
    let losing = Memo::new(move |_| {
        shop.market.with(|m| {
            rows.with(|rows| {
                m.iter()
                    .flat_map(|m| &m.currency_usage)
                    .filter(|(id, _)| !rows.iter().any(|row| row.id == Some(**id)))
                    .map(|(_, count)| *count)
                    .max()
                    .unwrap_or(0)
            })
        })
    });

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if form.busy.get_untracked() {
            return;
        }
        let mut local = Vec::new();
        let currencies = untrack(|| {
            rows.get()
                .iter()
                .enumerate()
                .map(|(n, row)| CurrencyDraft {
                    id: row.id,
                    name: row.name.get(),
                    symbol: row.symbol.get(),
                    value: read_measure(
                        &row.value.get(),
                        &format!("currencies.{n}.value"),
                        &mut local,
                    ),
                })
                .collect()
        });
        if !local.is_empty() {
            form.errors.set(local);
            return;
        }
        match (CurrenciesDraft { currencies }).normalized() {
            Ok(draft) => form.send(shop.path("/currencies"), draft, move |view: MarketView| {
                rows.set(keeper.keep(|| currency_rows(&view.currencies)));
                shop.market.set(Some(view));
            }),
            Err(invalid) => form.errors.set(invalid.fields),
        }
    };
    let add = move |currency: CurrencyDraft| {
        let row = keeper.keep(|| CurrencyRow::new(currency));
        rows.update(|rows| rows.push(row));
        form.mark();
    };

    let row_view = move |row: CurrencyRow| {
        let key = row.key;
        let index = Memo::new(move |_| {
            rows.with(|rows| rows.iter().position(|r| r.key == key).unwrap_or(0))
        });
        let error = move |field: &'static str| {
            error_on(form.errors, format!("currencies.{}.{field}", index.get()))
        };
        let move_by = move |delta: isize| {
            shift_row(rows, key, |row| row.key, delta);
            form.mark();
        };
        view! {
            <li class="tag-row">
                <div class="currency-row">
                    <input
                        class="input"
                        class:invalid=move || error("name").is_some()
                        aria-label="Nom de la monnaie"
                        placeholder="Nom"
                        autocomplete="off"
                        on:input=move |_| form.mark()
                        bind:value=row.name
                    />
                    <div class="slot-row-actions">
                        <button
                            type="button"
                            class="icon-button"
                            aria-label=move || format!("Monter {}", row.name.get())
                            disabled=move || index.get() == 0
                            on:click=move |_| move_by(-1)
                        >
                            "\u{2191}"
                        </button>
                        <button
                            type="button"
                            class="icon-button"
                            aria-label=move || format!("Descendre {}", row.name.get())
                            disabled=move || rows.with(|rows| index.get() + 1 >= rows.len())
                            on:click=move |_| move_by(1)
                        >
                            "\u{2193}"
                        </button>
                        <button
                            type="button"
                            class="icon-button"
                            aria-label=move || format!("Supprimer {}", row.name.get())
                            on:click=move |_| {
                                rows.update(|rows| rows.retain(|r| r.key != key));
                                form.mark();
                            }
                        >
                            "\u{2715}"
                        </button>
                    </div>
                </div>
                <div class="tag-row-factors">
                    <label class="tag-factor">
                        <span>"Abrégé"</span>
                        <input
                            class="input"
                            class:invalid=move || error("symbol").is_some()
                            autocomplete="off"
                            on:input=move |_| form.mark()
                            bind:value=row.symbol
                        />
                    </label>
                    <label class="tag-factor">
                        <span>"Vaut"</span>
                        <input
                            type="text"
                            inputmode="decimal"
                            class="input"
                            class:invalid=move || error("value").is_some()
                            placeholder="hors change"
                            autocomplete="off"
                            on:input=move |_| form.mark()
                            bind:value=row.value
                        />
                    </label>
                </div>
                {move || {
                    ["name", "symbol", "value"]
                        .into_iter()
                        .filter_map(error)
                        .map(|message| view! { <span class="field-error">{message}</span> })
                        .collect_view()
                }}
            </li>
        }
    };

    view! {
        <form class="panel form tags-editor" on:submit=submit novalidate>
            <h2>"Monnaies"</h2>
            <p class="muted">
                "Ce que vaut une pièce, dans la même unité que la valeur des objets : avec une pièce "
                "d'or à 1, un objet de valeur 12 coûte 12 pièces d'or. Les marchands rendent la "
                "monnaie. Sans valeur, une pièce reste hors du change : on la donne, on ne paie pas avec."
            </p>
            <ol class="tag-rows">
                <For each=move || rows.get() key=|row| row.key children=row_view />
            </ol>
            <Show when=move || rows.with(Vec::is_empty)>
                <p class="muted">"Aucune monnaie : les marchands ne peuvent rien vendre."</p>
            </Show>
            {move || error_on(form.errors, "currencies".into()).map(|message| view! { <p class="field-error">{message}</p> })}
            <div class="form-actions">
                <button
                    type="button"
                    class="button button-small"
                    disabled={move || rows.with(|rows| rows.len() >= CURRENCIES_MAX)}
                    on:click=move |_| add(CurrencyDraft { id: None, name: String::new(), symbol: String::new(), value: None })
                >
                    "Ajouter une monnaie"
                </button>
                <Show when=move || rows.with(Vec::is_empty)>
                    <button
                        type="button"
                        class="button button-small"
                        on:click=move |_| default_currencies().into_iter().for_each(add)
                    >
                        "Or, argent, cuivre"
                    </button>
                </Show>
            </div>
            <Show when={move || form.dirty.get() && losing.get() > 0}>
                <p class="notice notice-info" role="status">
                    {move || match losing.get() {
                        1 => "Un personnage perdra ses pièces de cette monnaie.".to_owned(),
                        n => format!("{n} personnages perdront leurs pièces."),
                    }}
                </p>
            </Show>
            {form.footer("Enregistrer les monnaies")}
        </form>
    }
}
