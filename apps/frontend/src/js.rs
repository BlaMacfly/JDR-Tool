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

    /// Origine de la page (`http://hôte:port`), pour composer des liens à partager.
    pub fn page_origin() -> String;

    /// Vrai si la page est ouverte par une adresse de cette machine seulement.
    pub fn page_is_loopback() -> bool;
}
