//! Sauvegardes du serveur : en créer, en restaurer, en télécharger, en
//! supprimer ; journal du serveur.

use jdr_shared::{BackupInfo, BackupKind, BackupOverview, Empty, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;

use crate::api::{self, ClientError, Load};
use crate::auth::{RequireGm, use_auth};
use crate::components::{ErrorNotice, Loading, format_size};
use crate::js;
use crate::pages::history::HistoryList;

#[component]
pub fn BackupsPage() -> impl IntoView {
    view! {
        <RequireGm>
            <Backups />
        </RequireGm>
    }
}

/// Action en attente de confirmation sur une sauvegarde.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Pending {
    Restore(String),
    Delete(String),
}

#[component]
fn Backups() -> impl IntoView {
    let auth = use_auth();
    let overview = RwSignal::new(Load::<BackupOverview>::Loading);
    let pending = RwSignal::new(None::<Pending>);
    let busy = RwSignal::new(false);
    let failure = RwSignal::new(None::<ClientError>);
    let notice = RwSignal::new(None::<String>);
    // Augmente après chaque action, pour recharger le journal.
    let version = RwSignal::new(0_u32);

    let reload = move || {
        spawn_local(async move {
            let result = api::get::<BackupOverview>(routes::BACKUPS).await;
            if let Err(error) = &result {
                auth.handle(error);
            }
            overview.set(result.into());
            version.update(|n| *n += 1);
        });
    };
    reload();

    let fail = move |error: ClientError| {
        auth.handle(&error);
        failure.set(Some(error));
    };

    let create = move |_| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        failure.set(None);
        notice.set(None);
        spawn_local(async move {
            match api::post::<_, BackupInfo>(routes::BACKUPS, &Empty {}).await {
                Ok(backup) => {
                    notice.set(Some(format!(
                        "Sauvegarde créée ({}).",
                        format_size(backup.byte_size)
                    )));
                    reload();
                }
                Err(error) => fail(error),
            }
            busy.set(false);
        });
    };

    let confirm = move |action: Pending| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        failure.set(None);
        notice.set(None);
        spawn_local(async move {
            let result = match &action {
                Pending::Restore(name) => {
                    api::post::<_, BackupInfo>(&routes::backup_restore(name), &Empty {})
                        .await
                        .map(|safety| {
                            format!(
                                "Sauvegarde restaurée. L'état d'avant est gardé dans la \
                                 sauvegarde « {} » du {} : restaurez-la pour revenir en arrière.",
                                safety.kind.label(),
                                js::format_date(&safety.created_at.to_rfc3339())
                            )
                        })
                }
                Pending::Delete(name) => api::delete_with(&routes::backup(name), &Empty {})
                    .await
                    .map(|()| "Sauvegarde supprimée.".to_owned()),
            };
            match result {
                Ok(message) => {
                    pending.set(None);
                    notice.set(Some(message));
                    reload();
                }
                Err(error) => fail(error),
            }
            busy.set(false);
        });
    };

    view! {
        <section class="page">
            <A href="/mj" attr:class="back-link">"← Toutes les campagnes"</A>
            <header class="page-header">
                <div>
                    <p class="kicker">"Espace maître du jeu"</p>
                    <h1>"Sauvegardes"</h1>
                </div>
                <button
                    type="button"
                    class="button button-primary"
                    disabled=move || busy.get()
                    on:click=create
                >
                    {move || if busy.get() { "Patientez…" } else { "Sauvegarder maintenant" }}
                </button>
            </header>

            {move || notice.get().map(|message| view! { <p class="notice notice-info" role="status">{message}</p> })}
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}

            <div class="campaign-layout">
                <div class="campaign-main">
                    <div class="panel">
                        <h2>"Sauvegardes de la base"</h2>
                        {move || match overview.get() {
                            Load::Loading => view! { <Loading /> }.into_any(),
                            Load::Failed(error) => view! { <ErrorNotice error=error /> }.into_any(),
                            Load::Ready(overview) if overview.backups.is_empty() => view! {
                                <p class="muted">
                                    "Aucune sauvegarde pour l'instant. La première sera faite "
                                    "automatiquement dès qu'une campagne existe, ou maintenant avec "
                                    "le bouton ci-dessus."
                                </p>
                            }
                            .into_any(),
                            Load::Ready(overview) => view! {
                                <ul class="backup-list">
                                    {overview
                                        .backups
                                        .into_iter()
                                        .map(|backup| view! {
                                            <BackupRow
                                                backup=backup
                                                pending=pending
                                                busy=busy
                                                on_confirm=confirm
                                            />
                                        })
                                        .collect_view()}
                                </ul>
                            }
                            .into_any(),
                        }}
                    </div>
                    <div class="panel">
                        <h2>"Journal du serveur"</h2>
                        <p class="muted">
                            "Sauvegardes, restaurations et suppressions de campagnes. L'historique "
                            "de chaque campagne est dans son onglet « Historique »."
                        </p>
                        <HistoryList
                            path=routes::SERVER_HISTORY.to_owned()
                            active=Signal::derive(|| true)
                            version=version
                            empty="Rien n'a encore été noté."
                        />
                    </div>
                </div>
                <aside class="campaign-side">
                    <div class="panel">
                        <h2>"Comment ça marche"</h2>
                        <p>
                            "Une sauvegarde contient tout le serveur : campagnes, joueurs, "
                            "personnages, séances, images et historique."
                        </p>
                        {move || match overview.get() {
                            Load::Ready(overview) => view! {
                                <p>
                                    {format!(
                                        "Le serveur en fait une automatiquement à sa fermeture, et \
                                         toutes les {} heures quand quelque chose a changé. Il garde \
                                         les {} dernières ; les sauvegardes manuelles restent jusqu'à \
                                         ce que vous les supprimiez.",
                                        overview.automatic_every_hours,
                                        overview.automatic_kept
                                    )}
                                </p>
                                <p class="muted">"Dossier, sur la machine du serveur :"</p>
                                <p class="backup-folder">{overview.folder}</p>
                            }
                            .into_any(),
                            _ => ().into_any(),
                        }}
                        <p class="muted">
                            "Pour changer d'ordinateur : téléchargez une sauvegarde, déposez-la "
                            "dans ce dossier sur la nouvelle installation, puis restaurez-la ici. "
                            "Pour ne déplacer qu'une campagne, utilisez plutôt son export."
                        </p>
                    </div>
                </aside>
            </div>
        </section>
    }
}

#[component]
fn BackupRow(
    backup: BackupInfo,
    pending: RwSignal<Option<Pending>>,
    busy: RwSignal<bool>,
    on_confirm: impl Fn(Pending) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let date = js::format_date(&backup.created_at.to_rfc3339());
    let restore = Pending::Restore(backup.name.clone());
    let delete = Pending::Delete(backup.name.clone());
    let asking_restore = {
        let restore = restore.clone();
        move || pending.get().as_ref() == Some(&restore)
    };
    let asking_delete = {
        let delete = delete.clone();
        move || pending.get().as_ref() == Some(&delete)
    };
    let kind_class = match backup.kind {
        BackupKind::Manual => "badge badge-active",
        BackupKind::Automatic => "badge",
        BackupKind::BeforeRestore | BackupKind::BeforeUpgrade => "badge badge-preparation",
    };

    view! {
        <li class="backup">
            <div class="backup-who">
                <span class="backup-date">{date.clone()}</span>
                <span class="backup-meta">
                    <span class=kind_class>{backup.kind.label()}</span>
                    " · "
                    {format_size(backup.byte_size)}
                </span>
                <span class="backup-file">{backup.name.clone()}</span>
            </div>
            <div class="member-actions">
                <a class="button button-small" href=routes::backup_file(&backup.name) download=backup.name.clone()>
                    "Télécharger"
                </a>
                <button
                    type="button"
                    class="button button-small"
                    disabled=move || busy.get()
                    on:click={
                        let restore = restore.clone();
                        move |_| pending.set(Some(restore.clone()))
                    }
                >
                    "Restaurer…"
                </button>
                <button
                    type="button"
                    class="button button-small button-danger"
                    disabled=move || busy.get()
                    on:click={
                        let delete = delete.clone();
                        move |_| pending.set(Some(delete.clone()))
                    }
                >
                    "Supprimer…"
                </button>
            </div>
            <Show when=asking_restore.clone()>
                <div class="notice notice-info backup-confirm">
                    <p>
                        {format!(
                            "Toutes les données du serveur reviendront à leur état du {date} : \
                             ce qui a été fait depuis sera remplacé. Une sauvegarde de l'état \
                             actuel est faite juste avant, pour pouvoir revenir en arrière."
                        )}
                    </p>
                    <div class="form-actions">
                        <button
                            type="button"
                            class="button button-primary"
                            disabled=move || busy.get()
                            on:click={
                                let restore = restore.clone();
                                move |_| on_confirm(restore.clone())
                            }
                        >
                            {move || if busy.get() { "Restauration…" } else { "Restaurer cette sauvegarde" }}
                        </button>
                        <button type="button" class="button" disabled=move || busy.get() on:click=move |_| pending.set(None)>
                            "Annuler"
                        </button>
                    </div>
                </div>
            </Show>
            <Show when=asking_delete.clone()>
                <div class="notice notice-error backup-confirm">
                    <p>"Ce fichier de sauvegarde sera effacé définitivement."</p>
                    <div class="form-actions">
                        <button
                            type="button"
                            class="button button-danger"
                            disabled=move || busy.get()
                            on:click={
                                let delete = delete.clone();
                                move |_| on_confirm(delete.clone())
                            }
                        >
                            {move || if busy.get() { "Suppression…" } else { "Supprimer définitivement" }}
                        </button>
                        <button type="button" class="button" disabled=move || busy.get() on:click=move |_| pending.set(None)>
                            "Annuler"
                        </button>
                    </div>
                </div>
            </Show>
        </li>
    }
}
