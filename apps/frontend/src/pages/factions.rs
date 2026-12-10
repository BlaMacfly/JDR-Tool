//! Factions d'une campagne, côté MJ : fiche, dirigeant, membres, territoire,
//! puissance, stabilité, emblème. Les données des habitants du monde sont
//! partagées avec l'onglet des relations et celui des événements.

use std::collections::HashSet;

use jdr_core::society::{power_label, stability_label};
use jdr_core::{
    CampaignId, CharacterId, Faction, FactionDetails, FactionDraft, FactionId, FactionKind,
    FactionMember, FieldError, LocationId,
};
use jdr_shared::{Empty, SocietyView, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::{self, ClientError};
use crate::auth::use_auth;
use crate::components::{ErrorNotice, ImagePicker, Loading, Portrait, TextArea, TextField};
use crate::pages::npcs::{PlaceOption, place_options};

/// Les habitants du monde et les lieux, chargés pour un onglet.
#[derive(Clone, Copy)]
pub(crate) struct SocietyData {
    pub view: RwSignal<Option<SocietyView>>,
    pub places: RwSignal<Vec<PlaceOption>>,
    pub failure: RwSignal<Option<ClientError>>,
}

impl SocietyData {
    pub fn new() -> Self {
        Self {
            view: RwSignal::new(None),
            places: RwSignal::new(Vec::new()),
            failure: RwSignal::new(None),
        }
    }

    /// Recharge tout depuis le serveur.
    pub fn load(self, campaign: CampaignId) {
        let auth = use_auth();
        spawn_local(async move {
            match api::get::<SocietyView>(&routes::campaign_society(campaign)).await {
                Ok(view) => {
                    self.failure.set(None);
                    self.view.set(Some(view));
                }
                Err(error) => {
                    auth.handle(&error);
                    self.failure.set(Some(error));
                }
            }
            if let Ok(world) =
                api::get::<jdr_shared::WorldView>(&routes::campaign_world(campaign)).await
            {
                self.places.set(place_options(&world));
            }
        });
    }

    /// Nom d'un personnage.
    pub fn character_name(self, id: CharacterId) -> String {
        self.view.with(|v| {
            v.as_ref()
                .and_then(|v| v.characters.iter().find(|c| c.id == id))
                .map_or_else(|| "?".to_owned(), |c| c.name.clone())
        })
    }

    /// Nom d'une faction.
    pub fn faction_name(self, id: FactionId) -> String {
        self.view.with(|v| {
            v.as_ref()
                .and_then(|v| v.factions.iter().find(|f| f.id == id))
                .map_or_else(|| "?".to_owned(), |f| f.name.clone())
        })
    }

    /// Nom d'un lieu.
    pub fn place_name(self, id: LocationId) -> String {
        self.view.with(|v| {
            v.as_ref()
                .and_then(|v| v.places.iter().find(|p| p.id == id))
                .map_or_else(|| "?".to_owned(), |p| p.name.clone())
        })
    }

    /// Personnages qui peuvent appartenir à une faction ou avoir des liens
    /// (pas les modèles), par nom, avec leur genre.
    pub fn living_characters(self) -> Vec<(CharacterId, String)> {
        self.view.with(|v| {
            v.as_ref()
                .map(|v| {
                    v.characters
                        .iter()
                        .filter(|c| !c.template)
                        .map(|c| (c.id, format!("{} ({})", c.name, c.kind.label())))
                        .collect()
                })
                .unwrap_or_default()
        })
    }
}

/// Jauge de 0 à 100 et son libellé.
#[component]
fn GaugeField(
    label: &'static str,
    name: &'static str,
    value: RwSignal<u8>,
    words: fn(u8) -> &'static str,
    hint: &'static str,
) -> impl IntoView {
    view! {
        <label class="field">
            <span class="field-label">
                {label} " : " <strong>{move || value.get()}</strong> " — " {move || words(value.get())}
            </span>
            <input
                type="range"
                class="gauge-input"
                name=name
                min="0"
                max="100"
                step="5"
                prop:value=move || value.get().to_string()
                on:input=move |ev| {
                    if let Ok(v) = event_target_value(&ev).parse::<u8>() {
                        value.set(v.min(100));
                    }
                }
            />
            <span class="field-hint">{hint}</span>
        </label>
    }
}

/// Barre de jauge en lecture seule.
#[component]
pub(crate) fn GaugeBar(value: u8, kind: &'static str) -> impl IntoView {
    view! {
        <span class=format!("gauge gauge-{kind}") title=format!("{value} / 100")>
            <span class="gauge-fill" style=format!("width: {value}%")></span>
        </span>
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Detail {
    Nothing,
    Creating,
    Editing(FactionId),
}

/// Onglet « Factions » de la campagne, côté MJ.
#[component]
pub fn FactionsPanel(campaign: CampaignId, #[prop(into)] active: Signal<bool>) -> impl IntoView {
    let data = SocietyData::new();
    let detail = RwSignal::new(Detail::Nothing);
    let notice = RwSignal::new(None::<String>);
    // Change à chaque enregistrement : la fiche ouverte se recharge.
    let revision = RwSignal::new(0u32);
    Effect::new(move |_| {
        if active.get() {
            data.load(campaign);
        }
    });

    let saved = move |view: SocietyView, chosen: Option<FactionId>| {
        data.view.set(Some(view));
        detail.set(chosen.map_or(Detail::Nothing, Detail::Editing));
        revision.update(|r| *r += 1);
    };

    view! {
        <div class="characters-layout">
            <div class="panel roster">
                <div class="panel-title">
                    <h2>"Factions"</h2>
                    <button
                        type="button"
                        class="button button-small button-primary"
                        on:click=move |_| {
                            notice.set(None);
                            detail.set(Detail::Creating);
                        }
                    >
                        "Nouvelle faction"
                    </button>
                </div>
                {move || notice.get().map(|message| view! {
                    <p class="notice notice-info" role="status">{message}</p>
                })}
                {move || data.failure.get().map(|error| view! { <ErrorNotice error=error /> })}
                {move || data.view.with(|view| match view {
                    None => view! { <Loading /> }.into_any(),
                    Some(view) if view.factions.is_empty() => view! {
                        <p class="muted">
                            "Aucune faction pour l'instant : royaumes, guildes, religions, "
                            "familles nobles, organisations criminelles…"
                        </p>
                    }
                    .into_any(),
                    Some(view) => view! {
                        <ul class="roster-list">
                            {view
                                .factions
                                .iter()
                                .map(|faction| {
                                    let id = faction.id;
                                    let name = faction.name.clone();
                                    let meta = format!(
                                        "{} · {}{}",
                                        faction.kind.label(),
                                        power_label(faction.power).to_lowercase(),
                                        if faction.revealed { " · connue des joueurs" } else { "" }
                                    );
                                    view! {
                                        <li>
                                            <button
                                                type="button"
                                                class="roster-item"
                                                class:selected=move || detail.get() == Detail::Editing(id)
                                                on:click=move |_| {
                                                    notice.set(None);
                                                    detail.set(Detail::Editing(id));
                                                }
                                            >
                                                <Portrait image=faction.emblem name=name.clone() size="portrait-small" />
                                                <span class="roster-text">
                                                    <span class="roster-name">{name}</span>
                                                    <span class="roster-meta">{meta}</span>
                                                    <span class="gauges">
                                                        <GaugeBar value=faction.power kind="power" />
                                                        <GaugeBar value=faction.stability kind="stability" />
                                                    </span>
                                                </span>
                                            </button>
                                        </li>
                                    }
                                })
                                .collect_view()}
                        </ul>
                    }
                    .into_any(),
                })}
            </div>

            <div class="character-detail">
                {move || {
                    revision.track();
                    match detail.get() {
                        Detail::Nothing => view! {
                            <div class="panel">
                                <p class="muted">
                                    "Choisissez une faction pour voir et modifier sa fiche, ou "
                                    "créez-en une."
                                </p>
                            </div>
                        }
                        .into_any(),
                        Detail::Creating => view! {
                            <FactionEditor
                                campaign=campaign
                                data=data
                                faction=None
                                on_saved=saved
                                on_deleted=move |_| {}
                                on_cancel=move || detail.set(Detail::Nothing)
                            />
                        }
                        .into_any(),
                        Detail::Editing(id) => {
                            let faction = data.view.with_untracked(|v| {
                                v.as_ref().and_then(|v| v.factions.iter().find(|f| f.id == id).cloned())
                            });
                            match faction {
                                Some(faction) => view! {
                                    <FactionEditor
                                        campaign=campaign
                                        data=data
                                        faction=Some(faction)
                                        on_saved=saved
                                        on_deleted=move |message: String| {
                                            notice.set(Some(message));
                                            detail.set(Detail::Nothing);
                                        }
                                        on_cancel=move || detail.set(Detail::Nothing)
                                    />
                                }
                                .into_any(),
                                None => view! { <Loading /> }.into_any(),
                            }
                        }
                    }
                }}
            </div>
        </div>
    }
}

#[component]
fn FactionEditor(
    campaign: CampaignId,
    data: SocietyData,
    /// `None` : nouvelle faction.
    faction: Option<Faction>,
    on_saved: impl Fn(SocietyView, Option<FactionId>) + Copy + Send + Sync + 'static,
    on_deleted: impl Fn(String) + Copy + Send + Sync + 'static,
    on_cancel: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let id = faction.as_ref().map(|f| f.id);
    let initial = faction.as_ref().map_or_else(
        || FactionDraft {
            name: String::new(),
            kind: FactionKind::Kingdom,
            details: FactionDetails::default(),
            leader: None,
            power: 50,
            stability: 50,
            revealed: false,
            members: Vec::new(),
            territory: Vec::new(),
        },
        Faction::draft,
    );
    let saved = RwSignal::new(initial.clone());
    let name = RwSignal::new(initial.name.clone());
    let kind = RwSignal::new(initial.kind);
    let revealed = RwSignal::new(initial.revealed);
    let power = RwSignal::new(initial.power);
    let stability = RwSignal::new(initial.stability);
    let leader = RwSignal::new(initial.leader);
    let members = RwSignal::new(initial.members.clone());
    let territory = RwSignal::new(initial.territory.clone());
    let description = RwSignal::new(initial.details.description.clone());
    let history = RwSignal::new(initial.details.history.clone());
    let resources = RwSignal::new(initial.details.resources.clone());
    let objectives = RwSignal::new(initial.details.objectives.clone());
    let gm_notes = RwSignal::new(initial.details.gm_notes.clone());
    let emblem = RwSignal::new(faction.as_ref().and_then(|f| f.emblem));

    let field_errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    let uploading = RwSignal::new(false);
    let confirm_delete = RwSignal::new(false);

    let current = move || FactionDraft {
        name: name.get(),
        kind: kind.get(),
        details: FactionDetails {
            description: description.get(),
            history: history.get(),
            resources: resources.get(),
            objectives: objectives.get(),
            gm_notes: gm_notes.get(),
        },
        leader: leader.get(),
        power: power.get(),
        stability: stability.get(),
        revealed: revealed.get(),
        members: members.get(),
        territory: territory.get(),
    };
    let dirty = Memo::new(move |_| id.is_none() || saved.with(|s| *s != current()));

    let fail = move |error: ClientError| {
        auth.handle(&error);
        failure.set(Some(error));
    };

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        let draft = match current().normalized() {
            Ok(draft) => draft,
            Err(errors) => {
                field_errors.set(errors.fields);
                return;
            }
        };
        field_errors.set(vec![]);
        busy.set(true);
        let before: HashSet<FactionId> = data.view.with_untracked(|v| {
            v.as_ref()
                .map(|v| v.factions.iter().map(|f| f.id).collect())
                .unwrap_or_default()
        });
        spawn_local(async move {
            let result = match id {
                Some(id) => {
                    api::put::<_, SocietyView>(&routes::campaign_faction(campaign, id), &draft)
                        .await
                }
                None => {
                    api::post::<_, SocietyView>(&routes::campaign_factions(campaign), &draft).await
                }
            };
            busy.set(false);
            match result {
                Ok(view) => {
                    let chosen = id.or_else(|| {
                        view.factions
                            .iter()
                            .find(|f| !before.contains(&f.id))
                            .map(|f| f.id)
                    });
                    on_saved(view, chosen);
                }
                Err(error) => {
                    field_errors.set(error.fields.clone());
                    if error.fields.is_empty() {
                        fail(error);
                    }
                }
            }
        });
    };

    let upload = move |file: web_sys::File| {
        let Some(id) = id else { return };
        failure.set(None);
        uploading.set(true);
        spawn_local(async move {
            match api::upload_image::<SocietyView>(
                &routes::campaign_faction_emblem(campaign, id),
                &file,
            )
            .await
            {
                Ok(view) => {
                    emblem.set(
                        view.factions
                            .iter()
                            .find(|f| f.id == id)
                            .and_then(|f| f.emblem),
                    );
                    data.view.set(Some(view));
                }
                Err(error) => fail(error),
            }
            uploading.set(false);
        });
    };
    let remove_emblem = move |_| {
        let Some(id) = id else { return };
        failure.set(None);
        uploading.set(true);
        spawn_local(async move {
            match api::delete_returning::<_, SocietyView>(
                &routes::campaign_faction_emblem(campaign, id),
                &Empty {},
            )
            .await
            {
                Ok(view) => {
                    emblem.set(None);
                    data.view.set(Some(view));
                }
                Err(error) => fail(error),
            }
            uploading.set(false);
        });
    };
    let delete = move |_| {
        let Some(id) = id else { return };
        failure.set(None);
        busy.set(true);
        let label = saved.with_untracked(|s| s.name.clone());
        spawn_local(async move {
            match api::delete_returning::<_, SocietyView>(
                &routes::campaign_faction(campaign, id),
                &Empty {},
            )
            .await
            {
                Ok(view) => {
                    data.view.set(Some(view));
                    on_deleted(format!("La faction « {label} » a été supprimée."));
                }
                Err(error) => {
                    busy.set(false);
                    fail(error);
                }
            }
        });
    };

    let error_of = move |field: &'static str| {
        move || {
            field_errors.with(|list| {
                list.iter()
                    .find(|e| e.field == field)
                    .map(|e| view! { <span class="field-error">{e.message.clone()}</span> })
            })
        }
    };
    let member_error = move |index: usize| {
        let field = format!("members.{index}.role");
        field_errors.with(|list| {
            list.iter()
                .find(|e| e.field == field)
                .map(|e| e.message.clone())
        })
    };

    let member_rows = move || {
        members
            .get()
            .into_iter()
            .enumerate()
            .collect::<Vec<(usize, FactionMember)>>()
    };
    let character_choices = move || data.living_characters();
    let add_member = move |character: CharacterId| {
        members.update(|list| {
            if !list.iter().any(|m| m.character == character) {
                list.push(FactionMember {
                    character,
                    role: String::new(),
                });
            }
        });
    };
    let add_place = move |place: LocationId| {
        territory.update(|list| {
            if !list.contains(&place) {
                list.push(place);
            }
        });
    };

    // Relations de la faction, en lecture.
    let relations = move || {
        let Some(id) = id else { return Vec::new() };
        data.view.with(|v| {
            v.as_ref()
                .map(|v| {
                    v.relations
                        .iter()
                        .filter_map(|r| r.other(id).map(|other| (other, r.terms.standing)))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    };

    view! {
        <div class="character-sheet">
            {id.map(|_| view! {
                <div class="panel">
                    <div class="character-identity">
                        <Portrait image=emblem name=Signal::derive(move || saved.with(|s| s.name.clone())) size="portrait-large" />
                        <div class="character-identity-text">
                            <h2>{move || saved.with(|s| s.name.clone())}</h2>
                            <p class="muted">{move || saved.with(|s| s.kind.label())}</p>
                            <div class="form-actions">
                                <ImagePicker
                                    label=Signal::derive(move || {
                                        if emblem.get().is_some() { "Changer l'emblème" } else { "Ajouter un emblème" }
                                    })
                                    on_pick=upload
                                    busy=uploading
                                />
                                <Show when=move || emblem.get().is_some()>
                                    <button
                                        type="button"
                                        class="button button-small"
                                        disabled=move || uploading.get()
                                        on:click=remove_emblem
                                    >
                                        "Retirer l'emblème"
                                    </button>
                                </Show>
                            </div>
                        </div>
                    </div>
                    {move || {
                        let list = relations();
                        (!list.is_empty()).then(|| view! {
                            <ul class="chips">
                                {list
                                    .into_iter()
                                    .map(|(other, standing)| view! {
                                        <li class=format!("chip standing-{}", standing.code())>
                                            {standing.label()} " avec " {data.faction_name(other)}
                                        </li>
                                    })
                                    .collect_view()}
                            </ul>
                        })
                    }}
                </div>
            })}

            <form class="panel form" on:submit=submit novalidate>
                <h2>{if id.is_some() { "Fiche" } else { "Nouvelle faction" }}</h2>
                <div class="form-row">
                    <TextField label="Nom" name="name" value=name errors=field_errors />
                    <label class="field">
                        <span class="field-label">"Genre"</span>
                        <select
                            class="input"
                            name="kind"
                            on:change=move |ev| {
                                if let Some(k) = FactionKind::from_code(&event_target_value(&ev)) {
                                    kind.set(k);
                                }
                            }
                        >
                            {FactionKind::ALL
                                .into_iter()
                                .map(|k| view! {
                                    <option value=k.code() selected=move || kind.get() == k>{k.label()}</option>
                                })
                                .collect_view()}
                        </select>
                    </label>
                </div>
                <label class="choice">
                    <input type="checkbox" bind:checked=revealed />
                    <span>"Connue des joueurs"</span>
                </label>
                <p class="field-hint">
                    "Les joueurs lisent alors sa description et son histoire, voient son emblème, "
                    "son dirigeant et ses membres s'ils les connaissent, et son territoire s'ils "
                    "connaissent ces lieux. Jamais ses ressources, objectifs, notes ni jauges."
                </p>
                <div class="form-row">
                    <GaugeField
                        label="Puissance"
                        name="power"
                        value=power
                        words=power_label
                        hint="Armées, richesse, influence."
                    />
                    <GaugeField
                        label="Stabilité"
                        name="stability"
                        value=stability
                        words=stability_label
                        hint="Cohésion, légitimité du pouvoir."
                    />
                </div>

                <label class="field">
                    <span class="field-label">"Dirigeant"</span>
                    <select
                        class="input"
                        name="leader"
                        on:change=move |ev| leader.set(event_target_value(&ev).parse().ok())
                    >
                        <option value="" selected=move || leader.get().is_none()>"Aucun"</option>
                        {move || character_choices()
                            .into_iter()
                            .map(|(c, label)| view! {
                                <option value=c.to_string() selected=move || leader.get() == Some(c)>{label}</option>
                            })
                            .collect_view()}
                    </select>
                    {error_of("leader")}
                </label>

                <fieldset class="item-fieldset">
                    <legend>"Membres"</legend>
                    <ul class="member-list">
                        <For
                            each=member_rows
                            key=|(index, member)| (*index, member.character)
                            let:entry
                        >
                            {
                                let (index, member) = entry;
                                let character = member.character;
                                view! {
                                    <li class="member-row">
                                        <span class="member-name">{data.character_name(character)}</span>
                                        <input
                                            class="input"
                                            placeholder="Rôle : capitaine, espionne…"
                                            prop:value=member.role.clone()
                                            on:input=move |ev| {
                                                let value = event_target_value(&ev);
                                                members.update(|list| {
                                                    if let Some(m) = list.iter_mut().find(|m| m.character == character) {
                                                        m.role = value;
                                                    }
                                                });
                                            }
                                        />
                                        <button
                                            type="button"
                                            class="button button-small"
                                            on:click=move |_| members.update(|list| list.retain(|m| m.character != character))
                                        >
                                            "Retirer"
                                        </button>
                                        {move || member_error(index).map(|message| view! {
                                            <span class="field-error">{message}</span>
                                        })}
                                    </li>
                                }
                            }
                        </For>
                    </ul>
                    {error_of("members")}
                    <label class="field">
                        <span class="field-label">"Ajouter un membre"</span>
                        <select
                            class="input"
                            name="add_member"
                            on:change=move |ev| {
                                if let Ok(c) = event_target_value(&ev).parse::<CharacterId>() {
                                    add_member(c);
                                }
                            }
                            prop:value=""
                        >
                            <option value="">"Choisir un personnage…"</option>
                            {move || {
                                let taken: HashSet<CharacterId> =
                                    members.with(|list| list.iter().map(|m| m.character).collect());
                                character_choices()
                                    .into_iter()
                                    .filter(|(c, _)| !taken.contains(c))
                                    .map(|(c, label)| view! { <option value=c.to_string()>{label}</option> })
                                    .collect_view()
                            }}
                        </select>
                    </label>
                </fieldset>

                <fieldset class="item-fieldset">
                    <legend>"Territoire"</legend>
                    <p class="field-hint">"Un lieu n'a qu'un maître : l'ajouter ici le retire à une autre faction."</p>
                    <ul class="chips">
                        {move || territory
                            .get()
                            .into_iter()
                            .map(|place| view! {
                                <li class="chip chip-removable">
                                    {data.place_name(place)}
                                    <button
                                        type="button"
                                        class="chip-remove"
                                        aria-label="Retirer ce lieu"
                                        on:click=move |_| territory.update(|list| list.retain(|p| *p != place))
                                    >
                                        "×"
                                    </button>
                                </li>
                            })
                            .collect_view()}
                    </ul>
                    {error_of("territory")}
                    <label class="field">
                        <span class="field-label">"Ajouter un lieu"</span>
                        <select
                            class="input"
                            name="add_place"
                            on:change=move |ev| {
                                if let Ok(place) = event_target_value(&ev).parse::<LocationId>() {
                                    add_place(place);
                                }
                            }
                            prop:value=""
                        >
                            <option value="">"Choisir un lieu…"</option>
                            {move || {
                                let taken: HashSet<LocationId> = territory.with(|list| list.iter().copied().collect());
                                data.places
                                    .get()
                                    .into_iter()
                                    .filter(|(p, _)| !taken.contains(p))
                                    .map(|(p, label)| view! { <option value=p.to_string()>{label}</option> })
                                    .collect_view()
                            }}
                        </select>
                    </label>
                </fieldset>

                <TextArea label="Description" name="description" value=description errors=field_errors rows=4
                    hint="Lue par les joueurs qui connaissent la faction." />
                <TextArea label="Histoire" name="history" value=history errors=field_errors rows=4
                    hint="Lue par les joueurs qui connaissent la faction." />
                <TextArea label="Ressources" name="resources" value=resources errors=field_errors rows=3
                    hint="Privé : armées, trésor, alliés secrets…" />
                <TextArea label="Objectifs" name="objectives" value=objectives errors=field_errors rows=3
                    hint="Privé : ce qu'elle cherche à obtenir." />
                <TextArea label="Notes du MJ" name="gm_notes" value=gm_notes errors=field_errors rows=3
                    hint="Privées : jamais montrées aux joueurs." />

                {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
                <div class="form-actions">
                    <button type="submit" class="button button-primary" disabled=move || !dirty.get() || busy.get()>
                        {if id.is_some() { "Enregistrer" } else { "Créer la faction" }}
                    </button>
                    <button type="button" class="button" on:click=move |_| on_cancel()>
                        {if id.is_some() { "Fermer" } else { "Annuler" }}
                    </button>
                    <span class="save-state" role="status">
                        {move || (id.is_some() && dirty.get()).then_some("Modifications non enregistrées")}
                    </span>
                </div>
            </form>

            {id.map(|_| view! {
                <div class="panel">
                    <h2>"Supprimer"</h2>
                    <Show
                        when=move || confirm_delete.get()
                        fallback=move || view! {
                            <button type="button" class="button button-danger" on:click=move |_| confirm_delete.set(true)>
                                "Supprimer la faction…"
                            </button>
                        }
                    >
                        <p>
                            "Supprimer « " {move || saved.with(|s| s.name.clone())} " » ? Ses relations, "
                            "son territoire et son emblème disparaissent ; ses membres restent. Les "
                            "événements qui la nomment la perdent de leurs liens."
                        </p>
                        <div class="form-actions">
                            <button type="button" class="button button-danger" disabled=move || busy.get() on:click=delete>
                                "Supprimer définitivement"
                            </button>
                            <button type="button" class="button" on:click=move |_| confirm_delete.set(false)>
                                "Annuler"
                            </button>
                        </div>
                    </Show>
                </div>
            })}
        </div>
    }
}
