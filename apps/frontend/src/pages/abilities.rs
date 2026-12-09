//! Compétences et capacités dans l'interface : catalogue de la campagne
//! (onglet « Compétences » du MJ), maîtrise de chaque personnage, et ce que
//! le joueur en voit et en choisit.

use jdr_core::abilities::ABILITIES_MAX;
use jdr_core::{
    AbilityDefinition, AbilityDraft, AbilityId, AbilityKind, AbilityLine, CampaignId,
    CharacterAbility, CharacterId, FieldError, PlayerAbility, RankId, RankScale, RankScaleId,
    StatSheet,
};
use jdr_shared::{AbilityCatalogView, Empty, OwnCharacter, StatSheetView, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::{self, ClientError};
use crate::auth::use_auth;
use crate::components::{ErrorNotice, Loading};
use crate::pages::stats::{NEUTRAL, RankBadgeView, error_on, parse_value, plural, value_text};

/// Les échelles de rangs de la campagne : de quoi choisir une maîtrise.
fn scale_options(sheet: &StatSheet) -> Vec<(RankScaleId, String)> {
    sheet
        .scales
        .iter()
        .map(|scale| (scale.id, scale.name.clone()))
        .collect()
}

/// Onglet « Compétences » de la campagne, côté MJ.
#[component]
pub fn AbilitiesPanel(
    campaign: CampaignId,
    /// Faux tant que l'onglet n'est pas affiché.
    #[prop(into)]
    active: Signal<bool>,
) -> impl IntoView {
    let auth = use_auth();
    let catalog = RwSignal::new(None::<AbilityCatalogView>);
    let scales = RwSignal::new(Vec::<(RankScaleId, String)>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let creating = RwSignal::new(false);
    let editing = RwSignal::new(None::<AbilityId>);

    // Rechargé à chaque ouverture de l'onglet : les échelles ont pu changer
    // dans l'onglet « Statistiques », les personnages entre-temps.
    Effect::new(move |_| {
        if !active.get() {
            return;
        }
        spawn_local(async move {
            let loaded = async {
                let view =
                    api::get::<AbilityCatalogView>(&routes::campaign_abilities(campaign)).await?;
                let stats = api::get::<StatSheetView>(&routes::campaign_stats(campaign)).await?;
                Ok::<_, ClientError>((view, scale_options(&stats.sheet)))
            }
            .await;
            match loaded {
                Ok((view, options)) => {
                    failure.set(None);
                    scales.set(options);
                    catalog.set(Some(view));
                }
                Err(error) => {
                    auth.handle(&error);
                    failure.set(Some(error));
                }
            }
        });
    });

    let on_saved = move |view: AbilityCatalogView| catalog.set(Some(view));
    let groups = Memo::new(move |_| {
        catalog.with(|view| {
            let Some(view) = view else {
                return Vec::new();
            };
            AbilityKind::ALL
                .into_iter()
                .filter_map(|kind| {
                    let items: Vec<AbilityDefinition> = view
                        .abilities
                        .iter()
                        .filter(|ability| ability.kind == kind)
                        .cloned()
                        .collect();
                    (!items.is_empty()).then_some((kind, items))
                })
                .collect::<Vec<_>>()
        })
    });
    let count =
        Memo::new(move |_| catalog.with(|view| view.as_ref().map_or(0, |v| v.abilities.len())));
    let usage = move |id: AbilityId| {
        catalog.with_untracked(|view| {
            view.as_ref()
                .and_then(|view| view.usage.get(&id).copied())
                .unwrap_or(0)
        })
    };
    let scale_name = move |id: Option<RankScaleId>| {
        id.and_then(|id| {
            scales.with_untracked(|scales| {
                scales
                    .iter()
                    .find(|(scale, _)| *scale == id)
                    .map(|(_, name)| name.clone())
            })
        })
    };

    view! {
        {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
        <Show when=move || catalog.with(Option::is_none) && failure.with(Option::is_none)>
            <Loading />
        </Show>
        <Show when=move || catalog.with(Option::is_some)>
            <section class="panel abilities-panel">
                <div class="panel-heading">
                    <h2>"Compétences et capacités"</h2>
                    <Show when=move || !creating.get()>
                        <button
                            type="button"
                            class="button"
                            disabled={move || count.get() >= ABILITIES_MAX}
                            on:click=move |_| {
                                editing.set(None);
                                creating.set(true);
                            }
                        >
                            "Nouvelle compétence ou capacité"
                        </button>
                    </Show>
                </div>
                <p class="muted">
                    "Décrivez-les une fois ici, puis attribuez-les aux personnages depuis leur fiche. "
                    "La maîtrise se lit dans une échelle de rangs de l'onglet « Statistiques »."
                </p>
                <Show when=move || creating.get()>
                    <AbilityEditor
                        campaign=campaign
                        ability=None
                        scales=scales
                        usage=0
                        on_saved=on_saved
                        on_close=move || creating.set(false)
                    />
                </Show>
                <Show
                    when=move || !groups.with(Vec::is_empty)
                    fallback=move || view! {
                        <Show when=move || !creating.get()>
                            <p class="muted">"Aucune pour l'instant."</p>
                        </Show>
                    }
                >
                    {move || groups.get().into_iter().map(|(kind, items)| view! {
                        <section class="ability-group">
                            <h3>{kind.plural()}</h3>
                            <ul class="ability-catalog">
                                {items.into_iter().map(|ability| {
                                    let id = ability.id;
                                    let used = usage(id);
                                    let mastery = scale_name(ability.scale);
                                    let shown = ability.clone();
                                    view! {
                                        <li class="ability-item">
                                            <Show
                                                when=move || editing.get() == Some(id)
                                                fallback=move || {
                                                    let ability = shown.clone();
                                                    let mastery = mastery.clone();
                                                    view! {
                                                        <div class="ability-summary">
                                                            <div class="ability-text">
                                                                <span class="ability-name">{ability.name.clone()}</span>
                                                                <span class="ability-meta">
                                                                    {mastery.map_or_else(
                                                                        || "Sans maîtrise".to_owned(),
                                                                        |name| format!("Maîtrise : {name}"),
                                                                    )}
                                                                    {ability.open_to_players.then_some(" · ouverte aux joueurs")}
                                                                    {(used > 0).then(|| format!(" · {}", plural(used, "personnage", "personnages")))}
                                                                </span>
                                                                {(!ability.description.is_empty()).then(|| view! {
                                                                    <span class="ability-description">{ability.description.clone()}</span>
                                                                })}
                                                            </div>
                                                            <button
                                                                type="button"
                                                                class="button button-small"
                                                                on:click=move |_| {
                                                                    creating.set(false);
                                                                    editing.set(Some(id));
                                                                }
                                                            >
                                                                "Modifier"
                                                            </button>
                                                        </div>
                                                    }
                                                }
                                            >
                                                <AbilityEditor
                                                    campaign=campaign
                                                    ability=Some(ability.clone())
                                                    scales=scales
                                                    usage=used
                                                    on_saved=on_saved
                                                    on_close=move || editing.set(None)
                                                />
                                            </Show>
                                        </li>
                                    }
                                }).collect_view()}
                            </ul>
                        </section>
                    }).collect_view()}
                </Show>
            </section>
        </Show>
    }
}

/// Saisie d'une compétence ou capacité du catalogue (nouvelle si `ability`
/// est `None`).
#[component]
fn AbilityEditor(
    campaign: CampaignId,
    ability: Option<AbilityDefinition>,
    scales: RwSignal<Vec<(RankScaleId, String)>>,
    /// Personnages qui la possèdent.
    usage: u32,
    on_saved: impl Fn(AbilityCatalogView) + Copy + Send + Sync + 'static,
    on_close: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let id = ability.as_ref().map(|a| a.id);
    let initial_scale = ability.as_ref().and_then(|a| a.scale);
    let kind = RwSignal::new(ability.as_ref().map_or(AbilityKind::Skill, |a| a.kind));
    let name = RwSignal::new(ability.as_ref().map(|a| a.name.clone()).unwrap_or_default());
    let description = RwSignal::new(
        ability
            .as_ref()
            .map(|a| a.description.clone())
            .unwrap_or_default(),
    );
    let scale = RwSignal::new(initial_scale);
    let open = RwSignal::new(ability.as_ref().is_some_and(|a| a.open_to_players));
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    let confirm_delete = RwSignal::new(false);

    let name_error = move || error_on(errors, "name".into());
    let description_error = move || error_on(errors, "description".into());
    let scale_error = move || error_on(errors, "scale".into());

    let fail = move |error: ClientError| {
        auth.handle(&error);
        errors.set(error.fields.clone());
        if error.fields.is_empty() {
            failure.set(Some(error));
        }
    };

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        let draft = AbilityDraft {
            kind: kind.get_untracked(),
            name: name.get_untracked(),
            description: description.get_untracked(),
            scale: scale.get_untracked(),
            open_to_players: open.get_untracked(),
        };
        let draft = match draft.normalized() {
            Ok(draft) => draft,
            Err(invalid) => {
                errors.set(invalid.fields);
                return;
            }
        };
        errors.set(Vec::new());
        busy.set(true);
        spawn_local(async move {
            let result = match id {
                Some(id) => {
                    api::put::<_, AbilityCatalogView>(
                        &routes::campaign_ability(campaign, id),
                        &draft,
                    )
                    .await
                }
                None => {
                    api::post::<_, AbilityCatalogView>(
                        &routes::campaign_abilities(campaign),
                        &draft,
                    )
                    .await
                }
            };
            busy.set(false);
            match result {
                Ok(view) => {
                    on_saved(view);
                    on_close();
                }
                Err(error) => fail(error),
            }
        });
    };

    let delete = move |_| {
        let Some(id) = id else {
            on_close();
            return;
        };
        busy.set(true);
        spawn_local(async move {
            let result = api::delete_returning::<_, AbilityCatalogView>(
                &routes::campaign_ability(campaign, id),
                &Empty {},
            )
            .await;
            busy.set(false);
            match result {
                Ok(view) => {
                    on_close();
                    on_saved(view);
                }
                Err(error) => fail(error),
            }
        });
    };

    let changes_scale = move || id.is_some() && usage > 0 && scale.get() != initial_scale;

    view! {
        <form class="ability-editor form" on:submit=submit novalidate>
            <div class="ability-editor-grid">
                <label class="field">
                    <span class="field-label">"Nature"</span>
                    <select
                        class="input"
                        on:change=move |ev| {
                            if let Some(chosen) = AbilityKind::from_code(&event_target_value(&ev)) {
                                kind.set(chosen);
                            }
                        }
                    >
                        {AbilityKind::ALL.into_iter().map(|option| view! {
                            <option value=option.code() selected=move || kind.get() == option>
                                {option.label()}
                            </option>
                        }).collect_view()}
                    </select>
                </label>
                <label class="field">
                    <span class="field-label">"Nom"</span>
                    <input
                        class="input"
                        class:invalid=move || name_error().is_some()
                        name="name"
                        autocomplete="off"
                        bind:value=name
                    />
                    {move || name_error().map(|message| view! { <span class="field-error">{message}</span> })}
                </label>
                <label class="field">
                    <span class="field-label">"Maîtrise"</span>
                    <select
                        class="input"
                        class:invalid=move || scale_error().is_some()
                        name="scale"
                        on:change=move |ev| scale.set(event_target_value(&ev).parse().ok())
                    >
                        <option value="" selected=move || scale.get().is_none()>"Sans maîtrise"</option>
                        {move || scales.get().into_iter().map(|(option, label)| view! {
                            <option value=option.to_string() selected=move || scale.get() == Some(option)>
                                {format!("Échelle « {label} »")}
                            </option>
                        }).collect_view()}
                    </select>
                    {move || scale_error().map(|message| view! { <span class="field-error">{message}</span> })}
                </label>
            </div>
            <label class="field">
                <span class="field-label">"Description"</span>
                <textarea
                    class="input"
                    class:invalid=move || description_error().is_some()
                    name="description"
                    rows=3
                    placeholder="Ce qu'elle permet, ses limites, son origine."
                    prop:value=move || description.get()
                    on:input=move |ev| description.set(event_target_value(&ev))
                ></textarea>
                {move || description_error().map(|message| view! { <span class="field-error">{message}</span> })}
            </label>
            <label class="choice">
                <input
                    type="checkbox"
                    name="open_to_players"
                    prop:checked=move || open.get()
                    on:change=move |ev| open.set(event_target_checked(&ev))
                />
                <span class="choice-text">
                    <span>"Ouverte aux joueurs"</span>
                    <span class="choice-hint">
                        "Un joueur peut la prendre ou la retirer lui-même, si vous lui ouvrez ses "
                        "compétences (onglet « Joueurs »). La maîtrise reste à vous."
                    </span>
                </span>
            </label>
            <Show when=changes_scale>
                <p class="notice notice-info" role="status">
                    {format!(
                        "Changer d'échelle efface la maîtrise de {} pour elle.",
                        plural(usage, "personnage", "personnages"),
                    )}
                </p>
            </Show>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary" disabled=move || busy.get()>
                    {if id.is_some() { "Enregistrer" } else { "Ajouter au catalogue" }}
                </button>
                <button type="button" class="button button-small" on:click=move |_| on_close()>
                    "Annuler"
                </button>
                <Show when=move || id.is_some()>
                    {move || if confirm_delete.get() {
                        view! {
                            <span class="inline-confirm">
                                <button type="button" class="button button-danger button-small" disabled=move || busy.get() on:click=delete>
                                    {if usage > 0 {
                                        format!("Supprimer (retirée de {})", plural(usage, "personnage", "personnages"))
                                    } else {
                                        "Supprimer définitivement".to_owned()
                                    }}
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
                </Show>
            </div>
        </form>
    }
}

/// Ligne de l'éditeur des capacités d'un personnage.
#[derive(Debug, Clone)]
struct AbilityEntry {
    ability: AbilityId,
    name: String,
    kind: AbilityKind,
    scale: Option<RankScale>,
    rank: RwSignal<Option<RankId>>,
    value: RwSignal<String>,
    note: RwSignal<String>,
}

fn entry_for(
    definition: &AbilityDefinition,
    sheet: &StatSheet,
    current: Option<&CharacterAbility>,
) -> AbilityEntry {
    AbilityEntry {
        ability: definition.id,
        name: definition.name.clone(),
        kind: definition.kind,
        scale: definition.scale.and_then(|id| sheet.scale(id)).cloned(),
        rank: RwSignal::new(current.and_then(|entry| entry.rank)),
        value: RwSignal::new(value_text(current.and_then(|entry| entry.value))),
        note: RwSignal::new(current.map(|entry| entry.note.clone()).unwrap_or_default()),
    }
}

/// Les capacités du personnage, dans l'ordre du catalogue.
fn entries_for(
    catalog: &[AbilityDefinition],
    sheet: &StatSheet,
    owned: &[CharacterAbility],
) -> Vec<AbilityEntry> {
    catalog
        .iter()
        .filter_map(|definition| {
            let current = owned.iter().find(|entry| entry.ability == definition.id)?;
            Some(entry_for(definition, sheet, Some(current)))
        })
        .collect()
}

/// Compétences et capacités d'un personnage, côté MJ : lesquelles il a, sa
/// maîtrise de chacune (et la valeur interne en système hybride), une note.
#[component]
pub fn CharacterAbilitiesEditor(campaign: CampaignId, character: CharacterId) -> impl IntoView {
    let auth = use_auth();
    let sheet = RwSignal::new(None::<StatSheet>);
    let catalog = RwSignal::new(Vec::<AbilityDefinition>::new());
    let entries = RwSignal::new(Vec::<AbilityEntry>::new());
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    let saved = RwSignal::new(false);

    spawn_local(async move {
        let loaded = async {
            let view =
                api::get::<AbilityCatalogView>(&routes::campaign_abilities(campaign)).await?;
            let stats = api::get::<StatSheetView>(&routes::campaign_stats(campaign)).await?;
            let owned = api::get::<Vec<CharacterAbility>>(&routes::campaign_character_abilities(
                campaign, character,
            ))
            .await?;
            Ok::<_, ClientError>((view.abilities, stats.sheet, owned))
        }
        .await;
        match loaded {
            Ok((loaded_catalog, loaded_sheet, owned)) => {
                entries.set(entries_for(&loaded_catalog, &loaded_sheet, &owned));
                catalog.set(loaded_catalog);
                sheet.set(Some(loaded_sheet));
            }
            Err(error) => {
                auth.handle(&error);
                failure.set(Some(error));
            }
        }
    });

    let internal =
        Memo::new(move |_| sheet.with(|s| s.as_ref().is_some_and(|s| s.internal_values)));
    // Ce qui peut encore être ajouté.
    let available = Memo::new(move |_| {
        let owned: Vec<AbilityId> = entries.with(|e| e.iter().map(|entry| entry.ability).collect());
        catalog.with(|catalog| {
            catalog
                .iter()
                .filter(|definition| !owned.contains(&definition.id))
                .map(|definition| {
                    (
                        definition.id,
                        format!("{} ({})", definition.name, definition.kind.label()),
                    )
                })
                .collect::<Vec<_>>()
        })
    });

    let add = move |id: AbilityId| {
        let Some(current) = sheet.get_untracked() else {
            return;
        };
        let Some(definition) = catalog.with_untracked(|c| c.iter().find(|d| d.id == id).cloned())
        else {
            return;
        };
        saved.set(false);
        entries.update(|entries| entries.push(entry_for(&definition, &current, None)));
    };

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
                .map(|(index, entry)| CharacterAbility {
                    ability: entry.ability,
                    rank: entry.rank.get_untracked(),
                    value: parse_value(&entry.value.get_untracked()).unwrap_or_else(|()| {
                        local.push(FieldError {
                            field: format!("abilities.{index}.value"),
                            message: "Un nombre entier, ou rien.".into(),
                        });
                        None
                    }),
                    note: entry.note.get_untracked(),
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
            let path = routes::campaign_character_abilities(campaign, character);
            match api::put::<_, Vec<CharacterAbility>>(&path, &values).await {
                Ok(stored) => {
                    if let Some(current) = sheet.try_get_untracked().flatten() {
                        let rebuilt = catalog
                            .try_with_untracked(|catalog| entries_for(catalog, &current, &stored));
                        if let Some(rebuilt) = rebuilt {
                            entries.set(rebuilt);
                        }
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
            <h2>"Compétences et capacités"</h2>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <Show when=move || sheet.with(Option::is_none) && failure.with(Option::is_none)>
                <Loading />
            </Show>
            <Show when=move || sheet.with(Option::is_some)>
                <Show
                    when=move || !catalog.with(Vec::is_empty)
                    fallback=|| view! {
                        <p class="muted">"Le catalogue est vide : décrivez compétences et capacités dans l'onglet « Compétences »."</p>
                    }
                >
                    <Show
                        when=move || entries.with(|e| !e.is_empty())
                        fallback=|| view! { <p class="muted">"Aucune pour l'instant."</p> }
                    >
                        <ul class="ability-entries">
                            {move || entries.get().into_iter().enumerate().map(|(index, entry)| {
                                let AbilityEntry { ability, name, kind, scale, rank, value, note } = entry;
                                let ranks = scale.map(|scale| scale.ranks);
                                let has_scale = ranks.is_some();
                                let default_ranks = ranks.clone().unwrap_or_default();
                                let color_ranks = default_ranks.clone();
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
                                let rank_error = move || error_on(errors, format!("abilities.{index}.rank"));
                                let value_error = move || error_on(errors, format!("abilities.{index}.value"));
                                let note_error = move || error_on(errors, format!("abilities.{index}.note"));
                                let label = name.clone();
                                view! {
                                    <li class="ability-entry">
                                        <div class="ability-entry-head">
                                            <span class="ability-name">{name.clone()}</span>
                                            <span class="ability-kind">{kind.label()}</span>
                                            <button
                                                type="button"
                                                class="button button-small"
                                                aria-label=format!("Retirer {label}")
                                                on:click=move |_| {
                                                    saved.set(false);
                                                    entries.update(|entries| entries.retain(|e| e.ability != ability));
                                                }
                                            >
                                                "Retirer"
                                            </button>
                                        </div>
                                        <div class="ability-entry-fields">
                                            {match ranks {
                                                Some(ranks) => view! {
                                                    <div class="field">
                                                        <div class="rank-select">
                                                            <span
                                                                class="rank-swatch"
                                                                class:rank-swatch-empty=move || swatch.with(Option::is_none)
                                                                style=move || format!("--rank: {}", swatch.get().unwrap_or_default())
                                                            ></span>
                                                            <select
                                                                class="input"
                                                                class:invalid=move || rank_error().is_some()
                                                                aria-label=format!("Maîtrise : {name}")
                                                                on:change=move |ev| {
                                                                    saved.set(false);
                                                                    rank.set(event_target_value(&ev).parse().ok());
                                                                }
                                                            >
                                                                <option value="" selected=move || rank.get().is_none()>"— Non évaluée"</option>
                                                                {ranks.into_iter().map(|r| {
                                                                    let id = r.id;
                                                                    let text = if r.icon.is_empty() { r.name } else { format!("{} {}", r.icon, r.name) };
                                                                    view! {
                                                                        <option value=id.to_string() selected=move || rank.get() == Some(id)>{text}</option>
                                                                    }
                                                                }).collect_view()}
                                                            </select>
                                                        </div>
                                                        {move || rank_error().map(|message| view! { <span class="field-error">{message}</span> })}
                                                    </div>
                                                }.into_any(),
                                                None => view! { <span class="muted ability-no-mastery">"Sans maîtrise"</span> }.into_any(),
                                            }}
                                            <Show when=move || internal.get() && has_scale>
                                                <div class="field">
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
                                                </div>
                                            </Show>
                                            <div class="field ability-note">
                                                <input
                                                    type="text"
                                                    class="input"
                                                    class:invalid=move || note_error().is_some()
                                                    aria-label="Note"
                                                    placeholder="Note (visible par le joueur)"
                                                    on:input=move |_| saved.set(false)
                                                    bind:value=note
                                                />
                                                {move || note_error().map(|message| view! { <span class="field-error">{message}</span> })}
                                            </div>
                                        </div>
                                    </li>
                                }
                            }).collect_view()}
                        </ul>
                    </Show>
                    {move || error_on(errors, "abilities".into()).map(|message| view! { <p class="field-error">{message}</p> })}
                    <Show when=move || !available.with(Vec::is_empty)>
                        <label class="field ability-add">
                            <span class="field-label">"Ajouter"</span>
                            <select
                                class="input"
                                on:change=move |ev| {
                                    let chosen = event_target_value(&ev);
                                    if let Ok(id) = chosen.parse() {
                                        add(id);
                                    }
                                    // Le menu revient sur son invite.
                                    event_target::<web_sys::HtmlSelectElement>(&ev).set_value("");
                                }
                            >
                                <option value="" selected=true>"Choisir dans le catalogue…"</option>
                                {move || available.get().into_iter().map(|(id, label)| view! {
                                    <option value=id.to_string()>{label}</option>
                                }).collect_view()}
                            </select>
                        </label>
                    </Show>
                    <div class="form-actions">
                        <button type="submit" class="button button-primary" disabled=move || busy.get()>
                            "Enregistrer les compétences"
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

/// Les compétences et capacités d'un personnage, vues par son joueur, par
/// nature.
#[component]
pub fn AbilityList(#[prop(into)] abilities: Signal<Vec<AbilityLine>>) -> impl IntoView {
    move || {
        abilities.with(|abilities| {
            AbilityKind::ALL
                .into_iter()
                .filter_map(|kind| {
                    let items: Vec<AbilityLine> = abilities
                        .iter()
                        .filter(|line| line.kind == kind)
                        .cloned()
                        .collect();
                    (!items.is_empty()).then(|| {
                        view! {
                            <section class="ability-group">
                                <h4>{kind.plural()}</h4>
                                <ul class="ability-lines">
                                    {items.into_iter().map(|line| view! {
                                        <li class="ability-line">
                                            <div class="ability-line-head">
                                                <span class="ability-name">{line.name.clone()}</span>
                                                {match line.rank.clone() {
                                                    Some(badge) => view! { <RankBadgeView badge=badge /> }.into_any(),
                                                    None if line.mastery => view! { <span class="muted ability-unrated">"Non évaluée"</span> }.into_any(),
                                                    None => ().into_any(),
                                                }}
                                            </div>
                                            {(!line.description.is_empty()).then(|| view! {
                                                <p class="ability-description">{line.description.clone()}</p>
                                            })}
                                            {(!line.note.is_empty()).then(|| view! {
                                                <p class="ability-note-text">{line.note.clone()}</p>
                                            })}
                                            {(!line.granted_by.is_empty()).then(|| view! {
                                                <p class="ability-granted">
                                                    {format!("Conférée par l'équipement : {}", line.granted_by.join(", "))}
                                                </p>
                                            })}
                                        </li>
                                    }).collect_view()}
                                </ul>
                            </section>
                        }
                    })
                })
                .collect_view()
        })
    }
}

/// Ligne du choix des capacités par le joueur.
#[derive(Debug, Clone)]
struct ChoiceRow {
    line: AbilityLine,
    note: RwSignal<String>,
}

/// Le joueur prend ou retire les capacités que le MJ lui ouvre, et annote les
/// siennes. Créé à l'ouverture : sa saisie n'est pas effacée par les
/// rafraîchissements de la page.
#[component]
pub fn PlayerAbilitiesEditor(
    campaign: CampaignId,
    character: CharacterId,
    owned: Vec<AbilityLine>,
    choices: Vec<AbilityLine>,
    on_done: impl Fn(bool) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let rows = RwSignal::new(
        owned
            .into_iter()
            .map(|line| ChoiceRow {
                note: RwSignal::new(line.note.clone()),
                line,
            })
            .collect::<Vec<_>>(),
    );
    let choices = StoredValue::new(choices);
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);

    let available = Memo::new(move |_| {
        let owned: Vec<AbilityId> = rows.with(|rows| rows.iter().map(|row| row.line.id).collect());
        choices.with_value(|choices| {
            choices
                .iter()
                .filter(|choice| !owned.contains(&choice.id))
                .cloned()
                .collect::<Vec<_>>()
        })
    });

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        let proposed: Vec<PlayerAbility> = rows.with_untracked(|rows| {
            rows.iter()
                .map(|row| PlayerAbility {
                    ability: row.line.id,
                    note: row.note.get_untracked(),
                })
                .collect()
        });
        busy.set(true);
        spawn_local(async move {
            let path = routes::player_character_abilities(campaign, character);
            match api::put::<_, OwnCharacter>(&path, &proposed).await {
                Ok(_) => on_done(true),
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
        <form class="form ability-choice" on:submit=submit novalidate>
            <ul class="ability-entries">
                {move || rows.get().into_iter().enumerate().map(|(index, row)| {
                    let ChoiceRow { line, note } = row;
                    let id = line.id;
                    let note_error = move || error_on(errors, format!("abilities.{index}.note"));
                    let ability_error = move || error_on(errors, format!("abilities.{index}.ability"));
                    view! {
                        <li class="ability-entry">
                            <div class="ability-entry-head">
                                <span class="ability-name">{line.name.clone()}</span>
                                <span class="ability-kind">{line.kind.label()}</span>
                                {line.open_to_players.then(|| view! {
                                    <button
                                        type="button"
                                        class="button button-small"
                                        on:click=move |_| rows.update(|rows| rows.retain(|r| r.line.id != id))
                                    >
                                        "Retirer"
                                    </button>
                                })}
                            </div>
                            {move || ability_error().map(|message| view! { <span class="field-error">{message}</span> })}
                            <div class="field ability-note">
                                <input
                                    type="text"
                                    class="input"
                                    class:invalid=move || note_error().is_some()
                                    aria-label=format!("Note : {}", line.name)
                                    placeholder="Votre note"
                                    bind:value=note
                                />
                                {move || note_error().map(|message| view! { <span class="field-error">{message}</span> })}
                            </div>
                        </li>
                    }
                }).collect_view()}
            </ul>
            {move || error_on(errors, "abilities".into()).map(|message| view! { <p class="field-error">{message}</p> })}
            <Show when=move || !available.with(Vec::is_empty)>
                <label class="field ability-add">
                    <span class="field-label">"Prendre"</span>
                    <select
                        class="input"
                        on:change=move |ev| {
                            let chosen: Option<AbilityId> = event_target_value(&ev).parse().ok();
                            if let Some(line) = chosen.and_then(|id| available.with_untracked(|a| a.iter().find(|l| l.id == id).cloned())) {
                                rows.update(|rows| rows.push(ChoiceRow { note: RwSignal::new(String::new()), line }));
                            }
                            event_target::<web_sys::HtmlSelectElement>(&ev).set_value("");
                        }
                    >
                        <option value="" selected=true>"Choisir une compétence ou capacité…"</option>
                        {move || available.get().into_iter().map(|line| view! {
                            <option value=line.id.to_string() title=line.description.clone()>
                                {format!("{} ({})", line.name, line.kind.label())}
                            </option>
                        }).collect_view()}
                    </select>
                </label>
            </Show>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary" disabled=move || busy.get()>
                    "Enregistrer"
                </button>
                <button type="button" class="button" on:click=move |_| on_done(false)>"Annuler"</button>
            </div>
        </form>
    }
}
