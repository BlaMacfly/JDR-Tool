//! Banc de mesure du rendu des cartes (décisions techniques, §23) : une carte
//! de 8 000 × 8 000 pixels, fond en tuiles à tous les niveaux de détail, 2 000
//! éléments et un brouillard, dessinée par le moteur des cartes
//! (`map_canvas`), le même que l'éditeur du MJ et la carte du joueur.
//!
//! Tout est fabriqué dans le navigateur : la page ne touche ni au serveur ni à
//! aucune campagne. Chaque scénario enchaîne des images comme un déplacement
//! ou un zoom réels ; on relève la durée du dessin et l'écart entre deux
//! images, ce qui donne la fluidité effectivement obtenue. La page s'ouvre
//! sur n'importe quel appareil, téléphone compris : c'est là que se juge le
//! critère (60 images par seconde sur un téléphone de milieu de gamme).
//!
//! `?auto` lance la mesure dès l'ouverture (mesures sans surveillance) ;
//! `?fond=non` mesure sans le fond, pour isoler le coût des tuiles.

use std::cell::RefCell;
use std::collections::HashMap;
use std::f64::consts::TAU;
use std::rc::Rc;

use jdr_core::fog::cells_in;
use jdr_core::maps::{tile_bounds, tile_count, tile_grid, tile_levels, tile_pixels};
use jdr_core::{
    AssetId, BackgroundState, ElementKind, FogGrid, FogMask, FogShape, GameMap, GridKind,
    MapElement, MapElementId, MapGrid, MapId, MapLayerId, MapPoint, MapScale, Shape,
};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::use_query_map;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::JsFuture;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, HtmlImageElement};

use crate::map_canvas::{FogLayer, Images, Renderer, Scene, Viewport};

/// Côté de la carte, en pixels.
const SIDE: u32 = 8000;
/// Nombre d'éléments dessinés.
const ELEMENTS: usize = 2000;
/// Images par scénario.
const FRAMES: usize = 240;
/// Images de calibrage, sans dessin : la cadence de l'écran.
const CALIBRATION_FRAMES: usize = 60;
/// Taches de terrain peintes sur le fond.
const BLOBS: usize = 500;
/// En dessous de cette cadence d'écran, la page était en arrière-plan.
const BACKGROUND_HZ: f64 = 45.0;

/// Identifiant fabriqué pour le banc (jamais envoyé au serveur).
fn bench_id<T: std::str::FromStr>(kind: u8, n: usize) -> T
where
    T::Err: std::fmt::Debug,
{
    format!("00000000-0000-4000-80{kind:02x}-{n:012x}")
        .parse()
        .expect("identifiant de banc bien formé")
}

/// Tirage pseudo-aléatoire reproductible (xorshift).
struct Random(u64);

impl Random {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }

    fn range(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.next()
    }

    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[((self.next() * items.len() as f64) as usize).min(items.len() - 1)]
    }
}

const NAMES: [&str; 12] = [
    "Port-Sombre",
    "Brume-Haute",
    "Val-d'Ys",
    "Karn",
    "Ostreval",
    "Les Saules",
    "Mirecourt",
    "Aubefroide",
    "Tour de Garde",
    "Gué-Noir",
    "Sainte-Ombre",
    "Hautepierre",
];

fn clamp(p: MapPoint) -> MapPoint {
    let side = f64::from(SIDE);
    MapPoint(p.0.clamp(0.0, side), p.1.clamp(0.0, side))
}

/// Les 2 000 éléments : 5 % de zones, 10 % de tracés, 5 % de textes, 20 % de
/// villes et villages, le reste en symboles (marqueurs, donjons, pions).
fn bench_elements(random: &mut Random) -> Vec<MapElement> {
    let side = f64::from(SIDE);
    let layer: MapLayerId = bench_id(1, 0);
    (0..ELEMENTS)
        .map(|index| {
            let kind = match index % 20 {
                0 => random.pick(&[
                    ElementKind::Zone,
                    ElementKind::Territory,
                    ElementKind::Forest,
                    ElementKind::Mountain,
                ]),
                1 | 2 => random.pick(&[ElementKind::Road, ElementKind::River, ElementKind::Border]),
                3 => ElementKind::Label,
                4..=7 => random.pick(&[ElementKind::City, ElementKind::Village]),
                _ => random.pick(&[
                    ElementKind::Marker,
                    ElementKind::Dungeon,
                    ElementKind::Character,
                ]),
            };
            let center = MapPoint(random.range(0.0, side), random.range(0.0, side));
            let points = match kind.shape() {
                Shape::Area => {
                    let count = random.range(8.0, 17.0) as usize;
                    let radius = random.range(80.0, 500.0);
                    (0..count)
                        .map(|i| {
                            let angle = TAU * i as f64 / count as f64;
                            let r = radius * random.range(0.7, 1.2);
                            clamp(MapPoint(
                                center.0 + r * angle.cos(),
                                center.1 + r * angle.sin(),
                            ))
                        })
                        .collect()
                }
                Shape::Line => {
                    let count = random.range(6.0, 19.0) as usize;
                    let mut heading = random.range(0.0, TAU);
                    let mut at = center;
                    (0..count)
                        .map(|_| {
                            let here = clamp(at);
                            heading += random.range(-0.6, 0.6);
                            let step = random.range(60.0, 250.0);
                            at = MapPoint(at.0 + step * heading.cos(), at.1 + step * heading.sin());
                            here
                        })
                        .collect()
                }
                Shape::Point => vec![center],
            };
            let label = match kind {
                ElementKind::City
                | ElementKind::Village
                | ElementKind::Label
                | ElementKind::Dungeon
                | ElementKind::Territory => random.pick(&NAMES).to_owned(),
                _ => String::new(),
            };
            MapElement {
                id: bench_id::<MapElementId>(2, index),
                layer,
                kind,
                points,
                label,
                description: String::new(),
                color: kind.default_color().to_owned(),
                size: kind.default_size(),
                rotation: if kind == ElementKind::Label {
                    random.range(0.0, 20.0)
                } else {
                    0.0
                },
                opacity: 100,
                location: None,
                target: None,
                character: None,
                secret: false,
            }
        })
        .collect()
}

/// Brouillard d'une partie en cours : une quarantaine de zones révélées.
fn bench_fog(random: &mut Random) -> (FogGrid, FogMask) {
    let grid = FogGrid::of(SIDE, SIDE);
    let side = f64::from(SIDE);
    let mut mask = FogMask::empty(grid.len());
    for _ in 0..40 {
        let shape = FogShape::Ellipse {
            cx: random.range(0.0, side),
            cy: random.range(0.0, side),
            rx: random.range(200.0, 1200.0),
            ry: random.range(200.0, 1200.0),
        };
        mask.union(&cells_in(&grid, &shape));
    }
    (grid, mask)
}

/// Tache de terrain : centre, rayon, couleur.
type Blob = (f64, f64, f64, &'static str);

fn bench_blobs(random: &mut Random) -> Vec<Blob> {
    let side = f64::from(SIDE);
    (0..BLOBS)
        .map(|_| {
            (
                random.range(0.0, side),
                random.range(0.0, side),
                random.range(60.0, 700.0),
                random.pick(&["#4f6b3a", "#6b7d4a", "#8a8256", "#3e5c4a", "#2f4f6b"]),
            )
        })
        .collect()
}

fn context(canvas: &HtmlCanvasElement) -> Option<CanvasRenderingContext2d> {
    canvas.get_context("2d").ok().flatten()?.dyn_into().ok()
}

/// Peint une tuile : le même terrain à chaque niveau, en coordonnées de carte.
fn paint_tile(ctx: &CanvasRenderingContext2d, blobs: &[Blob], level: u8, x: u32, y: u32) {
    let bounds = tile_bounds(SIDE, SIDE, level, x, y);
    let scale = 1.0 / f64::from(1u32 << level);
    let _ = ctx.set_transform(scale, 0.0, 0.0, scale, -bounds.x * scale, -bounds.y * scale);
    ctx.set_fill_style_str("#7d8f5c");
    ctx.fill_rect(bounds.x, bounds.y, bounds.width, bounds.height);
    for &(cx, cy, r, color) in blobs {
        if cx + r < bounds.x
            || cx - r > bounds.right()
            || cy + r < bounds.y
            || cy - r > bounds.bottom()
        {
            continue;
        }
        ctx.begin_path();
        let _ = ctx.arc(cx, cy, r, 0.0, TAU);
        ctx.set_fill_style_str(color);
        ctx.fill();
    }
    // Un repère par tuile, pour voir les niveaux se succéder.
    let _ = ctx.set_transform(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
    ctx.set_fill_style_str("rgba(0, 0, 0, 0.35)");
    ctx.set_font("14px sans-serif");
    let _ = ctx.fill_text(&format!("niveau {level} · {x},{y}"), 8.0, 20.0);
}

/// Fabrique toutes les tuiles du fond (WebP, comme à l'envoi d'une vraie
/// carte) et les range, décodées, dans `images`.
async fn bench_tiles(
    images: &Images,
    blobs: &[Blob],
    progress: impl Fn(String),
) -> Option<HashMap<(u8, u32, u32), AssetId>> {
    let document = web_sys::window()?.document()?;
    let canvas: HtmlCanvasElement = document.create_element("canvas").ok()?.dyn_into().ok()?;
    let ctx = context(&canvas)?;
    let total = tile_count(SIDE, SIDE);
    let mut tiles = HashMap::with_capacity(total);
    for level in 0..tile_levels(SIDE, SIDE) {
        let (cols, rows) = tile_grid(SIDE, SIDE, level);
        for y in 0..rows {
            for x in 0..cols {
                let (w, h) = tile_pixels(SIDE, SIDE, level, x, y)?;
                canvas.set_width(w);
                canvas.set_height(h);
                paint_tile(&ctx, blobs, level, x, y);
                let url = canvas.to_data_url_with_type("image/webp").ok()?;
                let image = HtmlImageElement::new().ok()?;
                image.set_src(&url);
                JsFuture::from(image.decode()).await.ok()?;
                let id: AssetId = bench_id(3, tiles.len());
                images.insert(id, image);
                tiles.insert((level, x, y), id);
                progress(format!(
                    "Préparation du fond : {} tuiles sur {total}…",
                    tiles.len()
                ));
            }
        }
    }
    Some(tiles)
}

/// Tout ce que le banc dessine.
struct Bench {
    map: GameMap,
    tiles: HashMap<(u8, u32, u32), AssetId>,
    elements: Vec<MapElement>,
    fog_grid: FogGrid,
    fog: FogMask,
    images: Images,
    renderer: Renderer,
}

/// Un déplacement ou un zoom, image par image.
struct Scenario {
    name: &'static str,
    /// Brouillard opaque, comme sur la carte d'un joueur.
    fog: bool,
    /// Vue de l'image `t` (de 0 à 1) dans un écran de `w` × `h`.
    view: fn(t: f64, w: f64, h: f64) -> Viewport,
}

fn pan(zoom: f64, t: f64, w: f64, h: f64) -> Viewport {
    let side = f64::from(SIDE);
    let (vw, vh) = (w / zoom, h / zoom);
    Viewport {
        ox: (side - vw) * t,
        oy: (side - vh) * (0.5 + 0.4 * (TAU * t).sin()),
        zoom,
    }
}

const SCENARIOS: [Scenario; 5] = [
    Scenario {
        name: "Carte entière (tous les éléments à l'écran)",
        fog: false,
        view: |t, w, h| {
            let side = f64::from(SIDE);
            let mut view = Viewport::fit(side, side, w, h);
            view.ox += 300.0 * (TAU * t).sin();
            view
        },
    },
    Scenario {
        name: "Déplacement au zoom 0,25",
        fog: false,
        view: |t, w, h| pan(0.25, t, w, h),
    },
    Scenario {
        name: "Déplacement au zoom 1 (pleine résolution)",
        fog: false,
        view: |t, w, h| pan(1.0, t, w, h),
    },
    Scenario {
        name: "Zoom continu, de la carte entière au zoom 2",
        fog: false,
        view: |t, w, h| {
            let side = f64::from(SIDE);
            let mut view = Viewport::fit(side, side, w, h);
            let from = view.zoom.ln();
            let to = 2.0_f64.ln();
            let back_and_forth = 1.0 - (2.0 * t - 1.0).abs();
            let zoom = (from + (to - from) * back_and_forth).exp();
            view.zoom_at(w / 2.0, h / 2.0, zoom / view.zoom);
            view
        },
    },
    Scenario {
        name: "Vue d'un joueur : brouillard, zoom 0,5",
        fog: true,
        view: |t, w, h| pan(0.5, t, w, h),
    },
];

/// Résultat d'un scénario.
#[derive(Clone, Debug, PartialEq)]
struct Measure {
    name: &'static str,
    /// Durées du dessin (ms), triées.
    draws: Vec<f64>,
    /// Images par seconde obtenues.
    fps: f64,
    /// Images en retard (plus d'une fois et demie la cadence de l'écran).
    late: usize,
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let index = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[index.min(sorted.len() - 1)]
}

/// Mesure en cours.
#[derive(Default)]
struct Run {
    /// Calibrage, puis scénarios (1 = le premier).
    step: usize,
    frame: usize,
    last: Option<f64>,
    draws: Vec<f64>,
    intervals: Vec<f64>,
    /// Cadence de l'écran, en ms par image.
    refresh: f64,
    done: Vec<Measure>,
}

/// Rappel d'image, gardé tant que la mesure tourne.
type FrameCallback = Rc<RefCell<Option<Closure<dyn FnMut(f64)>>>>;

fn request_frame(callback: &Closure<dyn FnMut(f64)>) {
    if let Some(window) = web_sys::window() {
        let _ = window.request_animation_frame(callback.as_ref().unchecked_ref());
    }
}

/// Enchaîne le calibrage et les scénarios, une image par rafraîchissement de
/// l'écran. `report` reçoit l'avancement, puis les résultats.
fn run(
    bench: Rc<Bench>,
    canvas: HtmlCanvasElement,
    report: impl Fn(Option<f64>, Vec<Measure>) + 'static,
) {
    let state = Rc::new(RefCell::new(Run::default()));
    let tick: FrameCallback = Rc::new(RefCell::new(None));
    let again = tick.clone();
    let on_load: Rc<dyn Fn()> = Rc::new(|| {});
    *tick.borrow_mut() = Some(Closure::new(move |time: f64| {
        // La page quittée : on s'arrête.
        if !canvas.is_connected() {
            let _ = again.borrow_mut().take();
            return;
        }
        let mut run = state.borrow_mut();
        if let Some(last) = run.last {
            let interval = time - last;
            run.intervals.push(interval);
        }
        run.last = Some(time);

        if run.step == 0 {
            // Calibrage : l'écran seul, sans dessin.
            run.frame += 1;
            if run.frame > CALIBRATION_FRAMES {
                let mut intervals = std::mem::take(&mut run.intervals);
                intervals.sort_by(f64::total_cmp);
                run.refresh = percentile(&intervals, 0.5).max(1.0);
                REFRESH.with(|r| *r.borrow_mut() = run.refresh);
                run.step = 1;
                run.frame = 0;
                run.last = None;
            }
        } else {
            let scenario = &SCENARIOS[run.step - 1];
            let (w, h) = (
                f64::from(canvas.client_width()),
                f64::from(canvas.client_height()),
            );
            let view = (scenario.view)(run.frame as f64 / FRAMES as f64, w, h);
            let scene = Scene {
                map: &bench.map,
                tiles: &bench.tiles,
                elements: bench.elements.iter().collect(),
                selected: None,
                sketch: None,
                overlay: None,
                fog: scenario.fog.then(|| FogLayer {
                    grid: bench.fog_grid,
                    visible: &bench.fog,
                    version: 1,
                    opaque: true,
                }),
            };
            let spent = bench
                .renderer
                .draw(&canvas, &scene, &view, &bench.images, &on_load);
            run.draws.push(spent);
            run.frame += 1;
            if run.frame >= FRAMES {
                let mut draws = std::mem::take(&mut run.draws);
                draws.sort_by(f64::total_cmp);
                let intervals = std::mem::take(&mut run.intervals);
                let total: f64 = intervals.iter().sum();
                let refresh = run.refresh;
                let measure = Measure {
                    name: scenario.name,
                    draws,
                    fps: if total > 0.0 {
                        intervals.len() as f64 * 1000.0 / total
                    } else {
                        0.0
                    },
                    late: intervals.iter().filter(|i| **i > refresh * 1.5).count(),
                };
                run.done.push(measure);
                run.step += 1;
                run.frame = 0;
                run.last = None;
            }
        }

        let total = CALIBRATION_FRAMES + SCENARIOS.len() * FRAMES;
        let finished = run.step > SCENARIOS.len();
        let progress = if run.step == 0 {
            run.frame
        } else {
            CALIBRATION_FRAMES + (run.step - 1) * FRAMES + run.frame
        };
        report(
            (!finished).then_some(progress as f64 / total as f64),
            run.done.clone(),
        );
        if finished {
            drop(run);
            let _ = again.borrow_mut().take();
            return;
        }
        drop(run);
        if let Some(callback) = again.borrow().as_ref() {
            request_frame(callback);
        }
    }));
    if let Some(callback) = tick.borrow().as_ref() {
        request_frame(callback);
    }
}

thread_local! {
    /// Cadence de l'écran relevée par la dernière mesure (ms par image).
    static REFRESH: RefCell<f64> = const { RefCell::new(0.0) };
}

#[derive(Clone, Debug, PartialEq)]
enum Phase {
    Idle,
    Preparing(String),
    Running(f64),
    Done,
    Failed,
}

fn ms(value: f64) -> String {
    format!("{value:.1}").replace('.', ",")
}

#[component]
pub fn MapBenchPage() -> impl IntoView {
    let phase = RwSignal::new(Phase::Idle);
    let results = RwSignal::new(Vec::<Measure>::new());
    let canvas_ref = NodeRef::<leptos::html::Canvas>::new();
    let bench = StoredValue::new_local(None::<Rc<Bench>>);
    let query = use_query_map();
    let without_background = query.with_untracked(|q| q.get("fond").as_deref() == Some("non"));

    let start = move || {
        if matches!(
            phase.get_untracked(),
            Phase::Preparing(_) | Phase::Running(_)
        ) {
            return;
        }
        results.set(Vec::new());
        spawn_local(async move {
            let prepared = match bench.get_value() {
                Some(prepared) => Some(prepared),
                None => {
                    phase.set(Phase::Preparing("Préparation des éléments…".into()));
                    let mut random = Random(0x9E37_79B9_7F4A_7C15);
                    let elements = bench_elements(&mut random);
                    let (fog_grid, fog) = bench_fog(&mut random);
                    let blobs = bench_blobs(&mut random);
                    let images = Images::default();
                    let tiles = if without_background {
                        Some(HashMap::new())
                    } else {
                        bench_tiles(&images, &blobs, |text| {
                            let _ = phase.try_set(Phase::Preparing(text));
                        })
                        .await
                    };
                    tiles.map(|tiles| {
                        let map = GameMap {
                            id: bench_id::<MapId>(0, 0),
                            location: None,
                            name: "Banc de mesure".into(),
                            width: SIDE,
                            height: SIDE,
                            background: BackgroundState::Ready,
                            background_color: "#7d8f5c".into(),
                            grid: MapGrid {
                                kind: GridKind::Square,
                                size: 100,
                                color: "#000000".into(),
                                opacity: 20,
                            },
                            scale: MapScale::default(),
                            shown_to_players: true,
                            fog: true,
                        };
                        let prepared = Rc::new(Bench {
                            map,
                            tiles,
                            elements,
                            fog_grid,
                            fog,
                            images,
                            renderer: Renderer::default(),
                        });
                        let _ = bench.try_set_value(Some(prepared.clone()));
                        prepared
                    })
                }
            };
            let (Some(prepared), Some(canvas)) = (prepared, canvas_ref.get_untracked()) else {
                let _ = phase.try_set(Phase::Failed);
                return;
            };
            if phase.try_set(Phase::Running(0.0)).is_some() {
                return;
            }
            run(prepared, canvas, move |progress, done| {
                let _ = results.try_set(done);
                let _ = phase.try_set(match progress {
                    Some(share) => Phase::Running(share),
                    None => Phase::Done,
                });
            });
        });
    };

    if query.with_untracked(|q| q.get("auto").is_some()) {
        Effect::new(move |_| start());
    }

    let busy = move || matches!(phase.get(), Phase::Preparing(_) | Phase::Running(_));
    let status = move || match phase.get() {
        Phase::Idle => String::new(),
        Phase::Preparing(text) => text,
        Phase::Running(share) => format!("Mesure en cours : {:.0} %…", share * 100.0),
        Phase::Done => "Mesure terminée.".into(),
        Phase::Failed => "Ce navigateur n'a pas pu préparer la carte de mesure.".into(),
    };
    let device = move || {
        let window = web_sys::window();
        let ratio = window.as_ref().map_or(1.0, |w| w.device_pixel_ratio());
        let size = canvas_ref
            .get()
            .map(|c| (c.client_width(), c.client_height()))
            .unwrap_or_default();
        format!(
            "Zone de dessin : {} × {} pixels à l'écran, densité {} (soit {} × {} pixels dessinés).",
            size.0,
            size.1,
            ms(ratio),
            (f64::from(size.0) * ratio).round(),
            (f64::from(size.1) * ratio).round()
        )
    };
    let summary = move || {
        let refresh = REFRESH.with(|r| *r.borrow());
        let screen = if refresh > 0.0 { 1000.0 / refresh } else { 0.0 };
        let target = screen.min(60.0);
        let rows = results.get();
        let verdict = move |m: &Measure| {
            if screen < BACKGROUND_HZ {
                "?"
            } else if m.fps >= target * 0.95 {
                "oui"
            } else {
                "non"
            }
        };
        (rows, screen, target, verdict)
    };

    view! {
        <section class="page">
            <header class="page-header">
                <div>
                    <p class="kicker">"Cet appareil"</p>
                    <h1>"Banc de mesure des cartes"</h1>
                </div>
            </header>
            <div class="panel">
                <p>
                    "Une carte de 8 000 × 8 000 pixels avec son fond en tuiles, "
                    "2 000 éléments (zones, routes, rivières, villes, symboles, textes) "
                    "et un brouillard est dessinée par le moteur des cartes de JDR Tool, "
                    "le même que l'éditeur et la carte des joueurs. Cinq scénarios "
                    "enchaînent 240 images chacun. La carte est fabriquée dans ce "
                    "navigateur : rien n'est envoyé au serveur."
                </p>
                <p class="muted">
                    "L'objectif est 60 images par seconde sur un téléphone de milieu de "
                    "gamme. Laissez la page au premier plan pendant la mesure (environ "
                    "une demi-minute, plus la préparation du fond)."
                </p>
                <div class="actions">
                    <button
                        type="button"
                        class="button"
                        on:click=move |_| start()
                        disabled=busy
                    >
                        {move || if results.with(Vec::is_empty) { "Lancer la mesure" } else { "Relancer la mesure" }}
                    </button>
                    <span class="muted" role="status">{status}</span>
                </div>
            </div>
            <canvas class="bench-canvas" node_ref=canvas_ref></canvas>
            <Show when=move || !results.with(Vec::is_empty)>
                {move || {
                    let (rows, screen, target, verdict) = summary();
                    view! {
                        <div class="panel">
                            <h2>"Résultats"</h2>
                            <p class="muted">
                                {format!(
                                    "Cadence de l'écran : {} images par seconde ; objectif retenu : {} images par seconde.",
                                    screen.round(),
                                    target.round()
                                )}
                                " "
                                {device}
                            </p>
                            <Show when=move || { screen < BACKGROUND_HZ }>
                                <p class="notice notice-error">
                                    "L'écran n'a été rafraîchi que "
                                    {format!("{:.0}", screen)}
                                    " fois par seconde : la page n'était sans doute pas au                                      premier plan. Ces cadences ne reflètent pas l'appareil ;                                      relancez la mesure en gardant la page affichée."
                                </p>
                            </Show>
                            <table class="stat-table bench-table">
                                <thead>
                                    <tr>
                                        <th scope="col">"Scénario"</th>
                                        <th scope="col">"Images par seconde"</th>
                                        <th scope="col">"Images en retard"</th>
                                        <th scope="col">"Dessin, médiane"</th>
                                        <th scope="col">"Dessin, 95 %"</th>
                                        <th scope="col">"Dessin, pire"</th>
                                        <th scope="col">"Fluide ?"</th>
                                    </tr>
                                </thead>
                                <tbody>
                                    {rows
                                        .iter()
                                        .map(|m| {
                                            view! {
                                                <tr>
                                                    <th scope="row">{m.name}</th>
                                                    <td>{format!("{:.0}", m.fps)}</td>
                                                    <td>{format!("{} sur {}", m.late, FRAMES - 1)}</td>
                                                    <td>{format!("{} ms", ms(percentile(&m.draws, 0.5)))}</td>
                                                    <td>{format!("{} ms", ms(percentile(&m.draws, 0.95)))}</td>
                                                    <td>{format!("{} ms", ms(percentile(&m.draws, 1.0)))}</td>
                                                    <td>{verdict(m)}</td>
                                                </tr>
                                            }
                                        })
                                        .collect_view()}
                                </tbody>
                            </table>
                            <p class="muted">
                                "« Dessin » : temps passé par le moteur à préparer l'image. "
                                "« Images par seconde » : cadence réellement obtenue, "
                                "affichage compris ; elle ne peut dépasser celle de l'écran."
                            </p>
                        </div>
                    }
                }}
            </Show>
        </section>
    }
}
