//! Cartes dans l'interface du MJ (onglet « Cartes ») : la liste, la création
//! (carte vierge ou image importée, découpée en tuiles par le navigateur) et
//! l'éditeur — outils de dessin, sélection, déplacement, rotation,
//! redimensionnement, annuler et rétablir, grille, calques, brouillard de
//! guerre et aperçu de ce que voient les joueurs.

use std::collections::HashMap;
use std::rc::Rc;

use jdr_core::maps::{
    ELEMENT_SIZE_MAX, ELEMENTS_MAX, GRID_SIZE_MAX, GRID_SIZE_MIN, LAYERS_MAX, MAP_SIDE_MAX,
    MAP_SIDE_MIN, MAPS_MAX, TILE_SIZE, moved, rotated, scaled, tile_grid, tile_levels, tile_pixels,
};
use jdr_core::{
    AssetId, BackgroundState, CampaignId, CharacterId, ElementDraft, ElementKind, FieldError,
    FogAction, FogAudience, FogChange, FogMask, FogShape, GameMap, GridKind, LayerDraft, LayerKind,
    LayersDraft, LocationId, MapDraft, MapElement, MapElementId, MapFog, MapGrid, MapId, MapLayer,
    MapLayerId, MapPoint, MapScale, MapTile, Measure, Rect, Shape, UserId,
};
use jdr_shared::{BackgroundStart, Empty, GmCharacter, MapView, PlayerName, WorldView, routes};
use leptos::ev::SubmitEvent;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::{use_navigate, use_query_map};
use web_sys::{ImageBitmap, KeyboardEvent, MouseEvent, PointerEvent, WheelEvent};

use crate::api::{self, ClientError};
use crate::auth::{Auth, use_auth};
use crate::components::{ErrorNotice, FilePicker, Loading};
use crate::map_canvas::{
    self, FogLayer, HANDLE, Images, Overlay, Renderer, Scene, Sketch, Viewport,
};
use crate::pages::stats::{error_on, plural};
use crate::pages::world::path_of;

/// Types d'image acceptés pour un fond de carte.
const IMAGE_ACCEPT: &str = "image/png,image/jpeg,image/webp,image/gif,image/avif,image/bmp";
/// Annulations gardées en mémoire.
const UNDO_MAX: usize = 200;

/// Adresse d'une carte dans l'onglet « Cartes ». `trail` : les cartes
/// ouvertes avant elle, pour revenir en arrière.
pub(crate) fn map_href(campaign: CampaignId, map: MapId, trail: &[MapId]) -> String {
    let mut href = format!("/mj/campagnes/{campaign}?onglet=cartes&carte={map}");
    if !trail.is_empty() {
        let ids: Vec<String> = trail.iter().map(ToString::to_string).collect();
        href.push_str("&depuis=");
        href.push_str(&ids.join(","));
    }
    href
}

fn maps_href(campaign: CampaignId) -> String {
    format!("/mj/campagnes/{campaign}?onglet=cartes")
}

pub(crate) fn tile_map(tiles: &[MapTile]) -> HashMap<(u8, u32, u32), AssetId> {
    tiles
        .iter()
        .map(|t| ((t.level, t.x, t.y), t.asset))
        .collect()
}

fn clamp_point(map: &GameMap, p: MapPoint) -> MapPoint {
    MapPoint(
        p.0.clamp(0.0, f64::from(map.width)),
        p.1.clamp(0.0, f64::from(map.height)),
    )
}

/// Le point de la grille le plus proche : intersection d'une grille carrée,
/// centre d'un hexagone.
fn snap_point(map: &GameMap, p: MapPoint) -> MapPoint {
    let size = f64::from(map.grid.size.max(1));
    let snapped = match map.grid.kind {
        GridKind::None => p,
        GridKind::Square => MapPoint((p.0 / size).round() * size, (p.1 / size).round() * size),
        GridKind::Hex => {
            let r = size / 2.0;
            let hh = 3f64.sqrt() * r;
            let step = 1.5 * r;
            let guess = ((p.0 - r) / step).floor() as i64;
            let mut best = p;
            let mut best_distance = f64::INFINITY;
            for col in guess.max(0)..=(guess + 1).max(0) {
                let shift = if col % 2 == 1 { hh / 2.0 } else { 0.0 };
                let row = ((p.1 - hh / 2.0 - shift) / hh).round().max(0.0);
                let center = MapPoint(col as f64 * step + r, row * hh + hh / 2.0 + shift);
                let distance = (center.0 - p.0).hypot(center.1 - p.1);
                if distance < best_distance {
                    best = center;
                    best_distance = distance;
                }
            }
            best
        }
    };
    clamp_point(map, snapped)
}

/// « 12 », « 1,5 ».
fn decimal(value: f64) -> String {
    let text = format!("{value:.1}");
    text.strip_suffix(".0").unwrap_or(&text).replace('.', ",")
}

/// Distance entre deux points, dans l'unité de l'échelle s'il y en a une.
pub(crate) fn distance_text(map: &GameMap, a: MapPoint, b: MapPoint) -> String {
    let pixels = (b.0 - a.0).hypot(b.1 - a.1);
    let cells = pixels / f64::from(map.grid.size.max(1));
    match map.scale.distance {
        Some(distance) => {
            let value = cells * distance.hundredths() as f64 / 100.0;
            format!("{} {}", decimal(value), map.scale.unit)
                .trim_end()
                .to_owned()
        }
        None if map.grid.kind != GridKind::None => format!("{} cases", decimal(cells)),
        None => format!("{} px", pixels.round()),
    }
}

/// Taille par défaut d'un nouvel élément : plus grande sur une grande carte,
/// pour rester lisible quand elle est vue en entier.
fn default_size(map: &GameMap, kind: ElementKind) -> f64 {
    let factor = (f64::from(map.width.max(map.height)) / 2048.0).clamp(1.0, 8.0);
    (kind.default_size() * factor).round().min(ELEMENT_SIZE_MAX)
}

/// Retire les points posés deux fois au même endroit (double-clic).
fn dedupe(points: &[MapPoint], tolerance: f64) -> Vec<MapPoint> {
    let mut kept: Vec<MapPoint> = Vec::with_capacity(points.len());
    for p in points {
        if kept
            .last()
            .is_none_or(|last| (last.0 - p.0).hypot(last.1 - p.1) > tolerance)
        {
            kept.push(*p);
        }
    }
    kept
}

fn layer_drafts(layers: &[MapLayer]) -> Vec<LayerDraft> {
    layers
        .iter()
        .map(|l| LayerDraft {
            id: Some(l.id),
            kind: l.kind,
            name: l.name.clone(),
            visible: l.visible,
            locked: l.locked,
            shown_to_players: l.shown_to_players,
        })
        .collect()
}

/// Envoie une image de fond : sa taille d'abord, puis chaque tuile de
/// chaque niveau de détail, et enfin la fin de l'envoi.
async fn upload_background(
    campaign: CampaignId,
    map: MapId,
    bitmap: &ImageBitmap,
    progress: RwSignal<Option<(u32, u32)>>,
) -> Result<MapView, ClientError> {
    let (width, height) = (bitmap.width(), bitmap.height());
    if width < MAP_SIDE_MIN || height < MAP_SIDE_MIN {
        return Err(ClientError::message(format!(
            "Cette image est trop petite : {MAP_SIDE_MIN} pixels de côté au moins."
        )));
    }
    api::post::<_, MapView>(
        &routes::campaign_map_background(campaign, map),
        &BackgroundStart { width, height },
    )
    .await?;
    let levels = tile_levels(width, height);
    let total: u32 = (0..levels)
        .map(|level| {
            let (cols, rows) = tile_grid(width, height, level);
            cols * rows
        })
        .sum();
    let mut done = 0;
    progress.set(Some((0, total)));
    for level in 0..levels {
        let factor = f64::from(1u32 << level);
        let (cols, rows) = tile_grid(width, height, level);
        for y in 0..rows {
            for x in 0..cols {
                let Some((tw, th)) = tile_pixels(width, height, level, x, y) else {
                    continue;
                };
                let sx = f64::from(x * TILE_SIZE) * factor;
                let sy = f64::from(y * TILE_SIZE) * factor;
                let source = Rect {
                    x: sx,
                    y: sy,
                    width: (f64::from(tw) * factor).min(f64::from(width) - sx),
                    height: (f64::from(th) * factor).min(f64::from(height) - sy),
                };
                let blob = map_canvas::tile_blob(bitmap, source, tw, th)
                    .await
                    .ok_or_else(|| {
                        ClientError::message("Le navigateur n'a pas pu découper l'image.")
                    })?;
                api::put_blob(
                    &routes::campaign_map_tile(campaign, map, level, x, y),
                    &blob,
                )
                .await?;
                done += 1;
                progress.set(Some((done, total)));
            }
        }
    }
    api::post(
        &routes::campaign_map_background_finish(campaign, map),
        &Empty {},
    )
    .await
}

async fn open_image(file: &web_sys::File) -> Result<ImageBitmap, ClientError> {
    map_canvas::image_open(file, MAP_SIDE_MAX)
        .await
        .ok_or_else(|| ClientError::message("Cette image est illisible par le navigateur."))
}

// --------------------------------------------------------------------------
// Onglet « Cartes »
// --------------------------------------------------------------------------

/// Onglet « Cartes » de la campagne, côté MJ.
#[component]
pub fn MapsPanel(
    campaign: CampaignId,
    /// Faux tant que l'onglet n'est pas affiché.
    #[prop(into)]
    active: Signal<bool>,
) -> impl IntoView {
    let auth = use_auth();
    let query = use_query_map();
    let world = RwSignal::new(None::<WorldView>);
    let characters = RwSignal::new(Vec::<GmCharacter>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let creating = RwSignal::new(false);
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
            if let Ok(list) =
                api::get::<Vec<GmCharacter>>(&routes::campaign_characters(campaign)).await
            {
                characters.set(list);
            }
        });
    });

    let list = move || {
        let maps = world.with(|w| w.as_ref().map(|w| (w.maps.clone(), w.locations.clone())));
        let Some((maps, locations)) = maps else {
            return view! { <Loading /> }.into_any();
        };
        let count = maps.len();
        let cards = maps
            .into_iter()
            .map(|map| {
                let place = map.location.map(|id| path_of(&locations, id));
                let state = match map.background {
                    BackgroundState::None => "Carte vierge",
                    BackgroundState::Uploading => "Envoi du fond interrompu",
                    BackgroundState::Ready => "Image de fond",
                };
                view! {
                    <li>
                        <a class="map-card" href=map_href(campaign, map.id, &[])>
                            <span class="map-card-name">{map.name.clone()}</span>
                            <span class="map-card-meta">
                                {format!("{} × {} px · {state}", map.width, map.height)}
                            </span>
                            {place.map(|p| view! { <span class="map-card-meta">{p}</span> })}
                            <span class="map-card-badges">
                                {map.shown_to_players.then(|| view! {
                                    <span class="tree-badge">"montrée aux joueurs"</span>
                                })}
                                {map.fog.then(|| view! {
                                    <span class="chip">"brouillard"</span>
                                })}
                            </span>
                        </a>
                    </li>
                }
            })
            .collect_view();
        view! {
            <div class="panel">
                <div class="panel-heading">
                    <h2>"Cartes"</h2>
                    <button
                        type="button"
                        class="button"
                        disabled={move || count >= MAPS_MAX}
                        on:click=move |_| creating.set(true)
                    >
                        "Nouvelle carte"
                    </button>
                </div>
                {(count == 0).then(|| view! {
                    <p class="muted">
                        "Aucune carte pour l'instant. Partez d'une carte vierge ou importez une "
                        "image (jusqu'à 16 384 pixels de côté) : elle sera découpée en tuiles."
                    </p>
                })}
                <ul class="map-cards">{cards}</ul>
            </div>
        }
        .into_any()
    };

    view! {
        <section class="maps-tab">
            {move || failure.get().map(|error| view! { <ErrorNotice error /> })}
            {move || match current.get() {
                Some(id) => view! {
                    <MapEditor
                        campaign=campaign
                        id=id
                        world=world
                        characters=characters
                        trail=trail
                        active=active
                    />
                }
                .into_any(),
                None => view! {
                    <div class="maps-home">
                        {list}
                        {move || creating.get().then(|| view! {
                            <NewMapForm campaign=campaign world=world creating=creating />
                        })}
                    </div>
                }
                .into_any(),
            }}
        </section>
    }
}

/// Création d'une carte : vierge, ou depuis une image de l'appareil.
#[component]
fn NewMapForm(
    campaign: CampaignId,
    world: RwSignal<Option<WorldView>>,
    creating: RwSignal<bool>,
) -> impl IntoView {
    let auth = use_auth();
    let navigate = use_navigate();
    let name = RwSignal::new(String::new());
    let location = RwSignal::new(None::<LocationId>);
    let from_image = RwSignal::new(false);
    let width = RwSignal::new("2048".to_owned());
    let height = RwSignal::new("1536".to_owned());
    let color = RwSignal::new(jdr_core::maps::DEFAULT_BACKGROUND.to_owned());
    let file = StoredValue::new_local(None::<web_sys::File>);
    let file_name = RwSignal::new(None::<String>);
    let progress = RwSignal::new(None::<(u32, u32)>);
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);

    let submit = move |ev: SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        let navigate = navigate.clone();
        let image = file.get_value();
        let image_mode = from_image.get_untracked();
        if image_mode && image.is_none() {
            failure.set(Some(ClientError::message("Choisissez d'abord une image.")));
            return;
        }
        let parse = |value: String| value.trim().parse::<u32>().unwrap_or(0);
        let mut draft = MapDraft::new(
            &name.get_untracked(),
            parse(width.get_untracked()),
            parse(height.get_untracked()),
        );
        draft.location = location.get_untracked();
        draft.background_color = color.get_untracked();
        busy.set(true);
        failure.set(None);
        errors.set(Vec::new());
        spawn_local(async move {
            let result: Result<MapId, ClientError> = async {
                let bitmap = match &image {
                    Some(file) if image_mode => {
                        let bitmap = open_image(file).await?;
                        draft.width = bitmap.width().max(MAP_SIDE_MIN);
                        draft.height = bitmap.height().max(MAP_SIDE_MIN);
                        Some(bitmap)
                    }
                    _ => None,
                };
                let view: MapView = api::post(&routes::campaign_maps(campaign), &draft).await?;
                let id = view.map.id;
                world.update(|w| {
                    if let Some(w) = w {
                        w.maps.push(view.map.clone());
                    }
                });
                if let Some(bitmap) = bitmap {
                    let uploaded = upload_background(campaign, id, &bitmap, progress).await;
                    bitmap.close();
                    let view = uploaded?;
                    world.update(|w| {
                        if let Some(m) = w
                            .as_mut()
                            .and_then(|w| w.maps.iter_mut().find(|m| m.id == id))
                        {
                            *m = view.map;
                        }
                    });
                }
                Ok(id)
            }
            .await;
            busy.set(false);
            progress.set(None);
            match result {
                Ok(id) => {
                    creating.set(false);
                    navigate(&map_href(campaign, id, &[]), Default::default());
                }
                Err(error) => {
                    auth.handle(&error);
                    errors.set(error.fields.clone());
                    failure.set(Some(error));
                }
            }
        });
    };

    let locations = move || {
        world.with(|w| {
            w.as_ref()
                .map(|w| {
                    w.locations
                        .iter()
                        .map(|l| (l.id, path_of(&w.locations, l.id)))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    };

    view! {
        <form class="panel form" on:submit=submit novalidate>
            <h2>"Nouvelle carte"</h2>
            {move || failure.get().map(|error| view! { <ErrorNotice error /> })}
            <label class="field">
                <span class="field-label">"Nom"</span>
                <input
                    class="input"
                    name="name"
                    prop:value=move || name.get()
                    on:input=move |ev| name.set(event_target_value(&ev))
                />
                {move || error_on(errors, "name".into()).map(|m| view! { <span class="field-error">{m}</span> })}
            </label>
            <label class="field">
                <span class="field-label">"Lieu représenté"</span>
                <select
                    class="input"
                    name="location"
                    on:change=move |ev| location.set(event_target_value(&ev).parse().ok())
                >
                    <option value="">"— Aucun —"</option>
                    {move || locations()
                        .into_iter()
                        .map(|(id, path)| view! { <option value=id.to_string()>{path}</option> })
                        .collect_view()}
                </select>
            </label>
            <fieldset class="choices">
                <legend>"Départ"</legend>
                <label class="choice">
                    <input
                        type="radio"
                        name="source"
                        prop:checked=move || !from_image.get()
                        on:change=move |_| from_image.set(false)
                    />
                    <span class="choice-text">"Carte vierge"</span>
                </label>
                <label class="choice">
                    <input
                        type="radio"
                        name="source"
                        prop:checked=move || from_image.get()
                        on:change=move |_| from_image.set(true)
                    />
                    <span class="choice-text">
                        "Importer une image"
                        <span class="choice-hint">
                            "La carte prend ses dimensions (réduite au-delà de 16 384 pixels)."
                        </span>
                    </span>
                </label>
            </fieldset>
            <div class="form-row" hidden=move || from_image.get()>
                <label class="field">
                    <span class="field-label">"Largeur (px)"</span>
                    <input
                        class="input"
                        type="number"
                        min=MAP_SIDE_MIN
                        max=MAP_SIDE_MAX
                        prop:value=move || width.get()
                        on:input=move |ev| width.set(event_target_value(&ev))
                    />
                    {move || error_on(errors, "width".into()).map(|m| view! { <span class="field-error">{m}</span> })}
                </label>
                <label class="field">
                    <span class="field-label">"Hauteur (px)"</span>
                    <input
                        class="input"
                        type="number"
                        min=MAP_SIDE_MIN
                        max=MAP_SIDE_MAX
                        prop:value=move || height.get()
                        on:input=move |ev| height.set(event_target_value(&ev))
                    />
                    {move || error_on(errors, "height".into()).map(|m| view! { <span class="field-error">{m}</span> })}
                </label>
                <label class="field">
                    <span class="field-label">"Couleur du fond"</span>
                    <input
                        class="input input-color"
                        type="color"
                        prop:value=move || color.get()
                        on:input=move |ev| color.set(event_target_value(&ev))
                    />
                </label>
            </div>
            <div class="field" hidden=move || !from_image.get()>
                <FilePicker
                    label="Choisir l'image…"
                    accept=IMAGE_ACCEPT.to_owned()
                    on_pick=move |picked: web_sys::File| {
                        file_name.set(Some(picked.name()));
                        file.set_value(Some(picked));
                    }
                    busy=busy
                    class="button button-small file-button"
                />
                {move || file_name.get().map(|n| view! { <span class="field-hint">{n}</span> })}
            </div>
            {move || progress.get().map(|(done, total)| view! {
                <p class="field-hint" role="status">
                    {format!("Découpage et envoi du fond : {done} / {total} tuiles")}
                </p>
            })}
            <div class="form-actions">
                <button type="submit" class="button" disabled=move || busy.get()>
                    {move || if busy.get() { "Création…" } else { "Créer la carte" }}
                </button>
                <button
                    type="button"
                    class="button button-ghost"
                    disabled=move || busy.get()
                    on:click=move |_| creating.set(false)
                >
                    "Annuler"
                </button>
            </div>
        </form>
    }
}

// --------------------------------------------------------------------------
// Éditeur
// --------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FogTool {
    Rect,
    Ellipse,
    Polygon,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    Select,
    Pan,
    Ruler,
    Draw(ElementKind),
    Fog(FogTool),
}

impl Tool {
    fn cursor(self) -> &'static str {
        match self {
            Self::Select => "default",
            Self::Pan => "grab",
            _ => "crosshair",
        }
    }
}

/// Une action annulable sur les éléments.
#[derive(Debug, Clone)]
enum Op {
    Create(MapElement),
    Delete(MapElement),
    /// Avant, après.
    Update(MapElement, MapElement),
}

impl Op {
    /// Un élément recréé par une annulation reçoit un nouvel identifiant.
    fn remap(&mut self, old: MapElementId, new: MapElementId) {
        let elements: Vec<&mut MapElement> = match self {
            Self::Create(e) | Self::Delete(e) => vec![e],
            Self::Update(a, b) => vec![a, b],
        };
        for e in elements {
            if e.id == old {
                e.id = new;
            }
        }
    }
}

/// Geste en cours sur le canvas.
#[derive(Debug, Clone)]
enum Gesture {
    None,
    Pan {
        start: (f64, f64),
        origin: Viewport,
    },
    Pinch {
        distance: f64,
        middle: (f64, f64),
        origin: Viewport,
    },
    Move {
        original: MapElement,
        start: MapPoint,
    },
    Scale {
        original: MapElement,
        start: MapPoint,
    },
    Rotate {
        original: MapElement,
        start: MapPoint,
    },
    /// Tracé à main levée : un point de plus tous les quelques pixels.
    /// `from` : longueur du tracé avant ce geste, pour le retirer si le geste
    /// devient un pincement.
    Trace {
        last: (f64, f64),
        from: usize,
    },
    /// Élément ponctuel, posé au relâcher si le doigt n'a pas glissé : un
    /// pincement qui commence ne pose donc rien.
    Place {
        kind: ElementKind,
        at: MapPoint,
        screen: (f64, f64),
    },
    FogBox {
        start: MapPoint,
    },
    Ruler {
        start: MapPoint,
    },
}

/// L'état de l'éditeur, partagé par ses panneaux.
#[derive(Clone, Copy)]
struct Editor {
    campaign: CampaignId,
    id: MapId,
    auth: Auth,
    map: RwSignal<GameMap>,
    layers: RwSignal<Vec<MapLayer>>,
    elements: RwSignal<Vec<MapElement>>,
    tiles: RwSignal<HashMap<(u8, u32, u32), AssetId>>,
    fog: RwSignal<MapFog>,
    /// Change à chaque nouveau brouillard (son dessin est gardé).
    fog_version: RwSignal<u64>,
    players: RwSignal<Vec<PlayerName>>,
    view: RwSignal<Viewport>,
    tool: RwSignal<Tool>,
    selected: RwSignal<Option<MapElementId>>,
    sketch: RwSignal<Vec<MapPoint>>,
    hover: RwSignal<Option<MapPoint>>,
    overlay: RwSignal<Option<Overlay>>,
    undo: RwSignal<Vec<Op>>,
    redo: RwSignal<Vec<Op>>,
    /// Change quand les panneaux doivent relire l'état (chargement,
    /// annulation).
    revision: RwSignal<u32>,
    busy: RwSignal<bool>,
    failure: RwSignal<Option<ClientError>>,
    /// Confirmation d'un enregistrement (survit au rechargement des panneaux).
    notice: RwSignal<Option<&'static str>>,
    snap: RwSignal<bool>,
    /// Calque des nouveaux éléments ; `None` : selon leur nature.
    active_layer: RwSignal<Option<MapLayerId>>,
    /// Brouillard affiché et modifié : celui du groupe, ou d'un joueur.
    fog_target: RwSignal<Option<UserId>>,
    fog_action: RwSignal<FogAction>,
    /// Aperçu : la carte telle que la voient les joueurs.
    as_players: RwSignal<bool>,
}

impl Editor {
    fn new(campaign: CampaignId, auth: Auth, view: MapView) -> Self {
        Self {
            campaign,
            id: view.map.id,
            auth,
            map: RwSignal::new(view.map),
            layers: RwSignal::new(view.layers),
            elements: RwSignal::new(view.elements),
            tiles: RwSignal::new(tile_map(&view.tiles)),
            fog: RwSignal::new(view.fog),
            fog_version: RwSignal::new(1),
            players: RwSignal::new(view.players),
            view: RwSignal::new(Viewport::default()),
            tool: RwSignal::new(Tool::Select),
            selected: RwSignal::new(None),
            sketch: RwSignal::new(Vec::new()),
            hover: RwSignal::new(None),
            overlay: RwSignal::new(None),
            undo: RwSignal::new(Vec::new()),
            redo: RwSignal::new(Vec::new()),
            revision: RwSignal::new(0),
            busy: RwSignal::new(false),
            failure: RwSignal::new(None),
            notice: RwSignal::new(None),
            snap: RwSignal::new(false),
            active_layer: RwSignal::new(None),
            fog_target: RwSignal::new(None),
            fog_action: RwSignal::new(FogAction::Reveal),
            as_players: RwSignal::new(false),
        }
    }

    fn load(self, view: MapView) {
        self.map.set(view.map);
        self.layers.set(view.layers);
        self.elements.set(view.elements);
        self.tiles.set(tile_map(&view.tiles));
        self.fog.set(view.fog);
        self.fog_version.update(|v| *v += 1);
        self.players.set(view.players);
        if let Some(id) = self.selected.get_untracked()
            && self.element(id).is_none()
        {
            self.selected.set(None);
        }
        self.revision.update(|r| *r += 1);
    }

    fn fail(self, error: ClientError) {
        self.auth.handle(&error);
        self.failure.set(Some(error));
    }

    fn element(self, id: MapElementId) -> Option<MapElement> {
        self.elements
            .with_untracked(|list| list.iter().find(|e| e.id == id).cloned())
    }

    fn layer(self, id: MapLayerId) -> Option<MapLayer> {
        self.layers
            .with_untracked(|list| list.iter().find(|l| l.id == id).cloned())
    }

    /// Ses éléments se sélectionnent et se modifient.
    fn editable(self, layer: MapLayerId) -> bool {
        self.layer(layer)
            .is_some_and(|l| l.visible && !l.locked && l.kind != LayerKind::Fog)
    }

    fn fog_locked(self) -> bool {
        self.layers.with_untracked(|list| {
            list.iter()
                .any(|l| l.kind == LayerKind::Fog && (l.locked || !l.visible))
        })
    }

    /// Le brouillard affiché : ce qui est visible du groupe, ou du joueur
    /// choisi.
    fn mask_of(self, fog: &MapFog) -> FogMask {
        match self.fog_target.get_untracked() {
            None => fog.group.clone(),
            Some(player) => fog.visible_for(player),
        }
    }

    fn snapped(self, p: MapPoint) -> MapPoint {
        self.map.with_untracked(|map| {
            if self.snap.get_untracked() {
                snap_point(map, p)
            } else {
                clamp_point(map, p)
            }
        })
    }

    /// Range un élément dans la liste, à la fin de son calque s'il y entre.
    fn put_local(self, element: MapElement) {
        let ranks: HashMap<MapLayerId, usize> = self.layers.with_untracked(|list| {
            list.iter()
                .enumerate()
                .map(|(index, l)| (l.id, index))
                .collect()
        });
        let rank = |layer: MapLayerId| ranks.get(&layer).copied().unwrap_or(usize::MAX);
        self.elements.update(|list| {
            if let Some(slot) = list.iter_mut().find(|e| e.id == element.id) {
                if slot.layer == element.layer {
                    *slot = element;
                    return;
                }
                list.retain(|e| e.id != element.id);
            }
            let own = rank(element.layer);
            let at = list
                .iter()
                .rposition(|e| rank(e.layer) <= own)
                .map_or(0, |index| index + 1);
            list.insert(at, element);
        });
    }

    fn element_url(self, id: MapElementId) -> String {
        routes::campaign_map_element(self.campaign, self.id, id)
    }

    async fn create(self, draft: ElementDraft) -> Result<MapElement, ClientError> {
        let element: MapElement = api::post(
            &routes::campaign_map_elements(self.campaign, self.id),
            &draft,
        )
        .await?;
        self.put_local(element.clone());
        Ok(element)
    }

    async fn update(
        self,
        id: MapElementId,
        draft: ElementDraft,
    ) -> Result<MapElement, ClientError> {
        let element: MapElement = api::put(&self.element_url(id), &draft).await?;
        self.put_local(element.clone());
        Ok(element)
    }

    async fn remove(self, id: MapElementId) -> Result<MapElement, ClientError> {
        let element: MapElement = api::delete_returning(&self.element_url(id), &Empty {}).await?;
        self.elements.update(|list| list.retain(|e| e.id != id));
        if self.selected.get_untracked() == Some(id) {
            self.selected.set(None);
        }
        Ok(element)
    }

    fn record(self, op: Op) {
        self.undo.update(|list| {
            list.push(op);
            if list.len() > UNDO_MAX {
                list.remove(0);
            }
        });
        self.redo.update(Vec::clear);
    }

    fn remap(self, old: MapElementId, new: MapElementId) {
        for stack in [self.undo, self.redo] {
            stack.update(|list| list.iter_mut().for_each(|op| op.remap(old, new)));
        }
    }

    /// Annule (`back`) ou rétablit la dernière action.
    fn step(self, back: bool) {
        if self.busy.get_untracked() {
            return;
        }
        let (from, to) = if back {
            (self.undo, self.redo)
        } else {
            (self.redo, self.undo)
        };
        let Some(op) = from.try_update(Vec::pop).flatten() else {
            return;
        };
        self.busy.set(true);
        spawn_local(async move {
            let result = match (&op, back) {
                (Op::Create(e), true) | (Op::Delete(e), false) => {
                    self.remove(e.id).await.map(|_| op.clone())
                }
                (Op::Create(e), false) | (Op::Delete(e), true) => {
                    self.create(e.draft()).await.map(|new| {
                        self.remap(e.id, new.id);
                        let mut op = op.clone();
                        op.remap(e.id, new.id);
                        op
                    })
                }
                (Op::Update(before, _), true) => self
                    .update(before.id, before.draft())
                    .await
                    .map(|_| op.clone()),
                (Op::Update(_, after), false) => self
                    .update(after.id, after.draft())
                    .await
                    .map(|_| op.clone()),
            };
            match result {
                Ok(op) => {
                    to.update(|list| list.push(op));
                    self.failure.set(None);
                    self.revision.update(|r| *r += 1);
                }
                Err(error) => {
                    from.update(|list| list.push(op));
                    self.fail(error);
                }
            }
            self.busy.set(false);
        });
    }

    /// Calque où ranger un nouvel élément.
    fn target_layer(self, kind: ElementKind) -> Result<MapLayerId, ClientError> {
        if let Some(id) = self.active_layer.get_untracked() {
            return match self.layer(id) {
                Some(l) if !l.locked && l.kind != LayerKind::Fog => Ok(id),
                _ => Err(ClientError::message(
                    "Le calque choisi est verrouillé : déverrouillez-le ou choisissez-en un autre.",
                )),
            };
        }
        self.layers.with_untracked(|list| {
            let usable = |l: &&MapLayer| !l.locked && l.kind != LayerKind::Fog;
            list.iter()
                .filter(usable)
                .find(|l| l.kind == kind.default_layer())
                .or_else(|| list.iter().rfind(usable))
                .map(|l| l.id)
                .ok_or_else(|| {
                    ClientError::message("Tous les calques sont verrouillés : déverrouillez-en un.")
                })
        })
    }

    /// Ajoute un élément dessiné.
    fn add(self, kind: ElementKind, points: Vec<MapPoint>) {
        if self.elements.with_untracked(Vec::len) >= ELEMENTS_MAX {
            self.failure.set(Some(ClientError::message(format!(
                "{ELEMENTS_MAX} éléments au plus par carte."
            ))));
            return;
        }
        let layer = match self.target_layer(kind) {
            Ok(layer) => layer,
            Err(error) => {
                self.failure.set(Some(error));
                return;
            }
        };
        let mut draft = ElementDraft::new(layer, kind, points);
        draft.size = Some(self.map.with_untracked(|map| default_size(map, kind)));
        if kind == ElementKind::Label {
            draft.label = "Texte".into();
        }
        spawn_local(async move {
            match self.create(draft).await {
                Ok(element) => {
                    self.failure.set(None);
                    self.selected.set(Some(element.id));
                    self.record(Op::Create(element));
                }
                Err(error) => self.fail(error),
            }
        });
    }

    /// Enregistre la géométrie d'un élément après un geste.
    fn commit(self, original: MapElement) {
        let Some(current) = self.element(original.id) else {
            return;
        };
        if current == original {
            return;
        }
        spawn_local(async move {
            match self.update(original.id, current.draft()).await {
                Ok(saved) => {
                    self.failure.set(None);
                    self.record(Op::Update(original, saved));
                }
                Err(error) => {
                    self.put_local(original);
                    self.fail(error);
                }
            }
        });
    }

    fn delete_selected(self) {
        let Some(id) = self.selected.get_untracked() else {
            return;
        };
        spawn_local(async move {
            match self.remove(id).await {
                Ok(element) => {
                    self.failure.set(None);
                    self.record(Op::Delete(element));
                }
                Err(error) => self.fail(error),
            }
        });
    }

    fn change_fog(self, action: FogAction, shape: FogShape) {
        if self.fog_locked() {
            self.failure.set(Some(ClientError::message(
                "Le calque du brouillard est verrouillé ou masqué.",
            )));
            return;
        }
        let audience = match self.fog_target.get_untracked() {
            None => FogAudience::Group,
            Some(player) => FogAudience::Player { player },
        };
        let change = FogChange {
            audience,
            action,
            shape,
        };
        spawn_local(async move {
            match api::post::<_, MapFog>(&routes::campaign_map_fog(self.campaign, self.id), &change)
                .await
            {
                Ok(fog) => {
                    self.failure.set(None);
                    self.fog.set(fog);
                    self.fog_version.update(|v| *v += 1);
                }
                Err(error) => self.fail(error),
            }
        });
    }

    fn clear_sketch(self) {
        if self.sketch.with_untracked(|s| !s.is_empty()) {
            self.sketch.set(Vec::new());
        }
        if self.hover.with_untracked(Option::is_some) {
            self.hover.set(None);
        }
    }

    fn finish_sketch(self) {
        let zoom = self.view.get_untracked().zoom;
        let points = dedupe(&self.sketch.get_untracked(), 3.0 / zoom);
        match self.tool.get_untracked() {
            Tool::Draw(kind) => {
                let needed = if kind.shape() == Shape::Area { 3 } else { 2 };
                if points.len() < needed {
                    self.failure.set(Some(ClientError::message(format!(
                        "Posez au moins {needed} points."
                    ))));
                    return;
                }
                self.clear_sketch();
                self.add(kind, points);
            }
            Tool::Fog(FogTool::Polygon) => {
                if points.len() < 3 {
                    self.failure
                        .set(Some(ClientError::message("Posez au moins 3 points.")));
                    return;
                }
                self.clear_sketch();
                self.change_fog(
                    self.fog_action.get_untracked(),
                    FogShape::Polygon { points },
                );
            }
            _ => self.clear_sketch(),
        }
    }

    fn set_tool(self, tool: Tool) {
        self.clear_sketch();
        if self.overlay.with_untracked(Option::is_some) {
            self.overlay.set(None);
        }
        self.tool.set(tool);
    }

    /// L'élément modifiable le plus haut sous le point.
    fn hit(self, p: MapPoint, tolerance: f64) -> Option<MapElement> {
        let editable: Vec<MapLayerId> = self.layers.with_untracked(|list| {
            list.iter()
                .filter(|l| l.visible && !l.locked && l.kind != LayerKind::Fog)
                .map(|l| l.id)
                .collect()
        });
        self.elements.with_untracked(|list| {
            list.iter()
                .rev()
                .find(|e| editable.contains(&e.layer) && e.hit(p.0, p.1, tolerance))
                .cloned()
        })
    }

    /// `reach` : distance de prise des poignées, en pixels d'écran (plus
    /// grande au doigt qu'à la souris).
    fn press_select(
        self,
        screen: (f64, f64),
        p: MapPoint,
        view: Viewport,
        reach: f64,
        tolerance: f64,
    ) -> Gesture {
        if let Some(id) = self.selected.get_untracked()
            && let Some(e) = self.element(id)
            && self.editable(e.layer)
        {
            let (grow, turn) = map_canvas::handles(&e, &view);
            let near = |h: (f64, f64)| (h.0 - screen.0).hypot(h.1 - screen.1) <= reach;
            if near(grow) {
                return Gesture::Scale {
                    original: e,
                    start: p,
                };
            }
            if near(turn) {
                return Gesture::Rotate {
                    original: e,
                    start: p,
                };
            }
        }
        match self.hit(p, tolerance / view.zoom) {
            Some(e) => {
                if self.selected.get_untracked() != Some(e.id) {
                    self.selected.set(Some(e.id));
                }
                Gesture::Move {
                    original: e,
                    start: p,
                }
            }
            None => {
                if self.selected.get_untracked().is_some() {
                    self.selected.set(None);
                }
                Gesture::Pan {
                    start: screen,
                    origin: view,
                }
            }
        }
    }

    fn moved_element(self, original: &MapElement, start: MapPoint, now: MapPoint) -> MapElement {
        let mut e = original.clone();
        self.map.with_untracked(|map| {
            let (mut dx, mut dy) = (now.0 - start.0, now.1 - start.1);
            if self.snap.get_untracked() && map.grid.kind != GridKind::None {
                let first = original.points[0];
                let target = snap_point(map, MapPoint(first.0 + dx, first.1 + dy));
                dx = target.0 - first.0;
                dy = target.1 - first.1;
            }
            e.points = moved(&original.points, dx, dy, map.width, map.height);
        });
        e
    }

    fn scaled_element(
        self,
        original: &MapElement,
        start: MapPoint,
        now: MapPoint,
        uniform: bool,
    ) -> MapElement {
        let mut e = original.clone();
        self.map.with_untracked(|map| match e.kind.shape() {
            Shape::Point => {
                let c = original.points[0];
                let before = (start.0 - c.0).hypot(start.1 - c.1).max(1.0);
                let after = (now.0 - c.0).hypot(now.1 - c.1);
                e.size = ((original.size * after / before) * 10.0).round() / 10.0;
                e.size = e.size.clamp(1.0, ELEMENT_SIZE_MAX);
            }
            Shape::Line | Shape::Area => {
                let b = Rect::around(&original.points);
                let ratio = |now: f64, start: f64, origin: f64, side: f64| {
                    if side < 0.5 {
                        1.0
                    } else {
                        ((now - origin) / (start - origin).max(0.5)).max(0.02)
                    }
                };
                let mut sx = ratio(now.0, start.0, b.x, b.width);
                let mut sy = ratio(now.1, start.1, b.y, b.height);
                if uniform {
                    let s = sx.max(sy);
                    sx = s;
                    sy = s;
                }
                e.points = scaled(
                    &original.points,
                    MapPoint(b.x, b.y),
                    sx,
                    sy,
                    map.width,
                    map.height,
                );
            }
        });
        e
    }

    fn rotated_element(
        self,
        original: &MapElement,
        start: MapPoint,
        now: MapPoint,
        steps: bool,
        magnet: bool,
    ) -> MapElement {
        let mut e = original.clone();
        let center = if e.kind.shape() == Shape::Point {
            original.points[0]
        } else {
            Rect::around(&original.points).center()
        };
        let angle = |p: MapPoint| (p.1 - center.1).atan2(p.0 - center.0);
        let mut degrees = (angle(now) - angle(start)).to_degrees();
        let nearest = (degrees / 15.0).round() * 15.0;
        // Pas de Maj au doigt : la rotation s'aimante près de chaque 15°.
        if steps || (magnet && (degrees - nearest).abs() <= ROTATION_MAGNET) {
            degrees = nearest;
        }
        self.map.with_untracked(|map| {
            if e.kind.shape() == Shape::Point {
                e.rotation =
                    ((original.rotation + degrees).rem_euclid(360.0) * 10.0).round() / 10.0;
            } else {
                e.points = rotated(&original.points, center, degrees, map.width, map.height);
            }
        });
        e
    }
}

/// Une carte ouverte : chargée, puis éditée.
#[component]
fn MapEditor(
    campaign: CampaignId,
    id: MapId,
    world: RwSignal<Option<WorldView>>,
    characters: RwSignal<Vec<GmCharacter>>,
    trail: Memo<Vec<MapId>>,
    active: Signal<bool>,
) -> impl IntoView {
    let auth = use_auth();
    let loaded = RwSignal::new(None::<Result<MapView, ClientError>>);
    spawn_local(async move {
        let result = api::get::<MapView>(&routes::campaign_map(campaign, id)).await;
        if let Err(error) = &result {
            auth.handle(error);
        }
        loaded.set(Some(result));
    });
    view! {
        {move || match loaded.get() {
            None => view! { <Loading /> }.into_any(),
            Some(Err(error)) => view! {
                <div class="panel">
                    <a class="back-link" href=maps_href(campaign)>"← Toutes les cartes"</a>
                    <ErrorNotice error />
                </div>
            }
            .into_any(),
            Some(Ok(view)) => {
                let editor = Editor::new(campaign, auth, view);
                view! {
                    <EditorBody
                        ed=editor
                        world=world
                        characters=characters
                        trail=trail
                        active=active
                    />
                }
                .into_any()
            }
        }}
    }
}

/// Tolérance de sélection d'un élément, en pixels d'écran.
const MOUSE_TOLERANCE: f64 = 6.0;
const TOUCH_TOLERANCE: f64 = 16.0;
/// Un doigt qui glisse de plus que cela ne pose pas d'élément.
const PLACE_SLOP: f64 = 24.0;
/// Au doigt, la rotation s'aimante à moins de tant de degrés d'un multiple
/// de 15°.
const ROTATION_MAGNET: f64 = 4.0;

/// L'appareil se pilote-t-il d'abord au doigt (téléphone, tablette) ?
fn coarse_pointer() -> bool {
    web_sys::window()
        .and_then(|w| w.match_media("(pointer: coarse)").ok().flatten())
        .is_some_and(|m| m.matches())
}

/// La consigne sous la carte, selon l'outil et la façon de pointer.
fn hint_text(tool: Tool, sketching: bool, touch: bool) -> String {
    let (tap, taps) = if touch {
        ("Touchez", "touchez")
    } else {
        ("Cliquez", "cliquez")
    };
    match tool {
        Tool::Select if touch => "Touchez un élément pour le choisir, faites-le glisser pour le \
            déplacer ; poignée carrée : taille, ronde : rotation (aimantée tous les 15°). \
            Deux doigts : zoomer et se déplacer. Élément lié : sa carte s'ouvre depuis sa fiche."
            .into(),
        Tool::Select => "Cliquez un élément pour le choisir, faites-le glisser pour le \
            déplacer ; poignée carrée : taille, ronde : rotation (Maj : par 15°). Double-clic \
            sur un élément lié : ouvrir sa carte."
            .into(),
        Tool::Pan if touch => {
            "Faites glisser pour vous déplacer ; pincez à deux doigts pour zoomer.".into()
        }
        Tool::Pan => "Faites glisser pour vous déplacer ; molette ou pincement pour zoomer.".into(),
        Tool::Ruler => "Faites glisser pour mesurer une distance.".into(),
        Tool::Draw(kind) if kind.shape() == Shape::Point => {
            let action = if touch {
                "touchez la carte"
            } else {
                "cliquez sur la carte"
            };
            format!("{} : {action} pour le poser.", kind.label())
        }
        Tool::Draw(_) | Tool::Fog(FogTool::Polygon) => {
            let name = match tool {
                Tool::Draw(kind) => format!("{} : ", kind.label()),
                _ => String::new(),
            };
            let text = match (sketching, touch) {
                (true, true) => "touchez pour ajouter un point, glissez pour tracer à main \
                    levée, puis « Terminer »."
                    .to_owned(),
                (true, false) => "cliquez pour ajouter un point, glissez pour tracer à main \
                    levée. Entrée ou double-clic : terminer · Retour arrière : retirer le \
                    dernier point · Échap : annuler."
                    .to_owned(),
                (false, _) => format!(
                    "{} pour poser le premier point, ou glissez pour tracer à main levée.",
                    if name.is_empty() { tap } else { taps }
                ),
            };
            if name.is_empty() {
                let mut chars = text.chars();
                chars
                    .next()
                    .map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
            } else {
                name + &text
            }
        }
        Tool::Fog(_) => "Faites glisser pour couvrir une zone.".into(),
    }
}

pub(crate) fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

pub(crate) fn middle(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
}

#[component]
fn EditorBody(
    ed: Editor,
    world: RwSignal<Option<WorldView>>,
    characters: RwSignal<Vec<GmCharacter>>,
    trail: Memo<Vec<MapId>>,
    active: Signal<bool>,
) -> impl IntoView {
    let navigate = use_navigate();
    let canvas_ref = NodeRef::<leptos::html::Canvas>::new();
    let renderer = StoredValue::new_local(Renderer::default());
    let images = StoredValue::new_local(Images::default());
    let tick = RwSignal::new(0u32);
    let fitted = StoredValue::new(false);
    let pending = StoredValue::new(false);
    let draw_ms = RwSignal::new(0.0f64);
    let cursor = RwSignal::new(None::<MapPoint>);
    let gesture = StoredValue::new(Gesture::None);
    let pointers = StoredValue::new(Vec::<(i32, (f64, f64))>::new());
    let full = RwSignal::new(false);
    // Saisie au doigt (ou au stylet) : consignes et tolérances adaptées.
    let touch = RwSignal::new(coarse_pointer());

    // Le dessin, au plus une fois par image affichée.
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
        if !fitted.get_value() {
            let fit = ed
                .map
                .with_untracked(|m| Viewport::fit(f64::from(m.width), f64::from(m.height), w, h));
            ed.view.update_untracked(|v| *v = fit);
            fitted.set_value(true);
        }
        let view = ed.view.get_untracked();
        let as_players = ed.as_players.get_untracked();
        let tool = ed.tool.get_untracked();
        let hover = ed.hover.get_untracked();
        let selected = ed.selected.get_untracked();
        let overlay = ed.overlay.get_untracked();
        let target = ed.fog_target.get_untracked();
        let target_rank = target
            .and_then(|t| {
                ed.players
                    .with_untracked(|list| list.iter().position(|p| p.id == t))
            })
            .map_or(0, |index| index as u64 + 1);
        let fog_key =
            (ed.fog_version.get_untracked() << 24) | (target_rank << 1) | u64::from(as_players);
        let on_load: Rc<dyn Fn()> = Rc::new(move || {
            let _ = tick.try_update(|n| *n = n.wrapping_add(1));
        });
        let ms = ed.map.with_untracked(|map| {
            ed.layers.with_untracked(|layers| {
                ed.elements.with_untracked(|elements| {
                    ed.tiles.with_untracked(|tiles| {
                        ed.fog.with_untracked(|fog| {
                            ed.sketch.with_untracked(|sketch| {
                                let fog_layer = layers.iter().find(|l| l.kind == LayerKind::Fog);
                                let mask = (map.fog
                                    && (as_players || fog_layer.is_some_and(|l| l.visible)))
                                .then(|| ed.mask_of(fog));
                                let by_id: HashMap<MapLayerId, &MapLayer> =
                                    layers.iter().map(|l| (l.id, l)).collect();
                                let shown = elements
                                    .iter()
                                    .filter(|e| {
                                        let Some(layer) = by_id.get(&e.layer) else {
                                            return false;
                                        };
                                        if as_players {
                                            layer.shown_to_players
                                                && !e.secret
                                                && mask.as_ref().is_none_or(|m| {
                                                    m.touches(&fog.grid, &e.bounds())
                                                })
                                        } else {
                                            layer.visible
                                        }
                                    })
                                    .collect();
                                let closed = match tool {
                                    Tool::Draw(kind) => kind.shape() == Shape::Area,
                                    Tool::Fog(_) => true,
                                    _ => false,
                                };
                                let color = match tool {
                                    Tool::Draw(kind) => kind.default_color(),
                                    _ => "#f0cf8a",
                                };
                                let scene = Scene {
                                    map,
                                    tiles,
                                    elements: shown,
                                    selected: if as_players { None } else { selected },
                                    sketch: (!sketch.is_empty()).then_some(Sketch {
                                        points: sketch,
                                        hover,
                                        closed,
                                        color,
                                    }),
                                    overlay,
                                    fog: mask.as_ref().map(|visible| FogLayer {
                                        grid: fog.grid,
                                        visible,
                                        version: fog_key,
                                        opaque: as_players,
                                    }),
                                };
                                renderer.with_value(|r| {
                                    images
                                        .with_value(|i| r.draw(&canvas, &scene, &view, i, &on_load))
                                })
                            })
                        })
                    })
                })
            })
        });
        draw_ms.set(ms);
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
        active.track();
        tick.track();
        ed.map.track();
        ed.layers.track();
        ed.elements.track();
        ed.tiles.track();
        ed.fog_version.track();
        ed.view.track();
        ed.selected.track();
        ed.sketch.track();
        ed.hover.track();
        ed.overlay.track();
        ed.fog_target.track();
        ed.as_players.track();
        ed.tool.track();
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
    let map_point = move |s: (f64, f64)| ed.view.get_untracked().to_map(s.0, s.1);
    let clamp = move |p: MapPoint| ed.map.with_untracked(|m| clamp_point(m, p));

    let open_target = {
        let navigate = navigate.clone();
        move |target: MapId| {
            let mut path = trail.get_untracked();
            path.push(ed.id);
            navigate(&map_href(ed.campaign, target, &path), Default::default());
        }
    };

    let pointer_down = move |ev: PointerEvent| {
        let Some(canvas) = canvas_ref.get_untracked() else {
            return;
        };
        // Sans défilement : le toucher ne doit pas faire sauter la page.
        let options = web_sys::FocusOptions::new();
        options.set_prevent_scroll(true);
        let _ = canvas.focus_with_options(&options);
        let _ = canvas.set_pointer_capture(ev.pointer_id());
        ev.prevent_default();
        let fingers = ev.pointer_type() != "mouse";
        if touch.get_untracked() != fingers {
            touch.set(fingers);
        }
        let s = local(ev.client_x(), ev.client_y());
        let id = ev.pointer_id();
        pointers.update_value(|list| {
            list.retain(|(p, _)| *p != id);
            list.push((id, s));
        });
        let view = ed.view.get_untracked();
        if let Some((a, b)) = two_pointers() {
            // Deux doigts : zoom et déplacement ; le geste du premier doigt
            // est défait (élément remis en place, point de tracé retiré).
            match gesture.get_value() {
                Gesture::Move { original, .. }
                | Gesture::Scale { original, .. }
                | Gesture::Rotate { original, .. } => ed.put_local(original),
                Gesture::Trace { from, .. } => {
                    ed.sketch.update(|list| list.truncate(from));
                    ed.hover.set(None);
                }
                Gesture::FogBox { .. } | Gesture::Ruler { .. } => ed.overlay.set(None),
                _ => {}
            }
            gesture.set_value(Gesture::Pinch {
                distance: distance(a, b).max(1.0),
                middle: middle(a, b),
                origin: view,
            });
            return;
        }
        if ev.button() == 1 || ev.button() == 2 {
            gesture.set_value(Gesture::Pan {
                start: s,
                origin: view,
            });
            return;
        }
        if ev.button() != 0 {
            return;
        }
        let p = clamp(view.to_map(s.0, s.1));
        let mut tool = ed.tool.get_untracked();
        if tool != Tool::Ruler && ed.overlay.with_untracked(Option::is_some) {
            ed.overlay.set(None);
        }
        if ed.as_players.get_untracked() && matches!(tool, Tool::Select | Tool::Draw(_)) {
            tool = Tool::Pan;
        }
        let next = match tool {
            Tool::Pan => Gesture::Pan {
                start: s,
                origin: view,
            },
            Tool::Select => {
                let (reach, tolerance) = if fingers {
                    (HANDLE * 2.6, TOUCH_TOLERANCE)
                } else {
                    (HANDLE * 1.6, MOUSE_TOLERANCE)
                };
                ed.press_select(s, p, view, reach, tolerance)
            }
            Tool::Draw(kind) if kind.shape() == Shape::Point => Gesture::Place {
                kind,
                at: ed.snapped(p),
                screen: s,
            },
            Tool::Draw(_) => {
                let from = ed.sketch.with_untracked(Vec::len);
                ed.sketch.update(|list| list.push(ed.snapped(p)));
                Gesture::Trace { last: s, from }
            }
            Tool::Fog(FogTool::Polygon) => {
                let from = ed.sketch.with_untracked(Vec::len);
                ed.sketch.update(|list| list.push(p));
                Gesture::Trace { last: s, from }
            }
            Tool::Fog(_) => Gesture::FogBox { start: p },
            Tool::Ruler => Gesture::Ruler {
                start: ed.snapped(p),
            },
        };
        gesture.set_value(next);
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
        let p = map_point(s);
        cursor.set(Some(p));
        if ed.sketch.with_untracked(|list| !list.is_empty()) {
            let snapped = match ed.tool.get_untracked() {
                Tool::Draw(_) => ed.snapped(p),
                _ => clamp(p),
            };
            ed.hover.set(Some(snapped));
        }
        if !tracked {
            return;
        }
        match gesture.get_value() {
            Gesture::None | Gesture::Place { .. } => {}
            Gesture::Pan { start, origin } => ed.view.set(Viewport {
                ox: origin.ox - (s.0 - start.0) / origin.zoom,
                oy: origin.oy - (s.1 - start.1) / origin.zoom,
                zoom: origin.zoom,
            }),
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
                    ed.view.set(v);
                }
            }
            Gesture::Move { original, start } => {
                ed.put_local(ed.moved_element(&original, start, clamp(p)));
            }
            Gesture::Scale { original, start } => {
                ed.put_local(ed.scaled_element(&original, start, clamp(p), ev.shift_key()));
            }
            Gesture::Rotate { original, start } => {
                let magnet = ev.pointer_type() != "mouse";
                ed.put_local(ed.rotated_element(&original, start, p, ev.shift_key(), magnet));
            }
            Gesture::Trace { last, from } => {
                if distance(s, last) >= 12.0 {
                    let point = match ed.tool.get_untracked() {
                        Tool::Draw(_) => ed.snapped(p),
                        _ => clamp(p),
                    };
                    ed.sketch.update(|list| list.push(point));
                    gesture.set_value(Gesture::Trace { last: s, from });
                }
            }
            Gesture::FogBox { start } => {
                let end = clamp(p);
                let rect = Rect::around(&[start, end]);
                let overlay = match ed.tool.get_untracked() {
                    Tool::Fog(FogTool::Ellipse) => {
                        Overlay::Ellipse(rect.center(), rect.width / 2.0, rect.height / 2.0)
                    }
                    _ => Overlay::Rect(rect),
                };
                ed.overlay.set(Some(overlay));
            }
            Gesture::Ruler { start } => {
                let end = ed.snapped(p);
                let text = ed.map.with_untracked(|m| distance_text(m, start, end));
                ed.overlay.set(Some(Overlay::Ruler(start, end, text)));
            }
        }
    };

    let pointer_up = move |ev: PointerEvent| {
        let id = ev.pointer_id();
        pointers.update_value(|list| list.retain(|(p, _)| *p != id));
        let current = gesture.get_value();
        gesture.set_value(Gesture::None);
        match current {
            Gesture::Move { original, .. }
            | Gesture::Scale { original, .. }
            | Gesture::Rotate { original, .. } => ed.commit(original),
            Gesture::Place { kind, at, screen } => {
                let now = local(ev.client_x(), ev.client_y());
                if ev.type_() == "pointerup" && distance(now, screen) <= PLACE_SLOP {
                    ed.add(kind, vec![at]);
                }
            }
            Gesture::FogBox { start } => {
                let end = clamp(map_point(local(ev.client_x(), ev.client_y())));
                ed.overlay.set(None);
                let rect = Rect::around(&[start, end]);
                let zoom = ed.view.get_untracked().zoom;
                if rect.width * zoom >= 3.0 && rect.height * zoom >= 3.0 {
                    let shape = match ed.tool.get_untracked() {
                        Tool::Fog(FogTool::Ellipse) => {
                            let c = rect.center();
                            FogShape::Ellipse {
                                cx: c.0,
                                cy: c.1,
                                rx: rect.width / 2.0,
                                ry: rect.height / 2.0,
                            }
                        }
                        _ => FogShape::Rect {
                            x: rect.x,
                            y: rect.y,
                            width: rect.width,
                            height: rect.height,
                        },
                    };
                    ed.change_fog(ed.fog_action.get_untracked(), shape);
                }
            }
            _ => {}
        }
    };

    let double_click = {
        let open_target = open_target.clone();
        move |ev: MouseEvent| {
            if ed.sketch.with_untracked(|list| !list.is_empty()) {
                ed.finish_sketch();
                return;
            }
            if ed.tool.get_untracked() != Tool::Select || ed.as_players.get_untracked() {
                return;
            }
            let view = ed.view.get_untracked();
            let p = map_point(local(ev.client_x(), ev.client_y()));
            if let Some(target) = ed.hit(p, 6.0 / view.zoom).and_then(|e| e.target) {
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
        ed.view.update(|v| v.zoom_at(s.0, s.1, factor));
    };

    let key_down = move |ev: KeyboardEvent| {
        let key = ev.key();
        let ctrl = ev.ctrl_key() || ev.meta_key();
        let sketching = ed.sketch.with_untracked(|list| !list.is_empty());
        let handled = match key.as_str() {
            "Escape" => {
                if sketching {
                    ed.clear_sketch();
                } else if ed.selected.with_untracked(Option::is_some)
                    || ed.overlay.with_untracked(Option::is_some)
                {
                    ed.selected.set(None);
                    ed.overlay.set(None);
                } else if full.get_untracked() {
                    full.set(false);
                }
                true
            }
            "Enter" => {
                ed.finish_sketch();
                true
            }
            "Backspace" | "Delete" => {
                if sketching {
                    ed.sketch.update(|list| {
                        list.pop();
                    });
                } else {
                    ed.delete_selected();
                }
                true
            }
            "z" | "Z" if ctrl => {
                ed.step(!ev.shift_key());
                true
            }
            "y" | "Y" if ctrl => {
                ed.step(false);
                true
            }
            _ => false,
        };
        if handled {
            ev.prevent_default();
        }
    };

    let zoom_by = move |factor: f64| {
        if let Some(canvas) = canvas_ref.get_untracked() {
            let (w, h) = (
                f64::from(canvas.client_width()),
                f64::from(canvas.client_height()),
            );
            ed.view.update(|v| v.zoom_at(w / 2.0, h / 2.0, factor));
        }
    };
    let fit = move || {
        fitted.set_value(false);
        tick.update(|n| *n = n.wrapping_add(1));
    };

    let map_name = move || ed.map.with(|m| m.name.clone());
    let breadcrumb = move || {
        let path = trail.get();
        let names: HashMap<MapId, String> = world.with(|w| {
            w.as_ref()
                .map(|w| w.maps.iter().map(|m| (m.id, m.name.clone())).collect())
                .unwrap_or_default()
        });
        path.iter()
            .enumerate()
            .map(|(index, id)| {
                let name = names.get(id).cloned().unwrap_or_else(|| "Carte".into());
                view! {
                    <a href=map_href(ed.campaign, *id, &path[..index])>{name}</a>
                    <span aria-hidden="true">" › "</span>
                }
            })
            .collect_view()
    };
    let back = move || {
        let path = trail.get();
        match path.split_last() {
            Some((last, rest)) => (map_href(ed.campaign, *last, rest), "← Retour"),
            None => (maps_href(ed.campaign), "← Toutes les cartes"),
        }
    };

    let tool_button = move |tool: Tool, symbol: &'static str, title: &'static str| {
        view! {
            <button
                type="button"
                class="tool-button"
                class:active=move || ed.tool.get() == tool
                title=title
                aria-label=title
                aria-pressed=move || (ed.tool.get() == tool).to_string()
                on:click=move |_| ed.set_tool(tool)
            >
                {symbol}
            </button>
        }
    };

    let kind_buttons = ElementKind::ALL
        .into_iter()
        .map(|kind| {
            let symbol = match kind {
                ElementKind::Zone => "◌",
                ElementKind::Territory => "⬠",
                ElementKind::Border => "┅",
                ElementKind::Road => "═",
                ElementKind::River => "≈",
                ElementKind::Character => "☺",
                ElementKind::Label => "T",
                other => other.symbol(),
            };
            tool_button(Tool::Draw(kind), symbol, kind.label())
        })
        .collect_view();

    let status = move || {
        let zoom = ed.view.get().zoom;
        let position = cursor
            .get()
            .map(|p| format!(" · x {} y {}", p.0.round(), p.1.round()))
            .unwrap_or_default();
        let count = ed.elements.with(Vec::len);
        format!(
            "{:.0} %{position} · {} · dessin {:.1} ms",
            zoom * 100.0,
            plural(count as u32, "élément", "éléments"),
            draw_ms.get()
        )
    };

    let hint = move || {
        hint_text(
            ed.tool.get(),
            ed.sketch.with(|list| !list.is_empty()),
            touch.get(),
        )
    };

    Effect::new(move |previous: Option<Option<MapElementId>>| {
        let selected = ed.selected.get();
        if previous.is_some_and(|before| before != selected) {
            ed.notice.set(None);
        }
        selected
    });

    let side = move || {
        ed.revision.track();
        match ed.selected.get().and_then(|id| ed.element(id)) {
            Some(element) => view! {
                <ElementPanel
                    ed=ed
                    element=element
                    world=world
                    characters=characters
                    trail=trail
                />
            }
            .into_any(),
            None => view! { <MapSettings ed=ed world=world /> }.into_any(),
        }
    };

    view! {
        <div
            class="map-editor"
            class:is-full=move || full.get()
            class:has-selection=move || ed.selected.with(Option::is_some)
        >
            <div class="map-editor-head">
                <nav class="map-trail" aria-label="Cartes ouvertes">
                    {move || {
                        let (href, label) = back();
                        view! { <a class="back-link" href=href>{label}</a> }
                    }}
                    <span class="map-trail-path">
                        {breadcrumb}
                        <strong>{map_name}</strong>
                    </span>
                </nav>
            </div>
            {move || ed.failure.get().map(|error| view! { <ErrorNotice error /> })}
            {move || (ed.map.with(|m| m.background) == BackgroundState::Uploading).then(|| view! {
                <p class="notice notice-info">
                    "L'envoi de l'image de fond n'est pas allé au bout. Choisissez-la de nouveau "
                    "dans les réglages de la carte, ou retirez-la."
                </p>
            })}
            <div class="map-toolbar" role="toolbar" aria-label="Outils de la carte">
                <div class="tool-group">
                    {tool_button(Tool::Select, "➚", "Sélectionner et déplacer")}
                    {tool_button(Tool::Pan, "✋", "Se déplacer sur la carte")}
                    {tool_button(Tool::Ruler, "📏", "Mesurer une distance")}
                </div>
                <div class="tool-group">{kind_buttons}</div>
                <div class="tool-group">
                    <button
                        type="button"
                        class="tool-button"
                        title="Annuler (Ctrl+Z)"
                        aria-label="Annuler"
                        disabled=move || ed.undo.with(Vec::is_empty) || ed.busy.get()
                        on:click=move |_| ed.step(true)
                    >
                        "↶"
                    </button>
                    <button
                        type="button"
                        class="tool-button"
                        title="Rétablir (Ctrl+Y)"
                        aria-label="Rétablir"
                        disabled=move || ed.redo.with(Vec::is_empty) || ed.busy.get()
                        on:click=move |_| ed.step(false)
                    >
                        "↷"
                    </button>
                    <button type="button" class="tool-button" title="Zoom arrière" aria-label="Zoom arrière" on:click=move |_| zoom_by(1.0 / 1.25)>
                        "−"
                    </button>
                    <button type="button" class="tool-button" title="Zoom avant" aria-label="Zoom avant" on:click=move |_| zoom_by(1.25)>
                        "+"
                    </button>
                    <button type="button" class="tool-button" title="Voir toute la carte" aria-label="Voir toute la carte" on:click=move |_| fit()>
                        "⤢"
                    </button>
                </div>
                <div class="tool-group map-full-toggle">
                    <button
                        type="button"
                        class="tool-button"
                        class:active=move || full.get()
                        title=move || if full.get() { "Quitter le plein écran (Échap)" } else { "Plein écran" }
                        aria-label=move || if full.get() { "Quitter le plein écran" } else { "Plein écran" }
                        aria-pressed=move || full.get().to_string()
                        on:click=move |_| {
                            full.update(|on| *on = !*on);
                            // Le canevas change de taille : la carte s'y recadre.
                            fit();
                        }
                    >
                        {move || if full.get() { "✕" } else { "⛶" }}
                    </button>
                </div>
                <div class="tool-group">
                    <label class="choice tool-check" title="Les points se posent sur la grille">
                        <input
                            type="checkbox"
                            prop:checked=move || ed.snap.get()
                            disabled=move || ed.map.with(|m| m.grid.kind == GridKind::None)
                            on:change=move |ev| ed.snap.set(event_target_checked(&ev))
                        />
                        <span>"Aimanter"</span>
                    </label>
                    <select
                        class="input input-small"
                        aria-label="Calque des nouveaux éléments"
                        on:change=move |ev| ed.active_layer.set(event_target_value(&ev).parse().ok())
                    >
                        <option value="" selected=move || ed.active_layer.get().is_none()>
                            "Calque : selon l'élément"
                        </option>
                        {move || ed
                            .layers
                            .get()
                            .into_iter()
                            .filter(|l| l.kind != LayerKind::Fog)
                            .rev()
                            .map(|l| {
                                let id = l.id;
                                let name = if l.locked { format!("{} 🔒", l.name) } else { l.name.clone() };
                                view! {
                                    <option value=id.to_string() selected=move || ed.active_layer.get() == Some(id)>
                                        {name}
                                    </option>
                                }
                            })
                            .collect_view()}
                    </select>
                </div>
            </div>
            <div class="map-workspace">
                <div class="map-stage">
                    <canvas
                        node_ref=canvas_ref
                        class="map-canvas"
                        tabindex="0"
                        aria-label="Carte"
                        style:cursor=move || ed.tool.get().cursor()
                        on:pointerdown=pointer_down
                        on:pointermove=pointer_move
                        on:pointerup=pointer_up
                        on:pointercancel=pointer_up
                        on:pointerleave=move |_| {
                            cursor.set(None);
                            if ed.hover.with_untracked(Option::is_some) {
                                ed.hover.set(None);
                            }
                        }
                        on:wheel=wheel
                        on:dblclick=double_click
                        on:keydown=key_down
                        on:contextmenu=move |ev| ev.prevent_default()
                    ></canvas>
                    <p class="map-hint">{hint}</p>
                    {move || ed.sketch.with(|list| !list.is_empty()).then(|| view! {
                        <div class="map-sketch-actions">
                            <button type="button" class="button button-small" on:click=move |_| ed.finish_sketch()>
                                "Terminer"
                            </button>
                            {move || (ed.sketch.with(Vec::len) >= 2).then(|| view! {
                                <button
                                    type="button"
                                    class="button button-small button-ghost"
                                    on:click=move |_| ed.sketch.update(|list| { list.pop(); })
                                >
                                    "Retirer le dernier point"
                                </button>
                            })}
                            <button type="button" class="button button-small button-ghost" on:click=move |_| ed.clear_sketch()>
                                "Annuler le tracé"
                            </button>
                        </div>
                    })}
                    <p class="map-status" aria-live="off">{status}</p>
                </div>
                <aside class="map-side">
                    {move || ed.notice.get().map(|text| view! {
                        <p class="notice notice-info" role="status">{text}</p>
                    })}
                    {side}
                    <LayersPanel ed=ed />
                    <FogPanel ed=ed />
                </aside>
            </div>
        </div>
    }
}

/// Fiche de l'élément choisi.
#[component]
fn ElementPanel(
    ed: Editor,
    element: MapElement,
    world: RwSignal<Option<WorldView>>,
    characters: RwSignal<Vec<GmCharacter>>,
    trail: Memo<Vec<MapId>>,
) -> impl IntoView {
    let id = element.id;
    let kind = element.kind;
    let label = RwSignal::new(element.label.clone());
    let description = RwSignal::new(element.description.clone());
    let color = RwSignal::new(element.color.clone());
    let size = RwSignal::new(element.size.to_string());
    let rotation = RwSignal::new(element.rotation.to_string());
    let opacity = RwSignal::new(element.opacity);
    let layer = RwSignal::new(element.layer);
    let location = RwSignal::new(element.location);
    let target = RwSignal::new(element.target);
    let character = RwSignal::new(element.character);
    let secret = RwSignal::new(element.secret);
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let editable = ed.editable(element.layer);
    // Taille et rotation changent aussi par les poignées, sur la carte.
    Effect::new(move |previous: Option<(f64, f64)>| {
        let current = ed.elements.with(|list| {
            list.iter()
                .find(|e| e.id == id)
                .map(|e| (e.size, e.rotation))
        });
        match current {
            Some(now) => {
                if previous.is_some_and(|before| before != now) {
                    size.set(now.0.to_string());
                    rotation.set(now.1.to_string());
                }
                now
            }
            None => previous.unwrap_or_default(),
        }
    });

    let submit = move |ev: SubmitEvent| {
        ev.prevent_default();
        let Some(current) = ed.element(id) else {
            return;
        };
        let number = |value: String| value.trim().replace(',', ".").parse::<f64>().ok();
        let mut problems = Vec::new();
        let size_value = number(size.get_untracked());
        if size_value.is_none() {
            problems.push(FieldError {
                field: "size".into(),
                message: "Un nombre attendu.".into(),
            });
        }
        let rotation_value = number(rotation.get_untracked()).unwrap_or(current.rotation);
        if !problems.is_empty() {
            errors.set(problems);
            return;
        }
        let draft = ElementDraft {
            layer: layer.get_untracked(),
            kind: current.kind,
            points: current.points.clone(),
            label: label.get_untracked(),
            description: description.get_untracked(),
            color: color.get_untracked(),
            size: size_value,
            rotation: rotation_value,
            opacity: opacity.get_untracked(),
            location: location.get_untracked(),
            target: target.get_untracked(),
            character: character.get_untracked(),
            secret: secret.get_untracked(),
        };
        ed.notice.set(None);
        spawn_local(async move {
            match ed.update(id, draft).await {
                Ok(element) => {
                    errors.set(Vec::new());
                    ed.failure.set(None);
                    ed.notice.set(Some("Élément enregistré."));
                    ed.record(Op::Update(current, element));
                }
                Err(error) => {
                    errors.set(error.fields.clone());
                    ed.fail(error);
                }
            }
        });
    };

    let error = move |field: &str| {
        let field = field.to_owned();
        move || {
            error_on(errors, field.clone()).map(|m| view! { <span class="field-error">{m}</span> })
        }
    };
    let locations = move || {
        world.with(|w| {
            w.as_ref()
                .map(|w| {
                    w.locations
                        .iter()
                        .map(|l| (l.id, path_of(&w.locations, l.id)))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    };
    let other_maps = move || {
        world.with(|w| {
            w.as_ref()
                .map(|w| {
                    w.maps
                        .iter()
                        .filter(|m| m.id != ed.id)
                        .map(|m| (m.id, m.name.clone()))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    };
    let open_href = move || {
        target.get().map(|map| {
            let mut path = trail.get();
            path.push(ed.id);
            map_href(ed.campaign, map, &path)
        })
    };

    view! {
        <form class="panel form map-panel" on:submit=submit novalidate>
            <div class="panel-heading">
                <h2>{format!("{} {}", kind.symbol(), kind.label())}</h2>
                <button type="button" class="button button-small button-ghost" on:click=move |_| ed.selected.set(None)>
                    "Fermer"
                </button>
            </div>
            {(!editable).then(|| view! {
                <p class="notice notice-info">"Son calque est verrouillé ou masqué : déverrouillez-le pour le modifier."</p>
            })}
            <label class="field">
                <span class="field-label">"Nom affiché"</span>
                <input class="input" prop:value=move || label.get() on:input=move |ev| label.set(event_target_value(&ev)) />
                {error("label")}
            </label>
            <label class="field">
                <span class="field-label">"Description"</span>
                <textarea class="input" rows="3" prop:value=move || description.get() on:input=move |ev| description.set(event_target_value(&ev))></textarea>
                {error("description")}
            </label>
            <div class="form-row">
                <label class="field">
                    <span class="field-label">"Couleur"</span>
                    <input class="input input-color" type="color" prop:value=move || color.get() on:input=move |ev| color.set(event_target_value(&ev)) />
                    {error("color")}
                </label>
                <label class="field">
                    <span class="field-label">{if kind.shape() == Shape::Point { "Taille" } else { "Épaisseur" }}</span>
                    <input class="input" inputmode="decimal" prop:value=move || size.get() on:input=move |ev| size.set(event_target_value(&ev)) />
                    {error("size")}
                </label>
                {(kind.shape() == Shape::Point).then(|| view! {
                    <label class="field">
                        <span class="field-label">"Rotation (°)"</span>
                        <input class="input" inputmode="decimal" prop:value=move || rotation.get() on:input=move |ev| rotation.set(event_target_value(&ev)) />
                    </label>
                })}
            </div>
            <label class="field">
                <span class="field-label">{move || format!("Opacité : {} %", opacity.get())}</span>
                <input
                    type="range"
                    min="0"
                    max="100"
                    prop:value=move || opacity.get().to_string()
                    on:input=move |ev| opacity.set(event_target_value(&ev).parse().unwrap_or(100))
                />
            </label>
            <label class="field">
                <span class="field-label">"Calque"</span>
                <select class="input" on:change=move |ev| {
                    if let Ok(value) = event_target_value(&ev).parse() {
                        layer.set(value);
                    }
                }>
                    {move || ed
                        .layers
                        .get()
                        .into_iter()
                        .filter(|l| l.kind != LayerKind::Fog)
                        .rev()
                        .map(|l| {
                            let lid = l.id;
                            view! { <option value=lid.to_string() selected=move || layer.get() == lid>{l.name}</option> }
                        })
                        .collect_view()}
                </select>
                {error("layer")}
            </label>
            <label class="field">
                <span class="field-label">"Lieu représenté"</span>
                <select class="input" on:change=move |ev| location.set(event_target_value(&ev).parse().ok())>
                    <option value="" selected=move || location.get().is_none()>"— Aucun —"</option>
                    {move || locations()
                        .into_iter()
                        .map(|(lid, path)| view! { <option value=lid.to_string() selected=move || location.get() == Some(lid)>{path}</option> })
                        .collect_view()}
                </select>
                {error("location")}
            </label>
            <label class="field">
                <span class="field-label">"Ouvre la carte"</span>
                <select class="input" on:change=move |ev| target.set(event_target_value(&ev).parse().ok())>
                    <option value="" selected=move || target.get().is_none()>"— Aucune —"</option>
                    {move || other_maps()
                        .into_iter()
                        .map(|(mid, name)| view! { <option value=mid.to_string() selected=move || target.get() == Some(mid)>{name}</option> })
                        .collect_view()}
                </select>
                {error("target")}
                {move || open_href().map(|href| view! { <a class="field-hint" href=href>"Ouvrir cette carte →"</a> })}
            </label>
            {(kind == ElementKind::Character).then(|| view! {
                <label class="field">
                    <span class="field-label">"Personnage"</span>
                    <select class="input" on:change=move |ev| {
                        let chosen: Option<CharacterId> = event_target_value(&ev).parse().ok();
                        character.set(chosen);
                        if let Some(cid) = chosen
                            && label.get_untracked().trim().is_empty()
                            && let Some(name) = characters.with_untracked(|list| {
                                list.iter().find(|c| c.character.id == cid).map(|c| c.character.name.clone())
                            })
                        {
                            label.set(name);
                        }
                    }>
                        <option value="" selected=move || character.get().is_none()>"— Aucun —"</option>
                        {move || characters
                            .get()
                            .into_iter()
                            .map(|c| {
                                let cid = c.character.id;
                                view! { <option value=cid.to_string() selected=move || character.get() == Some(cid)>{c.character.name}</option> }
                            })
                            .collect_view()}
                    </select>
                    {error("character")}
                </label>
            })}
            <label class="choice">
                <input type="checkbox" prop:checked=move || secret.get() on:change=move |ev| secret.set(event_target_checked(&ev)) />
                <span class="choice-text">
                    "Secret"
                    <span class="choice-hint">"Jamais montré aux joueurs, même sur un calque visible."</span>
                </span>
            </label>
            <div class="form-actions">
                <button type="submit" class="button" disabled=!editable>"Enregistrer"</button>
                <button type="button" class="button button-danger" disabled=!editable on:click=move |_| ed.delete_selected()>
                    "Supprimer"
                </button>
            </div>
        </form>
    }
}

/// Réglages de la carte (quand aucun élément n'est choisi).
#[component]
fn MapSettings(ed: Editor, world: RwSignal<Option<WorldView>>) -> impl IntoView {
    let navigate = use_navigate();
    let initial = ed.map.get_untracked();
    let name = RwSignal::new(initial.name.clone());
    let location = RwSignal::new(initial.location);
    let width = RwSignal::new(initial.width.to_string());
    let height = RwSignal::new(initial.height.to_string());
    let background_color = RwSignal::new(initial.background_color.clone());
    let grid_kind = RwSignal::new(initial.grid.kind);
    let grid_size = RwSignal::new(initial.grid.size.to_string());
    let grid_color = RwSignal::new(initial.grid.color.clone());
    let grid_opacity = RwSignal::new(initial.grid.opacity);
    let distance = RwSignal::new(
        initial
            .scale
            .distance
            .map(|d| d.to_string())
            .unwrap_or_default(),
    );
    let unit = RwSignal::new(initial.scale.unit.clone());
    let shown = RwSignal::new(initial.shown_to_players);
    let fog = RwSignal::new(initial.fog);
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let busy = RwSignal::new(false);
    let progress = RwSignal::new(None::<(u32, u32)>);
    let confirm_delete = RwSignal::new(false);
    let has_background = initial.background != BackgroundState::None;

    let refresh_world = move |map: GameMap| {
        world.update(|w| {
            if let Some(m) = w
                .as_mut()
                .and_then(|w| w.maps.iter_mut().find(|m| m.id == map.id))
            {
                *m = map;
            }
        });
    };

    let submit = move |ev: SubmitEvent| {
        ev.prevent_default();
        let number = |value: String| value.trim().parse::<u32>().unwrap_or(0);
        let scale_distance = distance.get_untracked();
        let scale_distance = if scale_distance.trim().is_empty() {
            None
        } else {
            match scale_distance.parse::<Measure>() {
                Ok(value) => Some(value),
                Err(message) => {
                    errors.set(vec![FieldError {
                        field: "scale.distance".into(),
                        message: message.into(),
                    }]);
                    return;
                }
            }
        };
        let draft = MapDraft {
            location: location.get_untracked(),
            name: name.get_untracked(),
            width: number(width.get_untracked()),
            height: number(height.get_untracked()),
            background_color: background_color.get_untracked(),
            grid: MapGrid {
                kind: grid_kind.get_untracked(),
                size: number(grid_size.get_untracked()),
                color: grid_color.get_untracked(),
                opacity: grid_opacity.get_untracked(),
            },
            scale: MapScale {
                distance: scale_distance,
                unit: unit.get_untracked(),
            },
            shown_to_players: shown.get_untracked(),
            fog: fog.get_untracked(),
        };
        busy.set(true);
        ed.notice.set(None);
        spawn_local(async move {
            match api::put::<_, MapView>(&routes::campaign_map(ed.campaign, ed.id), &draft).await {
                Ok(view) => {
                    errors.set(Vec::new());
                    ed.failure.set(None);
                    refresh_world(view.map.clone());
                    ed.load(view);
                    ed.notice.set(Some("Carte enregistrée."));
                }
                Err(error) => {
                    errors.set(error.fields.clone());
                    ed.fail(error);
                }
            }
            busy.set(false);
        });
    };

    let pick_background = move |file: web_sys::File| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        spawn_local(async move {
            let result = async {
                let bitmap = open_image(&file).await?;
                let result = upload_background(ed.campaign, ed.id, &bitmap, progress).await;
                bitmap.close();
                result
            }
            .await;
            progress.set(None);
            busy.set(false);
            match result {
                Ok(view) => {
                    ed.failure.set(None);
                    refresh_world(view.map.clone());
                    ed.load(view);
                }
                Err(error) => {
                    // Le fond est peut-être à moitié envoyé : l'état du
                    // serveur fait foi.
                    if let Ok(view) =
                        api::get::<MapView>(&routes::campaign_map(ed.campaign, ed.id)).await
                    {
                        refresh_world(view.map.clone());
                        ed.load(view);
                    }
                    ed.fail(error);
                }
            }
        });
    };

    let remove_background = move |_| {
        busy.set(true);
        spawn_local(async move {
            match api::delete_returning::<_, MapView>(
                &routes::campaign_map_background(ed.campaign, ed.id),
                &Empty {},
            )
            .await
            {
                Ok(view) => {
                    ed.failure.set(None);
                    refresh_world(view.map.clone());
                    ed.load(view);
                }
                Err(error) => ed.fail(error),
            }
            busy.set(false);
        });
    };

    let delete_map = move |_| {
        busy.set(true);
        let navigate = navigate.clone();
        spawn_local(async move {
            match api::delete_returning::<_, WorldView>(
                &routes::campaign_map(ed.campaign, ed.id),
                &Empty {},
            )
            .await
            {
                Ok(view) => {
                    world.set(Some(view));
                    navigate(&maps_href(ed.campaign), Default::default());
                }
                Err(error) => {
                    busy.set(false);
                    ed.fail(error);
                }
            }
        });
    };

    let error = move |field: &str| {
        let field = field.to_owned();
        move || {
            error_on(errors, field.clone()).map(|m| view! { <span class="field-error">{m}</span> })
        }
    };
    let locations = move || {
        world.with(|w| {
            w.as_ref()
                .map(|w| {
                    w.locations
                        .iter()
                        .map(|l| (l.id, path_of(&w.locations, l.id)))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    };

    view! {
        <form class="panel form map-panel" on:submit=submit novalidate>
            <h2>"Réglages de la carte"</h2>
            <label class="field">
                <span class="field-label">"Nom"</span>
                <input class="input" prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev)) />
                {error("name")}
            </label>
            <label class="field">
                <span class="field-label">"Lieu représenté"</span>
                <select class="input" on:change=move |ev| location.set(event_target_value(&ev).parse().ok())>
                    <option value="" selected=move || location.get().is_none()>"— Aucun —"</option>
                    {move || locations()
                        .into_iter()
                        .map(|(lid, path)| view! { <option value=lid.to_string() selected=move || location.get() == Some(lid)>{path}</option> })
                        .collect_view()}
                </select>
                {error("location")}
            </label>
            <div class="form-row">
                <label class="field">
                    <span class="field-label">"Largeur (px)"</span>
                    <input class="input" type="number" min=MAP_SIDE_MIN max=MAP_SIDE_MAX disabled=has_background prop:value=move || width.get() on:input=move |ev| width.set(event_target_value(&ev)) />
                    {error("width")}
                </label>
                <label class="field">
                    <span class="field-label">"Hauteur (px)"</span>
                    <input class="input" type="number" min=MAP_SIDE_MIN max=MAP_SIDE_MAX disabled=has_background prop:value=move || height.get() on:input=move |ev| height.set(event_target_value(&ev)) />
                    {error("height")}
                </label>
                <label class="field">
                    <span class="field-label">"Fond"</span>
                    <input class="input input-color" type="color" prop:value=move || background_color.get() on:input=move |ev| background_color.set(event_target_value(&ev)) />
                    {error("background_color")}
                </label>
            </div>
            {has_background.then(|| view! {
                <p class="field-hint">"Les dimensions sont celles de l'image de fond."</p>
            })}
            <fieldset class="item-fieldset">
                <legend>"Grille"</legend>
                <div class="form-row">
                    <label class="field">
                        <span class="field-label">"Forme"</span>
                        <select class="input" on:change=move |ev| {
                            if let Some(kind) = GridKind::from_code(&event_target_value(&ev)) {
                                grid_kind.set(kind);
                            }
                        }>
                            {GridKind::ALL
                                .into_iter()
                                .map(|kind| view! { <option value=kind.code() selected=move || grid_kind.get() == kind>{kind.label()}</option> })
                                .collect_view()}
                        </select>
                    </label>
                    <label class="field">
                        <span class="field-label">"Case (px)"</span>
                        <input class="input" type="number" min=GRID_SIZE_MIN max=GRID_SIZE_MAX prop:value=move || grid_size.get() on:input=move |ev| grid_size.set(event_target_value(&ev)) />
                        {error("grid.size")}
                    </label>
                    <label class="field">
                        <span class="field-label">"Couleur"</span>
                        <input class="input input-color" type="color" prop:value=move || grid_color.get() on:input=move |ev| grid_color.set(event_target_value(&ev)) />
                        {error("grid.color")}
                    </label>
                </div>
                <label class="field">
                    <span class="field-label">{move || format!("Opacité : {} %", grid_opacity.get())}</span>
                    <input type="range" min="0" max="100" prop:value=move || grid_opacity.get().to_string() on:input=move |ev| grid_opacity.set(event_target_value(&ev).parse().unwrap_or(35)) />
                </label>
            </fieldset>
            <fieldset class="item-fieldset">
                <legend>"Échelle : une case représente"</legend>
                <div class="form-row">
                    <label class="field">
                        <span class="field-label">"Distance"</span>
                        <input class="input" inputmode="decimal" placeholder="1,5" prop:value=move || distance.get() on:input=move |ev| distance.set(event_target_value(&ev)) />
                        {error("scale.distance")}
                    </label>
                    <label class="field">
                        <span class="field-label">"Unité"</span>
                        <input class="input" placeholder="km, lieues, mètres…" prop:value=move || unit.get() on:input=move |ev| unit.set(event_target_value(&ev)) />
                        {error("scale.unit")}
                    </label>
                </div>
            </fieldset>
            <label class="choice">
                <input type="checkbox" prop:checked=move || shown.get() on:change=move |ev| shown.set(event_target_checked(&ev)) />
                <span class="choice-text">
                    "Montrée aux joueurs"
                    <span class="choice-hint">"Ils la voient dans leur espace, à travers le brouillard."</span>
                </span>
            </label>
            <label class="choice">
                <input type="checkbox" prop:checked=move || fog.get() on:change=move |ev| fog.set(event_target_checked(&ev)) />
                <span class="choice-text">
                    "Brouillard de guerre"
                    <span class="choice-hint">"Les joueurs ne voient que les parties révélées."</span>
                </span>
            </label>
            <div class="form-actions">
                <button type="submit" class="button" disabled=move || busy.get()>"Enregistrer"</button>
            </div>
            <fieldset class="item-fieldset">
                <legend>"Image de fond"</legend>
                <p class="field-hint">
                    "L'image est découpée en tuiles par votre navigateur ; la carte prend ses dimensions."
                </p>
                <div class="form-actions">
                    <FilePicker
                        label=Signal::derive(move || if has_background { "Changer l'image…" } else { "Choisir une image…" })
                        accept=IMAGE_ACCEPT.to_owned()
                        on_pick=pick_background
                        busy=busy
                        class="button button-small file-button"
                    />
                    {has_background.then(|| view! {
                        <button type="button" class="button button-small button-ghost" disabled=move || busy.get() on:click=remove_background>
                            "Retirer l'image"
                        </button>
                    })}
                </div>
                {move || progress.get().map(|(done, total)| view! {
                    <p class="field-hint" role="status">{format!("Découpage et envoi : {done} / {total} tuiles")}</p>
                })}
            </fieldset>
            <div class="form-actions">
                {move || if confirm_delete.get() {
                    view! {
                        <span class="field-hint">"Supprimer la carte et tous ses éléments ?"</span>
                        <button type="button" class="button button-small button-danger" disabled=move || busy.get() on:click=delete_map.clone()>
                            "Supprimer"
                        </button>
                        <button type="button" class="button button-small button-ghost" on:click=move |_| confirm_delete.set(false)>
                            "Annuler"
                        </button>
                    }
                    .into_any()
                } else {
                    view! {
                        <button type="button" class="button button-small button-ghost" on:click=move |_| confirm_delete.set(true)>
                            "Supprimer la carte…"
                        </button>
                    }
                    .into_any()
                }}
            </div>
        </form>
    }
}

/// Les calques, du plus haut au plus bas.
#[component]
fn LayersPanel(ed: Editor) -> impl IntoView {
    let confirm = RwSignal::new(None::<MapLayerId>);

    let save = move |drafts: Vec<LayerDraft>| {
        let before = ed.elements.with_untracked(Vec::len);
        spawn_local(async move {
            match api::put::<_, MapView>(
                &routes::campaign_map_layers(ed.campaign, ed.id),
                &LayersDraft { layers: drafts },
            )
            .await
            {
                Ok(view) => {
                    let removed = view.elements.len() < before;
                    ed.failure.set(None);
                    ed.load(view);
                    if removed {
                        // Des éléments ont disparu avec leur calque.
                        ed.undo.set(Vec::new());
                        ed.redo.set(Vec::new());
                    }
                    if let Some(active) = ed.active_layer.get_untracked()
                        && ed.layer(active).is_none()
                    {
                        ed.active_layer.set(None);
                    }
                }
                Err(error) => ed.fail(error),
            }
        });
    };
    let change = move |id: MapLayerId, edit: Box<dyn FnOnce(&mut LayerDraft)>| {
        let mut drafts = ed.layers.with_untracked(|list| layer_drafts(list));
        if let Some(draft) = drafts.iter_mut().find(|d| d.id == Some(id)) {
            edit(draft);
        }
        save(drafts);
    };
    let shift = move |id: MapLayerId, up: bool| {
        let mut drafts = ed.layers.with_untracked(|list| layer_drafts(list));
        let Some(index) = drafts.iter().position(|d| d.id == Some(id)) else {
            return;
        };
        let other = if up { index + 1 } else { index.wrapping_sub(1) };
        if other < drafts.len() {
            drafts.swap(index, other);
            save(drafts);
        }
    };
    let remove = move |id: MapLayerId| {
        let mut drafts = ed.layers.with_untracked(|list| layer_drafts(list));
        drafts.retain(|d| d.id != Some(id));
        confirm.set(None);
        save(drafts);
    };
    let add = move |_| {
        let mut drafts = ed.layers.with_untracked(|list| layer_drafts(list));
        let number = drafts
            .iter()
            .filter(|d| d.kind == LayerKind::Custom)
            .count()
            + 1;
        drafts.push(LayerDraft {
            id: None,
            kind: LayerKind::Custom,
            name: format!("Calque {number}"),
            visible: true,
            locked: false,
            shown_to_players: false,
        });
        save(drafts);
    };

    let rows = move || {
        let layers = ed.layers.get();
        let counts: HashMap<MapLayerId, usize> = ed.elements.with(|list| {
            let mut counts = HashMap::new();
            for e in list {
                *counts.entry(e.layer).or_insert(0) += 1;
            }
            counts
        });
        let total = layers.len();
        layers
            .into_iter()
            .enumerate()
            .rev()
            .map(|(index, layer)| {
                let id = layer.id;
                let count = counts.get(&id).copied().unwrap_or(0);
                let fog_layer = layer.kind == LayerKind::Fog;
                let name = layer.name.clone();
                let (visible, locked, shown) = (layer.visible, layer.locked, layer.shown_to_players);
                view! {
                    <li class="layer-row" class:layer-hidden=!visible>
                        <div class="layer-main">
                            <input
                                class="input input-small"
                                aria-label="Nom du calque"
                                prop:value=name.clone()
                                on:change=move |ev| {
                                    let value = event_target_value(&ev);
                                    change(id, Box::new(move |d| d.name = value));
                                }
                            />
                            <span class="layer-count">
                                {if fog_layer { "brouillard".to_owned() } else { plural(count as u32, "élément", "éléments") }}
                            </span>
                        </div>
                        <div class="layer-actions">
                            <button
                                type="button"
                                class="icon-button"
                                class:active=visible
                                title=if visible { "Masquer dans l'éditeur" } else { "Afficher dans l'éditeur" }
                                aria-pressed=visible.to_string()
                                on:click=move |_| change(id, Box::new(move |d| d.visible = !visible))
                            >
                                {if visible { "👁" } else { "◌" }}
                            </button>
                            <button
                                type="button"
                                class="icon-button"
                                class:active=locked
                                title=if locked { "Déverrouiller" } else { "Verrouiller" }
                                aria-pressed=locked.to_string()
                                on:click=move |_| change(id, Box::new(move |d| d.locked = !locked))
                            >
                                {if locked { "🔒" } else { "🔓" }}
                            </button>
                            {(!fog_layer).then(|| view! {
                                <button
                                    type="button"
                                    class="icon-button"
                                    class:active=shown
                                    title=if shown { "Montré aux joueurs (cliquer pour le cacher)" } else { "Caché aux joueurs (cliquer pour le montrer)" }
                                    aria-pressed=shown.to_string()
                                    on:click=move |_| change(id, Box::new(move |d| d.shown_to_players = !shown))
                                >
                                    {if shown { "♟" } else { "⊘" }}
                                </button>
                            })}
                            <button type="button" class="icon-button" title="Monter" disabled={index + 1 >= total} on:click=move |_| shift(id, true)>
                                "↑"
                            </button>
                            <button type="button" class="icon-button" title="Descendre" disabled=index == 0 on:click=move |_| shift(id, false)>
                                "↓"
                            </button>
                            {(!fog_layer).then(|| view! {
                                <button
                                    type="button"
                                    class="icon-button"
                                    title="Supprimer le calque"
                                    on:click=move |_| if count == 0 { remove(id) } else { confirm.set(Some(id)) }
                                >
                                    "✕"
                                </button>
                            })}
                        </div>
                        {move || (confirm.get() == Some(id)).then(|| view! {
                            <div class="layer-confirm">
                                <span>{format!("Supprimer ce calque et {} ?", plural(count as u32, "élément", "éléments"))}</span>
                                <button type="button" class="button button-small button-danger" on:click=move |_| remove(id)>"Supprimer"</button>
                                <button type="button" class="button button-small button-ghost" on:click=move |_| confirm.set(None)>"Annuler"</button>
                            </div>
                        })}
                    </li>
                }
            })
            .collect_view()
    };

    view! {
        <div class="panel map-panel">
            <div class="panel-heading">
                <h2>"Calques"</h2>
                <button
                    type="button"
                    class="button button-small"
                    disabled={move || ed.layers.with(Vec::len) >= LAYERS_MAX}
                    on:click=add
                >
                    "Ajouter"
                </button>
            </div>
            <p class="field-hint">"👁 affiché ici · 🔒 verrouillé · ♟ montré aux joueurs"</p>
            <ul class="layer-list">{rows}</ul>
        </div>
    }
}

/// Brouillard de guerre : révéler ou masquer, pour le groupe ou un joueur.
#[component]
fn FogPanel(ed: Editor) -> impl IntoView {
    let enabled = move || ed.map.with(|m| m.fog);
    let revealed = move || {
        ed.fog_target.track();
        ed.fog_version.track();
        ed.fog.with(|fog| {
            let mask = ed.mask_of(fog);
            let len = mask.len().max(1);
            (mask.count() * 100).div_ceil(len)
        })
    };
    let fog_tool = move |tool: FogTool, label: &'static str| {
        view! {
            <button
                type="button"
                class="button button-small"
                class:button-ghost=move || ed.tool.get() != Tool::Fog(tool)
                aria-pressed=move || (ed.tool.get() == Tool::Fog(tool)).to_string()
                on:click=move |_| ed.set_tool(Tool::Fog(tool))
            >
                {label}
            </button>
        }
    };

    view! {
        <div class="panel map-panel">
            <h2>"Brouillard de guerre"</h2>
            {move || if enabled() {
                view! {
                    <label class="field">
                        <span class="field-label">"Brouillard de"</span>
                        <select class="input" on:change=move |ev| ed.fog_target.set(event_target_value(&ev).parse().ok())>
                            <option value="" selected=move || ed.fog_target.get().is_none()>"Tout le groupe"</option>
                            {move || ed
                                .players
                                .get()
                                .into_iter()
                                .map(|p| {
                                    let pid = p.id;
                                    view! { <option value=pid.to_string() selected=move || ed.fog_target.get() == Some(pid)>{p.name}</option> }
                                })
                                .collect_view()}
                        </select>
                        <span class="field-hint">
                            {move || format!("{} % de la carte visible.", revealed())}
                            " Un joueur voit ce qui est révélé au groupe, plus ce qui l'est pour lui seul."
                        </span>
                    </label>
                    <div class="segmented" role="radiogroup" aria-label="Action">
                        {FogAction::ALL
                            .into_iter()
                            .map(|action| view! {
                                <label class="choice">
                                    <input
                                        type="radio"
                                        name="fog-action"
                                        prop:checked=move || ed.fog_action.get() == action
                                        on:change=move |_| ed.fog_action.set(action)
                                    />
                                    <span>{action.label()}</span>
                                </label>
                            })
                            .collect_view()}
                    </div>
                    <div class="form-actions">
                        {fog_tool(FogTool::Rect, "▭ Rectangle")}
                        {fog_tool(FogTool::Ellipse, "◯ Ellipse")}
                        {fog_tool(FogTool::Polygon, "⬠ Polygone")}
                    </div>
                    <div class="form-actions">
                        <button type="button" class="button button-small button-ghost" on:click=move |_| ed.change_fog(FogAction::Reveal, FogShape::All)>
                            "Tout révéler"
                        </button>
                        <button type="button" class="button button-small button-ghost" on:click=move |_| ed.change_fog(FogAction::Hide, FogShape::All)>
                            "Tout masquer"
                        </button>
                    </div>
                    <label class="choice">
                        <input type="checkbox" prop:checked=move || ed.as_players.get() on:change=move |ev| ed.as_players.set(event_target_checked(&ev)) />
                        <span class="choice-text">
                            "Voir comme les joueurs"
                            <span class="choice-hint">
                                "Brouillard opaque, seulement les calques montrés et les éléments non secrets."
                            </span>
                        </span>
                    </label>
                }
                .into_any()
            } else {
                view! {
                    <p class="muted">"Le brouillard est désactivé : les joueurs voient toute la carte. Activez-le dans les réglages de la carte."</p>
                }
                .into_any()
            }}
        </div>
    }
}
