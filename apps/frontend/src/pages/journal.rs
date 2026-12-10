//! Journal dans l'interface : publications du MJ (onglet « Journal » de la
//! campagne) et journal des personnages, côté joueur.
//!
//! Le serveur ne renvoie à chacun que ce qu'il a le droit de lire, et dit
//! pour chaque entrée s'il peut la modifier ou la retirer.

use jdr_core::journal::{JOURNAL_BODY_MAX_CHARS, JOURNAL_TITLE_MAX_CHARS};
use jdr_core::{
    CampaignId, CharacterId, FieldError, JournalCategory, JournalEntryDraft, JournalEntryId,
    JournalStatus, JournalVisibility,
};
use jdr_shared::{Empty, JournalEntryView, JournalView, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::{self, ClientError, REFRESH_EVERY};
use crate::audio::{SoundEffect, use_audio};
use crate::auth::use_auth;
use crate::components::{ErrorNotice, Loading};
use crate::js;
use crate::pages::stats::{error_on, plural};

/// Au-delà, une recherche s'affiche au-dessus du journal.
const SEARCH_FROM: usize = 8;

/// Qui tient ce journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JournalSide {
    GameMaster,
    Player,
}

impl JournalSide {
    fn journal(self, campaign: CampaignId) -> String {
        match self {
            Self::GameMaster => routes::campaign_journal(campaign),
            Self::Player => routes::player_journal(campaign),
        }
    }

    fn entry(self, campaign: CampaignId, entry: JournalEntryId) -> String {
        match self {
            Self::GameMaster => routes::campaign_journal_entry(campaign, entry),
            Self::Player => routes::player_journal_entry(campaign, entry),
        }
    }
}

/// Journal affiché : tous, celui de la table ou celui d'un personnage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    All,
    Table,
    Of(CharacterId),
}

const fn category_glyph(category: JournalCategory) -> &'static str {
    match category {
        JournalCategory::Discovery => "\u{2726}",
        JournalCategory::Encounter => "\u{263A}\u{FE0E}",
        JournalCategory::Objective => "\u{25CE}",
        JournalCategory::Quest => "\u{2691}\u{FE0E}",
        JournalCategory::Information => "\u{2139}\u{FE0E}",
        JournalCategory::Relation => "\u{2194}\u{FE0E}",
        JournalCategory::Note => "\u{270E}\u{FE0E}",
    }
}

/// « Journal d'Elara », « Journal de Kael ».
fn journal_of(name: &str) -> String {
    let elided = name
        .chars()
        .next()
        .is_some_and(|c| "aeiouyhàâäéèêëîïôöùûüAEIOUYHÀÂÄÉÈÊËÎÏÔÖÙÛÜ".contains(c));
    if elided {
        format!("Journal d'{name}")
    } else {
        format!("Journal de {name}")
    }
}

fn visibility_hint(side: JournalSide, visibility: JournalVisibility) -> &'static str {
    match (side, visibility) {
        (JournalSide::Player, JournalVisibility::Private) => "Vous seul la lisez.",
        (JournalSide::GameMaster, JournalVisibility::Private) => {
            "Seul le joueur de ce personnage la lit."
        }
        (JournalSide::Player, JournalVisibility::Public) => {
            "Le maître du jeu et tous les joueurs de la campagne la lisent."
        }
        (JournalSide::GameMaster, JournalVisibility::Public) => {
            "Tous les joueurs de la campagne la lisent."
        }
    }
}

/// Le journal d'une campagne : liste filtrable et écriture.
#[component]
pub fn JournalPanel(
    campaign: CampaignId,
    side: JournalSide,
    /// Faux tant que le journal n'est pas affiché : il ne se rafraîchit pas.
    #[prop(into)]
    active: Signal<bool>,
) -> impl IntoView {
    let auth = use_auth();
    let audio = use_audio();
    let journal = RwSignal::new(None::<JournalView>);
    // Une entrée plus récente que toutes celles déjà lues vient d'être
    // écrite : on l'entend (pas au premier chargement).
    let announce = move |view: &JournalView| {
        let newest = view.entries.iter().map(|entry| entry.id).max();
        let fresh = journal
            .try_with_untracked(|current| {
                current.as_ref().is_some_and(|current| {
                    newest > current.entries.iter().map(|entry| entry.id).max()
                })
            })
            .unwrap_or(false);
        if fresh {
            audio.play(SoundEffect::Journal);
        }
    };
    let failure = RwSignal::new(None::<ClientError>);
    let creating = RwSignal::new(false);
    let editing = RwSignal::new(None::<JournalEntryId>);
    let category = RwSignal::new(None::<JournalCategory>);
    let shown = RwSignal::new(Shown::All);
    let search = RwSignal::new(String::new());

    let load = move || {
        if !active.try_get_untracked().unwrap_or(false) {
            return;
        }
        spawn_local(async move {
            match api::get::<JournalView>(&side.journal(campaign)).await {
                Ok(view) => {
                    failure.set(None);
                    announce(&view);
                    // La page a pu être quittée pendant la requête.
                    if journal
                        .try_with_untracked(|current| current.as_ref() != Some(&view))
                        .unwrap_or(false)
                    {
                        journal.set(Some(view));
                    }
                }
                Err(error) => {
                    auth.handle(&error);
                    // Une coupure passagère n'efface pas un journal déjà lu.
                    if journal.try_with_untracked(Option::is_none).unwrap_or(false) {
                        failure.set(Some(error));
                    }
                }
            }
        });
    };
    Effect::new(move |_| {
        if active.get() {
            load();
        }
    });
    if let Ok(handle) = set_interval_with_handle(load, REFRESH_EVERY) {
        on_cleanup(move || handle.clear());
    }
    let on_saved = move |view: JournalView| {
        announce(&view);
        journal.set(Some(view));
    };

    let recipients = Memo::new(move |_| {
        journal.with(|j| {
            j.as_ref()
                .map(|j| {
                    j.recipients
                        .iter()
                        .map(|r| (r.id, r.name.clone()))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    });
    let can_write = move || side == JournalSide::GameMaster || recipients.with(|r| !r.is_empty());
    let total = Memo::new(move |_| journal.with(|j| j.as_ref().map_or(0, |j| j.entries.len())));

    // Journaux qu'on peut choisir d'afficher : ceux où l'on écrit, et ceux
    // dont on lit au moins une entrée.
    let journals = Memo::new(move |_| {
        journal.with(|j| {
            let Some(j) = j else {
                return (false, Vec::new());
            };
            let mut list: Vec<(CharacterId, String)> = j
                .recipients
                .iter()
                .map(|r| (r.id, r.name.clone()))
                .collect();
            for entry in &j.entries {
                if let (Some(id), Some(name)) = (entry.character, &entry.character_name)
                    && !list.iter().any(|(known, _)| *known == id)
                {
                    list.push((id, name.clone()));
                }
            }
            list.sort_by_key(|(_, name)| name.to_lowercase());
            let table = side == JournalSide::GameMaster
                || j.entries.iter().any(|entry| entry.character.is_none());
            (table, list)
        })
    });
    // Le journal affiché a pu disparaître (personnage supprimé ou rendu).
    Effect::new(move |_| {
        let still_there = match shown.get() {
            Shown::All => true,
            Shown::Table => journals.with(|(table, _)| *table),
            Shown::Of(id) => journals.with(|(_, list)| list.iter().any(|(k, _)| *k == id)),
        };
        if !still_there {
            shown.set(Shown::All);
        }
    });

    let in_journal = move |entry: &JournalEntryView| match shown.get() {
        Shown::All => true,
        Shown::Table => entry.character.is_none(),
        Shown::Of(id) => entry.character == Some(id),
    };
    let counts = Memo::new(move |_| {
        journal.with(|j| {
            JournalCategory::ALL
                .into_iter()
                .map(|c| {
                    let n = j.as_ref().map_or(0, |j| {
                        j.entries
                            .iter()
                            .filter(|e| e.category == c && in_journal(e))
                            .count()
                    });
                    (c, n)
                })
                .collect::<Vec<_>>()
        })
    });
    let ids = Memo::new(move |_| {
        let needle = search.with(|s| s.trim().to_lowercase());
        let wanted = category.get();
        journal.with(|j| {
            j.as_ref()
                .map(|j| {
                    j.entries
                        .iter()
                        .filter(|e| {
                            in_journal(e)
                                && wanted.is_none_or(|c| e.category == c)
                                && (needle.is_empty()
                                    || e.title.to_lowercase().contains(&needle)
                                    || e.body.to_lowercase().contains(&needle))
                        })
                        .map(|e| e.id)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    });
    // Journal proposé pour une nouvelle entrée : celui affiché, sinon celui
    // de la table (MJ) ou du premier personnage (joueur).
    let default_journal = move || match shown.get_untracked() {
        Shown::Of(id) => Some(id),
        Shown::Table => None,
        Shown::All => match side {
            JournalSide::GameMaster => None,
            JournalSide::Player => recipients.with_untracked(|r| r.first().map(|(id, _)| *id)),
        },
    };

    let entry_card = move |id: JournalEntryId| {
        let entry = Memo::new(move |_| {
            journal.with(|j| {
                j.as_ref()
                    .and_then(|j| j.entries.iter().find(|e| e.id == id).cloned())
            })
        });
        move || {
            entry.get().map(|current| {
                if editing.get() == Some(id) {
                    let draft = JournalEntryDraft::from_view(&current);
                    view! {
                        <JournalEditor
                            campaign=campaign
                            side=side
                            entry=Some(id)
                            draft=draft
                            recipients=recipients
                            on_saved=on_saved
                            on_close=move || editing.set(None)
                        />
                    }
                    .into_any()
                } else {
                    view! {
                        <JournalCard
                            campaign=campaign
                            side=side
                            entry=current
                            on_edit=move || {
                                creating.set(false);
                                editing.set(Some(id));
                            }
                            on_saved=on_saved
                        />
                    }
                    .into_any()
                }
            })
        }
    };

    view! {
        <section class="panel journal-panel" aria-label="Journal">
            <div class="panel-heading">
                <h2>"Journal"</h2>
                <Show when=move || can_write() && !creating.get()>
                    <button
                        type="button"
                        class="button"
                        on:click=move |_| {
                            editing.set(None);
                            creating.set(true);
                        }
                    >
                        {match side {
                            JournalSide::GameMaster => "Publier…",
                            JournalSide::Player => "Nouvelle note",
                        }}
                    </button>
                </Show>
            </div>
                <p class="muted">
                    {match side {
                        JournalSide::GameMaster => "Publiez dans le journal d'un personnage, \
                            ou dans celui de toute la table. Vous lisez aussi les notes \
                            publiques des joueurs, jamais leurs notes privées.",
                        JournalSide::Player => "Découvertes, rencontres, objectifs, quêtes, \
                            relations : notez ce que vos personnages apprennent. Une note \
                            privée n'est lue que par vous ; une note publique, par toute la \
                            table.",
                    }}
                </p>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <Show when=move || journal.with(Option::is_none) && failure.with(Option::is_none)>
                <Loading />
            </Show>
            <Show when=move || creating.get()>
                {move || {
                    let mut draft = JournalEntryDraft::new(
                        default_journal(),
                        category.get_untracked().unwrap_or(JournalCategory::Note),
                    );
                    if side == JournalSide::GameMaster {
                        draft.category = category.get_untracked().unwrap_or(JournalCategory::Information);
                    }
                    view! {
                        <JournalEditor
                            campaign=campaign
                            side=side
                            entry=None
                            draft=draft
                            recipients=recipients
                            on_saved=on_saved
                            on_close=move || creating.set(false)
                        />
                    }
                }}
            </Show>
            <Show when=move || side == JournalSide::Player && journal.with(Option::is_some) && !can_write()>
                <p class="muted">
                    "Vous écrirez dans le journal dès que le maître du jeu vous aura confié un \
                     personnage."
                </p>
            </Show>
            <Show when=move || { total.get() > 0 }>
                <div class="journal-filters">
                    <div class="chip-filter" role="group" aria-label="Catégories">
                        <button
                            type="button"
                            class="chip-toggle"
                            class:chip-toggle-on=move || category.get().is_none()
                            aria-pressed=move || category.get().is_none().to_string()
                            on:click=move |_| category.set(None)
                        >
                            "Tout"
                        </button>
                        <For
                            each={move || counts.get().into_iter().filter(|(c, n)| *n > 0 || category.get() == Some(*c)).collect::<Vec<_>>()}
                            key=|(c, n)| (*c, *n)
                            children=move |(c, n)| view! {
                                <button
                                    type="button"
                                    class="chip-toggle"
                                    class:chip-toggle-on=move || category.get() == Some(c)
                                    aria-pressed=move || (category.get() == Some(c)).to_string()
                                    on:click=move |_| category.update(|current| {
                                        *current = if *current == Some(c) { None } else { Some(c) };
                                    })
                                >
                                    <span aria-hidden="true">{category_glyph(c)}</span>
                                    " " {if n > 1 { c.plural() } else { c.label() }}
                                    " " <span class="chip-count">{n}</span>
                                </button>
                            }
                        />
                    </div>
                    <div class="journal-filter-fields">
                        <Show when={move || journals.with(|(table, list)| list.len() + usize::from(*table) > 1)}>
                            <label class="field field-inline">
                                <span class="field-label">"Journal"</span>
                                <select
                                    class="input"
                                    on:change=move |ev| {
                                        let value = event_target_value(&ev);
                                        shown.set(match value.as_str() {
                                            "" => Shown::All,
                                            "table" => Shown::Table,
                                            id => id.parse().map(Shown::Of).unwrap_or(Shown::All),
                                        });
                                    }
                                >
                                    <option value="" selected=move || shown.get() == Shown::All>"Tous"</option>
                                    <Show when=move || journals.with(|(table, _)| *table)>
                                        <option value="table" selected=move || shown.get() == Shown::Table>
                                            "Toute la table"
                                        </option>
                                    </Show>
                                    <For
                                        each=move || journals.with(|(_, list)| list.clone())
                                        key=|(id, name)| (*id, name.clone())
                                        children=move |(id, name)| view! {
                                            <option value=id.to_string() selected=move || shown.get() == Shown::Of(id)>
                                                {name}
                                            </option>
                                        }
                                    />
                                </select>
                            </label>
                        </Show>
                        <Show when=move || { total.get() > SEARCH_FROM }>
                            <label class="field field-inline">
                                <span class="field-label">"Rechercher"</span>
                                <input type="search" class="input" bind:value=search placeholder="Titre ou texte" />
                            </label>
                        </Show>
                    </div>
                </div>
            </Show>
            <Show when=move || journal.with(Option::is_some) && ids.with(Vec::is_empty) && !creating.get()>
                <p class="muted journal-empty">
                    {move || if total.get() == 0 {
                        match side {
                            JournalSide::GameMaster => "Rien n'a encore été publié.",
                            JournalSide::Player => "Le journal est vide pour l'instant.",
                        }
                    } else {
                        "Aucune entrée ne correspond à ces filtres."
                    }}
                </p>
            </Show>
            <ol class="journal-list">
                <For
                    each=move || ids.get()
                    key=|id| *id
                    children=move |id| view! { <li>{entry_card(id)}</li> }
                />
            </ol>
            <Show when=move || { total.get() > 0 }>
                <p class="muted journal-total">
                    {move || plural(u32::try_from(total.get()).unwrap_or(u32::MAX), "entrée", "entrées")}
                </p>
            </Show>
        </section>
    }
}

/// Une entrée, en lecture.
#[component]
fn JournalCard(
    campaign: CampaignId,
    side: JournalSide,
    entry: JournalEntryView,
    on_edit: impl Fn() + Copy + Send + Sync + 'static,
    on_saved: impl Fn(JournalView) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let confirm = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let failure = RwSignal::new(None::<ClientError>);
    let id = entry.id;
    let remove = move |_| {
        busy.set(true);
        failure.set(None);
        spawn_local(async move {
            match api::delete_returning::<_, JournalView>(&side.entry(campaign, id), &Empty {})
                .await
            {
                Ok(view) => on_saved(view),
                Err(error) => {
                    auth.handle(&error);
                    failure.set(Some(error));
                    busy.set(false);
                }
            }
        });
    };

    let journal = entry
        .character_name
        .as_deref()
        .map_or_else(|| "Toute la table".to_owned(), journal_of);
    let author = if entry.by_game_master {
        "Maître du jeu".to_owned()
    } else if side == JournalSide::Player && entry.editable {
        "Vous".to_owned()
    } else {
        entry.author_name.clone()
    };
    let date = js::format_date(&entry.created_at.to_rfc3339());
    let edited = entry.updated_at > entry.created_at;
    let status = entry.category.has_status().then_some(entry.status);
    // Le MJ retire une note de joueur : il le fait en connaissance de cause.
    let remove_label = if entry.by_game_master || side == JournalSide::Player {
        "Supprimer définitivement"
    } else {
        "Retirer cette note du joueur"
    };
    view! {
        <article
            class=format!("journal-entry journal-entry-{}", entry.category.code())
            class:journal-entry-gm=entry.by_game_master
        >
            <header class="journal-entry-head">
                <span class="journal-category">
                    <span aria-hidden="true">{category_glyph(entry.category)}</span>
                    " " {entry.category.label()}
                </span>
                <h3 class="journal-title">{entry.title.clone()}</h3>
                {status.map(|status| view! {
                    <span class=format!("journal-status journal-status-{}", status.code())>
                        {status.label()}
                    </span>
                })}
            </header>
            <p class="journal-meta">
                <span>{journal}</span>
                " · "
                <span class:journal-author-gm=entry.by_game_master>{author}</span>
                " · "
                <span class=format!("journal-visibility journal-visibility-{}", entry.visibility.code())>
                    {entry.visibility.label()}
                </span>
                " · "
                <time datetime=entry.created_at.to_rfc3339()>{date}</time>
                {edited.then_some(" (modifiée)")}
            </p>
            {(!entry.body.is_empty()).then(|| view! { <p class="prose journal-body">{entry.body.clone()}</p> })}
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            {(entry.editable || entry.removable).then(|| view! {
                <div class="journal-actions">
                    {entry.editable.then(|| view! {
                        <button type="button" class="button button-small" on:click=move |_| on_edit()>
                            "Modifier"
                        </button>
                    })}
                    {entry.removable.then(|| view! {
                        {move || if confirm.get() {
                            view! {
                                <span class="inline-confirm">
                                    <button
                                        type="button"
                                        class="button button-danger button-small"
                                        disabled=move || busy.get()
                                        on:click=remove
                                    >
                                        {remove_label}
                                    </button>
                                    <button type="button" class="button button-small" on:click=move |_| confirm.set(false)>
                                        "Garder"
                                    </button>
                                </span>
                            }
                            .into_any()
                        } else {
                            view! {
                                <button type="button" class="button button-small" on:click=move |_| confirm.set(true)>
                                    {if entry.editable { "Supprimer…" } else { "Retirer…" }}
                                </button>
                            }
                            .into_any()
                        }}
                    })}
                </div>
            })}
        </article>
    }
}

/// Saisie d'une entrée : nouvelle, ou modification d'une existante.
#[component]
fn JournalEditor(
    campaign: CampaignId,
    side: JournalSide,
    entry: Option<JournalEntryId>,
    draft: JournalEntryDraft,
    recipients: Memo<Vec<(CharacterId, String)>>,
    on_saved: impl Fn(JournalView) + Copy + Send + Sync + 'static,
    on_close: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let character = RwSignal::new(draft.character);
    let category = RwSignal::new(draft.category);
    let title = RwSignal::new(draft.title);
    let body = RwSignal::new(draft.body);
    let visibility = RwSignal::new(draft.visibility);
    let status = RwSignal::new(draft.status);
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    let field_error = move |field: &'static str| error_on(errors, field.into());
    let whole_table = move || character.get().is_none();

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        let draft = JournalEntryDraft {
            character: character.get_untracked(),
            category: category.get_untracked(),
            title: title.get_untracked(),
            body: body.get_untracked(),
            visibility: visibility.get_untracked(),
            status: status.get_untracked(),
        };
        if side == JournalSide::Player && draft.character.is_none() {
            errors.set(vec![FieldError {
                field: "character".into(),
                message: "Choisissez le personnage dans le journal duquel écrire.".into(),
            }]);
            return;
        }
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
            let result = match entry {
                Some(id) => api::put::<_, JournalView>(&side.entry(campaign, id), &draft).await,
                None => api::post::<_, JournalView>(&side.journal(campaign), &draft).await,
            };
            busy.set(false);
            match result {
                Ok(view) => {
                    on_saved(view);
                    on_close();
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

    view! {
        <form class="journal-editor" on:submit=submit novalidate>
            <div class="journal-editor-row">
                <label class="field">
                    <span class="field-label">"Journal"</span>
                    <select
                        class="input"
                        class:invalid=move || field_error("character").is_some()
                        on:change=move |ev| {
                            let value = event_target_value(&ev);
                            character.set(value.parse().ok());
                        }
                    >
                        {(side == JournalSide::GameMaster).then(|| view! {
                            <option value="" selected=move || character.get().is_none()>"Toute la table"</option>
                        })}
                        <For
                            each=move || recipients.get()
                            key=|(id, name)| (*id, name.clone())
                            children=move |(id, name)| view! {
                                <option value=id.to_string() selected=move || character.get() == Some(id)>
                                    {journal_of(&name)}
                                </option>
                            }
                        />
                    </select>
                    {move || field_error("character").map(|m| view! { <span class="field-error">{m}</span> })}
                </label>
                <label class="field">
                    <span class="field-label">"Catégorie"</span>
                    <select
                        class="input"
                        on:change=move |ev| {
                            if let Some(c) = JournalCategory::from_code(&event_target_value(&ev)) {
                                category.set(c);
                            }
                        }
                    >
                        {JournalCategory::ALL.into_iter().map(|c| view! {
                            <option value=c.code() selected=move || category.get() == c>{c.label()}</option>
                        }).collect_view()}
                    </select>
                </label>
                <Show when=move || category.get().has_status()>
                    <label class="field">
                        <span class="field-label">"État"</span>
                        <select
                            class="input"
                            on:change=move |ev| {
                                if let Some(s) = JournalStatus::from_code(&event_target_value(&ev)) {
                                    status.set(s);
                                }
                            }
                        >
                            {JournalStatus::ALL.into_iter().map(|s| view! {
                                <option value=s.code() selected=move || status.get() == s>{s.label()}</option>
                            }).collect_view()}
                        </select>
                    </label>
                </Show>
            </div>
            <label class="field">
                <span class="field-label">"Titre"</span>
                <input
                    type="text"
                    class="input"
                    class:invalid=move || field_error("title").is_some()
                    maxlength=JOURNAL_TITLE_MAX_CHARS
                    bind:value=title
                />
                {move || field_error("title").map(|m| view! { <span class="field-error">{m}</span> })}
            </label>
            <label class="field">
                <span class="field-label">"Texte"</span>
                <textarea
                    class="input"
                    class:invalid=move || field_error("body").is_some()
                    rows=6
                    maxlength=JOURNAL_BODY_MAX_CHARS
                    prop:value=move || body.get()
                    on:input=move |ev| body.set(event_target_value(&ev))
                ></textarea>
                {move || field_error("body").map(|m| view! { <span class="field-error">{m}</span> })}
            </label>
            {move || if whole_table() {
                view! {
                    <p class="field-hint">
                        "Une publication pour toute la table est lue par tous les joueurs."
                    </p>
                }
                .into_any()
            } else {
                view! {
                    <fieldset class="choices">
                        <legend>"Qui la lit"</legend>
                        {JournalVisibility::ALL.into_iter().map(|v| view! {
                            <label class="choice">
                                <input
                                    type="radio"
                                    name=format!("journal-visibility-{}", entry.map(|e| e.to_string()).unwrap_or_default())
                                    prop:checked=move || visibility.get() == v
                                    on:change=move |_| visibility.set(v)
                                />
                                <span class="choice-text">
                                    <span>{v.label()}</span>
                                    <span class="choice-hint">{visibility_hint(side, v)}</span>
                                </span>
                            </label>
                        }).collect_view()}
                    </fieldset>
                }
                .into_any()
            }}
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <div class="form-actions">
                <button type="submit" class="button button-primary" disabled=move || busy.get()>
                    {match (entry.is_some(), side) {
                        (true, _) => "Enregistrer",
                        (false, JournalSide::GameMaster) => "Publier",
                        (false, JournalSide::Player) => "Ajouter au journal",
                    }}
                </button>
                <button type="button" class="button button-small" on:click=move |_| on_close()>
                    "Annuler"
                </button>
            </div>
        </form>
    }
}

/// Saisie reprise d'une entrée affichée.
trait FromView {
    fn from_view(entry: &JournalEntryView) -> Self;
}

impl FromView for JournalEntryDraft {
    fn from_view(entry: &JournalEntryView) -> Self {
        Self {
            character: entry.character,
            category: entry.category,
            title: entry.title.clone(),
            body: entry.body.clone(),
            visibility: entry.visibility,
            status: entry.status,
        }
    }
}
