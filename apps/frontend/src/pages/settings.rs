//! Réglages du maître du jeu : nom affiché, mot de passe, session.

use jdr_core::user::check_new_password;
use jdr_core::{FieldError, Role, User};
use jdr_shared::{DisplayNameRequest, GmPasswordChange, GmPasswordRemoval, LogoutRequest, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;

use crate::api::{self, ClientError, Load};
use crate::auth::{RequireGm, use_auth};
use crate::components::{ErrorNotice, TextField};

#[component]
pub fn GmSettingsPage() -> impl IntoView {
    view! {
        <RequireGm>
            <GmSettings />
        </RequireGm>
    }
}

#[component]
fn GmSettings() -> impl IntoView {
    let auth = use_auth();
    // `RequireGm` garantit qu'une session de MJ est ouverte. Les panneaux sont
    // construits une fois ; seules les valeurs ci-dessous suivent les changements.
    let name = auth.me.with_untracked(|me| match me {
        Load::Ready(me) => me.gm.as_ref().map(|gm| gm.display_name.clone()),
        _ => None,
    });
    let password_set = Memo::new(move |_| {
        auth.me
            .with(|me| matches!(me, Load::Ready(me) if me.gm_password_set))
    });
    let local = Memo::new(move |_| {
        auth.me
            .with(|me| matches!(me, Load::Ready(me) if me.local_gm_login))
    });

    view! {
        <section class="page page-narrow">
            <A href="/mj" attr:class="back-link">"← Vos campagnes"</A>
            <header class="page-header">
                <div>
                    <p class="kicker">"Espace maître du jeu"</p>
                    <h1>"Réglages"</h1>
                </div>
            </header>
            <NamePanel initial=name.unwrap_or_default() />
            <PasswordPanel password_set=password_set />
            <Show when=move || !local.get()>
                <LogoutPanel />
            </Show>
        </section>
    }
}

#[component]
fn NamePanel(initial: String) -> impl IntoView {
    let auth = use_auth();
    let name = RwSignal::new(initial);
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let state = RwSignal::new("");

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        failure.set(None);
        errors.set(vec![]);
        let request = DisplayNameRequest {
            display_name: name.get_untracked(),
            role: Role::Gm,
        };
        state.set("Enregistrement…");
        spawn_local(async move {
            match api::put::<_, User>(routes::AUTH_NAME, &request).await {
                Ok(user) => {
                    name.set(user.display_name);
                    state.set("Enregistré");
                    auth.refresh();
                }
                Err(error) => {
                    state.set("");
                    auth.handle(&error);
                    errors.set(error.fields.clone());
                    if error.fields.is_empty() {
                        failure.set(Some(error));
                    }
                }
            }
        });
    };

    view! {
        <form class="panel form" on:submit=submit novalidate>
            <h2>"Votre nom"</h2>
            <p class="muted">"Le nom sous lequel vos joueurs vous voient."</p>
            <TextField label="Nom affiché" name="display_name" value=name errors=errors />
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary">"Enregistrer"</button>
                <span class="save-state" role="status">{move || state.get()}</span>
            </div>
        </form>
    }
}

#[component]
fn PasswordPanel(password_set: Memo<bool>) -> impl IntoView {
    let auth = use_auth();
    let current = RwSignal::new(String::new());
    let new_password = RwSignal::new(String::new());
    let confirmation = RwSignal::new(String::new());
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let done = RwSignal::new("");
    let busy = RwSignal::new(false);

    let reset = move || {
        current.set(String::new());
        new_password.set(String::new());
        confirmation.set(String::new());
    };

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        done.set("");

        let new_value = new_password.get_untracked();
        if let Err(invalid) = check_new_password("new_password", &new_value) {
            errors.set(invalid.fields);
            return;
        }
        if new_value != confirmation.get_untracked() {
            errors.set(vec![FieldError {
                field: "confirmation".into(),
                message: "Les deux saisies diffèrent.".into(),
            }]);
            return;
        }
        errors.set(vec![]);

        let request = GmPasswordChange {
            current_password: current.get_untracked(),
            new_password: new_value,
        };
        busy.set(true);
        spawn_local(async move {
            match api::put_unit(routes::AUTH_GM_PASSWORD, &request).await {
                Ok(()) => {
                    reset();
                    done.set("Mot de passe enregistré. Les autres appareils ont été déconnectés.");
                    auth.refresh();
                }
                Err(error) => {
                    auth.handle(&error);
                    errors.set(error.fields.clone());
                    if error.fields.is_empty() {
                        failure.set(Some(error));
                    }
                }
            }
            busy.set(false);
        });
    };

    let remove = move |_| {
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        done.set("");
        let request = GmPasswordRemoval {
            current_password: current.get_untracked(),
        };
        busy.set(true);
        spawn_local(async move {
            match api::delete_with(routes::AUTH_GM_PASSWORD, &request).await {
                Ok(()) => {
                    reset();
                    done.set("Mot de passe supprimé.");
                    auth.refresh();
                }
                Err(error) => {
                    auth.handle(&error);
                    errors.set(error.fields.clone());
                    if error.fields.is_empty() {
                        failure.set(Some(error));
                    }
                }
            }
            busy.set(false);
        });
    };

    view! {
        <form class="panel form" on:submit=submit novalidate>
            <h2>"Mot de passe du MJ"</h2>
            <p class="muted">
                {move || if password_set.get() {
                    "Un mot de passe est défini : vous pouvez administrer vos campagnes depuis un \
                     autre appareil (tablette, second ordinateur)."
                } else {
                    "Aucun mot de passe : l'espace MJ ne s'ouvre que sur l'ordinateur qui héberge \
                     JDR Tool. Définissez-en un pour l'ouvrir depuis un autre appareil."
                }}
            </p>
            <Show when=move || password_set.get()>
                <TextField
                    label="Mot de passe actuel"
                    name="current_password"
                    value=current
                    errors=errors
                    input_type="password"
                    autocomplete="current-password"
                />
            </Show>
            <TextField
                label="Nouveau mot de passe"
                name="new_password"
                value=new_password
                errors=errors
                input_type="password"
                autocomplete="new-password"
                hint="10 caractères au moins. Une phrase facile à retenir fait très bien l'affaire."
            />
            <TextField
                label="Confirmation"
                name="confirmation"
                value=confirmation
                errors=errors
                input_type="password"
                autocomplete="new-password"
            />
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary" disabled=move || busy.get()>
                    {move || if password_set.get() { "Changer le mot de passe" } else { "Définir le mot de passe" }}
                </button>
                <Show when=move || password_set.get()>
                    <button type="button" class="button button-danger" on:click=remove disabled=move || busy.get()>
                        "Supprimer le mot de passe"
                    </button>
                </Show>
                <span class="save-state" role="status">{move || done.get()}</span>
            </div>
        </form>
    }
}

#[component]
fn LogoutPanel() -> impl IntoView {
    let auth = use_auth();
    let failure = RwSignal::new(None::<ClientError>);
    let logout = move |_| {
        spawn_local(async move {
            match api::post_unit(routes::AUTH_LOGOUT, &LogoutRequest { role: Role::Gm }).await {
                Ok(()) => auth.refresh(),
                Err(error) => failure.set(Some(error)),
            }
        });
    };
    view! {
        <div class="panel">
            <h2>"Session"</h2>
            <p class="muted">"Fermez la session du MJ sur cet appareil quand vous avez terminé."</p>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <button type="button" class="button" on:click=logout>"Se déconnecter"</button>
        </div>
    }
}
