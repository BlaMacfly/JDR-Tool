//! Raretés et qualités dans l'interface : leurs étiquettes, leurs éditeurs
//! (onglet « Objets » du MJ), et la saisie d'effets sur les statistiques, que
//! partagent les objets, leurs variantes et les qualités.

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};

use jdr_core::inventory::ITEM_EFFECTS_MAX;
use jdr_core::rarity::{QUALITIES_MAX, RARITIES_MAX, default_rarities};
use jdr_core::{
    CampaignId, FieldError, ItemTag, Measure, QualitiesDraft, QualityDraft, QualityId,
    RaritiesDraft, RarityDraft, RarityId, StatId, StatModifier,
};
use jdr_shared::{ItemCatalogView, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::api::{self, ClientError};
use crate::auth::{Auth, use_auth};
use crate::components::ErrorNotice;
use crate::pages::stats::{error_on, parse_value, plural};

/// Couleur d'une étiquette à laquelle le MJ n'en a pas donné.
const NEUTRAL: &str = "#a9a6b6";

static NEXT_KEY: AtomicU32 = AtomicU32::new(1);

pub(crate) fn next_key() -> u32 {
    NEXT_KEY.fetch_add(1, Ordering::Relaxed)
}

/// À qui appartiennent les lignes d'un formulaire : au formulaire, et non au
/// bouton qui les crée. Sinon elles disparaîtraient avec lui (un volet qu'on
/// replie, un exemple déjà choisi) alors que le formulaire les lit encore.
#[derive(Clone, Copy)]
pub(crate) struct RowKeeper(StoredValue<Owner>);

impl RowKeeper {
    /// À appeler dans le formulaire ; ses champs le retrouvent par
    /// [`RowKeeper::current`].
    pub(crate) fn provide() -> Self {
        let keeper = Self(StoredValue::new(Owner::new()));
        provide_context(keeper);
        keeper
    }

    pub(crate) fn current() -> Self {
        expect_context()
    }

    pub(crate) fn keep<T>(self, create: impl FnOnce() -> T) -> T {
        self.0.get_value().with(create)
    }
}

/// La rareté ou la qualité d'un objet, à sa couleur ; sa description au
/// survol.
#[component]
pub fn TagView(#[prop(into)] tag: ItemTag) -> impl IntoView {
    let color = if tag.color.is_empty() {
        NEUTRAL.to_owned()
    } else {
        tag.color
    };
    view! {
        <span
            class="rarity"
            style=format!("color: {color}")
            title=(!tag.description.is_empty()).then_some(tag.description)
        >
            {tag.name}
        </span>
    }
}

/// Champ facultatif « poids », « valeur »…
pub(crate) fn read_measure(
    text: &str,
    field: &str,
    errors: &mut Vec<FieldError>,
) -> Option<Measure> {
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

/// Un multiplicateur ; rien vaut ×1.
fn read_factor(text: &str, field: &str, errors: &mut Vec<FieldError>) -> Measure {
    read_measure(text, field, errors).unwrap_or_else(|| QualityDraft::new().effects)
}

/// Une ligne d'effet sur une statistique, en cours de saisie.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ModifierRow {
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

pub(crate) fn modifier_rows(modifiers: &[StatModifier]) -> Vec<ModifierRow> {
    modifiers.iter().map(|m| modifier_row(Some(m))).collect()
}

/// Lit des lignes d'effets ; les erreurs portent sur
/// `<prefix>modifiers.<n>.<champ>`. Suit les champs lus (pour un aperçu) ;
/// sans cela, l'appeler dans [`untrack`].
pub(crate) fn read_modifiers(
    rows: &[ModifierRow],
    prefix: &str,
    errors: &mut Vec<FieldError>,
) -> Vec<StatModifier> {
    let mut list = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let mut shift = |text: String, field: &str| match parse_value(&text) {
            Ok(number) => number.unwrap_or(0),
            Err(()) => {
                errors.push(FieldError {
                    field: format!("{prefix}modifiers.{index}.{field}"),
                    message: "Un nombre entier, ou rien.".into(),
                });
                0
            }
        };
        let ranks = shift(row.ranks.get(), "ranks");
        let value = shift(row.value.get(), "value");
        match row.stat.get() {
            Some(stat) => list.push(StatModifier { stat, ranks, value }),
            None => errors.push(FieldError {
                field: format!("{prefix}modifiers.{index}.stat"),
                message: "Choisissez une statistique.".into(),
            }),
        }
    }
    list
}

/// Effets sur les statistiques : une ligne par statistique, et de quoi en
/// ajouter.
#[component]
pub(crate) fn ModifierFields(
    rows: RwSignal<Vec<ModifierRow>>,
    catalog: RwSignal<Option<ItemCatalogView>>,
    errors: RwSignal<Vec<FieldError>>,
    /// Ce qui précède `modifiers.<n>` dans les erreurs : rien, ou
    /// `variants.2.`.
    #[prop(into)]
    prefix: Signal<String>,
    on_edit: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let keeper = RowKeeper::current();
    let stats = Memo::new(move |_| {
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
    let internal =
        Memo::new(move |_| catalog.with(|c| c.as_ref().is_some_and(|c| c.internal_values)));
    view! {
        <ul class="modifier-rows">
            <For
                each=move || rows.get()
                key=|row| row.key
                children=move |row: ModifierRow| {
                    let key = row.key;
                    let index = Memo::new(move |_| {
                        rows.with(|rows| rows.iter().position(|r| r.key == key).unwrap_or(0))
                    });
                    let row_error = move |field: &'static str| {
                        error_on(errors, format!("{}modifiers.{}.{field}", prefix.get(), index.get()))
                    };
                    view! {
                        <li class="modifier-row">
                            <select
                                class="input"
                                class:invalid=move || row_error("stat").is_some()
                                aria-label="Statistique"
                                on:change=move |ev| {
                                    row.stat.set(event_target_value(&ev).parse().ok());
                                    on_edit();
                                }
                            >
                                <option value="" selected=move || row.stat.get().is_none()>"Statistique…"</option>
                                {move || stats.get().into_iter().map(|(stat, label)| view! {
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
                                on:input=move |_| on_edit()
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
                                    on:input=move |_| on_edit()
                                    bind:value=row.value
                                />
                            </Show>
                            <button
                                type="button"
                                class="icon-button"
                                title="Retirer cet effet"
                                aria-label="Retirer cet effet"
                                on:click=move |_| {
                                    rows.update(|rows| rows.retain(|r| r.key != key));
                                    on_edit();
                                }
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
        {move || error_on(errors, format!("{}modifiers", prefix.get())).map(|message| view! { <span class="field-error">{message}</span> })}
        <div class="form-actions">
            <button
                type="button"
                class="button button-small"
                disabled={move || rows.with(|rows| rows.len() >= ITEM_EFFECTS_MAX) || stats.with(Vec::is_empty)}
                on:click=move |_| {
                    let row = keeper.keep(|| modifier_row(None));
                    rows.update(|rows| rows.push(row));
                    on_edit();
                }
            >
                "Ajouter un effet sur une statistique"
            </button>
        </div>
    }
}

/// Nom, couleur et multiplicateurs : ce que raretés et qualités ont en
/// commun. `K` est leur identifiant.
#[derive(Debug, Clone, Copy)]
struct TagRow<K: Send + Sync + 'static> {
    key: u32,
    id: Option<K>,
    name: RwSignal<String>,
    color: RwSignal<String>,
    effects: RwSignal<String>,
    price: RwSignal<String>,
}

impl<K: Copy + Send + Sync + 'static> TagRow<K> {
    fn new(id: Option<K>, name: String, color: &str, effects: Measure, price: Measure) -> Self {
        Self {
            key: next_key(),
            id,
            name: RwSignal::new(name),
            color: RwSignal::new(if color.is_empty() {
                NEUTRAL.to_owned()
            } else {
                color.to_owned()
            }),
            effects: RwSignal::new(effects.to_string()),
            price: RwSignal::new(price.to_string()),
        }
    }
}

/// Les champs communs d'une rareté ou d'une qualité, sur deux lignes.
#[component]
fn TagFields<K: Copy + Send + Sync + 'static>(
    row: TagRow<K>,
    /// « la rareté », « la qualité ».
    what: &'static str,
    /// Message de l'erreur portant sur un champ de cette ligne.
    error: impl Fn(&'static str) -> Option<String> + Copy + Send + Sync + 'static,
    #[prop(into)] first: Signal<bool>,
    #[prop(into)] last: Signal<bool>,
    on_edit: impl Fn() + Copy + Send + Sync + 'static,
    on_move: impl Fn(isize) + Copy + Send + Sync + 'static,
    on_remove: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let factor = move |value: RwSignal<String>, field: &'static str, label: &'static str| {
        view! {
            <label class="tag-factor">
                <span>{label}" \u{d7}"</span>
                <input
                    type="text"
                    inputmode="decimal"
                    class="input"
                    class:invalid=move || error(field).is_some()
                    autocomplete="off"
                    on:input=move |_| on_edit()
                    bind:value=value
                />
            </label>
        }
    };
    view! {
        <div class="tag-row-main">
            <input
                type="color"
                class="rank-color"
                class:invalid=move || error("color").is_some()
                aria-label="Couleur"
                title="Couleur"
                on:input=move |_| on_edit()
                bind:value=row.color
            />
            <input
                class="input"
                class:invalid=move || error("name").is_some()
                aria-label=format!("Nom de {what}")
                placeholder="Nom"
                autocomplete="off"
                on:input=move |_| on_edit()
                bind:value=row.name
            />
            <div class="slot-row-actions">
                <button
                    type="button"
                    class="icon-button"
                    aria-label=move || format!("Monter {}", row.name.get())
                    disabled=move || first.get()
                    on:click=move |_| on_move(-1)
                >
                    "\u{2191}"
                </button>
                <button
                    type="button"
                    class="icon-button"
                    aria-label=move || format!("Descendre {}", row.name.get())
                    disabled=move || last.get()
                    on:click=move |_| on_move(1)
                >
                    "\u{2193}"
                </button>
                <button
                    type="button"
                    class="icon-button"
                    aria-label=move || format!("Supprimer {}", row.name.get())
                    on:click=move |_| on_remove()
                >
                    "\u{2715}"
                </button>
            </div>
        </div>
        <div class="tag-row-factors">
            {factor(row.effects, "effects", "Bonus")}
            {factor(row.price, "price", "Valeur")}
        </div>
        {move || {
            ["name", "color", "effects", "price"]
                .into_iter()
                .filter_map(error)
                .map(|message| view! { <span class="field-error">{message}</span> })
                .collect_view()
        }}
    }
}

/// Monte ou descend la ligne `key`.
pub(crate) fn shift_row<T: Send + Sync + 'static>(
    rows: RwSignal<Vec<T>>,
    key: u32,
    key_of: fn(&T) -> u32,
    delta: isize,
) {
    rows.update(|rows| {
        if let Some(from) = rows.iter().position(|row| key_of(row) == key)
            && let Some(to) = from.checked_add_signed(delta)
            && to < rows.len()
        {
            rows.swap(from, to);
        }
    });
}

/// État d'un formulaire de réglages : erreurs, envoi, enregistrement.
#[derive(Clone, Copy)]
pub(crate) struct FormState {
    auth: Auth,
    pub errors: RwSignal<Vec<FieldError>>,
    failure: RwSignal<Option<ClientError>>,
    pub busy: RwSignal<bool>,
    pub dirty: RwSignal<bool>,
    saved: RwSignal<bool>,
}

impl FormState {
    pub(crate) fn new() -> Self {
        Self {
            auth: use_auth(),
            errors: RwSignal::new(Vec::new()),
            failure: RwSignal::new(None),
            busy: RwSignal::new(false),
            dirty: RwSignal::new(false),
            saved: RwSignal::new(false),
        }
    }

    pub(crate) fn mark(self) {
        self.dirty.set(true);
        self.saved.set(false);
    }

    /// Envoie `draft` à `path` ; `on_stored` reçoit ce que le serveur renvoie
    /// (le catalogue, les monnaies… à jour).
    pub(crate) fn send<T: Serialize + 'static, V: DeserializeOwned + 'static>(
        self,
        path: String,
        draft: T,
        on_stored: impl FnOnce(V) + 'static,
    ) {
        self.errors.set(Vec::new());
        self.failure.set(None);
        self.busy.set(true);
        spawn_local(async move {
            match api::put::<_, V>(&path, &draft).await {
                Ok(view) => {
                    self.dirty.set(false);
                    self.saved.set(true);
                    self.busy.set(false);
                    // En dernier : il peut fermer le formulaire.
                    on_stored(view);
                }
                Err(error) => {
                    self.auth.handle(&error);
                    self.errors.set(error.fields.clone());
                    if error.fields.is_empty() {
                        self.failure.set(Some(error));
                    }
                    self.busy.set(false);
                }
            }
        });
    }

    /// Le bouton d'enregistrement et ce qu'il en est.
    pub(crate) fn footer(self, label: &'static str) -> impl IntoView {
        view! {
            {move || self.failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary" disabled=move || self.busy.get()>
                    {label}
                </button>
                <span class="save-state" role="status">
                    {move || if self.dirty.get() {
                        "Modifications non enregistrées"
                    } else if self.saved.get() {
                        "Enregistré"
                    } else {
                        ""
                    }}
                </span>
            </div>
        }
    }
}

/// Une rareté en cours de saisie.
#[derive(Debug, Clone, Copy)]
struct RarityRow {
    tag: TagRow<RarityId>,
    frequency: RwSignal<String>,
}

impl RarityRow {
    fn new(rarity: RarityDraft) -> Self {
        Self {
            frequency: RwSignal::new(rarity.frequency.to_string()),
            tag: TagRow::new(
                rarity.id,
                rarity.name,
                &rarity.color,
                rarity.effects,
                rarity.price,
            ),
        }
    }

    /// Une fréquence : un nombre entier ; rien vaut 0.
    fn frequency(&self) -> Option<u32> {
        self.frequency.with(|text| match text.trim() {
            "" => Some(0),
            text => text.parse().ok(),
        })
    }
}

fn rarity_rows(rarities: impl IntoIterator<Item = RarityDraft>) -> Vec<RarityRow> {
    rarities.into_iter().map(RarityRow::new).collect()
}

/// « 32 % », « 0,4 % » : la part de `frequency` dans `total`.
fn share_text(frequency: u32, total: u64) -> String {
    if frequency == 0 || total == 0 {
        return "jamais tirée".to_owned();
    }
    let tenths = (u64::from(frequency) * 1000 + total / 2) / total;
    match (tenths / 10, tenths % 10) {
        (0, 0) => "moins de 0,1 % des tirages".to_owned(),
        (units, 0) => format!("{units} % des tirages"),
        (units, rest) => format!("{units},{rest} % des tirages"),
    }
}

fn current_rarities(view: &ItemCatalogView) -> Vec<RarityDraft> {
    view.rarities.iter().map(Into::into).collect()
}

/// Les raretés de la campagne, de la plus courante à la plus rare.
#[component]
pub fn RaritiesEditor(
    campaign: CampaignId,
    catalog: RwSignal<Option<ItemCatalogView>>,
) -> impl IntoView {
    let rows =
        RwSignal::new(rarity_rows(catalog.with_untracked(|c| {
            c.as_ref().map(current_rarities).unwrap_or_default()
        })));
    let form = FormState::new();

    let total = Memo::new(move |_| {
        rows.with(|rows| {
            rows.iter()
                .filter_map(RarityRow::frequency)
                .map(u64::from)
                .sum::<u64>()
        })
    });

    // Ce que perd la suppression de raretés : des objets changent de rareté
    // de base, des variantes disparaissent.
    let lost = Memo::new(move |_| {
        catalog.with(|c| {
            let Some(c) = c else {
                return (0, 0);
            };
            let gone: Vec<RarityId> = rows.with(|rows| {
                c.rarities
                    .iter()
                    .map(|rarity| rarity.id)
                    .filter(|id| !rows.iter().any(|row| row.tag.id == Some(*id)))
                    .collect()
            });
            let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
            (
                count(
                    c.items
                        .iter()
                        .filter(|item| gone.contains(&item.rarity))
                        .count(),
                ),
                count(
                    c.items
                        .iter()
                        .flat_map(|item| &item.variants)
                        .filter(|variant| gone.contains(&variant.rarity))
                        .count(),
                ),
            )
        })
    });

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if form.busy.get_untracked() {
            return;
        }
        let mut local = Vec::new();
        let rarities = rows.with_untracked(|rows| {
            rows.iter()
                .enumerate()
                .map(|(n, row)| RarityDraft {
                    id: row.tag.id,
                    name: row.tag.name.get_untracked(),
                    color: row.tag.color.get_untracked(),
                    effects: read_factor(
                        &row.tag.effects.get_untracked(),
                        &format!("rarities.{n}.effects"),
                        &mut local,
                    ),
                    price: read_factor(
                        &row.tag.price.get_untracked(),
                        &format!("rarities.{n}.price"),
                        &mut local,
                    ),
                    frequency: untrack(|| row.frequency()).unwrap_or_else(|| {
                        local.push(FieldError {
                            field: format!("rarities.{n}.frequency"),
                            message: "Un nombre entier, 0 pour ne jamais la tirer.".into(),
                        });
                        0
                    }),
                })
                .collect()
        });
        if !local.is_empty() {
            form.errors.set(local);
            return;
        }
        match (RaritiesDraft { rarities }).normalized() {
            Ok(draft) => form.send(
                routes::campaign_rarities(campaign),
                draft,
                move |view: ItemCatalogView| {
                    rows.set(rarity_rows(current_rarities(&view)));
                    catalog.set(Some(view));
                },
            ),
            Err(invalid) => form.errors.set(invalid.fields),
        }
    };

    view! {
        <form class="panel form tags-editor" on:submit=submit novalidate>
            <h2>"Raretés"</h2>
            <p class="muted">
                "De la plus courante à la plus rare. Un objet qui existe à plusieurs raretés voit "
                "ses bonus et sa valeur multipliés d'autant ; ses malus ne changent pas. La "
                "fréquence dit combien de fois chacune sort quand un marchand se réassortit."
            </p>
            <ol class="tag-rows">
                <For
                    each=move || rows.get()
                    key=|row| row.tag.key
                    children=move |row: RarityRow| {
                        let key = row.tag.key;
                        let index = Memo::new(move |_| {
                            rows.with(|rows| rows.iter().position(|r| r.tag.key == key).unwrap_or(0))
                        });
                        let share = move || {
                            row.frequency().map(|frequency| share_text(frequency, total.get()))
                        };
                        view! {
                            <li class="tag-row">
                                <TagFields
                                    row=row.tag
                                    what="la rareté"
                                    error=move |field| error_on(form.errors, format!("rarities.{}.{field}", index.get()))
                                    first=Signal::derive(move || index.get() == 0)
                                    last=Signal::derive(move || rows.with(|rows| index.get() + 1 >= rows.len()))
                                    on_edit=move || form.mark()
                                    on_move=move |delta| {
                                        shift_row(rows, key, |row| row.tag.key, delta);
                                        form.mark();
                                    }
                                    on_remove=move || {
                                        rows.update(|rows| rows.retain(|r| r.tag.key != key));
                                        form.mark();
                                    }
                                />
                                <label class="tag-factor">
                                    <span>"Fréquence"</span>
                                    <input
                                        type="text"
                                        inputmode="numeric"
                                        class="input tag-frequency"
                                        class:invalid=move || error_on(form.errors, format!("rarities.{}.frequency", index.get())).is_some()
                                        autocomplete="off"
                                        on:input=move |_| form.mark()
                                        bind:value=row.frequency
                                    />
                                    <span>{share}</span>
                                </label>
                                {move || error_on(form.errors, format!("rarities.{}.frequency", index.get())).map(|message| view! {
                                    <span class="field-error">{message}</span>
                                })}
                            </li>
                        }
                    }
                />
            </ol>
            {move || error_on(form.errors, "rarities".into()).map(|message| view! { <p class="field-error">{message}</p> })}
            <div class="form-actions">
                <button
                    type="button"
                    class="button button-small"
                    disabled={move || rows.with(|rows| rows.len() >= RARITIES_MAX)}
                    on:click=move |_| {
                        let one = QualityDraft::new();
                        let row = RarityRow::new(RarityDraft {
                            id: None,
                            name: String::new(),
                            color: String::new(),
                            effects: one.effects,
                            price: one.price,
                            frequency: 1,
                        });
                        rows.update(|rows| rows.push(row));
                        form.mark();
                    }
                >
                    "Ajouter une rareté"
                </button>
                <button
                    type="button"
                    class="button button-small"
                    on:click=move |_| {
                        // Celles qui portent déjà ce nom gardent leurs objets.
                        let known = catalog.with_untracked(|c| c.as_ref().map(current_rarities).unwrap_or_default());
                        rows.set(rarity_rows(default_rarities().into_iter().map(|rarity| RarityDraft {
                            id: known
                                .iter()
                                .find(|k| k.name.to_lowercase() == rarity.name.to_lowercase())
                                .and_then(|k| k.id),
                            ..rarity
                        })));
                        form.mark();
                    }
                >
                    "Raretés par défaut"
                </button>
            </div>
            <Show when={move || form.dirty.get() && lost.get() != (0, 0)}>
                <p class="notice notice-info" role="status">
                    {move || {
                        let (bases, variants) = lost.get();
                        let mut parts = Vec::new();
                        if bases > 0 {
                            parts.push(format!(
                                "{} de la rareté la plus courante",
                                plural(bases, "objet deviendra", "objets deviendront"),
                            ));
                        }
                        if variants > 0 {
                            parts.push(format!(
                                "{}, et {} exemplaires reviendront à l'objet de base",
                                plural(variants, "variante disparaîtra", "variantes disparaîtront"),
                                if variants > 1 { "leurs" } else { "ses" },
                            ));
                        }
                        format!("{}.", parts.join(" ; "))
                    }}
                </p>
            </Show>
            {form.footer("Enregistrer les raretés")}
        </form>
    }
}

/// Une qualité en cours de saisie.
#[derive(Debug, Clone, Copy)]
struct QualityRow {
    tag: TagRow<QualityId>,
    description: RwSignal<String>,
    modifiers: RwSignal<Vec<ModifierRow>>,
}

fn quality_row(quality: QualityDraft) -> QualityRow {
    QualityRow {
        modifiers: RwSignal::new(modifier_rows(&quality.modifiers)),
        description: RwSignal::new(quality.description),
        tag: TagRow::new(
            quality.id,
            quality.name,
            &quality.color,
            quality.effects,
            quality.price,
        ),
    }
}

fn current_qualities(view: &ItemCatalogView) -> Vec<QualityRow> {
    view.qualities
        .iter()
        .map(|quality| quality_row(quality.into()))
        .collect()
}

/// Deux qualités proposées à qui n'en a pas encore.
fn example_qualities() -> [QualityDraft; 2] {
    let factor = |hundredths| Measure::from_hundredths(hundredths).unwrap_or(Measure::ZERO);
    [
        QualityDraft {
            name: "Maudit".into(),
            color: "#b0506a".into(),
            description: "Une malédiction y est attachée.".into(),
            price: factor(50),
            ..QualityDraft::new()
        },
        QualityDraft {
            name: "Béni".into(),
            color: "#f0d890".into(),
            description: "Une bénédiction l'habite.".into(),
            effects: factor(150),
            price: factor(200),
            ..QualityDraft::new()
        },
    ]
}

/// Les qualités qu'un exemplaire peut avoir : maudit, béni, antique…
#[component]
pub fn QualitiesEditor(
    campaign: CampaignId,
    catalog: RwSignal<Option<ItemCatalogView>>,
) -> impl IntoView {
    let keeper = RowKeeper::provide();
    let rows = RwSignal::new(
        catalog.with_untracked(|c| c.as_ref().map(current_qualities).unwrap_or_default()),
    );
    let form = FormState::new();

    // Personnages dont un exemplaire redeviendra ordinaire.
    let losing = Memo::new(move |_| {
        catalog.with(|c| {
            let Some(c) = c else {
                return 0;
            };
            rows.with(|rows| {
                c.quality_usage
                    .iter()
                    .filter(|(id, _)| !rows.iter().any(|row| row.tag.id == Some(**id)))
                    .map(|(_, count)| count)
                    .sum::<u32>()
            })
        })
    });

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if form.busy.get_untracked() {
            return;
        }
        let mut local = Vec::new();
        let qualities = untrack(|| {
            rows.get()
                .iter()
                .enumerate()
                .map(|(n, row)| QualityDraft {
                    id: row.tag.id,
                    name: row.tag.name.get(),
                    color: row.tag.color.get(),
                    description: row.description.get(),
                    effects: read_factor(
                        &row.tag.effects.get(),
                        &format!("qualities.{n}.effects"),
                        &mut local,
                    ),
                    price: read_factor(
                        &row.tag.price.get(),
                        &format!("qualities.{n}.price"),
                        &mut local,
                    ),
                    modifiers: read_modifiers(
                        &row.modifiers.get(),
                        &format!("qualities.{n}."),
                        &mut local,
                    ),
                })
                .collect()
        });
        if !local.is_empty() {
            form.errors.set(local);
            return;
        }
        match (QualitiesDraft { qualities }).normalized() {
            Ok(draft) => form.send(
                routes::campaign_item_qualities(campaign),
                draft,
                move |view: ItemCatalogView| {
                    rows.set(keeper.keep(|| current_qualities(&view)));
                    catalog.set(Some(view));
                },
            ),
            Err(invalid) => form.errors.set(invalid.fields),
        }
    };

    let add = move |quality: QualityDraft| {
        let row = keeper.keep(|| quality_row(quality));
        rows.update(|rows| rows.push(row));
        form.mark();
    };
    let full = move || rows.with(|rows| rows.len() >= QUALITIES_MAX);

    view! {
        <form class="panel form tags-editor" on:submit=submit novalidate>
            <h2>"Qualités"</h2>
            <p class="muted">
                "Ce qui distingue un exemplaire d'un autre\u{a0}: maudit, béni, antique… Le joueur la "
                "voit sur son objet\u{a0}: donnez-la quand son personnage la découvre."
            </p>
            <ol class="tag-rows">
                <For
                    each=move || rows.get()
                    key=|row| row.tag.key
                    children=move |row: QualityRow| {
                        let key = row.tag.key;
                        let index = Memo::new(move |_| {
                            rows.with(|rows| rows.iter().position(|r| r.tag.key == key).unwrap_or(0))
                        });
                        let error = move |field: &'static str| {
                            error_on(form.errors, format!("qualities.{}.{field}", index.get()))
                        };
                        view! {
                            <li class="tag-row">
                                <TagFields
                                    row=row.tag
                                    what="la qualité"
                                    error=error
                                    first=Signal::derive(move || index.get() == 0)
                                    last=Signal::derive(move || rows.with(|rows| index.get() + 1 >= rows.len()))
                                    on_edit=move || form.mark()
                                    on_move=move |delta| {
                                        shift_row(rows, key, |row| row.tag.key, delta);
                                        form.mark();
                                    }
                                    on_remove=move || {
                                        rows.update(|rows| rows.retain(|r| r.tag.key != key));
                                        form.mark();
                                    }
                                />
                                <textarea
                                    class="input tag-description"
                                    class:invalid=move || error("description").is_some()
                                    aria-label="Description"
                                    placeholder="Ce qu'en sait le joueur."
                                    rows=2
                                    prop:value=move || row.description.get()
                                    on:input=move |ev| {
                                        row.description.set(event_target_value(&ev));
                                        form.mark();
                                    }
                                ></textarea>
                                {move || error("description").map(|message| view! { <span class="field-error">{message}</span> })}
                                <ModifierFields
                                    rows=row.modifiers
                                    catalog=catalog
                                    errors=form.errors
                                    prefix=Signal::derive(move || format!("qualities.{}.", index.get()))
                                    on_edit=move || form.mark()
                                />
                            </li>
                        }
                    }
                />
            </ol>
            <Show when=move || rows.with(Vec::is_empty)>
                <p class="muted">"Aucune qualité pour l'instant."</p>
            </Show>
            {move || error_on(form.errors, "qualities".into()).map(|message| view! { <p class="field-error">{message}</p> })}
            <div class="form-actions">
                <button type="button" class="button button-small" disabled=full on:click=move |_| add(QualityDraft::new())>
                    "Ajouter une qualité"
                </button>
                {example_qualities().into_iter().map(|example| {
                    let name = example.name.clone();
                    let label = format!("+ {name}");
                    let wanted = move || {
                        rows.with(|rows| !rows.iter().any(|row| row.tag.name.with(|n| n.trim().to_lowercase() == name.to_lowercase())))
                    };
                    let example = StoredValue::new(example);
                    view! {
                        <Show when=wanted.clone()>
                            <button type="button" class="button button-small" disabled=full on:click=move |_| add(example.get_value())>
                                {label.clone()}
                            </button>
                        </Show>
                    }
                }).collect_view()}
            </div>
            <Show when={move || form.dirty.get() && losing.get() > 0}>
                <p class="notice notice-info" role="status">
                    {move || format!(
                        "Les exemplaires de {} redeviendront ordinaires.",
                        plural(losing.get(), "personnage", "personnages"),
                    )}
                </p>
            </Show>
            {form.footer("Enregistrer les qualités")}
        </form>
    }
}
