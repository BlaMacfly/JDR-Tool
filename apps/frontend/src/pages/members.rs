//! Fiche d'une campagne côté MJ : ses joueurs, l'invitation, les règles d'accès.

use jdr_core::{
    Campaign, CampaignAccess, CampaignId, CampaignStatus, JoinPolicy, Member, MembershipStatus,
    UserId,
};
use jdr_shared::{Empty, LoginCode, MemberDecision, NetworkStatus, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;

use crate::api::{self, ClientError, Load};
use crate::audio::{Audio, SoundEffect, use_audio};
use crate::auth::{Auth, use_auth};
use crate::components::{ErrorNotice, Loading, MembershipBadge};
use crate::js;
use crate::live::{Topics, refresh_on};
use crate::pages::sheet::PlayerFieldsPicker;

/// Action du MJ sur un joueur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Approve,
    Refuse,
    Ban,
    /// Retirer de la campagne, ou lever une exclusion : l'appartenance est effacée.
    Remove,
}

impl Action {
    /// Ces actions demandent une confirmation.
    const fn needs_confirmation(self) -> bool {
        matches!(self, Self::Ban | Self::Remove)
    }
}

/// Les membres d'une campagne, relus à chaque changement pour suivre les
/// demandes des joueurs. Partagés entre les onglets de la campagne.
#[derive(Debug, Clone, Copy)]
pub struct MembersFeed {
    campaign: CampaignId,
    auth: Auth,
    audio: Audio,
    pub list: RwSignal<Load<Vec<Member>>>,
    /// Joueurs connectés en ce moment.
    pub online: RwSignal<Vec<UserId>>,
}

impl MembersFeed {
    /// Charge la liste, puis la rafraîchit tant que le composant appelant vit.
    pub fn start(campaign: CampaignId) -> Self {
        let feed = Self {
            campaign,
            auth: use_auth(),
            audio: use_audio(),
            list: RwSignal::new(Load::Loading),
            online: RwSignal::new(vec![]),
        };
        feed.reload();
        refresh_on(Topics::Only(&["members"]), move || feed.reload());
        feed.reload_presence();
        refresh_on(Topics::Only(&["presence"]), move || feed.reload_presence());
        feed
    }

    pub fn reload(self) {
        spawn_local(async move {
            match api::get::<Vec<Member>>(&routes::campaign_members(self.campaign)).await {
                Ok(list) => {
                    // Une nouvelle demande est arrivée depuis la dernière
                    // lecture : on frappe à la porte.
                    let waiting = |list: &[Member]| {
                        list.iter()
                            .filter(|member| member.status == MembershipStatus::Pending)
                            .count()
                    };
                    let before = self.list.try_with_untracked(|current| match current {
                        Load::Ready(current) => Some(waiting(current)),
                        _ => None,
                    });
                    if let Some(Some(before)) = before
                        && waiting(&list) > before
                    {
                        self.audio.play(SoundEffect::JoinRequest);
                    }
                    // La page a pu être quittée pendant la requête.
                    let changed = self
                        .list
                        .try_with_untracked(|current| match current {
                            Load::Ready(current) => current != &list,
                            _ => true,
                        })
                        .unwrap_or(false);
                    if changed {
                        self.list.set(Load::Ready(list));
                    }
                }
                Err(error) => {
                    self.auth.handle(&error);
                    let shown = self
                        .list
                        .try_with_untracked(|current| matches!(current, Load::Ready(_)))
                        .unwrap_or(true);
                    if !shown {
                        self.list.set(Load::Failed(error));
                    }
                }
            }
        });
    }

    fn reload_presence(self) {
        spawn_local(async move {
            if let Ok(online) =
                api::get::<Vec<UserId>>(&routes::campaign_presence(self.campaign)).await
            {
                self.online.try_set(online);
            }
        });
    }

    /// Les joueurs acceptés : ceux à qui confier un personnage.
    pub fn approved(self) -> Vec<(UserId, String)> {
        self.list.with(|list| match list {
            Load::Ready(list) => list
                .iter()
                .filter(|member| member.status == MembershipStatus::Approved)
                .map(|member| (member.user.id, member.user.display_name.clone()))
                .collect(),
            _ => Vec::new(),
        })
    }

    /// Nombre de demandes en attente.
    pub fn pending(self) -> usize {
        self.list.with(|list| match list {
            Load::Ready(list) => list
                .iter()
                .filter(|member| member.status == MembershipStatus::Pending)
                .count(),
            _ => 0,
        })
    }
}

#[component]
pub fn PlayersPanel(
    campaign: CampaignId,
    #[prop(into)] status: Signal<CampaignStatus>,
    feed: MembersFeed,
    /// Passe la campagne « En cours ».
    on_open: Callback<()>,
) -> impl IntoView {
    let auth = use_auth();
    let members = feed.list;
    let failure = RwSignal::new(None::<ClientError>);
    let confirming = RwSignal::new(None::<(UserId, Action)>);
    let codes = RwSignal::new(Vec::<(UserId, LoginCode)>::new());
    let busy = RwSignal::new(false);
    let load = move || feed.reload();

    let act = move |user: UserId, action: Action| {
        if busy.get_untracked() {
            return;
        }
        if action.needs_confirmation() && confirming.get_untracked() != Some((user, action)) {
            confirming.set(Some((user, action)));
            return;
        }
        confirming.set(None);
        failure.set(None);
        busy.set(true);
        spawn_local(async move {
            let path = routes::campaign_member(campaign, user);
            let result = match action {
                Action::Approve | Action::Refuse | Action::Ban => {
                    let status = match action {
                        Action::Approve => MembershipStatus::Approved,
                        Action::Refuse => MembershipStatus::Refused,
                        _ => MembershipStatus::Banned,
                    };
                    api::put::<_, Member>(&path, &MemberDecision { status })
                        .await
                        .map(|_| ())
                }
                Action::Remove => api::delete_with(&path, &Empty {}).await,
            };
            if let Err(error) = result {
                auth.handle(&error);
                failure.set(Some(error));
            }
            if matches!(action, Action::Ban | Action::Remove) {
                codes.update(|codes| codes.retain(|(id, _)| *id != user));
            }
            busy.set(false);
            load();
        });
    };

    let issue_code = move |user: UserId| {
        failure.set(None);
        spawn_local(async move {
            match api::post::<_, LoginCode>(
                &routes::campaign_member_code(campaign, user),
                &Empty {},
            )
            .await
            {
                Ok(code) => codes.update(|codes| {
                    codes.retain(|(id, _)| *id != user);
                    codes.push((user, code));
                }),
                Err(error) => {
                    auth.handle(&error);
                    failure.set(Some(error));
                }
            }
        });
    };

    view! {
        <div class="panel">
            <h2>"Joueurs"</h2>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            {move || match members.get() {
                Load::Loading => view! { <Loading /> }.into_any(),
                Load::Failed(error) => view! { <ErrorNotice error=error /> }.into_any(),
                Load::Ready(list) if list.is_empty() => view! {
                    <p class="muted">
                        "Aucun joueur pour l'instant. Transmettez le code d'accès ou le lien "
                        "d'invitation : les demandes apparaîtront ici."
                    </p>
                    <Show when=move || status.get() != CampaignStatus::Active>
                        <div class="notice notice-info">
                            <p>
                                "La campagne doit être « En cours » pour que les joueurs puissent "
                                "la rejoindre."
                            </p>
                            <button class="button" type="button" on:click=move |_| on_open.run(())>
                                "Passer la campagne « En cours »"
                            </button>
                        </div>
                    </Show>
                }
                .into_any(),
                Load::Ready(list) => view! {
                    <ul class="member-list">
                        {list
                            .into_iter()
                            .map(|member| view! {
                                <MemberRow
                                    online=Signal::derive({
                                        let user = member.user.id;
                                        move || feed.online.with(|online| online.contains(&user))
                                    })
                                    member=member
                                    act=act
                                    issue_code=issue_code
                                    confirming=confirming
                                    codes=codes
                                    busy=busy
                                />
                            })
                            .collect_view()}
                    </ul>
                }
                .into_any(),
            }}
        </div>
    }
}

#[component]
fn MemberRow(
    member: Member,
    online: Signal<bool>,
    act: impl Fn(UserId, Action) + Copy + Send + Sync + 'static,
    issue_code: impl Fn(UserId) + Copy + Send + Sync + 'static,
    confirming: RwSignal<Option<(UserId, Action)>>,
    codes: RwSignal<Vec<(UserId, LoginCode)>>,
    busy: RwSignal<bool>,
) -> impl IntoView {
    let user = member.user.id;
    let name = member.user.display_name.clone();
    let status = member.status;
    let meta = match (status, member.last_seen_at) {
        (MembershipStatus::Pending, _) => format!(
            "Demande du {}",
            js::format_date(&member.requested_at.to_rfc3339())
        ),
        (_, Some(seen)) => format!("Dernière visite : {}", js::format_date(&seen.to_rfc3339())),
        (_, None) => "Aucune visite de la campagne pour l'instant".to_owned(),
    };

    let button = move |label: &'static str, class: &'static str, action: Action| {
        view! {
            <button
                type="button"
                class=format!("button button-small {class}")
                disabled=move || busy.get()
                on:click=move |_| act(user, action)
            >
                {label}
            </button>
        }
    };
    let actions = match status {
        MembershipStatus::Pending => view! {
            {button("Accepter", "button-primary", Action::Approve)}
            {button("Refuser", "", Action::Refuse)}
            {button("Exclure", "button-danger", Action::Ban)}
        }
        .into_any(),
        MembershipStatus::Approved => view! {
            <button type="button" class="button button-small" on:click=move |_| issue_code(user)>
                "Code de reconnexion"
            </button>
            {button("Retirer", "", Action::Remove)}
            {button("Exclure", "button-danger", Action::Ban)}
        }
        .into_any(),
        MembershipStatus::Refused => view! {
            {button("Accepter", "button-primary", Action::Approve)}
            {button("Effacer", "", Action::Remove)}
            {button("Exclure", "button-danger", Action::Ban)}
        }
        .into_any(),
        MembershipStatus::Banned => view! {
            {button("Lever l'exclusion", "", Action::Remove)}
            {button("Accepter", "button-primary", Action::Approve)}
        }
        .into_any(),
    };

    let confirm_name = name.clone();
    let code_name = name.clone();
    view! {
        <li class="member" class:member-pending=status == MembershipStatus::Pending>
            <div class="member-who">
                <span class="member-name">
                    {name}
                    <Show when=move || online.get()>
                        " "
                        <span class="badge badge-live">"En ligne"</span>
                    </Show>
                </span>
                <span class="member-meta">{meta}</span>
            </div>
            <div class="member-actions">
                <MembershipBadge status=status />
                {actions}
            </div>
            {move || {
                confirming.get().filter(|(id, _)| *id == user).map(|(_, action)| {
                    let question = match action {
                        Action::Ban => format!(
                            "Exclure {confirm_name} ? Le code d'accès ne lui permettra plus de \
                             demander à rejoindre la campagne."
                        ),
                        _ if status == MembershipStatus::Banned => format!(
                            "Lever l'exclusion ? {confirm_name} pourra de nouveau demander à \
                             rejoindre la campagne avec le code d'accès."
                        ),
                        _ => format!(
                            "Retirer {confirm_name} de la campagne ? Le code d'accès lui \
                             permettra de redemander à la rejoindre."
                        ),
                    };
                    view! {
                        <div class="member-code notice notice-info">
                            <p>{question}</p>
                            <div class="form-actions">
                                <button
                                    type="button"
                                    class="button button-small button-danger"
                                    on:click=move |_| act(user, action)
                                >
                                    "Confirmer"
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
                    }
                })
            }}
            {move || {
                codes
                    .with(|codes| codes.iter().find(|(id, _)| *id == user).map(|(_, c)| c.clone()))
                    .map(|code| view! {
                        <div class="member-code notice notice-info">
                            "Code de reconnexion pour " {code_name.clone()} " : "
                            <span class="login-code">{code.code}</span>
                            <br />
                            "À saisir dans l'espace joueur, rubrique « J'ai un code de "
                            "reconnexion ». Une seule utilisation, valable jusqu'au "
                            {js::format_date(&code.expires_at.to_rfc3339())} "."
                        </div>
                    })
            }}
        </li>
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CopyState {
    Idle,
    Copied,
    Refused,
}

/// Code d'accès et lien d'invitation à transmettre aux joueurs.
#[component]
pub fn InvitePanel(campaign: CampaignId, initial_code: String) -> impl IntoView {
    let auth = use_auth();
    let code = RwSignal::new(initial_code);
    let copy_state = RwSignal::new(CopyState::Idle);
    let confirming = RwSignal::new(false);
    let failure = RwSignal::new(None::<ClientError>);
    let local_only = js::page_is_loopback();
    // Sur la machine du serveur, l'adresse de la page ne sert à rien aux
    // joueurs : les liens utilisent les adresses du partage sur le réseau.
    let network = RwSignal::new(None::<NetworkStatus>);
    if local_only {
        spawn_local(async move {
            if let Ok(status) = api::get::<NetworkStatus>(routes::NETWORK).await {
                network.set(Some(status));
            }
        });
    }
    // Adresses où joindre le serveur, avec leur libellé ; la première sert au
    // lien principal.
    let origins = move || -> Vec<(String, String)> {
        network.with(|status| match status {
            Some(status) if !status.addresses.is_empty() => status
                .addresses
                .iter()
                .map(|address| (address.url.clone(), address.label.clone()))
                .collect(),
            _ => vec![(js::page_origin(), String::new())],
        })
    };
    let shared =
        move || network.with(|status| status.as_ref().is_some_and(|s| !s.addresses.is_empty()));
    let link_for = move |origin: &str| format!("{origin}/joueur?code={}", code.get());
    let link = move || link_for(&origins()[0].0);

    let copy = move |text: String| {
        spawn_local(async move {
            copy_state.set(match js::copy_text(&text).await {
                Ok(()) => CopyState::Copied,
                Err(_) => CopyState::Refused,
            });
        });
    };

    let renew = move |_| {
        confirming.set(false);
        failure.set(None);
        spawn_local(async move {
            match api::post::<_, Campaign>(&routes::campaign_access_code(campaign), &Empty {}).await
            {
                Ok(updated) => {
                    copy_state.set(CopyState::Idle);
                    code.set(updated.access_code.to_string());
                }
                Err(error) => {
                    auth.handle(&error);
                    failure.set(Some(error));
                }
            }
        });
    };

    view! {
        <div class="panel">
            <h2>"Inviter des joueurs"</h2>
            <p class="access-code">{move || code.get()}</p>
            <p class="muted">"Le code d'accès, à transmettre à vos joueurs, ou ce lien :"</p>
            <p class="invite-link">{link}</p>
            {move || {
                if !local_only {
                    return ().into_any();
                }
                if !shared() {
                    return view! {
                        <p class="field-hint">
                            "Ce lien ne fonctionne que sur cet ordinateur. Pour que vos joueurs "
                            "vous rejoignent depuis leurs appareils, ouvrez le partage sur le "
                            "réseau dans les "
                            <A href="/mj/reglages">"Réglages"</A>
                            "."
                        </p>
                    }
                    .into_any();
                }
                let all = origins();
                let first_label = all[0].1.clone();
                let others: Vec<_> = all.into_iter().skip(1).collect();
                view! {
                    <p class="field-hint">
                        {format!("Lien pour le réseau « {first_label} ».")}
                    </p>
                    {(!others.is_empty()).then(|| view! {
                        <p class="muted">"Pour les joueurs d'un autre réseau :"</p>
                        <ul class="invite-others">
                            {others
                                .into_iter()
                                .map(|(origin, label)| {
                                    let other = link_for(&origin);
                                    view! {
                                        <li>
                                            <span class="address-meta">{label}</span>
                                            <span class="invite-link">{other.clone()}</span>
                                            <button
                                                type="button"
                                                class="button button-small"
                                                on:click=move |_| copy(other.clone())
                                            >
                                                "Copier"
                                            </button>
                                        </li>
                                    }
                                })
                                .collect_view()}
                        </ul>
                    })}
                }
                .into_any()
            }}
            <div class="form-actions">
                <button type="button" class="button" on:click=move |_| copy(code.get_untracked())>
                    "Copier le code"
                </button>
                <button type="button" class="button" on:click=move |_| copy(link())>
                    "Copier le lien"
                </button>
            </div>
            <span class="save-state" role="status">
                {move || match copy_state.get() {
                    CopyState::Idle => "",
                    CopyState::Copied => "Copié",
                    CopyState::Refused => "Copie refusée par le navigateur : sélectionnez le texte à la main.",
                }}
            </span>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <Show
                when=move || confirming.get()
                fallback=move || view! {
                    <button type="button" class="button back-link" on:click=move |_| confirming.set(true)>
                        "Changer de code…"
                    </button>
                }
            >
                <p class="muted">
                    "L'ancien code et l'ancien lien cesseront de fonctionner. Les joueurs déjà "
                    "acceptés gardent leur place."
                </p>
                <div class="form-actions">
                    <button type="button" class="button button-danger" on:click=renew>
                        "Changer le code"
                    </button>
                    <button type="button" class="button" on:click=move |_| confirming.set(false)>
                        "Annuler"
                    </button>
                </div>
            </Show>
        </div>
    }
}

fn policy_hint(policy: JoinPolicy) -> &'static str {
    match policy {
        JoinPolicy::Approval => "Chaque joueur qui saisit le code attend votre accord.",
        JoinPolicy::Open => "Quiconque saisit le code entre aussitôt, sans attendre votre accord.",
        JoinPolicy::Closed => {
            "Personne ne peut plus entrer ; les joueurs déjà acceptés gardent leur place."
        }
    }
}

/// Règles d'accès des joueurs.
#[component]
pub fn AccessRulesPanel(campaign: CampaignId, initial: CampaignAccess) -> impl IntoView {
    let auth = use_auth();
    let saved = RwSignal::new(initial);
    let policy = RwSignal::new(initial.join_policy);
    let see_party = RwSignal::new(initial.players_see_party);
    let choose = RwSignal::new(initial.players_choose_characters);
    let edit = RwSignal::new(initial.players_edit_characters);
    let player_fields = RwSignal::new(initial.player_fields);
    let failure = RwSignal::new(None::<ClientError>);
    let state = RwSignal::new("");
    let current = move || CampaignAccess {
        join_policy: policy.get(),
        players_see_party: see_party.get(),
        players_choose_characters: choose.get(),
        players_edit_characters: edit.get(),
        player_fields: player_fields.get(),
    };
    let dirty = Memo::new(move |_| saved.get() != current());

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        failure.set(None);
        let access = untrack(current);
        state.set("Enregistrement…");
        spawn_local(async move {
            match api::put::<_, Campaign>(&routes::campaign_access(campaign), &access).await {
                Ok(updated) => {
                    saved.set(updated.access);
                    state.set("Enregistré");
                }
                Err(error) => {
                    state.set("");
                    auth.handle(&error);
                    failure.set(Some(error));
                }
            }
        });
    };

    view! {
        <form class="panel form" on:submit=submit novalidate>
            <h2>"Accès des joueurs"</h2>
            <fieldset class="choices">
                <legend>"Avec le code d'accès"</legend>
                {JoinPolicy::ALL
                    .into_iter()
                    .map(|choice| view! {
                        <label class="choice">
                            <input
                                type="radio"
                                name="join_policy"
                                value=choice.as_str()
                                prop:checked=move || policy.get() == choice
                                on:change=move |_| policy.set(choice)
                            />
                            <span class="choice-text">
                                <span>{choice.label()}</span>
                                <span class="choice-hint">{policy_hint(choice)}</span>
                            </span>
                        </label>
                    })
                    .collect_view()}
            </fieldset>
            <fieldset class="choices">
                <legend>"Permissions"</legend>
                <label class="choice">
                    <input
                        type="checkbox"
                        name="players_see_party"
                        prop:checked=move || see_party.get()
                        on:change=move |ev| see_party.set(event_target_checked(&ev))
                    />
                    <span class="choice-text">
                        <span>"Les joueurs voient le groupe"</span>
                        <span class="choice-hint">
                            "Les autres joueurs acceptés et leurs personnages (nom, concept, "
                            "portrait)."
                        </span>
                    </span>
                </label>
                <label class="choice">
                    <input
                        type="checkbox"
                        name="players_choose_characters"
                        prop:checked=move || choose.get()
                        on:change=move |ev| choose.set(event_target_checked(&ev))
                    />
                    <span class="choice-text">
                        <span>"Les joueurs choisissent leur personnage"</span>
                        <span class="choice-hint">
                            "Un joueur sans personnage en prend un parmi ceux que vous n'avez "
                            "confiés à personne."
                        </span>
                    </span>
                </label>
                <label class="choice">
                    <input
                        type="checkbox"
                        name="players_edit_characters"
                        prop:checked=move || edit.get()
                        on:change=move |ev| edit.set(event_target_checked(&ev))
                    />
                    <span class="choice-text">
                        <span>"Les joueurs modifient leur personnage"</span>
                        <span class="choice-hint">
                            "Seulement les champs cochés ci-dessous ; jamais vos notes ni les statistiques."
                        </span>
                    </span>
                </label>
                <Show when=move || edit.get()>
                    <PlayerFieldsPicker fields=player_fields />
                </Show>
            </fieldset>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary" disabled=move || !dirty.get()>
                    "Enregistrer"
                </button>
                <span class="save-state" role="status">
                    {move || if dirty.get() { "Modifications non enregistrées" } else { state.get() }}
                </span>
            </div>
        </form>
    }
}
