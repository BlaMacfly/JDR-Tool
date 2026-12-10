//! Réglages de l'appareil : le son (volumes, bruitages, musique d'ambiance).
//! Ouverts à tous, MJ comme joueurs ; gardés dans le navigateur.

use leptos::prelude::*;
use leptos_router::components::A;

use crate::audio::{AudioSettings, SoundEffect, use_audio};

#[component]
pub fn PreferencesPage() -> impl IntoView {
    let audio = use_audio();
    let settings = audio.settings;
    let reset = move |_| settings.set(AudioSettings::default());

    view! {
        <section class="page page-narrow">
            <header class="page-header">
                <div>
                    <p class="kicker">"Cet appareil"</p>
                    <h1>"Réglages"</h1>
                </div>
            </header>

            <div class="panel audio-panel">
                <h2>"Son"</h2>
                <p class="muted">
                    "Ces réglages ne valent que pour cet appareil et ce navigateur."
                </p>

                <Volume
                    label="Volume général"
                    value=Signal::derive(move || settings.with(|s| s.master))
                    on_set=move |value| settings.update(|s| s.master = value)
                    on_release=move |()| audio.preview(SoundEffect::Dice)
                />

                <fieldset class="choices audio-group">
                    <legend>"Effets sonores"</legend>
                    <Toggle
                        label="Jouer les effets sonores"
                        hint="Lancers de dés, journal, demandes, séances."
                        value=Signal::derive(move || settings.with(|s| s.effects))
                        on_set=move |on| settings.update(|s| s.effects = on)
                    />
                    <Volume
                        label="Volume des effets"
                        value=Signal::derive(move || settings.with(|s| s.effects_volume))
                        on_set=move |value| settings.update(|s| s.effects_volume = value)
                        on_release=move |()| audio.preview(SoundEffect::Dice)
                        disabled=Signal::derive(move || !settings.with(|s| s.effects))
                    />
                    <ul class="audio-effects">
                        {SoundEffect::ALL
                            .into_iter()
                            .map(|effect| view! {
                                <li class="audio-effect">
                                    <Toggle
                                        label=effect.label()
                                        hint=effect.hint()
                                        value=Signal::derive(move || {
                                            settings.with(|s| s.effect_on(effect))
                                        })
                                        on_set=move |on| settings.update(|s| *s.toggle(effect) = on)
                                        disabled=Signal::derive(move || !settings.with(|s| s.effects))
                                    />
                                    <button
                                        type="button"
                                        class="button button-small button-ghost"
                                        on:click=move |_| audio.preview(effect)
                                    >
                                        "Écouter"
                                    </button>
                                </li>
                            })
                            .collect_view()}
                    </ul>
                </fieldset>

                <fieldset class="choices audio-group">
                    <legend>"Musique d'ambiance"</legend>
                    <Toggle
                        label="Jouer la musique d'ambiance"
                        hint="Le MJ la choisit dans l'onglet « Ambiance » de sa campagne ; \
                              vous l'entendez sur la page de la campagne."
                        value=Signal::derive(move || settings.with(|s| s.music))
                        on_set=move |on| settings.update(|s| s.music = on)
                    />
                    <Volume
                        label="Volume de la musique"
                        value=Signal::derive(move || settings.with(|s| s.music_volume))
                        on_set=move |value| settings.update(|s| s.music_volume = value)
                        disabled=Signal::derive(move || !settings.with(|s| s.music))
                    />
                </fieldset>

                <div class="actions">
                    <button type="button" class="button button-ghost" on:click=reset>
                        "Rétablir les réglages par défaut"
                    </button>
                </div>
            </div>

            <p class="muted">
                "Les réglages du serveur (nom du MJ, partage sur le réseau, mot de passe) sont dans "
                <A href="/mj/reglages">"l'espace du maître du jeu"</A>
                "."
            </p>
            <p class="muted">
                "Les cartes sont-elles fluides sur cet appareil ? "
                <A href="/banc/cartes">"Mesurer leurs performances"</A>
                "."
            </p>
        </section>
    }
}

/// Une case à cocher, avec son explication.
#[component]
fn Toggle(
    label: &'static str,
    hint: &'static str,
    #[prop(into)] value: Signal<bool>,
    on_set: impl Fn(bool) + 'static,
    #[prop(optional, into)] disabled: Signal<bool>,
) -> impl IntoView {
    view! {
        <label class="choice" class:choice-disabled=move || disabled.get()>
            <input
                type="checkbox"
                prop:checked=move || value.get()
                prop:disabled=move || disabled.get()
                on:change=move |ev| on_set(event_target_checked(&ev))
            />
            <span class="choice-text">
                {label}
                <span class="choice-hint">{hint}</span>
            </span>
        </label>
    }
}

/// Un curseur de volume, de 0 à 100 %.
#[component]
fn Volume(
    label: &'static str,
    #[prop(into)] value: Signal<u8>,
    on_set: impl Fn(u8) + 'static,
    /// Appelé quand on relâche le curseur (pour faire entendre le volume).
    #[prop(optional, into)]
    on_release: Option<Callback<()>>,
    #[prop(optional, into)] disabled: Signal<bool>,
) -> impl IntoView {
    view! {
        <label class="audio-volume" class:choice-disabled=move || disabled.get()>
            <span class="audio-volume-label">{label}</span>
            <input
                type="range"
                min="0"
                max="100"
                step="5"
                prop:value=move || value.get().to_string()
                prop:disabled=move || disabled.get()
                on:input=move |ev| {
                    let value = event_target_value(&ev).parse::<u8>().unwrap_or(0).min(100);
                    on_set(value);
                }
                on:change=move |_| {
                    if let Some(release) = on_release {
                        release.run(());
                    }
                }
            />
            <output class="audio-volume-value">{move || format!("{} %", value.get())}</output>
        </label>
    }
}
