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
}
