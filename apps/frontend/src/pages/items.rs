//! Objets dans l'interface : le catalogue de la campagne (onglet « Objets »
//! du MJ), les variantes d'un objet selon sa rareté, les emplacements
//! d'équipement, et le don d'un objet à un personnage.

use jdr_core::inventory::{
    CHARGES_MAX, ITEM_EFFECTS_MAX, ITEMS_MAX, SLOT_CAPACITY_MAX, SLOTS_MAX, default_slots,
    describe_item_effects,
};
use jdr_core::{
    AbilityId, CampaignId, CharacterId, EquipmentSlotId, FieldError, ItemCategory, ItemDefinition,
    ItemDraft, ItemId, ItemPick, ItemTag, ItemVariant, QualityId, RarityId, SlotDraft, SlotsDraft,
};
use jdr_shared::{Empty, GiveItem, GmCharacter, ItemCatalogView, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::{self, ClientError};
use crate::auth::use_auth;
use crate::components::{ErrorNotice, ImagePicker, Loading};
use crate::pages::inventory::{ItemThumb, measures};
use crate::pages::rarities::{
    ModifierFields, ModifierRow, QualitiesEditor, RaritiesEditor, RowKeeper, TagView,
    modifier_rows, next_key, read_measure, read_modifiers,
};
use crate::pages::stats::{error_on, plural};

/// Onglet « Objets » de la campagne, côté MJ.
#[component]
pub fn ItemsPanel(
    campaign: CampaignId,
    /// Faux tant que l'onglet n'est pas affiché.
    #[prop(into)]
    active: Signal<bool>,
) -> impl IntoView {
    let auth = use_auth();
    let catalog = RwSignal::new(None::<ItemCatalogView>);
    let characters = RwSignal::new(Vec::<(CharacterId, String)>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let creating = RwSignal::new(false);
    let editing = RwSignal::new(None::<ItemId>);
    let giving = RwSignal::new(None::<ItemId>);
    let notice = RwSignal::new(None::<String>);
    let search = RwSignal::new(String::new());

    // Rechargé à chaque ouverture de l'onglet : statistiques, capacités et
    // personnages ont pu changer entre-temps.
    Effect::new(move |_| {
        if !active.get() {
            return;
        }
        spawn_local(async move {
            let loaded = async {
                let view = api::get::<ItemCatalogView>(&routes::campaign_items(campaign)).await?;
                let list =
                    api::get::<Vec<GmCharacter>>(&routes::campaign_characters(campaign)).await?;
                Ok::<_, ClientError>((view, list))
            }
            .await;
            match loaded {
                Ok((view, list)) => {
                    failure.set(None);
                    characters.set(
                        list.into_iter()
                            .map(|c| (c.character.id, c.character.name))
                            .collect(),
                    );
                    catalog.set(Some(view));
                }
                Err(error) => {
                    auth.handle(&error);
                    failure.set(Some(error));
                }
            }
        });
    });

    let on_saved = move |view: ItemCatalogView| catalog.set(Some(view));
    let count = Memo::new(move |_| catalog.with(|c| c.as_ref().map_or(0, |c| c.items.len())));
    let groups = Memo::new(move |_| {
        let needle = search.with(|s| s.trim().to_lowercase());
        catalog.with(|view| {
            let Some(view) = view else {
                return Vec::new();
            };
            ItemCategory::ALL
                .into_iter()
                .filter_map(|category| {
                    let ids: Vec<ItemId> = view
                        .items
                        .iter()
                        .filter(|item| {
                            item.category == category
                                && (needle.is_empty() || item.name.to_lowercase().contains(&needle))
                        })
                        .map(|item| item.id)
                        .collect();
                    (!ids.is_empty()).then_some((category, ids))
                })
                .collect::<Vec<_>>()
        })
    });

    // Chaque fiche suit le catalogue par son identifiant : un éditeur ouvert
    // survit au rechargement du catalogue (illustration envoyée, onglet
    // rouvert).
    let item_card = move |id: ItemId| {
        let item = Memo::new(move |_| {
            catalog.with(|c| {
                c.as_ref()
                    .and_then(|c| c.items.iter().find(|item| item.id == id).cloned())
            })
        });
        let used = Memo::new(move |_| {
            catalog.with(|c| {
                c.as_ref()
                    .and_then(|c| c.usage.get(&id).copied())
                    .unwrap_or(0)
            })
        });
        let described = Memo::new(move |_| {
            catalog.with(|c| {
                c.as_ref()
                    .and_then(|c| {
                        let item = c.items.iter().find(|item| item.id == id)?;
                        let slots: Vec<String> = c
                            .slots
                            .iter()
                            .filter(|slot| item.slots.contains(&slot.id))
                            .map(|slot| slot.name.clone())
                            .collect();
                        let tag = |id: RarityId| c.rules().rarity(id).map(ItemTag::from);
                        let others: Vec<ItemTag> = item
                            .variants
                            .iter()
                            .filter_map(|variant| tag(variant.rarity))
                            .collect();
                        Some((
                            describe_item_effects(item, &c.stats, &c.abilities, c.internal_values),
                            slots,
                            tag(item.rarity),
                            others,
                        ))
                    })
                    .unwrap_or_default()
            })
        });
        let summary = move || {
            item.get().map(|item| {
                let (effects, slots, rarity, others) = described.get();
                let mut meta = Vec::new();
                let facts = measures(&item);
                if !facts.is_empty() {
                    meta.push(facts);
                }
                if let Some(charges) = item.charges {
                    meta.push(plural(charges, "charge", "charges"));
                }
                if !slots.is_empty() {
                    meta.push(format!("s'équipe : {}", slots.join(", ")));
                }
                let used = used.get();
                if used > 0 {
                    meta.push(format!(
                        "détenu par {}",
                        plural(used, "personnage", "personnages")
                    ));
                }
                view! {
                    <div class="item-summary">
                        <ItemThumb image=item.image category=item.category large=true />
                        <div class="item-text">
                            <div class="item-title">
                                <span class="item-name">{item.name.clone()}</span>
                                {rarity.map(|tag| view! { <TagView tag=tag /> })}
                            </div>
                            {(!others.is_empty()).then(|| view! {
                                <span class="item-others">
                                    "Existe aussi en "
                                    {others.into_iter().map(|tag| view! { <TagView tag=tag /> }).collect_view()}
                                </span>
                            })}
                            {(!meta.is_empty()).then(|| view! {
                                <span class="item-meta">{meta.join(" · ")}</span>
                            })}
                            {(!item.properties.is_empty()).then(|| view! {
                                <ul class="chips">
                                    {item.properties.iter().map(|p| view! { <li class="chip">{p.clone()}</li> }).collect_view()}
                                </ul>
                            })}
                            {(!effects.is_empty()).then(|| view! {
                                <ul class="item-effect-lines">
                                    {effects.into_iter().map(|line| view! { <li>{line}</li> }).collect_view()}
                                </ul>
                            })}
                            {(!item.description.is_empty()).then(|| view! {
                                <p class="item-description">{item.description.clone()}</p>
                            })}
                        </div>
                        <div class="item-actions">
                            <button
                                type="button"
                                class="button button-small"
                                disabled=move || characters.with(Vec::is_empty)
                                title=move || {
                                    if characters.with(Vec::is_empty) { "Aucun personnage dans la campagne." } else { "" }
                                }
                                on:click=move |_| {
                                    editing.set(None);
                                    notice.set(None);
                                    giving.set(Some(id));
                                }
                            >
                                "Donner…"
                            </button>
                            <button
                                type="button"
                                class="button button-small"
                                on:click=move |_| {
                                    creating.set(false);
                                    giving.set(None);
                                    notice.set(None);
                                    editing.set(Some(id));
                                }
                            >
                                "Modifier"
                            </button>
                        </div>
                    </div>
                }
            })
        };
        view! {
            <li class="item-card">
                <Show when=move || editing.get() == Some(id) fallback=summary>
                    {move || item.get_untracked().map(|item| view! {
                        <ItemEditor
                            campaign=campaign
                            item=Some(item)
                            catalog=catalog
                            usage=used.get_untracked()
                            on_saved=on_saved
                            on_close=move || editing.set(None)
                        />
                    })}
                </Show>
                <Show when=move || giving.get() == Some(id)>
                    <GiveForm
                        campaign=campaign
                        item=id
                        catalog=catalog
                        characters=characters
                        on_given=move |view, message| {
                            on_saved(view);
                            notice.set(Some(message));
                        }
                        on_close=move || giving.set(None)
                    />
                </Show>
            </li>
        }
    };

    view! {
        {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
        <Show when=move || catalog.with(Option::is_none) && failure.with(Option::is_none)>
            <Loading />
        </Show>
        <Show when=move || catalog.with(Option::is_some)>
            <div class="campaign-layout">
                <div class="campaign-main">
                    <section class="panel items-panel">
                        <div class="panel-heading">
                            <h2>"Objets"</h2>
                            <Show when=move || !creating.get()>
                                <button
                                    type="button"
                                    class="button"
                                    disabled={move || count.get() >= ITEMS_MAX}
                                    on:click=move |_| {
                                        editing.set(None);
                                        giving.set(None);
                                        notice.set(None);
                                        creating.set(true);
                                    }
                                >
                                    "Nouvel objet"
                                </button>
                            </Show>
                        </div>
                        <p class="muted">
                            "Décrivez chaque objet une fois ici, puis donnez-le aux personnages ; "
                            "leur inventaire se range depuis leur fiche, dans l'onglet « Personnages »."
                        </p>
                        {move || notice.get().map(|message| view! {
                            <p class="notice notice-info" role="status">{message}</p>
                        })}
                        <Show when=move || creating.get()>
                            <ItemEditor
                                campaign=campaign
                                item=None
                                catalog=catalog
                                usage=0
                                on_saved=on_saved
                                on_close=move || creating.set(false)
                            />
                        </Show>
                        <Show when=move || { count.get() > 8 }>
                            <label class="field item-search">
                                <span class="visually-hidden">"Chercher un objet"</span>
                                <input
                                    type="search"
                                    class="input"
                                    placeholder="Chercher un objet…"
                                    bind:value=search
                                />
                            </label>
                        </Show>
                        <Show
                            when=move || !groups.with(Vec::is_empty)
                            fallback=move || view! {
                                <Show when=move || !creating.get()>
                                    <p class="muted">
                                        {move || if count.get() == 0 { "Aucun objet pour l'instant." } else { "Aucun objet ne correspond." }}
                                    </p>
                                </Show>
                            }
                        >
                            <For
                                each=move || groups.get()
                                key=|(category, _)| *category
                                children=move |(category, _)| {
                                    let ids = Memo::new(move |_| {
                                        groups.with(|groups| {
                                            groups
                                                .iter()
                                                .find(|(c, _)| *c == category)
                                                .map(|(_, ids)| ids.clone())
                                                .unwrap_or_default()
                                        })
                                    });
                                    view! {
                                        <section class="item-group">
                                            <h3>{category.plural()}</h3>
                                            <ul class="item-catalog">
                                                <For each=move || ids.get() key=|id| *id children=item_card />
                                            </ul>
                                        </section>
                                    }
                                }
                            />
                        </Show>
                    </section>
                </div>
                <aside class="campaign-side">
                    <RaritiesEditor campaign=campaign catalog=catalog />
                    <QualitiesEditor campaign=campaign catalog=catalog />
                    <SlotsEditor campaign=campaign catalog=catalog />
                </aside>
            </div>
        </Show>
    }
}

/// Choix de capacités à conférer : celles choisies, qu'on retire, et de quoi
/// en ajouter.
#[component]
fn GrantFields(
    grants: RwSignal<Vec<AbilityId>>,
    catalog: RwSignal<Option<ItemCatalogView>>,
    /// Capacités déjà conférées autrement, à ne pas proposer.
    #[prop(into)]
    already: Signal<Vec<AbilityId>>,
    errors: RwSignal<Vec<FieldError>>,
    /// Le champ sur lequel portent les erreurs.
    #[prop(into)]
    field: Signal<String>,
) -> impl IntoView {
    let available = Memo::new(move |_| {
        let chosen = grants.get();
        let already = already.get();
        catalog.with(|c| {
            c.iter()
                .flat_map(|c| &c.abilities)
                .filter(|ability| !chosen.contains(&ability.id) && !already.contains(&ability.id))
                .map(|ability| {
                    (
                        ability.id,
                        format!("{} ({})", ability.name, ability.kind.label()),
                    )
                })
                .collect::<Vec<_>>()
        })
    });
    let ability_name = move |id: AbilityId| {
        catalog.with(|c| {
            c.as_ref()
                .and_then(|c| c.abilities.iter().find(|ability| ability.id == id))
                .map_or_else(
                    || "Capacité supprimée".to_owned(),
                    |ability| ability.name.clone(),
                )
        })
    };
    view! {
        <Show when=move || !grants.with(Vec::is_empty)>
            <ul class="chips granted-chips">
                {move || grants.get().into_iter().map(|ability| {
                    let label = ability_name(ability);
                    view! {
                        <li class="chip chip-removable">
                            {format!("Confère « {label} »")}
                            <button
                                type="button"
                                class="chip-remove"
                                aria-label=format!("Ne plus conférer {label}")
                                on:click=move |_| grants.update(|grants| grants.retain(|g| *g != ability))
                            >
                                "\u{2715}"
                            </button>
                        </li>
                    }
                }).collect_view()}
            </ul>
        </Show>
        {move || error_on(errors, field.get()).map(|message| view! { <span class="field-error">{message}</span> })}
        <Show when=move || !available.with(Vec::is_empty) && grants.with(|g| g.len() < ITEM_EFFECTS_MAX)>
            <label class="field item-grant-add">
                <span class="visually-hidden">"Conférer une capacité"</span>
                <select
                    class="input"
                    on:change=move |ev| {
                        if let Ok(ability) = event_target_value(&ev).parse::<AbilityId>() {
                            grants.update(|grants| grants.push(ability));
                        }
                        event_target::<web_sys::HtmlSelectElement>(&ev).set_value("");
                    }
                >
                    <option value="" selected=true>"Conférer une capacité…"</option>
                    {move || available.get().into_iter().map(|(ability, label)| view! {
                        <option value=ability.to_string()>{label}</option>
                    }).collect_view()}
                </select>
            </label>
        </Show>
    }
}

/// Une autre rareté où l'objet existe, en cours de saisie. Ce qui est vide se
/// calcule.
#[derive(Debug, Clone, Copy)]
struct VariantRow {
    rarity: RarityId,
    name: RwSignal<String>,
    value: RwSignal<String>,
    effects: RwSignal<String>,
    /// Les effets sur les statistiques sont fixés à la main.
    fixed: RwSignal<bool>,
    modifiers: RwSignal<Vec<ModifierRow>>,
    grants: RwSignal<Vec<AbilityId>>,
    /// Ses détails sont dépliés.
    open: RwSignal<bool>,
}

fn variant_row(variant: ItemVariant) -> VariantRow {
    VariantRow {
        rarity: variant.rarity,
        name: RwSignal::new(variant.name),
        value: RwSignal::new(variant.value.map(|v| v.to_string()).unwrap_or_default()),
        effects: RwSignal::new(variant.effects),
        fixed: RwSignal::new(variant.modifiers.is_some()),
        modifiers: RwSignal::new(modifier_rows(variant.modifiers.as_deref().unwrap_or(&[]))),
        grants: RwSignal::new(variant.grants),
        open: RwSignal::new(false),
    }
}

impl VariantRow {
    /// La variante saisie ; les erreurs portent sur `variants.<index>.…`.
    /// Suit les champs lus.
    fn read(&self, index: usize, errors: &mut Vec<FieldError>) -> ItemVariant {
        let prefix = format!("variants.{index}.");
        ItemVariant {
            rarity: self.rarity,
            name: self.name.get(),
            value: read_measure(&self.value.get(), &format!("{prefix}value"), errors),
            effects: self.effects.get(),
            modifiers: self
                .fixed
                .get()
                .then(|| read_modifiers(&self.modifiers.get(), &prefix, errors)),
            grants: self.grants.get(),
        }
    }
}

/// Les autres raretés où l'objet existe : une case par rareté, ce que
/// l'application en déduit, et de quoi le corriger.
#[component]
fn VariantFields(
    variants: RwSignal<Vec<VariantRow>>,
    /// Rareté de base de l'objet.
    #[prop(into)]
    base: Signal<Option<RarityId>>,
    /// L'objet tel qu'il est saisi.
    #[prop(into)]
    item: Signal<ItemDefinition>,
    catalog: RwSignal<Option<ItemCatalogView>>,
    errors: RwSignal<Vec<FieldError>>,
) -> impl IntoView {
    let others = Memo::new(move |_| {
        let base = base.get();
        catalog.with(|c| {
            c.iter()
                .flat_map(|c| &c.rarities)
                .filter(|rarity| Some(rarity.id) != base)
                .map(|rarity| (rarity.id, ItemTag::from(rarity)))
                .collect::<Vec<_>>()
        })
    });
    let keeper = RowKeeper::current();
    let toggle = move |id: RarityId, on: bool| {
        variants.update(|rows| {
            rows.retain(|row| row.rarity != id);
            if on {
                rows.push(keeper.keep(|| variant_row(ItemVariant::new(id))));
            }
        });
    };
    // « valeur 80 · Force : +2 rangs »
    let preview = move |row: VariantRow| {
        catalog.with(|c| {
            let c = c.as_ref()?;
            let mut item = item.get();
            item.variants = vec![row.read(0, &mut Vec::new())];
            let shown = item.at(&c.rarities, Some(row.rarity), None);
            let mut parts = Vec::new();
            if shown.name != item.name {
                parts.push(format!("« {} »", shown.name));
            }
            if let Some(value) = shown.value {
                parts.push(format!("valeur {value}"));
            }
            parts.extend(describe_item_effects(
                &shown,
                &c.stats,
                &c.abilities,
                c.internal_values,
            ));
            Some(if parts.is_empty() {
                "Comme la version de base.".to_owned()
            } else {
                parts.join(" · ")
            })
        })
    };

    view! {
        <fieldset class="item-fieldset">
            <legend>"Autres raretés"</legend>
            <p class="field-hint">
                "Ce qui est saisi au-dessus vaut pour la rareté de base. Cochez les autres raretés "
                "où l'objet existe : bonus et valeur se calculent, et vous pouvez les corriger."
            </p>
            <ul class="variant-rows">
                <For
                    each=move || others.get()
                    key=|(id, tag)| (*id, tag.name.clone(), tag.color.clone())
                    children=move |(id, tag)| {
                        let label = StoredValue::new(tag.name.clone());
                        let exists = Memo::new(move |_| {
                            variants.with(|rows| rows.iter().any(|row| row.rarity == id))
                        });
                        let row = move || {
                            exists.get().then(|| variants.with_untracked(|rows| {
                                rows.iter().find(|row| row.rarity == id).copied()
                            })).flatten()
                        };
                        view! {
                            <li class="variant-row">
                                <div class="variant-head">
                                    <label class="field-picker-choice">
                                        <input
                                            type="checkbox"
                                            prop:checked=move || exists.get()
                                            on:change=move |ev| toggle(id, event_target_checked(&ev))
                                        />
                                        <TagView tag=tag />
                                    </label>
                                    {move || row().map(|row| view! {
                                        <span class="variant-preview">{move || preview(row)}</span>
                                        <button
                                            type="button"
                                            class="button button-small"
                                            aria-expanded=move || row.open.get().to_string()
                                            aria-label=format!("Corriger la version {}", label.get_value())
                                            on:click=move |_| row.open.update(|open| *open = !*open)
                                        >
                                            {move || if row.open.get() { "Replier" } else { "Corriger…" }}
                                        </button>
                                    })}
                                </div>
                                {move || row().map(|row| view! {
                                    <VariantDetails row=row variants=variants item=item catalog=catalog errors=errors />
                                })}
                            </li>
                        }
                    }
                />
            </ul>
            {move || error_on(errors, "variants".into()).map(|message| view! { <span class="field-error">{message}</span> })}
        </fieldset>
    }
}

/// Ce que le MJ corrige d'une variante. Déplié d'office s'il y a une erreur.
#[component]
fn VariantDetails(
    row: VariantRow,
    variants: RwSignal<Vec<VariantRow>>,
    item: Signal<ItemDefinition>,
    catalog: RwSignal<Option<ItemCatalogView>>,
    errors: RwSignal<Vec<FieldError>>,
) -> impl IntoView {
    let prefix = Signal::derive(move || {
        let index = variants.with(|rows| {
            rows.iter()
                .position(|r| r.rarity == row.rarity)
                .unwrap_or(0)
        });
        format!("variants.{index}.")
    });
    let error = move |field: &'static str| error_on(errors, format!("{}{field}", prefix.get()));
    Effect::new(move |_| {
        let prefix = prefix.get();
        if errors.with(|errors| errors.iter().any(|e| e.field.starts_with(&prefix))) {
            row.open.set(true);
        }
    });
    let keeper = RowKeeper::current();
    // Fixer les effets part de ceux que l'application calcule.
    let fix = move |on: bool| {
        if on {
            let computed = catalog.with_untracked(|c| {
                c.as_ref().map(|c| {
                    let mut item = item.get_untracked();
                    item.variants = vec![ItemVariant::new(row.rarity)];
                    item.at(&c.rarities, Some(row.rarity), None).modifiers
                })
            });
            row.modifiers
                .set(keeper.keep(|| modifier_rows(&computed.unwrap_or_default())));
        }
        row.fixed.set(on);
    };
    view! {
        <Show when=move || row.open.get()>
            <div class="variant-details">
                <div class="item-editor-pair">
                    <label class="field">
                        <span class="field-label">"Nom"</span>
                        <input
                            class="input"
                            class:invalid=move || error("name").is_some()
                            autocomplete="off"
                            placeholder=move || item.with(|item| item.name.clone())
                            bind:value=row.name
                        />
                        {move || error("name").map(|message| view! { <span class="field-error">{message}</span> })}
                    </label>
                    <label class="field">
                        <span class="field-label">"Valeur"</span>
                        <input
                            class="input"
                            class:invalid=move || error("value").is_some()
                            inputmode="decimal"
                            autocomplete="off"
                            placeholder="Calculée"
                            bind:value=row.value
                        />
                        {move || error("value").map(|message| view! { <span class="field-error">{message}</span> })}
                    </label>
                </div>
                <label class="field">
                    <span class="field-label">"Effets en plus"</span>
                    <textarea
                        class="input item-short-text"
                        class:invalid=move || error("effects").is_some()
                        rows=2
                        placeholder="Ce qu'elle fait de plus, en clair."
                        prop:value=move || row.effects.get()
                        on:input=move |ev| row.effects.set(event_target_value(&ev))
                    ></textarea>
                    {move || error("effects").map(|message| view! { <span class="field-error">{message}</span> })}
                </label>
                <label class="field-picker-choice">
                    <input
                        type="checkbox"
                        prop:checked=move || row.fixed.get()
                        on:change=move |ev| fix(event_target_checked(&ev))
                    />
                    <span>"Fixer moi-même ses effets sur les statistiques"</span>
                </label>
                <Show when=move || row.fixed.get()>
                    <ModifierFields
                        rows=row.modifiers
                        catalog=catalog
                        errors=errors
                        prefix=prefix
                        on_edit=|| ()
                    />
                </Show>
                <GrantFields
                    grants=row.grants
                    catalog=catalog
                    already=Signal::derive(move || item.with(|item| item.grants.clone()))
                    errors=errors
                    field=Signal::derive(move || format!("{}grants", prefix.get()))
                />
            </div>
        </Show>
    }
}

/// Saisie d'un objet du catalogue (nouveau si `item` est `None`).
#[component]
fn ItemEditor(
    campaign: CampaignId,
    item: Option<ItemDefinition>,
    catalog: RwSignal<Option<ItemCatalogView>>,
    /// Personnages qui le possèdent.
    usage: u32,
    on_saved: impl Fn(ItemCatalogView) + Copy + Send + Sync + 'static,
    on_close: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    RowKeeper::provide();
    let id = item.as_ref().map(|item| item.id);
    let draft = item.as_ref().map_or_else(
        || ItemDraft::new(ItemCategory::Weapon),
        ItemDefinition::draft,
    );
    let category = RwSignal::new(draft.category);
    let name = RwSignal::new(draft.name);
    // Un nouvel objet est de la rareté la plus courante.
    let rarity = RwSignal::new(draft.rarity.or_else(|| {
        catalog.with_untracked(|c| c.as_ref()?.rarities.first().map(|rarity| rarity.id))
    }));
    let charges = RwSignal::new(draft.charges.map(|c| c.to_string()).unwrap_or_default());
    let weight = RwSignal::new(draft.weight.map(|m| m.to_string()).unwrap_or_default());
    let value = RwSignal::new(draft.value.map(|m| m.to_string()).unwrap_or_default());
    let description = RwSignal::new(draft.description);
    let properties = RwSignal::new(draft.properties.join(", "));
    let effects = RwSignal::new(draft.effects);
    let conditions = RwSignal::new(draft.conditions);
    let slots = RwSignal::new(draft.slots);
    let modifiers = RwSignal::new(modifier_rows(&draft.modifiers));
    let grants = RwSignal::new(draft.grants);
    let variants = RwSignal::new(
        draft
            .variants
            .into_iter()
            .map(variant_row)
            .collect::<Vec<_>>(),
    );
    let image = RwSignal::new(item.as_ref().and_then(|item| item.image));
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    let uploading = RwSignal::new(false);
    let confirm_delete = RwSignal::new(false);

    let slot_options = Memo::new(move |_| {
        catalog.with(|c| {
            c.as_ref()
                .map(|c| {
                    c.slots
                        .iter()
                        .map(|slot| (slot.id, slot.name.clone()))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    });
    let rarity_options = Memo::new(move |_| {
        catalog.with(|c| {
            c.iter()
                .flat_map(|c| &c.rarities)
                .map(|rarity| (rarity.id, rarity.name.clone()))
                .collect::<Vec<_>>()
        })
    });
    // L'objet tel qu'il est saisi, pour l'aperçu de ses autres raretés ; ce
    // qui ne se lit pas est laissé de côté.
    let shown_id = id.unwrap_or(ItemId::from_uuid(uuid::Uuid::nil()));
    let typed = Memo::new(move |_| {
        let mut ignored = Vec::new();
        let mut draft = ItemDraft::new(category.get());
        draft.name = name.get();
        draft.rarity = rarity.get();
        draft.value = read_measure(&value.get(), "", &mut ignored);
        draft.modifiers = read_modifiers(&modifiers.get(), "", &mut ignored);
        draft.grants = grants.get();
        draft.into_definition(shown_id, None, RarityId::from_uuid(uuid::Uuid::nil()))
    });
    // La rareté de base n'est pas une autre rareté.
    let choose_rarity = move |chosen: RarityId| {
        rarity.set(Some(chosen));
        variants.update(|rows| rows.retain(|row| row.rarity != chosen));
    };
    // Une rareté supprimée pendant la saisie n'y reste pas.
    Effect::new(move |_| {
        let known: Vec<RarityId> =
            rarity_options.with(|options| options.iter().map(|(id, _)| *id).collect());
        let Some(first) = known.first().copied() else {
            return;
        };
        if variants.with_untracked(|rows| rows.iter().any(|row| !known.contains(&row.rarity))) {
            variants.update(|rows| rows.retain(|row| known.contains(&row.rarity)));
        }
        if rarity
            .get_untracked()
            .is_none_or(|chosen| !known.contains(&chosen))
        {
            choose_rarity(first);
        }
    });

    let field_error = move |field: &'static str| error_on(errors, field.into());
    let fail = move |error: ClientError| {
        auth.handle(&error);
        errors.set(error.fields.clone());
        if error.fields.is_empty() {
            failure.set(Some(error));
        }
    };

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        let mut local = Vec::new();
        let weight_value = read_measure(&weight.get_untracked(), "weight", &mut local);
        let value_value = read_measure(&value.get_untracked(), "value", &mut local);
        let charges_value = charges.with_untracked(|text| {
            let text = text.trim();
            (!text.is_empty()).then(|| {
                text.parse::<u32>().unwrap_or_else(|_| {
                    local.push(FieldError {
                        field: "charges".into(),
                        message: format!("De 1 à {CHARGES_MAX} charges, ou rien."),
                    });
                    1
                })
            })
        });
        let (list, others) = untrack(|| {
            (
                read_modifiers(&modifiers.get(), "", &mut local),
                variants
                    .get()
                    .iter()
                    .enumerate()
                    .map(|(index, row)| row.read(index, &mut local))
                    .collect::<Vec<_>>(),
            )
        });
        if !local.is_empty() {
            errors.set(local);
            return;
        }
        let draft = ItemDraft {
            category: category.get_untracked(),
            name: name.get_untracked(),
            description: description.get_untracked(),
            rarity: rarity.get_untracked(),
            weight: weight_value,
            value: value_value,
            charges: charges_value,
            properties: properties.with_untracked(|text| {
                text.split([',', ';'])
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .map(str::to_owned)
                    .collect()
            }),
            effects: effects.get_untracked(),
            conditions: conditions.get_untracked(),
            slots: slots.get_untracked(),
            modifiers: list,
            grants: grants.get_untracked(),
            variants: others,
        };
        let draft = match draft.normalized() {
            Ok(draft) => draft,
            Err(invalid) => {
                errors.set(invalid.fields);
                return;
            }
        };
        errors.set(Vec::new());
        busy.set(true);
        spawn_local(async move {
            let result = match id {
                Some(id) => {
                    api::put::<_, ItemCatalogView>(&routes::campaign_item(campaign, id), &draft)
                        .await
                }
                None => {
                    api::post::<_, ItemCatalogView>(&routes::campaign_items(campaign), &draft).await
                }
            };
            busy.set(false);
            match result {
                Ok(view) => {
                    on_saved(view);
                    on_close();
                }
                Err(error) => fail(error),
            }
        });
    };

    let upload = move |file: web_sys::File| {
        let Some(id) = id else {
            return;
        };
        failure.set(None);
        uploading.set(true);
        spawn_local(async move {
            match api::upload_image::<ItemCatalogView>(
                &routes::campaign_item_image(campaign, id),
                &file,
            )
            .await
            {
                Ok(view) => {
                    image.set(view.items.iter().find(|i| i.id == id).and_then(|i| i.image));
                    on_saved(view);
                }
                Err(error) => fail(error),
            }
            uploading.set(false);
        });
    };
    let remove_image = move |_| {
        let Some(id) = id else {
            return;
        };
        failure.set(None);
        uploading.set(true);
        spawn_local(async move {
            match api::delete_returning::<_, ItemCatalogView>(
                &routes::campaign_item_image(campaign, id),
                &Empty {},
            )
            .await
            {
                Ok(view) => {
                    image.set(None);
                    on_saved(view);
                }
                Err(error) => fail(error),
            }
            uploading.set(false);
        });
    };
    let delete = move |_| {
        let Some(id) = id else {
            on_close();
            return;
        };
        busy.set(true);
        spawn_local(async move {
            let result = api::delete_returning::<_, ItemCatalogView>(
                &routes::campaign_item(campaign, id),
                &Empty {},
            )
            .await;
            busy.set(false);
            match result {
                Ok(view) => {
                    on_close();
                    on_saved(view);
                }
                Err(error) => fail(error),
            }
        });
    };

    let toggle_slot = move |slot: EquipmentSlotId, on: bool| {
        slots.update(|slots| {
            slots.retain(|s| *s != slot);
            if on {
                slots.push(slot);
            }
        });
    };
    view! {
        <form class="item-editor form" on:submit=submit novalidate>
            <div class="item-editor-grid">
                <label class="field">
                    <span class="field-label">"Catégorie"</span>
                    <select
                        class="input"
                        name="category"
                        on:change=move |ev| {
                            if let Some(chosen) = ItemCategory::from_code(&event_target_value(&ev)) {
                                category.set(chosen);
                            }
                        }
                    >
                        {ItemCategory::ALL.into_iter().map(|option| view! {
                            <option value=option.code() selected=move || category.get() == option>
                                {option.label()}
                            </option>
                        }).collect_view()}
                    </select>
                </label>
                <label class="field item-name-field">
                    <span class="field-label">"Nom"</span>
                    <input
                        class="input"
                        class:invalid=move || field_error("name").is_some()
                        name="name"
                        autocomplete="off"
                        bind:value=name
                    />
                    {move || field_error("name").map(|message| view! { <span class="field-error">{message}</span> })}
                </label>
                <label class="field">
                    <span class="field-label">"Rareté"</span>
                    <select
                        class="input"
                        name="rarity"
                        on:change=move |ev| {
                            if let Ok(chosen) = event_target_value(&ev).parse() {
                                choose_rarity(chosen);
                            }
                        }
                    >
                        {move || rarity_options.get().into_iter().map(|(id, label)| view! {
                            <option value=id.to_string() selected=move || rarity.get() == Some(id)>{label}</option>
                        }).collect_view()}
                    </select>
                    {move || field_error("rarity").map(|message| view! { <span class="field-error">{message}</span> })}
                </label>
                <label class="field">
                    <span class="field-label">"Poids"</span>
                    <input
                        class="input"
                        class:invalid=move || field_error("weight").is_some()
                        name="weight"
                        inputmode="decimal"
                        autocomplete="off"
                        placeholder="—"
                        bind:value=weight
                    />
                    {move || field_error("weight").map(|message| view! { <span class="field-error">{message}</span> })}
                </label>
                <label class="field">
                    <span class="field-label">"Valeur"</span>
                    <input
                        class="input"
                        class:invalid=move || field_error("value").is_some()
                        name="value"
                        inputmode="decimal"
                        autocomplete="off"
                        placeholder="—"
                        bind:value=value
                    />
                    {move || field_error("value").map(|message| view! { <span class="field-error">{message}</span> })}
                </label>
                <label class="field">
                    <span class="field-label">"Charges"</span>
                    <input
                        class="input"
                        class:invalid=move || field_error("charges").is_some()
                        name="charges"
                        inputmode="numeric"
                        autocomplete="off"
                        placeholder="—"
                        title="Combien de fois il sert avant d'être vide. Rien : il ne s'use pas."
                        bind:value=charges
                    />
                    {move || field_error("charges").map(|message| view! { <span class="field-error">{message}</span> })}
                </label>
            </div>
            <Show when=move || id.is_some()>
                <div class="item-image-field">
                    {move || view! { <ItemThumb image=image.get() category=category.get() large=true /> }}
                    <div class="form-actions">
                        <ImagePicker
                            label=Signal::derive(move || {
                                if image.get().is_some() { "Changer l'illustration" } else { "Ajouter une illustration" }
                            })
                            on_pick=upload
                            busy=uploading
                        />
                        <Show when=move || image.get().is_some()>
                            <button
                                type="button"
                                class="button button-small"
                                disabled=move || uploading.get()
                                on:click=remove_image
                            >
                                "Retirer l'illustration"
                            </button>
                        </Show>
                    </div>
                </div>
            </Show>
            <label class="field">
                <span class="field-label">"Description"</span>
                <textarea
                    class="input"
                    class:invalid=move || field_error("description").is_some()
                    name="description"
                    rows=3
                    placeholder="À quoi il ressemble, d'où il vient."
                    prop:value=move || description.get()
                    on:input=move |ev| description.set(event_target_value(&ev))
                ></textarea>
                {move || field_error("description").map(|message| view! { <span class="field-error">{message}</span> })}
            </label>
            <label class="field">
                <span class="field-label">"Propriétés"</span>
                <input
                    class="input"
                    class:invalid=move || field_error("properties").is_some()
                    name="properties"
                    autocomplete="off"
                    placeholder="Tranchant, Deux mains"
                    bind:value=properties
                />
                <span class="field-hint">"Courtes, séparées par des virgules."</span>
                {move || field_error("properties").map(|message| view! { <span class="field-error">{message}</span> })}
            </label>
            <div class="item-editor-pair">
                <label class="field">
                    <span class="field-label">"Effets"</span>
                    <textarea
                        class="input item-short-text"
                        class:invalid=move || field_error("effects").is_some()
                        name="effects"
                        rows=2
                        placeholder="Ce qu'il fait, en clair."
                        prop:value=move || effects.get()
                        on:input=move |ev| effects.set(event_target_value(&ev))
                    ></textarea>
                    {move || field_error("effects").map(|message| view! { <span class="field-error">{message}</span> })}
                </label>
                <label class="field">
                    <span class="field-label">"Conditions d'utilisation"</span>
                    <textarea
                        class="input item-short-text"
                        class:invalid=move || field_error("conditions").is_some()
                        name="conditions"
                        rows=2
                        placeholder="Qui peut s'en servir, et quand."
                        prop:value=move || conditions.get()
                        on:input=move |ev| conditions.set(event_target_value(&ev))
                    ></textarea>
                    {move || field_error("conditions").map(|message| view! { <span class="field-error">{message}</span> })}
                </label>
            </div>
            <fieldset class="item-fieldset">
                <legend>"Emplacements"</legend>
                <p class="field-hint">"Où il s'équipe. Aucun : il ne s'équipe pas, il se porte."</p>
                <div class="item-slot-choices">
                    {move || slot_options.get().into_iter().map(|(slot, label)| view! {
                        <label class="field-picker-choice">
                            <input
                                type="checkbox"
                                prop:checked=move || slots.with(|slots| slots.contains(&slot))
                                on:change=move |ev| toggle_slot(slot, event_target_checked(&ev))
                            />
                            <span>{label}</span>
                        </label>
                    }).collect_view()}
                </div>
                {move || field_error("slots").map(|message| view! { <span class="field-error">{message}</span> })}
            </fieldset>
            <fieldset class="item-fieldset">
                <legend>"Quand il est équipé"</legend>
                <p class="field-hint">
                    "Il déplace le rang d'une statistique (+1 : un rang plus haut dans son échelle) "
                    "et peut conférer des capacités, tant que le personnage l'a équipé."
                </p>
                <ModifierFields
                    rows=modifiers
                    catalog=catalog
                    errors=errors
                    prefix=Signal::derive(String::new)
                    on_edit=|| ()
                />
                <GrantFields
                    grants=grants
                    catalog=catalog
                    already=Signal::derive(Vec::new)
                    errors=errors
                    field=Signal::derive(|| "grants".to_owned())
                />
            </fieldset>
            <VariantFields variants=variants base=rarity item=typed catalog=catalog errors=errors />
            <Show when={move || id.is_some() && usage > 0}>
                <p class="notice notice-info" role="status">
                    {format!(
                        "Détenu par {} : vos changements valent pour tous.",
                        plural(usage, "personnage", "personnages"),
                    )}
                </p>
            </Show>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary" disabled=move || busy.get()>
                    {if id.is_some() { "Enregistrer" } else { "Ajouter au catalogue" }}
                </button>
                <button type="button" class="button button-small" on:click=move |_| on_close()>
                    "Annuler"
                </button>
                <Show when=move || id.is_some()>
                    {move || if confirm_delete.get() {
                        view! {
                            <span class="inline-confirm">
                                <button type="button" class="button button-danger button-small" disabled=move || busy.get() on:click=delete>
                                    {if usage > 0 {
                                        format!("Supprimer (retiré de {})", plural(usage, "inventaire", "inventaires"))
                                    } else {
                                        "Supprimer définitivement".to_owned()
                                    }}
                                </button>
                                <button type="button" class="button button-small" on:click=move |_| confirm_delete.set(false)>"Garder"</button>
                            </span>
                        }
                        .into_any()
                    } else {
                        view! {
                            <button type="button" class="button button-small" on:click=move |_| confirm_delete.set(true)>
                                "Supprimer…"
                            </button>
                        }
                        .into_any()
                    }}
                </Show>
            </div>
        </form>
    }
}

/// Donner des exemplaires d'un objet à un personnage : ils rejoignent ceux
/// qu'il a déjà, ou une nouvelle ligne de son inventaire.
#[component]
fn GiveForm(
    campaign: CampaignId,
    item: ItemId,
    catalog: RwSignal<Option<ItemCatalogView>>,
    characters: RwSignal<Vec<(CharacterId, String)>>,
    on_given: impl Fn(ItemCatalogView, String) + Copy + Send + Sync + 'static,
    on_close: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let chosen = RwSignal::new(characters.with_untracked(|c| c.first().map(|(id, _)| *id)));
    let quantity = RwSignal::new("1".to_owned());
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    // Les raretés où il existe ; rien s'il n'en a qu'une.
    let rarities = catalog.with_untracked(|c| {
        c.as_ref()
            .and_then(|c| {
                let item = c.items.iter().find(|found| found.id == item)?;
                (!item.variants.is_empty()).then(|| {
                    c.rarities
                        .iter()
                        .filter(|rarity| item.exists_at(rarity.id))
                        .map(|rarity| (rarity.id, rarity.name.clone(), rarity.id == item.rarity))
                        .collect::<Vec<_>>()
                })
            })
            .unwrap_or_default()
    });
    let qualities = catalog.with_untracked(|c| {
        c.iter()
            .flat_map(|c| &c.qualities)
            .map(|quality| (quality.id, quality.name.clone()))
            .collect::<Vec<_>>()
    });
    let rarity = RwSignal::new(None::<RarityId>);
    let quality = RwSignal::new(None::<QualityId>);

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        let Some(character) = chosen.get_untracked() else {
            errors.set(vec![FieldError {
                field: "character".into(),
                message: "Choisissez un personnage.".into(),
            }]);
            return;
        };
        let Some(count) = quantity
            .with_untracked(|text| text.trim().parse::<u32>().ok())
            .filter(|count| *count >= 1)
        else {
            errors.set(vec![FieldError {
                field: "quantity".into(),
                message: "Un nombre entier, 1 au moins.".into(),
            }]);
            return;
        };
        errors.set(Vec::new());
        failure.set(None);
        busy.set(true);
        let who = characters.with_untracked(|c| {
            c.iter()
                .find(|(id, _)| *id == character)
                .map(|(_, name)| name.clone())
                .unwrap_or_default()
        });
        let pick = ItemPick {
            item,
            rarity: rarity.get_untracked(),
            quality: quality.get_untracked(),
        };
        // « Croc (Rare, Maudit) »
        let label = catalog.with_untracked(|c| {
            let Some(rules) = c.as_ref().map(ItemCatalogView::rules) else {
                return String::new();
            };
            let name = rules
                .resolve(pick)
                .map(|item| item.name)
                .unwrap_or_default();
            match rules.marks(pick) {
                marks if marks.is_empty() => name,
                marks => format!("{name} ({marks})"),
            }
        });
        spawn_local(async move {
            let give = GiveItem {
                character,
                quantity: count,
                rarity: pick.rarity,
                quality: pick.quality,
            };
            match api::post::<_, ItemCatalogView>(
                &routes::campaign_item_give(campaign, item),
                &give,
            )
            .await
            {
                Ok(view) => {
                    let times = if count > 1 {
                        format!(" \u{d7}{count}")
                    } else {
                        String::new()
                    };
                    on_close();
                    on_given(view, format!("Donné à {who} : {label}{times}."));
                }
                Err(error) => {
                    auth.handle(&error);
                    errors.set(error.fields.clone());
                    if error.fields.is_empty() {
                        failure.set(Some(error));
                    }
                    busy.set(false);
                }
            }
        });
    };

    view! {
        <form class="give-form" on:submit=submit novalidate>
            <label class="field">
                <span class="field-label">"Donner à"</span>
                <select
                    class="input"
                    class:invalid=move || error_on(errors, "character".into()).is_some()
                    on:change=move |ev| chosen.set(event_target_value(&ev).parse().ok())
                >
                    {characters.get_untracked().into_iter().map(|(id, label)| view! {
                        <option value=id.to_string() selected=move || chosen.get() == Some(id)>{label}</option>
                    }).collect_view()}
                </select>
                {move || error_on(errors, "character".into()).map(|message| view! { <span class="field-error">{message}</span> })}
            </label>
            {(!rarities.is_empty()).then(|| view! {
                <label class="field give-choice">
                    <span class="field-label">"Rareté"</span>
                    <select
                        class="input"
                        name="rarity"
                        class:invalid=move || error_on(errors, "rarity".into()).is_some()
                        on:change=move |ev| rarity.set(event_target_value(&ev).parse().ok())
                    >
                        {rarities.into_iter().map(|(id, label, base)| view! {
                            <option value=id.to_string() selected=base>{label}</option>
                        }).collect_view()}
                    </select>
                    {move || error_on(errors, "rarity".into()).map(|message| view! { <span class="field-error">{message}</span> })}
                </label>
            })}
            {(!qualities.is_empty()).then(|| view! {
                <label class="field give-choice">
                    <span class="field-label">"Qualité"</span>
                    <select
                        class="input"
                        name="quality"
                        class:invalid=move || error_on(errors, "quality".into()).is_some()
                        on:change=move |ev| quality.set(event_target_value(&ev).parse().ok())
                    >
                        <option value="" selected=true>"Ordinaire"</option>
                        {qualities.into_iter().map(|(id, label)| view! {
                            <option value=id.to_string()>{label}</option>
                        }).collect_view()}
                    </select>
                    {move || error_on(errors, "quality".into()).map(|message| view! { <span class="field-error">{message}</span> })}
                </label>
            })}
            <label class="field give-quantity">
                <span class="field-label">"Quantité"</span>
                <input
                    type="number"
                    class="input"
                    class:invalid=move || error_on(errors, "quantity".into()).is_some()
                    min="1"
                    bind:value=quantity
                />
                {move || error_on(errors, "quantity".into()).map(|message| view! { <span class="field-error">{message}</span> })}
            </label>
            <div class="form-actions">
                <button type="submit" class="button button-primary button-small" disabled=move || busy.get()>
                    "Donner"
                </button>
                <button type="button" class="button button-small" on:click=move |_| on_close()>
                    "Annuler"
                </button>
            </div>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
        </form>
    }
}

/// Une ligne de l'éditeur des emplacements.
#[derive(Debug, Clone, Copy)]
struct SlotRow {
    key: u32,
    id: Option<EquipmentSlotId>,
    name: RwSignal<String>,
    capacity: RwSignal<String>,
}

fn slot_rows(slots: impl IntoIterator<Item = SlotDraft>) -> Vec<SlotRow> {
    slots
        .into_iter()
        .map(|slot| SlotRow {
            key: next_key(),
            id: slot.id,
            name: RwSignal::new(slot.name),
            capacity: RwSignal::new(slot.capacity.to_string()),
        })
        .collect()
}

fn current_slots(view: &ItemCatalogView) -> Vec<SlotDraft> {
    view.slots
        .iter()
        .map(|slot| SlotDraft {
            id: Some(slot.id),
            name: slot.name.clone(),
            capacity: slot.capacity,
        })
        .collect()
}

/// Les emplacements d'équipement de la campagne : leur nom, leur ordre, ce
/// qu'ils reçoivent.
#[component]
fn SlotsEditor(campaign: CampaignId, catalog: RwSignal<Option<ItemCatalogView>>) -> impl IntoView {
    let auth = use_auth();
    let rows =
        RwSignal::new(slot_rows(catalog.with_untracked(|c| {
            c.as_ref().map(current_slots).unwrap_or_default()
        })));
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    let dirty = RwSignal::new(false);
    let saved = RwSignal::new(false);
    let mark = move || {
        dirty.set(true);
        saved.set(false);
    };

    // Objets équipés qui retourneront dans les possessions.
    let returning = Memo::new(move |_| {
        catalog.with(|c| {
            let Some(c) = c else {
                return 0;
            };
            c.slots
                .iter()
                .map(|slot| {
                    let used = c.slot_usage.get(&slot.id).copied().unwrap_or(0);
                    let kept = rows.with(|rows| {
                        rows.iter().find(|row| row.id == Some(slot.id)).map(|row| {
                            row.capacity
                                .with(|text| text.trim().parse::<u32>().ok())
                                .unwrap_or(u32::from(slot.capacity))
                        })
                    });
                    match kept {
                        None => used,
                        Some(capacity) => used.saturating_sub(capacity),
                    }
                })
                .sum::<u32>()
        })
    });

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        let mut local = Vec::new();
        let slots: Vec<SlotDraft> = rows.with_untracked(|rows| {
            rows.iter()
                .enumerate()
                .map(|(index, row)| {
                    let capacity = row
                        .capacity
                        .with_untracked(|text| text.trim().parse::<u8>().ok())
                        .filter(|capacity| (1..=SLOT_CAPACITY_MAX).contains(capacity))
                        .unwrap_or_else(|| {
                            local.push(FieldError {
                                field: format!("slots.{index}.capacity"),
                                message: format!("De 1 à {SLOT_CAPACITY_MAX}."),
                            });
                            1
                        });
                    SlotDraft {
                        id: row.id,
                        name: row.name.get_untracked(),
                        capacity,
                    }
                })
                .collect()
        });
        if !local.is_empty() {
            errors.set(local);
            return;
        }
        let draft = match (SlotsDraft { slots }).normalized() {
            Ok(draft) => draft,
            Err(invalid) => {
                errors.set(invalid.fields);
                return;
            }
        };
        errors.set(Vec::new());
        busy.set(true);
        spawn_local(async move {
            match api::put::<_, ItemCatalogView>(
                &routes::campaign_equipment_slots(campaign),
                &draft,
            )
            .await
            {
                Ok(view) => {
                    rows.set(slot_rows(current_slots(&view)));
                    catalog.set(Some(view));
                    dirty.set(false);
                    saved.set(true);
                }
                Err(error) => {
                    auth.handle(&error);
                    errors.set(error.fields.clone());
                    if error.fields.is_empty() {
                        failure.set(Some(error));
                    }
                }
            }
            busy.set(false);
        });
    };

    let move_by = move |key: u32, delta: isize| {
        rows.update(|rows| {
            if let Some(from) = rows.iter().position(|row| row.key == key)
                && let Some(to) = from.checked_add_signed(delta)
                && to < rows.len()
            {
                rows.swap(from, to);
            }
        });
        mark();
    };

    view! {
        <form class="panel form slots-editor" on:submit=submit novalidate>
            <h2>"Emplacements d'équipement"</h2>
            <p class="muted">
                "Là où les personnages portent leurs objets. La capacité dit combien d'objets "
                "un emplacement reçoit à la fois."
            </p>
            <ol class="slot-rows">
                <For
                    each=move || rows.get()
                    key=|row| row.key
                    children=move |row: SlotRow| {
                        let key = row.key;
                        let index = Memo::new(move |_| {
                            rows.with(|rows| rows.iter().position(|r| r.key == key).unwrap_or(0))
                        });
                        let last = Memo::new(move |_| rows.with(|rows| index.get() + 1 >= rows.len()));
                        let row_error = move |field: &'static str| {
                            error_on(errors, format!("slots.{}.{field}", index.get()))
                        };
                        view! {
                            <li class="slot-row">
                                <input
                                    class="input"
                                    class:invalid=move || row_error("name").is_some()
                                    aria-label="Nom de l'emplacement"
                                    on:input=move |_| mark()
                                    bind:value=row.name
                                />
                                <input
                                    type="number"
                                    class="input slot-capacity"
                                    class:invalid=move || row_error("capacity").is_some()
                                    min="1"
                                    max=SLOT_CAPACITY_MAX.to_string()
                                    aria-label="Capacité"
                                    title="Capacité"
                                    on:input=move |_| mark()
                                    bind:value=row.capacity
                                />
                                <div class="slot-row-actions">
                                    <button
                                        type="button"
                                        class="icon-button"
                                        aria-label=move || format!("Monter {}", row.name.get())
                                        disabled=move || index.get() == 0
                                        on:click=move |_| move_by(key, -1)
                                    >
                                        "\u{2191}"
                                    </button>
                                    <button
                                        type="button"
                                        class="icon-button"
                                        aria-label=move || format!("Descendre {}", row.name.get())
                                        disabled=move || last.get()
                                        on:click=move |_| move_by(key, 1)
                                    >
                                        "\u{2193}"
                                    </button>
                                    <button
                                        type="button"
                                        class="icon-button"
                                        aria-label=move || format!("Supprimer {}", row.name.get())
                                        on:click=move |_| {
                                            rows.update(|rows| rows.retain(|r| r.key != key));
                                            mark();
                                        }
                                    >
                                        "\u{2715}"
                                    </button>
                                </div>
                                {move || {
                                    ["name", "capacity"]
                                        .into_iter()
                                        .filter_map(row_error)
                                        .map(|message| view! { <span class="field-error slot-row-error">{message}</span> })
                                        .collect_view()
                                }}
                            </li>
                        }
                    }
                />
            </ol>
            {move || error_on(errors, "slots".into()).map(|message| view! { <p class="field-error">{message}</p> })}
            <div class="form-actions">
                <button
                    type="button"
                    class="button button-small"
                    disabled={move || rows.with(|rows| rows.len() >= SLOTS_MAX)}
                    on:click=move |_| {
                        rows.update(|rows| rows.extend(slot_rows([SlotDraft { id: None, name: String::new(), capacity: 1 }])));
                        mark();
                    }
                >
                    "Ajouter un emplacement"
                </button>
                <button
                    type="button"
                    class="button button-small"
                    on:click=move |_| {
                        rows.set(slot_rows(default_slots()));
                        mark();
                    }
                >
                    "Emplacements par défaut"
                </button>
            </div>
            <Show when={move || dirty.get() && returning.get() > 0}>
                <p class="notice notice-info" role="status">
                    {move || {
                        let count = returning.get();
                        format!(
                            "{} retourner{} dans les possessions des personnages.",
                            plural(count, "objet équipé", "objets équipés"),
                            if count > 1 { "ont" } else { "a" },
                        )
                    }}
                </p>
            </Show>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary" disabled=move || busy.get()>
                    "Enregistrer les emplacements"
                </button>
                <span class="save-state" role="status">
                    {move || if dirty.get() {
                        "Modifications non enregistrées"
                    } else if saved.get() {
                        "Enregistré"
                    } else {
                        ""
                    }}
                </span>
            </div>
        </form>
    }
}
