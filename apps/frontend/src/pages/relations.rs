//! Relations entre factions et liens entre personnages, côté MJ : résumé
//! (alliances, rivalités, conflits), graphe filtrable, saisie.

use std::collections::{HashMap, HashSet};

use jdr_core::society::{BOND_INTENSITY_MAX, Stance, intensity_label, stances};
use jdr_core::{
    Bond, BondDraft, BondId, BondKind, BondSecrecy, CampaignId, CharacterId, FactionId,
    FactionRelationChange, FieldError, RelationTerms, Secrecy, Standing,
};
use jdr_shared::{Empty, SocietyView, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::{self, ClientError};
use crate::auth::use_auth;
use crate::components::{ErrorNotice, Loading};
use crate::graph::{Edge, layout};
use crate::pages::factions::SocietyData;

const WIDTH: f64 = 800.0;
const HEIGHT: f64 = 520.0;

/// Ce que montre le graphe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Factions,
    Characters,
}

/// Ce qu'affiche la colonne de droite.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Nothing,
    /// Relation entre deux factions (nouvelle si elles n'en ont pas).
    Relation(Option<FactionId>, Option<FactionId>),
    Bond(Option<BondId>),
}

/// Attraction d'une relation dans le graphe.
fn standing_weight(standing: Standing) -> f64 {
    match standing.stance() {
        Stance::Alliance => 1.0,
        Stance::Friendship => 0.7,
        Stance::Neutrality => 0.35,
        Stance::Rivalry => 0.15,
        Stance::Conflict => 0.05,
    }
}

fn bond_class(kind: BondKind) -> &'static str {
    match kind.warmth() {
        Some(true) => "bond-warm",
        Some(false) => "bond-hostile",
        None => "bond-neutral",
    }
}

/// Onglet « Relations » de la campagne, côté MJ.
#[component]
pub fn RelationsPanel(campaign: CampaignId, #[prop(into)] active: Signal<bool>) -> impl IntoView {
    let data = SocietyData::new();
    let mode = RwSignal::new(Mode::Factions);
    let shown = RwSignal::new(Stance::ALL.into_iter().collect::<HashSet<_>>());
    let side = RwSignal::new(Side::Nothing);
    let focus = RwSignal::new(None::<FactionId>);
    let revision = RwSignal::new(0u32);
    Effect::new(move |_| {
        if active.get() {
            data.load(campaign);
        }
    });
    let saved = move |view: SocietyView| {
        data.view.set(Some(view));
        revision.update(|r| *r += 1);
    };

    let summary = Memo::new(move |_| {
        data.view.with(|v| {
            v.as_ref()
                .map(|v| stances(&v.relations))
                .unwrap_or_default()
        })
    });

    view! {
        <div class="relations-layout">
            <div class="relations-main">
                <div class="panel">
                    <div class="panel-title">
                        <h2>"Vue d'ensemble"</h2>
                        <div class="form-actions">
                            <button
                                type="button"
                                class="button button-small button-primary"
                                on:click=move |_| side.set(Side::Relation(None, None))
                            >
                                "Nouvelle relation"
                            </button>
                            <button
                                type="button"
                                class="button button-small"
                                on:click=move |_| side.set(Side::Bond(None))
                            >
                                "Nouveau lien"
                            </button>
                        </div>
                    </div>
                    {move || data.failure.get().map(|error| view! { <ErrorNotice error=error /> })}
                    <div class="stance-summary">
                        {move || Stance::ALL
                            .into_iter()
                            .map(|stance| {
                                let pairs = summary.with(|s| s.get(&stance).cloned().unwrap_or_default());
                                let count = pairs.len();
                                view! {
                                    <div class=format!("stance-box stance-{}", stance.code())>
                                        <label class="choice">
                                            <input
                                                type="checkbox"
                                                prop:checked=move || shown.with(|s| s.contains(&stance))
                                                on:change=move |ev| {
                                                    let on = event_target_checked(&ev);
                                                    shown.update(|s| {
                                                        if on { s.insert(stance); } else { s.remove(&stance); }
                                                    });
                                                }
                                            />
                                            <span>{stance.plural()} " (" {count} ")"</span>
                                        </label>
                                        <ul class="stance-pairs">
                                            {pairs
                                                .into_iter()
                                                .map(|(a, b)| view! {
                                                    <li>
                                                        <button
                                                            type="button"
                                                            class="link-button"
                                                            on:click=move |_| side.set(Side::Relation(Some(a), Some(b)))
                                                        >
                                                            {data.faction_name(a)} " – " {data.faction_name(b)}
                                                        </button>
                                                    </li>
                                                })
                                                .collect_view()}
                                        </ul>
                                    </div>
                                }
                            })
                            .collect_view()}
                    </div>
                </div>

                <div class="panel">
                    <div class="panel-title">
                        <h2>"Graphe"</h2>
                        <div class="segmented" role="group" aria-label="Contenu du graphe">
                            <button
                                type="button"
                                class="button button-small"
                                class:button-primary=move || mode.get() == Mode::Factions
                                on:click=move |_| mode.set(Mode::Factions)
                            >
                                "Factions"
                            </button>
                            <button
                                type="button"
                                class="button button-small"
                                class:button-primary=move || mode.get() == Mode::Characters
                                on:click=move |_| mode.set(Mode::Characters)
                            >
                                "Personnages"
                            </button>
                        </div>
                    </div>
                    {move || match (data.view.get(), mode.get()) {
                        (None, _) => view! { <Loading /> }.into_any(),
                        (Some(view), Mode::Factions) => view! {
                            <FactionGraph view=view shown=shown focus=focus side=side />
                        }
                        .into_any(),
                        (Some(view), Mode::Characters) => view! {
                            <BondGraph view=view side=side />
                        }
                        .into_any(),
                    }}
                    <p class="field-hint">
                        "Trait plein : relation publique ; tirets : secrète ; pointillés : connue "
                        "de vous seul. Cliquez une faction pour la mettre en avant, un trait pour "
                        "modifier la relation."
                    </p>
                </div>

                <BondList data=data side=side />
            </div>

            <aside class="relations-side">
                {move || {
                    revision.track();
                    match side.get() {
                        Side::Nothing => view! {
                            <div class="panel">
                                <p class="muted">
                                    "Choisissez une relation dans le résumé ou le graphe, ou créez "
                                    "une relation entre factions ou un lien entre personnages."
                                </p>
                            </div>
                        }
                        .into_any(),
                        Side::Relation(a, b) => view! {
                            <RelationEditor
                                campaign=campaign
                                data=data
                                a=a
                                b=b
                                on_saved=saved
                                on_close=move || side.set(Side::Nothing)
                            />
                        }
                        .into_any(),
                        Side::Bond(bond) => {
                            let existing = bond.and_then(|id| {
                                data.view.with_untracked(|v| {
                                    v.as_ref().and_then(|v| v.bonds.iter().find(|b| b.id == id).cloned())
                                })
                            });
                            view! {
                                <BondEditor
                                    campaign=campaign
                                    data=data
                                    bond=existing
                                    on_saved=move |view| {
                                        saved(view);
                                        side.set(Side::Nothing);
                                    }
                                    on_close=move || side.set(Side::Nothing)
                                />
                            }
                            .into_any()
                        }
                    }
                }}
            </aside>
        </div>
    }
}

/// Graphe des factions et de leurs relations.
#[component]
fn FactionGraph(
    view: SocietyView,
    shown: RwSignal<HashSet<Stance>>,
    focus: RwSignal<Option<FactionId>>,
    side: RwSignal<Side>,
) -> impl IntoView {
    if view.factions.is_empty() {
        return view! { <p class="muted">"Créez des factions pour voir leur graphe."</p> }
            .into_any();
    }
    let index: HashMap<FactionId, usize> = view
        .factions
        .iter()
        .enumerate()
        .map(|(i, f)| (f.id, i))
        .collect();
    let edges: Vec<Edge> = view
        .relations
        .iter()
        .filter_map(|r| {
            Some(Edge {
                a: *index.get(&r.a)?,
                b: *index.get(&r.b)?,
                weight: standing_weight(r.terms.standing),
            })
        })
        .collect();
    let positions = layout(view.factions.len(), &edges, WIDTH, HEIGHT, 60.0);
    let lines = view
        .relations
        .iter()
        .filter_map(|r| {
            let (pa, pb) = (positions[*index.get(&r.a)?], positions[*index.get(&r.b)?]);
            Some((r.a, r.b, r.terms.standing, r.terms.secrecy, pa, pb))
        })
        .map(|(a, b, standing, secrecy, pa, pb)| {
            let stance = standing.stance();
            let dash = match secrecy {
                Secrecy::Public => "",
                Secrecy::Secret => "8 6",
                Secrecy::GmOnly => "2 6",
            };
            view! {
                <g
                    class=format!("graph-edge stance-{}", stance.code())
                    class:dimmed=move || focus.get().is_some_and(|f| f != a && f != b)
                    style:display=move || if shown.with(|s| s.contains(&stance)) { "" } else { "none" }
                    on:click=move |_| side.set(Side::Relation(Some(a), Some(b)))
                >
                    <title>{standing.label()}</title>
                    <line class="graph-hit" x1=pa.0 y1=pa.1 x2=pb.0 y2=pb.1 />
                    <line class="graph-line" x1=pa.0 y1=pa.1 x2=pb.0 y2=pb.1 stroke-dasharray=dash />
                </g>
            }
        })
        .collect_view();
    let nodes = view
        .factions
        .iter()
        .zip(&positions)
        .map(|(faction, &(x, y))| {
            let id = faction.id;
            let radius = 14.0 + f64::from(faction.power) / 100.0 * 14.0;
            view! {
                <g
                    class="graph-node"
                    class:selected=move || focus.get() == Some(id)
                    class:dimmed=move || focus.get().is_some_and(|f| f != id)
                    on:click=move |_| focus.update(|f| *f = if *f == Some(id) { None } else { Some(id) })
                >
                    <circle cx=x cy=y r=radius />
                    <text x=x y=y + radius + 16.0 text-anchor="middle">{faction.name.clone()}</text>
                </g>
            }
        })
        .collect_view();
    view! {
        <svg class="graph" viewBox=format!("0 0 {WIDTH} {HEIGHT}") role="img" aria-label="Graphe des relations entre factions">
            {lines}
            {nodes}
        </svg>
    }
    .into_any()
}

/// Graphe des personnages qui ont des liens.
#[component]
fn BondGraph(view: SocietyView, side: RwSignal<Side>) -> impl IntoView {
    let involved: HashSet<CharacterId> = view
        .bonds
        .iter()
        .flat_map(|b| [b.draft.from, b.draft.to])
        .collect();
    let people: Vec<_> = view
        .characters
        .iter()
        .filter(|c| involved.contains(&c.id))
        .collect();
    if people.is_empty() {
        return view! { <p class="muted">"Aucun lien entre personnages pour l'instant."</p> }
            .into_any();
    }
    let index: HashMap<CharacterId, usize> =
        people.iter().enumerate().map(|(i, c)| (c.id, i)).collect();
    let edges: Vec<Edge> = view
        .bonds
        .iter()
        .filter_map(|b| {
            Some(Edge {
                a: *index.get(&b.draft.from)?,
                b: *index.get(&b.draft.to)?,
                weight: match b.draft.kind.warmth() {
                    Some(true) => 0.8,
                    None => 0.4,
                    Some(false) => 0.15,
                },
            })
        })
        .collect();
    let positions = layout(people.len(), &edges, WIDTH, HEIGHT, 60.0);
    let lines = view
        .bonds
        .iter()
        .filter_map(|b| {
            let (pa, pb) = (
                positions[*index.get(&b.draft.from)?],
                positions[*index.get(&b.draft.to)?],
            );
            // Flèche arrêtée avant le cercle d'arrivée.
            let (dx, dy) = (pb.0 - pa.0, pb.1 - pa.1);
            let length = (dx * dx + dy * dy).sqrt().max(1.0);
            let end = (pb.0 - dx / length * 18.0, pb.1 - dy / length * 18.0);
            Some((b.id, b.draft.kind, b.draft.intensity, b.draft.secrecy, pa, end))
        })
        .map(|(id, kind, intensity, secrecy, pa, pb)| {
            let dash = match secrecy {
                BondSecrecy::Public => "",
                BondSecrecy::Private => "8 6",
                BondSecrecy::GmOnly => "2 6",
            };
            view! {
                <g class=format!("graph-edge {}", bond_class(kind)) on:click=move |_| side.set(Side::Bond(Some(id)))>
                    <title>{format!("{} ({})", kind.label(), intensity_label(intensity))}</title>
                    <line class="graph-hit" x1=pa.0 y1=pa.1 x2=pb.0 y2=pb.1 />
                    <line
                        class="graph-line"
                        x1=pa.0 y1=pa.1 x2=pb.0 y2=pb.1
                        stroke-width=1.0 + f64::from(intensity) * 0.6
                        stroke-dasharray=dash
                        marker-end="url(#graph-arrow)"
                    />
                </g>
            }
        })
        .collect_view();
    let nodes = people
        .iter()
        .zip(&positions)
        .map(|(person, &(x, y))| {
            view! {
                <g class=format!("graph-node kind-{}", person.kind.group().code())>
                    <circle cx=x cy=y r=16 />
                    <text x=x y=y + 32.0 text-anchor="middle">{person.name.clone()}</text>
                </g>
            }
        })
        .collect_view();
    view! {
        <svg class="graph" viewBox=format!("0 0 {WIDTH} {HEIGHT}") role="img" aria-label="Graphe des liens entre personnages">
            <defs>
                <marker id="graph-arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
                    <path d="M 0 0 L 10 5 L 0 10 z" class="graph-arrow" />
                </marker>
            </defs>
            {lines}
            {nodes}
        </svg>
    }
    .into_any()
}

/// Liste des liens entre personnages.
#[component]
fn BondList(data: SocietyData, side: RwSignal<Side>) -> impl IntoView {
    view! {
        <div class="panel">
            <h2>"Liens entre personnages"</h2>
            {move || data.view.with(|v| {
                let Some(v) = v else { return view! { <Loading /> }.into_any() };
                if v.bonds.is_empty() {
                    return view! {
                        <p class="muted">
                            "Amitiés, haines, dettes, loyautés… Un lien va d'un personnage vers un "
                            "autre ; la réciproque est un second lien."
                        </p>
                    }
                    .into_any();
                }
                let names: HashMap<CharacterId, String> =
                    v.characters.iter().map(|c| (c.id, c.name.clone())).collect();
                let name = move |id: &CharacterId| names.get(id).cloned().unwrap_or_else(|| "?".into());
                view! {
                    <ul class="bond-list">
                        {v.bonds
                            .iter()
                            .map(|bond| {
                                let id = bond.id;
                                let d = &bond.draft;
                                view! {
                                    <li>
                                        <button type="button" class="bond-item" on:click=move |_| side.set(Side::Bond(Some(id)))>
                                            <span class=format!("bond-kind {}", bond_class(d.kind))>{d.kind.label()}</span>
                                            <span>{name(&d.from)} " → " {name(&d.to)}</span>
                                            <span class="roster-meta">
                                                {intensity_label(d.intensity)} " · " {d.secrecy.label().to_lowercase()}
                                            </span>
                                        </button>
                                    </li>
                                }
                            })
                            .collect_view()}
                    </ul>
                }
                .into_any()
            })}
        </div>
    }
}

/// Erreur d'un champ.
fn field_message(
    errors: RwSignal<Vec<FieldError>>,
    field: &'static str,
) -> impl Fn() -> Option<AnyView> + Copy {
    move || {
        errors.with(|list| {
            list.iter()
                .find(|e| e.field == field)
                .map(|e| view! { <span class="field-error">{e.message.clone()}</span> }.into_any())
        })
    }
}

/// Liste déroulante de factions.
#[component]
fn FactionSelect(
    data: SocietyData,
    value: RwSignal<Option<FactionId>>,
    name: &'static str,
) -> impl IntoView {
    view! {
        <select class="input" name=name on:change=move |ev| value.set(event_target_value(&ev).parse().ok())>
            <option value="" selected=move || value.get().is_none()>"Choisir…"</option>
            {move || data.view.with(|v| {
                v.as_ref()
                    .map(|v| {
                        v.factions
                            .iter()
                            .map(|f| {
                                let id = f.id;
                                view! { <option value=id.to_string() selected=move || value.get() == Some(id)>{f.name.clone()}</option> }
                            })
                            .collect_view()
                    })
            })}
        </select>
    }
}

#[component]
fn StandingSelect(
    value: RwSignal<Option<Standing>>,
    name: &'static str,
    /// Libellé de l'absence de valeur ; `None` : une valeur est obligatoire.
    none: Option<&'static str>,
) -> impl IntoView {
    view! {
        <select class="input" name=name on:change=move |ev| value.set(Standing::from_code(&event_target_value(&ev)))>
            {none.map(|label| view! { <option value="" selected=move || value.get().is_none()>{label}</option> })}
            {Standing::ALL
                .into_iter()
                .map(|s| view! { <option value=s.code() selected=move || value.get() == Some(s)>{s.label()}</option> })
                .collect_view()}
        </select>
    }
}

/// Saisie de la relation entre deux factions.
#[component]
fn RelationEditor(
    campaign: CampaignId,
    data: SocietyData,
    a: Option<FactionId>,
    b: Option<FactionId>,
    on_saved: impl Fn(SocietyView) + Copy + Send + Sync + 'static,
    on_close: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let first = RwSignal::new(a);
    let second = RwSignal::new(b);
    let standing = RwSignal::new(Some(Standing::Neutral));
    let official = RwSignal::new(None::<Standing>);
    let value = RwSignal::new(String::new());
    let secrecy = RwSignal::new(Secrecy::Public);
    let known_by = RwSignal::new(Vec::<CharacterId>::new());
    let note = RwSignal::new(String::new());
    let exists = RwSignal::new(false);
    let field_errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);

    // Charge la relation existante quand la paire change.
    Effect::new(move |_| {
        let (Some(a), Some(b)) = (first.get(), second.get()) else {
            exists.set(false);
            return;
        };
        let terms = data.view.with_untracked(|v| {
            v.as_ref().and_then(|v| {
                v.relations
                    .iter()
                    .find(|r| (r.a == a && r.b == b) || (r.a == b && r.b == a))
                    .map(|r| r.terms.clone())
            })
        });
        exists.set(terms.is_some());
        let terms = terms.unwrap_or_else(|| RelationTerms::new(Standing::Neutral));
        standing.set(Some(terms.standing));
        official.set(terms.official);
        value.set(terms.value.map(|v| v.to_string()).unwrap_or_default());
        secrecy.set(terms.secrecy);
        known_by.set(terms.known_by);
        note.set(terms.note);
    });

    let send = move |terms: Option<RelationTerms>| {
        let (Some(a), Some(b)) = (first.get_untracked(), second.get_untracked()) else {
            field_errors.set(vec![FieldError {
                field: "b".into(),
                message: "Choisissez les deux factions.".into(),
            }]);
            return;
        };
        let change = match (FactionRelationChange { a, b, terms }).normalized() {
            Ok(change) => change,
            Err(errors) => {
                field_errors.set(errors.fields);
                return;
            }
        };
        field_errors.set(vec![]);
        failure.set(None);
        busy.set(true);
        spawn_local(async move {
            match api::put::<_, SocietyView>(&routes::campaign_faction_relations(campaign), &change)
                .await
            {
                Ok(view) => {
                    exists.set(change.terms.is_some());
                    on_saved(view);
                }
                Err(error) => {
                    auth.handle(&error);
                    field_errors.set(error.fields.clone());
                    if error.fields.is_empty() {
                        failure.set(Some(error));
                    }
                }
            }
            busy.set(false);
        });
    };

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        let raw = value.get_untracked();
        let parsed = if raw.trim().is_empty() {
            None
        } else {
            match raw.trim().parse::<i32>() {
                Ok(v) => Some(v),
                Err(_) => {
                    field_errors.set(vec![FieldError {
                        field: "value".into(),
                        message: "Un nombre entier, de −100 à 100.".into(),
                    }]);
                    return;
                }
            }
        };
        send(Some(RelationTerms {
            standing: standing.get_untracked().unwrap_or(Standing::Neutral),
            official: official.get_untracked(),
            value: parsed,
            secrecy: secrecy.get_untracked(),
            known_by: known_by.get_untracked(),
            note: note.get_untracked(),
        }));
    };

    view! {
        <form class="panel form" on:submit=submit novalidate>
            <h2>{move || if exists.get() { "Relation" } else { "Nouvelle relation" }}</h2>
            <label class="field">
                <span class="field-label">"Faction"</span>
                <FactionSelect data=data value=first name="a" />
            </label>
            <label class="field">
                <span class="field-label">"et la faction"</span>
                <FactionSelect data=data value=second name="b" />
                {field_message(field_errors, "b")}
            </label>
            <label class="field">
                <span class="field-label">"Relation réelle"</span>
                <StandingSelect value=standing name="standing" none=None />
            </label>
            <label class="field">
                <span class="field-label">"Façade officielle"</span>
                <StandingSelect value=official name="official" none=Some("Pas de façade : la vérité est affichée") />
                <span class="field-hint">"Ce qu'en croit le public : « officiellement neutres, secrètement en guerre »."</span>
            </label>
            <label class="field">
                <span class="field-label">"Valeur interne (facultative)"</span>
                <input class="input" name="value" inputmode="numeric" placeholder="de −100 à 100" bind:value=value />
                {field_message(field_errors, "value")}
            </label>
            <label class="field">
                <span class="field-label">"Qui la connaît"</span>
                <select class="input" name="secrecy" on:change=move |ev| {
                    if let Some(s) = Secrecy::from_code(&event_target_value(&ev)) { secrecy.set(s); }
                }>
                    {Secrecy::ALL
                        .into_iter()
                        .map(|s| view! { <option value=s.code() selected=move || secrecy.get() == s>{s.label()}</option> })
                        .collect_view()}
                </select>
                <span class="field-hint">
                    "Publique : tous les joueurs la voient (la façade s'il y en a une). Secrète : "
                    "seuls ceux dont un personnage la connaît. Les personnages ci-dessous voient "
                    "la vérité."
                </span>
            </label>
            <fieldset class="item-fieldset">
                <legend>"Personnages qui connaissent la vérité"</legend>
                <ul class="chips">
                    {move || known_by
                        .get()
                        .into_iter()
                        .map(|c| view! {
                            <li class="chip chip-removable">
                                {data.character_name(c)}
                                <button type="button" class="chip-remove" aria-label="Retirer"
                                    on:click=move |_| known_by.update(|list| list.retain(|x| *x != c))>"×"</button>
                            </li>
                        })
                        .collect_view()}
                </ul>
                <select class="input" name="add_known" prop:value="" on:change=move |ev| {
                    if let Ok(c) = event_target_value(&ev).parse::<CharacterId>() {
                        known_by.update(|list| if !list.contains(&c) { list.push(c) });
                    }
                }>
                    <option value="">"Ajouter un personnage…"</option>
                    {move || {
                        let taken: HashSet<CharacterId> = known_by.with(|l| l.iter().copied().collect());
                        data.living_characters()
                            .into_iter()
                            .filter(|(c, _)| !taken.contains(c))
                            .map(|(c, label)| view! { <option value=c.to_string()>{label}</option> })
                            .collect_view()
                    }}
                </select>
                {field_message(field_errors, "known_by")}
            </fieldset>
            <label class="field">
                <span class="field-label">"Note"</span>
                <textarea class="input" name="note" rows="3" prop:value=move || note.get()
                    on:input=move |ev| note.set(event_target_value(&ev))></textarea>
                {field_message(field_errors, "note")}
            </label>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary" disabled=move || busy.get()>"Enregistrer"</button>
                <Show when=move || exists.get()>
                    <button type="button" class="button button-danger" disabled=move || busy.get()
                        on:click=move |_| send(None)>"Retirer la relation"</button>
                </Show>
                <button type="button" class="button" on:click=move |_| on_close()>"Fermer"</button>
            </div>
        </form>
    }
}

/// Saisie d'un lien entre personnages.
#[component]
fn BondEditor(
    campaign: CampaignId,
    data: SocietyData,
    bond: Option<Bond>,
    on_saved: impl Fn(SocietyView) + Copy + Send + Sync + 'static,
    on_close: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let id = bond.as_ref().map(|b| b.id);
    let initial = bond.map(|b| b.draft);
    let from = RwSignal::new(initial.as_ref().map(|d| d.from));
    let to = RwSignal::new(initial.as_ref().map(|d| d.to));
    let kind = RwSignal::new(initial.as_ref().map_or(BondKind::Friendship, |d| d.kind));
    let intensity = RwSignal::new(initial.as_ref().map_or(3, |d| d.intensity));
    let secrecy = RwSignal::new(initial.as_ref().map_or(BondSecrecy::Public, |d| d.secrecy));
    let note = RwSignal::new(initial.as_ref().map(|d| d.note.clone()).unwrap_or_default());
    let field_errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);

    let fail = move |error: ClientError| {
        auth.handle(&error);
        field_errors.set(error.fields.clone());
        if error.fields.is_empty() {
            failure.set(Some(error));
        }
    };

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        let (Some(a), Some(b)) = (from.get_untracked(), to.get_untracked()) else {
            field_errors.set(vec![FieldError {
                field: "to".into(),
                message: "Choisissez les deux personnages.".into(),
            }]);
            return;
        };
        let draft = BondDraft {
            from: a,
            to: b,
            kind: kind.get_untracked(),
            intensity: intensity.get_untracked(),
            secrecy: secrecy.get_untracked(),
            note: note.get_untracked(),
        };
        let draft = match draft.normalized() {
            Ok(d) => d,
            Err(errors) => {
                field_errors.set(errors.fields);
                return;
            }
        };
        field_errors.set(vec![]);
        failure.set(None);
        busy.set(true);
        spawn_local(async move {
            let result = match id {
                Some(id) => {
                    api::put::<_, SocietyView>(&routes::campaign_bond(campaign, id), &draft).await
                }
                None => {
                    api::post::<_, SocietyView>(&routes::campaign_bonds(campaign), &draft).await
                }
            };
            busy.set(false);
            match result {
                Ok(view) => on_saved(view),
                Err(error) => fail(error),
            }
        });
    };
    let delete = move |_| {
        let Some(id) = id else { return };
        busy.set(true);
        spawn_local(async move {
            match api::delete_returning::<_, SocietyView>(
                &routes::campaign_bond(campaign, id),
                &Empty {},
            )
            .await
            {
                Ok(view) => on_saved(view),
                Err(error) => {
                    busy.set(false);
                    fail(error);
                }
            }
        });
    };

    let person_select = move |value: RwSignal<Option<CharacterId>>, name: &'static str| {
        view! {
            <select class="input" name=name on:change=move |ev| value.set(event_target_value(&ev).parse().ok())>
                <option value="" selected=move || value.get().is_none()>"Choisir…"</option>
                {move || data.living_characters()
                    .into_iter()
                    .map(|(c, label)| view! { <option value=c.to_string() selected=move || value.get() == Some(c)>{label}</option> })
                    .collect_view()}
            </select>
        }
    };

    view! {
        <form class="panel form" on:submit=submit novalidate>
            <h2>{if id.is_some() { "Lien" } else { "Nouveau lien" }}</h2>
            <label class="field">
                <span class="field-label">"De"</span>
                {person_select(from, "from")}
                {field_message(field_errors, "from")}
            </label>
            <label class="field">
                <span class="field-label">"Genre"</span>
                <select class="input" name="kind" on:change=move |ev| {
                    if let Some(k) = BondKind::from_code(&event_target_value(&ev)) { kind.set(k); }
                }>
                    {BondKind::ALL
                        .into_iter()
                        .map(|k| view! { <option value=k.code() selected=move || kind.get() == k>{k.label()}</option> })
                        .collect_view()}
                </select>
            </label>
            <label class="field">
                <span class="field-label">"Envers"</span>
                {person_select(to, "to")}
                {field_message(field_errors, "to")}
            </label>
            <label class="field">
                <span class="field-label">
                    "Intensité : " <strong>{move || intensity_label(intensity.get())}</strong>
                </span>
                <input type="range" class="gauge-input" name="intensity" min="1" max=BOND_INTENSITY_MAX.to_string() step="1"
                    prop:value=move || intensity.get().to_string()
                    on:input=move |ev| { if let Ok(v) = event_target_value(&ev).parse::<u8>() { intensity.set(v); } } />
                {field_message(field_errors, "intensity")}
            </label>
            <label class="field">
                <span class="field-label">"Qui le connaît"</span>
                <select class="input" name="secrecy" on:change=move |ev| {
                    if let Some(s) = BondSecrecy::from_code(&event_target_value(&ev)) { secrecy.set(s); }
                }>
                    {BondSecrecy::ALL
                        .into_iter()
                        .map(|s| view! { <option value=s.code() selected=move || secrecy.get() == s>{s.label()}</option> })
                        .collect_view()}
                </select>
                <span class="field-hint">
                    "Connu de tous : les joueurs qui connaissent les deux personnages. Connu des "
                    "intéressés : les joueurs de l'un des deux."
                </span>
            </label>
            <label class="field">
                <span class="field-label">"Note"</span>
                <textarea class="input" name="note" rows="3" prop:value=move || note.get()
                    on:input=move |ev| note.set(event_target_value(&ev))></textarea>
                {field_message(field_errors, "note")}
            </label>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary" disabled=move || busy.get()>"Enregistrer"</button>
                {id.map(|_| view! {
                    <button type="button" class="button button-danger" disabled=move || busy.get() on:click=delete>"Supprimer"</button>
                })}
                <button type="button" class="button" on:click=move |_| on_close()>"Fermer"</button>
            </div>
        </form>
    }
}
