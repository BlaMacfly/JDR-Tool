//! Identités du navigateur : session du MJ, identité de joueur.
//!
//! Les jetons vivent dans des cookies `HttpOnly` que ce code ne voit jamais ;
//! il ne connaît que la réponse de `GET /api/auth/me`, partagée par toute
//! l'interface au moyen d'un contexte.

use jdr_core::{FieldError, User};
use jdr_shared::{Empty, GmLoginRequest, Me, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::{self, ClientError, Load};
use crate::components::{ErrorNotice, Loading, TextField};

/// Identités connues de ce navigateur.
#[derive(Debug, Clone, Copy)]
pub struct Auth {
    pub me: RwSignal<Load<Me>>,
}

impl Auth {
    /// Crée le contexte et lance le premier chargement.
    pub fn provide() -> Self {
        let auth = Self {
            me: RwSignal::new(Load::Loading),
        };
        auth.refresh();
        provide_context(auth);
        auth
    }

    /// Recharge les identités depuis le serveur.
    pub fn refresh(self) {
        spawn_local(async move {
            self.me.set(api::get(routes::AUTH_ME).await.into());
        });
    }

    /// Le serveur a refusé une requête faute de session : on recharge pour
    /// présenter l'écran de connexion adéquat.
    pub fn handle(self, error: &ClientError) {
        if error.is_unauthorized() {
            self.refresh();
        }
    }

    /// Identité de joueur de ce navigateur, si elle existe.
    pub fn player(self) -> Option<User> {
        self.me.with(|me| match me {
            Load::Ready(me) => me.player.clone(),
            _ => None,
        })
    }

    /// Vrai si une session de MJ est ouverte.
    pub fn is_gm(self) -> bool {
        self.me
            .with(|me| matches!(me, Load::Ready(me) if me.gm.is_some()))
    }
}

pub fn use_auth() -> Auth {
    expect_context::<Auth>()
}

/// N'affiche son contenu qu'au MJ connecté.
///
/// Sur la machine qui exécute le serveur, la session du MJ s'ouvre d'elle-même ;
/// ailleurs, le mot de passe du MJ est demandé.
#[component]
pub fn RequireGm(children: ChildrenFn) -> impl IntoView {
    let auth = use_auth();
    let attempted = RwSignal::new(false);
    let failure = RwSignal::new(None::<ClientError>);

    Effect::new(move |_| {
        let wants_local_login = auth
            .me
            .with(|me| matches!(me, Load::Ready(me) if me.gm.is_none() && me.local_gm_login));
        if wants_local_login && !attempted.get_untracked() {
            attempted.set(true);
            spawn_local(async move {
                match api::post::<_, Me>(routes::AUTH_GM_LOCAL, &Empty {}).await {
                    Ok(me) => auth.me.set(Load::Ready(me)),
                    Err(error) => failure.set(Some(error)),
                }
            });
        }
    });

    let is_gm = Memo::new(move |_| auth.is_gm());

    view! {
        <Show when=move || is_gm.get() fallback=move || view! { <GmGate failure=failure /> }>
            {children()}
        </Show>
    }
}

/// Ce qui s'affiche tant que la session du MJ n'est pas ouverte.
#[component]
fn GmGate(failure: RwSignal<Option<ClientError>>) -> impl IntoView {
    let auth = use_auth();
    move || match auth.me.get() {
        Load::Loading => view! { <Loading /> }.into_any(),
        Load::Failed(error) => view! { <ErrorNotice error=error /> }.into_any(),
        Load::Ready(me) => match failure.get() {
            Some(error) => view! { <ErrorNotice error=error /> }.into_any(),
            None if me.local_gm_login => view! {
                <p class="loading" role="status">"Ouverture de la session du maître du jeu…"</p>
            }
            .into_any(),
            None => view! { <GmLogin password_set=me.gm_password_set /> }.into_any(),
        },
    }
}

/// Connexion du MJ par mot de passe, depuis un autre appareil.
#[component]
fn GmLogin(password_set: bool) -> impl IntoView {
    let auth = use_auth();
    let password = RwSignal::new(String::new());
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        failure.set(None);
        let request = GmLoginRequest {
            password: password.get_untracked(),
        };
        spawn_local(async move {
            match api::post::<_, Me>(routes::AUTH_GM_LOGIN, &request).await {
                Ok(me) => auth.me.set(Load::Ready(me)),
                Err(error) => {
                    busy.set(false);
                    password.set(String::new());
                    failure.set(Some(error));
                }
            }
        });
    };

    view! {
        <section class="page page-narrow">
            <header class="page-header">
                <div>
                    <p class="kicker">"Espace maître du jeu"</p>
                    <h1>"Connexion du MJ"</h1>
                </div>
            </header>
            {if password_set {
                view! {
                    <form class="panel form" on:submit=submit novalidate>
                        <p class="muted">
                            "Vous êtes sur un autre appareil que celui qui héberge JDR Tool : "
                            "saisissez le mot de passe du maître du jeu."
                        </p>
                        <TextField
                            label="Mot de passe du MJ"
                            name="password"
                            value=password
                            errors=errors
                            input_type="password"
                            autocomplete="current-password"
                        />
                        {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
                        <div class="form-actions">
                            <button type="submit" class="button button-primary" disabled=move || busy.get()>
                                {move || if busy.get() { "Connexion…" } else { "Se connecter" }}
                            </button>
                        </div>
                    </form>
                }
                .into_any()
            } else {
                view! {
                    <div class="panel">
                        <p>
                            "L'espace du maître du jeu s'ouvre sans mot de passe sur l'ordinateur "
                            "qui héberge JDR Tool."
                        </p>
                        <p class="muted">
                            "Pour l'administrer depuis un autre appareil, définissez d'abord un "
                            "mot de passe : dans les réglages de l'espace MJ sur cet ordinateur, "
                            "ou sur un serveur avec la commande « jdr-server set-gm-password »."
                        </p>
                    </div>
                }
                .into_any()
            }}
        </section>
    }
}
