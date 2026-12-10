//! Rôle d'un personnage dans le monde, côté MJ : genre (personnage joueur,
//! PNJ, créature…), modèle, connu des joueurs, lieu, comportement, répliques
//! et danger ; création de personnages à partir d'un modèle.

use jdr_core::society::{KindGroup, TEMPLATE_COPIES_MAX};
use jdr_core::{
    CampaignId, Character, CharacterId, CharacterKind, CharacterRole, DangerLevel, FieldError,
    LocationId, NpcDetails, TemplateCopies,
};
use jdr_shared::{WorldView, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::{self, ClientError};
use crate::auth::use_auth;
use crate::components::{ErrorNotice, TextArea, TextField};
use crate::pages::world::depths;

/// Un lieu proposé dans une liste : identifiant et nom indenté selon sa
/// profondeur dans l'arbre.
pub(crate) type PlaceOption = (LocationId, String);

/// Les lieux de l'univers, dans l'ordre de l'arbre, indentés.
pub(crate) fn place_options(world: &WorldView) -> Vec<PlaceOption> {
    let depth = depths(&world.locations);
    world
        .locations
        .iter()
        .map(|l| {
            let indent = "\u{a0}\u{a0}".repeat(depth.get(&l.id).copied().unwrap_or(0));
            (l.id, format!("{indent}{}", l.name))
        })
        .collect()
}

/// Les lieux de la campagne, chargés une fois.
pub(crate) fn load_places(campaign: CampaignId) -> RwSignal<Vec<PlaceOption>> {
    let auth = use_auth();
    let places = RwSignal::new(Vec::new());
    spawn_local(async move {
        match api::get::<WorldView>(&routes::campaign_world(campaign)).await {
            Ok(world) => {
                let _ = places.try_set(place_options(&world));
            }
            Err(error) => auth.handle(&error),
        }
    });
    places
}

/// Liste déroulante des genres, rangés par famille.
#[component]
pub(crate) fn KindSelect(
    value: RwSignal<CharacterKind>,
    #[prop(default = "kind")] name: &'static str,
) -> impl IntoView {
    view! {
        <select
            class="input"
            name=name
            on:change=move |ev| {
                if let Some(kind) = CharacterKind::from_code(&event_target_value(&ev)) {
                    value.set(kind);
                }
            }
        >
            {KindGroup::ALL
                .into_iter()
                .map(|group| view! {
                    <optgroup label=group.plural()>
                        {CharacterKind::ALL
                            .into_iter()
                            .filter(|kind| kind.group() == group)
                            .map(|kind| view! {
                                <option value=kind.code() selected=move || value.get() == kind>
                                    {kind.label()}
                                </option>
                            })
                            .collect_view()}
                    </optgroup>
                })
                .collect_view()}
        </select>
    }
}

/// Ce que dit la liste des personnages d'un rôle, en quelques mots.
pub(crate) fn role_summary(role: &CharacterRole, owner: Option<&str>) -> String {
    if role.template {
        return format!("Modèle · {}", role.kind.label());
    }
    match role.kind {
        CharacterKind::Player => match owner {
            Some(owner) => format!("Joué par {owner}"),
            None => "Libre".to_owned(),
        },
        kind => {
            let mut text = kind.label().to_owned();
            if let Some(danger) = role.details.danger {
                text.push_str(&format!(" · danger {}", danger.label().to_lowercase()));
            }
            if role.revealed {
                text.push_str(" · connu des joueurs");
            }
            text
        }
    }
}

/// Répliques, une par ligne.
fn dialogue_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Les erreurs de répliques (`dialogues.{n}`) sont montrées sous le champ des
/// répliques, avec leur numéro.
fn gather_dialogue_errors(fields: Vec<FieldError>) -> Vec<FieldError> {
    fields
        .into_iter()
        .map(|error| match error.field.strip_prefix("dialogues.") {
            Some(index) => FieldError {
                field: "dialogues".into(),
                message: format!(
                    "Réplique n° {} : {}",
                    index.parse::<usize>().map_or(0, |i| i + 1),
                    error.message
                ),
            },
            None => error,
        })
        .collect()
}

/// Le rôle d'un personnage dans le monde.
#[component]
pub(crate) fn RoleEditor(
    campaign: CampaignId,
    character: CharacterId,
    initial: CharacterRole,
    /// Le personnage est confié à un joueur.
    #[prop(into)]
    owned: Signal<bool>,
    places: RwSignal<Vec<PlaceOption>>,
    /// Le rôle a été enregistré.
    on_saved: impl Fn(Character) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let saved = RwSignal::new(initial.clone());
    let kind = RwSignal::new(initial.kind);
    let template = RwSignal::new(initial.template);
    let revealed = RwSignal::new(initial.revealed);
    let location = RwSignal::new(initial.location);
    let behavior = RwSignal::new(initial.details.behavior.clone());
    let dialogues = RwSignal::new(initial.details.dialogues.join("\n"));
    let danger = RwSignal::new(initial.details.danger);
    let field_errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let state = RwSignal::new("");
    let busy = RwSignal::new(false);

    let current = move || CharacterRole {
        kind: kind.get(),
        template: template.get(),
        revealed: revealed.get() && kind.get() != CharacterKind::Player,
        location: location.get(),
        details: NpcDetails {
            behavior: behavior.get(),
            dialogues: dialogue_lines(&dialogues.get()),
            danger: danger.get(),
        },
    };
    let dirty = Memo::new(move |_| {
        let role = current();
        saved.with(|saved| {
            role.kind != saved.kind
                || role.template != saved.template
                || role.revealed != saved.revealed
                || role.location != saved.location
                || role.details.behavior.trim() != saved.details.behavior
                || role.details.dialogues != saved.details.dialogues
                || role.details.danger != saved.details.danger
        })
    });
    let loses_player =
        move || owned.get() && (kind.get() != CharacterKind::Player || template.get());

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        let role = match current().normalized() {
            Ok(role) => role,
            Err(errors) => {
                field_errors.set(gather_dialogue_errors(errors.fields));
                return;
            }
        };
        field_errors.set(vec![]);
        busy.set(true);
        state.set("Enregistrement…");
        spawn_local(async move {
            match api::put::<_, Character>(
                &routes::campaign_character_role(campaign, character),
                &role,
            )
            .await
            {
                Ok(updated) => {
                    let role = updated.role.clone();
                    kind.set(role.kind);
                    template.set(role.template);
                    revealed.set(role.revealed);
                    location.set(role.location);
                    behavior.set(role.details.behavior.clone());
                    dialogues.set(role.details.dialogues.join("\n"));
                    danger.set(role.details.danger);
                    saved.set(role);
                    state.set("Enregistré");
                    on_saved(updated);
                }
                Err(error) => {
                    state.set("");
                    auth.handle(&error);
                    field_errors.set(gather_dialogue_errors(error.fields.clone()));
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
            <h2>"Rôle dans le monde"</h2>
            <div class="form-row">
                <label class="field">
                    <span class="field-label">"Genre"</span>
                    <KindSelect value=kind />
                </label>
                <label class="field">
                    <span class="field-label">"Lieu où il se trouve"</span>
                    <select
                        class="input"
                        name="location"
                        on:change=move |ev| location.set(event_target_value(&ev).parse().ok())
                    >
                        <option value="" selected=move || location.get().is_none()>
                            "Nulle part en particulier"
                        </option>
                        {move || places
                            .get()
                            .into_iter()
                            .map(|(id, label)| view! {
                                <option value=id.to_string() selected=move || location.get() == Some(id)>
                                    {label}
                                </option>
                            })
                            .collect_view()}
                    </select>
                    {move || field_errors.with(|list| list.iter().find(|e| e.field == "location").map(|e| e.message.clone()))
                        .map(|message| view! { <span class="field-error">{message}</span> })}
                </label>
            </div>
            <label class="choice">
                <input type="checkbox" bind:checked=template />
                <span>"Modèle"</span>
            </label>
            <p class="field-hint">
                "Un modèle ne joue pas : il sert à créer d'un coup des personnages semblables "
                "(gardes, gobelins, loups…). Il quitte ses factions et perd ses liens."
            </p>
            <Show when=move || kind.get() != CharacterKind::Player>
                <label class="choice">
                    <input type="checkbox" bind:checked=revealed />
                    <span>"Connu des joueurs"</span>
                </label>
                <p class="field-hint">
                    "Les joueurs voient son nom, son portrait, son concept, sa présentation et le "
                    "lieu où il se trouve, s'ils connaissent ce lieu. Jamais ses notes ni ce qui suit."
                </p>
                <label class="field">
                    <span class="field-label">"Niveau de danger"</span>
                    <select
                        class="input"
                        name="danger"
                        on:change=move |ev| danger.set(DangerLevel::from_code(&event_target_value(&ev)))
                    >
                        <option value="" selected=move || danger.get().is_none()>"Non précisé"</option>
                        {DangerLevel::ALL
                            .into_iter()
                            .map(|level| view! {
                                <option value=level.code() selected=move || danger.get() == Some(level)>
                                    {level.label()}
                                </option>
                            })
                            .collect_view()}
                    </select>
                </label>
                <TextArea
                    label="Comportement"
                    name="behavior"
                    value=behavior
                    errors=field_errors
                    rows=4
                    placeholder="Motivations, humeur, manière de réagir face aux joueurs…"
                />
                <TextArea
                    label="Répliques"
                    name="dialogues"
                    value=dialogues
                    errors=field_errors
                    rows=4
                    hint="Une réplique par ligne, prête à être dite à la table."
                />
            </Show>
            <Show when=loses_player>
                <p class="notice notice-warning">
                    "Ce personnage ne pourra plus être joué : il sera repris à son joueur."
                </p>
            </Show>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button
                    type="submit"
                    class="button button-primary"
                    disabled=move || !dirty.get() || busy.get()
                >
                    "Enregistrer le rôle"
                </button>
                <span class="save-state" role="status">
                    {move || if dirty.get() { "Modifications non enregistrées" } else { state.get() }}
                </span>
            </div>
        </form>
    }
}

/// Crée des personnages à partir d'un modèle.
#[component]
pub(crate) fn TemplateCopier(
    campaign: CampaignId,
    model: CharacterId,
    model_name: String,
    model_kind: CharacterKind,
    /// Des personnages ont été créés.
    on_created: impl Fn(Vec<Character>) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let count = RwSignal::new("1".to_owned());
    let kind = RwSignal::new(if model_kind == CharacterKind::Player {
        CharacterKind::Npc
    } else {
        model_kind
    });
    let name = RwSignal::new(model_name);
    let field_errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let done = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        done.set(None);
        let Ok(number) = count.get_untracked().trim().parse::<u32>() else {
            field_errors.set(vec![FieldError {
                field: "count".into(),
                message: format!("Un nombre entre 1 et {TEMPLATE_COPIES_MAX}."),
            }]);
            return;
        };
        let copies = TemplateCopies {
            count: number,
            kind: kind.get_untracked(),
            name: name.get_untracked(),
        };
        let copies = match copies.normalized() {
            Ok(copies) => copies,
            Err(errors) => {
                field_errors.set(errors.fields);
                return;
            }
        };
        field_errors.set(vec![]);
        busy.set(true);
        spawn_local(async move {
            match api::post::<_, Vec<Character>>(
                &routes::campaign_character_copies(campaign, model),
                &copies,
            )
            .await
            {
                Ok(created) => {
                    let names: Vec<String> = created.iter().map(|c| c.name.clone()).collect();
                    done.set(Some(match names.len() {
                        1 => format!("« {} » a été créé.", names[0]),
                        n => format!("{n} personnages créés : {}.", names.join(", ")),
                    }));
                    on_created(created);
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

    view! {
        <form class="panel form" on:submit=submit novalidate>
            <h2>"Créer à partir de ce modèle"</h2>
            <p class="muted">
                "Chaque personnage reçoit une copie de la fiche, du portrait, des statistiques, "
                "des compétences, de l'inventaire et du rôle. Il reste inconnu des joueurs "
                "jusqu'à ce que vous le révéliez."
            </p>
            <div class="form-row">
                <TextField
                    label="Combien"
                    name="count"
                    value=count
                    errors=field_errors
                    input_type="number"
                />
                <label class="field">
                    <span class="field-label">"Genre"</span>
                    <KindSelect value=kind />
                </label>
            </div>
            <TextField
                label="Nom"
                name="name"
                value=name
                errors=field_errors
                hint="Numéroté s'il y en a plusieurs : « Gobelin 1 », « Gobelin 2 »…"
            />
            {move || done.get().map(|message| view! { <p class="notice notice-info" role="status">{message}</p> })}
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary" disabled=move || busy.get()>
                    "Créer"
                </button>
            </div>
        </form>
    }
}
