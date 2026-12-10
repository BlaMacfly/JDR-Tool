//! Éditeur de conditions du moteur de règles, pour un MJ qui n'est pas
//! développeur : une liste de tests (« Force : Expert ou mieux », « niveau 5
//! ou plus », « n'est pas Empoisonné »…), tous exigés ou un seul au choix.
//!
//! Une condition plus élaborée (groupes imbriqués, venue d'un import) est
//! montrée en français et peut être remplacée par une condition simple.

use jdr_core::rules::{Condition, RuleBook, RuleCondition};
use jdr_core::{RankScaleId, StatSheet};
use leptos::prelude::*;
use uuid::Uuid;

/// Ce que teste une ligne.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TestKind {
    StatRank,
    StatValue,
    Ability,
    School,
    Level,
    Experience,
    Item,
    State,
}

impl TestKind {
    const ALL: [Self; 8] = [
        Self::StatRank,
        Self::StatValue,
        Self::Ability,
        Self::School,
        Self::Level,
        Self::Experience,
        Self::Item,
        Self::State,
    ];

    const fn code(self) -> &'static str {
        match self {
            Self::StatRank => "stat",
            Self::StatValue => "stat_value",
            Self::Ability => "ability",
            Self::School => "school",
            Self::Level => "level",
            Self::Experience => "experience",
            Self::Item => "item",
            Self::State => "state",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::StatRank => "Rang d'une statistique",
            Self::StatValue => "Valeur interne d'une statistique",
            Self::Ability => "Compétence ou capacité",
            Self::School => "École de magie",
            Self::Level => "Niveau",
            Self::Experience => "Expérience",
            Self::Item => "Objet",
            Self::State => "État",
        }
    }

    fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.code() == code)
    }
}

/// Une ligne de l'éditeur. Les identifiants sont gardés en texte (valeur
/// des listes déroulantes), vides tant que rien n'est choisi.
#[derive(Debug, Clone, Copy)]
struct TestRow {
    key: u32,
    kind: RwSignal<TestKind>,
    target: RwSignal<String>,
    rank: RwSignal<String>,
    number: RwSignal<String>,
    /// Équipé (objet), présent (état).
    flag: RwSignal<bool>,
    negate: RwSignal<bool>,
}

impl TestRow {
    fn new(key: u32) -> Self {
        Self {
            key,
            kind: RwSignal::new(TestKind::StatRank),
            target: RwSignal::new(String::new()),
            rank: RwSignal::new(String::new()),
            number: RwSignal::new(String::new()),
            flag: RwSignal::new(true),
            negate: RwSignal::new(false),
        }
    }

    /// La ligne d'un test simple (éventuellement nié) ; `None` pour un
    /// groupe.
    fn of(key: u32, condition: &RuleCondition) -> Option<Self> {
        let row = Self::new(key);
        let test = match condition {
            Condition::Not { condition } => {
                row.negate.set(true);
                condition.as_ref()
            }
            other => other,
        };
        let text = |id: &Uuid| id.to_string();
        match test {
            Condition::Stat { stat, rank } => {
                row.kind.set(TestKind::StatRank);
                row.target.set(text(stat));
                row.rank.set(text(rank));
            }
            Condition::StatValue { stat, value } => {
                row.kind.set(TestKind::StatValue);
                row.target.set(text(stat));
                row.number.set(value.to_string());
            }
            Condition::Ability { ability, rank } => {
                row.kind.set(TestKind::Ability);
                row.target.set(text(ability));
                row.rank.set(rank.as_ref().map(text).unwrap_or_default());
            }
            Condition::School { school, rank } => {
                row.kind.set(TestKind::School);
                row.target.set(text(school));
                row.rank.set(rank.as_ref().map(text).unwrap_or_default());
            }
            Condition::Level { level } => {
                row.kind.set(TestKind::Level);
                row.number.set(level.to_string());
            }
            Condition::Experience { experience } => {
                row.kind.set(TestKind::Experience);
                row.number.set(experience.to_string());
            }
            Condition::Item { item, equipped } => {
                row.kind.set(TestKind::Item);
                row.target.set(text(item));
                row.flag.set(*equipped);
            }
            Condition::State { state, present } => {
                row.kind.set(TestKind::State);
                row.target.set(text(state));
                row.flag.set(*present);
            }
            Condition::All { .. } | Condition::Any { .. } | Condition::Not { .. } => return None,
        }
        Some(row)
    }

    /// Le test saisi ; `None` tant qu'il est incomplet.
    fn condition(&self) -> Option<RuleCondition> {
        let target = || self.target.get().parse::<Uuid>().ok();
        let rank = || self.rank.get().parse::<Uuid>().ok();
        let number = || self.number.get().trim().parse::<u64>().ok();
        let test = match self.kind.get() {
            TestKind::StatRank => Condition::Stat {
                stat: target()?,
                rank: rank()?,
            },
            TestKind::StatValue => Condition::StatValue {
                stat: target()?,
                value: self.number.get().trim().parse().ok()?,
            },
            TestKind::Ability => Condition::Ability {
                ability: target()?,
                rank: rank(),
            },
            TestKind::School => Condition::School {
                school: target()?,
                rank: rank(),
            },
            TestKind::Level => Condition::Level {
                level: u32::try_from(number()?).ok()?,
            },
            TestKind::Experience => Condition::Experience {
                experience: number()?,
            },
            TestKind::Item => Condition::Item {
                item: target()?,
                equipped: self.flag.get(),
            },
            TestKind::State => Condition::State {
                state: target()?,
                present: self.flag.get(),
            },
        };
        Some(if self.negate.get() {
            Condition::Not {
                condition: Box::new(test),
            }
        } else {
            test
        })
    }
}

/// Les rangs d'une échelle, pour une liste déroulante.
fn rank_options(sheet: &StatSheet, scale: Option<RankScaleId>) -> Vec<(String, String)> {
    scale
        .and_then(|id| sheet.scale(id))
        .map(|scale| {
            scale
                .ranks
                .iter()
                .map(|rank| (rank.id.to_string(), rank.name.clone()))
                .collect()
        })
        .unwrap_or_default()
}

/// Éditeur d'une condition. `value` est tenu à jour à chaque saisie : une
/// ligne incomplète n'y figure pas (et le signale).
#[component]
pub fn ConditionEditor(
    /// Ce que la condition peut désigner.
    #[prop(into)]
    book: Signal<RuleBook>,
    value: RwSignal<Option<RuleCondition>>,
    /// Texte quand il n'y a aucun test (« Aucune condition : tout le monde
    /// y a accès. »).
    empty: &'static str,
) -> impl IntoView {
    // Les lignes appartiennent à l'éditeur, pas au bloc qui les a créées.
    let owner = StoredValue::new(Owner::current().expect("un éditeur a un propriétaire"));
    let next_key = StoredValue::new(0u32);
    let key = move || {
        let k = next_key.get_value();
        next_key.set_value(k + 1);
        k
    };
    let any = RwSignal::new(false);
    let rows = RwSignal::new(Vec::<TestRow>::new());
    // Une condition que l'éditeur simple ne sait pas montrer.
    let complex = RwSignal::new(None::<RuleCondition>);

    let load = move |condition: Option<RuleCondition>| {
        owned(owner, || {
            complex.set(None);
            any.set(false);
            let parsed = match &condition {
                None => Some(Vec::new()),
                Some(Condition::All { conditions }) => {
                    conditions.iter().map(|c| TestRow::of(key(), c)).collect()
                }
                Some(Condition::Any { conditions }) => {
                    any.set(true);
                    conditions.iter().map(|c| TestRow::of(key(), c)).collect()
                }
                Some(single) => TestRow::of(key(), single).map(|row| vec![row]),
            };
            match parsed {
                Some(parsed) => rows.set(parsed),
                None => {
                    rows.set(Vec::new());
                    complex.set(condition);
                }
            }
        })
    };
    load(value.get_untracked());

    // La saisie devient la condition.
    Effect::new(move |first: Option<()>| {
        let built: Vec<RuleCondition> =
            rows.with(|rows| rows.iter().filter_map(TestRow::condition).collect());
        let any = any.get();
        if complex.with(Option::is_some) {
            return;
        }
        let condition = match built.len() {
            0 => None,
            1 => built.into_iter().next(),
            _ if any => Some(Condition::Any { conditions: built }),
            _ => Some(Condition::All { conditions: built }),
        };
        // Au premier passage, ne pas réécrire la valeur de départ (une ligne
        // incomplète l'effacerait).
        if first.is_some() {
            value.set(condition);
        }
    });

    let add = move |_| {
        let row = owned(owner, || TestRow::new(key()));
        rows.update(|rows| rows.push(row));
    };
    let describe = move |condition: &RuleCondition| book.with(|b| b.catalog().describe(condition));

    view! {
        <div class="condition-editor">
            {move || complex.get().map(|condition| view! {
                <div class="condition-complex">
                    <p>{format!("Condition : {}.", describe(&condition))}</p>
                    <button
                        type="button"
                        class="button button-small"
                        on:click=move |_| {
                            complex.set(None);
                            value.set(None);
                            rows.set(Vec::new());
                        }
                    >
                        "Remplacer par une condition simple"
                    </button>
                </div>
            })}
            <Show when=move || complex.with(Option::is_none)>
                <Show
                    when=move || !rows.with(Vec::is_empty)
                    fallback=move || view! { <p class="muted condition-empty">{empty}</p> }
                >
                    <Show when=move || rows.with(|r| r.len() > 1)>
                        <label class="field condition-mode">
                            <span class="field-label">"Il faut remplir"</span>
                            <select
                                class="input"
                                on:change=move |ev| any.set(event_target_value(&ev) == "any")
                            >
                                <option value="all" selected=move || !any.get()>"toutes ces conditions"</option>
                                <option value="any" selected=move || any.get()>"au moins une de ces conditions"</option>
                            </select>
                        </label>
                    </Show>
                    <ul class="condition-rows">
                        <For each=move || rows.get() key=|row| row.key let:row>
                            <ConditionRow
                                book=book
                                row=row
                                on_remove=move || rows.update(|rows| rows.retain(|r| r.key != row.key))
                            />
                        </For>
                    </ul>
                    {move || value.with(|v| v.as_ref().map(describe)).map(|text| view! {
                        <p class="condition-summary">{format!("En clair : {text}.")}</p>
                    })}
                </Show>
                <button type="button" class="button button-small" on:click=add>
                    "Ajouter une condition"
                </button>
            </Show>
        </div>
    }
}

#[component]
fn ConditionRow(
    book: Signal<RuleBook>,
    row: TestRow,
    on_remove: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    // Les choix de la liste « quoi », selon le genre de test.
    let targets = Memo::new(move |_| {
        book.with(|book| match row.kind.get() {
            TestKind::StatRank | TestKind::StatValue => book
                .sheet
                .stats
                .iter()
                .map(|s| (s.id.to_string(), s.name.clone()))
                .collect::<Vec<_>>(),
            TestKind::Ability => book
                .abilities
                .iter()
                .map(|a| (a.id.to_string(), a.name.clone()))
                .collect(),
            TestKind::School => book
                .schools
                .iter()
                .map(|s| (s.id.to_string(), s.name.clone()))
                .collect(),
            TestKind::Item => book
                .items
                .iter()
                .map(|i| (i.id.to_string(), i.name.clone()))
                .collect(),
            TestKind::State => book
                .states
                .iter()
                .map(|s| (s.id.to_string(), s.name.clone()))
                .collect(),
            TestKind::Level | TestKind::Experience => Vec::new(),
        })
    });
    // Les rangs de l'échelle de la chose choisie.
    let ranks = Memo::new(move |_| {
        let target = row.target.get().parse::<Uuid>().ok();
        book.with(|book| {
            let scale = target.and_then(|id| match row.kind.get() {
                TestKind::StatRank => book
                    .sheet
                    .stats
                    .iter()
                    .find(|s| s.id.as_uuid() == id)
                    .map(|s| s.scale),
                TestKind::Ability => book
                    .abilities
                    .iter()
                    .find(|a| a.id.as_uuid() == id)
                    .and_then(|a| a.scale),
                TestKind::School => book
                    .schools
                    .iter()
                    .find(|s| s.id.as_uuid() == id)
                    .and_then(|s| s.scale),
                _ => None,
            });
            rank_options(&book.sheet, scale)
        })
    });
    let kind = move || row.kind.get();
    let has_target = move || !matches!(kind(), TestKind::Level | TestKind::Experience);
    let has_rank = move || {
        matches!(
            kind(),
            TestKind::StatRank | TestKind::Ability | TestKind::School
        )
    };
    let has_number = move || {
        matches!(
            kind(),
            TestKind::StatValue | TestKind::Level | TestKind::Experience
        )
    };
    let incomplete = move || row.condition().is_none();

    view! {
        <li class="condition-row" class:incomplete=incomplete>
            <select
                class="input"
                aria-label="Ce qui est testé"
                on:change=move |ev| {
                    if let Some(chosen) = TestKind::from_code(&event_target_value(&ev)) {
                        row.kind.set(chosen);
                        row.target.set(String::new());
                        row.rank.set(String::new());
                    }
                }
            >
                {TestKind::ALL.into_iter().map(|option| view! {
                    <option value=option.code() selected=move || row.kind.get() == option>
                        {option.label()}
                    </option>
                }).collect_view()}
            </select>
            <Show when=has_target>
                <select
                    class="input"
                    aria-label="Laquelle"
                    on:change=move |ev| {
                        row.target.set(event_target_value(&ev));
                        row.rank.set(String::new());
                    }
                >
                    <option value="" selected=move || row.target.with(String::is_empty)>"— choisir —"</option>
                    {move || targets.get().into_iter().map(|(id, name)| {
                        let selected = id.clone();
                        view! {
                            <option value=id selected=move || row.target.get() == selected>{name}</option>
                        }
                    }).collect_view()}
                </select>
            </Show>
            <Show when=has_rank>
                <select
                    class="input"
                    aria-label="Rang minimal"
                    on:change=move |ev| row.rank.set(event_target_value(&ev))
                >
                    <option value="" selected=move || row.rank.with(String::is_empty)>
                        {move || if kind() == TestKind::StatRank { "— rang —" } else { "possédée, quel que soit le rang" }}
                    </option>
                    {move || ranks.get().into_iter().map(|(id, name)| {
                        let selected = id.clone();
                        view! {
                            <option value=id selected=move || row.rank.get() == selected>
                                {format!("{name} ou mieux")}
                            </option>
                        }
                    }).collect_view()}
                </select>
            </Show>
            <Show when=has_number>
                <label class="condition-number">
                    <span>"au moins"</span>
                    <input
                        class="input"
                        inputmode="numeric"
                        aria-label="Valeur minimale"
                        bind:value=row.number
                    />
                </label>
            </Show>
            <Show when=move || kind() == TestKind::Item>
                <label class="choice condition-flag">
                    <input type="checkbox" prop:checked=move || row.flag.get() on:change=move |ev| row.flag.set(event_target_checked(&ev)) />
                    <span>"équipé"</span>
                </label>
            </Show>
            <Show when=move || kind() == TestKind::State>
                <select
                    class="input"
                    aria-label="Présent ou absent"
                    on:change=move |ev| row.flag.set(event_target_value(&ev) == "present")
                >
                    <option value="present" selected=move || row.flag.get()>"le personnage l'a"</option>
                    <option value="absent" selected=move || !row.flag.get()>"le personnage ne l'a pas"</option>
                </select>
            </Show>
            <label class="choice condition-flag">
                <input type="checkbox" prop:checked=move || row.negate.get() on:change=move |ev| row.negate.set(event_target_checked(&ev)) />
                <span>"inverser (« pas »)"</span>
            </label>
            <button type="button" class="button button-small" on:click=move |_| on_remove()>
                "Retirer"
            </button>
            <Show when=incomplete>
                <span class="field-error">"Incomplète : elle n'est pas prise en compte."</span>
            </Show>
        </li>
    }
}

/// Exécute `f` sous `owner`, pour que les signaux créés vivent aussi longtemps
/// que l'éditeur et non que le bloc d'où vient l'événement.
pub(crate) fn owned<T>(owner: StoredValue<Owner>, f: impl FnOnce() -> T) -> T {
    owner.with_value(|owner| owner.with(f))
}
