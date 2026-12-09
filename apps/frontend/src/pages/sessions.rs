//! Séances d'une campagne, côté MJ : les prévoir, les ouvrir, les mettre en
//! pause, les terminer.

use chrono::{DateTime, Utc};
use jdr_core::{
    CampaignId, CampaignStatus, FieldError, GameSession, GameSessionDraft, GameSessionId,
    GameSessionStatus,
};
use jdr_shared::{Empty, SessionStatusChange, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::{self, ClientError, Load};
use crate::auth::use_auth;
use crate::components::{ErrorNotice, Loading, TextField};
use crate::js;

/// Date choisie dans un champ `datetime-local`, ou erreur de saisie.
fn parse_local_date(value: &str) -> Result<Option<DateTime<Utc>>, FieldError> {
    if value.trim().is_empty() {
        return Ok(None);
    }
    DateTime::parse_from_rfc3339(&js::local_input_to_iso(value))
        .map(|date| Some(date.with_timezone(&Utc)))
        .map_err(|_| FieldError {
            field: "scheduled_for".into(),
            message: "Date ou heure invalide.".into(),
        })
}

fn when(session: &GameSession) -> String {
    match session.scheduled_for {
        Some(date) => format!("Prévue le {}", js::format_date(&date.to_rfc3339())),
        None => "Date à fixer".into(),
    }
}

/// Séances prévues, la plus proche d'abord (sans date : à la fin).
fn planned(list: &[GameSession]) -> Vec<GameSession> {
    let mut planned: Vec<_> = list
        .iter()
        .filter(|s| s.status == GameSessionStatus::Planned)
        .cloned()
        .collect();
    planned.sort_by_key(|s| (s.scheduled_for.is_none(), s.scheduled_for, s.number));
    planned
}

/// Action qui attend la confirmation du MJ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Confirm {
    Close(GameSessionId),
    Delete(GameSessionId),
}

#[component]
pub fn SessionsPanel(
    campaign: CampaignId,
    #[prop(into)] status: Signal<CampaignStatus>,
) -> impl IntoView {
    let auth = use_auth();
    let sessions = RwSignal::new(Load::<Vec<GameSession>>::Loading);
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    let confirming = RwSignal::new(None::<Confirm>);
    let editing = RwSignal::new(None::<GameSessionId>);

    let load = move || {
        spawn_local(async move {
            let result = api::get::<Vec<GameSession>>(&routes::campaign_sessions(campaign)).await;
            if let Err(error) = &result {
                auth.handle(error);
            }
            sessions.set(result.into());
        });
    };
    load();

    let live = Memo::new(move |_| {
        sessions.with(|list| match list {
            Load::Ready(list) => list.iter().find(|s| s.status.is_live()).cloned(),
            _ => None,
        })
    });

    let change = move |session: GameSessionId, target: GameSessionStatus| {
        if busy.get_untracked() {
            return;
        }
        confirming.set(None);
        failure.set(None);
        busy.set(true);
        spawn_local(async move {
            let path = routes::campaign_session_status(campaign, session);
            if let Err(error) =
                api::post::<_, GameSession>(&path, &SessionStatusChange { status: target }).await
            {
                auth.handle(&error);
                failure.set(Some(error));
            }
            busy.set(false);
            load();
        });
    };
    let delete = move |session: GameSessionId| {
        confirming.set(None);
        failure.set(None);
        busy.set(true);
        spawn_local(async move {
            let path = routes::campaign_session(campaign, session);
            if let Err(error) = api::delete_with(&path, &Empty {}).await {
                auth.handle(&error);
                failure.set(Some(error));
            }
            busy.set(false);
            load();
        });
    };

    let can_open = move || status.get() == CampaignStatus::Active && live.get().is_none();

    view! {
        <div class="campaign-layout">
            <div class="campaign-main">
                {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
                {move || live.get().map(|session| {
                    let id = session.id;
                    let paused = session.status == GameSessionStatus::Paused;
                    view! {
                        <div class="panel session-live" class:session-paused=paused>
                            <p class="kicker">
                                {if paused { "Séance en pause" } else { "Séance en cours" }}
                            </p>
                            <h2>{session.title.clone()}</h2>
                            <p class="muted">
                                {session.opened_at.map(|date| format!(
                                    "Séance n° {} — commencée le {}",
                                    session.number,
                                    js::format_date(&date.to_rfc3339())
                                ))}
                            </p>
                            <div class="form-actions">
                                {if paused {
                                    view! {
                                        <button
                                            type="button"
                                            class="button button-primary"
                                            disabled=move || busy.get()
                                            on:click=move |_| change(id, GameSessionStatus::Open)
                                        >
                                            "Reprendre"
                                        </button>
                                    }
                                    .into_any()
                                } else {
                                    view! {
                                        <button
                                            type="button"
                                            class="button"
                                            disabled=move || busy.get()
                                            on:click=move |_| change(id, GameSessionStatus::Paused)
                                        >
                                            "Mettre en pause"
                                        </button>
                                    }
                                    .into_any()
                                }}
                                <button
                                    type="button"
                                    class="button button-danger"
                                    disabled=move || busy.get()
                                    on:click=move |_| confirming.set(Some(Confirm::Close(id)))
                                >
                                    "Terminer la séance…"
                                </button>
                            </div>
                            <Show when=move || confirming.get() == Some(Confirm::Close(id))>
                                <div class="notice notice-info">
                                    <p>"Terminer la séance ? Elle ne pourra pas être rouverte."</p>
                                    <div class="form-actions">
                                        <button
                                            type="button"
                                            class="button button-small button-danger"
                                            on:click=move |_| change(id, GameSessionStatus::Closed)
                                        >
                                            "Terminer"
                                        </button>
                                        <button
                                            type="button"
                                            class="button button-small"
                                            on:click=move |_| confirming.set(None)
                                        >
                                            "Annuler"
                                        </button>
                                    </div>
                                </div>
                            </Show>
                        </div>
                    }
                })}

                <div class="panel">
                    <h2>"Séances prévues"</h2>
                    <Show when=move || status.get() != CampaignStatus::Active>
                        <p class="notice notice-info">
                            "La campagne doit être « En cours » pour qu'une séance commence."
                        </p>
                    </Show>
                    {move || match sessions.get() {
                        Load::Loading => view! { <Loading /> }.into_any(),
                        Load::Failed(error) => view! { <ErrorNotice error=error /> }.into_any(),
                        Load::Ready(list) => {
                            let upcoming = planned(&list);
                            if upcoming.is_empty() {
                                view! {
                                    <p class="muted">
                                        "Aucune séance prévue. Prévoyez la prochaine avec le "
                                        "formulaire : vos joueurs verront sa date."
                                    </p>
                                }
                                .into_any()
                            } else {
                                view! {
                                    <ul class="session-list">
                                        {upcoming
                                            .into_iter()
                                            .map(|session| {
                                                let id = session.id;
                                                view! {
                                                    <li class="session">
                                                        <Show
                                                            when=move || editing.get() == Some(id)
                                                            fallback={
                                                                let session = session.clone();
                                                                move || {
                                                                    let session = session.clone();
                                                                    view! {
                                                                        <div class="session-who">
                                                                            <span class="session-title">{session.title.clone()}</span>
                                                                            <span class="session-meta">
                                                                                {format!("N° {} · {}", session.number, when(&session))}
                                                                            </span>
                                                                        </div>
                                                                        <div class="member-actions">
                                                                            <button
                                                                                type="button"
                                                                                class="button button-small button-primary"
                                                                                disabled=move || busy.get() || !can_open()
                                                                                on:click=move |_| change(id, GameSessionStatus::Open)
                                                                            >
                                                                                "Commencer"
                                                                            </button>
                                                                            <button
                                                                                type="button"
                                                                                class="button button-small"
                                                                                on:click=move |_| editing.set(Some(id))
                                                                            >
                                                                                "Modifier"
                                                                            </button>
                                                                            <button
                                                                                type="button"
                                                                                class="button button-small button-danger"
                                                                                on:click=move |_| confirming.set(Some(Confirm::Delete(id)))
                                                                            >
                                                                                "Supprimer"
                                                                            </button>
                                                                        </div>
                                                                    }
                                                                }
                                                            }
                                                        >
                                                            <SessionForm
                                                                campaign=campaign
                                                                session=Some(session.clone())
                                                                on_saved=move || {
                                                                    editing.set(None);
                                                                    load();
                                                                }
                                                                on_cancel=move || editing.set(None)
                                                            />
                                                        </Show>
                                                        <Show when=move || confirming.get() == Some(Confirm::Delete(id))>
                                                            <DeleteConfirm on_confirm=move || delete(id) on_cancel=move || confirming.set(None) />
                                                        </Show>
                                                    </li>
                                                }
                                            })
                                            .collect_view()}
                                    </ul>
                                }
                                .into_any()
                            }
                        }
                    }}
                </div>

                {move || {
                    let past: Vec<GameSession> = sessions.with(|list| match list {
                        Load::Ready(list) => {
                            let mut past: Vec<_> = list
                                .iter()
                                .filter(|s| s.status == GameSessionStatus::Closed)
                                .cloned()
                                .collect();
                            past.sort_by_key(|s| std::cmp::Reverse(s.number));
                            past
                        }
                        _ => Vec::new(),
                    });
                    (!past.is_empty()).then(|| view! {
                        <div class="panel">
                            <h2>"Séances jouées"</h2>
                            <ul class="session-list">
                                {past
                                    .into_iter()
                                    .map(|session| {
                                        let id = session.id;
                                        let meta = match (session.opened_at, session.closed_at) {
                                            (Some(opened), Some(closed)) => format!(
                                                "N° {} · du {} au {}",
                                                session.number,
                                                js::format_date(&opened.to_rfc3339()),
                                                js::format_date(&closed.to_rfc3339())
                                            ),
                                            _ => format!("N° {}", session.number),
                                        };
                                        view! {
                                            <li class="session">
                                                <div class="session-who">
                                                    <span class="session-title">{session.title}</span>
                                                    <span class="session-meta">{meta}</span>
                                                </div>
                                                <div class="member-actions">
                                                    <button
                                                        type="button"
                                                        class="button button-small"
                                                        on:click=move |_| confirming.set(Some(Confirm::Delete(id)))
                                                    >
                                                        "Supprimer"
                                                    </button>
                                                </div>
                                                <Show when=move || confirming.get() == Some(Confirm::Delete(id))>
                                                    <DeleteConfirm on_confirm=move || delete(id) on_cancel=move || confirming.set(None) />
                                                </Show>
                                            </li>
                                        }
                                    })
                                    .collect_view()}
                            </ul>
                        </div>
                    })
                }}
            </div>

            <aside class="campaign-side">
                <div class="panel">
                    <h2>"Prévoir une séance"</h2>
                    <SessionForm campaign=campaign session=None on_saved=load on_cancel=|| () />
                </div>
            </aside>
        </div>
    }
}

#[component]
fn DeleteConfirm(
    on_confirm: impl Fn() + Copy + Send + Sync + 'static,
    on_cancel: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    view! {
        <div class="member-code notice notice-info">
            <p>"Supprimer cette séance ? Cette action est définitive."</p>
            <div class="form-actions">
                <button type="button" class="button button-small button-danger" on:click=move |_| on_confirm()>
                    "Supprimer"
                </button>
                <button type="button" class="button button-small" on:click=move |_| on_cancel()>
                    "Annuler"
                </button>
            </div>
        </div>
    }
}

/// Création (`session` absent) ou modification d'une séance prévue.
#[component]
fn SessionForm(
    campaign: CampaignId,
    session: Option<GameSession>,
    on_saved: impl Fn() + Copy + Send + Sync + 'static,
    on_cancel: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let editing = session.as_ref().map(|s| s.id);
    let title = RwSignal::new(
        session
            .as_ref()
            .map(|s| s.title.clone())
            .unwrap_or_default(),
    );
    let date = RwSignal::new(
        session
            .as_ref()
            .and_then(|s| s.scheduled_for)
            .map(|d| js::iso_to_local_input(&d.to_rfc3339()))
            .unwrap_or_default(),
    );
    let field_errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);

    let date_error = move || {
        field_errors.with(|list| {
            list.iter()
                .find(|e| e.field == "scheduled_for")
                .map(|e| e.message.clone())
        })
    };

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        let scheduled_for = match parse_local_date(&date.get_untracked()) {
            Ok(date) => date,
            Err(error) => {
                field_errors.set(vec![error]);
                return;
            }
        };
        let draft = GameSessionDraft {
            title: title.get_untracked(),
            scheduled_for,
        };
        let draft = match draft.normalized() {
            Ok(draft) => draft,
            Err(errors) => {
                field_errors.set(errors.fields);
                return;
            }
        };
        field_errors.set(vec![]);
        busy.set(true);
        spawn_local(async move {
            let result = match editing {
                Some(id) => {
                    api::put::<_, GameSession>(&routes::campaign_session(campaign, id), &draft)
                        .await
                }
                None => {
                    api::post::<_, GameSession>(&routes::campaign_sessions(campaign), &draft).await
                }
            };
            busy.set(false);
            match result {
                Ok(_) => {
                    if editing.is_none() {
                        title.set(String::new());
                        date.set(String::new());
                    }
                    on_saved();
                }
                Err(error) => {
                    auth.handle(&error);
                    field_errors.set(error.fields.clone());
                    if error.fields.is_empty() {
                        failure.set(Some(error));
                    }
                }
            }
        });
    };

    view! {
        <form class="form session-form" on:submit=submit novalidate>
            <TextField
                label="Titre"
                name="title"
                value=title
                errors=field_errors
                placeholder="Facultatif : « Séance n » par défaut"
            />
            <label class="field">
                <span class="field-label">"Date et heure"</span>
                <input
                    type="datetime-local"
                    class="input"
                    class:invalid=move || date_error().is_some()
                    name="scheduled_for"
                    bind:value=date
                />
                <span class="field-hint">"Facultatives : vos joueurs verront la date choisie."</span>
                {move || date_error().map(|message| view! { <span class="field-error">{message}</span> })}
            </label>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary" disabled=move || busy.get()>
                    {if editing.is_some() { "Enregistrer" } else { "Prévoir la séance" }}
                </button>
                {editing.is_some().then(|| view! {
                    <button type="button" class="button" on:click=move |_| on_cancel()>
                        "Annuler"
                    </button>
                })}
            </div>
        </form>
    }
}
