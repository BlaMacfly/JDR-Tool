//! L'univers vu par un joueur : les lieux qu'il connaît et les cartes que le
//! MJ lui montre, à travers le brouillard de guerre. La carte se parcourt
//! (déplacement, zoom, règle) sans rien pouvoir y modifier.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use jdr_core::{
    AssetId, CampaignId, FogMask, LocationField, LocationId, MapElement, MapElementId, MapId,
    MapPoint, PlayerLocation,
};
use jdr_shared::{ErrorCode, PlayerMapView, PlayerWorldView, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::{use_navigate, use_query_map};
use web_sys::{MouseEvent, PointerEvent, WheelEvent};

use crate::api::{self, ClientError};
use crate::auth::use_auth;
use crate::components::{ErrorNotice, Loading};
use crate::live::{Topics, refresh_on};
use crate::map_canvas::{FogLayer, Images, Overlay, Renderer, Scene, Viewport};
use crate::pages::maps::{distance, distance_text, middle, tile_map};
use crate::pages::world::{TEXT_FIELDS, text_of, type_label};

/// Adresse d'une carte dans la page de campagne du joueur.
fn player_map_href(campaign: CampaignId, map: MapId, trail: &[MapId]) -> String {
    let mut href = format!("/joueur/campagnes/{campaign}?carte={map}");
    if !trail.is_empty() {
        let ids: Vec<String> = trail.iter().map(ToString::to_string).collect();
        href.push_str("&depuis=");
        href.push_str(&ids.join(","));
    }
    href
}

/// Une carte est ouverte : la page s'élargit.
pub(crate) fn map_open() -> Memo<bool> {
    let query = use_query_map();
    Memo::new(move |_| query.read().get("carte").is_some())
}

fn depths(locations: &[PlayerLocation]) -> HashMap<LocationId, usize> {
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

/// Lieux connus et cartes montrées, dans la page de campagne du joueur.
#[component]
pub fn PlayerWorldPanel(campaign: CampaignId) -> impl IntoView {
    let auth = use_auth();
    let world = RwSignal::new(None::<PlayerWorldView>);
    let failure = RwSignal::new(None::<ClientError>);
    let open = RwSignal::new(HashSet::<LocationId>::new());

    let load = move || {
        spawn_local(async move {
            match api::get::<PlayerWorldView>(&routes::player_world(campaign)).await {
                Ok(view) => {
                    let _ = failure.try_set(None);
                    if world
                        .try_with_untracked(|w| w.as_ref() != Some(&view))
                        .unwrap_or(false)
                    {
                        world.set(Some(view));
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
            "world",
            "locations",
            "location-types",
            "events",
            "simulation",
            "maps",
            "factions",
        ]),
        load,
    );

    let content = move || {
        let Some(view) = world.get() else {
            return view! { <Loading /> }.into_any();
        };
        if view.maps.is_empty() && view.locations.is_empty() {
            return view! {
                <p class="muted">"Le maître du jeu ne vous a encore montré aucun lieu ni aucune carte."</p>
            }
            .into_any();
        }
        let depth = depths(&view.locations);
        let names: HashMap<LocationId, String> = view
            .locations
            .iter()
            .map(|l| (l.id, l.name.clone()))
            .collect();
        let maps = view
            .maps
            .iter()
            .map(|map| {
                let place = map.location.and_then(|id| names.get(&id).cloned());
                view! {
                    <li>
                        <a class="map-card" href=player_map_href(campaign, map.id, &[])>
                            <span class="map-card-name">{map.name.clone()}</span>
                            {place.map(|p| view! { <span class="map-card-meta">{p}</span> })}
                        </a>
                    </li>
                }
            })
            .collect_view();
        let types = view.types.clone();
        let rows = view
            .locations
            .iter()
            .map(|location| {
                let id = location.id;
                let kind = type_label(&types, location.kind);
                let level = depth.get(&id).copied().unwrap_or(0);
                let details = location_details(location, &names);
                view! {
                    <li class="player-location" style=format!("--depth: {level}")>
                        <button
                            type="button"
                            class="tree-name"
                            aria-expanded=move || open.with(|o| o.contains(&id)).to_string()
                            on:click=move |_| open.update(|o| {
                                if !o.remove(&id) {
                                    o.insert(id);
                                }
                            })
                        >
                            <span class="tree-label">{location.name.clone()}</span>
                            {kind.map(|k| view! { <span class="tree-kind">{k}</span> })}
                        </button>
                        <div class="player-location-details" hidden=move || !open.with(|o| o.contains(&id))>
                            {details}
                        </div>
                    </li>
                }
            })
            .collect_view();
        view! {
            {(!view.maps.is_empty()).then(|| view! {
                <h3>"Cartes"</h3>
                <ul class="map-cards">{maps}</ul>
            })}
            {(!view.locations.is_empty()).then(|| view! {
                <h3>"Lieux connus"</h3>
                <ul class="player-locations">{rows}</ul>
            })}
        }
        .into_any()
    };

    view! {
        <div class="panel">
            <h2>"Univers"</h2>
            {move || failure.get().map(|error| view! { <ErrorNotice error /> })}
            {content}
        </div>
    }
}

/// Ce que le MJ montre d'un lieu.
fn location_details(location: &PlayerLocation, names: &HashMap<LocationId, String>) -> AnyView {
    let fields = location.fields;
    let image = location
        .image
        .filter(|_| fields.contains(LocationField::Image));
    let texts: Vec<(&'static str, String)> = TEXT_FIELDS
        .iter()
        .filter(|(field, _, _)| fields.contains(*field))
        .map(|(field, _, _)| (field.label(), text_of(&location.details, *field)))
        .filter(|(_, text)| !text.trim().is_empty())
        .collect();
    let danger = location
        .details
        .danger
        .filter(|_| fields.contains(LocationField::Danger));
    let neighbors: Vec<(String, String)> = if fields.contains(LocationField::Neighbors) {
        location
            .neighbors
            .iter()
            .filter_map(|n| {
                names
                    .get(&n.location)
                    .map(|name| (name.clone(), n.note.clone()))
            })
            .collect()
    } else {
        Vec::new()
    };
    let empty = image.is_none() && texts.is_empty() && danger.is_none() && neighbors.is_empty();
    view! {
        {image.map(|id| view! { <img class="location-image" src=routes::asset(id) alt="" /> })}
        {texts
            .into_iter()
            .map(|(label, text)| view! {
                <div class="player-location-field">
                    <span class="field-label">{label}</span>
                    <p class="prose">{text}</p>
                </div>
            })
            .collect_view()}
        {danger.map(|level| view! {
            <p><span class="field-label">"Danger : "</span>{level.label()}</p>
        })}
        {(!neighbors.is_empty()).then(|| view! {
            <div class="player-location-field">
                <span class="field-label">"Lieux voisins"</span>
                <ul>
                    {neighbors
                        .into_iter()
                        .map(|(name, note)| view! {
                            <li>{name}{(!note.is_empty()).then(|| format!(" — {note}"))}</li>
                        })
                        .collect_view()}
                </ul>
            </div>
        })}
        {empty.then(|| view! { <p class="muted">"Rien de plus n'est connu de ce lieu."</p> })}
    }
    .into_any()
}

/// La carte ouverte (paramètre `carte` de l'adresse), en haut de la page.
#[component]
pub fn PlayerMapSlot(campaign: CampaignId) -> impl IntoView {
    let query = use_query_map();
    let current = Memo::new(move |_| {
        query
            .read()
            .get("carte")
            .and_then(|raw| raw.parse::<MapId>().ok())
    });
    let trail = Memo::new(move |_| {
        query
            .read()
            .get("depuis")
            .map(|raw| {
                raw.split(',')
                    .filter_map(|id| id.parse::<MapId>().ok())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    });
    move || {
        current
            .get()
            .map(|map| view! { <PlayerMapViewer campaign=campaign map=map trail=trail /> })
    }
}

#[derive(Debug, Clone)]
enum Gesture {
    None,
    Pan {
        start: (f64, f64),
        origin: Viewport,
        moved: bool,
    },
    Pinch {
        distance: f64,
        middle: (f64, f64),
        origin: Viewport,
    },
    Ruler {
        start: MapPoint,
    },
}

#[component]
fn PlayerMapViewer(campaign: CampaignId, map: MapId, trail: Memo<Vec<MapId>>) -> impl IntoView {
    let auth = use_auth();
    let navigate = use_navigate();
    let data = RwSignal::new(None::<PlayerMapView>);
    let tiles = RwSignal::new(HashMap::<(u8, u32, u32), AssetId>::new());
    let version = RwSignal::new(0u64);
    let failure = RwSignal::new(None::<ClientError>);
    let world = RwSignal::new(None::<PlayerWorldView>);
    let view_port = RwSignal::new(Viewport::default());
    let selected = RwSignal::new(None::<MapElementId>);
    let ruler = RwSignal::new(false);
    let overlay = RwSignal::new(None::<Overlay>);
    let canvas_ref = NodeRef::<leptos::html::Canvas>::new();
    let renderer = StoredValue::new_local(Renderer::default());
    let images = StoredValue::new_local(Images::default());
    let tick = RwSignal::new(0u32);
    let fitted = StoredValue::new(false);
    let pending = StoredValue::new(false);
    let gesture = StoredValue::new(Gesture::None);
    let pointers = StoredValue::new(Vec::<(i32, (f64, f64))>::new());

    let load = move || {
        spawn_local(async move {
            match api::get::<PlayerMapView>(&routes::player_map(campaign, map)).await {
                Ok(view) => {
                    let _ = failure.try_set(None);
                    let changed = data
                        .try_with_untracked(|d| d.as_ref() != Some(&view))
                        .unwrap_or(false);
                    if changed {
                        tiles.set(tile_map(&view.tiles));
                        version.update(|v| *v += 1);
                        if let Some(id) = selected.get_untracked()
                            && !view.elements.iter().any(|e| e.id == id)
                        {
                            selected.set(None);
                        }
                        data.set(Some(view));
                    }
                }
                Err(error) => {
                    auth.handle(&error);
                    // Carte retirée par le MJ : on n'en garde rien.
                    if error.code == Some(ErrorCode::NotFound) {
                        let _ = data.try_set(None);
                    }
                    let _ = failure.try_set(Some(error));
                }
            }
            // Noms des cartes et des lieux connus, pour le fil d'Ariane et
            // les fiches : le MJ a pu en montrer d'autres.
            if let Ok(view) = api::get::<PlayerWorldView>(&routes::player_world(campaign)).await
                && world
                    .try_with_untracked(|w| w.as_ref() != Some(&view))
                    .unwrap_or(false)
            {
                world.set(Some(view));
            }
        });
    };
    load();
    refresh_on(
        Topics::Only(&["maps", "world", "locations", "characters"]),
        load,
    );
    // La carte s'ouvre en haut de la page : on l'amène sous les yeux.
    let panel_ref = NodeRef::<leptos::html::Div>::new();
    Effect::new(move |_| {
        if let Some(panel) = panel_ref.get() {
            panel.scroll_into_view();
        }
    });

    let paint = move || {
        let Some(canvas) = canvas_ref.get_untracked() else {
            return;
        };
        let (w, h) = (
            f64::from(canvas.client_width()),
            f64::from(canvas.client_height()),
        );
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let on_load: Rc<dyn Fn()> = Rc::new(move || {
            let _ = tick.try_update(|n| *n = n.wrapping_add(1));
        });
        data.with_untracked(|d| {
            let Some(d) = d else {
                return;
            };
            if !fitted.get_value() {
                view_port.update_untracked(|v| {
                    *v = Viewport::fit(f64::from(d.map.width), f64::from(d.map.height), w, h);
                });
                fitted.set_value(true);
            }
            let view = view_port.get_untracked();
            tiles.with_untracked(|tiles| {
                let scene = Scene {
                    map: &d.map,
                    tiles,
                    elements: d.elements.iter().collect(),
                    selected: selected.get_untracked(),
                    sketch: None,
                    overlay: overlay.get_untracked(),
                    fog: d.fog.as_ref().map(|fog| FogLayer {
                        grid: fog.grid,
                        visible: &fog.visible,
                        version: version.get_untracked(),
                        opaque: true,
                    }),
                };
                renderer.with_value(|r| {
                    images.with_value(|i| r.draw(&canvas, &scene, &view, i, &on_load));
                });
            });
        });
    };
    let schedule = move || {
        if pending.get_value() {
            return;
        }
        pending.set_value(true);
        request_animation_frame(move || {
            if pending.try_update_value(|p| *p = false).is_none() {
                return;
            }
            paint();
        });
    };
    Effect::new(move |_| {
        tick.track();
        data.track();
        version.track();
        view_port.track();
        selected.track();
        overlay.track();
        schedule();
    });
    let resize = window_event_listener(leptos::ev::resize, move |_| {
        let _ = tick.try_update(|n| *n = n.wrapping_add(1));
    });
    on_cleanup(move || resize.remove());

    let local = move |x: i32, y: i32| -> (f64, f64) {
        canvas_ref.get_untracked().map_or((0.0, 0.0), |c| {
            let r = c.get_bounding_client_rect();
            (f64::from(x) - r.left(), f64::from(y) - r.top())
        })
    };
    let two_pointers = move || -> Option<((f64, f64), (f64, f64))> {
        pointers.with_value(|list| match list.as_slice() {
            [a, b, ..] => Some((a.1, b.1)),
            _ => None,
        })
    };
    let hit = move |s: (f64, f64)| -> Option<MapElement> {
        let view = view_port.get_untracked();
        let p = view.to_map(s.0, s.1);
        data.with_untracked(|d| {
            d.as_ref().and_then(|d| {
                d.elements
                    .iter()
                    .rev()
                    .find(|e| e.hit(p.0, p.1, 6.0 / view.zoom))
                    .cloned()
            })
        })
    };
    let clamp = move |p: MapPoint| {
        data.with_untracked(|d| match d {
            Some(d) => MapPoint(
                p.0.clamp(0.0, f64::from(d.map.width)),
                p.1.clamp(0.0, f64::from(d.map.height)),
            ),
            None => p,
        })
    };

    let pointer_down = move |ev: PointerEvent| {
        let Some(canvas) = canvas_ref.get_untracked() else {
            return;
        };
        let _ = canvas.set_pointer_capture(ev.pointer_id());
        ev.prevent_default();
        let s = local(ev.client_x(), ev.client_y());
        let id = ev.pointer_id();
        pointers.update_value(|list| {
            list.retain(|(p, _)| *p != id);
            list.push((id, s));
        });
        let view = view_port.get_untracked();
        if let Some((a, b)) = two_pointers() {
            gesture.set_value(Gesture::Pinch {
                distance: distance(a, b).max(1.0),
                middle: middle(a, b),
                origin: view,
            });
            return;
        }
        if ruler.get_untracked() && ev.button() == 0 {
            gesture.set_value(Gesture::Ruler {
                start: clamp(view.to_map(s.0, s.1)),
            });
        } else {
            gesture.set_value(Gesture::Pan {
                start: s,
                origin: view,
                moved: false,
            });
        }
    };
    let pointer_move = move |ev: PointerEvent| {
        let s = local(ev.client_x(), ev.client_y());
        let id = ev.pointer_id();
        let tracked = pointers
            .try_update_value(|list| match list.iter_mut().find(|(p, _)| *p == id) {
                Some(entry) => {
                    entry.1 = s;
                    true
                }
                None => false,
            })
            .unwrap_or(false);
        if !tracked {
            return;
        }
        match gesture.get_value() {
            Gesture::None => {}
            Gesture::Pan {
                start,
                origin,
                moved,
            } => {
                if moved || distance(s, start) > 4.0 {
                    gesture.set_value(Gesture::Pan {
                        start,
                        origin,
                        moved: true,
                    });
                    view_port.set(Viewport {
                        ox: origin.ox - (s.0 - start.0) / origin.zoom,
                        oy: origin.oy - (s.1 - start.1) / origin.zoom,
                        zoom: origin.zoom,
                    });
                }
            }
            Gesture::Pinch {
                distance: before,
                middle: center,
                origin,
            } => {
                if let Some((a, b)) = two_pointers() {
                    let mut v = origin;
                    v.zoom_at(center.0, center.1, distance(a, b) / before);
                    let m = middle(a, b);
                    v.ox -= (m.0 - center.0) / v.zoom;
                    v.oy -= (m.1 - center.1) / v.zoom;
                    view_port.set(v);
                }
            }
            Gesture::Ruler { start } => {
                let end = clamp(view_port.get_untracked().to_map(s.0, s.1));
                let text = data.with_untracked(|d| {
                    d.as_ref()
                        .map(|d| distance_text(&d.map, start, end))
                        .unwrap_or_default()
                });
                overlay.set(Some(Overlay::Ruler(start, end, text)));
            }
        }
    };
    let pointer_up = move |ev: PointerEvent| {
        let id = ev.pointer_id();
        pointers.update_value(|list| list.retain(|(p, _)| *p != id));
        let current = gesture.get_value();
        gesture.set_value(Gesture::None);
        if let Gesture::Pan { moved: false, .. } = current {
            if overlay.with_untracked(Option::is_some) {
                overlay.set(None);
            }
            let found = hit(local(ev.client_x(), ev.client_y())).map(|e| e.id);
            if selected.get_untracked() != found {
                selected.set(found);
            }
        }
    };
    let open_target = {
        let navigate = navigate.clone();
        move |target: MapId| {
            let mut path = trail.get_untracked();
            path.push(map);
            navigate(
                &player_map_href(campaign, target, &path),
                Default::default(),
            );
        }
    };
    let double_click = {
        let open_target = open_target.clone();
        move |ev: MouseEvent| {
            if let Some(target) = hit(local(ev.client_x(), ev.client_y())).and_then(|e| e.target) {
                open_target(target);
            }
        }
    };
    let wheel = move |ev: WheelEvent| {
        ev.prevent_default();
        let s = local(ev.client_x(), ev.client_y());
        let delta = match ev.delta_mode() {
            1 => ev.delta_y() * 16.0,
            2 => ev.delta_y() * 400.0,
            _ => ev.delta_y(),
        };
        let factor = (-delta * 0.0015).exp().clamp(0.5, 2.0);
        view_port.update(|v| v.zoom_at(s.0, s.1, factor));
    };
    let zoom_by = move |factor: f64| {
        if let Some(canvas) = canvas_ref.get_untracked() {
            let (w, h) = (
                f64::from(canvas.client_width()),
                f64::from(canvas.client_height()),
            );
            view_port.update(|v| v.zoom_at(w / 2.0, h / 2.0, factor));
        }
    };

    let names = move || {
        world.with(|w| {
            w.as_ref()
                .map(|w| {
                    (
                        w.maps
                            .iter()
                            .map(|m| (m.id, m.name.clone()))
                            .collect::<HashMap<_, _>>(),
                        w.locations
                            .iter()
                            .map(|l| (l.id, l.name.clone()))
                            .collect::<HashMap<_, _>>(),
                    )
                })
                .unwrap_or_default()
        })
    };
    let breadcrumb = move || {
        let path = trail.get();
        let (maps, _) = names();
        path.iter()
            .enumerate()
            .map(|(index, id)| {
                let name = maps.get(id).cloned().unwrap_or_else(|| "Carte".into());
                view! {
                    <a href=player_map_href(campaign, *id, &path[..index])>{name}</a>
                    <span aria-hidden="true">" › "</span>
                }
            })
            .collect_view()
    };
    let back = move || {
        let path = trail.get();
        match path.split_last() {
            Some((last, rest)) => (player_map_href(campaign, *last, rest), "← Retour"),
            None => (format!("/joueur/campagnes/{campaign}"), "← Fermer la carte"),
        }
    };
    let info = move || {
        let id = selected.get()?;
        let element = data.with(|d| {
            d.as_ref()
                .and_then(|d| d.elements.iter().find(|e| e.id == id).cloned())
        })?;
        let (maps, locations) = names();
        let place = element.location.and_then(|l| locations.get(&l).cloned());
        let target = element.target;
        let target_name = target.and_then(|t| maps.get(&t).cloned());
        let open_target = open_target.clone();
        Some(view! {
            <div class="panel map-info">
                <div class="panel-heading">
                    <h3>
                        {element.kind.symbol()} " "
                        {if element.label.is_empty() { element.kind.label().to_owned() } else { element.label.clone() }}
                    </h3>
                    <button type="button" class="button button-small button-ghost" on:click=move |_| selected.set(None)>
                        "Fermer"
                    </button>
                </div>
                <p class="muted">{element.kind.label()}</p>
                {(!element.description.is_empty()).then(|| view! { <p class="prose">{element.description.clone()}</p> })}
                {place.map(|p| view! { <p><span class="field-label">"Lieu : "</span>{p}</p> })}
                {target.map(|t| view! {
                    <button type="button" class="button button-small" on:click=move |_| open_target(t)>
                        {format!("Ouvrir la carte{}", target_name.clone().map(|n| format!(" « {n} »")).unwrap_or_default())}
                    </button>
                })}
            </div>
        })
    };
    let fog_note = move || {
        data.with(|d| {
            d.as_ref().and_then(|d| {
                d.fog.as_ref().map(|fog: &jdr_shared::PlayerFogView| {
                    let mask: &FogMask = &fog.visible;
                    let len = mask.len().max(1);
                    format!(
                        "Brouillard de guerre : {} % de la carte découverte.",
                        (mask.count() * 100).div_ceil(len)
                    )
                })
            })
        })
    };

    view! {
        <div class="panel player-map" node_ref=panel_ref>
            <nav class="map-trail" aria-label="Cartes ouvertes">
                {move || {
                    let (href, label) = back();
                    view! { <a class="back-link" href=href>{label}</a> }
                }}
                <span class="map-trail-path">
                    {breadcrumb}
                    <strong>{move || data.with(|d| d.as_ref().map(|d| d.map.name.clone()).unwrap_or_default())}</strong>
                </span>
            </nav>
            {move || failure.get().map(|error| view! { <ErrorNotice error /> })}
            {move || data.with(Option::is_none).then(|| view! { <Loading /> })}
            <div class="map-toolbar" role="toolbar" aria-label="Outils de la carte">
                <div class="tool-group">
                    <button
                        type="button"
                        class="tool-button"
                        class:active=move || !ruler.get()
                        title="Se déplacer et choisir un élément"
                        aria-label="Se déplacer"
                        on:click=move |_| {
                            ruler.set(false);
                            overlay.set(None);
                        }
                    >
                        "✋"
                    </button>
                    <button
                        type="button"
                        class="tool-button"
                        class:active=move || ruler.get()
                        title="Mesurer une distance"
                        aria-label="Mesurer une distance"
                        on:click=move |_| ruler.set(true)
                    >
                        "📏"
                    </button>
                </div>
                <div class="tool-group">
                    <button type="button" class="tool-button" title="Zoom arrière" aria-label="Zoom arrière" on:click=move |_| zoom_by(1.0 / 1.25)>"−"</button>
                    <button type="button" class="tool-button" title="Zoom avant" aria-label="Zoom avant" on:click=move |_| zoom_by(1.25)>"+"</button>
                    <button
                        type="button"
                        class="tool-button"
                        title="Voir toute la carte"
                        aria-label="Voir toute la carte"
                        on:click=move |_| {
                            fitted.set_value(false);
                            tick.update(|n| *n = n.wrapping_add(1));
                        }
                    >
                        "⤢"
                    </button>
                </div>
            </div>
            <canvas
                node_ref=canvas_ref
                class="map-canvas"
                aria-label="Carte"
                style:cursor=move || if ruler.get() { "crosshair" } else { "grab" }
                on:pointerdown=pointer_down
                on:pointermove=pointer_move
                on:pointerup=pointer_up
                on:pointercancel=pointer_up
                on:wheel=wheel
                on:dblclick=double_click
                on:contextmenu=move |ev| ev.prevent_default()
            ></canvas>
            <p class="map-hint">
                "Faites glisser pour vous déplacer, molette ou pincement pour zoomer. Touchez un "
                "élément pour le décrire ; double-clic sur un lieu lié pour ouvrir sa carte."
            </p>
            {move || fog_note().map(|text| view! { <p class="map-hint">{text}</p> })}
            {info}
        </div>
    }
}
