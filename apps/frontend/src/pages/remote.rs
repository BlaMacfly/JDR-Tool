//! Connexion à distance sans redirection de port, et packs de ressources.
//!
//! - [`RemotePanel`] (réglages du MJ) : héberger, code d'invitation, relais,
//!   état du réseau et joueurs connectés ;
//! - [`PacksPanel`] (réglages du MJ) : bibliothèque des packs ;
//! - [`JoinRemotePanel`] (espaces MJ et joueur de l'application) : rejoindre
//!   la partie d'un autre MJ avec son code, ou un serveur par son adresse ;
//! - [`CampaignPacksPanel`] (onglet Campagne) : packs demandés par la campagne ;
//! - [`TunnelBanner`] (page de campagne du joueur) : quand la page arrive par
//!   un tunnel, télécharge les packs de la campagne et montre la connexion.

use std::time::Duration;

use jdr_core::{CampaignId, FieldError};
use jdr_shared::{
    AddServerRequest, CampaignPacks, JoinRemoteRequest, JoinedRemote, KnownServer, PackSyncRequest,
    PackSyncStatus, PacksView, PeerLink, RelayChoice, RemoteSettings, RemoteStatus, Route,
    SyncState, TunnelStatus, routes,
};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::{self, ClientError, Load};
use crate::auth::use_auth;
use crate::components::{ErrorNotice, Loading};
use crate::js;

/// Taille lisible, en unités décimales comme les explorateurs de fichiers.
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["o", "ko", "Mo", "Go", "To"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    let number = if unit == 0 || value >= 100.0 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}").replace('.', ",")
    };
    format!("{number}\u{a0}{}", UNITS[unit])
}

fn route_label(link: &PeerLink) -> String {
    let route = match link.route {
        Route::Direct => "connexion directe",
        Route::Relay => "par relais",
        Route::Connecting => "connexion en cours",
    };
    match link.rtt_ms {
        Some(ms) if link.route != Route::Connecting => format!("{route} · {ms}\u{a0}ms"),
        _ => route.to_owned(),
    }
}

fn navigate_to(url: &str) {
    if let Some(window) = web_sys::window() {
        let _ = window.location().set_href(url);
    }
}

/// Héberger une partie à distance.
#[component]
pub fn RemotePanel() -> impl IntoView {
    let auth = use_auth();
    let status = RwSignal::new(Load::<RemoteStatus>::Loading);
    let relays = RwSignal::new(RelayChoice::Public);
    let custom = RwSignal::new(String::new());
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    let copied = RwSignal::new(false);
    let form_ready = StoredValue::new(false);

    let show = move |loaded: RemoteStatus| {
        if !form_ready.get_value() {
            relays.set(loaded.settings.relays);
            custom.set(loaded.settings.custom_relays.join("\n"));
            form_ready.set_value(true);
        }
        status.set(Load::Ready(loaded));
    };
    let load = move || {
        spawn_local(async move {
            match api::get::<RemoteStatus>(routes::REMOTE).await {
                Ok(loaded) => show(loaded),
                Err(error) => {
                    auth.handle(&error);
                    if !form_ready.get_value() {
                        status.set(Load::Failed(error));
                    }
                }
            }
        });
    };
    load();
    if let Ok(handle) = set_interval_with_handle(load, Duration::from_secs(3)) {
        on_cleanup(move || handle.clear());
    }

    let apply = move |hosting: bool| {
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        errors.set(vec![]);
        busy.set(true);
        let request = RemoteSettings {
            hosting,
            relays: relays.get_untracked(),
            custom_relays: custom
                .get_untracked()
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .collect(),
        };
        spawn_local(async move {
            match api::put::<_, RemoteStatus>(routes::REMOTE, &request).await {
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
    let hosting = move || status.with(|s| matches!(s, Load::Ready(s) if s.settings.hosting));

    view! {
        <div class="panel">
            <h2>"Connexion à distance"</h2>
            <p class="muted">
                "Vos joueurs vous rejoignent par Internet, sans rien régler sur votre box : "
                "JDR Tool relie directement vos appareils par une connexion chiffrée, en "
                "traversant les NAT et les pare-feu quand c'est possible, et passe par un relais "
                "quand ça ne l'est pas. Chaque joueur a besoin de l'application JDR Tool "
                "(Windows, Linux ou Android) et de votre code d'invitation."
            </p>
            {move || match status.get() {
                Load::Loading => view! { <Loading /> }.into_any(),
                Load::Failed(error) => view! { <ErrorNotice error=error /> }.into_any(),
                Load::Ready(current) => view! { <RemoteState current=current copied=copied /> }.into_any(),
            }}
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <Show
                    when=hosting
                    fallback=move || view! {
                        <button type="button" class="button button-primary" disabled=move || busy.get()
                            on:click=move |_| apply(true)>
                            {move || if busy.get() { "Démarrage…" } else { "Accepter des joueurs à distance" }}
                        </button>
                    }
                >
                    <button type="button" class="button" disabled=move || busy.get() on:click=move |_| apply(false)>
                        "Arrêter la connexion à distance"
                    </button>
                </Show>
            </div>
            <details class="advanced">
                <summary>"Relais"</summary>
                <p class="field-hint">
                    "Le relais ne sert que si la connexion directe échoue (NAT strict, pare-feu "
                    "d'entreprise). Il ne voit passer que des données chiffrées."
                </p>
                <fieldset class="choice-list">
                    {[
                        (RelayChoice::Public, "Relais publics gratuits du projet iroh (par défaut)"),
                        (RelayChoice::Custom, "Mes propres relais (auto-hébergés)"),
                        (RelayChoice::Disabled, "Aucun relais : connexion directe seulement"),
                    ]
                        .into_iter()
                        .map(|(choice, label)| view! {
                            <label class="choice">
                                <input type="radio" name="relays" prop:checked=move || relays.get() == choice
                                    on:change=move |_| relays.set(choice) />
                                <span>{label}</span>
                            </label>
                        })
                        .collect_view()}
                </fieldset>
                <Show when=move || relays.get() == RelayChoice::Custom>
                    <label class="field">
                        <span class="field-label">"Adresses des relais, une par ligne"</span>
                        <textarea class="input" name="custom_relays" rows="2" placeholder="https://relais.exemple.fr"
                            prop:value=move || custom.get() on:input=move |ev| custom.set(event_target_value(&ev))></textarea>
                        {move || errors.with(|list| list.iter().find(|e| e.field == "custom_relays").map(|e| {
                            view! { <span class="field-error">{e.message.clone()}</span> }
                        }))}
                        <span class="field-hint">
                            "Un relais se monte sur un petit serveur avec le programme libre iroh-relay "
                            "(voir la documentation de JDR Tool). Vos joueurs n'ont rien à régler : "
                            "l'adresse du relais est dans le code d'invitation."
                        </span>
                    </label>
                </Show>
                <div class="form-actions">
                    <button type="button" class="button button-small" disabled=move || busy.get()
                        on:click=move |_| apply(hosting())>
                        "Enregistrer le choix des relais"
                    </button>
                </div>
            </details>
        </div>
    }
}

#[component]
fn RemoteState(current: RemoteStatus, copied: RwSignal<bool>) -> impl IntoView {
    if let Some(problem) = current.problem {
        return view! {
            <p class="notice notice-error" role="alert">"La connexion à distance n'a pas pu démarrer : "{problem}</p>
        }
        .into_any();
    }
    if !current.settings.hosting {
        return view! { <p class="notice">"Fermée : seuls les appareils de votre réseau peuvent vous rejoindre."</p> }
            .into_any();
    }
    let relay = match (&current.home_relay, current.relay_connected) {
        (Some(url), true) => format!("Relais joint : {url}"),
        (_, false) if current.settings.relays == RelayChoice::Disabled => "Sans relais.".to_owned(),
        _ => "Connexion au relais en cours…".to_owned(),
    };
    let nat = current.nat.map(|nat| {
        if !nat.udp {
            ("notice-warning", "L'UDP semble bloqué par votre réseau : tout passera par le relais (plus lent).")
        } else if nat.hard_nat == Some(true) {
            ("notice-warning", "NAT strict détecté : la connexion directe échouera souvent et le relais prendra le relais.")
        } else {
            ("notice-info", "Réseau favorable : la connexion directe devrait aboutir avec la plupart des joueurs.")
        }
    });
    let invitation = current.invitation.clone();
    view! {
        <p class="notice notice-info" role="status">"Ouverte : vos joueurs peuvent vous rejoindre avec ce code."</p>
        {match invitation {
            Some(code) => {
                let text = code.clone();
                view! {
                    <div class="invitation">
                        <code class="invitation-code">{code}</code>
                        <button type="button" class="button button-small" on:click=move |_| {
                            let text = text.clone();
                            spawn_local(async move {
                                if js::copy_text(&text).await.is_ok() {
                                    copied.set(true);
                                }
                            });
                        }>{move || if copied.get() { "Copié" } else { "Copier le code" }}</button>
                    </div>
                    <p class="field-hint">
                        "Le code désigne ce serveur et reste le même d'une séance à l'autre. Il ne "
                        "suffit pas pour entrer : vos joueurs ont encore besoin du code d'accès de "
                        "la campagne."
                    </p>
                }
                .into_any()
            }
            None => view! { <Loading /> }.into_any(),
        }}
        <p class="muted">{relay}</p>
        {nat.map(|(class, text)| view! { <p class=format!("notice {class}")>{text}</p> })}
        <h3>"Joueurs connectés à distance"</h3>
        {if current.peers.is_empty() {
            view! { <p class="muted">"Personne pour l'instant."</p> }.into_any()
        } else {
            view! {
                <ul class="peer-list">
                    {current.peers.iter().map(|peer| view! {
                        <li class="peer">
                            <span class=format!("route route-{}", match peer.route {
                                Route::Direct => "direct",
                                Route::Relay => "relay",
                                Route::Connecting => "connecting",
                            })>{route_label(peer)}</span>
                            <span class="roster-meta">
                                {format!("appareil {} · {} reçus · {} envoyés",
                                    peer.peer, format_bytes(peer.bytes_received), format_bytes(peer.bytes_sent))}
                            </span>
                        </li>
                    }).collect_view()}
                </ul>
            }
            .into_any()
        }}
    }
    .into_any()
}

/// Bibliothèque des packs de ressources.
#[component]
pub fn PacksPanel() -> impl IntoView {
    let auth = use_auth();
    let view_state = RwSignal::new(Load::<PacksView>::Loading);
    let busy = RwSignal::new(false);
    let failure = RwSignal::new(None::<ClientError>);
    let copied = RwSignal::new(false);
    let fetch = move |scan: bool| {
        busy.set(scan);
        failure.set(None);
        spawn_local(async move {
            let result = if scan {
                api::post::<_, PacksView>(routes::PACKS_SCAN, &serde_json::json!({})).await
            } else {
                api::get::<PacksView>(routes::PACKS).await
            };
            match result {
                Ok(view) => view_state.set(Load::Ready(view)),
                Err(error) => {
                    auth.handle(&error);
                    if scan {
                        failure.set(Some(error));
                    } else {
                        view_state.set(Load::Failed(error));
                    }
                }
            }
            busy.set(false);
        });
    };
    fetch(false);

    view! {
        <div class="panel">
            <h2>"Packs de ressources"</h2>
            <p class="muted">
                "Images, sons, musiques… Un pack est un dossier ; vos joueurs à distance "
                "téléchargent ceux de la campagne (onglet Campagne) en la rejoignant, une fois "
                "pour toutes : ensuite, seuls les fichiers nouveaux ou modifiés repassent par le "
                "réseau. Chaque fichier est vérifié à l'arrivée, et un téléchargement coupé "
                "reprend où il s'était arrêté."
            </p>
            {move || match view_state.get() {
                Load::Loading => view! { <Loading /> }.into_any(),
                Load::Failed(error) => view! { <ErrorNotice error=error /> }.into_any(),
                Load::Ready(library) => {
                    let folder = library.folder.clone();
                    view! {
                        <div class="invitation">
                            <code class="invitation-code">{library.folder.clone()}</code>
                            <button type="button" class="button button-small" on:click=move |_| {
                                let folder = folder.clone();
                                spawn_local(async move {
                                    if js::copy_text(&folder).await.is_ok() {
                                        copied.set(true);
                                    }
                                });
                            }>{move || if copied.get() { "Copié" } else { "Copier le chemin" }}</button>
                        </div>
                        <p class="field-hint">
                            "Créez dans ce dossier un sous-dossier par pack (par exemple « Forêt "
                            "maudite »), rangez-y vos fichiers comme vous voulez, puis relisez."
                        </p>
                        {if library.packs.is_empty() {
                            view! { <p class="muted">"Aucun pack pour l'instant."</p> }.into_any()
                        } else {
                            view! {
                                <ul class="pack-list">
                                    {library.packs.iter().map(|pack| view! {
                                        <li class="pack">
                                            <strong>{pack.name.clone()}</strong>
                                            <span class="roster-meta">
                                                {format!("{} fichier{} · {}", pack.files,
                                                    if pack.files > 1 { "s" } else { "" }, format_bytes(pack.bytes))}
                                            </span>
                                        </li>
                                    }).collect_view()}
                                </ul>
                            }
                            .into_any()
                        }}
                        {(!library.skipped.is_empty()).then(|| view! {
                            <details class="advanced">
                                <summary>{format!("{} élément(s) ignoré(s)", library.skipped.len())}</summary>
                                <ul class="plain-list">
                                    {library.skipped.iter().map(|s| view! { <li>{s.clone()}</li> }).collect_view()}
                                </ul>
                            </details>
                        })}
                    }
                    .into_any()
                }
            }}
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="button" class="button" disabled=move || busy.get() on:click=move |_| fetch(true)>
                    {move || if busy.get() { "Lecture (calcul des empreintes)…" } else { "Relire le dossier" }}
                </button>
            </div>
        </div>
    }
}

/// Vrai dans l'application Android : sa fenêtre n'ouvre pas les adresses en
/// HTTP, hors de l'appareil lui-même (configuration réseau de l'application).
fn is_android() -> bool {
    web_sys::window()
        .and_then(|window| window.navigator().user_agent().ok())
        .is_some_and(|agent| agent.contains("Android"))
}

fn is_invitation(text: &str) -> bool {
    text.get(..5)
        .is_some_and(|start| start.eq_ignore_ascii_case("jdr1-"))
}

fn is_plain_http(text: &str) -> bool {
    text.get(..7)
        .is_some_and(|start| start.eq_ignore_ascii_case("http://"))
}

/// Rejoindre la partie d'un autre MJ, depuis l'application : par le code
/// d'invitation de son application, ou par l'adresse de son serveur.
#[component]
pub fn JoinRemotePanel() -> impl IntoView {
    let auth = use_auth();
    let entry = RwSignal::new(String::new());
    let joined = RwSignal::new(Vec::<JoinedRemote>::new());
    let servers = RwSignal::new(Vec::<KnownServer>::new());
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    spawn_local(async move {
        if let Ok(list) = api::get::<Vec<JoinedRemote>>(routes::REMOTE_JOINED).await {
            joined.set(list);
        }
        if let Ok(list) = api::get::<Vec<KnownServer>>(routes::REMOTE_SERVERS).await {
            servers.set(list);
        }
    });
    let show_error = move |error: ClientError| {
        auth.handle(&error);
        errors.set(error.fields.clone());
        if error.fields.is_empty() {
            failure.set(Some(error));
        }
        busy.set(false);
    };

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        errors.set(vec![]);
        failure.set(None);
        let text = entry.get_untracked().trim().to_owned();
        if is_plain_http(&text) && is_android() {
            errors.set(vec![FieldError {
                field: "entry".into(),
                message: "Sur Android, l'application n'ouvre que les serveurs en https://. \
                          Pour un MJ sur votre réseau local, demandez-lui le code d'invitation \
                          de son application (« jdr1-… »)."
                    .into(),
            }]);
            return;
        }
        busy.set(true);
        spawn_local(async move {
            if is_invitation(&text) {
                let request = JoinRemoteRequest { invitation: text };
                match api::post::<_, JoinedRemote>(routes::REMOTE_JOINED, &request).await {
                    Ok(remote) => navigate_to(&remote.url),
                    Err(error) => show_error(error),
                }
            } else {
                let request = AddServerRequest { address: text };
                match api::post::<_, KnownServer>(routes::REMOTE_SERVERS, &request).await {
                    Ok(server) => navigate_to(&server.url),
                    Err(error) => show_error(error),
                }
            }
        });
    };
    let leave = move |id: u32| {
        spawn_local(async move {
            match api::delete_returning::<_, Vec<JoinedRemote>>(
                &routes::remote_joined(id),
                &serde_json::json!({}),
            )
            .await
            {
                Ok(list) => joined.set(list),
                Err(error) => {
                    auth.handle(&error);
                    failure.set(Some(error));
                }
            }
        });
    };
    let forget = move |id: u32| {
        spawn_local(async move {
            match api::delete_returning::<_, Vec<KnownServer>>(
                &routes::remote_server(id),
                &serde_json::json!({}),
            )
            .await
            {
                Ok(list) => servers.set(list),
                Err(error) => {
                    auth.handle(&error);
                    failure.set(Some(error));
                }
            }
        });
    };
    let field_message = move || {
        errors.with(|list| {
            list.iter()
                .find(|e| matches!(e.field.as_str(), "entry" | "invitation" | "address"))
                .map(|e| e.message.clone())
        })
    };

    view! {
        <form class="panel form" on:submit=submit novalidate>
            <h2>"Rejoindre une partie à distance"</h2>
            <p class="muted">
                "Votre MJ vous a donné le code d'invitation de son application (il commence par "
                "« jdr1- ») ou l'adresse de son serveur (https://…) ? Collez-le ici : la partie "
                "s'ouvre dans cette fenêtre. Le bouton « Mon application », en bas de l'écran, "
                "vous ramène ensuite ici."
            </p>
            <label class="field">
                <span class="field-label">"Code d'invitation ou adresse du serveur"</span>
                <textarea class="input invitation-input" name="invitation" rows="2" spellcheck="false"
                    autocapitalize="off" autocomplete="off"
                    placeholder="jdr1-…  ou  https://jdr.exemple.fr"
                    prop:value=move || entry.get() on:input=move |ev| entry.set(event_target_value(&ev))></textarea>
                {move || field_message().map(|message| view! { <span class="field-error">{message}</span> })}
            </label>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary" disabled=move || busy.get() || entry.get().trim().is_empty()>
                    {move || match (busy.get(), is_invitation(entry.get().trim())) {
                        (true, true) => "Connexion au MJ…",
                        (true, false) => "Vérification du serveur…",
                        (false, _) => "Rejoindre",
                    }}
                </button>
            </div>
            <Show when=move || !joined.with(Vec::is_empty)>
                <h3>"Parties ouvertes"</h3>
                <ul class="peer-list">
                    {move || joined.get().into_iter().map(|remote| {
                        let url = remote.url.clone();
                        let id = remote.id;
                        view! {
                            <li class="peer">
                                <span>{format!("Serveur {}", remote.peer)}</span>
                                <span class="roster-meta">{remote.link.as_ref().map(route_label)}</span>
                                <button type="button" class="button button-small" on:click=move |_| navigate_to(&url)>"Ouvrir"</button>
                                <button type="button" class="button button-small" on:click=move |_| leave(id)>"Quitter"</button>
                            </li>
                        }
                    }).collect_view()}
                </ul>
            </Show>
            <Show when=move || !servers.with(Vec::is_empty)>
                <h3>"Serveurs déjà ouverts"</h3>
                <ul class="peer-list">
                    {move || servers.get().into_iter().map(|server| {
                        let url = server.url.clone();
                        let id = server.id;
                        view! {
                            <li class="peer">
                                <span class="server-address">{server.url.clone()}</span>
                                <span class="roster-meta">{format!("JDR Tool {}", server.version)}</span>
                                <button type="button" class="button button-small" on:click=move |_| navigate_to(&url)>"Ouvrir"</button>
                                <button type="button" class="button button-small" on:click=move |_| forget(id)>"Retirer"</button>
                            </li>
                        }
                    }).collect_view()}
                </ul>
            </Show>
        </form>
    }
}

/// Packs demandés par une campagne.
#[component]
pub fn CampaignPacksPanel(campaign: CampaignId) -> impl IntoView {
    let auth = use_auth();
    let library = RwSignal::new(Load::<PacksView>::Loading);
    let chosen = RwSignal::new(Vec::<String>::new());
    let state = RwSignal::new("");
    let failure = RwSignal::new(None::<ClientError>);
    spawn_local(async move {
        let packs = api::get::<CampaignPacks>(&routes::campaign_packs(campaign)).await;
        match (api::get::<PacksView>(routes::PACKS).await, packs) {
            (Ok(view), Ok(packs)) => {
                chosen.set(packs.packs);
                library.set(Load::Ready(view));
            }
            (Err(error), _) | (_, Err(error)) => {
                auth.handle(&error);
                library.set(Load::Failed(error));
            }
        }
    });
    let save = move |list: Vec<String>| {
        state.set("Enregistrement…");
        failure.set(None);
        spawn_local(async move {
            match api::put::<_, CampaignPacks>(
                &routes::campaign_packs(campaign),
                &CampaignPacks { packs: list },
            )
            .await
            {
                Ok(saved) => {
                    chosen.set(saved.packs);
                    state.set("Enregistré");
                }
                Err(error) => {
                    auth.handle(&error);
                    state.set("");
                    failure.set(Some(error));
                }
            }
        });
    };

    view! {
        <div class="panel">
            <h2>"Ressources de la campagne"</h2>
            {move || match library.get() {
                Load::Loading => view! { <Loading /> }.into_any(),
                Load::Failed(error) => view! { <ErrorNotice error=error /> }.into_any(),
                Load::Ready(view) if view.packs.is_empty() => view! {
                    <p class="muted">
                        "Aucun pack dans votre bibliothèque. Déposez vos images, sons et musiques "
                        "dans le dossier des packs (Réglages), puis revenez ici."
                    </p>
                }
                .into_any(),
                Load::Ready(view) => {
                    let packs = view.packs.clone();
                    let sizes: Vec<(String, u64)> = view.packs.into_iter().map(|p| (p.name, p.bytes)).collect();
                    let total = move || {
                        chosen.with(|c| sizes.iter().filter(|(name, _)| c.contains(name)).map(|(_, b)| b).sum::<u64>())
                    };
                    view! {
                        <p class="muted">
                            "Vos joueurs connectés à distance téléchargent ces packs en rejoignant "
                            "la partie."
                        </p>
                        <fieldset class="choice-list">
                            {packs.into_iter().map(|pack| {
                                let name = pack.name.clone();
                                let toggled = name.clone();
                                view! {
                                    <label class="choice">
                                        <input type="checkbox" prop:checked=move || chosen.with(|c| c.contains(&name))
                                            on:change=move |ev| {
                                                let on = event_target_checked(&ev);
                                                let mut list = chosen.get_untracked();
                                                list.retain(|p| *p != toggled);
                                                if on {
                                                    list.push(toggled.clone());
                                                }
                                                save(list);
                                            } />
                                        <span>{pack.name.clone()}</span>
                                        <span class="roster-meta">{format_bytes(pack.bytes)}</span>
                                    </label>
                                }
                            }).collect_view()}
                        </fieldset>
                        <p class="field-hint">{move || format!("À télécharger par chaque joueur : {}", format_bytes(total()))}</p>
                    }
                    .into_any()
                }
            }}
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <span class="save-state" role="status">{move || state.get()}</span>
        </div>
    }
}

/// Partie ouverte par un tunnel : connexion et téléchargement des packs.
///
/// Les adresses `/api/tunnel/…` ne sont servies que par l'application du
/// joueur ; ouverte autrement (navigateur, réseau local), la page n'affiche
/// rien.
#[component]
pub fn TunnelBanner(campaign: CampaignId) -> impl IntoView {
    let status = RwSignal::new(None::<TunnelStatus>);
    let start = move || {
        spawn_local(async move {
            let request = PackSyncRequest { campaign };
            if let Ok(current) = api::post::<_, TunnelStatus>(routes::TUNNEL_SYNC, &request).await {
                status.set(Some(current));
            }
        });
    };
    spawn_local(async move {
        if api::get::<TunnelStatus>(routes::TUNNEL_STATUS)
            .await
            .is_ok()
        {
            start();
        }
    });
    let refresh = move || {
        if status.with_untracked(Option::is_none) {
            return;
        }
        spawn_local(async move {
            if let Ok(current) = api::get::<TunnelStatus>(routes::TUNNEL_STATUS).await {
                status.set(Some(current));
            }
        });
    };
    if let Ok(handle) = set_interval_with_handle(refresh, Duration::from_secs(1)) {
        on_cleanup(move || handle.clear());
    }

    move || {
        status.get().map(|current| {
            let home = current.home.clone();
            view! {
                <div class="panel tunnel-banner">
                    <div class="tunnel-line">
                        <span>
                            "Partie à distance · "
                            {current.link.as_ref().map_or_else(|| "reconnexion…".to_owned(), route_label)}
                        </span>
                        {home.map(|home| view! {
                            <a class="button button-small" href=home>"Quitter la partie"</a>
                        })}
                    </div>
                    <SyncProgress sync=current.sync on_retry=start />
                </div>
            }
        })
    }
}

#[component]
fn SyncProgress(
    sync: PackSyncStatus,
    on_retry: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let percent = if sync.bytes_total == 0 {
        100.0
    } else {
        sync.bytes_done as f64 / sync.bytes_total as f64 * 100.0
    };
    match sync.state {
        SyncState::Idle => ().into_any(),
        SyncState::Running if sync.files_total == 0 => view! {
            <p class="field-hint">"Préparation du téléchargement des ressources…"</p>
        }
        .into_any(),
        SyncState::Running => view! {
            <div class="sync">
                <p>
                    {format!("Téléchargement des ressources : {} sur {} ({:.0}\u{a0}%)",
                        format_bytes(sync.bytes_done), format_bytes(sync.bytes_total), percent.floor())}
                </p>
                <div class="gauge"><div class="gauge-fill" style:width=format!("{percent:.1}%")></div></div>
                <p class="field-hint">
                    {format!("{} fichier(s) sur {}", sync.files_done, sync.files_total)}
                    {sync.current.map(|c| format!(" · {c}"))}
                </p>
            </div>
        }
        .into_any(),
        SyncState::Done if sync.files_total == 0 => ().into_any(),
        SyncState::Done => view! {
            <p class="field-hint">
                {format!("Ressources à jour : {} fichier(s), {}.", sync.files_total, format_bytes(sync.bytes_total))}
                {(sync.bytes_transferred > 0).then(|| format!(" {} reçus pendant cette séance.", format_bytes(sync.bytes_transferred)))}
            </p>
        }
        .into_any(),
        SyncState::Failed => view! {
            <p class="notice notice-error" role="alert">
                "Ressources incomplètes : " {sync.error.unwrap_or_default()} " "
                <button type="button" class="button button-small" on:click=move |_| on_retry()>"Réessayer"</button>
            </p>
        }
        .into_any(),
    }
}
