//! Inventaire et équipement d'un personnage dans l'interface : les
//! emplacements et les possessions, tenus par le MJ depuis la fiche, vus par
//! le joueur et rangés par lui si le MJ le permet. Les objets se glissent
//! d'une ligne à l'autre ou vers un emplacement ; des boutons et des menus
//! font la même chose au clavier et sur écran tactile.

use std::sync::atomic::{AtomicU32, Ordering};

use jdr_core::inventory::{
    INVENTORY_MAX, InventoryTotals, describe_equipment, describe_item_effects, equipment_effects,
};
use jdr_core::{
    AssetId, CampaignId, CharacterId, EquipmentSlot, EquipmentSlotId, FieldError, InventoryEntry,
    InventoryEntryDraft, InventoryEntryId, InventoryLine, ItemCategory, ItemDefinition, ItemId,
    ItemPick, ItemTag, PlayerInventoryEntry, QualityId, RarityId,
};
use jdr_shared::{ItemCatalogView, OwnCharacter, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::{self, ClientError};
use crate::auth::use_auth;
use crate::components::{ErrorNotice, Loading};
use crate::pages::rarities::TagView;
use crate::pages::stats::{error_on, plural};

/// Pictogramme d'une catégorie, quand l'objet n'a pas d'illustration.
pub(crate) const fn category_glyph(category: ItemCategory) -> &'static str {
    match category {
        ItemCategory::Weapon => "\u{2694}\u{FE0E}",
        ItemCategory::Armor => "\u{26E8}",
        ItemCategory::Accessory => "\u{25C7}",
        ItemCategory::Consumable => "\u{2697}\u{FE0E}",
        ItemCategory::Resource => "\u{25C8}",
        ItemCategory::Quest => "\u{2709}\u{FE0E}",
        ItemCategory::Magic => "\u{2726}",
        ItemCategory::Material => "\u{26CF}\u{FE0E}",
        ItemCategory::Misc => "\u{2022}",
    }
}

/// Vignette d'un objet : son illustration, ou le pictogramme de sa catégorie.
#[component]
pub fn ItemThumb(
    image: Option<AssetId>,
    category: ItemCategory,
    #[prop(optional)] large: bool,
) -> impl IntoView {
    let size = if large { " item-thumb-large" } else { "" };
    match image {
        Some(id) => view! {
            <img class=format!("item-thumb{size}") src=routes::asset(id) alt="" loading="lazy" />
        }
        .into_any(),
        None => view! {
            <span class=format!("item-thumb item-thumb-empty{size}") aria-hidden="true">
                {category_glyph(category)}
            </span>
        }
        .into_any(),
    }
}

/// « poids 1,5 · valeur 250 », ou rien.
pub(crate) fn measures(item: &ItemDefinition) -> String {
    let mut parts = Vec::new();
    if let Some(weight) = item.weight {
        parts.push(format!("poids {weight}"));
    }
    if let Some(value) = item.value {
        parts.push(format!("valeur {value}"));
    }
    parts.join(" · ")
}

/// Ce qu'on sait d'un objet : propriétés, description, qualité de
/// l'exemplaire, effets, conditions.
#[component]
pub fn ItemDetails(
    item: ItemDefinition,
    effects: Vec<String>,
    quality: Option<ItemTag>,
) -> impl IntoView {
    let quality = quality.filter(|quality| !quality.description.is_empty());
    let ItemDefinition {
        description,
        properties,
        effects: text,
        conditions,
        ..
    } = item;
    let empty = description.is_empty()
        && properties.is_empty()
        && text.is_empty()
        && conditions.is_empty()
        && effects.is_empty()
        && quality.is_none();
    view! {
        <div class="item-details">
            {empty.then(|| view! { <p class="muted">"Pas de description."</p> })}
            {(!properties.is_empty()).then(|| view! {
                <ul class="chips">
                    {properties.into_iter().map(|property| view! { <li class="chip">{property}</li> }).collect_view()}
                </ul>
            })}
            {(!description.is_empty()).then(|| view! { <p class="item-description">{description}</p> })}
            {quality.map(|quality| view! {
                <p class="item-detail-text"><strong>{format!("{} : ", quality.name)}</strong>{quality.description}</p>
            })}
            {(!effects.is_empty()).then(|| view! {
                <ul class="item-effect-lines">
                    {effects.into_iter().map(|effect| view! { <li>{effect}</li> }).collect_view()}
                </ul>
            })}
            {(!text.is_empty()).then(|| view! {
                <p class="item-detail-text"><strong>"Effets : "</strong>{text}</p>
            })}
            {(!conditions.is_empty()).then(|| view! {
                <p class="item-detail-text"><strong>"Conditions : "</strong>{conditions}</p>
            })}
        </div>
    }
}

/// « 4 objets · poids 12,5 · valeur 300 ».
fn totals_text(totals: InventoryTotals) -> String {
    let count = u32::try_from(totals.count).unwrap_or(u32::MAX);
    let mut parts = vec![plural(count, "objet", "objets")];
    if totals.weight.hundredths() > 0 {
        parts.push(format!("poids {}", totals.weight));
    }
    if totals.value.hundredths() > 0 {
        parts.push(format!("valeur {}", totals.value));
    }
    parts.join(" · ")
}

static NEXT_KEY: AtomicU32 = AtomicU32::new(1);

/// Ce qu'une ligne montre de son exemplaire : l'objet à sa rareté, avec sa
/// qualité, et ce qu'il fait équipé.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Shown {
    item: ItemDefinition,
    rarity: Option<ItemTag>,
    quality: Option<ItemTag>,
    effects: Vec<String>,
}

impl Shown {
    /// Vu par le MJ, depuis le catalogue.
    fn of(view: &ItemCatalogView, pick: ItemPick) -> Option<Self> {
        let rules = view.rules();
        let item = rules.resolve(pick)?;
        Some(Self {
            rarity: rules.rarity(item.rarity).map(Into::into),
            quality: pick
                .quality
                .and_then(|id| rules.quality(id))
                .map(Into::into),
            effects: describe_item_effects(
                &item,
                &view.stats,
                &view.abilities,
                view.internal_values,
            ),
            item,
        })
    }
}

/// Une ligne du tableau.
#[derive(Debug, Clone, Copy)]
struct Row {
    /// Stable tant que la ligne existe, pour l'affichage.
    key: u32,
    id: Option<InventoryEntryId>,
    item: ItemId,
    /// Quantité enregistrée : le joueur n'en reçoit pas davantage.
    held: u32,
    /// Charges d'un exemplaire neuf.
    charges: Option<u32>,
    shown: RwSignal<Shown>,
    rarity: RwSignal<Option<RarityId>>,
    quality: RwSignal<Option<QualityId>>,
    /// Charges qui restent, quand il en a.
    left: RwSignal<String>,
    quantity: RwSignal<String>,
    note: RwSignal<String>,
    slot: RwSignal<Option<EquipmentSlotId>>,
}

impl Row {
    fn new(entry: Option<&InventoryEntry>, shown: Shown) -> Self {
        let left = shown.item.charges_left(entry.map_or(0, |entry| entry.used));
        Self {
            key: NEXT_KEY.fetch_add(1, Ordering::Relaxed),
            id: entry.map(|entry| entry.id),
            item: shown.item.id,
            held: entry.map_or(0, |entry| entry.quantity),
            charges: shown.item.charges,
            rarity: RwSignal::new(entry.and_then(|entry| entry.rarity)),
            quality: RwSignal::new(entry.and_then(|entry| entry.quality)),
            left: RwSignal::new(left.map(|left| left.to_string()).unwrap_or_default()),
            quantity: RwSignal::new(entry.map_or(1, |entry| entry.quantity).to_string()),
            note: RwSignal::new(entry.map(|entry| entry.note.clone()).unwrap_or_default()),
            slot: RwSignal::new(entry.and_then(|entry| entry.slot)),
            shown: RwSignal::new(shown),
        }
    }

    fn of_line(line: InventoryLine) -> Self {
        let InventoryLine {
            entry,
            item,
            rarity,
            quality,
            effects,
        } = line;
        Self::new(
            Some(&entry),
            Shown {
                item,
                rarity,
                quality,
                effects,
            },
        )
    }

    /// Quantité saisie, si c'est un nombre.
    fn count(&self) -> Option<u32> {
        self.quantity.with(|text| text.trim().parse().ok())
    }

    fn pick(&self) -> ItemPick {
        ItemPick {
            item: self.item,
            rarity: self.rarity.get(),
            quality: self.quality.get(),
        }
    }

    fn accepts(&self, slot: EquipmentSlotId) -> bool {
        self.shown
            .with_untracked(|shown| shown.item.slots.contains(&slot))
    }
}

fn gm_rows(view: &ItemCatalogView, entries: &[InventoryEntry]) -> Vec<Row> {
    entries
        .iter()
        .filter_map(|entry| Some(Row::new(Some(entry), Shown::of(view, entry.into())?)))
        .collect()
}

/// Qui manipule le tableau.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Lecture seule.
    View,
    /// Le joueur range : il n'en gagne pas davantage et garde ses objets de
    /// quête.
    Player,
    /// Le MJ : tout.
    GameMaster,
}

/// Ce qui est glissé.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Drag {
    key: u32,
    /// Depuis un emplacement : le lâcher dans les possessions le déséquipe.
    from_slot: bool,
}

/// Où il serait lâché.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Slot(EquipmentSlotId),
    Row(u32),
    Bag,
}

/// Le tableau d'un inventaire : les emplacements d'équipement, puis toutes
/// les possessions dans leur ordre. `on_edit` est appelé à chaque changement.
#[component]
fn InventoryBoard(
    rows: RwSignal<Vec<Row>>,
    #[prop(into)] slots: Signal<Vec<EquipmentSlot>>,
    mode: Mode,
    errors: RwSignal<Vec<FieldError>>,
    on_edit: impl Fn() + Copy + Send + Sync + 'static,
    /// Pour le MJ, qui choisit la rareté et la qualité de chaque exemplaire.
    #[prop(optional)]
    catalog: Option<RwSignal<Option<ItemCatalogView>>>,
    /// Le joueur dépense une charge, hors du rangement.
    #[prop(optional_no_strip)]
    on_use: Option<Callback<InventoryEntryId>>,
) -> impl IntoView {
    let editable = mode != Mode::View;
    let draggable = editable.then_some("true");
    let dragged = RwSignal::new(None::<Drag>);
    let target = RwSignal::new(None::<Target>);

    let slot_of = move |key: u32| {
        rows.with_untracked(|rows| rows.iter().find(|row| row.key == key).map(|row| row.slot))
    };
    let equip = move |key: u32, slot: EquipmentSlotId| {
        let Some(capacity) = slots.with_untracked(|slots| {
            slots
                .iter()
                .find(|s| s.id == slot)
                .map(|s| usize::from(s.capacity))
        }) else {
            return;
        };
        let found = rows.with_untracked(|rows| {
            let row = rows.iter().find(|row| row.key == key)?;
            if !row.accepts(slot) {
                return None;
            }
            let others: Vec<RwSignal<Option<EquipmentSlotId>>> = rows
                .iter()
                .filter(|other| other.key != key && other.slot.get_untracked() == Some(slot))
                .map(|other| other.slot)
                .collect();
            Some((row.slot, others))
        });
        let Some((chosen, others)) = found else {
            return;
        };
        if chosen.get_untracked() == Some(slot) {
            return;
        }
        // Emplacement plein : le premier objet retourne dans les possessions.
        if others.len() >= capacity
            && let Some(first) = others.first()
        {
            first.set(None);
        }
        chosen.set(Some(slot));
        on_edit();
    };
    let unequip = move |key: u32| {
        if let Some(slot) = slot_of(key)
            && slot.get_untracked().is_some()
        {
            slot.set(None);
            on_edit();
        }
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
        on_edit();
    };
    // Place la ligne avant une autre, ou à la fin.
    let move_before = move |key: u32, before: Option<u32>| {
        if Some(key) == before {
            return;
        }
        rows.update(|rows| {
            let Some(from) = rows.iter().position(|row| row.key == key) else {
                return;
            };
            let row = rows.remove(from);
            let at = before
                .and_then(|before| rows.iter().position(|row| row.key == before))
                .unwrap_or(rows.len());
            rows.insert(at, row);
        });
        on_edit();
    };
    let remove = move |key: u32| {
        rows.update(|rows| rows.retain(|row| row.key != key));
        on_edit();
    };
    // Utiliser un consommable : un de moins ; le dernier disparaît.
    let consume = move |key: u32| {
        let Some(quantity) = rows.with_untracked(|rows| {
            rows.iter()
                .find(|row| row.key == key)
                .map(|row| row.quantity)
        }) else {
            return;
        };
        match quantity.with_untracked(|text| text.trim().parse::<u32>().ok()) {
            Some(count) if count > 1 => {
                quantity.set((count - 1).to_string());
                on_edit();
            }
            _ => remove(key),
        }
    };

    let start_drag = move |ev: leptos::ev::DragEvent, drag: Drag| {
        if let Some(transfer) = ev.data_transfer() {
            // Certains navigateurs ne lancent le glisser qu'avec une donnée.
            let _ = transfer.set_data("text/plain", &drag.key.to_string());
            transfer.set_effect_allowed("move");
        }
        dragged.set(Some(drag));
    };
    let end_drag = move || {
        dragged.set(None);
        target.set(None);
    };
    let fits = move |key: u32, slot: EquipmentSlotId| {
        rows.with_untracked(|rows| rows.iter().any(|row| row.key == key && row.accepts(slot)))
    };

    let slot_card = move |slot: EquipmentSlot| {
        let id = slot.id;
        let capacity = slot.capacity;
        let equipped = Memo::new(move |_| {
            rows.with(|rows| {
                rows.iter()
                    .filter(|row| row.slot.get() == Some(id))
                    .map(|row| {
                        row.shown.with(|shown| {
                            let item = &shown.item;
                            (row.key, item.name.clone(), item.image, item.category)
                        })
                    })
                    .collect::<Vec<_>>()
            })
        });
        let allowed = move || dragged.get().is_some_and(|drag| fits(drag.key, id));
        view! {
            <div
                class="equipment-slot"
                class:equipment-slot-filled=move || !equipped.with(Vec::is_empty)
                class:drop-allowed=allowed
                class:drop-over=move || target.get() == Some(Target::Slot(id))
                on:dragover=move |ev: leptos::ev::DragEvent| {
                    if dragged.get_untracked().is_some_and(|drag| fits(drag.key, id)) {
                        ev.prevent_default();
                        target.set(Some(Target::Slot(id)));
                    }
                }
                on:dragleave=move |_| {
                    if target.get_untracked() == Some(Target::Slot(id)) {
                        target.set(None);
                    }
                }
                on:drop=move |ev: leptos::ev::DragEvent| {
                    ev.prevent_default();
                    if let Some(drag) = dragged.get_untracked() {
                        equip(drag.key, id);
                    }
                    end_drag();
                }
            >
                <div class="equipment-slot-head">
                    <span class="equipment-slot-name">{slot.name}</span>
                    <span class="equipment-slot-count">
                        {move || format!("{}/{capacity}", equipped.with(Vec::len))}
                    </span>
                </div>
                <Show
                    when=move || !equipped.with(Vec::is_empty)
                    fallback=|| view! { <span class="equipment-slot-empty">"Libre"</span> }
                >
                    <ul class="equipment-slot-items">
                        {move || equipped.get().into_iter().map(|(key, name, image, category)| {
                            let label = format!("Ranger {name} dans les possessions");
                            view! {
                                <li
                                    class="slot-item"
                                    draggable=draggable
                                    on:dragstart=move |ev| start_drag(ev, Drag { key, from_slot: true })
                                    on:dragend=move |_| end_drag()
                                >
                                    <ItemThumb image=image category=category />
                                    <span class="slot-item-name">{name}</span>
                                    {editable.then(|| view! {
                                        <button
                                            type="button"
                                            class="icon-button"
                                            title=label.clone()
                                            aria-label=label
                                            on:click=move |_| unequip(key)
                                        >
                                            "\u{2715}"
                                        </button>
                                    })}
                                </li>
                            }
                        }).collect_view()}
                    </ul>
                </Show>
            </div>
        }
    };

    let render_row = move |row: Row| {
        let Row {
            key,
            held,
            charges,
            shown,
            rarity,
            quality,
            left,
            quantity,
            note,
            slot,
            ..
        } = row;
        // Emplacements, catégorie et illustration valent pour toute rareté.
        let item = shown.with_untracked(|shown| shown.item.clone());
        let index = Memo::new(move |_| {
            rows.with(|rows| rows.iter().position(|row| row.key == key).unwrap_or(0))
        });
        let last = Memo::new(move |_| rows.with(|rows| index.get() + 1 >= rows.len()));
        let error = move |field: &'static str| {
            error_on(errors, format!("inventory.{}.{field}", index.get()))
        };
        let open = RwSignal::new(false);
        // La ligne ne se glisse que si l'appui commence hors d'un champ :
        // certains navigateurs empêchent sinon de sélectionner le texte saisi.
        let armed = RwSignal::new(false);
        let name = item.name.clone();
        let item_slots = item.slots.clone();
        let allowed = Memo::new(move |_| {
            slots.with(|slots| {
                slots
                    .iter()
                    .filter(|s| item_slots.contains(&s.id))
                    .map(|s| (s.id, s.name.clone()))
                    .collect::<Vec<_>>()
            })
        });
        let slot_name = move || {
            slot.get().and_then(|id| {
                slots.with(|slots| slots.iter().find(|s| s.id == id).map(|s| s.name.clone()))
            })
        };
        let equippable = item.equippable();
        let keeps = mode == Mode::Player && item.category == ItemCategory::Quest;
        // Un objet à charges se vide avant de se jeter.
        let consumable =
            mode == Mode::Player && item.category == ItemCategory::Consumable && charges.is_none();
        let image = item.image;
        let category = item.category;
        let charges_text = move || {
            charges.map(|max| {
                let left = left.with(|left| left.trim().parse::<u32>().unwrap_or(0));
                let unit = if max > 1 { "charges" } else { "charge" };
                format!(" · {left}/{max}\u{a0}{unit}")
            })
        };
        // Le MJ change la nature de l'exemplaire : le reste de la ligne suit.
        let change = move || {
            let now = catalog.and_then(|catalog| {
                catalog.with_untracked(|c| Shown::of(c.as_ref()?, untrack(|| row.pick())))
            });
            if let Some(now) = now {
                shown.set(now);
            }
            on_edit();
        };
        let (rarities, qualities) = catalog
            .and_then(|catalog| {
                catalog.with_untracked(|c| {
                    let c = c.as_ref()?;
                    let item = c.items.iter().find(|item| item.id == row.item)?;
                    let rarities: Vec<(RarityId, String, bool)> = c
                        .rarities
                        .iter()
                        .filter(|r| !item.variants.is_empty() && item.exists_at(r.id))
                        .map(|r| (r.id, r.name.clone(), r.id == item.rarity))
                        .collect();
                    let qualities: Vec<(QualityId, String)> =
                        c.qualities.iter().map(|q| (q.id, q.name.clone())).collect();
                    Some((rarities, qualities))
                })
            })
            .unwrap_or_default();
        let settable = mode == Mode::GameMaster
            && (!rarities.is_empty() || !qualities.is_empty() || charges.is_some());
        let copy_view = settable.then(|| {
            let name = item.name.clone();
            view! {
                <div class="inventory-row-copy">
                    {(!rarities.is_empty()).then(|| view! {
                        <label>
                            <span>"Rareté"</span>
                            <select
                                class="input"
                                class:invalid=move || error("rarity").is_some()
                                aria-label=format!("Rareté : {name}")
                                on:change=move |ev| {
                                    rarity.set(event_target_value(&ev).parse().ok());
                                    change();
                                }
                            >
                                {rarities.into_iter().map(|(id, label, base)| view! {
                                    <option
                                        value=id.to_string()
                                        selected=move || rarity.get().map_or(base, |chosen| chosen == id)
                                    >
                                        {label}
                                    </option>
                                }).collect_view()}
                            </select>
                        </label>
                    })}
                    {(!qualities.is_empty()).then(|| view! {
                        <label>
                            <span>"Qualité"</span>
                            <select
                                class="input"
                                class:invalid=move || error("quality").is_some()
                                aria-label=format!("Qualité : {name}")
                                on:change=move |ev| {
                                    quality.set(event_target_value(&ev).parse().ok());
                                    change();
                                }
                            >
                                <option value="" selected=move || quality.get().is_none()>"Ordinaire"</option>
                                {qualities.into_iter().map(|(id, label)| view! {
                                    <option value=id.to_string() selected=move || quality.get() == Some(id)>{label}</option>
                                }).collect_view()}
                            </select>
                        </label>
                    })}
                    {charges.map(|max| view! {
                        <label>
                            <span>"Charges"</span>
                            <input
                                type="number"
                                class="input"
                                class:invalid=move || error("used").is_some()
                                min="0"
                                max=max.to_string()
                                aria-label=format!("Charges restantes : {name}")
                                on:input=move |_| on_edit()
                                bind:value=left
                            />
                            <span>{format!("/ {max}")}</span>
                        </label>
                    })}
                </div>
            }
        });
        // Dépenser une charge ne passe pas par le rangement.
        let use_view = on_use
            .zip(row.id)
            .filter(|_| mode == Mode::View && charges.is_some())
            .map(|(on_use, id)| {
                let label = format!("Utiliser une charge : {}", item.name);
                view! {
                    <button
                        type="button"
                        class="button button-small"
                        aria-label=label
                        disabled=move || left.with(|left| left == "0")
                        on:click=move |_| on_use.run(id)
                    >
                        "Utiliser une charge"
                    </button>
                }
            });

        let quantity_view = match mode {
            Mode::View => (quantity.get_untracked() != "1").then(|| {
                view! { <span class="inventory-quantity">{format!("\u{d7}{}", quantity.get_untracked())}</span> }
                    .into_any()
            }),
            Mode::Player if held <= 1 => None,
            _ => Some(
                view! {
                    <input
                        type="number"
                        class="input inventory-quantity-input"
                        class:invalid=move || error("quantity").is_some()
                        min="1"
                        max=(mode == Mode::Player).then(|| held.to_string())
                        aria-label=format!("Quantité : {name}")
                        on:input=move |_| on_edit()
                        bind:value=quantity
                    />
                }
                .into_any(),
            ),
        };
        let name = item.name.clone();
        let slot_view = if !equippable {
            None
        } else if editable {
            Some(
                view! {
                    <select
                        class="input inventory-slot-select"
                        class:invalid=move || error("slot").is_some()
                        aria-label=format!("Emplacement : {name}")
                        on:change=move |ev| match event_target_value(&ev).parse() {
                            Ok(id) => equip(key, id),
                            Err(_) => unequip(key),
                        }
                    >
                        <option value="" selected=move || slot.get().is_none()>"Dans les possessions"</option>
                        {move || allowed.get().into_iter().map(|(id, label)| view! {
                            <option value=id.to_string() selected=move || slot.get() == Some(id)>
                                {format!("Équipé : {label}")}
                            </option>
                        }).collect_view()}
                    </select>
                }
                .into_any(),
            )
        } else {
            Some(
                view! {
                    {move || slot_name().map(|label| view! {
                        <span class="slot-badge">{format!("Équipé : {label}")}</span>
                    })}
                }
                .into_any(),
            )
        };
        let name = item.name.clone();
        let actions = editable.then(|| {
            let up = format!("Monter {name}");
            let down = format!("Descendre {name}");
            let drop_label = if mode == Mode::Player { "Jeter" } else { "Retirer" };
            view! {
                <div class="inventory-row-actions">
                    <button
                        type="button"
                        class="icon-button"
                        title=up.clone()
                        aria-label=up
                        disabled=move || index.get() == 0
                        on:click=move |_| move_by(key, -1)
                    >
                        "\u{2191}"
                    </button>
                    <button
                        type="button"
                        class="icon-button"
                        title=down.clone()
                        aria-label=down
                        disabled=move || last.get()
                        on:click=move |_| move_by(key, 1)
                    >
                        "\u{2193}"
                    </button>
                    {consumable.then(|| view! {
                        <button type="button" class="button button-small" on:click=move |_| consume(key)>
                            "Utiliser"
                        </button>
                    })}
                    {if keeps {
                        view! {
                            <span class="inventory-kept" title="Un objet de quête ne se jette pas.">"Objet de quête"</span>
                        }
                        .into_any()
                    } else {
                        view! {
                            <button type="button" class="button button-small" on:click=move |_| remove(key)>
                                {drop_label}
                            </button>
                        }
                        .into_any()
                    }}
                </div>
            }
        });
        let note_view = if editable {
            view! {
                <input
                    type="text"
                    class="input inventory-note"
                    class:invalid=move || error("note").is_some()
                    placeholder="Note"
                    aria-label=format!("Note : {}", item.name)
                    on:input=move |_| on_edit()
                    bind:value=note
                />
            }
            .into_any()
        } else {
            let text = note.get_untracked();
            (!text.is_empty())
                .then(|| view! { <p class="inventory-note-text">{text}</p> })
                .into_any()
        };

        view! {
            <li
                class="inventory-row"
                class:inventory-row-equipped=move || slot.get().is_some()
                class:drop-over=move || target.get() == Some(Target::Row(key))
                class:dragging=move || dragged.get().is_some_and(|drag| drag.key == key)
                draggable=move || (editable && armed.get()).then_some("true")
                on:pointerdown=move |ev| {
                    let in_field = event_target::<web_sys::Element>(&ev)
                        .closest("input, select, textarea, button")
                        .ok()
                        .flatten()
                        .is_some();
                    armed.set(!in_field);
                }
                on:dragstart=move |ev| start_drag(ev, Drag { key, from_slot: false })
                on:dragend=move |_| end_drag()
                on:dragover=move |ev: leptos::ev::DragEvent| {
                    if dragged.get_untracked().is_some() {
                        ev.prevent_default();
                        ev.stop_propagation();
                        target.set(Some(Target::Row(key)));
                    }
                }
                on:drop=move |ev: leptos::ev::DragEvent| {
                    ev.prevent_default();
                    ev.stop_propagation();
                    if let Some(drag) = dragged.get_untracked() {
                        move_before(drag.key, Some(key));
                        if drag.from_slot {
                            unequip(drag.key);
                        }
                    }
                    end_drag();
                }
            >
                <div class="inventory-row-main">
                    {editable.then(|| view! {
                        <span class="drag-handle" aria-hidden="true" title="Glisser pour déplacer">"\u{283F}"</span>
                    })}
                    <ItemThumb image=image category=category />
                    <div class="inventory-row-title">
                        <button
                            type="button"
                            class="item-toggle"
                            aria-expanded=move || open.get().to_string()
                            on:click=move |_| open.update(|open| *open = !*open)
                        >
                            {move || shown.with(|shown| shown.item.name.clone())}
                        </button>
                        <span class="inventory-row-meta">
                            {move || shown.with(|shown| {
                                let facts = measures(&shown.item);
                                view! {
                                    {shown.rarity.clone().map(|tag| view! { <TagView tag=tag /> })}
                                    " "
                                    {shown.quality.clone().map(|tag| view! { <TagView tag=tag /> })}
                                    {format!(" {}", category.label())}
                                    {(!facts.is_empty()).then(|| format!(" · {facts}"))}
                                }
                            })}
                            {charges_text}
                        </span>
                    </div>
                    {quantity_view}
                    {slot_view}
                    {use_view}
                    {actions}
                </div>
                {copy_view}
                {note_view}
                {move || {
                    ["item", "rarity", "quality", "used", "quantity", "slot", "note"]
                        .into_iter()
                        .filter_map(error)
                        .map(|message| view! { <p class="field-error">{message}</p> })
                        .collect_view()
                }}
                {move || open.get().then(|| {
                    let Shown { item, quality, effects, .. } = shown.get();
                    view! { <ItemDetails item=item effects=effects quality=quality /> }
                })}
            </li>
        }
    };

    let totals = Memo::new(move |_| {
        let items: Vec<(ItemDefinition, u32)> = rows.with(|rows| {
            rows.iter()
                .map(|row| {
                    (
                        row.shown.with(|shown| shown.item.clone()),
                        row.count().unwrap_or(0),
                    )
                })
                .collect()
        });
        InventoryTotals::of(items.iter().map(|(item, count)| (item, *count)))
    });

    view! {
        <div class="inventory-board" class:inventory-dragging=move || dragged.get().is_some()>
            <Show when=move || !slots.with(Vec::is_empty)>
                <section class="equipment-slots" aria-label="Équipement">
                    {move || slots.get().into_iter().map(slot_card).collect_view()}
                </section>
            </Show>
            <section
                class="inventory-bag"
                aria-label="Possessions"
                class:drop-over=move || target.get() == Some(Target::Bag)
                on:dragover=move |ev: leptos::ev::DragEvent| {
                    if dragged.get_untracked().is_some() {
                        ev.prevent_default();
                        target.set(Some(Target::Bag));
                    }
                }
                on:drop=move |ev: leptos::ev::DragEvent| {
                    ev.prevent_default();
                    if let Some(drag) = dragged.get_untracked() {
                        if drag.from_slot {
                            unequip(drag.key);
                        } else {
                            move_before(drag.key, None);
                        }
                    }
                    end_drag();
                }
            >
                <div class="inventory-bag-head">
                    <h4>"Possessions"</h4>
                    <span class="inventory-totals">{move || totals_text(totals.get())}</span>
                </div>
                <Show
                    when=move || !rows.with(Vec::is_empty)
                    fallback=|| view! { <p class="muted">"Rien pour l'instant."</p> }
                >
                    <ol class="inventory-list">
                        <For each=move || rows.get() key=|row| row.key children=render_row />
                    </ol>
                </Show>
                {move || error_on(errors, "inventory".into()).map(|message| view! { <p class="field-error">{message}</p> })}
            </section>
        </div>
    }
}

/// Inventaire d'un personnage, côté MJ : ses objets, leur quantité, ce qu'il
/// a d'équipé, et ce que fait son équipement.
#[component]
pub fn CharacterInventoryEditor(campaign: CampaignId, character: CharacterId) -> impl IntoView {
    let auth = use_auth();
    let catalog = RwSignal::new(None::<ItemCatalogView>);
    let rows = RwSignal::new(Vec::<Row>::new());
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    let dirty = RwSignal::new(false);
    let saved = RwSignal::new(false);

    spawn_local(async move {
        let loaded = async {
            let view = api::get::<ItemCatalogView>(&routes::campaign_items(campaign)).await?;
            let entries = api::get::<Vec<InventoryEntry>>(&routes::campaign_character_inventory(
                campaign, character,
            ))
            .await?;
            Ok::<_, ClientError>((view, entries))
        }
        .await;
        match loaded {
            Ok((view, entries)) => {
                rows.set(gm_rows(&view, &entries));
                catalog.set(Some(view));
            }
            Err(error) => {
                auth.handle(&error);
                failure.set(Some(error));
            }
        }
    });

    let mark = move || {
        dirty.set(true);
        saved.set(false);
    };
    let slots = Signal::derive(move || {
        catalog.with(|c| c.as_ref().map(|c| c.slots.clone()).unwrap_or_default())
    });
    let summary = Memo::new(move |_| {
        let equipped: Vec<ItemPick> = rows.with(|rows| {
            rows.iter()
                .filter(|row| row.slot.get().is_some())
                .map(Row::pick)
                .collect()
        });
        catalog.with(|c| {
            c.as_ref()
                .map(|c| {
                    describe_equipment(
                        &equipment_effects(c.rules(), equipped),
                        &c.stats,
                        &c.abilities,
                        c.internal_values,
                    )
                })
                .unwrap_or_default()
        })
    });
    let choices = Memo::new(move |_| {
        catalog.with(|c| {
            let Some(c) = c else {
                return Vec::new();
            };
            ItemCategory::ALL
                .into_iter()
                .filter_map(|category| {
                    let items: Vec<(ItemId, String)> = c
                        .items
                        .iter()
                        .filter(|item| item.category == category)
                        .map(|item| (item.id, item.name.clone()))
                        .collect();
                    (!items.is_empty()).then_some((category, items))
                })
                .collect::<Vec<_>>()
        })
    });
    let add = move |id: ItemId| {
        let row =
            catalog.with_untracked(|c| Some(Row::new(None, Shown::of(c.as_ref()?, id.into())?)));
        if let Some(row) = row {
            rows.update(|rows| rows.push(row));
            mark();
        }
    };

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        let mut local = Vec::new();
        let drafts: Vec<InventoryEntryDraft> = rows.with_untracked(|rows| {
            rows.iter()
                .enumerate()
                .map(|(index, row)| {
                    let quantity = row
                        .quantity
                        .with_untracked(|text| text.trim().parse::<u32>().ok())
                        .filter(|count| *count >= 1)
                        .unwrap_or_else(|| {
                            local.push(FieldError {
                                field: format!("inventory.{index}.quantity"),
                                message: "Un nombre entier, 1 au moins.".into(),
                            });
                            1
                        });
                    let used = row.charges.map_or(0, |max| {
                        row.left
                            .with_untracked(|left| left.trim().parse::<u32>().ok())
                            .and_then(|left| max.checked_sub(left))
                            .unwrap_or_else(|| {
                                local.push(FieldError {
                                    field: format!("inventory.{index}.used"),
                                    message: format!("De 0 à {max} charges."),
                                });
                                0
                            })
                    });
                    InventoryEntryDraft {
                        id: row.id,
                        item: row.item,
                        rarity: row.rarity.get_untracked(),
                        quality: row.quality.get_untracked(),
                        used,
                        quantity,
                        note: row.note.get_untracked(),
                        slot: row.slot.get_untracked(),
                    }
                })
                .collect()
        });
        if !local.is_empty() {
            errors.set(local);
            return;
        }
        errors.set(Vec::new());
        busy.set(true);
        spawn_local(async move {
            let path = routes::campaign_character_inventory(campaign, character);
            match api::put::<_, Vec<InventoryEntry>>(&path, &drafts).await {
                Ok(stored) => {
                    let rebuilt = catalog
                        .try_with_untracked(|c| c.as_ref().map(|c| gm_rows(c, &stored)))
                        .flatten();
                    if let Some(rebuilt) = rebuilt {
                        rows.set(rebuilt);
                    }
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

    view! {
        <form class="panel form inventory-editor" on:submit=submit novalidate>
            <h2>"Inventaire et équipement"</h2>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <Show when=move || catalog.with(Option::is_none) && failure.with(Option::is_none)>
                <Loading />
            </Show>
            <Show when=move || catalog.with(Option::is_some)>
                <InventoryBoard
                    rows=rows
                    slots=slots
                    mode=Mode::GameMaster
                    errors=errors
                    on_edit=mark
                    catalog=catalog
                />
                <Show when=move || !summary.with(Vec::is_empty)>
                    <section class="equipment-effects" aria-label="Effets de l'équipement">
                        <h4>"Effets de l'équipement"</h4>
                        <ul class="item-effect-lines">
                            {move || summary.get().into_iter().map(|line| view! { <li>{line}</li> }).collect_view()}
                        </ul>
                    </section>
                </Show>
                <Show
                    when=move || !choices.with(Vec::is_empty)
                    fallback=|| view! {
                        <p class="muted">"Le catalogue est vide : décrivez les objets dans l'onglet « Objets »."</p>
                    }
                >
                    <label class="field inventory-add">
                        <span class="field-label">"Ajouter"</span>
                        <select
                            class="input"
                            disabled={move || rows.with(|rows| rows.len() >= INVENTORY_MAX)}
                            on:change=move |ev| {
                                if let Ok(id) = event_target_value(&ev).parse() {
                                    add(id);
                                }
                                // Le menu revient sur son invite.
                                event_target::<web_sys::HtmlSelectElement>(&ev).set_value("");
                            }
                        >
                            <option value="" selected=true>"Choisir dans le catalogue…"</option>
                            {move || choices.get().into_iter().map(|(category, items)| view! {
                                <optgroup label=category.plural()>
                                    {items.into_iter().map(|(id, name)| view! {
                                        <option value=id.to_string()>{name}</option>
                                    }).collect_view()}
                                </optgroup>
                            }).collect_view()}
                        </select>
                    </label>
                </Show>
                <div class="form-actions">
                    <button type="submit" class="button button-primary" disabled=move || busy.get()>
                        "Enregistrer l'inventaire"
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
            </Show>
        </form>
    }
}

/// L'inventaire d'un personnage, vu par son joueur. `on_use` dépense une
/// charge, si le MJ lui confie son inventaire.
#[component]
pub fn InventoryView(
    lines: Vec<InventoryLine>,
    slots: Vec<EquipmentSlot>,
    on_use: Option<Callback<InventoryEntryId>>,
) -> impl IntoView {
    let rows = RwSignal::new(lines.into_iter().map(Row::of_line).collect::<Vec<_>>());
    let errors = RwSignal::new(Vec::<FieldError>::new());
    view! {
        <InventoryBoard
            rows=rows
            slots=Signal::derive(move || slots.clone())
            mode=Mode::View
            errors=errors
            on_edit=|| ()
            on_use=on_use
        />
    }
}

/// Le joueur range son inventaire : ordre, équipement, notes ; il utilise
/// ou jette ce qu'il a, jamais ses objets de quête. Créé à l'ouverture : sa
/// saisie n'est pas effacée par les rafraîchissements de la page.
#[component]
pub fn PlayerInventoryEditor(
    campaign: CampaignId,
    character: CharacterId,
    lines: Vec<InventoryLine>,
    slots: Vec<EquipmentSlot>,
    on_done: impl Fn(bool) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let rows = RwSignal::new(lines.into_iter().map(Row::of_line).collect::<Vec<_>>());
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    let dirty = RwSignal::new(false);

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        if !dirty.get_untracked() {
            on_done(false);
            return;
        }
        failure.set(None);
        let mut local = Vec::new();
        let entries: Vec<PlayerInventoryEntry> = rows.with_untracked(|rows| {
            rows.iter()
                .enumerate()
                .filter_map(|(index, row)| {
                    let id = row.id?;
                    let quantity = row
                        .quantity
                        .with_untracked(|text| text.trim().parse::<u32>().ok())
                        .filter(|count| (1..=row.held).contains(count))
                        .unwrap_or_else(|| {
                            local.push(FieldError {
                                field: format!("inventory.{index}.quantity"),
                                message: format!(
                                    "De 1 à {} ; pour vous en défaire, jetez-le.",
                                    row.held
                                ),
                            });
                            1
                        });
                    Some(PlayerInventoryEntry {
                        id,
                        quantity,
                        note: row.note.get_untracked(),
                        slot: row.slot.get_untracked(),
                    })
                })
                .collect()
        });
        if !local.is_empty() {
            errors.set(local);
            return;
        }
        errors.set(Vec::new());
        busy.set(true);
        spawn_local(async move {
            let path = routes::player_character_inventory(campaign, character);
            match api::put::<_, OwnCharacter>(&path, &entries).await {
                Ok(_) => on_done(true),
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
        <form class="form inventory-editor" on:submit=submit novalidate>
            <p class="muted">
                "Glissez un objet vers un emplacement pour l'équiper, ou d'une ligne à l'autre "
                "pour le ranger ; les menus et les flèches font de même."
            </p>
            <InventoryBoard
                rows=rows
                slots=Signal::derive(move || slots.clone())
                mode=Mode::Player
                errors=errors
                on_edit=move || dirty.set(true)
            />
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary" disabled=move || busy.get()>
                    "Enregistrer"
                </button>
                <button type="button" class="button" on:click=move |_| on_done(false)>
                    "Annuler"
                </button>
            </div>
        </form>
    }
}
