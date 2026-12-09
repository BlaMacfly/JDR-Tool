//! Une campagne vue par un joueur : l'état de sa demande, la présentation
//! écrite par le MJ, le groupe.

use jdr_core::{CampaignId, MembershipStatus};
use jdr_shared::{Empty, ErrorCode, PlayerCampaignView, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_params_map};

use crate::api::{self, ClientError, Load, REFRESH_EVERY};
use crate::auth::use_auth;
use crate::components::{ErrorNotice, Loading, MembershipBadge, StatusBadge};

#[component]
pub fn PlayerCampaignPage() -> impl IntoView {
    let auth = use_auth();
    let state = Memo::new(move |_| {
        auth.me.with(|me| match me {
            Load::Loading => None,
            Load::Ready(me) => Some(me.player.is_some()),
            Load::Failed(_) => Some(false),
        })
    });

    view! {
        <section class="page page-narrow">
            <A href="/joueur" attr:class="back-link">"← Espace joueur"</A>
            {move || match state.get() {
                None => view! { <Loading /> }.into_any(),
                Some(false) => view! {
                    <div class="panel">
                        <h2>"Aucune identité de joueur sur cet appareil"</h2>
                        <p class="muted">
                            "Rejoignez la campagne avec le code de votre MJ, ou retrouvez votre "
                            "identité avec un code de reconnexion, depuis l'espace joueur."
                        </p>
                        <A href="/joueur" attr:class="button button-primary">"Espace joueur"</A>
                    </div>
                }
                .into_any(),
                Some(true) => view! { <PlayerCampaign /> }.into_any(),
            }}
        </section>
    }
}

#[component]
fn PlayerCampaign() -> impl IntoView {
    let params = use_params_map();
    let data = RwSignal::new(None::<PlayerCampaignView>);
    let failure = RwSignal::new(None::<ClientError>);
    let loaded = RwSignal::new(false);

    // `quiet` : rafraîchissement de fond, qui n'efface pas la page pour une
    // simple coupure passagère du réseau.
    let load = move |quiet: bool| {
        let id = params.with_untracked(|p| p.get("id")).unwrap_or_default();
        spawn_local(async move {
            match api::get::<PlayerCampaignView>(&routes::player_campaign(&id)).await {
                Ok(view) => {
                    failure.set(None);
                    if data.with_untracked(|current| current.as_ref() != Some(&view)) {
                        data.set(Some(view));
                    }
                }
                Err(error) => {
                    let definitive = matches!(
                        error.code,
                        Some(ErrorCode::NotFound | ErrorCode::Forbidden | ErrorCode::Unauthorized)
                    );
                    if !quiet || definitive {
                        data.set(None);
                        failure.set(Some(error));
                    }
                }
            }
            loaded.set(true);
        });
    };

    Effect::new(move |_| {
        params.track();
        load(false);
    });
    if let Ok(handle) = set_interval_with_handle(move || load(true), REFRESH_EVERY) {
        on_cleanup(move || handle.clear());
    }

    let membership = Memo::new(move |_| data.with(|d| d.as_ref().map(|d| d.membership)));
    let party = Memo::new(move |_| data.with(|d| d.as_ref().and_then(|d| d.party.clone())));
    let text = move |pick: fn(&PlayerCampaignView) -> String| {
        move || data.with(|d| d.as_ref().map(pick).unwrap_or_default())
    };
    let id = Memo::new(move |_| data.with(|d| d.as_ref().map(|d| d.id)));

    view! {
        {move || failure.get().map(|error| {
            // Retrait ou exclusion par le MJ : un état de la campagne, pas une panne.
            let decided = matches!(error.code, Some(ErrorCode::NotFound | ErrorCode::Forbidden));
            if decided {
                view! {
                    <div class="panel">
                        <p>{error.message}</p>
                        <A href="/joueur" attr:class="button">"Espace joueur"</A>
                    </div>
                }
                .into_any()
            } else {
                view! { <ErrorNotice error=error /> }.into_any()
            }
        })}
        <Show when=move || !loaded.get()>
            <Loading />
        </Show>
        <Show when=move || data.with(Option::is_some)>
            <header class="page-header">
                <div>
                    <p class="kicker">"Campagne"</p>
                    <h1>{text(|d| d.name.clone())}</h1>
                </div>
                {move || data.with(|d| d.as_ref().map(|d| d.status)).map(|status| view! {
                    <StatusBadge status=status />
                })}
            </header>
            <div class="panel">
                <div class="found-meta">
                    {move || membership.get().map(|status| view! { <MembershipBadge status=status /> })}
                    <span class="campaign-universe">{text(|d| d.universe.clone())}</span>
                </div>
                <p class="muted">"Maître du jeu : " {text(|d| d.gm_name.clone())}</p>
                {move || membership.get().map(|status| match status {
                    MembershipStatus::Pending => view! {
                        <p class="notice notice-info" role="status">
                            "Votre demande attend l'accord du maître du jeu. Cette page se met "
                            "à jour d'elle-même."
                        </p>
                    }
                    .into_any(),
                    MembershipStatus::Approved => view! {
                        <p class="notice notice-info">
                            "Vous faites partie de la campagne. Votre personnage, la carte et "
                            "les dés partagés apparaîtront ici au fil des prochaines étapes du "
                            "développement de JDR Tool."
                        </p>
                    }
                    .into_any(),
                    MembershipStatus::Refused => view! {
                        <div class="notice notice-info">
                            <p>"Le maître du jeu a refusé votre demande."</p>
                            <p>
                                "Pour la renouveler, saisissez à nouveau son code d'accès dans "
                                <A href="/joueur">"l'espace joueur"</A> "."
                            </p>
                        </div>
                    }
                    .into_any(),
                    MembershipStatus::Banned => ().into_any(),
                })}
            </div>
            {move || {
                let description = data.with(|d| {
                    d.as_ref().map(|d| d.public_description.clone()).unwrap_or_default()
                });
                (!description.is_empty()).then(|| view! {
                    <div class="panel">
                        <h2>"Présentation"</h2>
                        <p class="prose">{description}</p>
                    </div>
                })
            }}
            {move || party.get().map(|names| view! {
                <div class="panel">
                    <h2>"Le groupe"</h2>
                    <ul class="party">
                        {names.into_iter().map(|name| view! { <li>{name}</li> }).collect_view()}
                    </ul>
                </div>
            })}
            {move || id.get().map(|id| view! { <LeavePanel id=id membership=membership /> })}
        </Show>
    }
}

/// Quitter la campagne, ou retirer sa demande.
#[component]
fn LeavePanel(id: CampaignId, membership: Memo<Option<MembershipStatus>>) -> impl IntoView {
    let confirming = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let failure = RwSignal::new(None::<ClientError>);
    let navigate = use_navigate();
    let pending = move || membership.get() == Some(MembershipStatus::Pending);

    let leave = move |_| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        failure.set(None);
        let navigate = navigate.clone();
        spawn_local(async move {
            match api::post_unit(&routes::player_campaign_leave(id), &Empty {}).await {
                Ok(()) => navigate("/joueur", Default::default()),
                Err(error) => {
                    busy.set(false);
                    failure.set(Some(error));
                }
            }
        });
    };

    view! {
        <div class="panel">
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <Show
                when=move || confirming.get()
                fallback=move || view! {
                    <button type="button" class="button" on:click=move |_| confirming.set(true)>
                        {move || match membership.get() {
                            Some(MembershipStatus::Pending) => "Retirer ma demande",
                            Some(MembershipStatus::Refused) => "Retirer de mes campagnes",
                            _ => "Quitter la campagne",
                        }}
                    </button>
                }
            >
                <p class="muted">
                    "Pour revenir ensuite, il faudra de nouveau le code d'accès"
                    {move || (!pending()).then_some(" et, selon les règles du MJ, son accord")}
                    "."
                </p>
                <div class="form-actions">
                    <button
                        type="button"
                        class="button button-danger"
                        on:click=leave.clone()
                        disabled=move || busy.get()
                    >
                        "Confirmer"
                    </button>
                    <button type="button" class="button" on:click=move |_| confirming.set(false)>
                        "Annuler"
                    </button>
                </div>
            </Show>
        </div>
    }
}
