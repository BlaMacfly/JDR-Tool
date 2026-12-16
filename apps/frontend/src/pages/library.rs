//! Packs de contenu : la bibliothèque du serveur (page `/mj/packs`) et, dans
//! la fiche d'une campagne, l'ajout d'un pack et la création d'un pack.

use jdr_core::pack::{LibraryPack, PackContents, PackReport};
use jdr_core::{Campaign, CampaignId, CharacterId, CharacterKind, FieldError};
use jdr_shared::{AppliedPack, ApplyPackRequest, Empty, GmCharacter, PackExportRequest, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::use_navigate;

use crate::api::{self, ClientError, Load, field_reason};
use crate::auth::{RequireGm, use_auth};
use crate::components::{ErrorNotice, FilePicker, Loading, TextArea, TextField, format_size};
use crate::js;

/// « 3 échelles · 12 statistiques · 2 créatures ».
pub fn contents_summary(contents: &PackContents) -> String {
    let parts = [
        (contents.scales, "échelle", "échelles"),
        (contents.stats, "statistique", "statistiques"),
        (
            contents.abilities,
            "compétence ou capacité",
            "compétences et capacités",
        ),
        (contents.slots, "emplacement", "emplacements"),
        (contents.rarities, "rareté", "raretés"),
        (contents.qualities, "qualité", "qualités"),
        (contents.currencies, "monnaie", "monnaies"),
        (contents.items, "objet", "objets"),
        (contents.schools, "école de magie", "écoles de magie"),
        (contents.spells, "sort", "sorts"),
        (contents.states, "état", "états"),
        (
            contents.dice_presets,
            "lancer prédéfini",
            "lancers prédéfinis",
        ),
        (contents.npcs, "PNJ", "PNJ"),
        (
            contents.adversaries,
            "créature ou adversaire",
            "créatures et adversaires",
        ),
        (contents.templates, "modèle", "modèles"),
    ];
    let listed: Vec<String> = parts
        .iter()
        .filter(|(n, _, _)| *n > 0)
        .map(|(n, one, many)| format!("{n} {}", if *n == 1 { one } else { many }))
        .collect();
    if listed.is_empty() {
        "rien".to_owned()
    } else {
        listed.join(" · ")
    }
}

#[component]
pub fn LibraryPage() -> impl IntoView {
    view! {
        <RequireGm>
            <Library />
        </RequireGm>
    }
}

#[component]
fn Library() -> impl IntoView {
    let auth = use_auth();
    let packs = RwSignal::new(Load::<Vec<LibraryPack>>::Loading);
    let busy = RwSignal::new(false);
    let failure = RwSignal::new(None::<ClientError>);
    let notice = RwSignal::new(None::<String>);
    let removing = RwSignal::new(None::<uuid::Uuid>);
    let navigate = use_navigate();

    let reload = move || {
        spawn_local(async move {
            let result = api::get::<Vec<LibraryPack>>(routes::LIBRARY).await;
            if let Err(error) = &result {
                auth.handle(error);
            }
            packs.set(result.into());
        });
    };
    reload();
    let fail = move |error: ClientError| {
        auth.handle(&error);
        failure.set(Some(error));
        busy.set(false);
    };

    let install = move |file: web_sys::File| {
        failure.set(None);
        notice.set(None);
        busy.set(true);
        spawn_local(async move {
            match api::upload_json_file::<LibraryPack>(routes::LIBRARY, &file).await {
                Ok(pack) => {
                    notice.set(Some(format!(
                        "« {} » {} est dans la bibliothèque.",
                        pack.manifest.name, pack.manifest.version
                    )));
                    busy.set(false);
                    reload();
                }
                Err(error) => fail(error),
            }
        });
    };
    let new_campaign = Callback::new(move |id: uuid::Uuid| {
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        busy.set(true);
        let navigate = navigate.clone();
        spawn_local(async move {
            match api::post::<_, Campaign>(&routes::library_pack_campaign(id), &Empty {}).await {
                Ok(campaign) => navigate(
                    &format!("/mj/campagnes/{}", campaign.id),
                    Default::default(),
                ),
                Err(error) => fail(error),
            }
        });
    });
    let remove = move |id: uuid::Uuid| {
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        notice.set(None);
        busy.set(true);
        spawn_local(async move {
            match api::delete(&routes::library_pack(id)).await {
                Ok(()) => {
                    removing.set(None);
                    notice.set(Some("Pack retiré de la bibliothèque.".to_owned()));
                    busy.set(false);
                    reload();
                }
                Err(error) => fail(error),
            }
        });
    };

    view! {
        <section class="page">
            <A href="/mj" attr:class="back-link">"← Toutes les campagnes"</A>
            <header class="page-header">
                <div>
                    <p class="kicker">"Espace maître du jeu"</p>
                    <h1>"Packs de contenu"</h1>
                </div>
                <FilePicker
                    label="Ajouter un pack"
                    accept=".json,application/json"
                    on_pick=install
                    busy=busy
                    class="button button-primary file-button"
                />
            </header>

            {move || notice.get().map(|message| view! { <p class="notice notice-info" role="status">{message}</p> })}
            {move || failure.get().map(|error| view! {
                <div class="notice notice-error" role="alert">
                    <p><strong>"Opération impossible."</strong>" "{error.message}</p>
                </div>
            })}

            <div class="campaign-layout">
                <div class="campaign-main">
                    {move || match packs.get() {
                        Load::Loading => view! { <Loading /> }.into_any(),
                        Load::Failed(error) => view! { <ErrorNotice error=error /> }.into_any(),
                        Load::Ready(list) if list.is_empty() => view! {
                            <div class="empty">
                                <h2>"La bibliothèque est vide"</h2>
                                <p>
                                    "Ajoutez un pack reçu d'un autre MJ, ou faites-en un depuis une "
                                    "de vos campagnes : onglet « Campagne », panneau « Packs de "
                                    "contenu »."
                                </p>
                            </div>
                        }
                        .into_any(),
                        Load::Ready(list) => list
                            .into_iter()
                            .map(|pack| {
                                let id = pack.manifest.id;
                                let manifest = pack.manifest.clone();
                                let byline = [
                                    (!manifest.author.is_empty()).then(|| format!("par {}", manifest.author)),
                                    (!manifest.license.is_empty()).then(|| format!("licence : {}", manifest.license)),
                                    Some(format_size(pack.size)),
                                    Some(format!(
                                        "ajouté le {}",
                                        js::format_date(&pack.installed_at.to_rfc3339())
                                    )),
                                ]
                                .into_iter()
                                .flatten()
                                .collect::<Vec<_>>()
                                .join(" · ");
                                view! {
                                    <article class="panel">
                                        <h2>{format!("{} — {}", manifest.name, manifest.version)}</h2>
                                        <p class="muted">{byline}</p>
                                        {(!manifest.description.is_empty()).then(|| view! {
                                            <p class="prose">{manifest.description.clone()}</p>
                                        })}
                                        <p>{format!("Contient : {}.", contents_summary(&pack.contents))}</p>
                                        <Show
                                            when=move || removing.get() == Some(id)
                                            fallback=move || view! {
                                                <div class="form-actions">
                                                    <button
                                                        type="button"
                                                        class="button button-small"
                                                        disabled=move || busy.get()
                                                        on:click=move |_| new_campaign.run(id)
                                                    >
                                                        "Nouvelle campagne"
                                                    </button>
                                                    <a class="button button-small" href=routes::library_pack_file(id) download="">
                                                        "Télécharger"
                                                    </a>
                                                    <button
                                                        type="button"
                                                        class="button button-small"
                                                        on:click=move |_| removing.set(Some(id))
                                                    >
                                                        "Retirer…"
                                                    </button>
                                                </div>
                                            }
                                        >
                                            <p class="muted">
                                                "Les campagnes auxquelles il a été ajouté gardent ce "
                                                "qu'il leur a apporté."
                                            </p>
                                            <div class="form-actions">
                                                <button
                                                    type="button"
                                                    class="button button-danger button-small"
                                                    disabled=move || busy.get()
                                                    on:click=move |_| remove(id)
                                                >
                                                    "Retirer de la bibliothèque"
                                                </button>
                                                <button
                                                    type="button"
                                                    class="button button-small"
                                                    on:click=move |_| removing.set(None)
                                                >
                                                    "Annuler"
                                                </button>
                                            </div>
                                        </Show>
                                    </article>
                                }
                            })
                            .collect_view()
                            .into_any(),
                    }}
                </div>
                <aside class="campaign-side">
                    <div class="panel">
                        <h2>"Comment ça marche"</h2>
                        <p>
                            "Un pack réunit des règles (statistiques, compétences, objets, magie, "
                            "états, dés) et des personnages non joueurs : PNJ, créatures, modèles. "
                            "C'est un fichier à partager avec d'autres MJ."
                        </p>
                        <p>
                            "« Nouvelle campagne » en crée une avec le contenu du pack seul. Pour "
                            "l'ajouter à une campagne existante, ouvrez-la : onglet « Campagne », "
                            "panneau « Packs de contenu »."
                        </p>
                        <p class="muted">
                            "Ne partagez que ce que vous avez le droit de diffuser : précisez la "
                            "licence en créant un pack."
                        </p>
                    </div>
                </aside>
            </div>
        </section>
    }
}

/// Dans la fiche d'une campagne : packs déjà ajoutés, ajout d'un pack de la
/// bibliothèque, création d'un pack.
#[component]
pub fn ContentPacksPanel(campaign: CampaignId) -> impl IntoView {
    let auth = use_auth();
    let library = RwSignal::new(Load::<Vec<LibraryPack>>::Loading);
    let applied = RwSignal::new(Vec::<AppliedPack>::new());
    let chosen = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let failure = RwSignal::new(None::<ClientError>);
    let report = RwSignal::new(None::<(String, PackReport)>);
    let making = RwSignal::new(false);

    let reload = move || {
        spawn_local(async move {
            let result = api::get::<Vec<LibraryPack>>(routes::LIBRARY).await;
            if let Err(error) = &result {
                auth.handle(error);
            }
            if let Ok(list) = &result
                && chosen.get_untracked().is_empty()
                && let Some(first) = list.first()
            {
                chosen.set(first.manifest.id.to_string());
            }
            library.set(result.into());
            if let Ok(list) =
                api::get::<Vec<AppliedPack>>(&routes::campaign_content(campaign)).await
            {
                applied.set(list);
            }
        });
    };
    reload();

    let apply = move |_| {
        let Ok(pack) = chosen.get_untracked().parse::<uuid::Uuid>() else {
            return;
        };
        if busy.get_untracked() {
            return;
        }
        let name = library.with_untracked(|l| match l {
            Load::Ready(list) => list
                .iter()
                .find(|p| p.manifest.id == pack)
                .map(|p| p.manifest.name.clone())
                .unwrap_or_default(),
            _ => String::new(),
        });
        busy.set(true);
        failure.set(None);
        report.set(None);
        spawn_local(async move {
            match api::post::<_, PackReport>(
                &routes::campaign_content(campaign),
                &ApplyPackRequest { pack },
            )
            .await
            {
                Ok(done) => {
                    report.set(Some((name, done)));
                    reload();
                }
                Err(error) => {
                    auth.handle(&error);
                    failure.set(Some(error));
                }
            }
            busy.set(false);
        });
    };

    view! {
        <div class="panel">
            <h2>"Packs de contenu"</h2>
            <p class="muted">
                "Ajoutez à cette campagne les règles et les personnages d'un pack de la "
                <A href="/mj/packs">"bibliothèque"</A>
                ". Ce que la campagne a déjà sous le même nom est gardé tel quel ; le reste "
                "est ajouté."
            </p>
            {move || match library.get() {
                Load::Loading => view! { <Loading /> }.into_any(),
                Load::Failed(error) => view! { <ErrorNotice error=error /> }.into_any(),
                Load::Ready(list) if list.is_empty() => view! {
                    <p class="muted">"La bibliothèque est vide."</p>
                }
                .into_any(),
                Load::Ready(list) => view! {
                    <div class="form-actions">
                        <label class="field">
                            <span class="field-label">"Pack"</span>
                            <select
                                class="input"
                                prop:value=move || chosen.get()
                                on:change=move |ev| chosen.set(event_target_value(&ev))
                            >
                                {list.into_iter().map(|pack| {
                                    let id = pack.manifest.id.to_string();
                                    view! {
                                        <option value=id.clone() selected=move || chosen.get() == id>
                                            {format!("{} — {}", pack.manifest.name, pack.manifest.version)}
                                        </option>
                                    }
                                }).collect_view()}
                            </select>
                        </label>
                        <button
                            type="button"
                            class="button button-primary button-small"
                            disabled=move || busy.get()
                            on:click=apply
                        >
                            {move || if busy.get() { "Ajout…" } else { "Ajouter à la campagne" }}
                        </button>
                    </div>
                }
                .into_any(),
            }}
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            {move || report.get().map(|(name, done)| view! {
                <div class="notice notice-info" role="status">
                    <p><strong>{format!("« {name} » ajouté.")}</strong></p>
                    <p>{format!("Ajouté : {}.", contents_summary(&done.added))}</p>
                    <p>{format!("Déjà présent, gardé tel quel : {}.", contents_summary(&done.kept))}</p>
                    {(!done.renamed.is_empty()).then(|| view! {
                        <p>"Ajouté sous un autre nom, le nom étant pris par un élément différent :"</p>
                        <ul>{done.renamed.iter().map(|line| view! { <li>{line.clone()}</li> }).collect_view()}</ul>
                    })}
                </div>
            })}
            {move || {
                let list = applied.get();
                (!list.is_empty()).then(|| view! {
                    <h3>"Déjà ajoutés"</h3>
                    <ul class="plain-list">
                        {list.into_iter().map(|pack| view! {
                            <li>
                                {format!("{} — {}", pack.name, pack.version)}
                                <span class="roster-meta">
                                    {format!(" le {}", js::format_date(&pack.applied_at.to_rfc3339()))}
                                </span>
                            </li>
                        }).collect_view()}
                    </ul>
                })
            }}
            <Show
                when=move || making.get()
                fallback=move || view! {
                    <div class="form-actions">
                        <button type="button" class="button button-small" on:click=move |_| making.set(true)>
                            "Faire un pack de cette campagne…"
                        </button>
                    </div>
                }
            >
                <MakePackForm
                    campaign=campaign
                    on_made=reload
                    on_done=move || {
                        making.set(false);
                        reload();
                    }
                />
            </Show>
        </div>
    }
}

/// Créer un pack des règles de la campagne et de personnages choisis.
#[component]
fn MakePackForm(
    campaign: CampaignId,
    /// Le pack vient d'entrer dans la bibliothèque.
    on_made: impl Fn() + Copy + Send + Sync + 'static,
    on_done: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let name = RwSignal::new(String::new());
    let version = RwSignal::new("1.0".to_owned());
    let author = RwSignal::new(String::new());
    let license = RwSignal::new(String::new());
    let description = RwSignal::new(String::new());
    let errors = RwSignal::new(Vec::<FieldError>::new());
    let characters = RwSignal::new(Load::<Vec<GmCharacter>>::Loading);
    let picked = RwSignal::new(Vec::<CharacterId>::new());
    let busy = RwSignal::new(false);
    let failure = RwSignal::new(None::<ClientError>);
    let made = RwSignal::new(None::<LibraryPack>);

    spawn_local(async move {
        let result = api::get::<Vec<GmCharacter>>(&routes::campaign_characters(campaign)).await;
        if let Err(error) = &result {
            auth.handle(error);
        }
        characters.set(
            result
                .map(|list| {
                    list.into_iter()
                        .filter(|c| {
                            c.character.role.kind != CharacterKind::Player
                                || c.character.role.template
                        })
                        .collect()
                })
                .into(),
        );
    });

    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if busy.get_untracked() {
            return;
        }
        let mut problems = Vec::new();
        if name.get_untracked().trim().is_empty() {
            problems.push(FieldError {
                field: "pack_name".into(),
                message: "Donnez un nom au pack.".into(),
            });
        }
        if version.get_untracked().trim().is_empty() {
            problems.push(FieldError {
                field: "pack_version".into(),
                message: "Indiquez une version (« 1.0 », par exemple).".into(),
            });
        }
        errors.set(problems.clone());
        if !problems.is_empty() {
            return;
        }
        let request = PackExportRequest {
            id: None,
            name: name.get_untracked(),
            version: version.get_untracked(),
            author: author.get_untracked(),
            description: description.get_untracked(),
            license: license.get_untracked(),
            characters: picked.get_untracked(),
        };
        busy.set(true);
        failure.set(None);
        spawn_local(async move {
            match api::post::<_, LibraryPack>(&routes::campaign_content_pack(campaign), &request)
                .await
            {
                Ok(pack) => {
                    made.set(Some(pack));
                    on_made();
                }
                Err(error) => {
                    auth.handle(&error);
                    failure.set(Some(field_reason(error)));
                }
            }
            busy.set(false);
        });
    };

    view! {
        {move || match made.get() {
            Some(pack) => view! {
                <div class="notice notice-info" role="status">
                    <p>
                        <strong>{format!("« {} » {} est dans la bibliothèque.", pack.manifest.name, pack.manifest.version)}</strong>
                    </p>
                    <p>{format!("Contient : {}.", contents_summary(&pack.contents))}</p>
                    <div class="form-actions">
                        <a class="button button-small" href=routes::library_pack_file(pack.manifest.id) download="">
                            "Télécharger le fichier"
                        </a>
                        <button type="button" class="button button-small" on:click=move |_| on_done()>
                            "Fermer"
                        </button>
                    </div>
                </div>
            }
            .into_any(),
            None => view! {
                <form class="form" on:submit=submit novalidate>
                    <h3>"Nouveau pack"</h3>
                    <p class="muted">
                        "Le pack reprend toutes les règles de la campagne, et les personnages "
                        "cochés, sans leur lieu. Les personnages joueurs n'y vont jamais."
                    </p>
                    <TextField label="Nom" name="pack_name" value=name errors=errors placeholder="Bestiaire des marais" />
                    <TextField label="Version" name="pack_version" value=version errors=errors />
                    <TextField label="Auteur" name="pack_author" value=author errors=errors hint="Facultatif." />
                    <TextField
                        label="Licence"
                        name="pack_license"
                        value=license
                        errors=errors
                        placeholder="CC BY 4.0"
                        hint="Conditions de réutilisation pour les MJ qui le recevront."
                    />
                    <TextArea label="Description" name="pack_description" value=description errors=errors rows=3 />
                    <fieldset class="choice-list">
                        <legend class="field-label">"Personnages"</legend>
                        {move || match characters.get() {
                            Load::Loading => view! { <Loading /> }.into_any(),
                            Load::Failed(error) => view! { <ErrorNotice error=error /> }.into_any(),
                            Load::Ready(list) if list.is_empty() => view! {
                                <p class="muted">"Aucun PNJ, créature ou modèle dans cette campagne."</p>
                            }
                            .into_any(),
                            Load::Ready(list) => list.into_iter().map(|c| {
                                let id = c.character.id;
                                let kind = if c.character.role.template {
                                    format!("modèle ({})", c.character.role.kind.label())
                                } else {
                                    c.character.role.kind.label().to_owned()
                                };
                                view! {
                                    <label class="choice">
                                        <input
                                            type="checkbox"
                                            prop:checked=move || picked.with(|p| p.contains(&id))
                                            on:change=move |ev| {
                                                let on = event_target_checked(&ev);
                                                picked.update(|p| {
                                                    p.retain(|x| *x != id);
                                                    if on {
                                                        p.push(id);
                                                    }
                                                });
                                            }
                                        />
                                        <span>{c.character.name.clone()}</span>
                                        <span class="roster-meta">{kind}</span>
                                    </label>
                                }
                            }).collect_view().into_any(),
                        }}
                    </fieldset>
                    {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
                    <div class="form-actions">
                        <button type="submit" class="button button-primary button-small" disabled=move || busy.get()>
                            {move || if busy.get() { "Création…" } else { "Créer le pack" }}
                        </button>
                        <button type="button" class="button button-small" on:click=move |_| on_done()>
                            "Annuler"
                        </button>
                    </div>
                </form>
            }
            .into_any(),
        }}
    }
}
