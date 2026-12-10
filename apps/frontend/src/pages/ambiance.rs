//! Banque de musiques d'ambiance, côté MJ : choisir ce qu'entend la table.

use jdr_core::{Ambiance, AmbianceStyle, AmbianceTrack, CampaignId};
use jdr_shared::{AmbianceChange, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;

use crate::api::{self, ClientError};
use crate::auth::use_auth;
use crate::components::ErrorNotice;

/// La banque, rangée par genre ; la piste diffusée est mise en avant.
#[component]
pub fn AmbiancePanel(
    campaign: CampaignId,
    /// Ce que diffuse la campagne ; tenu par la page, qui fait jouer la
    /// musique sur tous ses onglets.
    ambiance: RwSignal<Option<Ambiance>>,
) -> impl IntoView {
    let auth = use_auth();
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);

    let choose = move |track: Option<&'static str>| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        failure.set(None);
        spawn_local(async move {
            let change = AmbianceChange {
                track: track.map(str::to_owned),
            };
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
    let playing = Memo::new(move |_| {
        ambiance.with(|ambiance| ambiance.as_ref().and_then(Ambiance::track).map(|t| t.code))
    });

    view! {
        <div class="panel ambiance-panel">
            <h2>"Musique d'ambiance"</h2>
            <p class="muted">
                "La musique choisie joue en boucle, pour vous et pour les joueurs acceptés "
                "qui ont la page de la campagne ouverte. Chacun règle son volume dans ses "
                <A href="/reglages">"réglages"</A>
                "."
            </p>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="ambiance-now">
                {move || match playing.get().and_then(AmbianceTrack::find) {
                    Some(track) => view! {
                        <span>"En cours : " <strong>{track.title}</strong></span>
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
            {AmbianceStyle::ALL
                .into_iter()
                .map(|style| view! {
                    <section class="ambiance-style">
                        <h3>{style.label()}</h3>
                        <ul class="ambiance-tracks">
                            {AmbianceTrack::of_style(style)
                                .map(|track| {
                                    let on = move || playing.get() == Some(track.code);
                                    view! {
                                        <li class="ambiance-track" class:ambiance-track-on=on>
                                            <div class="ambiance-track-text">
                                                <strong>{track.title}</strong>
                                                <span class="muted">{track.description}</span>
                                            </div>
                                            <button
                                                type="button"
                                                class="button button-small"
                                                class:button-ghost=on
                                                disabled=move || busy.get()
                                                on:click=move |_| choose(Some(track.code))
                                            >
                                                {move || if on() { "Reprendre au début" } else { "Diffuser" }}
                                            </button>
                                        </li>
                                    }
                                })
                                .collect_view()}
                        </ul>
                    </section>
                })
                .collect_view()}
            <p class="muted ambiance-credit">
                "Musiques générées avec ElevenLabs, fournies pour être utilisées dans JDR Tool."
            </p>
        </div>
    }
}
