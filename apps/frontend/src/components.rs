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
        <FilePicker
            label=label
            accept=ImageFormat::accept_attribute()
            on_pick=on_pick
            busy=busy
            class="button button-small file-button"
        />
    }
}

/// Bouton qui ouvre le choix d'un fichier sur l'appareil.
#[component]
pub fn FilePicker(
    #[prop(into)] label: Signal<&'static str>,
    /// Types acceptés (attribut `accept`).
    #[prop(into)]
    accept: String,
    on_pick: impl Fn(web_sys::File) + 'static,
    #[prop(into)] busy: Signal<bool>,
    /// Classes du bouton.
    class: &'static str,
) -> impl IntoView {
    view! {
        <label class=class class:disabled=move || busy.get()>
            {move || if busy.get() { "Envoi…" } else { label.get() }}
            <input
                type="file"
                class="visually-hidden"
                accept=accept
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

/// Taille d'un fichier, lisible : « 840 octets », « 12 Ko », « 4,2 Mo ».
pub fn format_size(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    let bytes_f = bytes as f64;
    let (value, unit) = if bytes_f < KIB {
        return format!("{bytes} octets");
    } else if bytes_f < KIB * KIB {
        (bytes_f / KIB, "Ko")
    } else if bytes_f < KIB * KIB * KIB {
        (bytes_f / (KIB * KIB), "Mo")
    } else {
        (bytes_f / (KIB * KIB * KIB), "Go")
    };
    let text = if value < 10.0 {
        format!("{value:.1}")
    } else {
        format!("{value:.0}")
    };
    format!("{} {unit}", text.replace('.', ","))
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

/// Le nom du MJ à montrer aux joueurs, ou rien s'il n'en a pas encore choisi :
/// « Maître du jeu : Maître du jeu » n'apprend rien à personne.
pub fn chosen_gm_name(name: &str) -> Option<String> {
    (name != jdr_core::Role::Gm.label()).then(|| name.to_owned())
}
