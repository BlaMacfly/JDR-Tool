//! Personnages d'une campagne, côté MJ : personnages joueurs, PNJ, créatures
//! et modèles ; création, fiche, rôle dans le monde, portrait, attribution
//! aux joueurs, transfert, suppression.

use jdr_core::society::KindGroup;
use jdr_core::{
    CampaignId, Character, CharacterDraft, CharacterId, CharacterKind, CharacterProfile,
    CharacterRole, FieldError, Keep, UserId,
};
use jdr_shared::{
    CharacterOwnerChange, CharacterTransfer, CharacterUpdate, Empty, ErrorCode, GmCampaignSummary,
    GmCharacter, NewCharacter, routes,
};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::{self, ClientError, Load};
use crate::auth::use_auth;
use crate::components::{ErrorNotice, ImagePicker, Loading, Portrait, TextArea, TextField};
use crate::live::{Topics, refresh_on};
use crate::pages::abilities::CharacterAbilitiesEditor;
use crate::pages::inventory::CharacterInventoryEditor;
use crate::pages::magic::CharacterRulesEditor;
use crate::pages::members::MembersFeed;
use crate::pages::npcs::{KindSelect, RoleEditor, TemplateCopier, load_places, role_summary};
use crate::pages::sheet::{SheetEditor, SheetInputs, every_field};
use crate::pages::stats::CharacterStatsEditor;

/// Les personnages montrés dans la liste.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Group(KindGroup),
    Templates,
}

impl Filter {
    fn code(self) -> &'static str {
        match self {
            Self::All => "",
            Self::Group(group) => group.code(),
            Self::Templates => "templates",
        }
    }

    fn from_code(code: &str) -> Self {
        match code {
            "templates" => Self::Templates,
            other => KindGroup::from_code(other).map_or(Self::All, Self::Group),
        }
    }

    fn keeps(self, role: &CharacterRole) -> bool {
        match self {
            Self::All => true,
            Self::Group(group) => !role.template && role.kind.group() == group,
            Self::Templates => role.template,
        }
    }
}

/// Ce qu'affiche la partie droite de l'onglet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Detail {
    Nothing,
    Creating,
    Editing(CharacterId),
}

#[component]
pub fn CharactersPanel(campaign: CampaignId, feed: MembersFeed) -> impl IntoView {
    let auth = use_auth();
    let characters = RwSignal::new(Load::<Vec<GmCharacter>>::Loading);
    let detail = RwSignal::new(Detail::Nothing);
    let filter = RwSignal::new(Filter::All);
    let places = load_places(campaign);
    // Dernière action notable (transfert, suppression), affichée au-dessus de la liste.
    let notice = RwSignal::new(None::<String>);

    // Rafraîchie régulièrement : les joueurs peuvent choisir un personnage ou
    // modifier le leur, selon les règles de la campagne.
    let load = move || {
        spawn_local(async move {
            match api::get::<Vec<GmCharacter>>(&routes::campaign_characters(campaign)).await {
                Ok(list) => {
                    // La page a pu être quittée pendant la requête.
                    let changed = characters
                        .try_with_untracked(|current| match current {
                            Load::Ready(current) => current != &list,
                            _ => true,
                        })
                        .unwrap_or(false);
                    if changed {
                        characters.set(Load::Ready(list));
                    }
                }
                Err(error) => {
                    auth.handle(&error);
                    let shown = characters
                        .try_with_untracked(|current| matches!(current, Load::Ready(_)))
                        .unwrap_or(true);
                    if !shown {
                        characters.set(Load::Failed(error));
                    }
                }
            }
        });
    };
    load();
    refresh_on(Topics::Only(&["characters", "members"]), load);

    let created = move |character: Character| {
        let id = character.id;
        characters.update(|list| {
            if let Load::Ready(list) = list {
                list.push(GmCharacter {
                    character,
                    owner_name: None,
                });
                list.sort_by(|a, b| a.character.name.cmp(&b.character.name));
            }
        });
        detail.set(Detail::Editing(id));
        load();
    };
    let gone = move |message: String| {
        detail.set(Detail::Nothing);
        notice.set(Some(message));
        load();
    };

    view! {
        <div class="characters-layout">
            <div class="panel roster">
                <div class="panel-title">
                    <h2>"Personnages"</h2>
                    <button
                        type="button"
                        class="button button-small button-primary"
                        on:click=move |_| {
                            notice.set(None);
                            detail.set(Detail::Creating);
                        }
                    >
                        "Nouveau personnage"
                    </button>
                </div>
                <label class="field">
                    <span class="field-label">"Montrer"</span>
                    <select
                        class="input"
                        name="filter"
                        on:change=move |ev| filter.set(Filter::from_code(&event_target_value(&ev)))
                    >
                        <option value="" selected=move || filter.get() == Filter::All>"Tous"</option>
                        {KindGroup::ALL
                            .into_iter()
                            .map(|group| view! {
                                <option
                                    value=group.code()
                                    selected=move || filter.get() == Filter::Group(group)
                                >
                                    {group.plural()}
                                </option>
                            })
                            .collect_view()}
                        <option value=Filter::Templates.code() selected=move || filter.get() == Filter::Templates>
                            "Modèles"
                        </option>
                    </select>
                </label>
                {move || notice.get().map(|message| view! {
                    <p class="notice notice-info" role="status">{message}</p>
                })}
                {move || match characters.get() {
                    Load::Loading => view! { <Loading /> }.into_any(),
                    Load::Failed(error) => view! { <ErrorNotice error=error /> }.into_any(),
                    Load::Ready(list) if list.is_empty() => view! {
                        <p class="muted">
                            "Aucun personnage pour l'instant. Créez ceux de vos joueurs, puis "
                            "confiez-les-leur, ou laissez-les choisir selon les règles d'accès."
                        </p>
                    }
                    .into_any(),
                    Load::Ready(list) => {
                        let shown = filter.get();
                        let list: Vec<GmCharacter> = list
                            .into_iter()
                            .filter(|entry| shown.keeps(&entry.character.role))
                            .collect();
                        if list.is_empty() {
                            return view! {
                                <p class="muted">"Aucun personnage de ce genre."</p>
                            }
                            .into_any();
                        }
                        view! {
                        <ul class="roster-list">
                            {list
                                .into_iter()
                                .map(|entry| {
                                    let id = entry.character.id;
                                    let name = entry.character.name.clone();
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
                                                <Portrait
                                                    image=entry.character.portrait
                                                    name=name.clone()
                                                    size="portrait-small"
                                                />
                                                <span class="roster-text">
                                                    <span class="roster-name">{name}</span>
                                                    <span class="roster-meta">
                                                        {role_summary(
                                                            &entry.character.role,
                                                            entry.owner_name.as_deref(),
                                                        )}
                                                    </span>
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
                }}
            </div>

            <div class="character-detail">
                // Ne dépend que du choix : le rafraîchissement de la liste ne
                // doit pas effacer une saisie en cours.
                {move || match detail.get() {
                    Detail::Nothing => view! {
                        <div class="panel">
                            <p class="muted">
                                "Choisissez un personnage dans la liste pour voir et modifier sa "
                                "fiche."
                            </p>
                        </div>
                    }
                    .into_any(),
                    Detail::Creating => view! {
                        <CharacterCreator
                            campaign=campaign
                            on_created=created
                            on_cancel=move || detail.set(Detail::Nothing)
                        />
                    }
                    .into_any(),
                    Detail::Editing(id) => {
                        let entry = characters.with_untracked(|list| match list {
                            Load::Ready(list) => list.iter().find(|c| c.character.id == id).cloned(),
                            _ => None,
                        });
                        match entry {
                            Some(entry) => view! {
                                <CharacterEditor
                                    campaign=campaign
                                    latest=Signal::derive(move || {
                                        characters.with(|list| match list {
                                            Load::Ready(list) => list
                                                .iter()
                                                .find(|c| c.character.id == id)
                                                .map(|c| c.character.clone()),
                                            _ => None,
                                        })
                                    })
                                    initial=entry
                                    feed=feed
                                    places=places
                                    on_changed=load
                                    on_gone=gone
                                />
                            }
                            .into_any(),
                            None => view! { <Loading /> }.into_any(),
                        }
                    }
                }}
            </div>
        </div>
    }
}

#[component]
fn CharacterCreator(
    campaign: CampaignId,
    on_created: impl Fn(Character) + Copy + Send + Sync + 'static,
    on_cancel: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let name = RwSignal::new(String::new());
    let concept = RwSignal::new(String::new());
    let kind = RwSignal::new(CharacterKind::Player);
    let template = RwSignal::new(false);
    let field_errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        let draft = CharacterDraft {
            profile: CharacterProfile {
                name: name.get_untracked(),
                concept: concept.get_untracked(),
                description: String::new(),
                sheet: Default::default(),
            },
            gm_notes: String::new(),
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
        let new = NewCharacter {
            draft,
            role: CharacterRole {
                kind: kind.get_untracked(),
                template: template.get_untracked(),
                ..CharacterRole::default()
            },
        };
        spawn_local(async move {
            match api::post::<_, Character>(&routes::campaign_characters(campaign), &new).await {
                Ok(character) => on_created(character),
                Err(error) => {
                    busy.set(false);
                    auth.handle(&error);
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
            <h2>"Nouveau personnage"</h2>
            <TextField label="Nom" name="name" value=name errors=field_errors />
            <TextField
                label="Concept"
                name="concept"
                value=concept
                errors=field_errors
                placeholder="Rôdeuse exilée, mercenaire au grand cœur…"
            />
            <label class="field">
                <span class="field-label">"Genre"</span>
                <KindSelect value=kind />
                <span class="field-hint">
                    "Un personnage joueur peut être confié à un joueur ; les autres sont joués par "
                    "vous. Leur rôle se règle ensuite sur leur fiche."
                </span>
            </label>
            <label class="choice">
                <input type="checkbox" bind:checked=template />
                <span>"Modèle, pour créer ensuite des personnages semblables"</span>
            </label>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary" disabled=move || busy.get()>
                    "Créer le personnage"
                </button>
                <button type="button" class="button" on:click=move |_| on_cancel()>
                    "Annuler"
                </button>
            </div>
        </form>
    }
}

/// Action du MJ qui demande une confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pending {
    None,
    Transfer,
    Delete,
}

#[component]
fn CharacterEditor(
    campaign: CampaignId,
    initial: GmCharacter,
    feed: MembersFeed,
    places: RwSignal<Vec<crate::pages::npcs::PlaceOption>>,
    /// La dernière version connue du personnage, relue à chaque changement.
    latest: Signal<Option<Character>>,
    /// Le personnage a changé : la liste doit être rechargée.
    on_changed: impl Fn() + Copy + Send + Sync + 'static,
    /// Le personnage a quitté la campagne (transfert, suppression).
    on_gone: impl Fn(String) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let character = initial.character;
    let id = character.id;
    let draft_of = |character: &Character| CharacterDraft {
        profile: character.profile(),
        gm_notes: character.gm_notes.clone(),
    };

    let saved = RwSignal::new(character.clone());
    let name = RwSignal::new(character.name);
    let concept = RwSignal::new(character.concept);
    let description = RwSignal::new(character.description);
    let gm_notes = RwSignal::new(character.gm_notes);
    let portrait = RwSignal::new(character.portrait);
    let owner = RwSignal::new(character.owner);
    let role = RwSignal::new(character.role.clone());
    let sheet = SheetInputs::new(&character.sheet);
    let owner_name = StoredValue::new(initial.owner_name);

    let field_errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let state = RwSignal::new("");
    let busy = RwSignal::new(false);
    let uploading = RwSignal::new(false);
    let pending = RwSignal::new(Pending::None);

    let dirty = Memo::new(move |_| {
        saved.with(|saved| {
            name.get() != saved.name
                || concept.get() != saved.concept
                || description.get() != saved.description
                || gm_notes.get() != saved.gm_notes
                || sheet.differs(&saved.sheet)
        })
    });

    let fail = move |error: ClientError| {
        auth.handle(&error);
        failure.set(Some(error));
    };

    // La fiche suit la version enregistrée tant qu'on n'y touche pas ; une
    // saisie en cours est gardée et sera fusionnée à l'enregistrement.
    let fill = move |draft: &CharacterDraft| {
        name.set(draft.profile.name.clone());
        concept.set(draft.profile.concept.clone());
        description.set(draft.profile.description.clone());
        gm_notes.set(draft.gm_notes.clone());
        sheet.set(&draft.profile.sheet);
    };
    let outdated = RwSignal::new(false);
    let conflict = RwSignal::new(None::<String>);
    Effect::new(move |_| {
        let Some(latest) = latest.get() else {
            return;
        };
        let same = saved.with_untracked(|saved| draft_of(saved) == draft_of(&latest));
        if same {
            outdated.set(false);
        } else if !dirty.get_untracked() && !busy.get_untracked() {
            fill(&draft_of(&latest));
            saved.set(latest);
            outdated.set(false);
        } else {
            outdated.set(true);
        }
    });

    // La saisie, validée.
    let typed = move || -> Option<CharacterDraft> {
        let typed_sheet = match saved.with_untracked(|saved| sheet.read(&saved.sheet)) {
            Ok(typed) => typed,
            Err(errors) => {
                field_errors.set(errors);
                return None;
            }
        };
        let draft = CharacterDraft {
            profile: CharacterProfile {
                name: name.get_untracked(),
                concept: concept.get_untracked(),
                description: description.get_untracked(),
                sheet: typed_sheet,
            },
            gm_notes: gm_notes.get_untracked(),
        };
        match draft.normalized() {
            Ok(draft) => {
                field_errors.set(vec![]);
                Some(draft)
            }
            Err(errors) => {
                field_errors.set(errors.fields);
                None
            }
        }
    };
    let save = move |draft: CharacterDraft| {
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        conflict.set(None);
        // La version de départ : le serveur fusionne avec ce qui a pu être
        // enregistré entre-temps.
        let update = CharacterUpdate {
            draft,
            base: Some(saved.with_untracked(draft_of)),
        };
        busy.set(true);
        state.set("Enregistrement…");
        spawn_local(async move {
            match api::put::<_, Character>(&routes::campaign_character(campaign, id), &update).await
            {
                Ok(updated) => {
                    fill(&draft_of(&updated));
                    saved.set(updated);
                    outdated.set(false);
                    state.set("Enregistré");
                    on_changed();
                }
                Err(error) if error.code == Some(ErrorCode::Conflict) => {
                    state.set("");
                    conflict.set(Some(error.message));
                    on_changed();
                }
                Err(error) => {
                    state.set("");
                    field_errors.set(error.fields.clone());
                    if error.fields.is_empty() {
                        fail(error);
                    }
                }
            }
            busy.set(false);
        });
    };
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if let Some(draft) = typed() {
            save(draft);
        }
    };
    // Conflit : on part de la version enregistrée, en gardant tout ce que la
    // saisie change ailleurs ; `keep` tranche les champs en conflit.
    let resolve = move |keep: Keep| {
        let (Some(theirs), Some(mine)) = (latest.get_untracked(), typed()) else {
            return;
        };
        let base = saved.with_untracked(draft_of);
        let resolved = mine.resolved(&base, &draft_of(&theirs), keep);
        fill(&resolved);
        saved.set(theirs);
        conflict.set(None);
        outdated.set(false);
        if keep == Keep::Mine {
            save(resolved);
        }
    };

    let upload = move |file: web_sys::File| {
        failure.set(None);
        uploading.set(true);
        spawn_local(async move {
            match api::upload_image::<Character>(
                &routes::campaign_character_portrait(campaign, id),
                &file,
            )
            .await
            {
                Ok(updated) => {
                    portrait.set(updated.portrait);
                    on_changed();
                }
                Err(error) => fail(error),
            }
            uploading.set(false);
        });
    };

    let remove_portrait = move |_| {
        failure.set(None);
        uploading.set(true);
        spawn_local(async move {
            match api::delete_with(
                &routes::campaign_character_portrait(campaign, id),
                &Empty {},
            )
            .await
            {
                Ok(()) => {
                    portrait.set(None);
                    on_changed();
                }
                Err(error) => fail(error),
            }
            uploading.set(false);
        });
    };

    let change_owner = move |choice: Option<UserId>| {
        failure.set(None);
        let previous = owner.get_untracked();
        owner.set(choice);
        spawn_local(async move {
            let change = CharacterOwnerChange { owner: choice };
            match api::put::<_, Character>(&routes::campaign_character_owner(campaign, id), &change)
                .await
            {
                Ok(updated) => {
                    owner.set(updated.owner);
                    on_changed();
                }
                Err(error) => {
                    owner.set(previous);
                    // L'erreur porte sur le champ `owner` : on l'affiche en clair.
                    fail(ClientError::message(
                        error
                            .fields
                            .first()
                            .map(|field| field.message.clone())
                            .unwrap_or(error.message),
                    ));
                    feed.reload();
                }
            }
        });
    };

    let delete = move |_| {
        failure.set(None);
        busy.set(true);
        let label = saved.with_untracked(|c| c.name.clone());
        spawn_local(async move {
            match api::delete_with(&routes::campaign_character(campaign, id), &Empty {}).await {
                Ok(()) => on_gone(format!("« {label} » a été supprimé.")),
                Err(error) => {
                    busy.set(false);
                    fail(error);
                }
            }
        });
    };

    // Joueurs proposés : les acceptés, plus le joueur actuel s'il n'est pas
    // (encore) dans la liste chargée.
    let owner_choices = move || {
        let mut choices = feed.approved();
        if let (Some(current), Some(current_name)) = (owner.get(), owner_name.get_value())
            && !choices.iter().any(|(id, _)| *id == current)
        {
            choices.push((current, current_name));
        }
        choices
    };

    view! {
        <div class="character-sheet">
            <div class="panel">
                <div class="character-identity">
                    <Portrait image=portrait name=Signal::derive(move || saved.with(|c| c.name.clone())) size="portrait-large" />
                    <div class="character-identity-text">
                        <h2>{move || saved.with(|c| c.name.clone())}</h2>
                        <p class="muted">{move || saved.with(|c| c.concept.clone())}</p>
                        <div class="form-actions">
                            <ImagePicker
                                label=Signal::derive(move || {
                                    if portrait.get().is_some() { "Changer le portrait" } else { "Ajouter un portrait" }
                                })
                                on_pick=upload
                                busy=uploading
                            />
                            <Show when=move || portrait.get().is_some()>
                                <button
                                    type="button"
                                    class="button button-small"
                                    disabled=move || uploading.get()
                                    on:click=remove_portrait
                                >
                                    "Retirer le portrait"
                                </button>
                            </Show>
                        </div>
                    </div>
                </div>
                <Show
                    when=move || role.with(CharacterRole::playable)
                    fallback=move || view! {
                        <p class="muted">
                            {move || role.with(|r| if r.template {
                                "Modèle : il ne joue pas, il sert à créer des personnages semblables."
                            } else {
                                "Joué par vous, le MJ."
                            })}
                        </p>
                    }
                >
                <label class="field">
                    <span class="field-label">"Joué par"</span>
                    <select
                        class="input"
                        name="owner"
                        on:change=move |ev| {
                            let value = event_target_value(&ev);
                            change_owner(value.parse::<UserId>().ok());
                        }
                    >
                        <option value="" selected=move || owner.get().is_none()>
                            "Personne : personnage libre"
                        </option>
                        {move || owner_choices()
                            .into_iter()
                            .map(|(user, player)| view! {
                                <option value=user.to_string() selected=move || owner.get() == Some(user)>
                                    {player}
                                </option>
                            })
                            .collect_view()}
                    </select>
                    <span class="field-hint">
                        "Seuls les joueurs acceptés dans la campagne peuvent recevoir un personnage."
                    </span>
                </label>
                </Show>
                {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            </div>

            <RoleEditor
                campaign=campaign
                character=id
                initial=character.role.clone()
                owned=Signal::derive(move || owner.get().is_some())
                places=places
                on_saved=move |updated: Character| {
                    owner.set(updated.owner);
                    role.set(updated.role);
                    on_changed();
                }
            />
            <Show when=move || role.with(|r| r.template)>
                <TemplateCopier
                    campaign=campaign
                    model=id
                    model_name=saved.with_untracked(|c| c.name.clone())
                    model_kind=role.with_untracked(|r| r.kind)
                    on_created=move |_| on_changed()
                />
            </Show>

            <form class="panel form" on:submit=submit novalidate>
                <h2>"Fiche"</h2>
                <TextField label="Nom" name="name" value=name errors=field_errors />
                <TextField label="Concept" name="concept" value=concept errors=field_errors />
                <TextArea
                    label="Présentation"
                    name="description"
                    value=description
                    errors=field_errors
                    rows=6
                    hint="Visible par le joueur à qui le personnage est confié."
                />
                <SheetEditor inputs=sheet errors=field_errors fields=Signal::derive(every_field) />
                <TextArea
                    label="Notes du MJ"
                    name="gm_notes"
                    value=gm_notes
                    errors=field_errors
                    rows=5
                    hint="Privées : jamais montrées aux joueurs."
                />
                <Show when=move || outdated.get() && conflict.with(Option::is_none)>
                    <p class="notice notice-info" role="status">
                        "Quelqu'un a modifié cette fiche pendant votre saisie. À l'enregistrement, "
                        "vos changements s'ajouteront aux siens ; un champ modifié des deux côtés "
                        "vous sera signalé."
                    </p>
                </Show>
                {move || conflict.get().map(|message| view! {
                    <div class="notice notice-warning" role="alert">
                        <p>{message}</p>
                        <div class="form-actions">
                            <button
                                type="button"
                                class="button button-small button-primary"
                                disabled=move || busy.get()
                                on:click=move |_| resolve(Keep::Mine)
                            >
                                "Garder ma version"
                            </button>
                            <button
                                type="button"
                                class="button button-small"
                                disabled=move || busy.get()
                                on:click=move |_| resolve(Keep::Theirs)
                            >
                                "Prendre la sienne"
                            </button>
                        </div>
                    </div>
                })}
                <div class="form-actions">
                    <button
                        type="submit"
                        class="button button-primary"
                        disabled=move || !dirty.get() || busy.get()
                    >
                        "Enregistrer"
                    </button>
                    <span class="save-state" role="status">
                        {move || if dirty.get() { "Modifications non enregistrées" } else { state.get() }}
                    </span>
                </div>
            </form>

            <CharacterStatsEditor campaign=campaign character=id />
            <CharacterAbilitiesEditor campaign=campaign character=id />
            <CharacterRulesEditor campaign=campaign character=id />
            <CharacterInventoryEditor campaign=campaign character=id />

            <div class="panel">
                <h2>"Déplacer ou supprimer"</h2>
                {move || match pending.get() {
                    Pending::None => view! {
                        <div class="form-actions">
                            <button type="button" class="button" on:click=move |_| pending.set(Pending::Transfer)>
                                "Transférer vers une autre campagne…"
                            </button>
                            <button
                                type="button"
                                class="button button-danger"
                                on:click=move |_| pending.set(Pending::Delete)
                            >
                                "Supprimer…"
                            </button>
                        </div>
                    }
                    .into_any(),
                    Pending::Transfer => view! {
                        <TransferForm
                            campaign=campaign
                            character=id
                            name=saved.with_untracked(|c| c.name.clone())
                            on_done=on_gone
                            on_cancel=move || pending.set(Pending::None)
                        />
                    }
                    .into_any(),
                    Pending::Delete => view! {
                        <p>
                            "Supprimer « " {saved.with_untracked(|c| c.name.clone())}
                            " » ? Sa fiche, ses notes et son portrait seront effacés "
                            "définitivement."
                        </p>
                        <div class="form-actions">
                            <button
                                type="button"
                                class="button button-danger"
                                disabled=move || busy.get()
                                on:click=delete
                            >
                                "Supprimer définitivement"
                            </button>
                            <button type="button" class="button" on:click=move |_| pending.set(Pending::None)>
                                "Annuler"
                            </button>
                        </div>
                    }
                    .into_any(),
                }}
            </div>
        </div>
    }
}

/// Choix de la campagne d'arrivée d'un transfert.
#[component]
fn TransferForm(
    campaign: CampaignId,
    character: CharacterId,
    name: String,
    on_done: impl Fn(String) + Copy + Send + Sync + 'static,
    on_cancel: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let targets = RwSignal::new(Load::<Vec<GmCampaignSummary>>::Loading);
    let target = RwSignal::new(None::<CampaignId>);
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);

    spawn_local(async move {
        let result = api::get::<Vec<GmCampaignSummary>>(routes::CAMPAIGNS)
            .await
            .map(|list| {
                list.into_iter()
                    .filter(|summary| summary.campaign.id != campaign)
                    .collect::<Vec<_>>()
            });
        if let Err(error) = &result {
            auth.handle(error);
        }
        if let Ok(list) = &result {
            target.set(list.first().map(|summary| summary.campaign.id));
        }
        targets.set(result.into());
    });

    let transfer = move |_| {
        let Some(destination) = target.get_untracked() else {
            return;
        };
        let destination_name = targets.with_untracked(|list| match list {
            Load::Ready(list) => list
                .iter()
                .find(|summary| summary.campaign.id == destination)
                .map(|summary| summary.campaign.name.clone())
                .unwrap_or_default(),
            _ => String::new(),
        });
        let name = name.clone();
        failure.set(None);
        busy.set(true);
        spawn_local(async move {
            let body = CharacterTransfer {
                campaign: destination,
            };
            match api::post::<_, Character>(
                &routes::campaign_character_transfer(campaign, character),
                &body,
            )
            .await
            {
                Ok(_) => on_done(format!(
                    "« {name} » a rejoint la campagne « {destination_name} »."
                )),
                Err(error) => {
                    busy.set(false);
                    auth.handle(&error);
                    failure.set(Some(ClientError::message(
                        error
                            .fields
                            .first()
                            .map(|field| field.message.clone())
                            .unwrap_or(error.message),
                    )));
                }
            }
        });
    };

    view! {
        {move || match targets.get() {
            Load::Loading => view! { <Loading /> }.into_any(),
            Load::Failed(error) => view! { <ErrorNotice error=error /> }.into_any(),
            Load::Ready(list) if list.is_empty() => view! {
                <p class="muted">"Vous n'avez pas d'autre campagne vers laquelle le transférer."</p>
                <button type="button" class="button" on:click=move |_| on_cancel()>"Fermer"</button>
            }
            .into_any(),
            Load::Ready(list) => view! {
                <label class="field">
                    <span class="field-label">"Campagne d'arrivée"</span>
                    <select
                        class="input"
                        name="campaign"
                        on:change=move |ev| target.set(event_target_value(&ev).parse().ok())
                    >
                        {list
                            .into_iter()
                            .map(|summary| {
                                let value = summary.campaign.id;
                                view! {
                                    <option value=value.to_string() selected=move || target.get() == Some(value)>
                                        {summary.campaign.name}
                                    </option>
                                }
                            })
                            .collect_view()}
                    </select>
                    <span class="field-hint">
                        "Le personnage part avec sa fiche et son portrait. Il reste confié à son "
                        "joueur si celui-ci fait aussi partie de la campagne d'arrivée ; sinon, "
                        "il y devient libre."
                    </span>
                </label>
                {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
                <div class="form-actions">
                    <button
                        type="button"
                        class="button button-primary"
                        disabled=move || busy.get() || target.get().is_none()
                        on:click=transfer.clone()
                    >
                        "Transférer"
                    </button>
                    <button type="button" class="button" on:click=move |_| on_cancel()>
                        "Annuler"
                    </button>
                </div>
            }
            .into_any(),
        }}
    }
}
