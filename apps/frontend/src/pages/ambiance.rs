//! Musiques d'ambiance, côté MJ : ajouter les siennes, choisir ce qu'entend
//! la table.

use jdr_core::ambiance::{
    MUSIC_ACCEPT, MUSIC_CAMPAIGN_MAX_BYTES, MUSIC_FORMATS_LABEL, MUSIC_MAX_BYTES,
    MUSIC_PER_CAMPAIGN_MAX, music_title_from_file,
};
use jdr_core::{Ambiance, CampaignId, MusicId, MusicTrack};
use jdr_shared::{AmbianceChange, Empty, MusicRename, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use web_sys::HtmlInputElement;

use crate::api::{self, ClientError};
use crate::auth::use_auth;
use crate::components::{ErrorNotice, format_size};

/// Les musiques de la campagne ; celle qui est diffusée est mise en avant.
#[component]
pub fn AmbiancePanel(
    campaign: CampaignId,
    /// Ce que diffuse la campagne ; tenu par la page, qui fait jouer la
    /// musique sur tous ses onglets.
    ambiance: RwSignal<Option<Ambiance>>,
) -> impl IntoView {
    let auth = use_auth();
    let tracks = RwSignal::new(None::<Vec<MusicTrack>>);
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    // Titre de la musique en cours d'envoi, et combien en attendent.
    let sending = RwSignal::new(None::<(String, usize)>);
    let renaming = RwSignal::new(None::<MusicId>);
    let removing = RwSignal::new(None::<MusicId>);
    let title_draft = RwSignal::new(String::new());

    let reload = move || {
        spawn_local(async move {
            match api::get::<Vec<MusicTrack>>(&routes::campaign_music(campaign)).await {
                Ok(list) => {
                    tracks.try_set(Some(list));
                }
                Err(error) => {
                    auth.handle(&error);
                    failure.try_set(Some(error));
                }
            }
            // Un titre changé, une musique retirée : ce qui est diffusé suit.
            if let Ok(now) =
                api::get::<Option<Ambiance>>(&routes::campaign_ambiance(campaign)).await
            {
                ambiance.try_set(now);
            }
        });
    };
    reload();

    let choose = move |music: Option<MusicId>| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        failure.set(None);
        spawn_local(async move {
            let change = AmbianceChange { music };
            match api::put::<_, Option<Ambiance>>(&routes::campaign_ambiance(campaign), &change)
                .await
            {
                Ok(now) => {
                    ambiance.try_set(now);
                }
                Err(error) => {
                    auth.handle(&error);
                    failure.try_set(Some(error));
                }
            }
            busy.try_set(false);
        });
    };

    // Les fichiers choisis partent un par un ; un refus n'arrête pas les
    // suivants, et le dernier refus reste affiché.
    let send_files = move |files: Vec<web_sys::File>| {
        if busy.get_untracked() || files.is_empty() {
            return;
        }
        busy.set(true);
        failure.set(None);
        spawn_local(async move {
            let total = files.len();
            for (index, file) in files.into_iter().enumerate() {
                let title = music_title_from_file(&file.name());
                sending.try_set(Some((title.clone(), total - index - 1)));
                let path = format!(
                    "{}?title={}",
                    routes::campaign_music(campaign),
                    String::from(js_sys::encode_uri_component(&title))
                );
                match api::upload_audio::<MusicTrack>(&path, &file).await {
                    Ok(track) => {
                        tracks.try_update(|list| {
                            if let Some(list) = list {
                                list.push(track);
                            }
                        });
                    }
                    Err(error) => {
                        auth.handle(&error);
                        failure.try_set(Some(ClientError {
                            message: format!("« {title} » : {}", error.message),
                            ..error
                        }));
                    }
                }
            }
            sending.try_set(None);
            busy.try_set(false);
        });
    };

    let rename = move |id: MusicId| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        failure.set(None);
        let change = MusicRename {
            title: title_draft.get_untracked(),
        };
        spawn_local(async move {
            match api::put::<_, MusicTrack>(&routes::campaign_music_track(campaign, id), &change)
                .await
            {
                Ok(_) => {
                    renaming.try_set(None);
                    reload();
                }
                Err(error) => {
                    auth.handle(&error);
                    failure.try_set(Some(api::field_reason(error)));
                }
            }
            busy.try_set(false);
        });
    };

    let remove = move |id: MusicId| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        failure.set(None);
        spawn_local(async move {
            match api::delete_with(&routes::campaign_music_track(campaign, id), &Empty {}).await {
                Ok(()) => {
                    removing.try_set(None);
                    reload();
                }
                Err(error) => {
                    auth.handle(&error);
                    failure.try_set(Some(error));
                }
            }
            busy.try_set(false);
        });
    };

    let playing = Memo::new(move |_| ambiance.with(|a| a.as_ref().map(|a| a.music)));
    let usage = move || {
        tracks.with(|list| {
            list.as_ref().map(|list| {
                let bytes: u64 = list.iter().map(|t| t.byte_size).sum();
                format!(
                    "{} sur {} · {} sur {}",
                    match list.len() {
                        0 | 1 => format!("{} musique", list.len()),
                        n => format!("{n} musiques"),
                    },
                    MUSIC_PER_CAMPAIGN_MAX,
                    format_size(bytes),
                    format_size(MUSIC_CAMPAIGN_MAX_BYTES),
                )
            })
        })
    };

    view! {
        <div class="panel ambiance-panel">
            <h2>"Musique d'ambiance"</h2>
            <p class="muted">
                "Ajoutez vos propres musiques, depuis les fichiers de votre appareil. Celle que "
                "vous diffusez joue en boucle, pour vous et pour les joueurs acceptés qui ont la "
                "page de la campagne ouverte. Chacun règle son volume dans ses "
                <A href="/reglages">"réglages"</A>
                "."
            </p>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="ambiance-now">
                {move || match ambiance.get() {
                    Some(now) => view! {
                        <span>"En cours : " <strong>{now.title}</strong></span>
                        <button
                            type="button"
                            class="button button-small"
                            disabled=move || busy.get()
                            on:click=move |_| choose(None)
                        >
                            "Arrêter la musique"
                        </button>
                    }
                    .into_any(),
                    None => view! { <span class="muted">"Aucune musique en ce moment."</span> }
                        .into_any(),
                }}
            </div>
            <div class="ambiance-add">
                <label class="button" class:disabled=move || busy.get()>
                    {move || if sending.with(Option::is_some) { "Envoi…" } else { "Ajouter des musiques" }}
                    <input
                        type="file"
                        class="visually-hidden"
                        accept=MUSIC_ACCEPT
                        multiple=true
                        disabled=move || busy.get()
                        on:change=move |ev| {
                            let input: HtmlInputElement = event_target(&ev);
                            let mut files = Vec::new();
                            if let Some(list) = input.files() {
                                for index in 0..list.length() {
                                    if let Some(file) = list.get(index) {
                                        files.push(file);
                                    }
                                }
                            }
                            // Pour pouvoir choisir à nouveau les mêmes fichiers.
                            input.set_value("");
                            send_files(files);
                        }
                    />
                </label>
                <span class="muted">
                    {move || match sending.get() {
                        Some((title, 0)) => format!("Envoi de « {title} »…"),
                        Some((title, rest)) => {
                            format!("Envoi de « {title} »… ({rest} ensuite)")
                        }
                        None => usage().unwrap_or_default(),
                    }}
                </span>
            </div>
            <p class="field-hint">
                {format!(
                    "{MUSIC_FORMATS_LABEL} ; {} au plus par fichier. Les musiques sont gardées \
                     dans la campagne (et ses sauvegardes), mais pas dans son export. Ne \
                     diffusez que des musiques que vous avez le droit de faire entendre.",
                    format_size(MUSIC_MAX_BYTES)
                )}
            </p>
            {move || match tracks.get() {
                None => view! { <p class="muted">"Chargement…"</p> }.into_any(),
                Some(list) if list.is_empty() => view! {
                    <p class="muted">
                        "Aucune musique pour l'instant : ajoutez celles de votre choix."
                    </p>
                }
                .into_any(),
                Some(list) => view! {
                    <ul class="ambiance-tracks">
                        {list
                            .into_iter()
                            .map(|track| {
                                let id = track.id;
                                let on = move || playing.get() == Some(id);
                                let details = format!(
                                    "{} · {}",
                                    track.format.label(),
                                    format_size(track.byte_size)
                                );
                                let title = track.title.clone();
                                view! {
                                    <li class="ambiance-track" class:ambiance-track-on=on>
                                        <Show
                                            when=move || renaming.get() == Some(id)
                                            fallback=move || view! {
                                                <div class="ambiance-track-text">
                                                    <strong>{track.title.clone()}</strong>
                                                    <span class="muted">{details.clone()}</span>
                                                </div>
                                            }
                                        >
                                            <form
                                                class="ambiance-rename"
                                                on:submit=move |ev| {
                                                    ev.prevent_default();
                                                    rename(id);
                                                }
                                            >
                                                <label class="field">
                                                    <span class="field-label">"Titre"</span>
                                                    <input
                                                        type="text"
                                                        maxlength="80"
                                                        prop:value=move || title_draft.get()
                                                        on:input=move |ev| title_draft.set(event_target_value(&ev))
                                                    />
                                                </label>
                                                <div class="form-actions">
                                                    <button
                                                        type="submit"
                                                        class="button button-small"
                                                        disabled=move || busy.get()
                                                    >
                                                        "Enregistrer"
                                                    </button>
                                                    <button
                                                        type="button"
                                                        class="button button-ghost button-small"
                                                        on:click=move |_| renaming.set(None)
                                                    >
                                                        "Annuler"
                                                    </button>
                                                </div>
                                            </form>
                                        </Show>
                                        <Show
                                            when=move || removing.get() == Some(id)
                                            fallback={
                                                let title = title.clone();
                                                move || {
                                                    let title = title.clone();
                                                    view! {
                                                        <div class="ambiance-track-actions">
                                                            <button
                                                                type="button"
                                                                class="button button-small"
                                                                class:button-ghost=on
                                                                disabled=move || busy.get()
                                                                on:click=move |_| choose(Some(id))
                                                            >
                                                                {move || if on() { "Reprendre au début" } else { "Diffuser" }}
                                                            </button>
                                                            <button
                                                                type="button"
                                                                class="button button-ghost button-small"
                                                                on:click=move |_| {
                                                                    title_draft.set(title.clone());
                                                                    removing.set(None);
                                                                    renaming.set(Some(id));
                                                                }
                                                            >
                                                                "Renommer"
                                                            </button>
                                                            <button
                                                                type="button"
                                                                class="button button-ghost button-small"
                                                                on:click=move |_| {
                                                                    renaming.set(None);
                                                                    removing.set(Some(id));
                                                                }
                                                            >
                                                                "Retirer…"
                                                            </button>
                                                        </div>
                                                    }
                                                }
                                            }
                                        >
                                            <p class="muted">
                                                {move || if on() {
                                                    "Elle est diffusée en ce moment : elle s'arrêtera."
                                                } else {
                                                    "Le fichier sera effacé de la campagne."
                                                }}
                                            </p>
                                            <div class="form-actions">
                                                <button
                                                    type="button"
                                                    class="button button-danger button-small"
                                                    disabled=move || busy.get()
                                                    on:click=move |_| remove(id)
                                                >
                                                    "Retirer la musique"
                                                </button>
                                                <button
                                                    type="button"
                                                    class="button button-ghost button-small"
                                                    on:click=move |_| removing.set(None)
                                                >
                                                    "Annuler"
                                                </button>
                                            </div>
                                        </Show>
                                    </li>
                                }
                            })
                            .collect_view()}
                    </ul>
                }
                .into_any(),
            }}
        </div>
    }
}
