//! Magie et états dans l'interface : écoles et sorts (onglet « Magie » du
//! MJ), états (onglet « États »), magie, états et progression d'un
//! personnage (sa fiche), et ce qu'en voit le joueur.

use std::collections::BTreeMap;

use jdr_core::inventory::StatModifier;
use jdr_core::magic::{
    CharacterMagic, CharacterSchool, CharacterSpell, MagicSchool, MagicView, SCHOOLS_MAX,
    SPELLS_MAX, SchoolDraft, Spell, SpellDraft,
};
use jdr_core::rules::RuleBook;
use jdr_core::states::{
    CharacterState, STATES_MAX, StateBadge, StateDefinition, StateDraft, StateKind,
};
use jdr_core::{
    AssetId, CampaignId, CharacterId, DiceRules, FieldError, RankId, RollVisibility, SchoolId,
    SpellId, StatId, StateId,
};
use jdr_shared::{CharacterRulesView, DiceRollView, Empty, MagicCatalogView, SpellCast, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;
use uuid::Uuid;

use crate::api::{self, ClientError};
use crate::auth::use_auth;
use crate::components::{ErrorNotice, ImagePicker, Loading};
use crate::pages::rules::{ConditionEditor, owned};
use crate::pages::stats::{error_on, parse_value, plural};

/// Message d'une saisie refusée : les erreurs de champ, sinon l'erreur.
fn fail_with(
    errors: RwSignal<Vec<FieldError>>,
    failure: RwSignal<Option<ClientError>>,
) -> impl Fn(ClientError) + Copy {
    let auth = use_auth();
    move |error: ClientError| {
        auth.handle(&error);
        errors.set(error.fields.clone());
        if error.fields.is_empty() {
            failure.set(Some(error));
        }
    }
}

/// Le catalogue de magie de la campagne, rechargé à chaque ouverture de
/// l'onglet (les statistiques, compétences ou objets ont pu changer).
fn load_catalog(
    campaign: CampaignId,
    active: Signal<bool>,
    catalog: RwSignal<Option<MagicCatalogView>>,
    failure: RwSignal<Option<ClientError>>,
) {
    let auth = use_auth();
    Effect::new(move |_| {
        if !active.get() {
            return;
        }
        spawn_local(async move {
            match api::get::<MagicCatalogView>(&routes::campaign_magic(campaign)).await {
                Ok(view) => {
                    failure.set(None);
                    catalog.set(Some(view));
                }
                Err(error) => {
                    auth.handle(&error);
                    failure.set(Some(error));
                }
            }
        });
    });
}

fn book_of(catalog: RwSignal<Option<MagicCatalogView>>) -> Signal<RuleBook> {
    Signal::derive(move || catalog.with(|c| c.as_ref().map(|c| c.book.clone()).unwrap_or_default()))
}

/// Nom d'une famille d'écoles, pour les titres.
fn family_title(family: &str) -> String {
    if family.is_empty() {
        "Autres écoles".to_owned()
    } else {
        family.to_owned()
    }
}

/// Onglet « Magie » de la campagne, côté MJ.
#[component]
pub fn MagicPanel(campaign: CampaignId, #[prop(into)] active: Signal<bool>) -> impl IntoView {
    let auth = use_auth();
    let catalog = RwSignal::new(None::<MagicCatalogView>);
    let failure = RwSignal::new(None::<ClientError>);
    let creating = RwSignal::new(false);
    let seeding = RwSignal::new(false);
    load_catalog(campaign, active, catalog, failure);
    let book = book_of(catalog);
    let on_saved = move |view: MagicCatalogView| catalog.set(Some(view));

    let families = Memo::new(move |_| {
        let mut families: BTreeMap<String, Vec<MagicSchool>> = BTreeMap::new();
        catalog.with(|c| {
            if let Some(c) = c {
                for school in &c.book.schools {
                    families
                        .entry(school.family.to_lowercase())
                        .or_default()
                        .push(school.clone());
                }
            }
        });
        // Les écoles sans famille en dernier.
        let mut list: Vec<(String, Vec<MagicSchool>)> = families
            .into_values()
            .map(|schools| (family_title(&schools[0].family), schools))
            .collect();
        list.sort_by_key(|(title, _)| title == "Autres écoles");
        list
    });
    let count =
        Memo::new(move |_| catalog.with(|c| c.as_ref().map_or(0, |c| c.book.schools.len())));

    let seed = move |_| {
        seeding.set(true);
        spawn_local(async move {
            match api::post::<_, MagicCatalogView>(
                &routes::campaign_schools_seed(campaign),
                &Empty {},
            )
            .await
            {
                Ok(view) => catalog.set(Some(view)),
                Err(error) => {
                    auth.handle(&error);
                    failure.set(Some(error));
                }
            }
            seeding.set(false);
        });
    };

    view! {
        {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
        <Show when=move || catalog.with(Option::is_none) && failure.with(Option::is_none)>
            <Loading />
        </Show>
        <Show when=move || catalog.with(Option::is_some)>
            <section class="panel magic-panel">
                <div class="panel-heading">
                    <h2>"Écoles de magie et sorts"</h2>
                    <Show when=move || !creating.get()>
                        <button
                            type="button"
                            class="button"
                            disabled={move || count.get() >= SCHOOLS_MAX}
                            on:click=move |_| creating.set(true)
                        >
                            "Nouvelle école"
                        </button>
                    </Show>
                </div>
                <p class="muted">
                    "Chaque école a ses conditions d'accès, son échelle de maîtrise et la statistique dont "
                    "elle dépend. Un personnage ne lance un sort que s'il le connaît, a accès à son école, "
                    "en a la maîtrise demandée et remplit les conditions du sort."
                </p>
                <Show when=move || creating.get()>
                    <SchoolEditor
                        campaign=campaign
                        school=None
                        book=book
                        usage=0
                        on_saved=on_saved
                        on_close=move || creating.set(false)
                    />
                </Show>
                <Show when=move || count.get() == 0 && !creating.get()>
                    <div class="empty-state">
                        <p class="muted">"Aucune école pour l'instant."</p>
                        <button type="button" class="button" disabled=move || seeding.get() on:click=seed>
                            "Ajouter les écoles de départ (Feu, Eau, Nécromancie…)"
                        </button>
                    </div>
                </Show>
                {move || families.get().into_iter().map(|(title, schools)| view! {
                    <section class="ability-group school-family">
                        <h3>{title}</h3>
                        <ul class="ability-catalog school-list">
                            {schools.into_iter().map(|school| view! {
                                <SchoolItem campaign=campaign school=school catalog=catalog book=book />
                            }).collect_view()}
                        </ul>
                    </section>
                }).collect_view()}
            </section>
        </Show>
    }
}

/// Une école dans la liste, avec ses sorts.
#[component]
fn SchoolItem(
    campaign: CampaignId,
    school: MagicSchool,
    catalog: RwSignal<Option<MagicCatalogView>>,
    book: Signal<RuleBook>,
) -> impl IntoView {
    let id = school.id;
    let editing = RwSignal::new(false);
    let adding = RwSignal::new(false);
    let editing_spell = RwSignal::new(None::<SpellId>);
    let on_saved = move |view: MagicCatalogView| catalog.set(Some(view));
    let usage = catalog.with_untracked(|c| {
        c.as_ref()
            .and_then(|c| c.school_usage.get(&id).copied())
            .unwrap_or(0)
    });
    let spells = Memo::new(move |_| {
        catalog.with(|c| {
            c.as_ref()
                .map(|c| {
                    c.book
                        .spells
                        .iter()
                        .filter(|s| s.school == id)
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    });
    let summary = {
        let school = school.clone();
        move || {
            let (stat, scale, access) = book.with(|book| {
                let stat = school
                    .stat
                    .and_then(|s| book.sheet.stat(s))
                    .map(|s| s.name.clone());
                let scale = school
                    .scale
                    .and_then(|s| book.sheet.scale(s))
                    .map(|s| s.name.clone());
                let access = school.access.as_ref().map(|a| book.catalog().describe(a));
                (stat, scale, access)
            });
            let school = school.clone();
            view! {
                <div class="ability-summary school-summary">
                    {school.image.map(|image| view! {
                        <img class="school-image" src=routes::asset(image) alt="" loading="lazy" />
                    })}
                    <div class="ability-text">
                        <span class="ability-name">{school.name.clone()}</span>
                        <span class="ability-meta">
                            {stat.map_or_else(|| "Ne dépend d'aucune statistique".to_owned(), |s| format!("Dépend de : {s}"))}
                            {" · "}
                            {scale.map_or_else(|| "sans maîtrise".to_owned(), |s| format!("maîtrise : {s}"))}
                            {(usage > 0).then(|| format!(" · {}", plural(usage, "personnage", "personnages")))}
                        </span>
                        {(!school.description.is_empty()).then(|| view! {
                            <span class="ability-description">{school.description.clone()}</span>
                        })}
                        {access.map(|text| view! {
                            <span class="ability-description">{format!("Accès : {text}.")}</span>
                        })}
                        {(!school.access_note.is_empty()).then(|| view! {
                            <span class="ability-description">{format!("Accès (à l'appréciation du MJ) : {}", school.access_note)}</span>
                        })}
                    </div>
                    <button type="button" class="button button-small" on:click=move |_| editing.set(true)>
                        "Modifier"
                    </button>
                </div>
            }
        }
    };

    view! {
        <li class="ability-item school-item">
            <Show
                when=move || editing.get()
                fallback=summary.clone()
            >
                <SchoolEditor
                    campaign=campaign
                    school=Some(school.clone())
                    book=book
                    usage=usage
                    on_saved=on_saved
                    on_close=move || editing.set(false)
                />
            </Show>
            <div class="spell-block">
                <ul class="spell-list">
                    <For each=move || spells.get() key=|spell| format!("{spell:?}") let:spell>
                        {
                            let spell_id = spell.id;
                            let shown = spell.clone();
                            view! {
                                <li class="spell-item">
                                    <Show
                                        when=move || editing_spell.get() == Some(spell_id)
                                        fallback={
                                            let shown = shown.clone();
                                            move || view! {
                                                <SpellSummary spell=shown.clone() book=book />
                                                <button type="button" class="button button-small" on:click=move |_| editing_spell.set(Some(spell_id))>
                                                    "Modifier"
                                                </button>
                                            }
                                        }
                                    >
                                        <SpellEditor
                                            campaign=campaign
                                            school=id
                                            spell=Some(spell.clone())
                                            book=book
                                            on_saved=on_saved
                                            on_close=move || editing_spell.set(None)
                                        />
                                    </Show>
                                </li>
                            }
                        }
                    </For>
                </ul>
                <Show
                    when=move || adding.get()
                    fallback=move || view! {
                        <button
                            type="button"
                            class="button button-small"
                            disabled={move || catalog.with(|c| c.as_ref().is_some_and(|c| c.book.spells.len() >= SPELLS_MAX))}
                            on:click=move |_| adding.set(true)
                        >
                            "Nouveau sort"
                        </button>
                    }
                >
                    <SpellEditor
                        campaign=campaign
                        school=id
                        spell=None
                        book=book
                        on_saved=on_saved
                        on_close=move || adding.set(false)
                    />
                </Show>
            </div>
        </li>
    }
}

/// Ce qu'on montre d'un sort : icône, nom, rang requis, caractéristiques.
#[component]
fn SpellSummary(spell: Spell, book: Signal<RuleBook>) -> impl IntoView {
    let (rank, roll, conditions) = book.with_untracked(|book| {
        let catalog = book.catalog();
        let rank = spell.rank.and_then(|rank| {
            let school = book.schools.iter().find(|s| s.id == spell.school)?;
            book.sheet.badge(school.scale?, rank).map(|b| b.name)
        });
        (
            rank,
            spell.roll.as_ref().map(|f| catalog.render_formula(f)),
            spell.conditions.as_ref().map(|c| catalog.describe(c)),
        )
    });
    let details: Vec<String> = [
        rank.map(|r| format!("Rang : {r}")),
        (!spell.cost.is_empty()).then(|| format!("Coût : {}", spell.cost)),
        (!spell.range.is_empty()).then(|| format!("Portée : {}", spell.range)),
        (!spell.duration.is_empty()).then(|| format!("Durée : {}", spell.duration)),
        (!spell.casting_time.is_empty()).then(|| format!("Incantation : {}", spell.casting_time)),
        roll.map(|r| format!("Jet : {r}")),
    ]
    .into_iter()
    .flatten()
    .collect();
    view! {
        <div class="spell-summary">
            <span class="spell-name">
                {(!spell.icon.is_empty()).then(|| view! { <span class="spell-icon" aria-hidden="true">{spell.icon.clone()}</span> })}
                {spell.name.clone()}
            </span>
            {(!details.is_empty()).then(|| view! { <span class="ability-meta">{details.join(" · ")}</span> })}
            {(!spell.effect.is_empty()).then(|| view! { <span class="ability-description">{spell.effect.clone()}</span> })}
            {conditions.map(|c| view! { <span class="ability-description">{format!("Conditions : {c}.")}</span> })}
            {(!spell.restrictions.is_empty()).then(|| view! { <span class="ability-description">{format!("Restrictions : {}", spell.restrictions)}</span> })}
        </div>
    }
}

/// Saisie d'une école (nouvelle si `school` est `None`).
#[component]
fn SchoolEditor(
    campaign: CampaignId,
    school: Option<MagicSchool>,
    book: Signal<RuleBook>,
    usage: u32,
    on_saved: impl Fn(MagicCatalogView) + Copy + Send + Sync + 'static,
    on_close: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let id = school.as_ref().map(|s| s.id);
    let draft = school.as_ref().map(MagicSchool::draft).unwrap_or_default();
    let initial_scale = draft.scale;
    let name = RwSignal::new(draft.name);
    let family = RwSignal::new(draft.family);
    let description = RwSignal::new(draft.description);
    let origin = RwSignal::new(draft.origin);
    let rules = RwSignal::new(draft.rules);
    let scale = RwSignal::new(draft.scale);
    let stat = RwSignal::new(draft.stat);
    let access = RwSignal::new(draft.access);
    let access_note = RwSignal::new(draft.access_note);
    let image = RwSignal::new(school.as_ref().and_then(|s| s.image));
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    let uploading = RwSignal::new(false);
    let confirm_delete = RwSignal::new(false);
    let fail = fail_with(errors, failure);
    let field_error = move |field: &str| error_on(errors, field.into());

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        let draft = SchoolDraft {
            name: name.get_untracked(),
            family: family.get_untracked(),
            description: description.get_untracked(),
            origin: origin.get_untracked(),
            rules: rules.get_untracked(),
            scale: scale.get_untracked(),
            stat: stat.get_untracked(),
            access: access.get_untracked(),
            access_note: access_note.get_untracked(),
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
                    api::put::<_, MagicCatalogView>(&routes::campaign_school(campaign, id), &draft)
                        .await
                }
                None => {
                    api::post::<_, MagicCatalogView>(&routes::campaign_schools(campaign), &draft)
                        .await
                }
            };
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
    let delete = move |_| {
        let Some(id) = id else {
            on_close();
            return;
        };
        busy.set(true);
        spawn_local(async move {
            let result = api::delete_returning::<_, MagicCatalogView>(
                &routes::campaign_school(campaign, id),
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
    let upload = move |file: web_sys::File| {
        let Some(id) = id else {
            return;
        };
        failure.set(None);
        uploading.set(true);
        spawn_local(async move {
            match api::upload_image::<MagicCatalogView>(
                &routes::campaign_school_image(campaign, id),
                &file,
            )
            .await
            {
                Ok(view) => {
                    image.set(
                        view.book
                            .schools
                            .iter()
                            .find(|s| s.id == id)
                            .and_then(|s| s.image),
                    );
                    on_saved(view);
                }
                Err(error) => fail(error),
            }
            uploading.set(false);
        });
    };
    let remove_image = move |_| {
        let Some(id) = id else {
            return;
        };
        uploading.set(true);
        spawn_local(async move {
            match api::delete_returning::<_, MagicCatalogView>(
                &routes::campaign_school_image(campaign, id),
                &Empty {},
            )
            .await
            {
                Ok(view) => {
                    image.set(None);
                    on_saved(view);
                }
                Err(error) => fail(error),
            }
            uploading.set(false);
        });
    };
    let spell_count = move || {
        id.map_or(0, |id| {
            book.with(|b| b.spells.iter().filter(|s| s.school == id).count())
        })
    };

    view! {
        <form class="ability-editor form school-editor" on:submit=submit novalidate>
            <div class="ability-editor-grid">
                <label class="field">
                    <span class="field-label">"Nom"</span>
                    <input class="input" class:invalid=move || field_error("name").is_some() name="name" autocomplete="off" bind:value=name />
                    {move || field_error("name").map(|m| view! { <span class="field-error">{m}</span> })}
                </label>
                <label class="field">
                    <span class="field-label">"Famille"</span>
                    <input class="input" name="family" autocomplete="off" placeholder="Magie élémentaire…" bind:value=family />
                    {move || field_error("family").map(|m| view! { <span class="field-error">{m}</span> })}
                </label>
                <label class="field">
                    <span class="field-label">"Dépend de"</span>
                    <select class="input" name="stat" on:change=move |ev| stat.set(event_target_value(&ev).parse::<StatId>().ok())>
                        <option value="" selected=move || stat.get().is_none()>"Aucune statistique"</option>
                        {move || book.with(|b| b.sheet.stats.clone()).into_iter().map(|option| view! {
                            <option value=option.id.to_string() selected=move || stat.get() == Some(option.id)>{option.name}</option>
                        }).collect_view()}
                    </select>
                    {move || field_error("stat").map(|m| view! { <span class="field-error">{m}</span> })}
                </label>
                <label class="field">
                    <span class="field-label">"Maîtrise"</span>
                    <select class="input" name="scale" on:change=move |ev| scale.set(event_target_value(&ev).parse().ok())>
                        <option value="" selected=move || scale.get().is_none()>"Sans maîtrise"</option>
                        {move || book.with(|b| b.sheet.scales.clone()).into_iter().map(|option| view! {
                            <option value=option.id.to_string() selected=move || scale.get() == Some(option.id)>
                                {format!("Échelle « {} »", option.name)}
                            </option>
                        }).collect_view()}
                    </select>
                    {move || field_error("scale").map(|m| view! { <span class="field-error">{m}</span> })}
                </label>
            </div>
            <Show when=move || id.is_some()>
                <div class="item-image-field">
                    {move || image.get().map(|image: AssetId| view! { <img class="school-image school-image-large" src=routes::asset(image) alt="" /> })}
                    <div class="form-actions">
                        <ImagePicker
                            label=Signal::derive(move || if image.get().is_some() { "Changer l'illustration" } else { "Ajouter une illustration" })
                            on_pick=upload
                            busy=uploading
                        />
                        <Show when=move || image.get().is_some()>
                            <button type="button" class="button button-small" disabled=move || uploading.get() on:click=remove_image>
                                "Retirer l'illustration"
                            </button>
                        </Show>
                    </div>
                </div>
            </Show>
            <TextArea label="Description" value=description field="description" errors=errors placeholder="Ce que permet cette magie." />
            <TextArea label="Origine" value=origin field="origin" errors=errors placeholder="D'où elle vient, qui l'a découverte." />
            <TextArea label="Règles de l'école" value=rules field="rules" errors=errors placeholder="Ce qui la distingue en jeu : contreparties, interdits, rituels." />
            <fieldset class="item-fieldset">
                <legend>"Conditions d'accès"</legend>
                <ConditionEditor book=book value=access empty="Aucune condition vérifiée : tout personnage peut la pratiquer." />
                {move || field_error("access").map(|m| view! { <span class="field-error">{m}</span> })}
                <label class="field">
                    <span class="field-label">"Autres conditions, à votre appréciation"</span>
                    <input class="input" name="access_note" autocomplete="off" placeholder="Avoir survécu à un incendie…" bind:value=access_note />
                    {move || field_error("access_note").map(|m| view! { <span class="field-error">{m}</span> })}
                </label>
            </fieldset>
            <Show when={move || id.is_some() && usage > 0 && scale.get() != initial_scale}>
                <p class="notice notice-info" role="status">
                    {format!("Changer d'échelle efface la maîtrise de {} et le rang requis de ses sorts.", plural(usage, "personnage", "personnages"))}
                </p>
            </Show>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary" disabled=move || busy.get()>
                    {if id.is_some() { "Enregistrer" } else { "Créer l'école" }}
                </button>
                <button type="button" class="button button-small" on:click=move |_| on_close()>"Annuler"</button>
                <Show when=move || id.is_some()>
                    {move || if confirm_delete.get() {
                        view! {
                            <span class="inline-confirm">
                                <button type="button" class="button button-danger button-small" disabled=move || busy.get() on:click=delete>
                                    {format!("Supprimer l'école et ses {}", plural(spell_count() as u32, "sort", "sorts"))}
                                </button>
                                <button type="button" class="button button-small" on:click=move |_| confirm_delete.set(false)>"Garder"</button>
                            </span>
                        }.into_any()
                    } else {
                        view! {
                            <button type="button" class="button button-small" on:click=move |_| confirm_delete.set(true)>"Supprimer…"</button>
                        }.into_any()
                    }}
                </Show>
            </div>
        </form>
    }
}

/// Une zone de texte avec son erreur.
#[component]
fn TextArea(
    label: &'static str,
    value: RwSignal<String>,
    field: &'static str,
    errors: RwSignal<Vec<FieldError>>,
    #[prop(optional)] placeholder: &'static str,
) -> impl IntoView {
    let error = move || error_on(errors, field.into());
    view! {
        <label class="field">
            <span class="field-label">{label}</span>
            <textarea
                class="input"
                class:invalid=move || error().is_some()
                name=field
                rows=2
                placeholder=placeholder
                prop:value=move || value.get()
                on:input=move |ev| value.set(event_target_value(&ev))
            ></textarea>
            {move || error().map(|m| view! { <span class="field-error">{m}</span> })}
        </label>
    }
}

/// Un champ d'une ligne avec son erreur.
#[component]
fn TextInput(
    label: &'static str,
    value: RwSignal<String>,
    field: &'static str,
    errors: RwSignal<Vec<FieldError>>,
    #[prop(optional)] placeholder: &'static str,
) -> impl IntoView {
    let error = move || error_on(errors, field.into());
    view! {
        <label class="field">
            <span class="field-label">{label}</span>
            <input
                class="input"
                class:invalid=move || error().is_some()
                name=field
                autocomplete="off"
                placeholder=placeholder
                bind:value=value
            />
            {move || error().map(|m| view! { <span class="field-error">{m}</span> })}
        </label>
    }
}

/// Saisie d'un sort (nouveau si `spell` est `None`). La formule du jet est
/// vérifiée pendant la frappe.
#[component]
fn SpellEditor(
    campaign: CampaignId,
    school: SchoolId,
    spell: Option<Spell>,
    book: Signal<RuleBook>,
    on_saved: impl Fn(MagicCatalogView) + Copy + Send + Sync + 'static,
    on_close: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let id = spell.as_ref().map(|s| s.id);
    let draft = match &spell {
        Some(spell) => book.with_untracked(|b| spell.draft(&b.catalog())),
        None => SpellDraft::new(school),
    };
    let school = RwSignal::new(draft.school);
    let name = RwSignal::new(draft.name);
    let icon = RwSignal::new(draft.icon);
    let description = RwSignal::new(draft.description);
    let rank = RwSignal::new(draft.rank);
    let cost = RwSignal::new(draft.cost);
    let range = RwSignal::new(draft.range);
    let duration = RwSignal::new(draft.duration);
    let casting_time = RwSignal::new(draft.casting_time);
    let effect = RwSignal::new(draft.effect);
    let roll = RwSignal::new(draft.roll);
    let conditions = RwSignal::new(draft.conditions);
    let restrictions = RwSignal::new(draft.restrictions);
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    let confirm_delete = RwSignal::new(false);
    let fail = fail_with(errors, failure);
    let field_error = move |field: &str| error_on(errors, field.into());

    // Les rangs de l'échelle de l'école choisie.
    let ranks = Memo::new(move |_| {
        let chosen = school.get();
        book.with(|b| {
            b.schools
                .iter()
                .find(|s| s.id == chosen)
                .and_then(|s| s.scale)
                .and_then(|s| b.sheet.scale(s))
                .map(|s| {
                    s.ranks
                        .iter()
                        .map(|r| (r.id, r.name.clone()))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    });
    // Vérification de la formule pendant la frappe.
    let formula = Memo::new(move |_| {
        let text = roll.get();
        if text.trim().is_empty() {
            return None;
        }
        Some(book.with(|b| {
            let catalog = b.catalog();
            catalog
                .parse_formula(&text)
                .map(|f| catalog.render_formula(&f))
                .map_err(|e| e.to_string())
        }))
    });

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        let draft = SpellDraft {
            school: school.get_untracked(),
            name: name.get_untracked(),
            icon: icon.get_untracked(),
            description: description.get_untracked(),
            rank: rank.get_untracked(),
            cost: cost.get_untracked(),
            range: range.get_untracked(),
            duration: duration.get_untracked(),
            casting_time: casting_time.get_untracked(),
            effect: effect.get_untracked(),
            roll: roll.get_untracked(),
            conditions: conditions.get_untracked(),
            restrictions: restrictions.get_untracked(),
        };
        // Même validation que le serveur, pour répondre tout de suite.
        if let Err(invalid) = book.with_untracked(|b| {
            draft
                .clone()
                .validated(SpellId::from_uuid(Uuid::nil()), &b.catalog())
        }) {
            errors.set(invalid.fields);
            return;
        }
        errors.set(Vec::new());
        busy.set(true);
        spawn_local(async move {
            let result = match id {
                Some(id) => {
                    api::put::<_, MagicCatalogView>(&routes::campaign_spell(campaign, id), &draft)
                        .await
                }
                None => {
                    api::post::<_, MagicCatalogView>(&routes::campaign_spells(campaign), &draft)
                        .await
                }
            };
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
    let delete = move |_| {
        let Some(id) = id else {
            on_close();
            return;
        };
        busy.set(true);
        spawn_local(async move {
            let result = api::delete_returning::<_, MagicCatalogView>(
                &routes::campaign_spell(campaign, id),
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

    view! {
        <form class="ability-editor form spell-editor" on:submit=submit novalidate>
            <div class="ability-editor-grid">
                <TextInput label="Nom du sort" value=name field="name" errors=errors />
                <TextInput label="Icône" value=icon field="icon" errors=errors placeholder="🔥" />
                <label class="field">
                    <span class="field-label">"École"</span>
                    <select class="input" name="school" on:change=move |ev| {
                        if let Ok(chosen) = event_target_value(&ev).parse::<SchoolId>() {
                            school.set(chosen);
                            rank.set(None);
                        }
                    }>
                        {move || book.with(|b| b.schools.clone()).into_iter().map(|option| view! {
                            <option value=option.id.to_string() selected=move || school.get() == option.id>{option.name}</option>
                        }).collect_view()}
                    </select>
                    {move || field_error("school").map(|m| view! { <span class="field-error">{m}</span> })}
                </label>
                <label class="field">
                    <span class="field-label">"Rang requis"</span>
                    <select class="input" name="rank" on:change=move |ev| rank.set(event_target_value(&ev).parse::<RankId>().ok())>
                        <option value="" selected=move || rank.get().is_none()>"Aucun"</option>
                        {move || ranks.get().into_iter().map(|(option, label)| view! {
                            <option value=option.to_string() selected=move || rank.get() == Some(option)>{label}</option>
                        }).collect_view()}
                    </select>
                    {move || field_error("rank").map(|m| view! { <span class="field-error">{m}</span> })}
                </label>
                <TextInput label="Coût" value=cost field="cost" errors=errors placeholder="3 points de magie" />
                <TextInput label="Portée" value=range field="range" errors=errors placeholder="20 mètres" />
                <TextInput label="Durée" value=duration field="duration" errors=errors placeholder="Instantanée" />
                <TextInput label="Temps d'incantation" value=casting_time field="casting_time" errors=errors placeholder="1 action" />
            </div>
            <TextArea label="Description" value=description field="description" errors=errors />
            <TextArea label="Effet" value=effect field="effect" errors=errors placeholder="Ce que fait le sort en jeu." />
            <label class="field">
                <span class="field-label">"Jet de l'effet (facultatif)"</span>
                <input
                    class="input"
                    class:invalid=move || field_error("roll").is_some() || formula.with(|f| matches!(f, Some(Err(_))))
                    name="roll"
                    autocomplete="off"
                    placeholder="2d6 + [magie] / 10"
                    bind:value=roll
                />
                <span class="field-hint">
                    "Un lancer de dés où entrent des valeurs entre crochets : [Force] (une statistique), "
                    "[niveau], [maîtrise] (dans cette école), [magie] (la statistique de l'école). "
                    "Multipliez ou divisez-les par un nombre : 2 * [niveau], [Intelligence] / 10."
                </span>
                {move || match formula.get() {
                    Some(Ok(text)) => Some(view! { <span class="field-ok">{format!("Formule valide : {text}")}</span> }.into_any()),
                    Some(Err(message)) => Some(view! { <span class="field-error">{message}</span> }.into_any()),
                    None => None,
                }}
                {move || field_error("roll").map(|m| view! { <span class="field-error">{m}</span> })}
            </label>
            <fieldset class="item-fieldset">
                <legend>"Conditions pour le lancer"</legend>
                <ConditionEditor book=book value=conditions empty="Aucune condition en plus de la maîtrise." />
                {move || field_error("conditions").map(|m| view! { <span class="field-error">{m}</span> })}
            </fieldset>
            <TextArea label="Restrictions" value=restrictions field="restrictions" errors=errors placeholder="Une fois par jour, jamais en armure…" />
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary" disabled=move || busy.get()>
                    {if id.is_some() { "Enregistrer" } else { "Créer le sort" }}
                </button>
                <button type="button" class="button button-small" on:click=move |_| on_close()>"Annuler"</button>
                <Show when=move || id.is_some()>
                    {move || if confirm_delete.get() {
                        view! {
                            <span class="inline-confirm">
                                <button type="button" class="button button-danger button-small" disabled=move || busy.get() on:click=delete>"Supprimer le sort"</button>
                                <button type="button" class="button button-small" on:click=move |_| confirm_delete.set(false)>"Garder"</button>
                            </span>
                        }.into_any()
                    } else {
                        view! { <button type="button" class="button button-small" on:click=move |_| confirm_delete.set(true)>"Supprimer…"</button> }.into_any()
                    }}
                </Show>
            </div>
        </form>
    }
}

// --- États ---

/// Onglet « États » de la campagne, côté MJ.
#[component]
pub fn StatesPanel(campaign: CampaignId, #[prop(into)] active: Signal<bool>) -> impl IntoView {
    let auth = use_auth();
    let catalog = RwSignal::new(None::<MagicCatalogView>);
    let failure = RwSignal::new(None::<ClientError>);
    let creating = RwSignal::new(false);
    let editing = RwSignal::new(None::<StateId>);
    let seeding = RwSignal::new(false);
    load_catalog(campaign, active, catalog, failure);
    let book = book_of(catalog);
    let on_saved = move |view: MagicCatalogView| catalog.set(Some(view));
    let states = Memo::new(move |_| {
        catalog.with(|c| {
            c.as_ref()
                .map(|c| c.book.states.clone())
                .unwrap_or_default()
        })
    });
    let usage = move |id: StateId| {
        catalog.with_untracked(|c| {
            c.as_ref()
                .and_then(|c| c.state_usage.get(&id).copied())
                .unwrap_or(0)
        })
    };
    let seed = move |_| {
        seeding.set(true);
        spawn_local(async move {
            match api::post::<_, MagicCatalogView>(
                &routes::campaign_states_seed(campaign),
                &Empty {},
            )
            .await
            {
                Ok(view) => catalog.set(Some(view)),
                Err(error) => {
                    auth.handle(&error);
                    failure.set(Some(error));
                }
            }
            seeding.set(false);
        });
    };

    view! {
        {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
        <Show when=move || catalog.with(Option::is_none) && failure.with(Option::is_none)>
            <Loading />
        </Show>
        <Show when=move || catalog.with(Option::is_some)>
            <section class="panel states-panel">
                <div class="panel-heading">
                    <h2>"États"</h2>
                    <Show when=move || !creating.get()>
                        <button
                            type="button"
                            class="button"
                            disabled={move || states.with(|s| s.len() >= STATES_MAX)}
                            on:click=move |_| {
                                editing.set(None);
                                creating.set(true);
                            }
                        >
                            "Nouvel état"
                        </button>
                    </Show>
                </div>
                <p class="muted">
                    "Empoisonné, béni, épuisé… Posez-les sur les personnages depuis leur fiche. Leurs effets "
                    "s'ajoutent à ceux de l'équipement ; les conditions des sorts et des rangs peuvent en tenir compte."
                </p>
                <Show when=move || creating.get()>
                    <StateEditor campaign=campaign state=None book=book usage=0 on_saved=on_saved on_close=move || creating.set(false) />
                </Show>
                <Show when=move || states.with(Vec::is_empty) && !creating.get()>
                    <div class="empty-state">
                        <p class="muted">"Aucun état pour l'instant."</p>
                        <button type="button" class="button" disabled=move || seeding.get() on:click=seed>
                            "Ajouter les états de départ (Empoisonné, Béni…)"
                        </button>
                    </div>
                </Show>
                <ul class="ability-catalog state-list">
                    {move || states.get().into_iter().map(|definition| {
                        let id = definition.id;
                        let used = usage(id);
                        let shown = definition.clone();
                        view! {
                            <li class="ability-item">
                                <Show
                                    when=move || editing.get() == Some(id)
                                    fallback={
                                        let shown = shown.clone();
                                        move || {
                                            let effects = book.with_untracked(|b| modifiers_text(&b.sheet, &shown.modifiers));
                                            view! {
                                                <div class="ability-summary">
                                                    <StateChip badge=badge_of(&shown) />
                                                    <div class="ability-text">
                                                        <span class="ability-meta">
                                                            {shown.kind.label()}
                                                            {(!shown.duration.is_empty()).then(|| format!(" · {}", shown.duration))}
                                                            {(used > 0).then(|| format!(" · {}", plural(used, "personnage", "personnages")))}
                                                        </span>
                                                        {(!shown.description.is_empty()).then(|| view! { <span class="ability-description">{shown.description.clone()}</span> })}
                                                        {(!effects.is_empty()).then(|| view! { <span class="ability-description">{format!("Effets : {effects}")}</span> })}
                                                    </div>
                                                    <button type="button" class="button button-small" on:click=move |_| {
                                                        creating.set(false);
                                                        editing.set(Some(id));
                                                    }>"Modifier"</button>
                                                </div>
                                            }
                                        }
                                    }
                                >
                                    <StateEditor campaign=campaign state=Some(definition.clone()) book=book usage=used on_saved=on_saved on_close=move || editing.set(None) />
                                </Show>
                            </li>
                        }
                    }).collect_view()}
                </ul>
            </section>
        </Show>
    }
}

fn badge_of(state: &StateDefinition) -> StateBadge {
    StateBadge {
        id: state.id,
        kind: state.kind,
        name: state.name.clone(),
        icon: state.icon.clone(),
        color: state.color.clone(),
        description: state.description.clone(),
        duration: state.duration.clone(),
        note: String::new(),
    }
}

/// Les effets d'un état en clair : « Force −1 rang, Agilité −10 ».
fn modifiers_text(sheet: &jdr_core::StatSheet, modifiers: &[StatModifier]) -> String {
    modifiers
        .iter()
        .map(|m| {
            let name = sheet.stat(m.stat).map_or("?", |s| s.name.as_str());
            let mut parts = Vec::new();
            if m.ranks != 0 {
                parts.push(format!(
                    "{:+} {}",
                    m.ranks,
                    if m.ranks.abs() > 1 { "rangs" } else { "rang" }
                ));
            }
            if m.value != 0 {
                parts.push(format!("{:+} (valeur interne)", m.value));
            }
            format!("{name} {}", parts.join(", "))
        })
        .collect::<Vec<_>>()
        .join(" ; ")
}

/// Une pastille d'état : icône, nom, couleur.
#[component]
pub fn StateChip(badge: StateBadge) -> impl IntoView {
    let style = (!badge.color.is_empty()).then(|| format!("--state-color: {}", badge.color));
    let title = [
        badge.description.clone(),
        badge.duration.clone(),
        badge.note.clone(),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" — ");
    view! {
        <span class="state-chip" style=style title=title>
            {(!badge.icon.is_empty()).then(|| view! { <span aria-hidden="true">{badge.icon.clone()}</span> })}
            {badge.name.clone()}
        </span>
    }
}

/// Ligne d'effet dans l'éditeur d'un état.
#[derive(Debug, Clone, Copy)]
struct ModifierRow {
    key: u32,
    stat: RwSignal<Option<StatId>>,
    ranks: RwSignal<String>,
    value: RwSignal<String>,
}

#[component]
fn StateEditor(
    campaign: CampaignId,
    state: Option<StateDefinition>,
    book: Signal<RuleBook>,
    usage: u32,
    on_saved: impl Fn(MagicCatalogView) + Copy + Send + Sync + 'static,
    on_close: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let id = state.as_ref().map(|s| s.id);
    let draft = state
        .as_ref()
        .map(StateDefinition::draft)
        .unwrap_or_default();
    let kind = RwSignal::new(draft.kind);
    let name = RwSignal::new(draft.name);
    let icon = RwSignal::new(draft.icon);
    let color = RwSignal::new(if draft.color.is_empty() {
        "#7a6a55".to_owned()
    } else {
        draft.color
    });
    let description = RwSignal::new(draft.description);
    let duration = RwSignal::new(draft.duration);
    let next = StoredValue::new(0u32);
    let row = move |stat: Option<StatId>, ranks: i32, value: i32| {
        let key = next.get_value();
        next.set_value(key + 1);
        ModifierRow {
            key,
            stat: RwSignal::new(stat),
            ranks: RwSignal::new(if ranks == 0 {
                String::new()
            } else {
                ranks.to_string()
            }),
            value: RwSignal::new(if value == 0 {
                String::new()
            } else {
                value.to_string()
            }),
        }
    };
    let modifiers = RwSignal::new(
        draft
            .modifiers
            .iter()
            .map(|m| row(Some(m.stat), m.ranks, m.value))
            .collect::<Vec<_>>(),
    );
    let internal = Memo::new(move |_| book.with(|b| b.sheet.internal_values));
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    let confirm_delete = RwSignal::new(false);
    let fail = fail_with(errors, failure);
    let field_error = move |field: &str| error_on(errors, field.into());

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        let mut local = Vec::new();
        let rows: Vec<StatModifier> = modifiers.with_untracked(|rows| {
            rows.iter()
                .enumerate()
                .filter_map(|(index, row)| {
                    let stat = row.stat.get_untracked()?;
                    let mut number = |text: String, field: &str| {
                        parse_value(&text).unwrap_or_else(|()| {
                            local.push(FieldError {
                                field: format!("modifiers.{index}.{field}"),
                                message: "Un nombre entier, ou rien.".into(),
                            });
                            None
                        })
                    };
                    let ranks = number(row.ranks.get_untracked(), "ranks").unwrap_or(0);
                    let value = number(row.value.get_untracked(), "value").unwrap_or(0);
                    Some(StatModifier { stat, ranks, value })
                })
                .collect()
        });
        if !local.is_empty() {
            errors.set(local);
            return;
        }
        let draft = StateDraft {
            kind: kind.get_untracked(),
            name: name.get_untracked(),
            icon: icon.get_untracked(),
            color: color.get_untracked(),
            description: description.get_untracked(),
            duration: duration.get_untracked(),
            modifiers: rows,
        };
        if let Err(invalid) = book.with_untracked(|b| {
            draft
                .clone()
                .validated(StateId::from_uuid(Uuid::nil()), &b.sheet)
        }) {
            errors.set(invalid.fields);
            return;
        }
        errors.set(Vec::new());
        busy.set(true);
        spawn_local(async move {
            let result = match id {
                Some(id) => {
                    api::put::<_, MagicCatalogView>(&routes::campaign_state(campaign, id), &draft)
                        .await
                }
                None => {
                    api::post::<_, MagicCatalogView>(&routes::campaign_states(campaign), &draft)
                        .await
                }
            };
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
    let delete = move |_| {
        let Some(id) = id else {
            on_close();
            return;
        };
        busy.set(true);
        spawn_local(async move {
            let result = api::delete_returning::<_, MagicCatalogView>(
                &routes::campaign_state(campaign, id),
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

    view! {
        <form class="ability-editor form state-editor" on:submit=submit novalidate>
            <div class="ability-editor-grid">
                <label class="field">
                    <span class="field-label">"Genre"</span>
                    <select class="input" on:change=move |ev| {
                        if let Some(chosen) = StateKind::from_code(&event_target_value(&ev)) {
                            kind.set(chosen);
                        }
                    }>
                        {StateKind::ALL.into_iter().map(|option| view! {
                            <option value=option.code() selected=move || kind.get() == option>{option.label()}</option>
                        }).collect_view()}
                    </select>
                </label>
                <TextInput label="Nom" value=name field="name" errors=errors />
                <TextInput label="Icône" value=icon field="icon" errors=errors placeholder="☠" />
                <label class="field">
                    <span class="field-label">"Couleur"</span>
                    <input class="input input-color" type="color" name="color" bind:value=color />
                    {move || field_error("color").map(|m| view! { <span class="field-error">{m}</span> })}
                </label>
                <TextInput label="Durée habituelle" value=duration field="duration" errors=errors placeholder="Jusqu'au prochain repos" />
            </div>
            <TextArea label="Description" value=description field="description" errors=errors />
            <fieldset class="item-fieldset">
                <legend>"Effets sur les statistiques"</legend>
                <Show when=move || internal.get()>
                    <p class="field-hint">"Sans valeur interne, la valeur suit le rang atteint (celle du nouveau rang, moins celle de l'ancien)."</p>
                </Show>
                <ul class="modifier-rows">
                    <For each=move || modifiers.get() key=|row| row.key let:row>
                        <li class="modifier-row">
                            <select class="input" aria-label="Statistique" on:change=move |ev| row.stat.set(event_target_value(&ev).parse().ok())>
                                <option value="" selected=move || row.stat.get().is_none()>"— statistique —"</option>
                                {move || book.with(|b| b.sheet.stats.clone()).into_iter().map(|option| view! {
                                    <option value=option.id.to_string() selected=move || row.stat.get() == Some(option.id)>{option.name}</option>
                                }).collect_view()}
                            </select>
                            <label class="condition-number">
                                <span>"rangs"</span>
                                <input class="input" inputmode="numeric" placeholder="−1" bind:value=row.ranks />
                            </label>
                            <Show when=move || internal.get()>
                                <label class="condition-number">
                                    <span>"valeur interne"</span>
                                    <input class="input" inputmode="numeric" placeholder="−10" bind:value=row.value />
                                </label>
                            </Show>
                            <button type="button" class="button button-small" on:click=move |_| modifiers.update(|rows| rows.retain(|r| r.key != row.key))>
                                "Retirer"
                            </button>
                        </li>
                    </For>
                </ul>
                {move || errors.with(|e| e.iter().filter(|e| e.field.starts_with("modifiers")).map(|e| e.message.clone()).collect::<Vec<_>>()).into_iter().map(|m| view! {
                    <span class="field-error">{m}</span>
                }).collect_view()}
                <button type="button" class="button button-small" on:click=move |_| modifiers.update(|rows| rows.push(row(None, 0, 0)))>
                    "Ajouter un effet"
                </button>
            </fieldset>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary" disabled=move || busy.get()>
                    {if id.is_some() { "Enregistrer" } else { "Créer l'état" }}
                </button>
                <button type="button" class="button button-small" on:click=move |_| on_close()>"Annuler"</button>
                <Show when=move || id.is_some()>
                    {move || if confirm_delete.get() {
                        view! {
                            <span class="inline-confirm">
                                <button type="button" class="button button-danger button-small" disabled=move || busy.get() on:click=delete>
                                    {if usage > 0 { format!("Supprimer (retiré de {})", plural(usage, "personnage", "personnages")) } else { "Supprimer définitivement".to_owned() }}
                                </button>
                                <button type="button" class="button button-small" on:click=move |_| confirm_delete.set(false)>"Garder"</button>
                            </span>
                        }.into_any()
                    } else {
                        view! { <button type="button" class="button button-small" on:click=move |_| confirm_delete.set(true)>"Supprimer…"</button> }.into_any()
                    }}
                </Show>
            </div>
        </form>
    }
}

// --- Fiche d'un personnage (MJ) ---

#[derive(Debug, Clone, Copy)]
struct SchoolRow {
    school: SchoolId,
    rank: RwSignal<Option<RankId>>,
    value: RwSignal<String>,
}

#[derive(Debug, Clone, Copy)]
struct SpellRow {
    spell: SpellId,
    note: RwSignal<String>,
}

#[derive(Debug, Clone, Copy)]
struct StateRow {
    state: StateId,
    note: RwSignal<String>,
}

/// Magie, états et progression d'un personnage, dans sa fiche (MJ).
#[component]
pub fn CharacterRulesEditor(campaign: CampaignId, character: CharacterId) -> impl IntoView {
    let auth = use_auth();
    let catalog = RwSignal::new(None::<MagicCatalogView>);
    let rules = RwSignal::new(None::<CharacterRulesView>);
    let schools = RwSignal::new(Vec::<SchoolRow>::new());
    let spells = RwSignal::new(Vec::<SpellRow>::new());
    let states = RwSignal::new(Vec::<StateRow>::new());
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    let saved = RwSignal::new(None::<&'static str>);
    let last_roll = RwSignal::new(None::<DiceRollView>);
    let book = book_of(catalog);
    // Les lignes appartiennent à l'éditeur, pas au bloc qui les a créées
    // (un menu d'ajout disparaît quand il n'a plus rien à proposer).
    let owner = StoredValue::new(Owner::current().expect("un éditeur a un propriétaire"));

    // Chaque partie se recharge seule : enregistrer la magie ne doit pas
    // effacer des états posés mais pas encore enregistrés, et inversement.
    let fill_magic = move |view: &CharacterRulesView| {
        owned(owner, || {
            schools.set(
                view.magic
                    .schools
                    .iter()
                    .map(|s| SchoolRow {
                        school: s.school,
                        rank: RwSignal::new(s.rank),
                        value: RwSignal::new(s.value.map(|v| v.to_string()).unwrap_or_default()),
                    })
                    .collect(),
            );
            spells.set(
                view.magic
                    .spells
                    .iter()
                    .map(|s| SpellRow {
                        spell: s.spell,
                        note: RwSignal::new(s.note.clone()),
                    })
                    .collect(),
            );
        })
    };
    let fill_states = move |view: &CharacterRulesView| {
        owned(owner, || {
            states.set(
                view.states
                    .iter()
                    .map(|s| StateRow {
                        state: s.state,
                        note: RwSignal::new(s.note.clone()),
                    })
                    .collect(),
            );
        })
    };

    spawn_local(async move {
        let loaded = async {
            let magic = api::get::<MagicCatalogView>(&routes::campaign_magic(campaign)).await?;
            let view = api::get::<CharacterRulesView>(&routes::campaign_character_rules(
                campaign, character,
            ))
            .await?;
            Ok::<_, ClientError>((magic, view))
        }
        .await;
        match loaded {
            Ok((magic, view)) => {
                fill_magic(&view);
                fill_states(&view);
                catalog.set(Some(magic));
                rules.set(Some(view));
            }
            Err(error) => {
                auth.handle(&error);
                failure.set(Some(error));
            }
        }
    });

    let fail = fail_with(errors, failure);
    let internal = Memo::new(move |_| book.with(|b| b.sheet.internal_values));
    let school_options = Memo::new(move |_| {
        let taken: Vec<SchoolId> = schools.with(|rows| rows.iter().map(|r| r.school).collect());
        book.with(|b| {
            b.schools
                .iter()
                .filter(|s| !taken.contains(&s.id))
                .map(|s| (s.id, s.name.clone()))
                .collect::<Vec<_>>()
        })
    });
    let spell_options = Memo::new(move |_| {
        let taken: Vec<SpellId> = spells.with(|rows| rows.iter().map(|r| r.spell).collect());
        book.with(|b| {
            b.spells
                .iter()
                .filter(|s| !taken.contains(&s.id))
                .map(|s| {
                    let school = b
                        .schools
                        .iter()
                        .find(|x| x.id == s.school)
                        .map_or("", |x| x.name.as_str());
                    (s.id, format!("{} ({school})", s.name))
                })
                .collect::<Vec<_>>()
        })
    });
    let state_options = Memo::new(move |_| {
        let taken: Vec<StateId> = states.with(|rows| rows.iter().map(|r| r.state).collect());
        book.with(|b| {
            b.states
                .iter()
                .filter(|s| !taken.contains(&s.id))
                .map(|s| (s.id, s.name.clone()))
                .collect::<Vec<_>>()
        })
    });

    let save_magic = move |_| {
        failure.set(None);
        saved.set(None);
        let mut local = Vec::new();
        let magic = CharacterMagic {
            schools: schools.with_untracked(|rows| {
                rows.iter()
                    .enumerate()
                    .map(|(index, row)| CharacterSchool {
                        school: row.school,
                        rank: row.rank.get_untracked(),
                        value: parse_value(&row.value.get_untracked()).unwrap_or_else(|()| {
                            local.push(FieldError {
                                field: format!("schools.{index}.value"),
                                message: "Un nombre entier, ou rien.".into(),
                            });
                            None
                        }),
                    })
                    .collect()
            }),
            spells: spells.with_untracked(|rows| {
                rows.iter()
                    .map(|row| CharacterSpell {
                        spell: row.spell,
                        note: row.note.get_untracked(),
                    })
                    .collect()
            }),
        };
        if !local.is_empty() {
            errors.set(local);
            return;
        }
        errors.set(Vec::new());
        busy.set(true);
        spawn_local(async move {
            match api::put::<_, CharacterRulesView>(
                &routes::campaign_character_magic(campaign, character),
                &magic,
            )
            .await
            {
                Ok(view) => {
                    fill_magic(&view);
                    rules.set(Some(view));
                    saved.set(Some("Magie enregistrée."));
                }
                Err(error) => fail(error),
            }
            busy.set(false);
        });
    };
    let save_states = move |_| {
        failure.set(None);
        saved.set(None);
        let entries: Vec<CharacterState> = states.with_untracked(|rows| {
            rows.iter()
                .map(|row| CharacterState {
                    state: row.state,
                    note: row.note.get_untracked(),
                })
                .collect()
        });
        busy.set(true);
        spawn_local(async move {
            match api::put::<_, CharacterRulesView>(
                &routes::campaign_character_states(campaign, character),
                &entries,
            )
            .await
            {
                Ok(view) => {
                    fill_states(&view);
                    rules.set(Some(view));
                    saved.set(Some("États enregistrés."));
                }
                Err(error) => fail(error),
            }
            busy.set(false);
        });
    };
    let cast = move |spell: SpellId| {
        failure.set(None);
        spawn_local(async move {
            let request = SpellCast {
                visibility: RollVisibility::Public,
            };
            match api::post::<_, DiceRollView>(
                &routes::campaign_spell_cast(campaign, character, spell),
                &request,
            )
            .await
            {
                Ok(roll) => last_roll.set(Some(roll)),
                Err(error) => fail(error),
            }
        });
    };

    let school_name = move |id: SchoolId| {
        book.with(|b| {
            b.schools
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.name.clone())
                .unwrap_or_default()
        })
    };
    let school_ranks = move |id: SchoolId| {
        book.with(|b| {
            b.schools
                .iter()
                .find(|s| s.id == id)
                .and_then(|s| s.scale)
                .and_then(|s| b.sheet.scale(s))
                .map(|s| {
                    s.ranks
                        .iter()
                        .map(|r| (r.id, r.name.clone()))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    };
    let spell_view = move |id: SpellId| {
        rules.with(|r| {
            r.as_ref()
                .and_then(|r| r.view.spells.iter().find(|s| s.id == id).cloned())
        })
    };
    let spell_name = move |id: SpellId| {
        book.with(|b| {
            b.spells
                .iter()
                .find(|s| s.id == id)
                .map(|s| {
                    if s.icon.is_empty() {
                        s.name.clone()
                    } else {
                        format!("{} {}", s.icon, s.name)
                    }
                })
                .unwrap_or_default()
        })
    };
    let state_badge =
        move |id: StateId| book.with(|b| b.states.iter().find(|s| s.id == id).map(badge_of));

    view! {
        <section class="panel form character-rules">
            <h2>"Magie, états et progression"</h2>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <Show when=move || rules.with(Option::is_none) && failure.with(Option::is_none)>
                <Loading />
            </Show>
            <Show when=move || rules.with(Option::is_some)>
                {move || {
                    let progress = rules.with(|r| r.as_ref().map(|r| r.progress.clone()).unwrap_or_default());
                    (!progress.is_empty()).then(|| view! {
                        <div class="progress-block">
                            <h3>"Progression"</h3>
                            <ul class="progress-lines">
                                {progress.into_iter().map(|line| view! {
                                    <li class="progress-line" class:ready=line.progress.ready>
                                        <span class="progress-subject">{line.subject.clone()}</span>
                                        <span>{format!("{} → {}", line.current.clone().unwrap_or_else(|| "non évalué".into()), line.progress.next)}</span>
                                        {if line.progress.ready {
                                            view! { <span class="progress-status">"✓ peut progresser"</span> }.into_any()
                                        } else {
                                            view! { <span class="progress-status muted">{format!("manque : {}", line.progress.missing.clone().unwrap_or_default())}</span> }.into_any()
                                        }}
                                    </li>
                                }).collect_view()}
                            </ul>
                        </div>
                    })
                }}
                <div class="magic-block">
                    <h3>"Écoles pratiquées"</h3>
                    <ul class="ability-entries">
                        <For each=move || schools.get() key=|row| row.school let:row>
                            <li class="ability-entry">
                                <span class="ability-name">{school_name(row.school)}</span>
                                <select class="input" aria-label="Maîtrise" on:change=move |ev| row.rank.set(event_target_value(&ev).parse().ok())>
                                    <option value="" selected=move || row.rank.get().is_none()>"Non évaluée"</option>
                                    {school_ranks(row.school).into_iter().map(|(id, name)| view! {
                                        <option value=id.to_string() selected=move || row.rank.get() == Some(id)>{name}</option>
                                    }).collect_view()}
                                </select>
                                <Show when=move || internal.get()>
                                    <input class="input input-narrow" inputmode="numeric" aria-label="Valeur interne" placeholder="valeur" bind:value=row.value />
                                </Show>
                                <button type="button" class="button button-small" on:click=move |_| schools.update(|rows| rows.retain(|r| r.school != row.school))>"Retirer"</button>
                            </li>
                        </For>
                    </ul>
                    <Show when=move || !school_options.with(Vec::is_empty)>
                        <select class="input ability-add" aria-label="Ajouter une école" on:change=move |ev| {
                            if let Ok(id) = event_target_value(&ev).parse::<SchoolId>() {
                                let row = owned(owner, || SchoolRow { school: id, rank: RwSignal::new(None), value: RwSignal::new(String::new()) });
                                schools.update(|rows| rows.push(row));
                            }
                            // Le menu revient sur son invite.
                            event_target::<web_sys::HtmlSelectElement>(&ev).set_value("");
                        }>
                            <option value="" selected=true>"Ajouter une école…"</option>
                            {move || school_options.get().into_iter().map(|(id, name)| view! { <option value=id.to_string()>{name}</option> }).collect_view()}
                        </select>
                    </Show>
                    <h3>"Sorts connus"</h3>
                    <ul class="ability-entries spell-entries">
                        <For each=move || spells.get() key=|row| row.spell let:row>
                            {
                                let view_of = move || spell_view(row.spell);
                                view! {
                                    <li class="ability-entry spell-entry">
                                        <span class="ability-name">{spell_name(row.spell)}</span>
                                        {move || view_of().map(|v| if v.access.usable {
                                            view! { <span class="spell-access usable">"peut le lancer"</span> }.into_any()
                                        } else {
                                            view! { <span class="spell-access blocked" title=v.access.reasons.join(" ")>{format!("ne peut pas : {}", v.access.reasons.join(" "))}</span> }.into_any()
                                        })}
                                        {move || view_of().and_then(|v| v.resolved).map(|roll| view! {
                                            <button type="button" class="button button-small" on:click=move |_| cast(row.spell)>{format!("Lancer ({roll})")}</button>
                                        })}
                                        <input class="input" aria-label="Note" placeholder="Note (appris auprès de…)" bind:value=row.note />
                                        <button type="button" class="button button-small" on:click=move |_| spells.update(|rows| rows.retain(|r| r.spell != row.spell))>"Retirer"</button>
                                    </li>
                                }
                            }
                        </For>
                    </ul>
                    <Show when=move || !spell_options.with(Vec::is_empty)>
                        <select class="input ability-add" aria-label="Ajouter un sort" on:change=move |ev| {
                            if let Ok(id) = event_target_value(&ev).parse::<SpellId>() {
                                let row = owned(owner, || SpellRow { spell: id, note: RwSignal::new(String::new()) });
                                spells.update(|rows| rows.push(row));
                            }
                            // Le menu revient sur son invite.
                            event_target::<web_sys::HtmlSelectElement>(&ev).set_value("");
                        }>
                            <option value="" selected=true>"Ajouter un sort connu…"</option>
                            {move || spell_options.get().into_iter().map(|(id, name)| view! { <option value=id.to_string()>{name}</option> }).collect_view()}
                        </select>
                    </Show>
                    {move || errors.with(|e| e.iter().map(|e| e.message.clone()).collect::<Vec<_>>()).into_iter().map(|m| view! { <span class="field-error">{m}</span> }).collect_view()}
                    <div class="form-actions">
                        <button type="button" class="button button-primary" disabled=move || busy.get() on:click=save_magic>"Enregistrer la magie"</button>
                    </div>
                    {move || last_roll.get().map(|roll| view! {
                        <p class="notice notice-success" role="status">{format!("{} : {} = {}", roll.label, roll.roll.expression, roll.roll.total)}</p>
                    })}
                </div>
                <div class="states-block">
                    <h3>"États"</h3>
                    <ul class="ability-entries">
                        <For each=move || states.get() key=|row| row.state let:row>
                            <li class="ability-entry">
                                {move || state_badge(row.state).map(|badge| view! { <StateChip badge=badge /> })}
                                <input class="input" aria-label="Note" placeholder="Jusqu'à l'aube…" bind:value=row.note />
                                <button type="button" class="button button-small" on:click=move |_| states.update(|rows| rows.retain(|r| r.state != row.state))>"Retirer"</button>
                            </li>
                        </For>
                    </ul>
                    <Show when=move || !state_options.with(Vec::is_empty)>
                        <select class="input ability-add" aria-label="Ajouter un état" on:change=move |ev| {
                            if let Ok(id) = event_target_value(&ev).parse::<StateId>() {
                                let row = owned(owner, || StateRow { state: id, note: RwSignal::new(String::new()) });
                                states.update(|rows| rows.push(row));
                            }
                            // Le menu revient sur son invite.
                            event_target::<web_sys::HtmlSelectElement>(&ev).set_value("");
                        }>
                            <option value="" selected=true>"Poser un état…"</option>
                            {move || state_options.get().into_iter().map(|(id, name)| view! { <option value=id.to_string()>{name}</option> }).collect_view()}
                        </select>
                    </Show>
                    <div class="form-actions">
                        <button type="button" class="button button-primary" disabled=move || busy.get() on:click=save_states>"Enregistrer les états"</button>
                    </div>
                </div>
                {move || saved.get().map(|message| view! { <p class="notice notice-success" role="status">{message}</p> })}
            </Show>
        </section>
    }
}

// --- Vue du joueur ---

/// La magie et les états d'un personnage, vus par son joueur : il lance les
/// sorts auxquels il a accès.
#[component]
pub fn PlayerMagic(
    campaign: CampaignId,
    character: CharacterId,
    #[prop(into)] magic: Signal<MagicView>,
    #[prop(into)] states: Signal<Vec<StateBadge>>,
) -> impl IntoView {
    let auth = use_auth();
    // Les lancers privés sont-ils permis ?
    let private_allowed = RwSignal::new(false);
    spawn_local(async move {
        if let Ok(rules) = api::get::<DiceRules>(&routes::player_dice_rules(campaign)).await {
            private_allowed.set(rules.players_roll_privately);
        }
    });
    let last_roll = RwSignal::new(None::<DiceRollView>);
    let failure = RwSignal::new(None::<ClientError>);
    let private = RwSignal::new(false);
    let cast = move |spell: SpellId| {
        failure.set(None);
        let visibility = if private.get_untracked() {
            RollVisibility::Private
        } else {
            RollVisibility::Public
        };
        spawn_local(async move {
            match api::post::<_, DiceRollView>(
                &routes::player_spell_cast(campaign, character, spell),
                &SpellCast { visibility },
            )
            .await
            {
                Ok(roll) => last_roll.set(Some(roll)),
                Err(error) => {
                    auth.handle(&error);
                    failure.set(Some(error));
                }
            }
        });
    };

    view! {
        <Show when=move || !states.with(Vec::is_empty)>
            <section class="character-states" aria-label="États">
                <h3>"États"</h3>
                <ul class="state-badges">
                    {move || states.get().into_iter().map(|badge| {
                        let note = badge.note.clone();
                        view! {
                            <li>
                                <StateChip badge=badge.clone() />
                                {(!badge.description.is_empty()).then(|| view! { <span class="muted">{format!(" {}", badge.description)}</span> })}
                                {(!note.is_empty()).then(|| view! { <span class="muted">{format!(" ({note})")}</span> })}
                            </li>
                        }
                    }).collect_view()}
                </ul>
            </section>
        </Show>
        <Show when=move || magic.with(|m| !m.schools.is_empty() || !m.spells.is_empty())>
            <section class="character-magic" aria-label="Magie">
                <h3>"Magie"</h3>
                <ul class="school-badges">
                    {move || magic.get().schools.into_iter().map(|school| view! {
                        <li class="school-card">
                            {school.image.map(|image| view! { <img class="school-image" src=routes::asset(image) alt="" loading="lazy" /> })}
                            <div>
                                <span class="ability-name">{school.name.clone()}</span>
                                <span class="ability-meta">
                                    {school.mastery.as_ref().map_or_else(|| if school.practiced { "Maîtrise non évaluée".to_owned() } else { "Non pratiquée".to_owned() }, |m| format!("Maîtrise : {}", m.name))}
                                    {school.stat.as_ref().map(|s| format!(" · dépend de {s}"))}
                                </span>
                                {(!school.description.is_empty()).then(|| view! { <span class="ability-description">{school.description.clone()}</span> })}
                            </div>
                        </li>
                    }).collect_view()}
                </ul>
                <Show when=move || private_allowed.get()>
                    <label class="choice">
                        <input type="checkbox" prop:checked=move || private.get() on:change=move |ev| private.set(event_target_checked(&ev)) />
                        <span>"Lancer en privé (seul le MJ voit le résultat)"</span>
                    </label>
                </Show>
                <ul class="spell-list player-spells">
                    {move || magic.get().spells.into_iter().map(|spell| {
                        let id = spell.id;
                        let details: Vec<String> = [
                            spell.rank.as_ref().map(|r| format!("Rang : {}", r.name)),
                            (!spell.cost.is_empty()).then(|| format!("Coût : {}", spell.cost)),
                            (!spell.range.is_empty()).then(|| format!("Portée : {}", spell.range)),
                            (!spell.duration.is_empty()).then(|| format!("Durée : {}", spell.duration)),
                            (!spell.casting_time.is_empty()).then(|| format!("Incantation : {}", spell.casting_time)),
                            spell.roll.as_ref().map(|r| format!("Jet : {r}")),
                        ].into_iter().flatten().collect();
                        let has_roll = spell.roll.is_some();
                        let usable = spell.access.usable;
                        view! {
                            <li class="spell-item" class:blocked=!usable>
                                <div class="spell-summary">
                                    <span class="spell-name">
                                        {(!spell.icon.is_empty()).then(|| view! { <span class="spell-icon" aria-hidden="true">{spell.icon.clone()}</span> })}
                                        {spell.name.clone()}
                                    </span>
                                    {(!details.is_empty()).then(|| view! { <span class="ability-meta">{details.join(" · ")}</span> })}
                                    {(!spell.effect.is_empty()).then(|| view! { <span class="ability-description">{spell.effect.clone()}</span> })}
                                    {(!spell.description.is_empty()).then(|| view! { <span class="ability-description">{spell.description.clone()}</span> })}
                                    {spell.conditions.as_ref().map(|c| view! { <span class="ability-description">{format!("Conditions : {c}.")}</span> })}
                                    {(!spell.restrictions.is_empty()).then(|| view! { <span class="ability-description">{format!("Restrictions : {}", spell.restrictions)}</span> })}
                                    {(!usable).then(|| view! { <span class="spell-access blocked">{format!("Vous ne pouvez pas le lancer : {}", spell.access.reasons.join(" "))}</span> })}
                                </div>
                                {(usable && has_roll).then(|| view! {
                                    <button type="button" class="button button-small" on:click=move |_| cast(id)>"Lancer"</button>
                                })}
                            </li>
                        }
                    }).collect_view()}
                </ul>
                {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
                {move || last_roll.get().map(|roll| view! {
                    <p class="notice notice-success" role="status">{format!("{} : {} = {}", roll.label, roll.roll.expression, roll.roll.total)}</p>
                })}
            </section>
        </Show>
    }
}
