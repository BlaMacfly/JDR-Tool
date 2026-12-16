//! Bourse et marchands, vus par un joueur : ce que ses personnages ont
//! d'argent, et les étals ouverts des marchands qu'ils connaissent.

use jdr_core::{CampaignId, CharacterId};
use jdr_shared::{OwnCharacter, PlayerMarket, StallView, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::{self, ClientError};
use crate::auth::use_auth;
use crate::components::{ErrorNotice, Portrait};
use crate::live::{Topics, refresh_on};
use crate::pages::counter::{
    BuyControls, Counter, Deal, GoodsText, SellList, price_text, purse_text,
};
use crate::pages::stats::plural;

/// La section « Bourse et marchands » de la page du joueur. Rien ne s'affiche
/// tant qu'il n'a ni pièces ni marchand où les dépenser.
#[component]
pub fn PlayerMarketPanel(
    campaign: CampaignId,
    /// Ses personnages, avec leur inventaire.
    #[prop(into)]
    characters: Signal<Vec<OwnCharacter>>,
    on_changed: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let market = RwSignal::new(None::<PlayerMarket>);
    let failure = RwSignal::new(None::<ClientError>);
    // Ce qu'a donné la dernière affaire, et à quel étal.
    let outcome = RwSignal::new(None::<(CharacterId, Result<&'static str, ClientError>)>);
    let busy = RwSignal::new(false);
    let chosen = RwSignal::new(None::<CharacterId>);

    let load = move || {
        spawn_local(async move {
            match api::get::<PlayerMarket>(&routes::player_market(campaign, "")).await {
                Ok(view) => {
                    let _ = failure.try_set(None);
                    if market
                        .try_with_untracked(|m| m.as_ref() != Some(&view))
                        .unwrap_or(false)
                    {
                        market.set(Some(view));
                    }
                }
                Err(error) => {
                    auth.handle(&error);
                    let _ = failure.try_set(Some(error));
                }
            }
        });
    };
    load();
    refresh_on(
        Topics::Only(&[
            "market",
            "items",
            "rarities",
            "item-qualities",
            "characters",
        ]),
        load,
    );

    let customer = Memo::new(move |_| {
        characters.with(|list| {
            let chosen = chosen.get();
            list.iter()
                .find(|c| Some(c.id) == chosen)
                .or_else(|| list.first())
                .map(|c| c.id)
        })
    });
    let currencies = Memo::new(move |_| {
        market.with(|m| m.as_ref().map(|m| m.currencies.clone()).unwrap_or_default())
    });
    let purse_of = move |id: CharacterId| {
        market.with(|m| {
            m.as_ref()
                .and_then(|m| m.purses.get(&id).cloned())
                .unwrap_or_default()
        })
    };
    let purse = Memo::new(move |_| customer.get().map(purse_of).unwrap_or_default());
    let inventory = Memo::new(move |_| {
        characters.with(|list| {
            list.iter()
                .find(|c| Some(c.id) == customer.get())
                .map(|c| c.inventory.clone())
                .unwrap_or_default()
        })
    });
    let name_of = Callback::new(move |id: CharacterId| {
        characters.with(|list| {
            list.iter()
                .find(|c| c.id == id)
                .map_or_else(String::new, |c| c.name.clone())
        })
    });

    let deal_at = move |merchant: CharacterId, deal: Deal| {
        let Some(character) = customer.get_untracked() else {
            return;
        };
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        outcome.set(None);
        spawn_local(async move {
            let stall = routes::player_market(campaign, &format!("/stalls/{merchant}"));
            match deal.conclude::<PlayerMarket>(&stall, character).await {
                Ok(view) => {
                    market.set(Some(view));
                    outcome.set(Some((
                        merchant,
                        Ok(match deal {
                            Deal::Buy { .. } => "Acheté : c'est dans votre inventaire.",
                            Deal::Sell { .. } => "Vendu.",
                            Deal::Reserve { .. } => "Réservé : le marchand vous le garde.",
                            Deal::Release { .. } => "Réservation annulée.",
                        }),
                    )));
                    on_changed();
                }
                Err(error) => {
                    auth.handle(&error);
                    outcome.set(Some((merchant, Err(error))));
                    // Vendu à un autre, prix changé : montrer l'étal du moment.
                    load();
                }
            }
            busy.set(false);
        });
    };

    let merchants = Memo::new(move |_| {
        market.with(|m| {
            m.as_ref()
                .map(|m| m.stalls.iter().map(|s| s.merchant).collect::<Vec<_>>())
                .unwrap_or_default()
        })
    });
    let useful = move || {
        market.with(|m| {
            m.as_ref()
                .is_some_and(|m| !m.stalls.is_empty() || m.purses.values().any(|p| !p.is_empty()))
        })
    };

    let purses = move || {
        let many = characters.with(|list| list.len() > 1);
        characters.with(|list| {
            list.iter()
                .map(|c| {
                    let text = currencies.with(|all| purse_text(all, &purse_of(c.id)));
                    view! {
                        <div class="purse-line">
                            <dt>{if many { c.name.clone() } else { "Bourse".to_owned() }}</dt>
                            <dd>{text}</dd>
                        </div>
                    }
                })
                .collect_view()
        })
    };

    let stall_view = move |merchant: CharacterId| {
        let stall = Memo::new(move |_| {
            market.with(|m| {
                m.as_ref()
                    .and_then(|m| m.stalls.iter().find(|s| s.merchant == merchant).cloned())
            })
        });
        let counter = Counter {
            gm: false,
            customer: customer.into(),
            purse: purse.into(),
            currencies: currencies.into(),
            busy: busy.into(),
            name_of,
            on_deal: Callback::new(move |deal| deal_at(merchant, deal)),
        };
        view! { <StallPanel stall=stall counter=counter inventory=inventory outcome=outcome /> }
    };

    view! {
        <Show when=move || failure.with(Option::is_some) || useful()>
            <div class="panel market">
                <h2>"Bourse et marchands"</h2>
                {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
                <Show when=move || !characters.with(Vec::is_empty)>
                    <dl class="purses">{purses}</dl>
                </Show>
                <Show when=move || !merchants.with(Vec::is_empty) && characters.with(|c| c.len() > 1)>
                    <label class="field field-inline">
                        <span class="field-label">"Qui fait affaire ?"</span>
                        <select
                            class="input"
                            on:change=move |ev| chosen.set(event_target_value(&ev).parse().ok())
                        >
                            {move || characters.get().into_iter().map(|c| view! {
                                <option value=c.id.to_string() selected=customer.get_untracked() == Some(c.id)>{c.name}</option>
                            }).collect_view()}
                        </select>
                    </label>
                </Show>
                <Show when=move || characters.with(Vec::is_empty) && !merchants.with(Vec::is_empty)>
                    <p class="muted">"Il vous faut un personnage pour faire affaire."</p>
                </Show>
                <For each=move || merchants.get() key=|id| *id children=stall_view />
            </div>
        </Show>
    }
}

/// Un étal, replié tant que le joueur ne s'y arrête pas.
#[component]
fn StallPanel(
    #[prop(into)] stall: Signal<Option<StallView>>,
    counter: Counter,
    #[prop(into)] inventory: Signal<Vec<jdr_core::InventoryLine>>,
    outcome: RwSignal<Option<(CharacterId, Result<&'static str, ClientError>)>>,
) -> impl IntoView {
    let pick = move |f: fn(&StallView) -> String| {
        Signal::derive(move || stall.with(|s| s.as_ref().map(f).unwrap_or_default()))
    };
    let name = pick(|s| s.name.clone());
    let concept = pick(|s| s.concept.clone());
    let portrait = Signal::derive(move || stall.with(|s| s.as_ref().and_then(|s| s.portrait)));
    let reserves = Memo::new(move |_| stall.with(|s| s.as_ref().is_some_and(|s| s.reserves)));
    let buyback = Memo::new(move |_| stall.with(|s| s.as_ref().and_then(|s| s.buyback.clone())));
    let ids = Memo::new(move |_| {
        stall.with(|s| {
            s.as_ref()
                .map(|s| s.lines.iter().map(|line| line.id).collect::<Vec<_>>())
                .unwrap_or_default()
        })
    });
    let merchant = Memo::new(move |_| stall.with(|s| s.as_ref().map(|s| s.merchant)));
    let count = move || match u32::try_from(ids.with(Vec::len)).unwrap_or(u32::MAX) {
        0 => "étal vide".to_owned(),
        n => plural(n, "article", "articles"),
    };
    let line_view = move |id| {
        let line = Memo::new(move |_| {
            stall.with(|s| {
                s.as_ref()
                    .and_then(|s| s.lines.iter().find(|line| line.id == id).cloned())
            })
        });
        view! {
            <li class="stock-line">
                {move || line.get().map(|line| {
                    let shown = line.clone();
                    let unit = counter.currencies.with(|all| price_text(all, line.price));
                    let meta = if line.quantity > 1 { format!("{unit} l'unité") } else { unit };
                    view! {
                        <GoodsText
                            item=shown.item
                            rarity=shown.rarity
                            quality=shown.quality
                            effects=shown.effects
                            quantity=shown.quantity
                            meta=meta
                        />
                        <div class="deal">
                            <BuyControls line=line counter=counter reserves=reserves.get() />
                        </div>
                    }
                })}
            </li>
        }
    };
    view! {
        <details class="stall">
            <summary>
                <Portrait image=portrait name=name size="portrait-small" />
                <span class="stall-title">
                    <span class="stall-name">{name}</span>
                    <span class="item-meta">
                        {move || concept.with(|text| if text.is_empty() { count() } else { format!("{text} · {}", count()) })}
                    </span>
                </span>
            </summary>
            <div class="stall-body">
                {move || {
                    outcome
                        .get()
                        .filter(|(at, _)| Some(*at) == merchant.get())
                        .map(|(_, result)| match result {
                            Ok(text) => view! { <p class="notice notice-info" role="status">{text}</p> }.into_any(),
                            Err(error) => view! { <ErrorNotice error=error /> }.into_any(),
                        })
                }}
                <Show
                    when=move || !ids.with(Vec::is_empty)
                    fallback=|| view! { <p class="muted">"Rien à vendre pour le moment."</p> }
                >
                    <ul class="stock-list">
                        <For each=move || ids.get() key=|id| *id children=line_view />
                    </ul>
                </Show>
                <Show when=move || buyback.with(Option::is_some) && counter.customer.get().is_some()>
                    <details class="advanced">
                        <summary>"Vendre à ce marchand"</summary>
                        <SellList lines=inventory buyback=buyback counter=counter />
                    </details>
                </Show>
            </div>
        </details>
    }
}
