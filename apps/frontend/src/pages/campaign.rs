//! Fiche d'une campagne côté MJ : informations, code d'accès, suppression.

use jdr_core::{Campaign, CampaignStatus, CampaignUpdate, FieldError};
use jdr_shared::routes;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_params_map};

use crate::api::{self, ClientError, Load};
use crate::auth::{RequireGm, use_auth};
use crate::components::{ErrorNotice, Loading, StatusBadge, TextArea, TextField};
use crate::js;

#[component]
pub fn CampaignPage() -> impl IntoView {
    view! {
        <RequireGm>
            <CampaignLoader />
        </RequireGm>
    }
}

#[component]
fn CampaignLoader() -> impl IntoView {
    let auth = use_auth();
    let params = use_params_map();
    let campaign = RwSignal::new(Load::<Campaign>::Loading);

    // Recharge quand l'identifiant dans l'adresse change.
    Effect::new(move |_| {
        let id = params.read().get("id").unwrap_or_default();
        campaign.set(Load::Loading);
        spawn_local(async move {
            let result = api::get(&routes::campaign(&id)).await;
            if let Err(error) = &result {
                auth.handle(error);
            }
            campaign.set(result.into());
        });
    });

    view! {
        <section class="page">
            <A href="/mj" attr:class="back-link">"← Toutes les campagnes"</A>
            {move || match campaign.get() {
                Load::Loading => view! { <Loading /> }.into_any(),
                Load::Failed(error) => view! { <ErrorNotice error=error /> }.into_any(),
                Load::Ready(campaign) => view! { <CampaignEditor initial=campaign /> }.into_any(),
            }}
        </section>
    }
}

/// État du dernier enregistrement, affiché à côté du bouton.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SaveState {
    Idle,
    Saving,
    Saved,
}

#[component]
fn CampaignEditor(initial: Campaign) -> impl IntoView {
    // Dernière version enregistrée, telle que renvoyée par le serveur.
    let saved = RwSignal::new(initial.clone());

    let name = RwSignal::new(initial.name);
    let universe = RwSignal::new(initial.universe);
    let description = RwSignal::new(initial.description);
    let status = RwSignal::new(initial.status);

    let field_errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let save_state = RwSignal::new(SaveState::Idle);

    // Vrai quand le formulaire diffère de ce qui est enregistré.
    let dirty = Memo::new(move |_| {
        saved.with(|saved| {
            name.get() != saved.name
                || universe.get() != saved.universe
                || description.get() != saved.description
                || status.get() != saved.status
        })
    });

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if save_state.get_untracked() == SaveState::Saving {
            return;
        }
        failure.set(None);

        let update = CampaignUpdate {
            name: name.get_untracked(),
            universe: universe.get_untracked(),
            description: description.get_untracked(),
            status: status.get_untracked(),
        };
        let update = match update.normalized() {
            Ok(update) => update,
            Err(errors) => {
                field_errors.set(errors.fields);
                return;
            }
        };
        field_errors.set(vec![]);

        save_state.set(SaveState::Saving);
        let path = routes::campaign(saved.with_untracked(|c| c.id));
        spawn_local(async move {
            match api::put::<_, Campaign>(&path, &update).await {
                Ok(campaign) => {
                    // Le formulaire reprend la version normalisée par le serveur.
                    name.set(campaign.name.clone());
                    universe.set(campaign.universe.clone());
                    description.set(campaign.description.clone());
                    status.set(campaign.status);
                    saved.set(campaign);
                    save_state.set(SaveState::Saved);
                }
                Err(error) => {
                    save_state.set(SaveState::Idle);
                    field_errors.set(error.fields.clone());
                    if error.fields.is_empty() {
                        failure.set(Some(error));
                    }
                }
            }
        });
    };

    view! {
        <header class="page-header">
            <div>
                <p class="kicker">"Campagne"</p>
                <h1>{move || saved.with(|c| c.name.clone())}</h1>
            </div>
            <StatusBadge status=Signal::derive(move || saved.with(|c| c.status)) />
        </header>

        <div class="campaign-layout">
            <form class="panel form" on:submit=submit novalidate>
                <h2>"Informations"</h2>
                <TextField label="Nom de la campagne" name="name" value=name errors=field_errors />
                <TextField
                    label="Univers ou genre"
                    name="universe"
                    value=universe
                    errors=field_errors
                    placeholder="Médiéval fantastique, space opera, horreur…"
                />
                <label class="field">
                    <span class="field-label">"État"</span>
                    <select
                        class="input"
                        name="status"
                        on:change=move |ev| {
                            if let Some(choice) = CampaignStatus::from_code(&event_target_value(&ev)) {
                                status.set(choice);
                            }
                        }
                    >
                        {CampaignStatus::ALL
                            .into_iter()
                            .map(|choice| view! {
                                <option value=choice.as_str() selected=move || status.get() == choice>
                                    {choice.label()}
                                </option>
                            })
                            .collect_view()}
                    </select>
                    <span class="field-hint">
                        "Les joueurs ne pourront rejoindre qu'une campagne « En cours »."
                    </span>
                </label>
                <TextArea
                    label="Description"
                    name="description"
                    value=description
                    errors=field_errors
                    rows=8
                    placeholder="Le point de départ de l'aventure, le ton, vos notes de préparation…"
                />
                {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
                <div class="form-actions">
                    <button
                        type="submit"
                        class="button button-primary"
                        disabled=move || !dirty.get() || save_state.get() == SaveState::Saving
                    >
                        {move || if save_state.get() == SaveState::Saving { "Enregistrement…" } else { "Enregistrer" }}
                    </button>
                    <span class="save-state" role="status">
                        {move || {
                            if dirty.get() {
                                "Modifications non enregistrées"
                            } else if save_state.get() == SaveState::Saved {
                                "Enregistré"
                            } else {
                                ""
                            }
                        }}
                    </span>
                </div>
            </form>

            <aside class="campaign-side">
                <AccessCodePanel code=initial.access_code.to_string() />
                <div class="panel">
                    <h2>"Repères"</h2>
                    <dl class="facts">
                        <dt>"Créée le"</dt>
                        <dd>{js::format_date(&initial.created_at.to_rfc3339())}</dd>
                        <dt>"Dernière modification"</dt>
                        <dd>{move || saved.with(|c| js::format_date(&c.updated_at.to_rfc3339()))}</dd>
                    </dl>
                </div>
                <DeletePanel id=initial.id.to_string() />
            </aside>
        </div>
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CopyState {
    Idle,
    Copied,
    Refused,
}

#[component]
fn AccessCodePanel(code: String) -> impl IntoView {
    let copy_state = RwSignal::new(CopyState::Idle);
    let to_copy = code.clone();

    let copy = move |_| {
        let text = to_copy.clone();
        spawn_local(async move {
            copy_state.set(match js::copy_text(&text).await {
                Ok(()) => CopyState::Copied,
                Err(_) => CopyState::Refused,
            });
        });
    };

    view! {
        <div class="panel">
            <h2>"Code d'accès"</h2>
            <p class="access-code">{code}</p>
            <p class="muted">"À transmettre à vos joueurs pour qu'ils retrouvent cette campagne."</p>
            <button type="button" class="button" on:click=copy>
                "Copier le code"
            </button>
            <span class="save-state" role="status">
                {move || match copy_state.get() {
                    CopyState::Idle => "",
                    CopyState::Copied => "Copié",
                    CopyState::Refused => "Copie refusée par le navigateur : sélectionnez le code à la main.",
                }}
            </span>
        </div>
    }
}

#[component]
fn DeletePanel(id: String) -> impl IntoView {
    let confirming = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let failure = RwSignal::new(None::<ClientError>);
    let navigate = use_navigate();
    let path = routes::campaign(&id);

    let delete = move |_| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        failure.set(None);
        let path = path.clone();
        let navigate = navigate.clone();
        spawn_local(async move {
            match api::delete(&path).await {
                Ok(()) => navigate("/mj", Default::default()),
                Err(error) => {
                    busy.set(false);
                    failure.set(Some(error));
                }
            }
        });
    };

    view! {
        <div class="panel panel-danger">
            <h2>"Supprimer la campagne"</h2>
            <p class="muted">"La suppression est définitive et ne peut pas être annulée."</p>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <Show
                when=move || confirming.get()
                fallback=move || view! {
                    <button type="button" class="button button-danger" on:click=move |_| confirming.set(true)>
                        "Supprimer…"
                    </button>
                }
            >
                <div class="form-actions">
                    <button
                        type="button"
                        class="button button-danger"
                        on:click=delete.clone()
                        disabled=move || busy.get()
                    >
                        {move || if busy.get() { "Suppression…" } else { "Supprimer définitivement" }}
                    </button>
                    <button
                        type="button"
                        class="button"
                        on:click=move |_| confirming.set(false)
                        disabled=move || busy.get()
                    >
                        "Annuler"
                    </button>
                </div>
            </Show>
        </div>
    }
}
