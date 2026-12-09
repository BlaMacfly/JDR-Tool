//! Composants partagés entre l'espace MJ et l'espace joueur.

use jdr_core::{CampaignStatus, FieldError, MembershipStatus};
use leptos::prelude::*;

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
