//! Interface de JDR Tool.
//!
//! Une seule interface, compilée en WebAssembly, sert le navigateur, la fenêtre
//! de l'application de bureau et (phase 8) l'application Android. Elle ne
//! contient aucune règle métier propre : elle réutilise `jdr-core` pour valider
//! les saisies et parle au serveur via le protocole de `jdr-shared`.

mod api;
mod app;
mod audio;
mod auth;
mod components;
mod graph;
mod js;
mod live;
mod map_canvas;
mod pages;

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(app::App);
}
