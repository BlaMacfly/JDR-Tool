//! Espace du joueur : ses campagnes, rejoindre une campagne avec le code du MJ,
//! retrouver son identité sur un autre appareil.

use jdr_core::user::normalize_display_name;
use jdr_core::{AccessCode, FieldError, JoinPolicy, MembershipStatus, Role, User};
use jdr_shared::{
    CampaignPublicSummary, DisplayNameRequest, Empty, ErrorCode, JoinLookupRequest, LoginCode, Me,
    PlayerCampaignView, ReconnectRequest, routes,
};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_query_map};

use crate::api::{self, ClientError, Load, REFRESH_EVERY};
use crate::auth::{RequireGm, use_auth};
use crate::components::{
    ErrorNotice, Loading, MembershipBadge, StatusBadge, TextField, chosen_gm_name,
};
use crate::js;
use crate::pages::remote::JoinRemotePanel;

#[component]
pub fn PlayerSpace() -> impl IntoView {
    let auth = use_auth();
    // Code transmis par un lien d'invitation (`/joueur?code=…`).
    let invited = use_query_map()
        .with_untracked(|query| query.get("code"))
        .unwrap_or_default();
    let player_name = Memo::new(move |_| auth.player().map(|player| player.display_name));
    // Les panneaux liés à l'identité sont reconstruits quand elle change
    // (reconnexion par code), pas quand elle est simplement renommée.
    let player_id = Memo::new(move |_| auth.player().map(|player| player.id));
    let ready = Memo::new(move |_| auth.me.with(|me| matches!(me, Load::Ready(_))));

    view! {
        <section class="page page-narrow">
            <header class="page-header">
                <div>
                    <p class="kicker">"Espace joueur"</p>
                    <h1>
                        {move || match player_name.get() {
                            Some(name) => format!("Bonjour, {name}"),
                            None => "Rejoindre une campagne".to_owned(),
                        }}
                    </h1>
                </div>
            </header>
            {move || match auth.me.get() {
                Load::Loading => Some(view! { <Loading /> }.into_any()),
                Load::Failed(error) => Some(view! { <ErrorNotice error=error /> }.into_any()),
                Load::Ready(_) => None,
            }}
            <Show when=move || ready.get()>
                // Dans l'application : la partie se joue sur le serveur du MJ,
                // joint par son code d'invitation ou son adresse. Inutile quand
                // on arrive par le lien d'invitation d'une campagne d'ici.
                <Show when={
                    let invited = invited.clone();
                    move || invited.is_empty()
                        && auth.me.with(|me| matches!(me, Load::Ready(me) if me.local_gm_login))
                }>
                    <RequireGm>
                        <JoinRemotePanel />
                    </RequireGm>
                </Show>
                {move || player_id.get().map(|_| view! { <MyCampaigns /> })}
                <JoinPanel initial_code=invited.clone() />
                {move || player_id.get().map(|_| view! { <IdentityPanel /> })}
                <ReconnectPanel />
            </Show>
        </section>
    }
}

/// Les campagnes que le joueur a rejointes ou demandées, tenues à jour des
/// décisions du MJ.
#[component]
fn MyCampaigns() -> impl IntoView {
    let campaigns = RwSignal::new(Load::<Vec<PlayerCampaignView>>::Loading);
    let load = move || {
        spawn_local(async move {
            match api::get::<Vec<PlayerCampaignView>>(routes::PLAYER_CAMPAIGNS).await {
                Ok(list) => {
                    // La page a pu être quittée pendant la requête.
                    let changed = campaigns
                        .try_with_untracked(|current| match current {
                            Load::Ready(current) => current != &list,
                            _ => true,
                        })
                        .unwrap_or(false);
                    if changed {
                        campaigns.set(Load::Ready(list));
                    }
                }
                // Une coupure passagère n'efface pas une liste déjà affichée.
                Err(error) => {
                    let shown = campaigns
                        .try_with_untracked(|current| matches!(current, Load::Ready(_)))
                        .unwrap_or(true);
                    if !shown {
                        campaigns.set(Load::Failed(error));
                    }
                }
            }
        });
    };
    load();
    if let Ok(handle) = set_interval_with_handle(load, REFRESH_EVERY) {
        on_cleanup(move || handle.clear());
    }

    move || {
        match campaigns.get() {
        Load::Loading => view! { <Loading /> }.into_any(),
        Load::Failed(error) => view! { <ErrorNotice error=error /> }.into_any(),
        Load::Ready(list) if list.is_empty() => ().into_any(),
        Load::Ready(list) => view! {
            <div class="panel">
                <h2>"Vos campagnes"</h2>
                <ul class="member-list">
                    {list
                        .into_iter()
                        .map(|campaign| {
                            let href = format!("/joueur/campagnes/{}", campaign.id);
                            view! {
                                <li class="member">
                                    {campaign.illustration.map(|id| view! {
                                        <img class="campaign-thumb" src=routes::asset(id) alt="" loading="lazy" />
                                    })}
                                    <div class="member-who">
                                        <A href=href attr:class="member-name">{campaign.name}</A>
                                        <span class="member-meta">
                                            {[
                                                chosen_gm_name(&campaign.gm_name).map(|name| format!("MJ : {name}")),
                                                (!campaign.universe.is_empty()).then(|| campaign.universe.clone()),
                                            ]
                                            .into_iter()
                                            .flatten()
                                            .collect::<Vec<_>>()
                                            .join(" · ")}
                                        </span>
                                    </div>
                                    <div class="member-actions">
                                        <StatusBadge status=campaign.status />
                                        <MembershipBadge status=campaign.membership />
                                    </div>
                                </li>
                            }
                        })
                        .collect_view()}
                </ul>
            </div>
        }
        .into_any(),
    }
    }
}

/// Résultat de la dernière recherche de code.
#[derive(Debug, Clone, PartialEq)]
enum Lookup {
    Idle,
    Searching,
    Found(Box<CampaignPublicSummary>, AccessCode),
    Failed(String),
}

#[component]
fn JoinPanel(initial_code: String) -> impl IntoView {
    let code = RwSignal::new(initial_code.clone());
    let lookup = RwSignal::new(Lookup::Idle);

    let search = move || {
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
                    Ok(summary) => Lookup::Found(Box::new(summary), parsed),
                    Err(error) => Lookup::Failed(error.message),
                },
            );
        });
    };

    // Arrivée par un lien d'invitation : la recherche part d'elle-même.
    if !initial_code.is_empty() {
        search();
    }

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        search();
    };

    view! {
        <form class="panel form" on:submit=submit novalidate>
            <h2>"Rejoindre une campagne"</h2>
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
            Lookup::Found(summary, code) => view! { <FoundCampaign summary=*summary code=code /> }.into_any(),
        }}
    }
}

/// La campagne désignée par le code, et la demande pour la rejoindre.
#[component]
fn FoundCampaign(summary: CampaignPublicSummary, code: AccessCode) -> impl IntoView {
    let auth = use_auth();
    let navigate = use_navigate();
    let has_identity = Memo::new(move |_| auth.player().is_some());
    let name = RwSignal::new(String::new());
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);

    // Ce qui empêche d'entrer, s'il y a quelque chose.
    let obstacle = match summary.membership {
        Some(MembershipStatus::Banned) => {
            Some("Le maître du jeu vous a retiré l'accès à cette campagne.")
        }
        Some(MembershipStatus::Approved | MembershipStatus::Pending) => None,
        None | Some(MembershipStatus::Refused) if !summary.status.accepts_players() => Some(
            "Cette campagne n'accueille pas encore de joueurs : votre MJ doit la passer « En cours ».",
        ),
        None | Some(MembershipStatus::Refused) if summary.join_policy == JoinPolicy::Closed => {
            Some("Cette campagne n'accepte plus de nouveaux joueurs.")
        }
        None | Some(MembershipStatus::Refused) => None,
    };
    let action = match (summary.membership, summary.join_policy) {
        (Some(MembershipStatus::Approved | MembershipStatus::Pending), _) => "Ouvrir la campagne",
        (_, JoinPolicy::Open) => "Rejoindre la campagne",
        _ => "Demander à rejoindre",
    };
    let policy_note = match summary.join_policy {
        JoinPolicy::Approval => "Votre demande sera soumise à l'accord du maître du jeu.",
        JoinPolicy::Open => "Le code suffit : vous entrez directement.",
        JoinPolicy::Closed => "",
    };

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        // Sans identité, le joueur choisit d'abord le nom sous lequel il apparaît.
        let new_name = if has_identity.get_untracked() {
            None
        } else {
            match normalize_display_name(&name.get_untracked()) {
                Ok(valid) if !valid.is_empty() => Some(valid),
                Ok(_) => {
                    errors.set(vec![FieldError {
                        field: "display_name".into(),
                        message: "Indiquez le nom sous lequel le MJ vous connaîtra.".into(),
                    }]);
                    return;
                }
                Err(invalid) => {
                    errors.set(invalid.fields);
                    return;
                }
            }
        };
        errors.set(vec![]);
        busy.set(true);
        let navigate = navigate.clone();
        let code = code.clone();
        spawn_local(async move {
            if let Some(display_name) = new_name {
                let request = DisplayNameRequest {
                    display_name,
                    role: Role::Player,
                };
                match api::post::<_, Me>(routes::AUTH_PLAYER, &request).await {
                    Ok(me) => auth.me.set(Load::Ready(me)),
                    // Identité créée entre-temps (autre onglet) : on continue avec elle.
                    Err(error) if error.code == Some(ErrorCode::Conflict) => auth.refresh(),
                    Err(error) => {
                        busy.set(false);
                        errors.set(error.fields.clone());
                        if error.fields.is_empty() {
                            failure.set(Some(error));
                        }
                        return;
                    }
                }
            }
            let request = JoinLookupRequest {
                code: code.as_str().to_owned(),
            };
            match api::post::<_, PlayerCampaignView>(routes::JOIN, &request).await {
                Ok(view) => navigate(
                    &format!("/joueur/campagnes/{}", view.id),
                    Default::default(),
                ),
                Err(error) => {
                    busy.set(false);
                    failure.set(Some(error));
                }
            }
        });
    };

    view! {
        <div class="panel found" role="status">
            <p class="kicker">"Code reconnu"</p>
            <h2>{summary.name}</h2>
            <div class="found-meta">
                <StatusBadge status=summary.status />
                {summary.membership.map(|status| view! { <MembershipBadge status=status /> })}
                {(!summary.universe.is_empty())
                    .then(|| view! { <span class="campaign-universe">{summary.universe.clone()}</span> })}
            </div>
            {chosen_gm_name(&summary.gm_name)
                .map(|name| view! { <p class="muted">"Maître du jeu : " {name}</p> })}
            {(!summary.public_description.is_empty())
                .then(|| view! { <p class="prose">{summary.public_description.clone()}</p> })}
            {match obstacle {
                Some(reason) => view! { <p class="notice notice-info">{reason}</p> }.into_any(),
                None => view! {
                    <form class="form" on:submit=submit novalidate>
                        {(summary.membership.is_none() && !policy_note.is_empty())
                            .then(|| view! { <p class="muted">{policy_note}</p> })}
                        <Show when=move || !has_identity.get()>
                            <TextField
                                label="Votre nom"
                                name="display_name"
                                value=name
                                errors=errors
                                autocomplete="nickname"
                                hint="Le nom sous lequel le MJ et les autres joueurs vous verront."
                            />
                        </Show>
                        {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
                        <div class="form-actions">
                            <button type="submit" class="button button-primary" disabled=move || busy.get()>
                                {move || if busy.get() { "Un instant…" } else { action }}
                            </button>
                        </div>
                    </form>
                }
                .into_any(),
            }}
        </div>
    }
}

/// Nom du joueur, et passage sur un autre appareil.
#[component]
fn IdentityPanel() -> impl IntoView {
    let auth = use_auth();
    let name = RwSignal::new(
        auth.player()
            .map(|player| player.display_name)
            .unwrap_or_default(),
    );
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let saved = RwSignal::new("");
    let code = RwSignal::new(None::<LoginCode>);
    let code_failure = RwSignal::new(None::<ClientError>);

    let rename = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        failure.set(None);
        saved.set("");
        let request = DisplayNameRequest {
            display_name: name.get_untracked(),
            role: Role::Player,
        };
        spawn_local(async move {
            match api::put::<_, User>(routes::AUTH_NAME, &request).await {
                Ok(user) => {
                    errors.set(vec![]);
                    name.set(user.display_name);
                    saved.set("Enregistré");
                    auth.refresh();
                }
                Err(error) => {
                    errors.set(error.fields.clone());
                    if error.fields.is_empty() {
                        failure.set(Some(error));
                    }
                }
            }
        });
    };

    let new_code = move |_| {
        code_failure.set(None);
        spawn_local(async move {
            match api::post::<_, LoginCode>(routes::AUTH_PLAYER_CODE, &Empty {}).await {
                Ok(issued) => code.set(Some(issued)),
                Err(error) => code_failure.set(Some(error)),
            }
        });
    };

    view! {
        <form class="panel form" on:submit=rename novalidate>
            <h2>"Votre identité"</h2>
            <p class="muted">
                "Votre identité de joueur est gardée par ce navigateur : pas de compte, pas "
                "de mot de passe."
            </p>
            <TextField label="Votre nom" name="display_name" value=name errors=errors autocomplete="nickname" />
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button">"Renommer"</button>
                <span class="save-state" role="status">{move || saved.get()}</span>
            </div>
            <h3>"Jouer depuis un autre appareil"</h3>
            <p class="muted">
                "Obtenez un code, puis saisissez-le sur l'autre appareil, dans l'espace joueur, "
                "rubrique « J'ai un code de reconnexion ». Il ne sert qu'une fois."
            </p>
            {move || code.get().map(|issued| view! {
                <p class="notice notice-info">
                    <span class="login-code">{issued.code}</span>
                    <br />
                    "Valable jusqu'au " {js::format_date(&issued.expires_at.to_rfc3339())} "."
                </p>
            })}
            {move || code_failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <button type="button" class="button" on:click=new_code>
                {move || if code.get().is_some() { "Obtenir un nouveau code" } else { "Obtenir un code" }}
            </button>
        </form>
    }
}

/// Retrouver son identité de joueur grâce à un code de reconnexion.
#[component]
fn ReconnectPanel() -> impl IntoView {
    let auth = use_auth();
    let open = RwSignal::new(false);
    let code = RwSignal::new(String::new());
    let failure = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let current = Memo::new(move |_| auth.player().map(|player| player.display_name));

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        let parsed = match AccessCode::parse(&code.get_untracked()) {
            Ok(parsed) => parsed,
            Err(error) => {
                failure.set(Some(error.to_string()));
                return;
            }
        };
        failure.set(None);
        busy.set(true);
        spawn_local(async move {
            let request = ReconnectRequest {
                code: parsed.as_str().to_owned(),
            };
            match api::post::<_, Me>(routes::AUTH_PLAYER_RECONNECT, &request).await {
                Ok(me) => {
                    code.set(String::new());
                    open.set(false);
                    auth.me.set(Load::Ready(me));
                }
                Err(error) => failure.set(Some(error.message)),
            }
            busy.set(false);
        });
    };

    view! {
        <Show
            when=move || open.get()
            fallback=move || view! {
                <button type="button" class="button back-link" on:click=move |_| open.set(true)>
                    "J'ai un code de reconnexion"
                </button>
            }
        >
            <form class="panel form" on:submit=submit novalidate>
                <h2>"Retrouver mon identité"</h2>
                <p class="muted">
                    "Vous avez déjà joué depuis un autre appareil, ou votre navigateur a été "
                    "effacé ? Saisissez le code obtenu sur votre autre appareil, ou remis par "
                    "votre MJ."
                </p>
                {move || current.get().map(|name| view! {
                    <p class="notice notice-info">
                        "Ce navigateur porte déjà l'identité « " {name} " ». Elle sera remplacée "
                        "ici ; obtenez d'abord un code pour elle si vous voulez la retrouver."
                    </p>
                })}
                <label class="field">
                    <span class="field-label">"Code de reconnexion"</span>
                    <input
                        type="text"
                        class="input input-code"
                        name="login_code"
                        placeholder="ABCD-EFGH"
                        autocomplete="off"
                        autocapitalize="characters"
                        spellcheck="false"
                        maxlength="16"
                        bind:value=code
                    />
                </label>
                {move || failure.get().map(|message| view! {
                    <div class="notice notice-error" role="alert">{message}</div>
                })}
                <div class="form-actions">
                    <button type="submit" class="button button-primary" disabled=move || busy.get()>
                        "Retrouver mon identité"
                    </button>
                    <button type="button" class="button" on:click=move |_| open.set(false)>
                        "Annuler"
                    </button>
                </div>
            </form>
        </Show>
    }
}
