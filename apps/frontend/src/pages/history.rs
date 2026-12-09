//! Historique des modifications : celui d'une campagne, ou le journal du
//! serveur (sauvegardes, suppressions de campagnes).

use jdr_core::ChangeEntry;
use jdr_shared::{HistoryPage, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::{self, ClientError};
use crate::auth::use_auth;
use crate::components::{ErrorNotice, Loading};
use crate::js;

/// Liste d'historique, du plus récent au plus ancien, regroupée par jour.
///
/// Elle se charge quand `active` devient vrai (onglet affiché), puis à chaque
/// changement de `version` (après une action qui ajoute une entrée).
#[component]
pub fn HistoryList(
    /// Adresse de l'historique (campagne ou serveur).
    path: String,
    #[prop(into)] active: Signal<bool>,
    #[prop(into, optional)] version: Signal<u32>,
    /// Texte affiché quand l'historique est vide.
    empty: &'static str,
) -> impl IntoView {
    let auth = use_auth();
    let entries = RwSignal::new(Vec::<ChangeEntry>::new());
    let more = RwSignal::new(false);
    let loaded = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let failure = RwSignal::new(None::<ClientError>);

    let load = {
        let path = path.clone();
        move |append: bool| {
            if busy.get_untracked() {
                return;
            }
            busy.set(true);
            failure.set(None);
            let before = if append {
                entries.with_untracked(|list| list.last().map(|entry| entry.id))
            } else {
                None
            };
            let url = routes::history_page(&path, before);
            spawn_local(async move {
                match api::get::<HistoryPage>(&url).await {
                    Ok(page) => {
                        if append {
                            entries.update(|list| list.extend(page.entries));
                        } else {
                            entries.set(page.entries);
                        }
                        more.set(page.more);
                        loaded.set(true);
                    }
                    Err(error) => {
                        auth.handle(&error);
                        failure.set(Some(error));
                    }
                }
                busy.set(false);
            });
        }
    };

    let first_page = load.clone();
    Effect::new(move |_| {
        version.track();
        if active.get() {
            first_page(false);
        }
    });

    let next_page = load;
    view! {
        {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
        {move || {
            if !loaded.get() {
                return view! { <Loading /> }.into_any();
            }
            let list = entries.get();
            if list.is_empty() {
                return view! { <p class="muted">{empty}</p> }.into_any();
            }
            // Un intertitre à chaque nouveau jour.
            let mut current_day = String::new();
            let mut rows = Vec::new();
            for entry in list {
                let iso = entry.created_at.to_rfc3339();
                let day = js::format_day(&iso);
                if day != current_day {
                    rows.push(view! { <li class="history-day">{day.clone()}</li> }.into_any());
                    current_day = day;
                }
                rows.push(view! { <HistoryRow entry=entry /> }.into_any());
            }
            view! { <ol class="history-list">{rows}</ol> }.into_any()
        }}
        <Show when=move || more.get()>
            <div class="form-actions">
                <button
                    type="button"
                    class="button button-small"
                    disabled=move || busy.get()
                    on:click={
                        let next_page = next_page.clone();
                        move |_| next_page(true)
                    }
                >
                    {move || if busy.get() { "Chargement…" } else { "Afficher les plus anciens" }}
                </button>
            </div>
        </Show>
    }
}

#[component]
fn HistoryRow(entry: ChangeEntry) -> impl IntoView {
    let iso = entry.created_at.to_rfc3339();
    let actor = entry.actor.clone().unwrap_or_else(|| "Le serveur".into());
    view! {
        <li class="history-entry">
            <time class="history-time" datetime=iso.clone() title=js::format_date(&iso)>
                {js::format_time(&iso)}
            </time>
            <span class="history-text">{entry.description()}</span>
            <span class="history-actor">{actor}</span>
        </li>
    }
}

/// Onglet « Historique » d'une campagne.
#[component]
pub fn CampaignHistoryPanel(
    campaign: jdr_core::CampaignId,
    #[prop(into)] active: Signal<bool>,
) -> impl IntoView {
    view! {
        <div class="panel">
            <h2>"Historique"</h2>
            <p class="muted">
                "Les changements importants de la campagne : qui a fait quoi, et quand. "
                "Seul le maître du jeu le voit."
            </p>
            <HistoryList
                path=routes::campaign_history(campaign)
                active=active
                empty="Rien n'a encore été noté pour cette campagne."
            />
        </div>
    }
}
