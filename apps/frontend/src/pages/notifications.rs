//! Notifications du MJ et état du canal temps réel.

use jdr_core::notification::NOTIFICATION_MAX_CHARS;
use jdr_core::{CampaignId, FieldError, NotificationDraft, UserId};
use jdr_shared::{NotificationView, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::{self, ClientError};
use crate::audio::{SoundEffect, use_audio};
use crate::auth::use_auth;
use crate::components::{ErrorNotice, TextField};
use crate::js;
use crate::live::{Topics, refresh_on, use_live};
use crate::pages::members::MembersFeed;

/// Pastille « temps réel » : le canal est-il ouvert ?
#[component]
pub fn LiveStatus() -> impl IntoView {
    let live = use_live();
    move || {
        live.map(|live| {
            if let Some(reason) = live.closed.get() {
                view! { <span class="badge badge-archived" title=reason>"Hors ligne"</span> }
                    .into_any()
            } else if live.connected.get() {
                view! {
                    <span
                        class="badge badge-live"
                        title="Les changements de la table s'affichent dès qu'ils sont faits."
                    >
                        "En direct"
                    </span>
                }
                .into_any()
            } else {
                view! {
                    <span
                        class="badge badge-archived"
                        title="Connexion en cours ; en attendant, la page se relit toutes les \
                               cinq secondes."
                    >
                        "Connexion…"
                    </span>
                }
                .into_any()
            }
        })
    }
}

/// Liste de notifications, la plus récente d'abord.
#[component]
fn NotificationList(
    list: RwSignal<Vec<NotificationView>>,
    #[prop(optional)] show_recipient: bool,
) -> impl IntoView {
    view! {
        <ul class="notification-list">
            <For
                each=move || list.get()
                key=|notification| notification.id
                children=move |notification| {
                    let recipient = show_recipient.then(|| {
                        notification
                            .recipient_name
                            .clone()
                            .map_or("Toute la table".to_owned(), |name| format!("À {name}"))
                    });
                    let private = notification.recipient_name.is_some();
                    view! {
                        <li class="notification" class:notification-private=private>
                            <p>{notification.text.clone()}</p>
                            <span class="muted notification-meta">
                                {recipient.map(|recipient| format!("{recipient} · "))}
                                {js::format_date(&notification.created_at.to_rfc3339())}
                            </span>
                        </li>
                    }
                }
            />
        </ul>
    }
}

/// Le MJ envoie un message à toute la table ou à un joueur.
#[component]
pub fn GmNotificationsPanel(campaign: CampaignId, feed: MembersFeed) -> impl IntoView {
    let auth = use_auth();
    let text = RwSignal::new(String::new());
    let recipient = RwSignal::new(None::<UserId>);
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    let sent = RwSignal::new(Vec::<NotificationView>::new());

    let load = move || {
        spawn_local(async move {
            match api::get::<Vec<NotificationView>>(&routes::campaign_notifications(campaign)).await
            {
                Ok(list) => {
                    sent.try_set(list);
                }
                Err(error) => auth.handle(&error),
            }
        });
    };
    load();
    refresh_on(Topics::Only(&["notifications"]), load);

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        let draft = NotificationDraft {
            text: text.get_untracked(),
            recipient: recipient.get_untracked(),
        };
        let draft = match draft.normalized() {
            Ok(draft) => draft,
            Err(invalid) => {
                errors.set(invalid.fields);
                return;
            }
        };
        errors.set(vec![]);
        failure.set(None);
        busy.set(true);
        spawn_local(async move {
            match api::post::<_, NotificationView>(
                &routes::campaign_notifications(campaign),
                &draft,
            )
            .await
            {
                Ok(notification) => {
                    text.try_set(String::new());
                    sent.try_update(|list| {
                        if !list.iter().any(|known| known.id == notification.id) {
                            list.insert(0, notification);
                        }
                    });
                }
                Err(error) => {
                    auth.handle(&error);
                    if error.fields.is_empty() {
                        failure.try_set(Some(error));
                    } else {
                        errors.try_set(error.fields);
                    }
                }
            }
            busy.try_set(false);
        });
    };

    view! {
        <div class="panel">
            <h2 class="panel-title">"Messages aux joueurs"</h2>
            <p class="muted">
                "Un message court qui s'affiche aussitôt chez les joueurs connectés, et reste "
                "lisible ensuite."
            </p>
            <form class="form" on:submit=submit novalidate>
                <TextField
                    label="Message"
                    name="text"
                    value=text
                    errors=errors
                    placeholder="Vous entendez des pas dans le couloir…"
                />
                <label class="field">
                    <span class="field-label">"Destinataire"</span>
                    <select
                        class="input"
                        on:change=move |ev| {
                            recipient.set(event_target_value(&ev).parse::<UserId>().ok());
                        }
                    >
                        <option value="" selected=move || recipient.get().is_none()>
                            "Toute la table"
                        </option>
                        {move || {
                            feed.approved()
                                .into_iter()
                                .map(|(id, name)| {
                                    view! {
                                        <option
                                            value=id.to_string()
                                            selected=move || recipient.get() == Some(id)
                                        >
                                            {name}
                                        </option>
                                    }
                                })
                                .collect_view()
                        }}
                    </select>
                    {move || {
                        errors
                            .with(|list| {
                                list.iter()
                                    .find(|error| error.field == "recipient")
                                    .map(|error| error.message.clone())
                            })
                            .map(|message| view! { <span class="field-error">{message}</span> })
                    }}
                </label>
                <div class="form-actions">
                    <button type="submit" class="button button-primary" disabled=move || busy.get()>
                        "Envoyer"
                    </button>
                    <span class="muted">
                        {move || {
                            format!("{} / {NOTIFICATION_MAX_CHARS}", text.with(|t| t.chars().count()))
                        }}
                    </span>
                </div>
            </form>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <Show when=move || sent.with(|list| !list.is_empty())>
                <h3>"Derniers messages"</h3>
                <NotificationList list=sent show_recipient=true />
            </Show>
        </div>
    }
}

/// Messages du MJ, côté joueur : la liste, et une bulle à chaque nouveau
/// message reçu pendant que la page est ouverte.
#[component]
pub fn PlayerNotifications(campaign: CampaignId) -> impl IntoView {
    let auth = use_auth();
    let audio = use_audio();
    let list = RwSignal::new(Vec::<NotificationView>::new());
    let load = move || {
        spawn_local(async move {
            match api::get::<Vec<NotificationView>>(&routes::player_notifications(campaign)).await {
                Ok(fresh) => {
                    list.try_set(fresh);
                }
                Err(error) => auth.handle(&error),
            }
        });
    };
    load();
    refresh_on(Topics::Only(&["notifications"]), load);

    // Bulles : les messages arrivés par le canal, jusqu'à ce qu'on les ferme.
    let live = use_live();
    let dismissed = RwSignal::new(Vec::new());
    let bubbles = Memo::new(move |_| {
        let received = live
            .map(|live| live.notifications.get())
            .unwrap_or_default();
        dismissed.with(|dismissed| {
            received
                .into_iter()
                .filter(|notification| !dismissed.contains(&notification.id))
                .collect::<Vec<_>>()
        })
    });
    if let Some(live) = live {
        Effect::watch(
            move || live.notifications.with(|list| list.first().map(|n| n.id)),
            move |newest, before, _| {
                if newest.is_some() && newest != before.unwrap_or(&None) {
                    audio.play(SoundEffect::Journal);
                }
            },
            false,
        );
    }

    view! {
        <div class="notification-bubbles" aria-live="polite">
            <For
                each=move || bubbles.get()
                key=|notification| notification.id
                children=move |notification| {
                    let id = notification.id;
                    let private = notification.recipient_name.is_some();
                    view! {
                        <div class="notification-bubble" class:notification-private=private role="status">
                            <strong>
                                {if private { "Le MJ, pour vous seul" } else { "Le MJ" }}
                            </strong>
                            <p>{notification.text.clone()}</p>
                            <button
                                type="button"
                                class="button button-small"
                                on:click=move |_| dismissed.update(|list| list.push(id))
                            >
                                "Fermer"
                            </button>
                        </div>
                    }
                }
            />
        </div>
        <Show when=move || list.with(|list| !list.is_empty())>
            <div class="panel">
                <h2 class="panel-title">"Messages du MJ"</h2>
                <NotificationList list=list />
            </div>
        </Show>
    }
}
