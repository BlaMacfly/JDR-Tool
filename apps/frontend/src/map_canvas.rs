//! Dessin d'une carte sur un canvas 2D : fond en tuiles, grille, éléments,
//! brouillard, sélection et tracés en cours. Commun à l'éditeur du MJ et à la
//! carte du joueur.
//!
//! Le fond n'est jamais chargé en entier : seules les tuiles à l'écran, au
//! niveau de détail utile pour le zoom, sont demandées (le niveau le plus
//! grossier, une seule tuile, sert d'attente). Les éléments hors de l'écran ne
//! sont pas dessinés.

use std::cell::RefCell;
use std::collections::HashMap;
use std::f64::consts::{PI, TAU};
use std::rc::Rc;

use jdr_core::maps::{TILE_SIZE, tile_bounds, tile_grid, tile_levels};
use jdr_core::{
    AssetId, ElementKind, FogGrid, FogMask, GameMap, GridKind, MapElement, MapElementId, MapPoint,
    Rect, Shape,
};
use jdr_shared::routes;
use wasm_bindgen::{Clamped, JsCast};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, HtmlImageElement, ImageData};

pub const ZOOM_MIN: f64 = 0.01;
pub const ZOOM_MAX: f64 = 8.0;
/// Côté des poignées de sélection, en pixels d'écran.
pub const HANDLE: f64 = 9.0;

// Niveau de détail, en pixels d'écran. Une carte vue de loin montre des
// milliers d'éléments minuscules : les dessiner en entier coûte cher (textes,
// polices, pointillés) sans rien montrer de plus.

/// Un symbole plus petit n'est plus qu'un point de sa couleur (ni signe ni
/// nom), et ces points sont dessinés par lots.
const DOT_PX: f64 = 8.0;
/// Le signe dans un symbole (♜, ☠…) n'est dessiné qu'à partir de cette taille.
const GLYPH_PX: f64 = 6.0;
/// Un texte plus petit est illisible : il n'est pas dessiné.
const TEXT_MIN_PX: f64 = 5.0;
/// Un trait plus fin est tracé plein : des pointillés plus fins qu'un pixel
/// ne se voient pas et coûtent cher.
const DASH_MIN_PX: f64 = 1.5;
/// Rayon minimal d'un point, pour qu'il reste visible.
const DOT_RADIUS_MIN_PX: f64 = 1.5;

/// Ce que montre l'écran : le point de la carte en haut à gauche et le zoom
/// (pixels d'écran par pixel de carte).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    pub ox: f64,
    pub oy: f64,
    pub zoom: f64,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            ox: 0.0,
            oy: 0.0,
            zoom: 1.0,
        }
    }
}

impl Viewport {
    pub fn to_map(self, sx: f64, sy: f64) -> MapPoint {
        MapPoint(self.ox + sx / self.zoom, self.oy + sy / self.zoom)
    }

    pub fn to_screen(self, p: MapPoint) -> (f64, f64) {
        ((p.0 - self.ox) * self.zoom, (p.1 - self.oy) * self.zoom)
    }

    /// La carte entière, centrée dans un écran de `w` × `h`.
    pub fn fit(map_w: f64, map_h: f64, w: f64, h: f64) -> Self {
        let zoom = ((w / map_w).min(h / map_h) * 0.95).clamp(ZOOM_MIN, ZOOM_MAX);
        Self {
            ox: map_w / 2.0 - w / 2.0 / zoom,
            oy: map_h / 2.0 - h / 2.0 / zoom,
            zoom,
        }
    }

    /// Zoome d'un facteur en gardant fixe le point d'écran (`sx`, `sy`).
    pub fn zoom_at(&mut self, sx: f64, sy: f64, factor: f64) {
        let p = self.to_map(sx, sy);
        self.zoom = (self.zoom * factor).clamp(ZOOM_MIN, ZOOM_MAX);
        self.ox = p.0 - sx / self.zoom;
        self.oy = p.1 - sy / self.zoom;
    }

    /// La partie de la carte visible dans un écran de `w` × `h`.
    pub fn visible(&self, w: f64, h: f64) -> Rect {
        Rect {
            x: self.ox,
            y: self.oy,
            width: w / self.zoom,
            height: h / self.zoom,
        }
    }
}

/// Images chargées (tuiles du fond), partagées entre les dessins.
#[derive(Clone, Default)]
pub struct Images(Rc<RefCell<HashMap<AssetId, HtmlImageElement>>>);

impl Images {
    /// Range une image déjà chargée (banc de mesure).
    pub fn insert(&self, id: AssetId, image: HtmlImageElement) {
        self.0.borrow_mut().insert(id, image);
    }

    /// L'image si elle est prête ; sinon son chargement est lancé et
    /// `on_load` sera appelé à son arrivée.
    fn get(&self, id: AssetId, on_load: &Rc<dyn Fn()>) -> Option<HtmlImageElement> {
        if let Some(image) = self.0.borrow().get(&id) {
            return (image.complete() && image.natural_width() > 0).then(|| image.clone());
        }
        let image = HtmlImageElement::new().ok()?;
        let callback = on_load.clone();
        let notify = wasm_bindgen::closure::Closure::once_into_js(move || callback());
        image.set_onload(Some(notify.unchecked_ref()));
        image.set_src(&routes::asset(id));
        self.0.borrow_mut().insert(id, image);
        None
    }
}

/// Brouillard à dessiner : les cellules visibles, et l'opacité de ce qui ne
/// l'est pas (opaque pour un joueur, voilé pour le MJ).
pub struct FogLayer<'a> {
    pub grid: FogGrid,
    pub visible: &'a FogMask,
    /// Change dès que le masque change (le dessin du brouillard est gardé).
    pub version: u64,
    pub opaque: bool,
}

/// Tracé en cours : points posés, et la position du pointeur.
pub struct Sketch<'a> {
    pub points: &'a [MapPoint],
    pub hover: Option<MapPoint>,
    pub closed: bool,
    pub color: &'a str,
}

/// Forme provisoire dessinée par-dessus (brouillard, règle).
#[derive(Debug, Clone, PartialEq)]
pub enum Overlay {
    Rect(Rect),
    Ellipse(MapPoint, f64, f64),
    Ruler(MapPoint, MapPoint, String),
}

/// Tout ce qu'il faut pour dessiner la carte.
pub struct Scene<'a> {
    pub map: &'a GameMap,
    /// Tuiles du fond par (niveau, colonne, ligne).
    pub tiles: &'a HashMap<(u8, u32, u32), AssetId>,
    /// Éléments à dessiner, dans l'ordre.
    pub elements: Vec<&'a MapElement>,
    pub selected: Option<MapElementId>,
    pub sketch: Option<Sketch<'a>>,
    pub overlay: Option<Overlay>,
    pub fog: Option<FogLayer<'a>>,
}

/// Dessine des scènes et garde ce qui coûte à refaire (le brouillard).
#[derive(Default)]
pub struct Renderer {
    fog: RefCell<Option<(u64, HtmlCanvasElement)>>,
}

fn context(canvas: &HtmlCanvasElement) -> Option<CanvasRenderingContext2d> {
    canvas
        .get_context("2d")
        .ok()
        .flatten()
        .and_then(|c| c.dyn_into().ok())
}

fn now() -> f64 {
    web_sys::window()
        .and_then(|w| w.performance())
        .map_or(0.0, |p| p.now())
}

/// Couleur `#rrggbb` avec une transparence.
fn rgba(color: &str, alpha: f64) -> String {
    let hex = color.trim_start_matches('#');
    let channel = |i: usize| u8::from_str_radix(hex.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0);
    format!(
        "rgba({}, {}, {}, {alpha})",
        channel(0),
        channel(2),
        channel(4)
    )
}

impl Renderer {
    /// Ajuste le canvas à sa taille affichée et dessine la scène. Renvoie la
    /// durée du dessin, en millisecondes.
    pub fn draw(
        &self,
        canvas: &HtmlCanvasElement,
        scene: &Scene<'_>,
        view: &Viewport,
        images: &Images,
        on_load: &Rc<dyn Fn()>,
    ) -> f64 {
        let started = now();
        let Some(ctx) = context(canvas) else {
            return 0.0;
        };
        let ratio = web_sys::window().map_or(1.0, |w| w.device_pixel_ratio());
        let (w, h) = (
            f64::from(canvas.client_width()),
            f64::from(canvas.client_height()),
        );
        let (pw, ph) = ((w * ratio).round() as u32, (h * ratio).round() as u32);
        if canvas.width() != pw || canvas.height() != ph {
            canvas.set_width(pw);
            canvas.set_height(ph);
        }
        let _ = ctx.set_transform(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
        ctx.set_fill_style_str("#0b0e19");
        ctx.fill_rect(0.0, 0.0, f64::from(pw), f64::from(ph));
        let z = view.zoom * ratio;
        let _ = ctx.set_transform(z, 0.0, 0.0, z, -view.ox * z, -view.oy * z);

        let map = scene.map;
        let (mw, mh) = (f64::from(map.width), f64::from(map.height));
        let seen = view.visible(w, h);
        ctx.set_fill_style_str(&map.background_color);
        ctx.fill_rect(0.0, 0.0, mw, mh);
        self.draw_tiles(&ctx, scene, view, &seen, images, on_load);
        draw_grid(&ctx, map, view, &seen);
        let pen = Pen {
            ctx: &ctx,
            view: *view,
            ratio,
        };
        let no_dash = js_array(&[]);
        let mut dots = Dots::default();
        for element in &scene.elements {
            if !element.bounds().intersects(&seen) {
                continue;
            }
            let screen = element.size * view.zoom;
            if element.kind.shape() == Shape::Point && screen < DOT_PX {
                if element.kind == ElementKind::Label {
                    if screen >= TEXT_MIN_PX {
                        dots.flush(&ctx);
                        draw_element(&pen, element, &no_dash);
                    }
                } else {
                    let r = (element.size / 2.0).max(DOT_RADIUS_MIN_PX / view.zoom);
                    dots.push(element, r);
                }
                continue;
            }
            // L'ordre d'affichage est gardé : les points en attente passent
            // avant l'élément suivant.
            dots.flush(&ctx);
            draw_element(&pen, element, &no_dash);
        }
        dots.flush(&ctx);
        if let Some(fog) = &scene.fog {
            self.draw_fog(&ctx, fog);
        }
        // Bord de la carte.
        ctx.set_stroke_style_str("rgba(200, 148, 58, 0.6)");
        ctx.set_line_width(1.0 / view.zoom);
        ctx.set_line_dash(&js_array(&[])).ok();
        ctx.stroke_rect(0.0, 0.0, mw, mh);

        if let Some(id) = scene.selected
            && let Some(element) = scene.elements.iter().find(|e| e.id == id)
        {
            draw_selection(&ctx, element, view);
        }
        if let Some(sketch) = &scene.sketch {
            draw_sketch(&ctx, sketch, view);
        }
        if let Some(overlay) = &scene.overlay {
            draw_overlay(&pen, overlay);
        }
        now() - started
    }

    fn draw_tiles(
        &self,
        ctx: &CanvasRenderingContext2d,
        scene: &Scene<'_>,
        view: &Viewport,
        seen: &Rect,
        images: &Images,
        on_load: &Rc<dyn Fn()>,
    ) {
        if scene.tiles.is_empty() {
            return;
        }
        let map = scene.map;
        let levels = tile_levels(map.width, map.height);
        // Un pixel de tuile du niveau L couvre 2^L pixels de carte.
        let wanted = (1.0 / view.zoom).log2().floor().max(0.0) as u8;
        let level = wanted.min(levels - 1);
        ctx.set_image_smoothing_enabled(true);
        // Le niveau le plus grossier d'abord, en attendant les autres.
        for draw_level in [levels - 1, level] {
            if draw_level == levels - 1 && level == levels - 1 && draw_level != level {
                continue;
            }
            let (cols, rows) = tile_grid(map.width, map.height, draw_level);
            let span = f64::from(TILE_SIZE) * f64::from(1u32 << draw_level);
            let c0 = (seen.x / span).floor().max(0.0) as u32;
            let r0 = (seen.y / span).floor().max(0.0) as u32;
            let c1 = ((seen.right() / span).ceil() as u32).min(cols);
            let r1 = ((seen.bottom() / span).ceil() as u32).min(rows);
            for row in r0..r1 {
                for col in c0..c1 {
                    let Some(asset) = scene.tiles.get(&(draw_level, col, row)) else {
                        continue;
                    };
                    let Some(image) = images.get(*asset, on_load) else {
                        continue;
                    };
                    let rect = tile_bounds(map.width, map.height, draw_level, col, row);
                    let _ = ctx.draw_image_with_html_image_element_and_dw_and_dh(
                        &image,
                        rect.x,
                        rect.y,
                        rect.width,
                        rect.height,
                    );
                }
            }
            if draw_level == level {
                break;
            }
        }
    }

    fn draw_fog(&self, ctx: &CanvasRenderingContext2d, fog: &FogLayer<'_>) {
        let mut cache = self.fog.borrow_mut();
        let fresh = cache
            .as_ref()
            .is_none_or(|(version, _)| *version != fog.version);
        if fresh {
            let Some(canvas) = fog_canvas(fog) else {
                return;
            };
            *cache = Some((fog.version, canvas));
        }
        let Some((_, canvas)) = cache.as_ref() else {
            return;
        };
        let cell = f64::from(fog.grid.cell);
        // Bords nets pour un joueur : rien ne doit déborder d'une cellule
        // cachée ; adoucis pour le MJ.
        ctx.set_image_smoothing_enabled(!fog.opaque);
        ctx.set_global_alpha(if fog.opaque { 1.0 } else { 0.55 });
        let _ = ctx.draw_image_with_html_canvas_element_and_dw_and_dh(
            canvas,
            0.0,
            0.0,
            f64::from(fog.grid.cols) * cell,
            f64::from(fog.grid.rows) * cell,
        );
        ctx.set_global_alpha(1.0);
        ctx.set_image_smoothing_enabled(true);
    }
}

/// Le brouillard en image : un pixel par cellule, opaque si elle est cachée.
fn fog_canvas(fog: &FogLayer<'_>) -> Option<HtmlCanvasElement> {
    let document = web_sys::window()?.document()?;
    let canvas: HtmlCanvasElement = document.create_element("canvas").ok()?.dyn_into().ok()?;
    let (cols, rows) = (fog.grid.cols, fog.grid.rows);
    canvas.set_width(cols);
    canvas.set_height(rows);
    let ctx = context(&canvas)?;
    let mut data = vec![0u8; cols as usize * rows as usize * 4];
    for row in 0..rows {
        for col in 0..cols {
            let index = fog.grid.index(col, row);
            if !fog.visible.get(index) {
                let at = index * 4;
                data[at] = 12;
                data[at + 1] = 14;
                data[at + 2] = 24;
                data[at + 3] = 255;
            }
        }
    }
    let image = ImageData::new_with_u8_clamped_array_and_sh(Clamped(&data), cols, rows).ok()?;
    ctx.put_image_data(&image, 0.0, 0.0).ok()?;
    Some(canvas)
}

/// Points en attente (symboles vus de loin), groupés par couleur et opacité :
/// un tracé et un remplissage par groupe, au lieu de plusieurs appels par
/// élément.
#[derive(Default)]
struct Dots<'a> {
    groups: Vec<DotGroup<'a>>,
}

/// Couleur, opacité, et les points : centre et rayon.
type DotGroup<'a> = (&'a str, u8, Vec<(f64, f64, f64)>);

impl<'a> Dots<'a> {
    fn push(&mut self, e: &'a MapElement, r: f64) {
        let p = e.points[0];
        let dot = (p.0, p.1, r);
        match self
            .groups
            .iter_mut()
            .find(|(color, opacity, _)| *color == e.color && *opacity == e.opacity)
        {
            Some((_, _, dots)) => dots.push(dot),
            None => self.groups.push((&e.color, e.opacity, vec![dot])),
        }
    }

    fn flush(&mut self, ctx: &CanvasRenderingContext2d) {
        for (color, opacity, dots) in self.groups.drain(..) {
            ctx.set_global_alpha(f64::from(opacity) / 100.0);
            ctx.set_fill_style_str(color);
            ctx.begin_path();
            for (x, y, r) in dots {
                ctx.move_to(x + r, y);
                let _ = ctx.arc(x, y, r, 0.0, TAU);
            }
            ctx.fill();
        }
        ctx.set_global_alpha(1.0);
    }
}

fn js_array(values: &[f64]) -> wasm_bindgen::JsValue {
    let array = js_sys::Array::new();
    for value in values {
        array.push(&wasm_bindgen::JsValue::from_f64(*value));
    }
    array.into()
}

fn draw_grid(ctx: &CanvasRenderingContext2d, map: &GameMap, view: &Viewport, seen: &Rect) {
    let grid = &map.grid;
    let size = f64::from(grid.size);
    if grid.kind == GridKind::None || size * view.zoom < 6.0 {
        return;
    }
    let (mw, mh) = (f64::from(map.width), f64::from(map.height));
    let left = seen.x.max(0.0);
    let top = seen.y.max(0.0);
    let right = seen.right().min(mw);
    let bottom = seen.bottom().min(mh);
    if right <= left || bottom <= top {
        return;
    }
    ctx.save();
    ctx.begin_path();
    ctx.rect(0.0, 0.0, mw, mh);
    ctx.clip();
    ctx.set_stroke_style_str(&rgba(&grid.color, f64::from(grid.opacity) / 100.0));
    ctx.set_line_width(1.0 / view.zoom);
    ctx.begin_path();
    match grid.kind {
        GridKind::Square => {
            let mut x = (left / size).floor() * size;
            while x <= right {
                ctx.move_to(x, top);
                ctx.line_to(x, bottom);
                x += size;
            }
            let mut y = (top / size).floor() * size;
            while y <= bottom {
                ctx.move_to(left, y);
                ctx.line_to(right, y);
                y += size;
            }
        }
        GridKind::Hex => {
            // Hexagones à sommet plat : `size` de pointe à pointe.
            let r = size / 2.0;
            let hh = 3f64.sqrt() * r;
            let step = 1.5 * r;
            let c0 = ((left - r) / step).floor() as i64;
            let c1 = ((right + r) / step).ceil() as i64;
            for col in c0.max(0)..=c1 {
                let cx = col as f64 * step + r;
                let shift = if col % 2 == 1 { hh / 2.0 } else { 0.0 };
                let r0 = ((top - hh - shift) / hh).floor() as i64;
                let r1 = ((bottom + hh - shift) / hh).ceil() as i64;
                for row in r0.max(0)..=r1 {
                    let cy = row as f64 * hh + hh / 2.0 + shift;
                    for corner in 0..=6 {
                        let angle = PI / 3.0 * f64::from(corner);
                        let (px, py) = (cx + r * angle.cos(), cy + r * angle.sin());
                        if corner == 0 {
                            ctx.move_to(px, py);
                        } else {
                            ctx.line_to(px, py);
                        }
                    }
                }
            }
        }
        GridKind::None => {}
    }
    ctx.stroke();
    ctx.restore();
}

fn trace(ctx: &CanvasRenderingContext2d, points: &[MapPoint], closed: bool) {
    ctx.begin_path();
    for (index, p) in points.iter().enumerate() {
        if index == 0 {
            ctx.move_to(p.0, p.1);
        } else {
            ctx.line_to(p.0, p.1);
        }
    }
    if closed {
        ctx.close_path();
    }
}

/// Encre d'un texte.
#[derive(Clone, Copy)]
enum Ink<'a> {
    /// Nom lisible sur tout fond : lettres de cette couleur, contour clair.
    Label(&'a str),
    /// Signe d'un symbole : lettres pleines de cette couleur.
    Glyph(&'a str),
}

/// Dessine les textes en pixels d'écran entiers, quel que soit le zoom.
///
/// Un texte dessiné dans le repère de la carte change de taille réelle à
/// chaque image d'un zoom : le navigateur doit alors redessiner ses glyphes à
/// chaque image, ce qui ralentit nettement un zoom continu. Arrondie au pixel
/// et dessinée sans mise à l'échelle, une taille de texte reste dans le cache
/// des glyphes d'une image à l'autre.
struct Pen<'a> {
    ctx: &'a CanvasRenderingContext2d,
    view: Viewport,
    /// Pixels de l'appareil par pixel d'écran.
    ratio: f64,
}

impl Pen<'_> {
    /// `text` au point `at` de la carte, tourné de `rotation` (radians),
    /// décalé de `offset` et haut de `size` (en pixels de carte, dans le
    /// repère tourné). Rien sous `TEXT_MIN_PX` : illisible.
    fn text(
        &self,
        text: &str,
        at: MapPoint,
        rotation: f64,
        offset: (f64, f64),
        size: f64,
        ink: Ink<'_>,
    ) {
        let zoom = self.view.zoom;
        let px = (size * zoom).round();
        if text.is_empty() || px < TEXT_MIN_PX {
            return;
        }
        let ctx = self.ctx;
        let (sx, sy) = self.view.to_screen(at);
        let _ = ctx.set_transform(
            self.ratio,
            0.0,
            0.0,
            self.ratio,
            sx * self.ratio,
            sy * self.ratio,
        );
        if rotation != 0.0 {
            let _ = ctx.rotate(rotation);
        }
        let (x, y) = (offset.0 * zoom, offset.1 * zoom);
        ctx.set_text_align("center");
        ctx.set_text_baseline("middle");
        match ink {
            Ink::Label(color) => {
                ctx.set_font(&format!(
                    "600 {px}px \"Palatino Linotype\", Palatino, Georgia, serif"
                ));
                ctx.set_line_join("round");
                ctx.set_line_width(px * 0.22);
                ctx.set_stroke_style_str("rgba(250, 244, 228, 0.9)");
                let _ = ctx.stroke_text(text, x, y);
                ctx.set_fill_style_str(color);
                let _ = ctx.fill_text(text, x, y);
            }
            Ink::Glyph(color) => {
                ctx.set_font(&format!("{px}px serif"));
                ctx.set_fill_style_str(color);
                let _ = ctx.fill_text(text, x, y);
            }
        }
        // Retour au repère de la carte.
        let z = zoom * self.ratio;
        let _ = ctx.set_transform(z, 0.0, 0.0, z, -self.view.ox * z, -self.view.oy * z);
    }
}

/// Dessine un élément. `no_dash` : le tableau vide des traits pleins, créé
/// une fois par dessin.
fn draw_element(pen: &Pen<'_>, e: &MapElement, no_dash: &wasm_bindgen::JsValue) {
    let ctx = pen.ctx;
    let zoom = pen.view.zoom;
    ctx.save();
    ctx.set_global_alpha(f64::from(e.opacity) / 100.0);
    ctx.set_line_dash(no_dash).ok();
    let text_size = (e.size * 0.5).max(12.0 / zoom).min(e.size * 2.0 + 12.0);
    let dashed = e.size * zoom >= DASH_MIN_PX;
    match e.kind.shape() {
        Shape::Area => {
            trace(ctx, &e.points, true);
            let fill = match e.kind {
                ElementKind::Zone => 0.16,
                ElementKind::Territory => 0.22,
                _ => 0.32,
            };
            ctx.set_fill_style_str(&rgba(&e.color, fill));
            ctx.fill();
            if e.kind == ElementKind::Zone && dashed {
                ctx.set_line_dash(&js_array(&[e.size * 3.0, e.size * 2.0]))
                    .ok();
            }
            ctx.set_line_width(e.size);
            ctx.set_line_join("round");
            ctx.set_stroke_style_str(&e.color);
            ctx.stroke();
            let bounds = Rect::around(&e.points);
            let center = bounds.center();
            let s = (bounds.width.min(bounds.height) / 4.0).clamp(10.0, 120.0);
            let symbol = if s * zoom >= GLYPH_PX {
                e.kind.symbol()
            } else {
                ""
            };
            let tint = rgba(&e.color, 0.8);
            let lifted = if e.label.is_empty() { 0.0 } else { -s * 0.6 };
            pen.text(symbol, center, 0.0, (0.0, lifted), s, Ink::Glyph(&tint));
            let lowered = if symbol.is_empty() {
                0.0
            } else {
                text_size * 0.6
            };
            pen.text(
                &e.label,
                center,
                0.0,
                (0.0, lowered),
                text_size * 1.2,
                Ink::Label("#1c1408"),
            );
        }
        Shape::Line => {
            trace(ctx, &e.points, false);
            ctx.set_line_cap("round");
            ctx.set_line_join("round");
            ctx.set_line_width(e.size);
            match e.kind {
                ElementKind::Border if dashed => {
                    ctx.set_line_dash(&js_array(&[e.size * 2.5, e.size * 1.8]))
                        .ok();
                }
                ElementKind::Road if dashed => {
                    ctx.set_line_dash(&js_array(&[e.size * 4.0, e.size * 1.2]))
                        .ok();
                }
                _ => {}
            }
            ctx.set_stroke_style_str(&e.color);
            ctx.stroke();
            let middle = e.points[e.points.len() / 2];
            pen.text(
                &e.label,
                middle,
                0.0,
                (0.0, -e.size - text_size * 0.5),
                text_size,
                Ink::Label("#1c1408"),
            );
        }
        Shape::Point => {
            let p = e.points[0];
            let turn = e.rotation.to_radians();
            if e.kind == ElementKind::Label {
                pen.text(&e.label, p, turn, (0.0, 0.0), e.size, Ink::Label(&e.color));
            } else {
                let r = e.size / 2.0;
                ctx.translate(p.0, p.1).ok();
                ctx.rotate(turn).ok();
                ctx.begin_path();
                if e.kind == ElementKind::Marker {
                    // Épingle.
                    ctx.move_to(0.0, r);
                    ctx.arc(0.0, -r * 0.2, r * 0.8, PI * 0.8, PI * 2.2).ok();
                    ctx.close_path();
                } else {
                    ctx.arc(0.0, 0.0, r, 0.0, TAU).ok();
                }
                ctx.set_fill_style_str(&e.color);
                ctx.fill();
                ctx.set_line_width(r * 0.16);
                ctx.set_stroke_style_str("rgba(250, 244, 228, 0.95)");
                ctx.stroke();
                let symbol = if r * 1.1 * zoom < GLYPH_PX {
                    String::new()
                } else if e.kind == ElementKind::Character {
                    e.label
                        .chars()
                        .next()
                        .map(|c| c.to_uppercase().to_string())
                        .unwrap_or_else(|| "●".into())
                } else {
                    e.kind.symbol().to_owned()
                };
                let dy = if e.kind == ElementKind::Marker {
                    -r * 0.2
                } else {
                    0.0
                };
                pen.text(
                    &symbol,
                    p,
                    turn,
                    (0.0, dy + r * 0.05),
                    r * 1.1,
                    Ink::Glyph("#fdf8ec"),
                );
                pen.text(
                    &e.label,
                    p,
                    0.0,
                    (0.0, r + text_size * 0.75),
                    text_size,
                    Ink::Label("#1c1408"),
                );
            }
        }
    }
    ctx.restore();
}

/// Les poignées d'un élément sélectionné, en pixels d'écran :
/// (agrandir, tourner).
pub fn handles(element: &MapElement, view: &Viewport) -> ((f64, f64), (f64, f64)) {
    let b = element.bounds();
    let (x0, y0) = view.to_screen(MapPoint(b.x, b.y));
    let (x1, y1) = view.to_screen(MapPoint(b.right(), b.bottom()));
    ((x1, y1), ((x0 + x1) / 2.0, y0 - 22.0))
}

fn draw_selection(ctx: &CanvasRenderingContext2d, element: &MapElement, view: &Viewport) {
    let b = element.bounds();
    let px = 1.0 / view.zoom;
    ctx.save();
    ctx.set_line_width(1.5 * px);
    ctx.set_stroke_style_str("#f0cf8a");
    ctx.set_line_dash(&js_array(&[6.0 * px, 4.0 * px])).ok();
    ctx.stroke_rect(b.x, b.y, b.width, b.height);
    ctx.set_line_dash(&js_array(&[])).ok();
    if element.kind.shape() != Shape::Point {
        ctx.set_fill_style_str("#f0cf8a");
        for p in &element.points {
            ctx.fill_rect(p.0 - 3.0 * px, p.1 - 3.0 * px, 6.0 * px, 6.0 * px);
        }
    }
    // Poignées : agrandir (coin bas droit), tourner (au-dessus).
    let h = HANDLE * px;
    ctx.set_fill_style_str("#c8943a");
    ctx.fill_rect(b.right() - h / 2.0, b.bottom() - h / 2.0, h, h);
    let (cx, cy) = (b.x + b.width / 2.0, b.y - 22.0 * px);
    ctx.begin_path();
    ctx.move_to(cx, b.y);
    ctx.line_to(cx, cy);
    ctx.stroke();
    ctx.begin_path();
    ctx.arc(cx, cy, h / 2.0 + px, 0.0, TAU).ok();
    ctx.fill();
    ctx.restore();
}

fn draw_sketch(ctx: &CanvasRenderingContext2d, sketch: &Sketch<'_>, view: &Viewport) {
    let px = 1.0 / view.zoom;
    let mut points: Vec<MapPoint> = sketch.points.to_vec();
    if let Some(hover) = sketch.hover {
        points.push(hover);
    }
    if points.is_empty() {
        return;
    }
    ctx.save();
    trace(ctx, &points, sketch.closed && points.len() > 2);
    if sketch.closed && points.len() > 2 {
        ctx.set_fill_style_str(&rgba(sketch.color, 0.2));
        ctx.fill();
    }
    ctx.set_line_width(2.0 * px);
    ctx.set_stroke_style_str(sketch.color);
    ctx.set_line_dash(&js_array(&[5.0 * px, 4.0 * px])).ok();
    ctx.stroke();
    ctx.set_fill_style_str("#f0cf8a");
    for p in sketch.points {
        ctx.fill_rect(p.0 - 3.0 * px, p.1 - 3.0 * px, 6.0 * px, 6.0 * px);
    }
    ctx.restore();
}

fn draw_overlay(pen: &Pen<'_>, overlay: &Overlay) {
    let ctx = pen.ctx;
    let px = 1.0 / pen.view.zoom;
    ctx.save();
    ctx.set_line_width(2.0 * px);
    ctx.set_stroke_style_str("#f0cf8a");
    ctx.set_fill_style_str("rgba(240, 207, 138, 0.15)");
    ctx.set_line_dash(&js_array(&[6.0 * px, 4.0 * px])).ok();
    match overlay {
        Overlay::Rect(r) => {
            ctx.fill_rect(r.x, r.y, r.width, r.height);
            ctx.stroke_rect(r.x, r.y, r.width, r.height);
        }
        Overlay::Ellipse(c, rx, ry) => {
            ctx.begin_path();
            ctx.ellipse(c.0, c.1, rx.max(0.0), ry.max(0.0), 0.0, 0.0, TAU)
                .ok();
            ctx.fill();
            ctx.stroke();
        }
        Overlay::Ruler(a, b, text) => {
            ctx.begin_path();
            ctx.move_to(a.0, a.1);
            ctx.line_to(b.0, b.1);
            ctx.stroke();
            ctx.set_line_dash(&js_array(&[])).ok();
            let size = 15.0 * px;
            pen.text(
                text,
                MapPoint((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0),
                0.0,
                (0.0, -size),
                size,
                Ink::Label("#1c1408"),
            );
        }
    }
    ctx.restore();
}

// --------------------------------------------------------------------------
// Image de fond : lue sur l'appareil, découpée en tuiles par le navigateur.
// --------------------------------------------------------------------------

#[wasm_bindgen::prelude::wasm_bindgen(inline_js = r#"
export async function image_open(file, max_side) {
    let bitmap = await createImageBitmap(file);
    const side = Math.max(bitmap.width, bitmap.height);
    if (side > max_side) {
        const scale = max_side / side;
        const resized = await createImageBitmap(bitmap, 0, 0, bitmap.width, bitmap.height, {
            resizeWidth: Math.max(1, Math.round(bitmap.width * scale)),
            resizeHeight: Math.max(1, Math.round(bitmap.height * scale)),
            resizeQuality: 'high',
        });
        bitmap.close();
        bitmap = resized;
    }
    return bitmap;
}

export function tile_blob(bitmap, sx, sy, sw, sh, dw, dh) {
    const canvas = document.createElement('canvas');
    canvas.width = dw;
    canvas.height = dh;
    const ctx = canvas.getContext('2d');
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = 'high';
    ctx.drawImage(bitmap, sx, sy, sw, sh, 0, 0, dw, dh);
    return new Promise((resolve, reject) => {
        canvas.toBlob(
            (blob) => (blob ? resolve(blob) : reject(new Error('encodage impossible'))),
            'image/webp',
            0.9,
        );
    });
}
"#)]
extern "C" {
    #[wasm_bindgen(catch, js_name = image_open)]
    async fn image_open_js(
        file: &web_sys::File,
        max_side: u32,
    ) -> Result<wasm_bindgen::JsValue, wasm_bindgen::JsValue>;

    #[wasm_bindgen(catch, js_name = tile_blob)]
    #[allow(clippy::too_many_arguments)]
    async fn tile_blob_js(
        bitmap: &web_sys::ImageBitmap,
        sx: f64,
        sy: f64,
        sw: f64,
        sh: f64,
        dw: u32,
        dh: u32,
    ) -> Result<wasm_bindgen::JsValue, wasm_bindgen::JsValue>;
}

/// Ouvre une image de l'appareil, réduite si un côté dépasse `max_side`.
pub async fn image_open(file: &web_sys::File, max_side: u32) -> Option<web_sys::ImageBitmap> {
    image_open_js(file, max_side).await.ok()?.dyn_into().ok()
}

/// La partie (`sx`, `sy`, `sw`, `sh`) de l'image, ramenée à `dw` × `dh`
/// pixels et encodée (WebP, ou PNG si le navigateur ne sait pas).
pub async fn tile_blob(
    bitmap: &web_sys::ImageBitmap,
    source: Rect,
    dw: u32,
    dh: u32,
) -> Option<web_sys::Blob> {
    tile_blob_js(
        bitmap,
        source.x,
        source.y,
        source.width,
        source.height,
        dw,
        dh,
    )
    .await
    .ok()?
    .dyn_into()
    .ok()
}
