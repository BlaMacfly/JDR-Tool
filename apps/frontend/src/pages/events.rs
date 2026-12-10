//! Chronique du monde, côté MJ : les événements (saisis par le MJ ou proposés
//! par la simulation), leurs effets sur les factions, les lieux et les liens,
//! les décisions du MJ, et les réglages de la simulation.

use std::collections::HashSet;

use jdr_core::society::{intensity_label, power_label, stability_label};
use jdr_core::{
    BondKind, CampaignId, CharacterId, CustomRule, Effect as WorldEffect, EventDecision, EventKind,
    EventOrigin, EventStatus, FactionId, FactionKind, FieldError, LocationId, NewWorldEvent,
    RuleSetting, SimulationSettings, SimulationState, Standing, WorldEvent, WorldEventDraft,
    WorldEventId,
};
use jdr_shared::{ChronicleView, Empty, EventDecisionRequest, SocietyView, TickOutcome, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::{self, ClientError};
use crate::auth::use_auth;
use crate::components::{ErrorNotice, Loading, TextArea, TextField};
use crate::js;
use crate::pages::factions::SocietyData;

/// Ce que montre la liste des événements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Filter {
    Pending,
    History,
    Discarded,
    All,
}

impl Filter {
    const ALL: [Self; 4] = [Self::Pending, Self::History, Self::Discarded, Self::All];

    const fn label(self) -> &'static str {
        match self {
            Self::Pending => "À décider",
            Self::History => "Histoire",
            Self::Discarded => "Écartés",
            Self::All => "Tous",
        }
    }

    fn keeps(self, status: EventStatus) -> bool {
        match self {
            Self::Pending => status == EventStatus::Proposed,
            Self::History => status.is_history(),
            Self::Discarded => matches!(status, EventStatus::Cancelled | EventStatus::Rejected),
            Self::All => true,
        }
    }

    const fn empty(self) -> &'static str {
        match self {
            Self::Pending => "Aucun événement n'attend votre décision.",
            Self::History => "Rien n'est encore arrivé dans ce monde.",
            Self::Discarded => "Aucun événement rejeté ou annulé.",
            Self::All => {
                "Aucun événement pour l'instant : écrivez-en un (une guerre, un couronnement, \
                 une trahison…) ou laissez la simulation en proposer."
            }
        }
    }
}

/// Ce qu'affiche la partie droite de l'onglet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Selected {
    Nothing,
    Simulation,
    Creating,
    Editing(WorldEventId),
}

fn plural(count: usize, one: &str, many: &str) -> String {
    if count <= 1 {
        format!("1 {one}")
    } else {
        format!("{count} {many}")
    }
}

/// Origine, genre et date d'un événement, en une ligne.
fn event_meta(event: &WorldEvent) -> String {
    let mut parts = vec![event.kind.label().to_owned()];
    if !event.date.is_empty() {
        parts.push(event.date.clone());
    }
    parts.push(match (event.origin, event.turn) {
        (EventOrigin::Simulation, Some(turn)) => format!("simulation, tour {turn}"),
        (EventOrigin::Simulation, None) => "simulation".to_owned(),
        (EventOrigin::Gm, _) => "MJ".to_owned(),
    });
    parts.push(if event.public { "public" } else { "secret" }.to_owned());
    parts.join(" · ")
}

/// L'état de la simulation, en une ligne.
fn simulation_summary(state: &SimulationState) -> String {
    let settings = &state.settings;
    let mode = if !settings.enabled {
        "Simulation hors service"
    } else if settings.paused {
        "Simulation suspendue"
    } else if settings.interval_hours == 0 {
        "Simulation à la demande"
    } else {
        "Simulation en marche"
    };
    let mut line = format!(
        "{mode} · {}",
        plural(state.turn as usize, "tour joué", "tours joués")
    );
    if let Some(next) = state.next_tick {
        line.push_str(" · prochain tour : ");
        line.push_str(&js::format_date(&next.to_rfc3339()));
    }
    line
}

/// Ce que change un effet, en clair.
fn describe(effect: &WorldEffect, data: SocietyData) -> String {
    match *effect {
        WorldEffect::Standing { a, b, standing } => format!(
            "Relation {} – {} : {}",
            data.faction_name(a),
            data.faction_name(b),
            standing.map_or_else(|| "aucune".to_owned(), |s| s.label().to_lowercase())
        ),
        WorldEffect::Territory { location, faction } => format!(
            "{} : {}",
            data.place_name(location),
            faction.map_or_else(
                || "indépendant".to_owned(),
                |f| format!("aux mains de {}", data.faction_name(f))
            )
        ),
        WorldEffect::Leader { faction, leader } => format!(
            "Dirigeant de {} : {}",
            data.faction_name(faction),
            leader.map_or_else(|| "aucun".to_owned(), |c| data.character_name(c))
        ),
        WorldEffect::Power { faction, value } => format!(
            "Puissance de {} : {value} ({})",
            data.faction_name(faction),
            power_label(value).to_lowercase()
        ),
        WorldEffect::Stability { faction, value } => format!(
            "Stabilité de {} : {value} ({})",
            data.faction_name(faction),
            stability_label(value).to_lowercase()
        ),
        WorldEffect::Bond {
            from,
            to,
            kind,
            intensity,
        } => format!(
            "{} de {} envers {} : {}",
            kind.label(),
            data.character_name(from),
            data.character_name(to),
            intensity.map_or_else(
                || "aucun lien".to_owned(),
                |i| format!("intensité {i} ({})", intensity_label(i).to_lowercase())
            )
        ),
    }
}

/// Explication de l'état d'un événement.
const fn status_help(status: EventStatus) -> &'static str {
    match status {
        EventStatus::Proposed => {
            "Ses effets ne sont pas appliqués. Validez-le pour qu'il arrive, gardez-le \
             pour le récit sans ses effets, ou rejetez-le."
        }
        EventStatus::Applied => {
            "Ses effets ont changé le monde. Annuler ses effets rétablit ce qu'il avait \
             changé, si rien n'y a touché depuis."
        }
        EventStatus::Narrative => "Il fait partie de l'histoire, sans effets sur le monde.",
        EventStatus::Cancelled => "Ses effets ont été défaits.",
        EventStatus::Rejected => "Il n'a pas eu lieu.",
    }
}

/// Onglet « Événements » de la campagne, côté MJ.
#[component]
pub fn EventsPanel(campaign: CampaignId, #[prop(into)] active: Signal<bool>) -> impl IntoView {
    let auth = use_auth();
    let data = SocietyData::new();
    let chronicle = RwSignal::new(None::<ChronicleView>);
    let failure = RwSignal::new(None::<ClientError>);
    let filter = RwSignal::new(Filter::All);
    let selected = RwSignal::new(Selected::Nothing);
    let notice = RwSignal::new(None::<String>);
    // Change à chaque enregistrement : la fiche ouverte se recrée.
    let revision = RwSignal::new(0u32);

    let load = move || {
        spawn_local(async move {
            match api::get::<ChronicleView>(&routes::campaign_events(campaign)).await {
                Ok(view) => {
                    failure.set(None);
                    chronicle.set(Some(view));
                }
                Err(error) => {
                    auth.handle(&error);
                    failure.set(Some(error));
                }
            }
        });
    };
    Effect::new(move |_| {
        if active.get() {
            data.load(campaign);
            load();
        }
    });

    // Les décisions et les tours changent aussi les factions et les liens.
    let changed = move |view: ChronicleView, chosen: Selected| {
        chronicle.set(Some(view));
        selected.set(chosen);
        revision.update(|r| *r += 1);
        data.load(campaign);
    };

    let count = move |f: Filter| {
        chronicle.with(|c| {
            c.as_ref()
                .map_or(0, |c| c.events.iter().filter(|e| f.keeps(e.status)).count())
        })
    };

    let list = move || {
        chronicle.with(|c| match c {
            None => view! { <Loading /> }.into_any(),
            Some(c) => {
                let f = filter.get();
                let events: Vec<&WorldEvent> =
                    c.events.iter().filter(|e| f.keeps(e.status)).collect();
                if events.is_empty() {
                    return view! { <p class="muted">{f.empty()}</p> }.into_any();
                }
                view! {
                    <ul class="roster-list event-list">
                        {events
                            .into_iter()
                            .map(|event| {
                                let id = event.id;
                                view! {
                                    <li>
                                        <button
                                            type="button"
                                            class="roster-item event-item"
                                            class:selected=move || selected.get() == Selected::Editing(id)
                                            on:click=move |_| {
                                                notice.set(None);
                                                selected.set(Selected::Editing(id));
                                            }
                                        >
                                            <span class="roster-text">
                                                <span class="roster-name">{event.title.clone()}</span>
                                                <span class="roster-meta">{event_meta(event)}</span>
                                            </span>
                                            <span class=format!("badge event-status event-{}", event.status.code())>
                                                {event.status.label()}
                                            </span>
                                        </button>
                                    </li>
                                }
                            })
                            .collect_view()}
                    </ul>
                }
                .into_any()
            }
        })
    };

    view! {
        <div class="characters-layout">
            <div class="panel roster">
                <div class="panel-title">
                    <h2>"Chronique"</h2>
                    <button
                        type="button"
                        class="button button-small button-primary"
                        on:click=move |_| {
                            notice.set(None);
                            selected.set(Selected::Creating);
                        }
                    >
                        "Nouvel événement"
                    </button>
                </div>
                <p class="field-hint">
                    {move || chronicle.with(|c| c.as_ref().map(|c| simulation_summary(&c.simulation)))}
                </p>
                <button
                    type="button"
                    class="button button-small"
                    class:selected=move || selected.get() == Selected::Simulation
                    on:click=move |_| {
                        notice.set(None);
                        selected.set(Selected::Simulation);
                    }
                >
                    "Simulation du monde…"
                </button>
                <div class="filter-row" role="group" aria-label="Événements montrés">
                    {Filter::ALL
                        .into_iter()
                        .map(|f| view! {
                            <button
                                type="button"
                                class="filter-button"
                                class:selected=move || filter.get() == f
                                aria-pressed=move || (filter.get() == f).to_string()
                                on:click=move |_| filter.set(f)
                            >
                                {f.label()} " (" {move || count(f)} ")"
                            </button>
                        })
                        .collect_view()}
                </div>
                {move || notice.get().map(|message| view! {
                    <p class="notice notice-info" role="status">{message}</p>
                })}
                {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
                {list}
            </div>

            <div class="character-detail">
                {move || {
                    revision.track();
                    match selected.get() {
                        Selected::Nothing => view! {
                            <div class="panel">
                                <h2>"Le monde bouge"</h2>
                                <p class="muted">
                                    "Un événement raconte ce qui arrive au monde : une guerre déclarée, "
                                    "un dirigeant renversé, une alliance scellée. Ses effets changent "
                                    "les factions, les lieux et les liens entre personnages ; vous pouvez "
                                    "les annuler tant que rien n'y a touché depuis."
                                </p>
                                <p class="muted">
                                    "La simulation propose des événements d'après l'état du monde "
                                    "(tensions, puissance, stabilité) : rien ne change sans votre "
                                    "accord, sauf si vous le lui permettez. Les événements publics "
                                    "forment la chronique de vos joueurs."
                                </p>
                            </div>
                        }
                        .into_any(),
                        Selected::Simulation => {
                            match chronicle.with_untracked(|c| c.as_ref().map(|c| c.simulation.clone())) {
                                Some(state) => view! {
                                    <SimulationEditor
                                        campaign=campaign
                                        state=state
                                        notice=notice
                                        on_changed=changed
                                        on_close=move || selected.set(Selected::Nothing)
                                    />
                                }
                                .into_any(),
                                None => view! { <Loading /> }.into_any(),
                            }
                        }
                        Selected::Creating => view! {
                            <EventEditor
                                campaign=campaign
                                data=data
                                chronicle=chronicle
                                event=None
                                notice=notice
                                on_changed=changed
                                on_close=move || selected.set(Selected::Nothing)
                            />
                        }
                        .into_any(),
                        Selected::Editing(id) => {
                            let event = chronicle.with_untracked(|c| {
                                c.as_ref().and_then(|c| c.events.iter().find(|e| e.id == id).cloned())
                            });
                            match event {
                                Some(event) => view! {
                                    <EventEditor
                                        campaign=campaign
                                        data=data
                                        chronicle=chronicle
                                        event=Some(event)
                                        notice=notice
                                        on_changed=changed
                                        on_close=move || selected.set(Selected::Nothing)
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

/// Genre d'un effet, dans le formulaire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EffectType {
    Standing,
    Territory,
    Leader,
    Power,
    Stability,
    Bond,
}

impl EffectType {
    const ALL: [Self; 6] = [
        Self::Standing,
        Self::Territory,
        Self::Leader,
        Self::Power,
        Self::Stability,
        Self::Bond,
    ];

    const fn code(self) -> &'static str {
        match self {
            Self::Standing => "standing",
            Self::Territory => "territory",
            Self::Leader => "leader",
            Self::Power => "power",
            Self::Stability => "stability",
            Self::Bond => "bond",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Standing => "Relation entre factions",
            Self::Territory => "Maître d'un lieu",
            Self::Leader => "Dirigeant d'une faction",
            Self::Power => "Puissance d'une faction",
            Self::Stability => "Stabilité d'une faction",
            Self::Bond => "Lien entre personnages",
        }
    }

    fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.code() == code)
    }
}

/// Un effet en cours de saisie : les choix peuvent manquer encore.
#[derive(Debug, Clone, PartialEq, Eq)]
struct EffectRow {
    kind: EffectType,
    faction: Option<FactionId>,
    other: Option<FactionId>,
    standing: Option<Standing>,
    location: Option<LocationId>,
    character: Option<CharacterId>,
    other_character: Option<CharacterId>,
    bond: BondKind,
    value: u8,
    intensity: Option<u8>,
}

impl EffectRow {
    const fn new(kind: EffectType) -> Self {
        Self {
            kind,
            faction: None,
            other: None,
            standing: Some(Standing::Neutral),
            location: None,
            character: None,
            other_character: None,
            bond: BondKind::Friendship,
            value: 50,
            intensity: Some(3),
        }
    }

    fn from_effect(effect: &WorldEffect) -> Self {
        match *effect {
            WorldEffect::Standing { a, b, standing } => Self {
                faction: Some(a),
                other: Some(b),
                standing,
                ..Self::new(EffectType::Standing)
            },
            WorldEffect::Territory { location, faction } => Self {
                location: Some(location),
                faction,
                ..Self::new(EffectType::Territory)
            },
            WorldEffect::Leader { faction, leader } => Self {
                faction: Some(faction),
                character: leader,
                ..Self::new(EffectType::Leader)
            },
            WorldEffect::Power { faction, value } => Self {
                faction: Some(faction),
                value,
                ..Self::new(EffectType::Power)
            },
            WorldEffect::Stability { faction, value } => Self {
                faction: Some(faction),
                value,
                ..Self::new(EffectType::Stability)
            },
            WorldEffect::Bond {
                from,
                to,
                kind,
                intensity,
            } => Self {
                character: Some(from),
                other_character: Some(to),
                bond: kind,
                intensity,
                ..Self::new(EffectType::Bond)
            },
        }
    }

    fn to_effect(&self) -> Result<WorldEffect, &'static str> {
        let faction = || self.faction.ok_or("Choisissez la faction.");
        Ok(match self.kind {
            EffectType::Standing => match (self.faction, self.other) {
                (Some(a), Some(b)) => WorldEffect::Standing {
                    a,
                    b,
                    standing: self.standing,
                },
                _ => return Err("Choisissez les deux factions."),
            },
            EffectType::Territory => WorldEffect::Territory {
                location: self.location.ok_or("Choisissez le lieu.")?,
                faction: self.faction,
            },
            EffectType::Leader => WorldEffect::Leader {
                faction: faction()?,
                leader: self.character,
            },
            EffectType::Power => WorldEffect::Power {
                faction: faction()?,
                value: self.value,
            },
            EffectType::Stability => WorldEffect::Stability {
                faction: faction()?,
                value: self.value,
            },
            EffectType::Bond => match (self.character, self.other_character) {
                (Some(from), Some(to)) => WorldEffect::Bond {
                    from,
                    to,
                    kind: self.bond,
                    intensity: self.intensity,
                },
                _ => return Err("Choisissez les deux personnages."),
            },
        })
    }
}

/// Liste des factions ; `none` : libellé de l'absence de choix.
fn faction_select(
    data: SocietyData,
    current: impl Fn() -> Option<FactionId> + Copy + Send + Sync + 'static,
    set: impl Fn(Option<FactionId>) + Copy + Send + Sync + 'static,
    none: &'static str,
    label: &'static str,
) -> impl IntoView {
    view! {
        <select class="input" aria-label=label on:change=move |ev| set(event_target_value(&ev).parse().ok())>
            <option value="" selected=move || current().is_none()>{none}</option>
            {move || data.view.with(|v| v.as_ref().map(|v| {
                v.factions
                    .iter()
                    .map(|f| {
                        let id = f.id;
                        view! { <option value=id.to_string() selected=move || current() == Some(id)>{f.name.clone()}</option> }
                    })
                    .collect_view()
            }))}
        </select>
    }
}

/// Liste des personnages (pas les modèles).
fn character_select(
    data: SocietyData,
    current: impl Fn() -> Option<CharacterId> + Copy + Send + Sync + 'static,
    set: impl Fn(Option<CharacterId>) + Copy + Send + Sync + 'static,
    none: &'static str,
    label: &'static str,
) -> impl IntoView {
    view! {
        <select class="input" aria-label=label on:change=move |ev| set(event_target_value(&ev).parse().ok())>
            <option value="" selected=move || current().is_none()>{none}</option>
            {move || data
                .living_characters()
                .into_iter()
                .map(|(id, name)| view! {
                    <option value=id.to_string() selected=move || current() == Some(id)>{name}</option>
                })
                .collect_view()}
        </select>
    }
}

/// Liste des lieux, dans l'ordre de l'arbre.
fn location_select(
    data: SocietyData,
    current: impl Fn() -> Option<LocationId> + Copy + Send + Sync + 'static,
    set: impl Fn(Option<LocationId>) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    view! {
        <select class="input" aria-label="Lieu" on:change=move |ev| set(event_target_value(&ev).parse().ok())>
            <option value="" selected=move || current().is_none()>"Lieu…"</option>
            {move || data
                .places
                .get()
                .into_iter()
                .map(|(id, name)| view! {
                    <option value=id.to_string() selected=move || current() == Some(id)>{name}</option>
                })
                .collect_view()}
        </select>
    }
}

/// Saisie d'un effet.
#[component]
fn EffectEditor(
    data: SocietyData,
    row: RwSignal<EffectRow>,
    #[prop(into)] error: Signal<Option<String>>,
    on_remove: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let kind = Memo::new(move |_| row.with(|r| r.kind));
    let gauge = move |words: fn(u8) -> &'static str, label: &'static str| {
        view! {
            <label class="effect-gauge">
                <span>{move || row.with(|r| format!("{} ({})", r.value, words(r.value).to_lowercase()))}</span>
                <input
                    type="range"
                    class="gauge-input"
                    aria-label=label
                    min="0"
                    max="100"
                    step="5"
                    prop:value=move || row.with(|r| r.value.to_string())
                    on:input=move |ev| {
                        if let Ok(v) = event_target_value(&ev).parse::<u8>() {
                            row.update(|r| r.value = v.min(100));
                        }
                    }
                />
            </label>
        }
    };
    let fields = move || {
        match kind.get() {
        EffectType::Standing => view! {
            {faction_select(data, move || row.with(|r| r.faction), move |v| row.update(|r| r.faction = v), "Faction…", "Première faction")}
            <span class="effect-word">"et"</span>
            {faction_select(data, move || row.with(|r| r.other), move |v| row.update(|r| r.other = v), "Faction…", "Seconde faction")}
            <span class="effect-word">"deviennent"</span>
            <select class="input" aria-label="Relation" on:change=move |ev| {
                let s = Standing::from_code(&event_target_value(&ev));
                row.update(|r| r.standing = s);
            }>
                {Standing::ALL
                    .into_iter()
                    .map(|s| view! {
                        <option value=s.code() selected=move || row.with(|r| r.standing) == Some(s)>{s.label()}</option>
                    })
                    .collect_view()}
            </select>
        }
        .into_any(),
        EffectType::Territory => view! {
            {location_select(data, move || row.with(|r| r.location), move |v| row.update(|r| r.location = v))}
            <span class="effect-word">"passe à"</span>
            {faction_select(data, move || row.with(|r| r.faction), move |v| row.update(|r| r.faction = v), "Personne : indépendant", "Nouveau maître")}
        }
        .into_any(),
        EffectType::Leader => view! {
            {faction_select(data, move || row.with(|r| r.faction), move |v| row.update(|r| r.faction = v), "Faction…", "Faction")}
            <span class="effect-word">"a pour dirigeant"</span>
            {character_select(data, move || row.with(|r| r.character), move |v| row.update(|r| r.character = v), "Personne", "Dirigeant")}
        }
        .into_any(),
        EffectType::Power => view! {
            {faction_select(data, move || row.with(|r| r.faction), move |v| row.update(|r| r.faction = v), "Faction…", "Faction")}
            <span class="effect-word">"puissance"</span>
            {gauge(power_label, "Puissance")}
        }
        .into_any(),
        EffectType::Stability => view! {
            {faction_select(data, move || row.with(|r| r.faction), move |v| row.update(|r| r.faction = v), "Faction…", "Faction")}
            <span class="effect-word">"stabilité"</span>
            {gauge(stability_label, "Stabilité")}
        }
        .into_any(),
        EffectType::Bond => view! {
            {character_select(data, move || row.with(|r| r.character), move |v| row.update(|r| r.character = v), "Personnage…", "Personnage")}
            <select class="input" aria-label="Genre de lien" on:change=move |ev| {
                if let Some(k) = BondKind::from_code(&event_target_value(&ev)) {
                    row.update(|r| r.bond = k);
                }
            }>
                {BondKind::ALL
                    .into_iter()
                    .map(|k| view! { <option value=k.code() selected=move || row.with(|r| r.bond) == k>{k.label()}</option> })
                    .collect_view()}
            </select>
            <span class="effect-word">"envers"</span>
            {character_select(data, move || row.with(|r| r.other_character), move |v| row.update(|r| r.other_character = v), "Personnage…", "Envers qui")}
            <select class="input" aria-label="Intensité" on:change=move |ev| {
                let i = event_target_value(&ev).parse::<u8>().ok();
                row.update(|r| r.intensity = i);
            }>
                <option value="" selected=move || row.with(|r| r.intensity).is_none()>"Lien rompu"</option>
                {(1..=5u8)
                    .map(|i| view! {
                        <option value=i.to_string() selected=move || row.with(|r| r.intensity) == Some(i)>
                            {format!("{i} — {}", intensity_label(i))}
                        </option>
                    })
                    .collect_view()}
            </select>
        }
        .into_any(),
    }
    };
    view! {
        <li class="effect-row" class:invalid=move || error.with(Option::is_some)>
            <div class="effect-head">
                <select class="input" aria-label="Genre d'effet" on:change=move |ev| {
                    if let Some(k) = EffectType::from_code(&event_target_value(&ev)) {
                        row.set(EffectRow::new(k));
                    }
                }>
                    {EffectType::ALL
                        .into_iter()
                        .map(|k| view! { <option value=k.code() selected=move || kind.get() == k>{k.label()}</option> })
                        .collect_view()}
                </select>
                <button type="button" class="button button-small" on:click=move |_| on_remove()>"Retirer"</button>
            </div>
            <div class="effect-fields">{fields}</div>
            {move || error.get().map(|message| view! { <span class="field-error">{message}</span> })}
        </li>
    }
}

/// Pastilles retirables et liste d'ajout.
fn link_chips<T>(
    list: RwSignal<Vec<T>>,
    name: impl Fn(T) -> String + Copy + Send + Sync + 'static,
    choices: impl Fn() -> Vec<(T, String)> + Copy + Send + Sync + 'static,
    add_label: &'static str,
) -> impl IntoView
where
    T: Copy + Eq + Send + Sync + 'static + std::fmt::Display + std::str::FromStr,
{
    view! {
        <ul class="chips">
            {move || list
                .get()
                .into_iter()
                .map(|item| view! {
                    <li class="chip chip-removable">
                        {name(item)}
                        <button type="button" class="chip-remove" aria-label="Retirer"
                            on:click=move |_| list.update(|l| l.retain(|x| *x != item))>"×"</button>
                    </li>
                })
                .collect_view()}
        </ul>
        <select class="input" aria-label=add_label prop:value="" on:change=move |ev| {
            if let Ok(item) = event_target_value(&ev).parse::<T>() {
                list.update(|l| if !l.contains(&item) { l.push(item) });
            }
            event_target::<web_sys::HtmlSelectElement>(&ev).set_value("");
        }>
            <option value="">{add_label}</option>
            {move || {
                let taken = list.get();
                choices()
                    .into_iter()
                    .filter(|(item, _)| !taken.contains(item))
                    .map(|(item, label)| view! { <option value=item.to_string()>{label}</option> })
                    .collect_view()
            }}
        </select>
    }
}

/// Saisie d'un événement, et les décisions qui s'y appliquent.
#[component]
fn EventEditor(
    campaign: CampaignId,
    data: SocietyData,
    chronicle: RwSignal<Option<ChronicleView>>,
    /// `None` : nouvel événement.
    event: Option<WorldEvent>,
    notice: RwSignal<Option<String>>,
    on_changed: impl Fn(ChronicleView, Selected) + Copy + Send + Sync + 'static,
    on_close: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let id = event.as_ref().map(|e| e.id);
    let status = event.as_ref().map(|e| e.status);
    let applied = status == Some(EventStatus::Applied);
    let initial = event.as_ref().map_or_else(
        || WorldEventDraft {
            kind: EventKind::Other,
            title: String::new(),
            description: String::new(),
            date: String::new(),
            public: false,
            factions: Vec::new(),
            locations: Vec::new(),
            characters: Vec::new(),
            effects: Vec::new(),
        },
        WorldEvent::draft,
    );
    let saved = initial.clone();
    let kind = RwSignal::new(initial.kind);
    let title = RwSignal::new(initial.title.clone());
    let date = RwSignal::new(initial.date.clone());
    let description = RwSignal::new(initial.description.clone());
    let public = RwSignal::new(initial.public);
    let factions = RwSignal::new(initial.factions.clone());
    let locations = RwSignal::new(initial.locations.clone());
    let characters = RwSignal::new(initial.characters.clone());
    let start = RwSignal::new(EventStatus::Applied);
    let next_key = StoredValue::new(initial.effects.len() as u32);
    let rows = RwSignal::new(
        initial
            .effects
            .iter()
            .enumerate()
            .map(|(key, e)| (key as u32, RwSignal::new(EffectRow::from_effect(e))))
            .collect::<Vec<_>>(),
    );
    let field_errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    let confirm_delete = RwSignal::new(false);

    // Le brouillon saisi, ou les erreurs des effets incomplets.
    let current = move || -> Result<WorldEventDraft, Vec<FieldError>> {
        let mut errors = Vec::new();
        let effects = rows
            .get()
            .iter()
            .enumerate()
            .filter_map(|(index, (_, row))| match row.get().to_effect() {
                Ok(effect) => Some(effect),
                Err(message) => {
                    errors.push(FieldError {
                        field: format!("effects.{index}"),
                        message: message.into(),
                    });
                    None
                }
            })
            .collect();
        if !errors.is_empty() {
            return Err(errors);
        }
        Ok(WorldEventDraft {
            kind: kind.get(),
            title: title.get(),
            description: description.get(),
            date: date.get(),
            public: public.get(),
            factions: factions.get(),
            locations: locations.get(),
            characters: characters.get(),
            effects,
        })
    };
    let dirty = Memo::new(move |_| {
        id.is_none()
            || current()
                .ok()
                .and_then(|d| d.normalized().ok())
                .is_none_or(|d| d != saved)
    });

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
        let draft = match current().map(|d| d.normalized().map_err(|e| e.fields)) {
            Ok(Ok(draft)) => draft,
            Ok(Err(errors)) | Err(errors) => {
                field_errors.set(errors);
                return;
            }
        };
        field_errors.set(vec![]);
        busy.set(true);
        let before: HashSet<WorldEventId> = chronicle.with_untracked(|c| {
            c.as_ref()
                .map(|c| c.events.iter().map(|e| e.id).collect())
                .unwrap_or_default()
        });
        let status = start.get_untracked();
        spawn_local(async move {
            let result = match id {
                Some(id) => {
                    api::put::<_, ChronicleView>(&routes::campaign_event(campaign, id), &draft)
                        .await
                }
                None => {
                    api::post::<_, ChronicleView>(
                        &routes::campaign_events(campaign),
                        &NewWorldEvent { draft, status },
                    )
                    .await
                }
            };
            let _ = busy.try_set(false);
            match result {
                Ok(view) => {
                    let chosen = id.or_else(|| {
                        view.events
                            .iter()
                            .find(|e| !before.contains(&e.id))
                            .map(|e| e.id)
                    });
                    on_changed(view, chosen.map_or(Selected::Nothing, Selected::Editing));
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

    let decide = move |decision: EventDecision| {
        let Some(id) = id else { return };
        failure.set(None);
        busy.set(true);
        spawn_local(async move {
            let result = api::post::<_, ChronicleView>(
                &routes::campaign_event_decision(campaign, id),
                &EventDecisionRequest { decision },
            )
            .await;
            let _ = busy.try_set(false);
            match result {
                Ok(view) => on_changed(view, Selected::Editing(id)),
                Err(error) => fail(error),
            }
        });
    };

    let delete = move |_| {
        let Some(id) = id else { return };
        failure.set(None);
        busy.set(true);
        let label = title.get_untracked();
        spawn_local(async move {
            let result = api::delete_returning::<_, ChronicleView>(
                &routes::campaign_event(campaign, id),
                &Empty {},
            )
            .await;
            let _ = busy.try_set(false);
            match result {
                Ok(view) => {
                    notice.set(Some(format!("L'événement « {label} » a été supprimé.")));
                    on_changed(view, Selected::Nothing);
                }
                Err(error) => fail(error),
            }
        });
    };

    let effect_error = move |key: u32| {
        Signal::derive(move || {
            let index = rows.with(|r| r.iter().position(|(k, _)| *k == key))?;
            let field = format!("effects.{index}");
            field_errors.with(|list| {
                list.iter()
                    .find(|e| e.field == field)
                    .map(|e| e.message.clone())
            })
        })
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

    let origin = event.as_ref().and_then(|e| match e.origin {
        EventOrigin::Simulation => Some(format!(
            "Proposé par la simulation{}{}.",
            e.turn.map(|t| format!(" au tour {t}")).unwrap_or_default(),
            e.rule
                .map(|r| format!(", règle « {} »", r.label()))
                .unwrap_or_default()
        )),
        EventOrigin::Gm => None,
    });
    let applied_effects = event
        .as_ref()
        .filter(|_| applied)
        .map(|e| e.effects.clone());

    view! {
        <form class="panel form event-editor" on:submit=submit novalidate>
            <div class="panel-heading">
                <h2>{if id.is_some() { "Événement" } else { "Nouvel événement" }}</h2>
                <button type="button" class="button button-small" on:click=move |_| on_close()>"Fermer"</button>
            </div>
            {status.map(|s| view! {
                <p>
                    <span class=format!("badge event-status event-{}", s.code())>{s.label()}</span>
                    " "
                    <span class="muted">{status_help(s)}</span>
                </p>
            })}
            {origin.map(|line| view! { <p class="field-hint">{line}</p> })}
            <div class="item-editor-pair">
                <label class="field">
                    <span class="field-label">"Genre"</span>
                    <select class="input" name="kind" on:change=move |ev| {
                        if let Some(k) = EventKind::from_code(&event_target_value(&ev)) {
                            kind.set(k);
                        }
                    }>
                        {EventKind::ALL
                            .into_iter()
                            .map(|k| view! { <option value=k.code() selected=move || kind.get() == k>{k.label()}</option> })
                            .collect_view()}
                    </select>
                </label>
                <TextField
                    label="Date dans le monde"
                    name="date"
                    value=date
                    errors=field_errors
                    placeholder="Printemps de l'an 1203"
                />
            </div>
            <TextField label="Titre" name="title" value=title errors=field_errors />
            <TextArea label="Récit" name="description" value=description errors=field_errors rows=4 />
            <label class="choice">
                <input type="checkbox" bind:checked=public />
                <span>"Connu des joueurs : il figure dans leur chronique (sans ses effets)"</span>
            </label>
            {id.is_none().then(|| view! {
                <label class="field">
                    <span class="field-label">"À l'enregistrement"</span>
                    <select class="input" name="status" on:change=move |ev| {
                        if let Some(s) = EventStatus::from_code(&event_target_value(&ev)) {
                            start.set(s);
                        }
                    }>
                        <option value="applied" selected=true>"Il arrive : appliquer ses effets"</option>
                        <option value="proposed">"Le garder en projet : effets à valider plus tard"</option>
                        <option value="narrative">"Seulement pour le récit : sans effets"</option>
                    </select>
                    {error_of("status")}
                </label>
            })}

            <fieldset class="item-fieldset">
                <legend>"Effets sur le monde"</legend>
                {match applied_effects {
                    Some(effects) => view! {
                        <p class="field-hint">
                            "Les effets d'un événement appliqué ne se modifient pas : annulez ses "
                            "effets d'abord."
                        </p>
                        <ul class="effect-summary">
                            {move || effects
                                .iter()
                                .map(|applied| {
                                    let now = describe(&applied.effect, data);
                                    let before = applied.before.as_ref().map(|b| describe(b, data));
                                    view! {
                                        <li>
                                            <span>{now}</span>
                                            {before.map(|b| view! { <span class="muted">" — avant : " {b}</span> })}
                                        </li>
                                    }
                                })
                                .collect_view()}
                        </ul>
                    }
                    .into_any(),
                    None => view! {
                        <p class="field-hint">
                            "Ce que l'événement change quand il est appliqué : relations, maîtres des "
                            "lieux, dirigeants, puissance, stabilité, liens. Sans effet, c'est un "
                            "simple récit."
                        </p>
                        <ul class="effect-list">
                            <For
                                each=move || rows.get()
                                key=|(key, _)| *key
                                children=move |(key, row)| view! {
                                    <EffectEditor
                                        data=data
                                        row=row
                                        error=effect_error(key)
                                        on_remove=move || rows.update(|r| r.retain(|(k, _)| *k != key))
                                    />
                                }
                            />
                        </ul>
                        {error_of("effects")}
                        <select class="input" aria-label="Ajouter un effet" prop:value="" on:change=move |ev| {
                            if let Some(k) = EffectType::from_code(&event_target_value(&ev)) {
                                let key = next_key.get_value();
                                next_key.set_value(key + 1);
                                rows.update(|r| r.push((key, RwSignal::new(EffectRow::new(k)))));
                            }
                            event_target::<web_sys::HtmlSelectElement>(&ev).set_value("");
                        }>
                            <option value="">"Ajouter un effet…"</option>
                            {EffectType::ALL
                                .into_iter()
                                .map(|k| view! { <option value=k.code()>{k.label()}</option> })
                                .collect_view()}
                        </select>
                    }
                    .into_any(),
                }}
            </fieldset>

            <fieldset class="item-fieldset">
                <legend>"Concerne"</legend>
                <p class="field-hint">
                    "Les factions, lieux et personnages visés par un effet s'y ajoutent d'eux-mêmes. "
                    "Les joueurs ne voient que ceux qu'ils connaissent."
                </p>
                <span class="field-label">"Factions"</span>
                {link_chips(
                    factions,
                    move |f| data.faction_name(f),
                    move || data.view.with(|v| v.as_ref().map(|v| v.factions.iter().map(|f| (f.id, f.name.clone())).collect()).unwrap_or_default()),
                    "Ajouter une faction…",
                )}
                <span class="field-label">"Lieux"</span>
                {link_chips(
                    locations,
                    move |l| data.place_name(l),
                    move || data.places.get(),
                    "Ajouter un lieu…",
                )}
                <span class="field-label">"Personnages"</span>
                {link_chips(
                    characters,
                    move |c| data.character_name(c),
                    move || data.living_characters(),
                    "Ajouter un personnage…",
                )}
            </fieldset>

            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary" disabled=move || busy.get() || !dirty.get()>
                    {if id.is_some() { "Enregistrer" } else { "Créer l'événement" }}
                </button>
                {(id.is_some() && !applied).then(|| view! {
                    {move || if confirm_delete.get() {
                        view! {
                            <span class="inline-confirm">
                                <button type="button" class="button button-danger button-small" disabled=move || busy.get() on:click=delete>
                                    "Supprimer définitivement"
                                </button>
                                <button type="button" class="button button-small" on:click=move |_| confirm_delete.set(false)>"Garder"</button>
                            </span>
                        }
                        .into_any()
                    } else {
                        view! {
                            <button type="button" class="button button-small" on:click=move |_| confirm_delete.set(true)>
                                "Supprimer…"
                            </button>
                        }
                        .into_any()
                    }}
                })}
            </div>

            {status.map(|status| {
                let buttons = EventDecision::ALL
                    .into_iter()
                    .filter(|d| status.decide(*d).is_some())
                    .map(|d| {
                        let class = if d == EventDecision::Apply { "button button-primary" } else { "button" };
                        view! {
                            <button type="button" class=class disabled=move || busy.get() || dirty.get()
                                on:click=move |_| decide(d)>{d.label()}</button>
                        }
                    })
                    .collect_view();
                view! {
                    <div class="decision">
                        <h3>"Décision"</h3>
                        <div class="form-actions">{buttons}</div>
                        <Show when=move || dirty.get()>
                            <p class="field-hint">"Enregistrez d'abord vos modifications."</p>
                        </Show>
                    </div>
                }
            })}
        </form>
    }
}

/// Réglages de la simulation, et un tour à la demande.
#[component]
fn SimulationEditor(
    campaign: CampaignId,
    state: SimulationState,
    notice: RwSignal<Option<String>>,
    on_changed: impl Fn(ChronicleView, Selected) + Copy + Send + Sync + 'static,
    on_close: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let settings = state.settings.clone();
    let enabled = RwSignal::new(settings.enabled);
    let paused = RwSignal::new(settings.paused);
    let auto_apply = RwSignal::new(settings.auto_apply);
    let interval = RwSignal::new(settings.interval_hours.to_string());
    let per_tick = RwSignal::new(settings.per_tick.to_string());
    let max_pending = RwSignal::new(settings.max_pending.to_string());
    let rules = StoredValue::new(
        settings
            .rules
            .iter()
            .map(|s| (s.rule, RwSignal::new(s.enabled), RwSignal::new(s.chance)))
            .collect::<Vec<_>>(),
    );
    let next_key = StoredValue::new(settings.custom.len() as u32);
    let custom = RwSignal::new(
        settings
            .custom
            .iter()
            .enumerate()
            .map(|(key, rule)| (key as u32, RwSignal::new(rule.clone())))
            .collect::<Vec<_>>(),
    );
    let field_errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);

    let number = |field: &'static str, raw: String, errors: &mut Vec<FieldError>| {
        raw.trim().parse::<u32>().unwrap_or_else(|_| {
            errors.push(FieldError {
                field: field.into(),
                message: "Un nombre entier.".into(),
            });
            0
        })
    };
    let build = move || -> Result<SimulationSettings, Vec<FieldError>> {
        let mut errors = Vec::new();
        let settings = SimulationSettings {
            enabled: enabled.get(),
            paused: paused.get(),
            interval_hours: number("interval_hours", interval.get(), &mut errors),
            auto_apply: auto_apply.get(),
            per_tick: number("per_tick", per_tick.get(), &mut errors),
            max_pending: number("max_pending", max_pending.get(), &mut errors),
            rules: rules.with_value(|rules| {
                rules
                    .iter()
                    .map(|(rule, on, chance)| RuleSetting {
                        rule: *rule,
                        enabled: on.get(),
                        chance: chance.get(),
                    })
                    .collect()
            }),
            custom: custom.get().iter().map(|(_, rule)| rule.get()).collect(),
        };
        if errors.is_empty() {
            Ok(settings)
        } else {
            Err(errors)
        }
    };
    let saved = RwSignal::new(settings);
    let dirty = Memo::new(move |_| build().map_or(true, |s| saved.with(|saved| *saved != s)));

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
        let settings = match build().map(|s| s.normalized().map_err(|e| e.fields)) {
            Ok(Ok(settings)) => settings,
            Ok(Err(errors)) | Err(errors) => {
                field_errors.set(errors);
                return;
            }
        };
        field_errors.set(vec![]);
        busy.set(true);
        spawn_local(async move {
            let result =
                api::put::<_, ChronicleView>(&routes::campaign_simulation(campaign), &settings)
                    .await;
            let _ = busy.try_set(false);
            match result {
                Ok(view) => {
                    notice.set(Some("Réglages de la simulation enregistrés.".into()));
                    on_changed(view, Selected::Simulation);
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

    let tick = move |_| {
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        busy.set(true);
        spawn_local(async move {
            let result =
                api::post::<_, TickOutcome>(&routes::campaign_simulation_tick(campaign), &Empty {})
                    .await;
            let _ = busy.try_set(false);
            match result {
                Ok(outcome) => {
                    notice.set(Some(format!(
                        "Tour {} joué : {}.",
                        outcome.turn,
                        match outcome.events {
                            0 => "rien ne s'est passé".to_owned(),
                            n => plural(n, "événement", "événements"),
                        }
                    )));
                    on_changed(outcome.chronicle, Selected::Nothing);
                }
                Err(error) => fail(error),
            }
        });
    };

    let error_text = move |field: String| {
        field_errors.with(|list| {
            list.iter()
                .find(|e| e.field == field)
                .map(|e| e.message.clone())
        })
    };

    let rule_rows = rules.with_value(|rules| {
        rules
            .iter()
            .enumerate()
            .map(|(index, (rule, on, chance))| {
                let (rule, on, chance) = (*rule, *on, *chance);
                view! {
                    <tr>
                        <td>
                            <label class="choice">
                                <input type="checkbox" bind:checked=on />
                                <span>{rule.label()}</span>
                            </label>
                            <span class="field-hint">{rule.description()}</span>
                            {move || error_text(format!("rules.{index}.chance")).map(|m| view! { <span class="field-error">{m}</span> })}
                        </td>
                        <td class="rule-chance">
                            <input
                                class="input"
                                type="number"
                                min="0"
                                max="100"
                                aria-label=format!("Chance : {}", rule.label())
                                prop:value=move || chance.get().to_string()
                                on:change=move |ev| {
                                    if let Ok(v) = event_target_value(&ev).parse::<u8>() {
                                        chance.set(v);
                                    }
                                }
                            />
                            " %"
                        </td>
                    </tr>
                }
            })
            .collect_view()
    });

    let custom_row = move |key: u32, rule: RwSignal<CustomRule>| {
        let index = move || custom.with(|c| c.iter().position(|(k, _)| *k == key).unwrap_or(0));
        let err = move |part: &'static str| {
            move || {
                error_text(format!("custom.{}.{part}", index()))
                    .map(|m| view! { <span class="field-error">{m}</span> })
            }
        };
        let signed = move |set: fn(&mut CustomRule, i8)| {
            move |ev: leptos::ev::Event| {
                if let Ok(v) = event_target_value(&ev).parse::<i8>() {
                    rule.update(|r| set(r, v));
                }
            }
        };
        view! {
            <li class="custom-rule">
                <div class="item-editor-pair">
                    <label class="field">
                        <span class="field-label">"Titre"</span>
                        <input class="input" placeholder="Peste à {faction}" prop:value=move || rule.with(|r| r.title.clone())
                            on:input=move |ev| rule.update(|r| r.title = event_target_value(&ev)) />
                        {err("title")}
                    </label>
                    <label class="field">
                        <span class="field-label">"Genre"</span>
                        <select class="input" on:change=move |ev| {
                            if let Some(k) = EventKind::from_code(&event_target_value(&ev)) {
                                rule.update(|r| r.kind = k);
                            }
                        }>
                            {EventKind::ALL
                                .into_iter()
                                .map(|k| view! { <option value=k.code() selected=move || rule.with(|r| r.kind) == k>{k.label()}</option> })
                                .collect_view()}
                        </select>
                    </label>
                </div>
                <label class="field">
                    <span class="field-label">"Récit"</span>
                    <textarea class="input" rows="2" prop:value=move || rule.with(|r| r.description.clone())
                        on:input=move |ev| rule.update(|r| r.description = event_target_value(&ev))></textarea>
                    {err("description")}
                </label>
                <div class="custom-rule-numbers">
                    <label class="field">
                        <span class="field-label">"Touche"</span>
                        <select class="input" on:change=move |ev| {
                            let target = FactionKind::from_code(&event_target_value(&ev));
                            rule.update(|r| r.target = target);
                        }>
                            <option value="" selected=move || rule.with(|r| r.target.is_none())>"Toute faction"</option>
                            {FactionKind::ALL
                                .into_iter()
                                .map(|k| view! { <option value=k.code() selected=move || rule.with(|r| r.target) == Some(k)>{k.plural()}</option> })
                                .collect_view()}
                        </select>
                    </label>
                    <label class="field">
                        <span class="field-label">"Chance (%)"</span>
                        <input class="input" type="number" min="0" max="100" prop:value=move || rule.with(|r| r.chance.to_string())
                            on:change=move |ev| { if let Ok(v) = event_target_value(&ev).parse::<u8>() { rule.update(|r| r.chance = v) } } />
                        {err("chance")}
                    </label>
                    <label class="field">
                        <span class="field-label">"Puissance"</span>
                        <input class="input" type="number" min="-50" max="50" prop:value=move || rule.with(|r| r.power.to_string())
                            on:change=signed(|r, v| r.power = v) />
                        {err("power")}
                    </label>
                    <label class="field">
                        <span class="field-label">"Stabilité"</span>
                        <input class="input" type="number" min="-50" max="50" prop:value=move || rule.with(|r| r.stability.to_string())
                            on:change=signed(|r, v| r.stability = v) />
                        {err("stability")}
                    </label>
                </div>
                <div class="form-actions">
                    <label class="choice">
                        <input type="checkbox" prop:checked=move || rule.with(|r| r.enabled)
                            on:change=move |ev| rule.update(|r| r.enabled = event_target_checked(&ev)) />
                        <span>"En service"</span>
                    </label>
                    <button type="button" class="button button-small" on:click=move |_| custom.update(|c| c.retain(|(k, _)| *k != key))>
                        "Retirer"
                    </button>
                </div>
            </li>
        }
    };

    let last = state.last_tick.map(|t| js::format_date(&t.to_rfc3339()));

    view! {
        <form class="panel form simulation-editor" on:submit=submit novalidate>
            <div class="panel-heading">
                <h2>"Simulation du monde"</h2>
                <button type="button" class="button button-small" on:click=move |_| on_close()>"Fermer"</button>
            </div>
            <p class="muted">
                "À chaque tour, la simulation regarde l'état du monde (relations, puissance, "
                "stabilité, dirigeants) et propose des événements selon les règles ci-dessous. "
                "Elle n'invente pas de faction ni de lieu : elle fait vivre ceux que vous avez créés."
            </p>
            <p class="field-hint">
                {simulation_summary(&state)}
                {last.map(|l| format!(" · dernier tour : {l}"))}
            </p>
            <label class="choice">
                <input type="checkbox" bind:checked=enabled />
                <span>"Simulation en service"</span>
            </label>
            <label class="choice">
                <input type="checkbox" bind:checked=paused />
                <span>"Suspendue : plus de tour automatique (vous pouvez toujours en jouer un)"</span>
            </label>
            <label class="choice">
                <input type="checkbox" bind:checked=auto_apply />
                <span>"Appliquer les événements sans attendre ma validation"</span>
            </label>
            <div class="custom-rule-numbers">
                <label class="field">
                    <span class="field-label">"Heures entre deux tours"</span>
                    <input class="input" type="number" min="0" name="interval_hours" bind:value=interval />
                    <span class="field-hint">"0 : seulement quand vous le demandez."</span>
                    {move || error_text("interval_hours".into()).map(|m| view! { <span class="field-error">{m}</span> })}
                </label>
                <label class="field">
                    <span class="field-label">"Événements par tour, au plus"</span>
                    <input class="input" type="number" min="1" name="per_tick" bind:value=per_tick />
                    {move || error_text("per_tick".into()).map(|m| view! { <span class="field-error">{m}</span> })}
                </label>
                <label class="field">
                    <span class="field-label">"En attente, au plus"</span>
                    <input class="input" type="number" min="1" name="max_pending" bind:value=max_pending />
                    <span class="field-hint">"Au-delà, plus de tour tant que vous n'avez pas décidé."</span>
                    {move || error_text("max_pending".into()).map(|m| view! { <span class="field-error">{m}</span> })}
                </label>
            </div>

            <details class="advanced">
                <summary>"Règles"</summary>
                <p class="field-hint">"Chance, à chaque tour, pour chaque cas où la règle s'applique."</p>
                <table class="rule-table">
                    <tbody>{rule_rows}</tbody>
                </table>
            </details>

            <fieldset class="item-fieldset">
                <legend>"Événements personnalisés"</legend>
                <p class="field-hint">
                    "À chaque tour, chacun a sa chance de toucher une faction tirée au sort. "
                    "« {faction} » dans le titre ou le récit est remplacé par son nom."
                </p>
                <ul class="custom-rules">
                    <For
                        each=move || custom.get()
                        key=|(key, _)| *key
                        children=move |(key, rule)| custom_row(key, rule)
                    />
                </ul>
                {move || error_text("custom".into()).map(|m| view! { <span class="field-error">{m}</span> })}
                <button type="button" class="button button-small" on:click=move |_| {
                    let key = next_key.get_value();
                    next_key.set_value(key + 1);
                    custom.update(|c| c.push((key, RwSignal::new(CustomRule {
                        title: String::new(),
                        kind: EventKind::Other,
                        description: String::new(),
                        target: None,
                        chance: 10,
                        power: 0,
                        stability: 0,
                        enabled: true,
                    }))));
                }>
                    "Ajouter un événement personnalisé"
                </button>
            </fieldset>

            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary" disabled=move || busy.get() || !dirty.get()>
                    "Enregistrer"
                </button>
                <button type="button" class="button" disabled=move || busy.get() on:click=tick>
                    "Jouer un tour maintenant"
                </button>
            </div>
            <Show when=move || dirty.get()>
                <p class="field-hint">"Un tour joué maintenant suit les réglages enregistrés."</p>
            </Show>
        </form>
    }
}

/// Ce qui touche un lieu, sur sa fiche : son maître, les personnages qui s'y
/// trouvent, les événements qui le concernent.
#[component]
pub(crate) fn LocationLinks(campaign: CampaignId, location: LocationId) -> impl IntoView {
    let society = RwSignal::new(None::<SocietyView>);
    let events = RwSignal::new(Vec::<WorldEvent>::new());
    spawn_local(async move {
        if let Ok(view) = api::get::<SocietyView>(&routes::campaign_society(campaign)).await {
            let _ = society.try_set(Some(view));
        }
        if let Ok(view) = api::get::<ChronicleView>(&routes::campaign_events(campaign)).await {
            let _ = events.try_set(
                view.events
                    .into_iter()
                    .filter(|e| e.locations.contains(&location))
                    .collect(),
            );
        }
    });
    let content = move || {
        let view = society.get()?;
        let master = view
            .factions
            .iter()
            .find(|f| f.territory.contains(&location))
            .map(|f| f.name.clone());
        let present: Vec<String> = view
            .characters
            .iter()
            .filter(|c| !c.template && c.location == Some(location))
            .map(|c| format!("{} ({})", c.name, c.kind.label().to_lowercase()))
            .collect();
        let events = events.get();
        Some(view! {
            <dl class="location-links">
                <dt>"Maître des lieux"</dt>
                <dd>{master.unwrap_or_else(|| "Aucune faction (onglet Factions, « territoire »)".into())}</dd>
                <dt>"Personnages présents"</dt>
                <dd>{if present.is_empty() { "Personne".to_owned() } else { present.join(", ") }}</dd>
                <dt>"Événements"</dt>
                <dd>
                    {if events.is_empty() {
                        view! { "Aucun" }.into_any()
                    } else {
                        view! {
                            <ul class="plain-list">
                                {events
                                    .iter()
                                    .take(10)
                                    .map(|e| view! {
                                        <li>{e.title.clone()} <span class="muted">{format!(" — {}", e.status.label().to_lowercase())}</span></li>
                                    })
                                    .collect_view()}
                            </ul>
                        }
                        .into_any()
                    }}
                </dd>
            </dl>
        })
    };
    view! {
        <section class="panel">
            <h3>"Dans ce lieu"</h3>
            {content}
        </section>
    }
}
