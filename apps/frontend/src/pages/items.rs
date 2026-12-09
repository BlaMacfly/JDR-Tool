//! Objets dans l'interface : le catalogue de la campagne (onglet « Objets »
//! du MJ), les emplacements d'équipement, et le don d'un objet à un
//! personnage.

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};

use jdr_core::inventory::{
    ITEM_EFFECTS_MAX, ITEMS_MAX, SLOT_CAPACITY_MAX, SLOTS_MAX, default_slots, describe_item_effects,
};
use jdr_core::{
    AbilityId, CampaignId, CharacterId, EquipmentSlotId, FieldError, ItemCategory, ItemDefinition,
    ItemDraft, ItemId, Measure, Rarity, SlotDraft, SlotsDraft, StatId, StatModifier,
};
use jdr_shared::{Empty, GiveItem, GmCharacter, ItemCatalogView, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::{self, ClientError};
use crate::auth::use_auth;
use crate::components::{ErrorNotice, ImagePicker, Loading};
use crate::pages::inventory::{ItemThumb, RarityTag, measures};
use crate::pages::stats::{error_on, parse_value, plural};

static NEXT_KEY: AtomicU32 = AtomicU32::new(1);

fn next_key() -> u32 {
    NEXT_KEY.fetch_add(1, Ordering::Relaxed)
}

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
                        Some((
                            describe_item_effects(item, &c.stats, &c.abilities, c.internal_values),
                            slots,
                        ))
                    })
                    .unwrap_or_default()
            })
        });
        let summary = move || {
            item.get().map(|item| {
                let (effects, slots) = described.get();
                let mut meta = Vec::new();
                let facts = measures(&item);
                if !facts.is_empty() {
                    meta.push(facts);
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
                                <RarityTag rarity=item.rarity />
                            </div>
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
                        name=item.get_untracked().map(|item| item.name).unwrap_or_default()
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
                    <SlotsEditor campaign=campaign catalog=catalog />
                </aside>
            </div>
        </Show>
    }
}

/// Une ligne d'effet sur une statistique, en cours de saisie.
#[derive(Debug, Clone, Copy)]
struct ModifierRow {
    key: u32,
    stat: RwSignal<Option<StatId>>,
    ranks: RwSignal<String>,
    value: RwSignal<String>,
}

fn modifier_row(modifier: Option<&StatModifier>) -> ModifierRow {
    let text = |n: i32| if n == 0 { String::new() } else { n.to_string() };
    ModifierRow {
        key: next_key(),
        stat: RwSignal::new(modifier.map(|m| m.stat)),
        ranks: RwSignal::new(modifier.map(|m| text(m.ranks)).unwrap_or_default()),
        value: RwSignal::new(modifier.map(|m| text(m.value)).unwrap_or_default()),
    }
}

/// Champ facultatif « poids » ou « valeur ».
fn read_measure(text: &str, field: &str, errors: &mut Vec<FieldError>) -> Option<Measure> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    Measure::from_str(text)
        .map_err(|message| {
            errors.push(FieldError {
                field: field.into(),
                message: message.into(),
            });
        })
        .ok()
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
    let id = item.as_ref().map(|item| item.id);
    let draft = item.as_ref().map_or_else(
        || ItemDraft::new(ItemCategory::Weapon),
        ItemDefinition::draft,
    );
    let category = RwSignal::new(draft.category);
    let name = RwSignal::new(draft.name);
    let rarity = RwSignal::new(draft.rarity);
    let weight = RwSignal::new(draft.weight.map(|m| m.to_string()).unwrap_or_default());
    let value = RwSignal::new(draft.value.map(|m| m.to_string()).unwrap_or_default());
    let description = RwSignal::new(draft.description);
    let properties = RwSignal::new(draft.properties.join(", "));
    let effects = RwSignal::new(draft.effects);
    let conditions = RwSignal::new(draft.conditions);
    let slots = RwSignal::new(draft.slots);
    let modifiers = RwSignal::new(
        draft
            .modifiers
            .iter()
            .map(|m| modifier_row(Some(m)))
            .collect::<Vec<_>>(),
    );
    let grants = RwSignal::new(draft.grants);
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
    let stat_options = Memo::new(move |_| {
        catalog.with(|c| {
            c.as_ref()
                .map(|c| {
                    c.stats
                        .iter()
                        .map(|stat| (stat.id, stat.name.clone()))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    });
    let ability_options = Memo::new(move |_| {
        catalog.with(|c| {
            c.as_ref()
                .map(|c| {
                    c.abilities
                        .iter()
                        .map(|ability| {
                            (
                                ability.id,
                                format!("{} ({})", ability.name, ability.kind.label()),
                            )
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    });
    let internal =
        Memo::new(move |_| catalog.with(|c| c.as_ref().is_some_and(|c| c.internal_values)));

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
        let mut list = Vec::new();
        for (index, row) in modifiers.get_untracked().into_iter().enumerate() {
            let mut shift = |text: String, field: &str| match parse_value(&text) {
                Ok(number) => number.unwrap_or(0),
                Err(()) => {
                    local.push(FieldError {
                        field: format!("modifiers.{index}.{field}"),
                        message: "Un nombre entier, ou rien.".into(),
                    });
                    0
                }
            };
            let ranks = shift(row.ranks.get_untracked(), "ranks");
            let value = shift(row.value.get_untracked(), "value");
            match row.stat.get_untracked() {
                Some(stat) => list.push(StatModifier { stat, ranks, value }),
                None => local.push(FieldError {
                    field: format!("modifiers.{index}.stat"),
                    message: "Choisissez une statistique.".into(),
                }),
            }
        }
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
    let available_abilities = Memo::new(move |_| {
        let chosen = grants.get();
        ability_options.with(|options| {
            options
                .iter()
                .filter(|(id, _)| !chosen.contains(id))
                .cloned()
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
                            if let Some(chosen) = Rarity::from_code(&event_target_value(&ev)) {
                                rarity.set(chosen);
                            }
                        }
                    >
                        {Rarity::ALL.into_iter().map(|option| view! {
                            <option value=option.code() selected=move || rarity.get() == option>
                                {option.label()}
                            </option>
                        }).collect_view()}
                    </select>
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
                <ul class="modifier-rows">
                    <For
                        each=move || modifiers.get()
                        key=|row| row.key
                        children=move |row: ModifierRow| {
                            let key = row.key;
                            let index = Memo::new(move |_| {
                                modifiers.with(|rows| rows.iter().position(|r| r.key == key).unwrap_or(0))
                            });
                            let row_error = move |field: &'static str| {
                                error_on(errors, format!("modifiers.{}.{field}", index.get()))
                            };
                            view! {
                                <li class="modifier-row">
                                    <select
                                        class="input"
                                        class:invalid=move || row_error("stat").is_some()
                                        aria-label="Statistique"
                                        on:change=move |ev| row.stat.set(event_target_value(&ev).parse().ok())
                                    >
                                        <option value="" selected=move || row.stat.get().is_none()>"Statistique…"</option>
                                        {move || stat_options.get().into_iter().map(|(stat, label)| view! {
                                            <option value=stat.to_string() selected=move || row.stat.get() == Some(stat)>{label}</option>
                                        }).collect_view()}
                                    </select>
                                    <input
                                        type="text"
                                        inputmode="numeric"
                                        class="input modifier-number"
                                        class:invalid=move || row_error("ranks").is_some()
                                        aria-label="Rangs"
                                        placeholder="Rangs (+1)"
                                        bind:value=row.ranks
                                    />
                                    <Show when=move || internal.get()>
                                        <input
                                            type="text"
                                            inputmode="numeric"
                                            class="input modifier-number"
                                            class:invalid=move || row_error("value").is_some()
                                            aria-label="Valeur interne"
                                            placeholder="Valeur interne"
                                            bind:value=row.value
                                        />
                                    </Show>
                                    <button
                                        type="button"
                                        class="icon-button"
                                        title="Retirer cet effet"
                                        aria-label="Retirer cet effet"
                                        on:click=move |_| modifiers.update(|rows| rows.retain(|r| r.key != key))
                                    >
                                        "\u{2715}"
                                    </button>
                                    {move || {
                                        ["stat", "ranks", "value"]
                                            .into_iter()
                                            .filter_map(row_error)
                                            .map(|message| view! { <span class="field-error modifier-error">{message}</span> })
                                            .collect_view()
                                    }}
                                </li>
                            }
                        }
                    />
                </ul>
                {move || field_error("modifiers").map(|message| view! { <span class="field-error">{message}</span> })}
                <div class="form-actions">
                    <button
                        type="button"
                        class="button button-small"
                        disabled={move || modifiers.with(|rows| rows.len() >= ITEM_EFFECTS_MAX) || stat_options.with(Vec::is_empty)}
                        on:click=move |_| modifiers.update(|rows| rows.push(modifier_row(None)))
                    >
                        "Ajouter un effet sur une statistique"
                    </button>
                </div>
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
                {move || field_error("grants").map(|message| view! { <span class="field-error">{message}</span> })}
                <Show when=move || !available_abilities.with(Vec::is_empty) && grants.with(|g| g.len() < ITEM_EFFECTS_MAX)>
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
                            {move || available_abilities.get().into_iter().map(|(ability, label)| view! {
                                <option value=ability.to_string()>{label}</option>
                            }).collect_view()}
                        </select>
                    </label>
                </Show>
            </fieldset>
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
    name: String,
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
    let name = StoredValue::new(name);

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
        let label = name.get_value();
        spawn_local(async move {
            let give = GiveItem {
                character,
                quantity: count,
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
