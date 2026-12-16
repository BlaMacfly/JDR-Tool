//! Fiche d'une campagne côté MJ, en onglets : informations, illustration et
//! export, joueurs et invitation, personnages, statistiques, compétences,
//! objets, lieux, journal, séances, dés, musique d'ambiance, historique.

use jdr_core::{
    Ambiance, AssetId, Campaign, CampaignId, CampaignStatus, CampaignUpdate, FieldError,
};
use jdr_shared::{Empty, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_params_map, use_query_map};

use crate::api::{self, ClientError, Load};
use crate::audio::{AmbianceNotice, use_audio};
use crate::auth::{RequireGm, use_auth};
use crate::components::{ErrorNotice, ImagePicker, Loading, StatusBadge, TextArea, TextField};
use crate::js;
use crate::pages::abilities::AbilitiesPanel;
use crate::pages::ambiance::AmbiancePanel;
use crate::pages::characters::CharactersPanel;
use crate::pages::dice::GmDiceTable;
use crate::pages::events::EventsPanel;
use crate::pages::factions::FactionsPanel;
use crate::pages::history::CampaignHistoryPanel;
use crate::pages::items::ItemsPanel;
use crate::pages::journal::{JournalPanel, JournalSide};
use crate::pages::library::ContentPacksPanel;
use crate::pages::magic::{MagicPanel, StatesPanel};
use crate::pages::maps::MapsPanel;
use crate::pages::market::MarketPanel;
use crate::pages::members::{AccessRulesPanel, InvitePanel, MembersFeed, PlayersPanel};
use crate::pages::notifications::{GmNotificationsPanel, LiveStatus};
use crate::pages::relations::RelationsPanel;
use crate::pages::remote::CampaignPacksPanel;
use crate::pages::sessions::SessionsPanel;
use crate::pages::stats::StatsPanel;
use crate::pages::world::LocationsPanel;

/// Onglets de la fiche, choisis par le paramètre `onglet` de l'adresse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Campaign,
    Players,
    Characters,
    Factions,
    Relations,
    Events,
    Stats,
    Abilities,
    Magic,
    States,
    Items,
    Market,
    Locations,
    Maps,
    Journal,
    Sessions,
    Dice,
    Ambiance,
    History,
}

impl Tab {
    const ALL: [Self; 19] = [
        Self::Campaign,
        Self::Players,
        Self::Characters,
        Self::Factions,
        Self::Relations,
        Self::Events,
        Self::Stats,
        Self::Abilities,
        Self::Magic,
        Self::States,
        Self::Items,
        Self::Market,
        Self::Locations,
        Self::Maps,
        Self::Journal,
        Self::Sessions,
        Self::Dice,
        Self::Ambiance,
        Self::History,
    ];

    const fn code(self) -> &'static str {
        match self {
            Self::Campaign => "campagne",
            Self::Players => "joueurs",
            Self::Characters => "personnages",
            Self::Factions => "factions",
            Self::Relations => "relations",
            Self::Events => "evenements",
            Self::Stats => "statistiques",
            Self::Abilities => "competences",
            Self::Magic => "magie",
            Self::States => "etats",
            Self::Items => "objets",
            Self::Market => "marchands",
            Self::Locations => "lieux",
            Self::Maps => "cartes",
            Self::Journal => "journal",
            Self::Sessions => "seances",
            Self::Dice => "des",
            Self::Ambiance => "ambiance",
            Self::History => "historique",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Campaign => "Campagne",
            Self::Players => "Joueurs",
            Self::Characters => "Personnages",
            Self::Factions => "Factions",
            Self::Relations => "Relations",
            Self::Events => "Événements",
            Self::Stats => "Statistiques",
            Self::Abilities => "Compétences",
            Self::Magic => "Magie",
            Self::States => "États",
            Self::Items => "Objets",
            Self::Market => "Marchands",
            Self::Locations => "Lieux",
            Self::Maps => "Cartes",
            Self::Journal => "Journal",
            Self::Sessions => "Séances",
            Self::Dice => "Dés",
            Self::Ambiance => "Ambiance",
            Self::History => "Historique",
        }
    }

    fn from_code(code: Option<&str>) -> Self {
        Self::ALL
            .into_iter()
            .find(|tab| Some(tab.code()) == code)
            .unwrap_or(Self::Campaign)
    }
}

#[component]
pub fn CampaignPage() -> impl IntoView {
    view! {
        <RequireGm>
            <CampaignLoader />
        </RequireGm>
    }
}

#[component]
fn CampaignLoader() -> impl IntoView {
    let auth = use_auth();
    let params = use_params_map();
    let campaign = RwSignal::new(Load::<Campaign>::Loading);

    // Recharge quand l'identifiant dans l'adresse change.
    Effect::new(move |_| {
        let id = params.read().get("id").unwrap_or_default();
        campaign.set(Load::Loading);
        spawn_local(async move {
            let result = api::get(&routes::campaign(&id)).await;
            if let Err(error) = &result {
                auth.handle(error);
            }
            campaign.set(result.into());
        });
    });

    view! {
        <section class="page">
            <A href="/mj" attr:class="back-link">"← Toutes les campagnes"</A>
            {move || match campaign.get() {
                Load::Loading => view! { <Loading /> }.into_any(),
                Load::Failed(error) => view! { <ErrorNotice error=error /> }.into_any(),
                Load::Ready(campaign) => view! { <CampaignEditor initial=campaign /> }.into_any(),
            }}
        </section>
    }
}

/// État du dernier enregistrement, affiché à côté du bouton.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SaveState {
    Idle,
    Saving,
    Saved,
}

#[component]
fn CampaignEditor(initial: Campaign) -> impl IntoView {
    // Dernière version enregistrée, telle que renvoyée par le serveur.
    let saved = RwSignal::new(initial.clone());

    let name = RwSignal::new(initial.name);
    let universe = RwSignal::new(initial.universe);
    let description = RwSignal::new(initial.description);
    let public_description = RwSignal::new(initial.public_description);
    let status = RwSignal::new(initial.status);

    let field_errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let save_state = RwSignal::new(SaveState::Idle);

    let query = use_query_map();
    let tab = Memo::new(move |_| Tab::from_code(query.read().get("onglet").as_deref()));
    // Le canal temps réel de la campagne, suivi par tous les onglets.
    let campaign_id = initial.id;
    crate::live::provide_live(Signal::derive(move || {
        Some(routes::campaign_live(campaign_id))
    }));
    let feed = MembersFeed::start(initial.id);
    let campaign_status = Signal::derive(move || saved.with(|c| c.status));

    // La musique d'ambiance joue sur tous les onglets, tant que la page est
    // affichée.
    let audio = use_audio();
    let ambiance = RwSignal::new(None::<Ambiance>);
    {
        let path = routes::campaign_ambiance(initial.id);
        spawn_local(async move {
            if let Ok(now) = api::get::<Option<Ambiance>>(&path).await {
                ambiance.try_set(now);
            }
        });
    }
    Effect::new(move |_| audio.follow(ambiance.get()));
    on_cleanup(move || audio.follow(None));

    // Vrai quand le formulaire diffère de ce qui est enregistré.
    let dirty = Memo::new(move |_| {
        saved.with(|saved| {
            name.get() != saved.name
                || universe.get() != saved.universe
                || description.get() != saved.description
                || public_description.get() != saved.public_description
                || status.get() != saved.status
        })
    });

    // Ouvre la campagne aux joueurs depuis l'onglet « Joueurs », sans passer
    // par le formulaire (dont les saisies en cours restent intactes).
    let open_failure = RwSignal::new(None::<ClientError>);
    let open_campaign = Callback::new(move |()| {
        let update = saved.with_untracked(|c| CampaignUpdate {
            name: c.name.clone(),
            universe: c.universe.clone(),
            description: c.description.clone(),
            public_description: c.public_description.clone(),
            status: CampaignStatus::Active,
        });
        let path = routes::campaign(saved.with_untracked(|c| c.id));
        open_failure.set(None);
        spawn_local(async move {
            match api::put::<_, Campaign>(&path, &update).await {
                Ok(campaign) => {
                    status.set(campaign.status);
                    saved.set(campaign);
                }
                Err(error) => open_failure.set(Some(error)),
            }
        });
    });

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if save_state.get_untracked() == SaveState::Saving {
            return;
        }
        failure.set(None);

        let update = CampaignUpdate {
            name: name.get_untracked(),
            universe: universe.get_untracked(),
            description: description.get_untracked(),
            public_description: public_description.get_untracked(),
            status: status.get_untracked(),
        };
        let update = match update.normalized() {
            Ok(update) => update,
            Err(errors) => {
                field_errors.set(errors.fields);
                return;
            }
        };
        field_errors.set(vec![]);

        save_state.set(SaveState::Saving);
        let path = routes::campaign(saved.with_untracked(|c| c.id));
        spawn_local(async move {
            match api::put::<_, Campaign>(&path, &update).await {
                Ok(campaign) => {
                    // Le formulaire reprend la version normalisée par le serveur.
                    name.set(campaign.name.clone());
                    universe.set(campaign.universe.clone());
                    description.set(campaign.description.clone());
                    public_description.set(campaign.public_description.clone());
                    status.set(campaign.status);
                    saved.set(campaign);
                    save_state.set(SaveState::Saved);
                }
                Err(error) => {
                    save_state.set(SaveState::Idle);
                    field_errors.set(error.fields.clone());
                    if error.fields.is_empty() {
                        failure.set(Some(error));
                    }
                }
            }
        });
    };

    view! {
        <header class="page-header">
            <div>
                <p class="kicker">"Campagne"</p>
                <h1>{move || saved.with(|c| c.name.clone())}</h1>
            </div>
            <div class="page-header-badges">
                <LiveStatus />
                <StatusBadge status=campaign_status />
            </div>
        </header>

        <nav class="tabs" aria-label="Sections de la campagne">
            {Tab::ALL
                .into_iter()
                .map(|choice| view! {
                    <a
                        class="tab"
                        href=format!("/mj/campagnes/{}?onglet={}", initial.id, choice.code())
                        aria-current=move || (tab.get() == choice).then_some("page")
                    >
                        {choice.label()}
                        {move || {
                            let waiting = if choice == Tab::Players { feed.pending() } else { 0 };
                            (waiting > 0).then(|| view! {
                                <span class="badge badge-alert" title="Demandes en attente">{waiting}</span>
                            })
                        }}
                    </a>
                })
                .collect_view()}
        </nav>
        <AmbianceNotice />

        // Tous les onglets restent montés : une saisie en cours survit au
        // passage d'un onglet à l'autre.
        <div class="campaign-layout" hidden=move || tab.get() != Tab::Campaign>
            <div class="campaign-main">
            <form class="panel form" on:submit=submit novalidate>
                <h2>"Informations"</h2>
                <TextField label="Nom de la campagne" name="name" value=name errors=field_errors />
                <TextField
                    label="Univers ou genre"
                    name="universe"
                    value=universe
                    errors=field_errors
                    placeholder="Médiéval fantastique, space opera, horreur…"
                />
                <label class="field">
                    <span class="field-label">"État"</span>
                    <select
                        class="input"
                        name="status"
                        on:change=move |ev| {
                            if let Some(choice) = CampaignStatus::from_code(&event_target_value(&ev)) {
                                status.set(choice);
                            }
                        }
                    >
                        {CampaignStatus::ALL
                            .into_iter()
                            .map(|choice| view! {
                                <option value=choice.as_str() selected=move || status.get() == choice>
                                    {choice.label()}
                                </option>
                            })
                            .collect_view()}
                    </select>
                    <span class="field-hint">
                        "Les joueurs ne pourront rejoindre qu'une campagne « En cours »."
                    </span>
                </label>
                <TextArea
                    label="Présentation pour les joueurs"
                    name="public_description"
                    value=public_description
                    errors=field_errors
                    rows=4
                    placeholder="L'accroche, l'ambiance, ce que vous attendez des joueurs…"
                    hint="Visible par quiconque a le code d'accès."
                />
                <TextArea
                    label="Description et notes du MJ"
                    name="description"
                    value=description
                    errors=field_errors
                    rows=8
                    placeholder="Le point de départ de l'aventure, vos notes de préparation…"
                    hint="Privée : jamais montrée aux joueurs."
                />
                {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
                <div class="form-actions">
                    <button
                        type="submit"
                        class="button button-primary"
                        disabled=move || !dirty.get() || save_state.get() == SaveState::Saving
                    >
                        {move || if save_state.get() == SaveState::Saving { "Enregistrement…" } else { "Enregistrer" }}
                    </button>
                    <span class="save-state" role="status">
                        {move || {
                            if dirty.get() {
                                "Modifications non enregistrées"
                            } else if save_state.get() == SaveState::Saved {
                                "Enregistré"
                            } else {
                                ""
                            }
                        }}
                    </span>
                </div>
            </form>
            <CampaignPacksPanel campaign=initial.id />
            <ContentPacksPanel campaign=initial.id />
            </div>

            <aside class="campaign-side">
                <IllustrationPanel campaign=initial.id initial=initial.illustration />
                <div class="panel">
                    <h2>"Repères"</h2>
                    <dl class="facts">
                        <dt>"Créée le"</dt>
                        <dd>{js::format_date(&initial.created_at.to_rfc3339())}</dd>
                        <dt>"Dernière modification"</dt>
                        <dd>{move || saved.with(|c| js::format_date(&c.updated_at.to_rfc3339()))}</dd>
                    </dl>
                </div>
                <ExportPanel campaign=initial.id />
                <DeletePanel id=initial.id.to_string() />
            </aside>
        </div>

        <div class="campaign-layout" hidden=move || tab.get() != Tab::Players>
            <div class="campaign-main">
                {move || open_failure.get().map(|error| view! { <ErrorNotice error=error /> })}
                <PlayersPanel
                    campaign=initial.id
                    status=campaign_status
                    feed=feed
                    on_open=open_campaign
                />
            </div>
            <aside class="campaign-side">
                <InvitePanel campaign=initial.id initial_code=initial.access_code.to_string() />
                <GmNotificationsPanel campaign=initial.id feed=feed />
                <AccessRulesPanel campaign=initial.id initial=initial.access />
            </aside>
        </div>

        <div hidden=move || tab.get() != Tab::Characters>
            <CharactersPanel campaign=initial.id feed=feed />
        </div>

        <div hidden=move || tab.get() != Tab::Factions>
            <FactionsPanel
                campaign=initial.id
                active=Signal::derive(move || tab.get() == Tab::Factions)
            />
        </div>

        <div hidden=move || tab.get() != Tab::Relations>
            <RelationsPanel
                campaign=initial.id
                active=Signal::derive(move || tab.get() == Tab::Relations)
            />
        </div>

        <div hidden=move || tab.get() != Tab::Events>
            <EventsPanel
                campaign=initial.id
                active=Signal::derive(move || tab.get() == Tab::Events)
            />
        </div>

        <div hidden=move || tab.get() != Tab::Stats>
            <StatsPanel
                campaign=initial.id
                active=Signal::derive(move || tab.get() == Tab::Stats)
            />
        </div>

        <div hidden=move || tab.get() != Tab::Abilities>
            <AbilitiesPanel
                campaign=initial.id
                active=Signal::derive(move || tab.get() == Tab::Abilities)
            />
        </div>

        <div hidden=move || tab.get() != Tab::Magic>
            <MagicPanel
                campaign=initial.id
                active=Signal::derive(move || tab.get() == Tab::Magic)
            />
        </div>

        <div hidden=move || tab.get() != Tab::States>
            <StatesPanel
                campaign=initial.id
                active=Signal::derive(move || tab.get() == Tab::States)
            />
        </div>

        <div hidden=move || tab.get() != Tab::Items>
            <ItemsPanel
                campaign=initial.id
                active=Signal::derive(move || tab.get() == Tab::Items)
            />
        </div>

        <div hidden=move || tab.get() != Tab::Market>
            <MarketPanel
                campaign=initial.id
                active=Signal::derive(move || tab.get() == Tab::Market)
            />
        </div>

        <div hidden=move || tab.get() != Tab::Locations>
            <LocationsPanel
                campaign=initial.id
                active=Signal::derive(move || tab.get() == Tab::Locations)
            />
        </div>

        <div hidden=move || tab.get() != Tab::Maps>
            <MapsPanel
                campaign=initial.id
                active=Signal::derive(move || tab.get() == Tab::Maps)
            />
        </div>

        <div hidden=move || tab.get() != Tab::Journal>
            <JournalPanel
                campaign=initial.id
                side=JournalSide::GameMaster
                active=Signal::derive(move || tab.get() == Tab::Journal)
            />
        </div>

        <div hidden=move || tab.get() != Tab::Sessions>
            <SessionsPanel campaign=initial.id status=campaign_status />
        </div>

        <div hidden=move || tab.get() != Tab::Dice>
            <GmDiceTable
                campaign=initial.id
                active=Signal::derive(move || tab.get() == Tab::Dice)
            />
        </div>

        <div hidden=move || tab.get() != Tab::Ambiance>
            <AmbiancePanel campaign=initial.id ambiance=ambiance />
        </div>

        <div hidden=move || tab.get() != Tab::History>
            <CampaignHistoryPanel
                campaign=initial.id
                active=Signal::derive(move || tab.get() == Tab::History)
            />
        </div>
    }
}

/// Image de la campagne, montrée aux joueurs en tête de sa page.
#[component]
fn IllustrationPanel(campaign: CampaignId, initial: Option<AssetId>) -> impl IntoView {
    let auth = use_auth();
    let illustration = RwSignal::new(initial);
    let busy = RwSignal::new(false);
    let failure = RwSignal::new(None::<ClientError>);

    let fail = move |error: ClientError| {
        auth.handle(&error);
        failure.set(Some(error));
    };
    let upload = move |file: web_sys::File| {
        failure.set(None);
        busy.set(true);
        spawn_local(async move {
            match api::upload_image::<Campaign>(&routes::campaign_illustration(campaign), &file)
                .await
            {
                Ok(updated) => illustration.set(updated.illustration),
                Err(error) => fail(error),
            }
            busy.set(false);
        });
    };
    let remove = move |_| {
        failure.set(None);
        busy.set(true);
        spawn_local(async move {
            match api::delete_with(&routes::campaign_illustration(campaign), &Empty {}).await {
                Ok(()) => illustration.set(None),
                Err(error) => fail(error),
            }
            busy.set(false);
        });
    };

    view! {
        <div class="panel">
            <h2>"Illustration"</h2>
            {move || match illustration.get() {
                Some(id) => view! {
                    <img class="illustration" src=routes::asset(id) alt="Illustration de la campagne" />
                }
                .into_any(),
                None => view! {
                    <p class="muted">
                        "Une image pour donner le ton : vos joueurs la verront en tête de la "
                        "campagne."
                    </p>
                }
                .into_any(),
            }}
            <div class="form-actions">
                <ImagePicker
                    label=Signal::derive(move || {
                        if illustration.get().is_some() { "Changer d'image" } else { "Choisir une image" }
                    })
                    on_pick=upload
                    busy=busy
                />
                <Show when=move || illustration.get().is_some()>
                    <button type="button" class="button button-small" disabled=move || busy.get() on:click=remove>
                        "Retirer"
                    </button>
                </Show>
            </div>
            <span class="field-hint">"PNG, JPEG, WebP ou GIF, 10 Mo au plus."</span>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
        </div>
    }
}

/// Export de la campagne dans un fichier, à importer ailleurs.
#[component]
fn ExportPanel(campaign: CampaignId) -> impl IntoView {
    view! {
        <div class="panel">
            <h2>"Exporter"</h2>
            <p class="muted">
                "Un fichier avec toute la campagne : informations, règles (statistiques, "
                "compétences, objets, dés), personnages avec leur fiche et leur inventaire "
                "(vos notes comprises), journal, séances, historique et images. Il "
                "s'importe sur n'importe quel serveur JDR Tool. Les joueurs n'y figurent "
                "pas : ils rejoindront la copie avec son nouveau code. Leurs notes privées "
                "du journal restent ici."
            </p>
            <div class="form-actions">
                <a class="button button-small" href=routes::campaign_export(campaign) download="">
                    "Exporter la campagne"
                </a>
            </div>
        </div>
    }
}

#[component]
fn DeletePanel(id: String) -> impl IntoView {
    let confirming = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let failure = RwSignal::new(None::<ClientError>);
    let navigate = use_navigate();
    let path = routes::campaign(&id);

    let delete = move |_| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        failure.set(None);
        let path = path.clone();
        let navigate = navigate.clone();
        spawn_local(async move {
            match api::delete(&path).await {
                Ok(()) => navigate("/mj", Default::default()),
                Err(error) => {
                    busy.set(false);
                    failure.set(Some(error));
                }
            }
        });
    };

    view! {
        <div class="panel panel-danger">
            <h2>"Supprimer la campagne"</h2>
            <p class="muted">
                "La suppression est définitive : seule la restauration d'une sauvegarde "
                "antérieure peut la rattraper. Exportez la campagne avant si vous voulez en "
                "garder une copie."
            </p>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <Show
                when=move || confirming.get()
                fallback=move || view! {
                    <button type="button" class="button button-danger" on:click=move |_| confirming.set(true)>
                        "Supprimer…"
                    </button>
                }
            >
                <div class="form-actions">
                    <button
                        type="button"
                        class="button button-danger"
                        on:click=delete.clone()
                        disabled=move || busy.get()
                    >
                        {move || if busy.get() { "Suppression…" } else { "Supprimer définitivement" }}
                    </button>
                    <button
                        type="button"
                        class="button"
                        on:click=move |_| confirming.set(false)
                        disabled=move || busy.get()
                    >
                        "Annuler"
                    </button>
                </div>
            </Show>
        </div>
    }
}
