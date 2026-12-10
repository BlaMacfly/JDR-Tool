//! Univers dans l'interface du MJ (onglet « Lieux ») : l'arbre des lieux, la
//! fiche de chaque lieu et les types de lieux.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};

use jdr_core::world::{LOCATION_NEIGHBORS_MAX, LOCATION_TYPES_MAX, LOCATIONS_MAX};
use jdr_core::{
    CampaignId, DangerLevel, FieldError, Location, LocationDetails, LocationDraft, LocationField,
    LocationId, LocationMove, LocationType, LocationTypeDraft, LocationTypeId, LocationTypesDraft,
    Neighbor,
};
use jdr_shared::{Empty, WorldView, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::{self, ClientError};
use crate::auth::use_auth;
use crate::components::{ErrorNotice, ImagePicker, Loading};
use crate::pages::events::LocationLinks;
use crate::pages::stats::{error_on, plural};

static NEXT_KEY: AtomicU32 = AtomicU32::new(1);

fn next_key() -> u32 {
    NEXT_KEY.fetch_add(1, Ordering::Relaxed)
}

/// Profondeur de chaque lieu dans l'arbre (0 pour un lieu racine).
pub(crate) fn depths(locations: &[Location]) -> HashMap<LocationId, usize> {
    let parents: HashMap<LocationId, Option<LocationId>> =
        locations.iter().map(|l| (l.id, l.parent)).collect();
    locations
        .iter()
        .map(|l| {
            let mut depth = 0;
            let mut current = l.parent;
            while let Some(parent) = current
                && depth < locations.len()
            {
                depth += 1;
                current = parents.get(&parent).copied().flatten();
            }
            (l.id, depth)
        })
        .collect()
}

/// Le lieu et tous ses sous-lieux.
pub(crate) fn descendants(locations: &[Location], id: LocationId) -> HashSet<LocationId> {
    let mut found = HashSet::from([id]);
    // L'ordre de l'arbre place chaque parent avant ses enfants.
    for location in locations {
        if let Some(parent) = location.parent
            && found.contains(&parent)
        {
            found.insert(location.id);
        }
    }
    found
}

/// Chemin d'un lieu : « Ithar › Royaume du Nord › Port-Sombre ».
pub(crate) fn path_of(locations: &[Location], id: LocationId) -> String {
    let by_id: HashMap<LocationId, &Location> = locations.iter().map(|l| (l.id, l)).collect();
    let mut names = Vec::new();
    let mut current = Some(id);
    while let Some(here) = current
        && names.len() <= locations.len()
    {
        let Some(location) = by_id.get(&here) else {
            break;
        };
        names.push(location.name.clone());
        current = location.parent;
    }
    names.reverse();
    names.join(" › ")
}

pub(crate) fn type_label(types: &[LocationType], kind: Option<LocationTypeId>) -> Option<String> {
    let kind = types.iter().find(|t| Some(t.id) == kind)?;
    Some(if kind.icon.is_empty() {
        kind.name.clone()
    } else {
        format!("{} {}", kind.icon, kind.name)
    })
}

/// Onglet « Lieux » de la campagne, côté MJ.
#[component]
pub fn LocationsPanel(
    campaign: CampaignId,
    /// Faux tant que l'onglet n'est pas affiché.
    #[prop(into)]
    active: Signal<bool>,
) -> impl IntoView {
    let auth = use_auth();
    let world = RwSignal::new(None::<WorldView>);
    let failure = RwSignal::new(None::<ClientError>);
    let selected = RwSignal::new(None::<LocationId>);
    // `Some(parent)` : ajout d'un lieu sous `parent` (ou à la racine).
    let creating = RwSignal::new(None::<Option<LocationId>>);
    let collapsed = RwSignal::new(HashSet::<LocationId>::new());
    let search = RwSignal::new(String::new());
    let editing_types = RwSignal::new(false);
    // Change à chaque enregistrement : la fiche ouverte se recharge.
    let revision = RwSignal::new(0u32);
    // La fiche ouverte vient d'être enregistrée (survit à son rechargement).
    let saved = RwSignal::new(false);
    Effect::new(move |_| {
        selected.track();
        saved.set(false);
    });

    Effect::new(move |_| {
        if !active.get() {
            return;
        }
        spawn_local(async move {
            match api::get::<WorldView>(&routes::campaign_world(campaign)).await {
                Ok(view) => {
                    failure.set(None);
                    world.set(Some(view));
                }
                Err(error) => {
                    auth.handle(&error);
                    failure.set(Some(error));
                }
            }
        });
    });

    let on_saved = move |view: WorldView| {
        if let Some(id) = selected.get_untracked()
            && !view.locations.iter().any(|l| l.id == id)
        {
            selected.set(None);
        }
        world.set(Some(view));
        revision.update(|r| *r += 1);
    };

    let count = Memo::new(move |_| world.with(|w| w.as_ref().map_or(0, |w| w.locations.len())));

    // Lignes de l'arbre : (lieu, profondeur, a des enfants, chemin si recherche).
    let rows = Memo::new(move |_| {
        let needle = search.with(|s| s.trim().to_lowercase());
        let hidden = collapsed.get();
        world.with(|w| {
            let Some(w) = w else {
                return Vec::new();
            };
            let depth = depths(&w.locations);
            let parents: HashSet<LocationId> =
                w.locations.iter().filter_map(|l| l.parent).collect();
            if !needle.is_empty() {
                return w
                    .locations
                    .iter()
                    .filter(|l| l.name.to_lowercase().contains(&needle))
                    .map(|l| (l.id, 0, false, Some(path_of(&w.locations, l.id))))
                    .collect::<Vec<_>>();
            }
            let mut folded: HashSet<LocationId> = HashSet::new();
            let mut list = Vec::new();
            for location in &w.locations {
                if let Some(parent) = location.parent
                    && (hidden.contains(&parent) || folded.contains(&parent))
                {
                    folded.insert(location.id);
                    continue;
                }
                list.push((
                    location.id,
                    depth.get(&location.id).copied().unwrap_or(0),
                    parents.contains(&location.id),
                    None,
                ));
            }
            list
        })
    });

    let move_among_siblings = move |id: LocationId, step: isize| {
        let Some((parent, index, len)) = world.with_untracked(|w| {
            let w = w.as_ref()?;
            let parent = w.locations.iter().find(|l| l.id == id)?.parent;
            let siblings: Vec<LocationId> = w
                .locations
                .iter()
                .filter(|l| l.parent == parent)
                .map(|l| l.id)
                .collect();
            let index = siblings.iter().position(|s| *s == id)?;
            Some((parent, index, siblings.len()))
        }) else {
            return;
        };
        let target = index as isize + step;
        if target < 0 || target as usize >= len {
            return;
        }
        spawn_local(async move {
            match api::put::<_, WorldView>(
                &routes::campaign_location_place(campaign, id),
                &LocationMove {
                    parent,
                    index: target as usize,
                },
            )
            .await
            {
                Ok(view) => on_saved(view),
                Err(error) => {
                    auth.handle(&error);
                    failure.set(Some(error));
                }
            }
        });
    };

    let tree_row = move |(id, depth, has_children, path): (
        LocationId,
        usize,
        bool,
        Option<String>,
    )| {
        let location = move || {
            world.with(|w| {
                w.as_ref()
                    .and_then(|w| w.locations.iter().find(|l| l.id == id).cloned())
            })
        };
        let kind = move || {
            world.with(|w| {
                w.as_ref()
                    .and_then(|w| type_label(&w.types, location().and_then(|l| l.kind)))
            })
        };
        let folded = move || collapsed.with(|c| c.contains(&id));
        view! {
            <li
                class="tree-row"
                class:selected=move || selected.get() == Some(id)
                style=format!("--depth: {depth}")
            >
                {if has_children {
                    view! {
                        <button
                            type="button"
                            class="tree-toggle"
                            aria-expanded=move || (!folded()).to_string()
                            aria-label=move || if folded() { "Déplier" } else { "Replier" }
                            on:click=move |_| collapsed.update(|c| {
                                if !c.remove(&id) {
                                    c.insert(id);
                                }
                            })
                        >
                            {move || if folded() { "▸" } else { "▾" }}
                        </button>
                    }
                    .into_any()
                } else {
                    view! { <span class="tree-toggle-space" aria-hidden="true"></span> }.into_any()
                }}
                <button
                    type="button"
                    class="tree-name"
                    on:click=move |_| {
                        creating.set(None);
                        selected.set(Some(id));
                    }
                >
                    <span class="tree-label">
                        {move || location().map(|l| l.name).unwrap_or_default()}
                    </span>
                    {move || kind().map(|k| view! { <span class="tree-kind">{k}</span> })}
                    {path.clone().map(|p| view! { <span class="tree-path">{p}</span> })}
                </button>
                {move || location().is_some_and(|l| l.revealed).then(|| view! {
                    <span class="tree-badge" title="Connu des joueurs">"connu"</span>
                })}
                <span class="tree-actions">
                    <button
                        type="button"
                        class="icon-button"
                        title="Monter"
                        aria-label="Monter ce lieu"
                        on:click=move |_| move_among_siblings(id, -1)
                    >
                        "↑"
                    </button>
                    <button
                        type="button"
                        class="icon-button"
                        title="Descendre"
                        aria-label="Descendre ce lieu"
                        on:click=move |_| move_among_siblings(id, 1)
                    >
                        "↓"
                    </button>
                    <button
                        type="button"
                        class="icon-button"
                        title="Ajouter un sous-lieu"
                        aria-label="Ajouter un sous-lieu"
                        disabled={move || count.get() >= LOCATIONS_MAX}
                        on:click=move |_| {
                            selected.set(None);
                            creating.set(Some(Some(id)));
                        }
                    >
                        "+"
                    </button>
                </span>
            </li>
        }
    };

    view! {
        {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
        <Show when=move || world.with(Option::is_none) && failure.with(Option::is_none)>
            <Loading />
        </Show>
        <Show when=move || world.with(Option::is_some)>
            <div class="world-layout">
                <section class="panel location-tree-panel">
                    <div class="panel-heading">
                        <h2>"Lieux"</h2>
                        <button
                            type="button"
                            class="button button-small"
                            disabled={move || count.get() >= LOCATIONS_MAX}
                            on:click=move |_| {
                                selected.set(None);
                                creating.set(Some(None));
                            }
                        >
                            "Nouveau lieu"
                        </button>
                    </div>
                    <Show when=move || { count.get() > 12 }>
                        <label class="field">
                            <span class="visually-hidden">"Chercher un lieu"</span>
                            <input
                                type="search"
                                class="input"
                                placeholder="Chercher un lieu…"
                                bind:value=search
                            />
                        </label>
                    </Show>
                    <Show
                        when=move || !rows.with(Vec::is_empty)
                        fallback=move || view! {
                            <p class="muted">
                                {move || if count.get() == 0 {
                                    "Aucun lieu pour l'instant. Commencez par le plus vaste : un monde, un continent, une région…"
                                } else {
                                    "Aucun lieu ne correspond."
                                }}
                            </p>
                        }
                    >
                        <ul class="location-tree" role="list">
                            <For
                                each=move || rows.get()
                                key=|row| (row.0, row.1, row.2, row.3.clone())
                                children=tree_row
                            />
                        </ul>
                    </Show>
                    <div class="form-actions">
                        <button
                            type="button"
                            class="button button-small"
                            on:click=move |_| editing_types.update(|open| *open = !*open)
                        >
                            {move || if editing_types.get() { "Fermer les types" } else { "Types de lieux…" }}
                        </button>
                    </div>
                    <Show when=move || editing_types.get()>
                        <TypesEditor
                            campaign=campaign
                            world=world
                            on_saved=on_saved
                            on_close=move || editing_types.set(false)
                        />
                    </Show>
                </section>
                <div class="location-detail">
                    {move || creating.get().map(|parent| {
                        let on_created = move |fresh: WorldView, id: Option<LocationId>| {
                            on_saved(fresh);
                            creating.set(None);
                            if let Some(parent) = parent {
                                collapsed.update(|c| {
                                    c.remove(&parent);
                                });
                            }
                            selected.set(id);
                        };
                        view! {
                            <NewLocationForm
                                campaign=campaign
                                parent=parent
                                world=world
                                on_created=on_created
                                on_close=move || creating.set(None)
                            />
                        }
                    })}
                    {move || {
                        revision.track();
                        let id = selected.get()?;
                        let location = world.with_untracked(|w| {
                            w.as_ref().and_then(|w| w.locations.iter().find(|l| l.id == id).cloned())
                        })?;
                        Some(view! {
                            <LocationEditor
                                campaign=campaign
                                location=location
                                world=world
                                saved=saved
                                on_saved=on_saved
                                on_close=move || selected.set(None)
                            />
                        })
                    }}
                    <Show when=move || selected.with(Option::is_none) && creating.with(Option::is_none)>
                        <section class="panel">
                            <h2>"Fiche du lieu"</h2>
                            <p class="muted">
                                "Choisissez un lieu dans l'arbre pour ouvrir sa fiche : description, histoire, "
                                "géographie, population, voisins… Un lieu reste caché aux joueurs tant que vous "
                                "ne le révélez pas, et vous choisissez les rubriques qu'ils en lisent."
                            </p>
                        </section>
                    </Show>
                </div>
            </div>
        </Show>
    }
}

/// Choix d'un type de lieu.
#[component]
fn TypeSelect(
    world: RwSignal<Option<WorldView>>,
    kind: RwSignal<Option<LocationTypeId>>,
    #[prop(into)] invalid: Signal<bool>,
) -> impl IntoView {
    view! {
        <select
            class="input"
            name="kind"
            class:invalid=move || invalid.get()
            on:change=move |ev| kind.set(event_target_value(&ev).parse().ok())
        >
            <option value="" selected=move || kind.get().is_none()>"— Sans type —"</option>
            {move || world.with(|w| {
                w.as_ref().map(|w| w.types.clone()).unwrap_or_default()
            }).into_iter().map(|t| {
                let label = if t.icon.is_empty() { t.name.clone() } else { format!("{} {}", t.icon, t.name) };
                view! {
                    <option value=t.id.to_string() selected=move || kind.get() == Some(t.id)>{label}</option>
                }
            }).collect_view()}
        </select>
    }
}

/// Ajout d'un lieu : son nom et son type, le reste dans sa fiche ensuite.
#[component]
fn NewLocationForm(
    campaign: CampaignId,
    parent: Option<LocationId>,
    world: RwSignal<Option<WorldView>>,
    on_created: impl Fn(WorldView, Option<LocationId>) + Copy + Send + Sync + 'static,
    on_close: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let name = RwSignal::new(String::new());
    let kind = RwSignal::new(None::<LocationTypeId>);
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    let parent_name = world.with_untracked(|w| {
        w.as_ref()
            .and_then(|w| parent.map(|p| path_of(&w.locations, p)))
    });
    let field_error = move |field: &'static str| error_on(errors, field.into());

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        let draft = LocationDraft {
            parent,
            kind: kind.get_untracked(),
            ..LocationDraft::new(&name.get_untracked())
        };
        let draft = match draft.normalized(None) {
            Ok(draft) => draft,
            Err(invalid) => {
                errors.set(invalid.fields);
                return;
            }
        };
        errors.set(Vec::new());
        failure.set(None);
        busy.set(true);
        let before: HashSet<LocationId> = world.with_untracked(|w| {
            w.as_ref()
                .map(|w| w.locations.iter().map(|l| l.id).collect())
                .unwrap_or_default()
        });
        spawn_local(async move {
            let result =
                api::post::<_, WorldView>(&routes::campaign_locations(campaign), &draft).await;
            busy.set(false);
            match result {
                Ok(view) => {
                    let id = view
                        .locations
                        .iter()
                        .map(|l| l.id)
                        .find(|id| !before.contains(id));
                    on_created(view, id);
                }
                Err(error) => {
                    auth.handle(&error);
                    errors.set(error.fields.clone());
                    if error.fields.is_empty() {
                        failure.set(Some(error));
                    }
                }
            }
        });
    };

    view! {
        <section class="panel">
            <h2>"Nouveau lieu"</h2>
            <p class="muted">
                {match parent_name {
                    Some(path) => format!("Dans : {path}"),
                    None => "À la racine de l'univers.".to_owned(),
                }}
            </p>
            <form class="form" on:submit=submit novalidate>
                <div class="item-editor-pair">
                    <label class="field">
                        <span class="field-label">"Nom"</span>
                        <input
                            class="input"
                            class:invalid=move || field_error("name").is_some()
                            name="name"
                            autocomplete="off"
                            bind:value=name
                        />
                        {move || field_error("name").map(|m| view! { <span class="field-error">{m}</span> })}
                    </label>
                    <label class="field">
                        <span class="field-label">"Type"</span>
                        <TypeSelect world=world kind=kind invalid=Signal::derive(move || field_error("kind").is_some()) />
                        {move || field_error("kind").map(|m| view! { <span class="field-error">{m}</span> })}
                    </label>
                </div>
                {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
                <div class="form-actions">
                    <button type="submit" class="button button-primary" disabled=move || busy.get()>
                        "Créer le lieu"
                    </button>
                    <button type="button" class="button button-small" on:click=move |_| on_close()>
                        "Annuler"
                    </button>
                </div>
            </form>
        </section>
    }
}

/// Une ligne de voisinage en cours de saisie.
#[derive(Clone, Copy)]
struct NeighborRow {
    key: u32,
    location: LocationId,
    note: RwSignal<String>,
}

/// Rubriques textuelles de la fiche : (code, libellé, lignes, aide).
pub(crate) const TEXT_FIELDS: [(LocationField, u32, &str); 9] = [
    (
        LocationField::Description,
        5,
        "Ce que l'on voit, ce que l'on ressent en arrivant.",
    ),
    (LocationField::History, 4, "Fondation, guerres, légendes."),
    (LocationField::Geography, 2, "Relief, climat, accès."),
    (LocationField::Population, 2, "Qui vit là, combien."),
    (LocationField::Government, 2, "Qui dirige, comment."),
    (LocationField::Faction, 2, "Guilde, ordre, famille…"),
    (
        LocationField::Resources,
        2,
        "Ce que l'on y trouve ou produit.",
    ),
    (
        LocationField::Npcs,
        2,
        "Personnages non joueurs que l'on y croise.",
    ),
    (LocationField::Events, 2, "Ce qui s'y passe ou s'y prépare."),
];

pub(crate) fn text_of(details: &LocationDetails, field: LocationField) -> String {
    match field {
        LocationField::Description => details.description.clone(),
        LocationField::History => details.history.clone(),
        LocationField::Geography => details.geography.clone(),
        LocationField::Population => details.population.clone(),
        LocationField::Government => details.government.clone(),
        LocationField::Faction => details.faction.clone(),
        LocationField::Resources => details.resources.clone(),
        LocationField::Npcs => details.npcs.clone(),
        LocationField::Events => details.events.clone(),
        _ => String::new(),
    }
}

fn set_text(details: &mut LocationDetails, field: LocationField, text: String) {
    match field {
        LocationField::Description => details.description = text,
        LocationField::History => details.history = text,
        LocationField::Geography => details.geography = text,
        LocationField::Population => details.population = text,
        LocationField::Government => details.government = text,
        LocationField::Faction => details.faction = text,
        LocationField::Resources => details.resources = text,
        LocationField::Npcs => details.npcs = text,
        LocationField::Events => details.events = text,
        _ => {}
    }
}

/// Fiche d'un lieu, modifiable.
#[component]
fn LocationEditor(
    campaign: CampaignId,
    location: Location,
    world: RwSignal<Option<WorldView>>,
    /// La fiche vient d'être enregistrée.
    saved: RwSignal<bool>,
    on_saved: impl Fn(WorldView) + Copy + Send + Sync + 'static,
    on_close: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let id = location.id;
    let name = RwSignal::new(location.name.clone());
    let kind = RwSignal::new(location.kind);
    let texts: Vec<(LocationField, RwSignal<String>)> = TEXT_FIELDS
        .iter()
        .map(|(field, _, _)| (*field, RwSignal::new(text_of(&location.details, *field))))
        .collect();
    let danger = RwSignal::new(location.details.danger);
    let revealed = RwSignal::new(location.revealed);
    let player_fields = RwSignal::new(location.player_fields);
    let neighbors = RwSignal::new(
        location
            .neighbors
            .iter()
            .map(|n| NeighborRow {
                key: next_key(),
                location: n.location,
                note: RwSignal::new(n.note.clone()),
            })
            .collect::<Vec<_>>(),
    );
    let image = location.image;
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    let uploading = RwSignal::new(false);
    let confirm_delete = RwSignal::new(false);
    let field_error = move |field: String| error_on(errors, field);

    let fail = move |error: ClientError| {
        auth.handle(&error);
        errors.set(error.fields.clone());
        if error.fields.is_empty() {
            failure.set(Some(error));
        }
    };

    // Ce que la suppression emporte.
    let doomed = Memo::new(move |_| {
        world.with(|w| {
            w.as_ref().map_or((0, 0), |w| {
                let below = descendants(&w.locations, id);
                let maps = w
                    .maps
                    .iter()
                    .filter(|m| m.location.is_some_and(|l| below.contains(&l)))
                    .count();
                (below.len() - 1, maps)
            })
        })
    });
    let parent_options = Memo::new(move |_| {
        world.with(|w| {
            let Some(w) = w else {
                return Vec::new();
            };
            let below = descendants(&w.locations, id);
            let depth = depths(&w.locations);
            w.locations
                .iter()
                .filter(|l| !below.contains(&l.id))
                .map(|l| {
                    let indent = "  ".repeat(depth.get(&l.id).copied().unwrap_or(0));
                    (l.id, format!("{indent}{}", l.name))
                })
                .collect::<Vec<_>>()
        })
    });
    let current_parent = location.parent;
    let neighbor_options = Memo::new(move |_| {
        let chosen: HashSet<LocationId> =
            neighbors.with(|rows| rows.iter().map(|r| r.location).collect());
        world.with(|w| {
            w.as_ref()
                .map(|w| {
                    w.locations
                        .iter()
                        .filter(|l| l.id != id && !chosen.contains(&l.id))
                        .map(|l| (l.id, path_of(&w.locations, l.id)))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    });
    let location_name = move |other: LocationId| {
        world.with(|w| {
            w.as_ref()
                .map(|w| path_of(&w.locations, other))
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| "Lieu supprimé".to_owned())
        })
    };
    let maps_here = Memo::new(move |_| {
        world.with(|w| {
            w.as_ref()
                .map(|w| {
                    w.maps
                        .iter()
                        .filter(|m| m.location == Some(id))
                        .map(|m| (m.id, m.name.clone()))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    });

    let texts_for_submit = texts.clone();
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        let mut details = LocationDetails {
            danger: danger.get_untracked(),
            ..LocationDetails::default()
        };
        for (field, text) in &texts_for_submit {
            set_text(&mut details, *field, text.get_untracked());
        }
        let draft = LocationDraft {
            parent: current_parent,
            kind: kind.get_untracked(),
            name: name.get_untracked(),
            details,
            revealed: revealed.get_untracked(),
            player_fields: player_fields.get_untracked(),
            neighbors: neighbors.with_untracked(|rows| {
                rows.iter()
                    .map(|r| Neighbor {
                        location: r.location,
                        note: r.note.get_untracked(),
                    })
                    .collect()
            }),
        };
        let draft = match draft.normalized(Some(id)) {
            Ok(draft) => draft,
            Err(invalid) => {
                errors.set(invalid.fields);
                return;
            }
        };
        errors.set(Vec::new());
        failure.set(None);
        saved.set(false);
        busy.set(true);
        spawn_local(async move {
            let result =
                api::put::<_, WorldView>(&routes::campaign_location(campaign, id), &draft).await;
            busy.set(false);
            match result {
                Ok(view) => {
                    saved.set(true);
                    on_saved(view);
                }
                Err(error) => fail(error),
            }
        });
    };

    let move_to = move |parent: Option<LocationId>| {
        failure.set(None);
        spawn_local(async move {
            match api::put::<_, WorldView>(
                &routes::campaign_location_place(campaign, id),
                &LocationMove {
                    parent,
                    index: usize::MAX,
                },
            )
            .await
            {
                Ok(view) => on_saved(view),
                Err(error) => fail(error),
            }
        });
    };

    let upload = move |file: web_sys::File| {
        failure.set(None);
        uploading.set(true);
        spawn_local(async move {
            match api::upload_image::<WorldView>(
                &routes::campaign_location_image(campaign, id),
                &file,
            )
            .await
            {
                Ok(view) => on_saved(view),
                Err(error) => fail(error),
            }
            uploading.set(false);
        });
    };
    let remove_image = move |_| {
        failure.set(None);
        uploading.set(true);
        spawn_local(async move {
            match api::delete_returning::<_, WorldView>(
                &routes::campaign_location_image(campaign, id),
                &Empty {},
            )
            .await
            {
                Ok(view) => on_saved(view),
                Err(error) => fail(error),
            }
            uploading.set(false);
        });
    };
    let delete = move |_| {
        busy.set(true);
        spawn_local(async move {
            let result = api::delete_returning::<_, WorldView>(
                &routes::campaign_location(campaign, id),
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

    let field_toggle = move |field: LocationField| {
        view! {
            <label class="choice">
                <input
                    type="checkbox"
                    prop:checked=move || player_fields.with(|f| f.contains(field))
                    on:change=move |ev| {
                        let on = event_target_checked(&ev);
                        player_fields.update(|f| f.set(field, on));
                    }
                />
                <span>{field.label()}</span>
            </label>
        }
    };

    view! {
        <section class="panel location-editor">
            <div class="panel-heading">
                <h2>{location.name.clone()}</h2>
                <button type="button" class="button button-small" on:click=move |_| on_close()>
                    "Fermer"
                </button>
            </div>
            <p class="muted">{move || world.with(|w| w.as_ref().map(|w| path_of(&w.locations, id)).unwrap_or_default())}</p>
            <form class="form" on:submit=submit novalidate>
                <div class="item-editor-pair">
                    <label class="field">
                        <span class="field-label">"Nom"</span>
                        <input
                            class="input"
                            class:invalid=move || field_error("name".into()).is_some()
                            name="name"
                            autocomplete="off"
                            bind:value=name
                        />
                        {move || field_error("name".into()).map(|m| view! { <span class="field-error">{m}</span> })}
                    </label>
                    <label class="field">
                        <span class="field-label">"Type"</span>
                        <TypeSelect world=world kind=kind invalid=Signal::derive(move || field_error("kind".into()).is_some()) />
                        {move || field_error("kind".into()).map(|m| view! { <span class="field-error">{m}</span> })}
                    </label>
                </div>
                <div class="item-editor-pair">
                    <label class="field">
                        <span class="field-label">"Rangé dans"</span>
                        <select
                            class="input"
                            name="parent"
                            on:change=move |ev| move_to(event_target_value(&ev).parse().ok())
                        >
                            <option value="" selected=current_parent.is_none()>"— Racine de l'univers —"</option>
                            {move || parent_options.get().into_iter().map(|(option, label)| view! {
                                <option value=option.to_string() selected=current_parent == Some(option)>{label}</option>
                            }).collect_view()}
                        </select>
                        <span class="field-hint">"Le changement s'applique aussitôt."</span>
                        {move || field_error("parent".into()).map(|m| view! { <span class="field-error">{m}</span> })}
                    </label>
                    <label class="field">
                        <span class="field-label">"Niveau de danger"</span>
                        <select
                            class="input"
                            name="danger"
                            on:change=move |ev| danger.set(DangerLevel::from_code(&event_target_value(&ev)))
                        >
                            <option value="" selected=move || danger.get().is_none()>"— Non précisé —"</option>
                            {DangerLevel::ALL.into_iter().map(|level| view! {
                                <option value=level.code() selected=move || danger.get() == Some(level)>{level.label()}</option>
                            }).collect_view()}
                        </select>
                    </label>
                </div>
                <div class="location-image-field">
                    {image.map(|asset| view! {
                        <img class="location-image" src=routes::asset(asset) alt="" loading="lazy" />
                    })}
                    <div class="form-actions">
                        <ImagePicker
                            label=if image.is_some() { "Changer l'image" } else { "Ajouter une image" }
                            on_pick=upload
                            busy=uploading
                        />
                        {image.is_some().then(|| view! {
                            <button
                                type="button"
                                class="button button-small"
                                disabled=move || uploading.get()
                                on:click=remove_image
                            >
                                "Retirer l'image"
                            </button>
                        })}
                    </div>
                </div>
                {texts.into_iter().map(|(field, text)| {
                    let (rows, hint) = TEXT_FIELDS
                        .iter()
                        .find(|(f, _, _)| *f == field)
                        .map(|(_, rows, hint)| (*rows, *hint))
                        .unwrap_or((2, ""));
                    let code = format!("details.{}", field.code());
                    let code_for_error = code.clone();
                    view! {
                        <label class="field">
                            <span class="field-label">{field.label()}</span>
                            <textarea
                                class="input"
                                class:invalid={
                                    let code = code.clone();
                                    move || field_error(code.clone()).is_some()
                                }
                                name=code.clone()
                                rows=rows
                                placeholder=hint
                                prop:value=move || text.get()
                                on:input=move |ev| text.set(event_target_value(&ev))
                            ></textarea>
                            {move || field_error(code_for_error.clone()).map(|m| view! { <span class="field-error">{m}</span> })}
                        </label>
                    }
                }).collect_view()}
                <fieldset class="item-fieldset">
                    <legend>"Lieux voisins"</legend>
                    <ul class="neighbor-list">
                        <For
                            each=move || neighbors.get()
                            key=|row| row.key
                            children=move |row: NeighborRow| {
                                let index = move || neighbors.with(|rows| rows.iter().position(|r| r.key == row.key).unwrap_or(0));
                                view! {
                                    <li class="neighbor-row">
                                        <span class="neighbor-name">{location_name(row.location)}</span>
                                        <input
                                            class="input"
                                            class:invalid=move || field_error(format!("neighbors.{}", index())).is_some()
                                            placeholder="Précision : à deux jours de cheval…"
                                            autocomplete="off"
                                            bind:value=row.note
                                        />
                                        <button
                                            type="button"
                                            class="icon-button"
                                            title="Retirer ce voisin"
                                            aria-label="Retirer ce voisin"
                                            on:click=move |_| neighbors.update(|rows| rows.retain(|r| r.key != row.key))
                                        >
                                            "\u{2715}"
                                        </button>
                                        {move || field_error(format!("neighbors.{}", index())).map(|m| view! { <span class="field-error">{m}</span> })}
                                    </li>
                                }
                            }
                        />
                    </ul>
                    {move || field_error("neighbors".into()).map(|m| view! { <span class="field-error">{m}</span> })}
                    <Show when=move || !neighbor_options.with(Vec::is_empty) && neighbors.with(|r| r.len() < LOCATION_NEIGHBORS_MAX)>
                        <label class="field">
                            <span class="visually-hidden">"Ajouter un voisin"</span>
                            <select
                                class="input"
                                on:change=move |ev| {
                                    if let Ok(other) = event_target_value(&ev).parse::<LocationId>() {
                                        neighbors.update(|rows| rows.push(NeighborRow {
                                            key: next_key(),
                                            location: other,
                                            note: RwSignal::new(String::new()),
                                        }));
                                    }
                                    event_target::<web_sys::HtmlSelectElement>(&ev).set_value("");
                                }
                            >
                                <option value="" selected=true>"Ajouter un lieu voisin…"</option>
                                {move || neighbor_options.get().into_iter().map(|(option, label)| view! {
                                    <option value=option.to_string()>{label}</option>
                                }).collect_view()}
                            </select>
                        </label>
                    </Show>
                </fieldset>
                <fieldset class="item-fieldset">
                    <legend>"Ce que voient les joueurs"</legend>
                    <label class="choice">
                        <input type="checkbox" bind:checked=revealed />
                        <span>"Les joueurs connaissent ce lieu"</span>
                    </label>
                    <p class="field-hint">
                        "Un lieu connu apparaît dans leur univers avec son nom et son type, et les rubriques cochées ci-dessous."
                    </p>
                    <div class="check-grid">
                        {LocationField::ALL.into_iter().map(field_toggle).collect_view()}
                    </div>
                </fieldset>
                <Show when=move || !maps_here.with(Vec::is_empty)>
                    <div class="location-maps">
                        <span class="field-label">"Cartes de ce lieu"</span>
                        <ul class="chips">
                            {move || maps_here.get().into_iter().map(|(map, map_name)| view! {
                                <li class="chip">
                                    <a href=format!("/mj/campagnes/{campaign}?onglet=cartes&carte={map}")>{map_name}</a>
                                </li>
                            }).collect_view()}
                        </ul>
                    </div>
                </Show>
                {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
                <Show when=move || saved.get()>
                    <p class="notice notice-info" role="status">"Fiche enregistrée."</p>
                </Show>
                <div class="form-actions">
                    <button type="submit" class="button button-primary" disabled=move || busy.get()>
                        "Enregistrer"
                    </button>
                    {move || if confirm_delete.get() {
                        let (below, maps) = doomed.get();
                        let mut extra = Vec::new();
                        if below > 0 {
                            extra.push(plural(below as u32, "sous-lieu", "sous-lieux"));
                        }
                        if maps > 0 {
                            extra.push(plural(maps as u32, "carte", "cartes"));
                        }
                        let label = if extra.is_empty() {
                            "Supprimer définitivement".to_owned()
                        } else {
                            format!("Supprimer, avec {}", extra.join(" et "))
                        };
                        view! {
                            <span class="inline-confirm">
                                <button type="button" class="button button-danger button-small" disabled=move || busy.get() on:click=delete>
                                    {label}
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
                </div>
            </form>
        </section>
        <LocationLinks campaign=campaign location=id />
    }
}

/// Une ligne de type de lieu en cours de saisie.
#[derive(Clone, Copy)]
struct TypeRow {
    key: u32,
    id: Option<LocationTypeId>,
    name: RwSignal<String>,
    icon: RwSignal<String>,
}

/// Les types de lieux de la campagne, modifiés en bloc.
#[component]
fn TypesEditor(
    campaign: CampaignId,
    world: RwSignal<Option<WorldView>>,
    on_saved: impl Fn(WorldView) + Copy + Send + Sync + 'static,
    on_close: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let rows = RwSignal::new(world.with_untracked(|w| {
        w.as_ref()
            .map(|w| {
                w.types
                    .iter()
                    .map(|t| TypeRow {
                        key: next_key(),
                        id: Some(t.id),
                        name: RwSignal::new(t.name.clone()),
                        icon: RwSignal::new(t.icon.clone()),
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    }));
    let usage = Memo::new(move |_| {
        world.with(|w| {
            let mut usage: HashMap<LocationTypeId, u32> = HashMap::new();
            if let Some(w) = w {
                for kind in w.locations.iter().filter_map(|l| l.kind) {
                    *usage.entry(kind).or_default() += 1;
                }
            }
            usage
        })
    });
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    let field_error = move |field: String| error_on(errors, field);

    let shift = move |key: u32, step: isize| {
        rows.update(|rows| {
            if let Some(index) = rows.iter().position(|r| r.key == key) {
                let target = index as isize + step;
                if target >= 0 && (target as usize) < rows.len() {
                    rows.swap(index, target as usize);
                }
            }
        });
    };

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        let draft = LocationTypesDraft {
            types: rows.with_untracked(|rows| {
                rows.iter()
                    .map(|r| LocationTypeDraft {
                        id: r.id,
                        name: r.name.get_untracked(),
                        icon: r.icon.get_untracked(),
                    })
                    .collect()
            }),
        };
        let draft = match draft.normalized() {
            Ok(draft) => draft,
            Err(invalid) => {
                errors.set(invalid.fields);
                return;
            }
        };
        errors.set(Vec::new());
        failure.set(None);
        busy.set(true);
        spawn_local(async move {
            let result =
                api::put::<_, WorldView>(&routes::campaign_location_types(campaign), &draft).await;
            busy.set(false);
            match result {
                Ok(view) => {
                    on_saved(view);
                    on_close();
                }
                Err(error) => {
                    auth.handle(&error);
                    errors.set(error.fields.clone());
                    if error.fields.is_empty() {
                        failure.set(Some(error));
                    }
                }
            }
        });
    };

    view! {
        <form class="form types-editor" on:submit=submit novalidate>
            <h3>"Types de lieux"</h3>
            <p class="field-hint">
                "Libres : nommez-les comme votre univers l'exige. L'icône est facultative (un symbole ou un emoji)."
            </p>
            <ul class="type-list">
                <For
                    each=move || rows.get()
                    key=|row| row.key
                    children=move |row: TypeRow| {
                        let index = move || rows.with(|rows| rows.iter().position(|r| r.key == row.key).unwrap_or(0));
                        let used = move || row.id.and_then(|id| usage.with(|u| u.get(&id).copied())).unwrap_or(0);
                        view! {
                            <li class="type-row">
                                <input
                                    class="input type-icon"
                                    class:invalid=move || field_error(format!("types.{}.icon", index())).is_some()
                                    aria-label="Icône"
                                    autocomplete="off"
                                    bind:value=row.icon
                                />
                                <input
                                    class="input"
                                    class:invalid=move || field_error(format!("types.{}.name", index())).is_some()
                                    aria-label="Nom du type"
                                    autocomplete="off"
                                    bind:value=row.name
                                />
                                <button type="button" class="icon-button" title="Monter" aria-label="Monter" on:click=move |_| shift(row.key, -1)>"↑"</button>
                                <button type="button" class="icon-button" title="Descendre" aria-label="Descendre" on:click=move |_| shift(row.key, 1)>"↓"</button>
                                <button
                                    type="button"
                                    class="icon-button"
                                    title=move || {
                                        if used() > 0 {
                                            format!("Retirer ce type ({} n'auront plus de type)", plural(used(), "lieu", "lieux"))
                                        } else {
                                            "Retirer ce type".to_owned()
                                        }
                                    }
                                    aria-label="Retirer ce type"
                                    on:click=move |_| rows.update(|rows| rows.retain(|r| r.key != row.key))
                                >
                                    "\u{2715}"
                                </button>
                                {move || {
                                    let i = index();
                                    field_error(format!("types.{i}.name"))
                                        .or_else(|| field_error(format!("types.{i}.icon")))
                                        .map(|m| view! { <span class="field-error">{m}</span> })
                                }}
                            </li>
                        }
                    }
                />
            </ul>
            {move || field_error("types".into()).map(|m| view! { <span class="field-error">{m}</span> })}
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button
                    type="button"
                    class="button button-small"
                    disabled=move || rows.with(|r| r.len() >= LOCATION_TYPES_MAX)
                    on:click=move |_| rows.update(|rows| rows.push(TypeRow {
                        key: next_key(),
                        id: None,
                        name: RwSignal::new(String::new()),
                        icon: RwSignal::new(String::new()),
                    }))
                >
                    "Ajouter un type"
                </button>
                <button type="submit" class="button button-primary" disabled=move || busy.get()>
                    "Enregistrer les types"
                </button>
            </div>
        </form>
    }
}
