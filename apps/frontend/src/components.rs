//! Composants partagés entre l'espace MJ et l'espace joueur.

use jdr_core::{AssetId, CampaignStatus, FieldError, ImageFormat, MembershipStatus};
use jdr_shared::routes;
use leptos::prelude::*;
use web_sys::HtmlInputElement;

use crate::api::ClientError;

/// Message d'erreur du champ `name`, s'il y en a un.
fn error_for(
    errors: RwSignal<Vec<FieldError>>,
    name: &'static str,
) -> impl Fn() -> Option<String> + Copy {
    move || {
        errors.with(|list| {
            list.iter()
                .find(|error| error.field == name)
                .map(|error| error.message.clone())
        })
    }
}

/// Champ de texte sur une ligne, avec son libellé et son erreur éventuelle.
#[component]
pub fn TextField(
    label: &'static str,
    name: &'static str,
    value: RwSignal<String>,
    errors: RwSignal<Vec<FieldError>>,
    #[prop(optional)] placeholder: &'static str,
    #[prop(optional)] hint: &'static str,
    /// Type du champ (`text` par défaut, `password`…).
    #[prop(default = "text")]
    input_type: &'static str,
    #[prop(default = "off")] autocomplete: &'static str,
) -> impl IntoView {
    let error = error_for(errors, name);
    view! {
        <label class="field">
            <span class="field-label">{label}</span>
            <input
                type=input_type
                class="input"
                class:invalid=move || error().is_some()
                name=name
                placeholder=placeholder
                autocomplete=autocomplete
                bind:value=value
            />
            {(!hint.is_empty()).then(|| view! { <span class="field-hint">{hint}</span> })}
            {move || error().map(|message| view! { <span class="field-error">{message}</span> })}
        </label>
    }
}

/// Champ de texte multiligne.
#[component]
pub fn TextArea(
    label: &'static str,
    name: &'static str,
    value: RwSignal<String>,
    errors: RwSignal<Vec<FieldError>>,
    #[prop(optional)] placeholder: &'static str,
    #[prop(optional)] hint: &'static str,
    #[prop(default = 5)] rows: u32,
) -> impl IntoView {
    let error = error_for(errors, name);
    view! {
        <label class="field">
            <span class="field-label">{label}</span>
            <textarea
                class="input"
                class:invalid=move || error().is_some()
                name=name
                rows=rows
                placeholder=placeholder
                prop:value=move || value.get()
                on:input=move |ev| value.set(event_target_value(&ev))
            ></textarea>
            {(!hint.is_empty()).then(|| view! { <span class="field-hint">{hint}</span> })}
            {move || error().map(|message| view! { <span class="field-error">{message}</span> })}
        </label>
    }
}

/// Pastille indiquant l'état d'une campagne.
#[component]
pub fn StatusBadge(#[prop(into)] status: Signal<CampaignStatus>) -> impl IntoView {
    view! {
        <span class=move || format!("badge badge-{}", status.get().as_str())>
            {move || status.get().label()}
        </span>
    }
}

/// Pastille indiquant où en est un joueur avec une campagne.
#[component]
pub fn MembershipBadge(#[prop(into)] status: Signal<MembershipStatus>) -> impl IntoView {
    view! {
        <span class=move || format!("badge badge-member-{}", status.get().as_str())>
            {move || status.get().label()}
        </span>
    }
}

/// Encart d'erreur.
#[component]
pub fn ErrorNotice(error: ClientError) -> impl IntoView {
    view! {
        <div class="notice notice-error" role="alert">
            <strong>"Une erreur est survenue. "</strong>
            {error.message}
        </div>
    }
}

/// Indicateur de chargement.
#[component]
pub fn Loading() -> impl IntoView {
    view! { <p class="loading" role="status">"Chargement…"</p> }
}

/// Bouton qui ouvre le choix d'une image sur l'appareil (PNG, JPEG, WebP, GIF).
#[component]
pub fn ImagePicker(
    #[prop(into)] label: Signal<&'static str>,
    on_pick: impl Fn(web_sys::File) + 'static,
    #[prop(into)] busy: Signal<bool>,
) -> impl IntoView {
    view! {
        <label class="button button-small file-button" class:disabled=move || busy.get()>
            {move || if busy.get() { "Envoi…" } else { label.get() }}
            <input
                type="file"
                class="visually-hidden"
                accept=ImageFormat::accept_attribute()
                disabled=move || busy.get()
                on:change=move |ev| {
                    let input: HtmlInputElement = event_target(&ev);
                    if let Some(file) = input.files().and_then(|files| files.get(0)) {
                        on_pick(file);
                    }
                    // Pour pouvoir choisir à nouveau le même fichier.
                    input.set_value("");
                }
            />
        </label>
    }
}

/// Portrait d'un personnage, ou son initiale à défaut d'image.
#[component]
pub fn Portrait(
    #[prop(into)] image: Signal<Option<AssetId>>,
    #[prop(into)] name: Signal<String>,
    /// `portrait-small` ou `portrait-large` ; taille moyenne par défaut.
    #[prop(optional)]
    size: &'static str,
) -> impl IntoView {
    let initial = move || {
        name.with(|name| name.chars().next().map(|c| c.to_uppercase().to_string()))
            .unwrap_or_default()
    };
    view! {
        {move || match image.get() {
            Some(id) => view! {
                <img class=format!("portrait {size}") src=routes::asset(id) alt="" loading="lazy" />
            }
            .into_any(),
            None => view! {
                <span class=format!("portrait portrait-empty {size}") aria-hidden="true">{initial}</span>
            }
            .into_any(),
        }}
    }
}
