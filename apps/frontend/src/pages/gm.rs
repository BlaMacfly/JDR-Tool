//! Espace du maître du jeu : liste et création des campagnes.

use jdr_core::{Campaign, CampaignDraft, FieldError};
use jdr_shared::{GmCampaignSummary, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::use_navigate;

use crate::api::{self, ClientError, Load};
use crate::auth::{RequireGm, use_auth};
use crate::components::{ErrorNotice, FilePicker, Loading, StatusBadge, TextArea, TextField};
use crate::js;
use crate::pages::remote::JoinRemotePanel;

#[component]
pub fn GmSpace() -> impl IntoView {
    view! {
        <RequireGm>
            <CampaignList />
        </RequireGm>
    }
}

#[component]
fn CampaignList() -> impl IntoView {
    let auth = use_auth();
    let campaigns = RwSignal::new(Load::<Vec<GmCampaignSummary>>::Loading);
    spawn_local(async move {
        let result = api::get(routes::CAMPAIGNS).await;
        if let Err(error) = &result {
            auth.handle(error);
        }
        campaigns.set(result.into());
    });

    let creating = RwSignal::new(false);
    let importing = RwSignal::new(false);
    let import_failure = RwSignal::new(None::<ClientError>);
    let navigate = use_navigate();
    let import = move |file: web_sys::File| {
        import_failure.set(None);
        importing.set(true);
        let navigate = navigate.clone();
        spawn_local(async move {
            match api::upload_json_file::<Campaign>(routes::CAMPAIGN_IMPORT, &file).await {
                Ok(campaign) => {
                    navigate(
                        &format!("/mj/campagnes/{}", campaign.id),
                        Default::default(),
                    );
                }
                Err(error) => {
                    auth.handle(&error);
                    import_failure.set(Some(error));
                    importing.set(false);
                }
            }
        });
    };

    view! {
        <section class="page">
            <header class="page-header">
                <div>
                    <p class="kicker">"Espace maître du jeu"</p>
                    <h1>"Vos campagnes"</h1>
                </div>
                <div class="form-actions">
                    <A href="/mj/reglages" attr:class="button">"Réglages"</A>
                    <A href="/mj/sauvegardes" attr:class="button">"Sauvegardes"</A>
                    <A href="/mj/packs" attr:class="button">"Packs de contenu"</A>
                    <FilePicker
                        label="Importer"
                        accept=".json,application/json"
                        on_pick=import
                        busy=importing
                        class="button file-button"
                    />
                    <Show when=move || !creating.get()>
                        <button class="button button-primary" on:click=move |_| creating.set(true)>
                            "Nouvelle campagne"
                        </button>
                    </Show>
                </div>
            </header>

            {move || import_failure.get().map(|error| view! {
                <div class="notice notice-error" role="alert">
                    <p><strong>"Import impossible."</strong>" "{error.message}</p>
                    <p class="muted">
                        "Un fichier d'export s'obtient depuis la fiche d'une campagne, onglet "
                        "« Campagne », panneau « Exporter »."
                    </p>
                </div>
            })}

            <Show when=move || creating.get()>
                <NewCampaignForm on_cancel=move || creating.set(false) />
            </Show>

            {move || match campaigns.get() {
                Load::Loading => view! { <Loading /> }.into_any(),
                Load::Failed(error) => view! { <ErrorNotice error=error /> }.into_any(),
                Load::Ready(list) if list.is_empty() => view! {
                    <div class="empty">
                        <h2>"Aucune campagne pour l'instant"</h2>
                        <p>
                            "Une campagne réunit un univers, ses règles, ses personnages et ses "
                            "joueurs. Créez la première pour commencer."
                        </p>
                    </div>
                }
                .into_any(),
                Load::Ready(list) => view! {
                    <ul class="campaign-grid">
                        {list.into_iter().map(|summary| view! { <CampaignCard summary=summary /> }).collect_view()}
                    </ul>
                }
                .into_any(),
            }}

            // Dans l'application, sur ce poste : rejoindre la partie d'un autre MJ.
            <Show when=move || auth.me.with(|me| matches!(me, Load::Ready(me) if me.local_gm_login))>
                <JoinRemotePanel />
            </Show>
        </section>
    }
}

/// « 1 joueur », « 3 joueurs ».
fn count(n: u32, singular: &str, plural: &str) -> String {
    format!("{n} {}", if n > 1 { plural } else { singular })
}

#[component]
fn CampaignCard(summary: GmCampaignSummary) -> impl IntoView {
    let GmCampaignSummary { campaign, players } = summary;
    let href = format!("/mj/campagnes/{}", campaign.id);
    let updated = js::format_date(&campaign.updated_at.to_rfc3339());
    let status = campaign.status;
    let meta = if players.approved > 0 {
        format!(
            "{} · modifiée le {updated}",
            count(players.approved, "joueur", "joueurs")
        )
    } else {
        format!("Modifiée le {updated}")
    };

    view! {
        <li>
            <A href=href attr:class="campaign-card">
                {campaign.illustration.map(|id| view! {
                    <img class="campaign-card-cover" src=routes::asset(id) alt="" loading="lazy" />
                })}
                <div class="campaign-card-top">
                    <StatusBadge status=status />
                    {(players.pending > 0).then(|| view! {
                        <span class="badge badge-alert">
                            {count(players.pending, "demande", "demandes")}
                        </span>
                    })}
                    {(!campaign.universe.is_empty())
                        .then(|| view! { <span class="campaign-universe">{campaign.universe.clone()}</span> })}
                </div>
                <h2 class="campaign-name">{campaign.name}</h2>
                {if campaign.description.is_empty() {
                    view! { <p class="campaign-description muted">"Pas encore de description."</p> }.into_any()
                } else {
                    view! { <p class="campaign-description">{campaign.description}</p> }.into_any()
                }}
                <p class="campaign-meta">{meta}</p>
            </A>
        </li>
    }
}

#[component]
fn NewCampaignForm(on_cancel: impl Fn() + Copy + Send + Sync + 'static) -> impl IntoView {
    let name = RwSignal::new(String::new());
    let universe = RwSignal::new(String::new());
    let description = RwSignal::new(String::new());
    let field_errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    let navigate = use_navigate();

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        failure.set(None);

        // Mêmes règles que le serveur, appliquées tout de suite ; le serveur
        // revalide de toute façon.
        let draft = CampaignDraft {
            name: name.get_untracked(),
            universe: universe.get_untracked(),
            description: description.get_untracked(),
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
        let navigate = navigate.clone();
        spawn_local(async move {
            match api::post::<_, Campaign>(routes::CAMPAIGNS, &draft).await {
                Ok(campaign) => {
                    navigate(
                        &format!("/mj/campagnes/{}", campaign.id),
                        Default::default(),
                    );
                }
                Err(error) => {
                    busy.set(false);
                    field_errors.set(error.fields.clone());
                    if error.fields.is_empty() {
                        failure.set(Some(error));
                    }
                }
            }
        });
    };

    view! {
        <form class="panel form" on:submit=submit novalidate>
            <h2>"Nouvelle campagne"</h2>
            <TextField
                label="Nom de la campagne"
                name="name"
                value=name
                errors=field_errors
                placeholder="Les Terres d'Émeraude"
            />
            <TextField
                label="Univers ou genre"
                name="universe"
                value=universe
                errors=field_errors
                placeholder="Médiéval fantastique, space opera, horreur…"
                hint="Texte libre : aucun système de jeu n'est imposé."
            />
            <TextArea
                label="Description"
                name="description"
                value=description
                errors=field_errors
                placeholder="Le point de départ de l'aventure, le ton, vos notes de préparation…"
            />
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary" disabled=move || busy.get()>
                    {move || if busy.get() { "Création…" } else { "Créer la campagne" }}
                </button>
                <button type="button" class="button" on:click=move |_| on_cancel() disabled=move || busy.get()>
                    "Annuler"
                </button>
            </div>
        </form>
    }
}
