//! Les quelques appels aux API du navigateur dont l'interface a besoin.

use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = r#"
export async function copy_text(text) {
    await navigator.clipboard.writeText(text);
}

export function format_date(iso) {
    const date = new Date(iso);
    if (Number.isNaN(date.getTime())) return iso;
    return date.toLocaleString('fr-FR', { dateStyle: 'long', timeStyle: 'short' });
}

export function format_day(iso) {
    const date = new Date(iso);
    if (Number.isNaN(date.getTime())) return iso;
    return date.toLocaleDateString('fr-FR', { dateStyle: 'long' });
}

export function format_time(iso) {
    const date = new Date(iso);
    if (Number.isNaN(date.getTime())) return iso;
    return date.toLocaleTimeString('fr-FR', { hour: '2-digit', minute: '2-digit' });
}

export function local_input_to_iso(value) {
    if (!value) return '';
    const date = new Date(value);
    return Number.isNaN(date.getTime()) ? '' : date.toISOString();
}

export function iso_to_local_input(iso) {
    const date = new Date(iso);
    if (Number.isNaN(date.getTime())) return '';
    const pad = (n) => String(n).padStart(2, '0');
    return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`
        + `T${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

export function page_origin() {
    return window.location.origin;
}

export function page_is_loopback() {
    const host = window.location.hostname;
    return host === 'localhost' || host === '[::1]' || host === '::1' || host.startsWith('127.');
}

export function storage_get(key) {
    try {
        return window.localStorage.getItem(key);
    } catch (_) {
        return null;
    }
}

export function storage_set(key, value) {
    try {
        window.localStorage.setItem(key, value);
    } catch (_) {
        // Stockage refusé (navigation privée…) : le réglage vaut pour la page.
    }
}

export function play_sound(src, volume) {
    if (volume <= 0) return;
    const audio = new Audio(src);
    audio.volume = Math.min(1, volume);
    audio.play().catch(() => {});
}

// Musique d'ambiance : une seule à la fois, bouclée. Un joueur qui arrive en
// cours de route l'entend où en sont les autres (à l'écart des horloges près).
let music = null;

function music_apply(enabled) {
    if (!music) return Promise.resolve(true);
    if (!enabled) {
        music.audio.pause();
        return Promise.resolve(true);
    }
    if (!music.audio.paused) return Promise.resolve(true);
    // Refusé tant que l'utilisateur n'a pas touché la page : il faudra un clic.
    return music.audio.play().then(() => true, () => false);
}

export function music_set(src, started_ms, volume, enabled) {
    const key = src ? `${src}|${started_ms}` : '';
    if (music && music.key === key) {
        music.audio.volume = Math.min(1, volume);
        return music_apply(enabled);
    }
    if (music) {
        music.audio.pause();
        music.audio.removeAttribute('src');
        music.audio.load();
        music = null;
    }
    // Musique coupée dans les réglages : rien à télécharger.
    if (!src || !enabled) return Promise.resolve(true);
    const audio = new Audio(src);
    audio.loop = true;
    audio.preload = 'auto';
    audio.volume = Math.min(1, volume);
    audio.addEventListener('loadedmetadata', () => {
        const duration = audio.duration;
        if (Number.isFinite(duration) && duration > 0) {
            audio.currentTime = (Math.max(0, Date.now() - started_ms) / 1000) % duration;
        }
    }, { once: true });
    music = { key, audio };
    return music_apply(enabled);
}

export function music_resume() {
    return music_apply(true);
}
"#)]
extern "C" {
    /// Copie un texte dans le presse-papiers. Échoue si le navigateur le refuse.
    #[wasm_bindgen(catch)]
    pub async fn copy_text(text: &str) -> Result<(), JsValue>;

    /// Met en forme une date RFC 3339 dans le fuseau de l'utilisateur.
    pub fn format_date(iso: &str) -> String;

    /// Met en forme le jour d'une date RFC 3339, sans l'heure.
    pub fn format_day(iso: &str) -> String;

    /// Heure et minutes d'une date RFC 3339, dans le fuseau de l'utilisateur.
    pub fn format_time(iso: &str) -> String;

    /// Valeur d'un champ `datetime-local` (heure locale de l'utilisateur) en
    /// date RFC 3339 ; chaîne vide si le champ est vide ou invalide.
    pub fn local_input_to_iso(value: &str) -> String;

    /// Date RFC 3339 en valeur de champ `datetime-local`, dans le fuseau de
    /// l'utilisateur.
    pub fn iso_to_local_input(iso: &str) -> String;

    /// Origine de la page (`http://hôte:port`), pour composer des liens à partager.
    pub fn page_origin() -> String;

    /// Vrai si la page est ouverte par une adresse de cette machine seulement.
    pub fn page_is_loopback() -> bool;

    /// Valeur gardée dans le stockage du navigateur, s'il y en a une.
    pub fn storage_get(key: &str) -> Option<String>;

    /// Garde une valeur dans le stockage du navigateur (sans effet s'il est
    /// refusé).
    pub fn storage_set(key: &str, value: &str);

    /// Joue un son court, sans attendre ; `volume` de 0 à 1.
    pub fn play_sound(src: &str, volume: f64);

    /// Joue en boucle la musique `src` (adresse vide : coupe la musique),
    /// commencée à `started_ms` (millisecondes depuis 1970) ; ne fait que
    /// changer le volume si c'est déjà elle. Faux si le navigateur attend un
    /// geste de l'utilisateur pour la lancer.
    pub async fn music_set(src: &str, started_ms: f64, volume: f64, enabled: bool) -> JsValue;

    /// Relance la musique en cours, après un clic. Faux si c'est encore refusé.
    pub async fn music_resume() -> JsValue;
}
