//! Statistiques qualitatives : l'onglet du MJ (échelles de rangs et
//! statistiques de la campagne), l'évaluation d'un personnage par le MJ, et
//! l'affichage des rangs pour le joueur.

use jdr_core::rules::RuleCondition;
use jdr_core::stats::RANK_SCALES_MAX;
use jdr_core::{
    CampaignId, CharacterId, CharacterStat, FieldError, RankBadge, RankDraft, RankId, RankScale,
    RankScaleDraft, RankScaleId, StatDraft, StatId, StatLine, StatSheet, StatsDraft,
};
use jdr_shared::{Empty, MagicCatalogView, StatSheetView, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::{self, ClientError};
use crate::auth::use_auth;
use crate::components::{ErrorNotice, Loading};
use crate::pages::rules::ConditionEditor;

/// Couleur d'un rang sans couleur choisie.
pub(crate) const NEUTRAL: &str = "#8a8799";

/// Valeur interne saisie : vide, ou un entier.
pub(crate) fn parse_value(text: &str) -> Result<Option<i32>, ()> {
    let text = text.trim().replace(['\u{202f}', ' '], "");
    if text.is_empty() {
        return Ok(None);
    }
    text.replace('−', "-").parse().map(Some).map_err(|_| ())
}

pub(crate) fn value_text(value: Option<i32>) -> String {
    value.map(|v| v.to_string()).unwrap_or_default()
}

/// Message de l'erreur portant sur `field`, s'il y en a une.
pub(crate) fn error_on(errors: RwSignal<Vec<FieldError>>, field: String) -> Option<String> {
    errors.with(|errors| {
        errors
            .iter()
            .find(|error| error.field == field)
            .map(|error| error.message.clone())
    })
}

pub(crate) fn plural(count: u32, one: &str, many: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {many}")
    }
}

/// Un rang, avec sa couleur et son icône.
#[component]
pub fn RankBadgeView(badge: RankBadge) -> impl IntoView {
    let color = if badge.color.is_empty() {
        NEUTRAL.to_owned()
    } else {
        badge.color.clone()
    };
    view! {
        <span class="rank-badge" style=format!("--rank: {color}") title=badge.description.clone()>
            {(!badge.icon.is_empty()).then(|| view! {
                <span class="rank-icon" aria-hidden="true">{badge.icon.clone()}</span>
            })}
            <span class="rank-name">{badge.name.clone()}</span>
        </span>
    }
}

/// Les statistiques évaluées d'un personnage, vues par son joueur : le rang,
/// et sa place dans l'échelle.
#[component]
pub fn StatList(stats: Vec<StatLine>) -> impl IntoView {
    let rated: Vec<(StatLine, RankBadge)> = stats
        .into_iter()
        .filter_map(|mut line| line.rank.take().map(|badge| (line, badge)))
        .collect();
    if rated.is_empty() {
        return view! {
            <p class="muted">"Le maître du jeu n'a pas encore évalué ses statistiques."</p>
        }
        .into_any();
    }
    view! {
        <ul class="stat-list">
            {rated
                .into_iter()
                .map(|(line, badge)| {
                    let percent = badge.position * 100 / badge.out_of.max(1);
                    let color = if badge.color.is_empty() { NEUTRAL.to_owned() } else { badge.color.clone() };
                    let label = format!("Rang {} sur {}", badge.position, badge.out_of);
                    view! {
                        <li class="stat-line">
                            <span class="stat-name" title=line.description>
                                {line.name}
                                {(line.bonus != 0).then(|| view! {
                                    <span class="stat-bonus">
                                        {format!(
                                            "{} {} ({})",
                                            jdr_core::inventory::signed(line.bonus),
                                            if line.bonus.unsigned_abs() > 1 { "rangs" } else { "rang" },
                                            line.bonus_sources.join(", "),
                                        )}
                                    </span>
                                })}
                            </span>
                            <RankBadgeView badge=badge />
                            <span class="rank-meter" role="img" aria-label=label.clone() title=label>
                                <span
                                    class="rank-meter-fill"
                                    style=format!("width: {percent}%; --rank: {color}")
                                ></span>
                            </span>
                        </li>
                    }
                })
                .collect_view()}
        </ul>
    }
    .into_any()
}

/// Onglet « Statistiques » de la campagne, côté MJ.
#[component]
pub fn StatsPanel(
    campaign: CampaignId,
    /// Faux tant que l'onglet n'est pas affiché.
    #[prop(into)]
    active: Signal<bool>,
) -> impl IntoView {
    let auth = use_auth();
    let sheet = RwSignal::new(None::<StatSheetView>);
    let failure = RwSignal::new(None::<ClientError>);
    // Rechargé à chaque ouverture de l'onglet (les personnages évalués entre-
    // temps changent les avertissements) ; les saisies en cours sont gardées.
    Effect::new(move |_| {
        if !active.get() {
            return;
        }
        spawn_local(async move {
            match api::get::<StatSheetView>(&routes::campaign_stats(campaign)).await {
                Ok(view) => {
                    failure.set(None);
                    // La page a pu être quittée pendant la requête.
                    if sheet
                        .try_with_untracked(|current| current.as_ref() != Some(&view))
                        .unwrap_or(false)
                    {
                        sheet.set(Some(view));
                    }
                }
                Err(error) => {
                    auth.handle(&error);
                    failure.set(Some(error));
                }
            }
        });
    });
    let creating = RwSignal::new(false);
    let scale_ids = Memo::new(move |_| {
        sheet.with(|view| {
            view.as_ref()
                .map(|view| view.sheet.scales.iter().map(|s| s.id).collect::<Vec<_>>())
                .unwrap_or_default()
        })
    });

    view! {
        {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
        <Show when=move || sheet.with(Option::is_none) && failure.with(Option::is_none)>
            <Loading />
        </Show>
        <Show when=move || sheet.with(Option::is_some)>
            <div class="stats-layout">
                <StatsEditor campaign=campaign sheet=sheet />
                <div class="scale-list">
                    <For
                        each=move || scale_ids.get()
                        key=|id| *id
                        children=move |id| view! {
                            <ScaleEditor campaign=campaign sheet=sheet scale=Some(id) on_close=|| () />
                        }
                    />
                    <Show when=move || creating.get()>
                        <ScaleEditor
                            campaign=campaign
                            sheet=sheet
                            scale=None
                            on_close=move || creating.set(false)
                        />
                    </Show>
                    <Show when=move || !creating.get()>
                        <button
                            type="button"
                            class="button"
                            disabled={move || scale_ids.with(|ids| ids.len() >= RANK_SCALES_MAX)}
                            on:click=move |_| creating.set(true)
                        >
                            "Nouvelle échelle de rangs"
                        </button>
                    </Show>
                </div>
            </div>
        </Show>
    }
}

/// Ligne de l'éditeur de statistiques.
#[derive(Debug, Clone, Copy)]
struct StatRow {
    key: u32,
    id: Option<StatId>,
    name: RwSignal<String>,
    description: RwSignal<String>,
    /// Identifiant de l'échelle, tel que choisi dans la liste.
    scale: RwSignal<String>,
}

/// Les statistiques de la campagne et le système hybride.
#[component]
fn StatsEditor(campaign: CampaignId, sheet: RwSignal<Option<StatSheetView>>) -> impl IntoView {
    let auth = use_auth();
    let rows = RwSignal::new(Vec::<StatRow>::new());
    let internal = RwSignal::new(false);
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    let saved = RwSignal::new(false);
    let next_key = StoredValue::new(0_u32);
    let saved_ids = StoredValue::new(Vec::<StatId>::new());

    let new_row = move |id: Option<StatId>, name: String, description: String, scale: String| {
        let key = next_key.get_value();
        next_key.set_value(key + 1);
        StatRow {
            key,
            id,
            name: RwSignal::new(name),
            description: RwSignal::new(description),
            scale: RwSignal::new(scale),
        }
    };
    let fill = move |from: &StatSheet| {
        rows.set(
            from.stats
                .iter()
                .map(|stat| {
                    new_row(
                        Some(stat.id),
                        stat.name.clone(),
                        stat.description.clone(),
                        stat.scale.to_string(),
                    )
                })
                .collect(),
        );
        internal.set(from.internal_values);
        saved_ids.set_value(from.stats.iter().map(|stat| stat.id).collect());
    };
    // Rempli une seule fois, au montage (l'éditeur n'est affiché qu'une fois
    // la feuille chargée) : des signaux créés dans un `Effect` seraient libérés
    // à sa réexécution suivante.
    sheet.with_untracked(|view| {
        if let Some(view) = view {
            fill(&view.sheet);
        }
    });

    let scales = Memo::new(move |_| {
        sheet.with(|view| {
            view.as_ref()
                .map(|view| {
                    view.sheet
                        .scales
                        .iter()
                        .map(|s| (s.id.to_string(), s.name.clone()))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    });
    // Personnages qui perdront leur rang si l'on enregistre.
    let losses = Memo::new(move |_| {
        let kept: Vec<StatId> = rows.with(|rows| rows.iter().filter_map(|row| row.id).collect());
        sheet.with(|view| {
            view.as_ref().map_or(0, |view| {
                saved_ids.with_value(|ids| {
                    ids.iter()
                        .filter(|id| !kept.contains(id))
                        .map(|id| view.stat_usage.get(id).copied().unwrap_or(0))
                        .sum::<u32>()
                })
            })
        })
    });

    let add = move |_| {
        saved.set(false);
        let scale =
            scales.with_untracked(|s| s.first().map(|(id, _)| id.clone()).unwrap_or_default());
        rows.update(|list| list.push(new_row(None, String::new(), String::new(), scale)));
    };
    let shift = move |key: u32, delta: isize| {
        saved.set(false);
        rows.update(|list| {
            if let Some(at) = list.iter().position(|row| row.key == key) {
                let to = at as isize + delta;
                if (0..list.len() as isize).contains(&to) {
                    list.swap(at, to as usize);
                }
            }
        });
    };

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        saved.set(false);
        let mut local = Vec::new();
        let stats = rows.with_untracked(|rows| {
            rows.iter()
                .enumerate()
                .filter_map(
                    |(index, row)| match row.scale.get_untracked().parse::<RankScaleId>() {
                        Ok(scale) => Some(StatDraft {
                            id: row.id,
                            name: row.name.get_untracked(),
                            description: row.description.get_untracked(),
                            scale,
                        }),
                        Err(_) => {
                            local.push(FieldError {
                                field: format!("stats.{index}.scale"),
                                message: "Choisissez une échelle de rangs.".into(),
                            });
                            None
                        }
                    },
                )
                .collect::<Vec<_>>()
        });
        if !local.is_empty() {
            errors.set(local);
            return;
        }
        let draft = match (StatsDraft {
            internal_values: internal.get_untracked(),
            stats,
        })
        .normalized()
        {
            Ok(draft) => draft,
            Err(invalid) => {
                errors.set(invalid.fields);
                return;
            }
        };
        errors.set(Vec::new());
        busy.set(true);
        spawn_local(async move {
            match api::put::<_, StatSheetView>(&routes::campaign_stats(campaign), &draft).await {
                Ok(view) => {
                    fill(&view.sheet);
                    sheet.set(Some(view));
                    saved.set(true);
                }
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

    let row_error = move |key: u32, part: &'static str| {
        move || {
            let index = rows.with(|list| list.iter().position(|row| row.key == key))?;
            error_on(errors, format!("stats.{index}.{part}"))
        }
    };

    view! {
        <form class="panel form" on:submit=submit novalidate>
            <h2>"Statistiques de la campagne"</h2>
            <p class="field-hint">
                "Chaque statistique se lit dans une échelle de rangs : « Force : Expert ». "
                "L'ordre est celui de la fiche des personnages."
            </p>
            <ol class="stat-editor">
                <For
                    each=move || rows.get()
                    key=|row| row.key
                    children=move |row: StatRow| {
                        let name_error = row_error(row.key, "name");
                        let scale_error = row_error(row.key, "scale");
                        let description_error = row_error(row.key, "description");
                        let used = move || {
                            row.id.and_then(|id| sheet.with(|view| {
                                view.as_ref().and_then(|view| view.stat_usage.get(&id).copied())
                            })).unwrap_or(0)
                        };
                        view! {
                            <li class="stat-row">
                                <div class="stat-row-main">
                                    <input
                                        type="text"
                                        class="input"
                                        class:invalid=move || name_error().is_some()
                                        aria-label="Nom de la statistique"
                                        placeholder="Force"
                                        bind:value=row.name
                                    />
                                    <select
                                        class="input"
                                        class:invalid=move || scale_error().is_some()
                                        aria-label="Échelle de rangs"
                                        on:change=move |ev| row.scale.set(event_target_value(&ev))
                                    >
                                        {move || scales.get().into_iter().map(|(id, name)| {
                                            let value = id.clone();
                                            view! {
                                                <option value=id selected=move || row.scale.get() == value>{name}</option>
                                            }
                                        }).collect_view()}
                                    </select>
                                    <div class="row-tools">
                                        <button type="button" class="button button-small" title="Monter" aria-label="Monter" on:click=move |_| shift(row.key, -1)>"↑"</button>
                                        <button type="button" class="button button-small" title="Descendre" aria-label="Descendre" on:click=move |_| shift(row.key, 1)>"↓"</button>
                                        <button
                                            type="button"
                                            class="button button-small"
                                            title={move || match used() {
                                                0 => "Retirer cette statistique".to_owned(),
                                                n => format!("Retirer cette statistique ({} évalué(s))", n),
                                            }}
                                            on:click=move |_| {
                                                saved.set(false);
                                                rows.update(|list| list.retain(|other| other.key != row.key));
                                            }
                                        >
                                            "Retirer"
                                        </button>
                                    </div>
                                </div>
                                <input
                                    type="text"
                                    class="input input-quiet"
                                    class:invalid=move || description_error().is_some()
                                    aria-label="Description"
                                    placeholder="Description (facultatif)"
                                    bind:value=row.description
                                />
                                {move || name_error().or_else(scale_error).or_else(description_error).map(|message| view! {
                                    <span class="field-error">{message}</span>
                                })}
                            </li>
                        }
                    }
                />
            </ol>
            {move || error_on(errors, "stats".into()).map(|message| view! { <p class="field-error">{message}</p> })}
            <button type="button" class="button button-small" on:click=add>"Ajouter une statistique"</button>
            <label class="choice">
                <input type="checkbox" bind:checked=internal />
                <span class="choice-text">
                    "Valeurs internes (système hybride)"
                    <span class="choice-hint">
                        "Une valeur chiffrée accompagne chaque rang (Expert : 75), pour vous et les "
                        "moteurs de règles. Les joueurs ne voient que le rang."
                    </span>
                </span>
            </label>
            <Show when=move || { losses.get() > 0 }>
                <p class="notice notice-info" role="status">
                    {move || format!(
                        "Statistiques retirées : {} n'auront plus ce rang une fois enregistré.",
                        plural(losses.get(), "évaluation de personnage", "évaluations de personnages"),
                    )}
                </p>
            </Show>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary" disabled=move || busy.get()>
                    "Enregistrer les statistiques"
                </button>
                <Show when=move || saved.get()>
                    <span class="save-state">"Enregistré"</span>
                </Show>
            </div>
        </form>
    }
}

/// Ligne de l'éditeur d'une échelle.
#[derive(Debug, Clone, Copy)]
struct RankRow {
    key: u32,
    id: Option<RankId>,
    name: RwSignal<String>,
    icon: RwSignal<String>,
    color: RwSignal<String>,
    value: RwSignal<String>,
    description: RwSignal<String>,
    progression: RwSignal<String>,
    condition: RwSignal<Option<RuleCondition>>,
    open: RwSignal<bool>,
}

/// Rangs proposés pour une nouvelle échelle.
fn starter_ranks() -> Vec<RankDraft> {
    [
        ("Débutant", "#6fbf8e", 25),
        ("Confirmé", "#4a8fd0", 50),
        ("Expert", "#8f84ff", 75),
        ("Maître", "#e0b35a", 100),
    ]
    .into_iter()
    .map(|(name, color, value)| RankDraft {
        name: name.into(),
        color: color.into(),
        value: Some(value),
        ..RankDraft::default()
    })
    .collect()
}

fn draft_of(scale: &RankScale) -> Vec<RankDraft> {
    scale
        .ranks
        .iter()
        .map(|rank| RankDraft {
            id: Some(rank.id),
            name: rank.name.clone(),
            description: rank.description.clone(),
            color: rank.color.clone(),
            icon: rank.icon.clone(),
            progression: rank.progression.clone(),
            value: rank.value,
            condition: rank.condition.clone(),
        })
        .collect()
}

/// Une échelle de rangs : son nom et ses rangs, du plus bas au plus haut.
/// `scale` vaut `None` pour une échelle en cours de création.
#[component]
fn ScaleEditor(
    campaign: CampaignId,
    sheet: RwSignal<Option<StatSheetView>>,
    scale: Option<RankScaleId>,
    /// Appelé quand l'éditeur d'une nouvelle échelle se ferme (créée ou
    /// abandonnée).
    on_close: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let initial = scale.and_then(|id| {
        sheet.with_untracked(|view| view.as_ref().and_then(|view| view.sheet.scale(id).cloned()))
    });
    let name = RwSignal::new(
        initial
            .as_ref()
            .map_or_else(|| "Nouvelle échelle".to_owned(), |s| s.name.clone()),
    );
    let rows = RwSignal::new(Vec::<RankRow>::new());
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    let saved = RwSignal::new(false);
    let confirm_delete = RwSignal::new(false);
    let next_key = StoredValue::new(0_u32);
    let saved_ids = StoredValue::new(Vec::<RankId>::new());

    let new_row = move |rank: RankDraft| {
        let key = next_key.get_value();
        next_key.set_value(key + 1);
        RankRow {
            key,
            id: rank.id,
            name: RwSignal::new(rank.name),
            icon: RwSignal::new(rank.icon),
            color: RwSignal::new(if rank.color.is_empty() {
                NEUTRAL.to_owned()
            } else {
                rank.color
            }),
            value: RwSignal::new(value_text(rank.value)),
            description: RwSignal::new(rank.description),
            progression: RwSignal::new(rank.progression),
            condition: RwSignal::new(rank.condition),
            open: RwSignal::new(false),
        }
    };
    let fill = move |ranks: Vec<RankDraft>| {
        saved_ids.set_value(ranks.iter().filter_map(|rank| rank.id).collect());
        rows.set(ranks.into_iter().map(new_row).collect());
    };
    fill(initial.as_ref().map_or_else(starter_ranks, draft_of));

    let internal = Memo::new(move |_| {
        sheet.with(|view| view.as_ref().is_some_and(|view| view.sheet.internal_values))
    });
    let usage = move |rank: RankId| {
        sheet.with(|view| {
            view.as_ref()
                .and_then(|view| view.rank_usage.get(&rank).copied())
                .unwrap_or(0)
        })
    };
    // Statistiques et compétences qui se lisent dans cette échelle.
    let readers = Memo::new(move |_| {
        scale.map_or(0, |id| {
            sheet.with(|view| {
                view.as_ref().map_or(0, |view| {
                    let stats = view
                        .sheet
                        .stats
                        .iter()
                        .filter(|stat| stat.scale == id)
                        .count();
                    let abilities = view.ability_scale_usage.get(&id).copied().unwrap_or(0);
                    stats + abilities as usize
                })
            })
        })
    });
    let losses = Memo::new(move |_| {
        let kept: Vec<RankId> = rows.with(|rows| rows.iter().filter_map(|row| row.id).collect());
        saved_ids.with_value(|ids| {
            ids.iter()
                .filter(|id| !kept.contains(id))
                .map(|id| usage(*id))
                .sum::<u32>()
        })
    });

    let add = move |_| {
        saved.set(false);
        rows.update(|list| {
            list.push(new_row(RankDraft {
                color: NEUTRAL.into(),
                ..RankDraft::default()
            }));
        });
    };
    let shift = move |key: u32, delta: isize| {
        saved.set(false);
        rows.update(|list| {
            if let Some(at) = list.iter().position(|row| row.key == key) {
                let to = at as isize + delta;
                if (0..list.len() as isize).contains(&to) {
                    list.swap(at, to as usize);
                }
            }
        });
    };

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        saved.set(false);
        let mut local = Vec::new();
        let ranks = rows.with_untracked(|rows| {
            rows.iter()
                .enumerate()
                .map(|(index, row)| {
                    let value = parse_value(&row.value.get_untracked()).unwrap_or_else(|()| {
                        local.push(FieldError {
                            field: format!("ranks.{index}.value"),
                            message: "Un nombre entier, ou rien.".into(),
                        });
                        None
                    });
                    RankDraft {
                        id: row.id,
                        name: row.name.get_untracked(),
                        description: row.description.get_untracked(),
                        color: row.color.get_untracked(),
                        icon: row.icon.get_untracked(),
                        progression: row.progression.get_untracked(),
                        value,
                        condition: row.condition.get_untracked(),
                    }
                })
                .collect::<Vec<_>>()
        });
        let draft = RankScaleDraft {
            name: name.get_untracked(),
            ranks,
        }
        .normalized();
        let draft = match draft {
            Ok(draft) if local.is_empty() => draft,
            Ok(_) => {
                errors.set(local);
                return;
            }
            Err(invalid) => {
                local.extend(invalid.fields);
                errors.set(local);
                return;
            }
        };
        errors.set(Vec::new());
        busy.set(true);
        spawn_local(async move {
            let result = match scale {
                Some(id) => {
                    api::put::<_, StatSheetView>(&routes::campaign_rank_scale(campaign, id), &draft)
                        .await
                }
                None => {
                    api::post::<_, StatSheetView>(&routes::campaign_rank_scales(campaign), &draft)
                        .await
                }
            };
            busy.set(false);
            match result {
                Ok(view) => {
                    match scale.and_then(|id| view.sheet.scale(id)) {
                        Some(stored) => {
                            name.set(stored.name.clone());
                            fill(draft_of(stored));
                            saved.set(true);
                        }
                        // Nouvelle échelle : elle apparaît dans la liste, cet
                        // éditeur-ci se ferme.
                        None => on_close(),
                    }
                    sheet.set(Some(view));
                }
                Err(error) => {
                    auth.handle(&error);
                    errors.set(error.fields.clone());
                    if error.fields.is_empty() {
                        failure.set(Some(error));
                    }
                }
            }
        });
    };

    let delete = move |_| {
        let Some(id) = scale else {
            on_close();
            return;
        };
        failure.set(None);
        busy.set(true);
        spawn_local(async move {
            let path = routes::campaign_rank_scale(campaign, id);
            match api::delete_returning::<_, StatSheetView>(&path, &Empty {}).await {
                Ok(view) => sheet.set(Some(view)),
                Err(error) => {
                    auth.handle(&error);
                    failure.set(Some(error));
                    busy.set(false);
                }
            }
        });
    };

    // Ce que les conditions de rang peuvent désigner : tout le catalogue de
    // la campagne, avec la feuille telle qu'elle est ici.
    let catalog = RwSignal::new(None::<MagicCatalogView>);
    spawn_local(async move {
        if let Ok(view) = api::get::<MagicCatalogView>(&routes::campaign_magic(campaign)).await {
            catalog.set(Some(view));
        }
    });
    let book = Signal::derive(move || {
        let mut book = catalog.with(|c| c.as_ref().map(|c| c.book.clone()).unwrap_or_default());
        if let Some(view) = sheet.with(|s| s.as_ref().map(|s| s.sheet.clone())) {
            book.sheet = view;
        }
        book
    });

    let row_error = move |key: u32, part: &'static str| {
        move || {
            let index = rows.with(|list| list.iter().position(|row| row.key == key))?;
            error_on(errors, format!("ranks.{index}.{part}"))
        }
    };

    view! {
        <form class="panel form scale-editor" on:submit=submit novalidate>
            <label class="field">
                <span class="field-label">
                    {if scale.is_some() { "Échelle de rangs" } else { "Nouvelle échelle de rangs" }}
                </span>
                <input
                    type="text"
                    class="input input-title"
                    class:invalid=move || error_on(errors, "name".into()).is_some()
                    bind:value=name
                />
                {move || error_on(errors, "name".into()).map(|message| view! { <span class="field-error">{message}</span> })}
            </label>
            <p class="field-hint">
                "Du plus bas au plus haut. « Détails » : description du rang et conditions pour "
                "l'atteindre."
            </p>
            <ol class="rank-editor">
                <For
                    each=move || rows.get()
                    key=|row| row.key
                    children=move |row: RankRow| {
                        let name_error = row_error(row.key, "name");
                        let icon_error = row_error(row.key, "icon");
                        let color_error = row_error(row.key, "color");
                        let value_error = row_error(row.key, "value");
                        let description_error = row_error(row.key, "description");
                        let progression_error = row_error(row.key, "progression");
                        let condition_error = row_error(row.key, "condition");
                        let position = move || rows.with(|list| list.iter().position(|r| r.key == row.key).map_or(0, |p| p + 1));
                        let used = move || row.id.map_or(0, usage);
                        view! {
                            <li class="rank-row" style=move || format!("--rank: {}", row.color.get())>
                                <div class="rank-row-main">
                                    <span class="rank-position" aria-hidden="true">{position}</span>
                                    <input
                                        type="text"
                                        class="input rank-icon-input"
                                        class:invalid=move || icon_error().is_some()
                                        aria-label="Icône (un symbole)"
                                        title="Icône : un symbole, comme ★ ou ⚔"
                                        placeholder="★"
                                        bind:value=row.icon
                                    />
                                    <input
                                        type="color"
                                        class="rank-color"
                                        class:invalid=move || color_error().is_some()
                                        aria-label="Couleur"
                                        title="Couleur"
                                        bind:value=row.color
                                    />
                                    <input
                                        type="text"
                                        class="input"
                                        class:invalid=move || name_error().is_some()
                                        aria-label="Nom du rang"
                                        placeholder="Nom du rang"
                                        bind:value=row.name
                                    />
                                    <Show when=move || internal.get()>
                                        <input
                                            type="text"
                                            inputmode="numeric"
                                            class="input rank-value"
                                            class:invalid=move || value_error().is_some()
                                            aria-label="Valeur interne"
                                            title="Valeur interne"
                                            placeholder="—"
                                            bind:value=row.value
                                        />
                                    </Show>
                                    <div class="row-tools">
                                        <button type="button" class="button button-small" title="Monter" aria-label="Monter" on:click=move |_| shift(row.key, -1)>"↑"</button>
                                        <button type="button" class="button button-small" title="Descendre" aria-label="Descendre" on:click=move |_| shift(row.key, 1)>"↓"</button>
                                        <button
                                            type="button"
                                            class="button button-small"
                                            aria-expanded=move || row.open.get().to_string()
                                            on:click=move |_| row.open.update(|open| *open = !*open)
                                        >
                                            "Détails"
                                        </button>
                                        <button
                                            type="button"
                                            class="button button-small"
                                            title={move || match used() {
                                                0 => "Retirer ce rang".to_owned(),
                                                n => format!("Retirer ce rang ({})", plural(n, "évaluation", "évaluations")),
                                            }}
                                            on:click=move |_| {
                                                saved.set(false);
                                                rows.update(|list| list.retain(|other| other.key != row.key));
                                            }
                                        >
                                            "Retirer"
                                        </button>
                                    </div>
                                </div>
                                {move || name_error()
                                    .or_else(icon_error)
                                    .or_else(color_error)
                                    .or_else(value_error)
                                    .map(|message| view! { <span class="field-error">{message}</span> })}
                                <Show when=move || row.open.get() || description_error().is_some() || progression_error().is_some() || condition_error().is_some()>
                                    <div class="rank-row-details">
                                        <label class="field">
                                            <span class="field-label">"Description"</span>
                                            <textarea
                                                class="input"
                                                class:invalid=move || description_error().is_some()
                                                rows=2
                                                prop:value=move || row.description.get()
                                                on:input=move |ev| row.description.set(event_target_value(&ev))
                                            ></textarea>
                                            {move || description_error().map(|message| view! { <span class="field-error">{message}</span> })}
                                        </label>
                                        <label class="field">
                                            <span class="field-label">"Conditions de progression"</span>
                                            <textarea
                                                class="input"
                                                class:invalid=move || progression_error().is_some()
                                                rows=2
                                                placeholder="Ce qu'il faut accomplir pour atteindre ce rang."
                                                prop:value=move || row.progression.get()
                                                on:input=move |ev| row.progression.set(event_target_value(&ev))
                                            ></textarea>
                                            {move || progression_error().map(|message| view! { <span class="field-error">{message}</span> })}
                                        </label>
                                        <div class="field">
                                            <span class="field-label">"Conditions vérifiées pour l'atteindre"</span>
                                            <ConditionEditor
                                                book=book
                                                value=row.condition
                                                empty="Aucune : c'est le MJ qui juge, d'après le texte ci-dessus."
                                            />
                                            {move || condition_error().map(|message| view! { <span class="field-error">{message}</span> })}
                                        </div>
                                    </div>
                                </Show>
                            </li>
                        }
                    }
                />
            </ol>
            {move || error_on(errors, "ranks".into()).map(|message| view! { <p class="field-error">{message}</p> })}
            <button type="button" class="button button-small" on:click=add>"Ajouter un rang"</button>
            <Show when=move || { losses.get() > 0 }>
                <p class="notice notice-info" role="status">
                    {move || format!(
                        "Rangs retirés : {} redeviendront « non évaluées » une fois enregistré.",
                        plural(losses.get(), "évaluation de personnage", "évaluations de personnages"),
                    )}
                </p>
            </Show>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary" disabled=move || busy.get()>
                    {if scale.is_some() { "Enregistrer l'échelle" } else { "Créer l'échelle" }}
                </button>
                <Show when=move || saved.get()>
                    <span class="save-state">"Enregistré"</span>
                </Show>
                {move || if confirm_delete.get() {
                    view! {
                        <span class="inline-confirm">
                            <button type="button" class="button button-danger button-small" disabled=move || busy.get() on:click=delete>
                                {if scale.is_some() { "Supprimer définitivement" } else { "Abandonner" }}
                            </button>
                            <button type="button" class="button button-small" on:click=move |_| confirm_delete.set(false)>"Annuler"</button>
                        </span>
                    }
                    .into_any()
                } else {
                    view! {
                        <button
                            type="button"
                            class="button button-small"
                            disabled={move || readers.get() > 0}
                            title={move || match readers.get() {
                                0 => String::new(),
                                n => format!("{} se lisent dans cette échelle : rattachez-les à une autre avant de la supprimer.", plural(n as u32, "statistique ou compétence", "statistiques ou compétences")),
                            }}
                            on:click=move |_| {
                                if scale.is_some() { confirm_delete.set(true) } else { on_close() }
                            }
                        >
                            {if scale.is_some() { "Supprimer l'échelle…" } else { "Abandonner" }}
                        </button>
                    }
                    .into_any()
                }}
            </div>
        </form>
    }
}

/// Ligne de l'évaluation d'un personnage : une statistique.
#[derive(Debug, Clone)]
struct StatEntry {
    stat: StatId,
    name: String,
    description: String,
    scale: Option<RankScale>,
    rank: RwSignal<Option<RankId>>,
    value: RwSignal<String>,
}

fn entries_for(sheet: &StatSheet, values: &[CharacterStat]) -> Vec<StatEntry> {
    sheet
        .stats
        .iter()
        .map(|stat| {
            let current = values.iter().find(|value| value.stat == stat.id);
            StatEntry {
                stat: stat.id,
                name: stat.name.clone(),
                description: stat.description.clone(),
                scale: sheet.scale(stat.scale).cloned(),
                rank: RwSignal::new(current.and_then(|value| value.rank)),
                value: RwSignal::new(value_text(current.and_then(|value| value.value))),
            }
        })
        .collect()
}

/// Évaluation d'un personnage par le MJ : un rang par statistique, et la
/// valeur interne si le système hybride est actif.
#[component]
pub fn CharacterStatsEditor(campaign: CampaignId, character: CharacterId) -> impl IntoView {
    let auth = use_auth();
    let sheet = RwSignal::new(None::<StatSheet>);
    let entries = RwSignal::new(Vec::<StatEntry>::new());
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    let saved = RwSignal::new(false);

    spawn_local(async move {
        let loaded = async {
            let view = api::get::<StatSheetView>(&routes::campaign_stats(campaign)).await?;
            let values = api::get::<Vec<CharacterStat>>(&routes::campaign_character_stats(
                campaign, character,
            ))
            .await?;
            Ok::<_, ClientError>((view.sheet, values))
        }
        .await;
        match loaded {
            Ok((loaded, values)) => {
                entries.set(entries_for(&loaded, &values));
                sheet.set(Some(loaded));
            }
            Err(error) => {
                auth.handle(&error);
                failure.set(Some(error));
            }
        }
    });

    let internal =
        Memo::new(move |_| sheet.with(|s| s.as_ref().is_some_and(|s| s.internal_values)));

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        saved.set(false);
        let mut local = Vec::new();
        let values = entries.with_untracked(|entries| {
            entries
                .iter()
                .enumerate()
                .map(|(index, entry)| CharacterStat {
                    stat: entry.stat,
                    rank: entry.rank.get_untracked(),
                    value: parse_value(&entry.value.get_untracked()).unwrap_or_else(|()| {
                        local.push(FieldError {
                            field: format!("stats.{index}.value"),
                            message: "Un nombre entier, ou rien.".into(),
                        });
                        None
                    }),
                })
                .collect::<Vec<_>>()
        });
        if !local.is_empty() {
            errors.set(local);
            return;
        }
        errors.set(Vec::new());
        busy.set(true);
        spawn_local(async move {
            let path = routes::campaign_character_stats(campaign, character);
            match api::put::<_, Vec<CharacterStat>>(&path, &values).await {
                Ok(stored) => {
                    if let Some(current) = sheet.try_get_untracked().flatten() {
                        entries.set(entries_for(&current, &stored));
                    }
                    saved.set(true);
                }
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

    view! {
        <form class="panel form" on:submit=submit novalidate>
            <h2>"Statistiques"</h2>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <Show when=move || sheet.with(Option::is_none) && failure.with(Option::is_none)>
                <Loading />
            </Show>
            <Show when=move || sheet.with(Option::is_some)>
                <Show
                    when=move || entries.with(|e| !e.is_empty())
                    fallback=|| view! {
                        <p class="muted">"La campagne n'a pas de statistiques : définissez-les dans l'onglet « Statistiques »."</p>
                    }
                >
                    <table class="stat-table">
                        <thead>
                            <tr>
                                <th scope="col">"Statistique"</th>
                                <th scope="col">"Rang"</th>
                                <Show when=move || internal.get()>
                                    <th scope="col">"Valeur interne"</th>
                                </Show>
                            </tr>
                        </thead>
                        <tbody>
                            {move || entries.get().into_iter().enumerate().map(|(index, entry)| {
                                let StatEntry { name, description, scale, rank, value, .. } = entry;
                                let ranks = scale.map(|scale| scale.ranks).unwrap_or_default();
                                let color_ranks = ranks.clone();
                                let default_ranks = ranks.clone();
                                let swatch = Signal::derive(move || {
                                    rank.get()
                                        .and_then(|id| color_ranks.iter().find(|r| r.id == id))
                                        .map(|r| if r.color.is_empty() { NEUTRAL.to_owned() } else { r.color.clone() })
                                });
                                let placeholder = Signal::derive(move || {
                                    rank.get()
                                        .and_then(|id| default_ranks.iter().find(|r| r.id == id))
                                        .and_then(|r| r.value)
                                        .map_or_else(|| "—".to_owned(), |v| v.to_string())
                                });
                                let rank_error = move || error_on(errors, format!("stats.{index}.rank"));
                                let value_error = move || error_on(errors, format!("stats.{index}.value"));
                                view! {
                                    <tr>
                                        <th scope="row" title=description>{name.clone()}</th>
                                        <td>
                                            <div class="rank-select">
                                                <span
                                                    class="rank-swatch"
                                                    class:rank-swatch-empty=move || swatch.with(Option::is_none)
                                                    style=move || format!("--rank: {}", swatch.get().unwrap_or_default())
                                                ></span>
                                                <select
                                                    class="input"
                                                    class:invalid=move || rank_error().is_some()
                                                    aria-label=format!("Rang : {name}")
                                                    on:change=move |ev| {
                                                        saved.set(false);
                                                        rank.set(event_target_value(&ev).parse().ok());
                                                    }
                                                >
                                                    <option value="" selected=move || rank.get().is_none()>"— Non évalué"</option>
                                                    {ranks.into_iter().map(|r| {
                                                        let id = r.id;
                                                        let label = if r.icon.is_empty() { r.name } else { format!("{} {}", r.icon, r.name) };
                                                        view! {
                                                            <option value=id.to_string() selected=move || rank.get() == Some(id)>{label}</option>
                                                        }
                                                    }).collect_view()}
                                                </select>
                                            </div>
                                            {move || rank_error().map(|message| view! { <span class="field-error">{message}</span> })}
                                        </td>
                                        <Show when=move || internal.get()>
                                            <td>
                                                <input
                                                    type="text"
                                                    inputmode="numeric"
                                                    class="input rank-value"
                                                    class:invalid=move || value_error().is_some()
                                                    aria-label="Valeur interne"
                                                    placeholder=placeholder
                                                    on:input=move |_| saved.set(false)
                                                    bind:value=value
                                                />
                                                {move || value_error().map(|message| view! { <span class="field-error">{message}</span> })}
                                            </td>
                                        </Show>
                                    </tr>
                                }
                            }).collect_view()}
                        </tbody>
                    </table>
                    <Show when=move || internal.get()>
                        <p class="field-hint">
                            "Valeur interne vide : celle du rang (indiquée en grisé) s'applique."
                        </p>
                    </Show>
                    <div class="form-actions">
                        <button type="submit" class="button button-primary" disabled=move || busy.get()>
                            "Enregistrer les statistiques"
                        </button>
                        <Show when=move || saved.get()>
                            <span class="save-state">"Enregistré"</span>
                        </Show>
                    </div>
                </Show>
            </Show>
        </form>
    }
}
