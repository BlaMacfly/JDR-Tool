//! Espace du joueur : retrouver une campagne grâce au code fourni par le MJ.

use jdr_core::AccessCode;
use jdr_shared::{CampaignPublicSummary, JoinLookupRequest, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api;
use crate::components::StatusBadge;

/// Résultat de la dernière recherche.
#[derive(Debug, Clone, PartialEq)]
enum Lookup {
    Idle,
    Searching,
    Found(CampaignPublicSummary),
    Failed(String),
}

#[component]
pub fn PlayerSpace() -> impl IntoView {
    let code = RwSignal::new(String::new());
    let lookup = RwSignal::new(Lookup::Idle);

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if lookup.get_untracked() == Lookup::Searching {
            return;
        }

        // Vérification de forme immédiate, avec les règles du cœur métier.
        let parsed = match AccessCode::parse(&code.get_untracked()) {
            Ok(parsed) => parsed,
            Err(error) => {
                lookup.set(Lookup::Failed(error.to_string()));
                return;
            }
        };

        lookup.set(Lookup::Searching);
        spawn_local(async move {
            let request = JoinLookupRequest {
                code: parsed.as_str().to_owned(),
            };
            lookup.set(
                match api::post::<_, CampaignPublicSummary>(routes::JOIN_LOOKUP, &request).await {
                    Ok(summary) => Lookup::Found(summary),
                    Err(error) => Lookup::Failed(error.message),
                },
            );
        });
    };

    view! {
        <section class="page page-narrow">
            <header class="page-header">
                <div>
                    <p class="kicker">"Espace joueur"</p>
                    <h1>"Rejoindre une campagne"</h1>
                </div>
            </header>

            <form class="panel form" on:submit=submit novalidate>
                <label class="field">
                    <span class="field-label">"Code d'accès"</span>
                    <input
                        type="text"
                        class="input input-code"
                        name="code"
                        placeholder="ABCD-EFGH"
                        autocomplete="off"
                        autocapitalize="characters"
                        spellcheck="false"
                        maxlength="16"
                        bind:value=code
                    />
                    <span class="field-hint">
                        "Votre maître du jeu vous a transmis un code de 8 caractères."
                    </span>
                </label>
                <div class="form-actions">
                    <button
                        type="submit"
                        class="button button-primary"
                        disabled=move || lookup.get() == Lookup::Searching
                    >
                        {move || if lookup.get() == Lookup::Searching { "Recherche…" } else { "Rechercher la campagne" }}
                    </button>
                </div>
            </form>

            {move || match lookup.get() {
                Lookup::Idle | Lookup::Searching => ().into_any(),
                Lookup::Failed(message) => view! {
                    <div class="notice notice-error" role="alert">{message}</div>
                }
                .into_any(),
                Lookup::Found(summary) => view! { <FoundCampaign summary=summary /> }.into_any(),
            }}
        </section>
    }
}

#[component]
fn FoundCampaign(summary: CampaignPublicSummary) -> impl IntoView {
    let status = summary.status;
    let availability = if status.accepts_players() {
        "Cette campagne est en cours."
    } else {
        "Cette campagne n'est pas ouverte aux joueurs pour le moment : votre MJ doit la passer « En cours »."
    };

    view! {
        <div class="panel found" role="status">
            <p class="kicker">"Code reconnu"</p>
            <h2>{summary.name}</h2>
            <div class="found-meta">
                <StatusBadge status=status />
                {(!summary.universe.is_empty())
                    .then(|| view! { <span class="campaign-universe">{summary.universe.clone()}</span> })}
            </div>
            <p>{availability}</p>
            <p class="notice notice-info">
                "Cette version permet de vérifier votre code. L'entrée dans la partie — choix du "
                "personnage, fiche, carte et dés partagés — n'est pas encore disponible : elle "
                "arrive avec les prochaines phases de développement."
            </p>
        </div>
    }
}
