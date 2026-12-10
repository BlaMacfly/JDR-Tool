//! Réglages du maître du jeu : nom affiché, partage sur le réseau, connexion
//! à distance, packs de ressources, mot de passe, session.

use jdr_core::user::check_new_password;
use jdr_core::{FieldError, Role, User};
use jdr_shared::{
    DisplayNameRequest, GmPasswordChange, GmPasswordRemoval, LogoutRequest, NETWORK_PORT_MIN,
    NetworkAddress, NetworkMode, NetworkStatus, NetworkUpdate, routes,
};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;

use crate::api::{self, ClientError, Load};
use crate::auth::{RequireGm, use_auth};
use crate::components::{ErrorNotice, Loading, TextField};
use crate::js;
use crate::pages::remote::{PacksPanel, RemotePanel};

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
            <NetworkPanel password_set=password_set />
            <RemotePanel />
            <PacksPanel />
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

/// Partage du serveur sur le réseau local, pour que les joueurs rejoignent
/// depuis leurs appareils.
#[component]
fn NetworkPanel(password_set: Memo<bool>) -> impl IntoView {
    let auth = use_auth();
    let status = RwSignal::new(Load::<NetworkStatus>::Loading);
    let port = RwSignal::new(String::new());
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);

    let show = move |loaded: NetworkStatus| {
        port.set(loaded.port.to_string());
        status.set(Load::Ready(loaded));
    };
    spawn_local(async move {
        match api::get::<NetworkStatus>(routes::NETWORK).await {
            Ok(loaded) => show(loaded),
            Err(error) => {
                auth.handle(&error);
                status.set(Load::Failed(error));
            }
        }
    });

    let apply = move |enabled: bool| {
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        let Ok(port_number) = port.get_untracked().trim().parse::<u16>() else {
            errors.set(vec![FieldError {
                field: "port".into(),
                message: format!("Un nombre entre {NETWORK_PORT_MIN} et 65535."),
            }]);
            return;
        };
        errors.set(vec![]);
        busy.set(true);
        let request = NetworkUpdate {
            enabled,
            port: port_number,
        };
        spawn_local(async move {
            match api::put::<_, NetworkStatus>(routes::NETWORK, &request).await {
                Ok(updated) => show(updated),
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
        <div class="panel">
            <h2>"Partage sur le réseau"</h2>
            {move || match status.get() {
                Load::Loading => view! { <Loading /> }.into_any(),
                Load::Failed(error) => view! { <ErrorNotice error=error /> }.into_any(),
                Load::Ready(current) => {
                    let shared = current.mode == NetworkMode::Shared;
                    let shared_port = current.port;
                    match current.mode {
                        NetworkMode::Exposed => view! {
                            <p>
                                {format!(
                                    "Ce serveur écoute déjà sur le réseau (port {}) : vos joueurs                                      le rejoignent à l'une de ces adresses.",
                                    current.port
                                )}
                            </p>
                            <AddressList addresses=current.addresses />
                        }
                        .into_any(),
                        NetworkMode::Local | NetworkMode::Shared => view! {
                            {if shared {
                                view! {
                                    <p class="notice notice-info" role="status">
                                        {format!("Partagé sur le réseau, port {shared_port}.")}
                                    </p>
                                    <p class="muted">
                                        "Donnez à vos joueurs l'adresse de leur réseau, ou plus "
                                        "simplement le lien d'invitation d'une campagne : il "
                                        "l'utilise déjà."
                                    </p>
                                    <AddressList addresses=current.addresses />
                                }
                                .into_any()
                            } else {
                                view! {
                                    <p class="muted">
                                        "Pour l'instant, JDR Tool ne s'ouvre que sur cet ordinateur. "
                                        "Partagez-le pour que vos joueurs le rejoignent depuis leurs "
                                        "appareils : même box ou même Wi-Fi, ou réseau privé "
                                        "virtuel (Hamachi, ZeroTier, Tailscale) pour jouer à "
                                        "distance."
                                    </p>
                                    {current.problem.map(|problem| view! {
                                        <p class="notice notice-error" role="alert">
                                            "Le partage n'a pas pu se rouvrir : "{problem}
                                        </p>
                                    })}
                                }
                                .into_any()
                            }}
                            <TextField
                                label="Port"
                                name="port"
                                value=port
                                errors=errors
                                input_type="number"
                                hint="17879 convient presque toujours. À changer seulement s'il est déjà pris."
                            />
                            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
                            <div class="form-actions">
                                {if shared {
                                    view! {
                                        <Show when=move || port.get().trim() != shared_port.to_string()>
                                            <button
                                                type="button"
                                                class="button button-primary"
                                                disabled=move || busy.get()
                                                on:click=move |_| apply(true)
                                            >
                                                "Changer de port"
                                            </button>
                                        </Show>
                                        <button
                                            type="button"
                                            class="button"
                                            disabled=move || busy.get()
                                            on:click=move |_| apply(false)
                                        >
                                            "Arrêter le partage"
                                        </button>
                                    }
                                    .into_any()
                                } else {
                                    view! {
                                        <button
                                            type="button"
                                            class="button button-primary"
                                            disabled=move || busy.get()
                                            on:click=move |_| apply(true)
                                        >
                                            {move || if busy.get() { "Ouverture…" } else { "Partager sur le réseau" }}
                                        </button>
                                    }
                                    .into_any()
                                }}
                            </div>
                            <p class="field-hint">
                                "À la première ouverture, le pare-feu de Windows demande "
                                "l'autorisation : acceptez au moins pour les réseaux privés. Les "
                                "échanges ne sont pas chiffrés : ne partagez que sur un réseau de "
                                "confiance. "
                                {move || if password_set.get() {
                                    "Avec votre mot de passe, l'espace MJ s'ouvre aussi depuis les \
                                     autres appareils du réseau."
                                } else {
                                    "Votre espace MJ, lui, reste réservé à cet ordinateur tant que \
                                     vous n'avez pas défini de mot de passe."
                                }}
                            </p>
                        }
                        .into_any(),
                    }
                }
            }}
        </div>
    }
}

/// Adresses où le serveur est joignable, avec un bouton pour copier chacune.
#[component]
fn AddressList(addresses: Vec<NetworkAddress>) -> impl IntoView {
    if addresses.is_empty() {
        return view! {
            <p class="muted">
                "Aucune carte réseau n'a été trouvée : vérifiez que l'ordinateur est connecté."
            </p>
        }
        .into_any();
    }
    let copied = RwSignal::new(None::<String>);
    view! {
        <ul class="address-list">
            {addresses
                .into_iter()
                .map(|address| {
                    let url = address.url.clone();
                    let marker = url.clone();
                    view! {
                        <li class="address">
                            <div class="address-who">
                                <span class="address-url">{address.url.clone()}</span>
                                <span class="address-meta">
                                    {address.label}
                                    {(!address.interface.is_empty())
                                        .then(|| format!(" · {}", address.interface))}
                                </span>
                            </div>
                            <button
                                type="button"
                                class="button button-small"
                                on:click=move |_| {
                                    let url = url.clone();
                                    spawn_local(async move {
                                        if js::copy_text(&url).await.is_ok() {
                                            copied.set(Some(url));
                                        }
                                    });
                                }
                            >
                                {move || {
                                    if copied.get().as_deref() == Some(marker.as_str()) {
                                        "Copiée"
                                    } else {
                                        "Copier"
                                    }
                                }}
                            </button>
                        </li>
                    }
                })
                .collect_view()}
        </ul>
    }
    .into_any()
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
