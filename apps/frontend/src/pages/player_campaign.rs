//! Une campagne vue par un joueur : l'état de sa demande, la présentation
//! écrite par le MJ, les séances, son personnage, le groupe.

use jdr_core::{
    CampaignId, CharacterId, CharacterProfile, CharacterSheet, FieldError, InventoryEntryId, Keep,
    MembershipStatus, SheetField,
};
use jdr_shared::{
    CharacterCard, Empty, ErrorCode, OwnCharacter, PartyMember, PlayerCampaignView, ProfileUpdate,
    SessionSummary, routes,
};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_params_map};

use crate::api::{self, ClientError, Load};
use crate::audio::{AmbianceNotice, SoundEffect, use_audio};
use crate::auth::use_auth;
use crate::components::{
    ErrorNotice, ImagePicker, Loading, MembershipBadge, Portrait, StatusBadge, TextArea, TextField,
    chosen_gm_name,
};
use crate::js;
use crate::live::{Topics, provide_live, refresh_on};
use crate::pages::abilities::{AbilityList, PlayerAbilitiesEditor};
use crate::pages::dice::{DiceSide, DiceTable, RollAs};
use crate::pages::inventory::{InventoryView, PlayerInventoryEditor};
use crate::pages::journal::{JournalPanel, JournalSide};
use crate::pages::magic::PlayerMagic;
use crate::pages::notifications::{LiveStatus, PlayerNotifications};
use crate::pages::player_market::PlayerMarketPanel;
use crate::pages::player_society::PlayerSocietyPanel;
use crate::pages::player_world::{PlayerMapSlot, PlayerWorldPanel, map_open};
use crate::pages::remote::TunnelBanner;
use crate::pages::sheet::{SheetEditor, SheetInputs, SheetView};
use crate::pages::stats::StatList;

#[component]
pub fn PlayerCampaignPage() -> impl IntoView {
    let auth = use_auth();
    let state = Memo::new(move |_| {
        auth.me.with(|me| match me {
            Load::Loading => None,
            Load::Ready(me) => Some(me.player.is_some()),
            Load::Failed(_) => Some(false),
        })
    });
    // Une carte ouverte prend toute la largeur.
    let wide = map_open();

    view! {
        <section class=move || if wide.get() { "page" } else { "page page-narrow" }>
            <A href="/joueur" attr:class="back-link">"← Espace joueur"</A>
            {move || match state.get() {
                None => view! { <Loading /> }.into_any(),
                Some(false) => view! {
                    <div class="panel">
                        <h2>"Aucune identité de joueur sur cet appareil"</h2>
                        <p class="muted">
                            "Rejoignez la campagne avec le code de votre MJ, ou retrouvez votre "
                            "identité avec un code de reconnexion, depuis l'espace joueur."
                        </p>
                        <A href="/joueur" attr:class="button button-primary">"Espace joueur"</A>
                    </div>
                }
                .into_any(),
                Some(true) => view! { <PlayerCampaign /> }.into_any(),
            }}
        </section>
    }
}

#[component]
fn PlayerCampaign() -> impl IntoView {
    let params = use_params_map();
    let data = RwSignal::new(None::<PlayerCampaignView>);
    let failure = RwSignal::new(None::<ClientError>);
    let loaded = RwSignal::new(false);
    let audio = use_audio();
    // Le canal temps réel de la campagne, une fois l'accès confirmé.
    let approved_id = Memo::new(move |_| {
        data.with(|d| {
            d.as_ref()
                .filter(|d| d.membership == MembershipStatus::Approved)
                .map(|d| d.id)
        })
    });
    provide_live(Signal::derive(move || {
        approved_id.get().map(routes::player_live)
    }));

    // `quiet` : rafraîchissement de fond, qui n'efface pas la page pour une
    // simple coupure passagère du réseau.
    let load = move |quiet: bool| {
        // Appelée aussi après un enregistrement, quand la page a pu être
        // quittée entre-temps.
        let Some(id) = params.try_with_untracked(|p| p.get("id")).flatten() else {
            return;
        };
        spawn_local(async move {
            match api::get::<PlayerCampaignView>(&routes::player_campaign(&id)).await {
                Ok(view) => {
                    failure.set(None);
                    // Une séance vient de s'ouvrir pendant que la page était
                    // affichée : on l'annonce.
                    let before = data.try_with_untracked(|current| {
                        current
                            .as_ref()
                            .map(|current| current.live_session.as_ref().map(|s| s.number))
                    });
                    let live = view.live_session.as_ref().map(|s| s.number);
                    if let Some(Some(before)) = before
                        && live.is_some()
                        && live != before
                    {
                        audio.play(SoundEffect::SessionStart);
                    }
                    // La page a pu être quittée pendant la requête.
                    if data
                        .try_with_untracked(|current| current.as_ref() != Some(&view))
                        .unwrap_or(false)
                    {
                        data.set(Some(view));
                    }
                }
                Err(error) => {
                    let definitive = matches!(
                        error.code,
                        Some(ErrorCode::NotFound | ErrorCode::Forbidden | ErrorCode::Unauthorized)
                    );
                    if !quiet || definitive {
                        data.set(None);
                        failure.set(Some(error));
                    }
                }
            }
            loaded.set(true);
        });
    };

    Effect::new(move |_| {
        params.track();
        load(false);
    });
    // La vue d'ensemble porte presque tout (séances, ambiance, fiches, groupe) :
    // seules les parties affichées par d'autres panneaux ne la font pas relire.
    refresh_on(
        Topics::AllBut(&[
            "rolls",
            "journal",
            "maps",
            "presence",
            "notifications",
            "world",
            "locations",
            "location-types",
            "factions",
            "faction-relations",
            "bonds",
            "events",
            "simulation",
            "society",
        ]),
        move || load(true),
    );

    let membership = Memo::new(move |_| data.with(|d| d.as_ref().map(|d| d.membership)));
    // La musique que diffuse le MJ joue tant que la page est affichée.
    let ambiance = Memo::new(move |_| data.with(|d| d.as_ref().and_then(|d| d.ambiance.clone())));
    Effect::new(move |_| audio.follow(ambiance.get()));
    on_cleanup(move || audio.follow(None));
    let approved = move || membership.get() == Some(MembershipStatus::Approved);
    let party = Memo::new(move |_| data.with(|d| d.as_ref().and_then(|d| d.party.clone())));
    let illustration = Memo::new(move |_| data.with(|d| d.as_ref().and_then(|d| d.illustration)));
    let sessions = Memo::new(move |_| {
        data.with(|d| {
            d.as_ref()
                .map(|d| (d.live_session.clone(), d.next_session.clone()))
        })
    });
    let my_ids = Memo::new(move |_| {
        data.with(|d| {
            d.as_ref()
                .map(|d| d.my_characters.iter().map(|c| c.id).collect::<Vec<_>>())
                .unwrap_or_default()
        })
    });
    let my_characters = Memo::new(move |_| {
        data.with(|d| {
            d.as_ref()
                .map(|d| d.my_characters.clone())
                .unwrap_or_default()
        })
    });
    let available =
        Memo::new(move |_| data.with(|d| d.as_ref().and_then(|d| d.available_characters.clone())));
    let can_edit =
        Memo::new(move |_| data.with(|d| d.as_ref().is_some_and(|d| d.can_edit_characters)));
    let can_choose =
        Memo::new(move |_| data.with(|d| d.as_ref().is_some_and(|d| d.can_choose_characters)));
    let roll_as = Memo::new(move |_| {
        data.with(|d| {
            d.as_ref()
                .map(|d| {
                    d.my_characters
                        .iter()
                        .map(|c| RollAs {
                            id: c.id,
                            name: c.name.clone(),
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    });
    let reload = move || load(true);
    let text = move |pick: fn(&PlayerCampaignView) -> String| {
        move || data.with(|d| d.as_ref().map(pick).unwrap_or_default())
    };
    let id = Memo::new(move |_| data.with(|d| d.as_ref().map(|d| d.id)));

    view! {
        {move || failure.get().map(|error| {
            // Retrait ou exclusion par le MJ : un état de la campagne, pas une panne.
            let decided = matches!(error.code, Some(ErrorCode::NotFound | ErrorCode::Forbidden));
            if decided {
                view! {
                    <div class="panel">
                        <p>{error.message}</p>
                        <A href="/joueur" attr:class="button">"Espace joueur"</A>
                    </div>
                }
                .into_any()
            } else {
                view! { <ErrorNotice error=error /> }.into_any()
            }
        })}
        <Show when=move || !loaded.get()>
            <Loading />
        </Show>
        {move || id.get().map(|campaign| view! { <TunnelBanner campaign=campaign /> })}
        <Show when=move || data.with(Option::is_some)>
            {move || illustration.get().map(|id| view! {
                <img class="illustration illustration-banner" src=routes::asset(id) alt="" />
            })}
            <header class="page-header">
                <div>
                    <p class="kicker">"Campagne"</p>
                    <h1>{text(|d| d.name.clone())}</h1>
                </div>
                <div class="page-header-badges">
                    <Show when=approved>
                        <LiveStatus />
                    </Show>
                    {move || data.with(|d| d.as_ref().map(|d| d.status)).map(|status| view! {
                        <StatusBadge status=status />
                    })}
                </div>
            </header>
            <AmbianceNotice />
            <div class="panel">
                <div class="found-meta">
                    {move || membership.get().map(|status| view! { <MembershipBadge status=status /> })}
                    <span class="campaign-universe">{text(|d| d.universe.clone())}</span>
                </div>
                {move || {
                    data
                        .with(|d| d.as_ref().and_then(|d| chosen_gm_name(&d.gm_name)))
                        .map(|name| view! { <p class="muted">"Maître du jeu : " {name}</p> })
                }}
                {move || membership.get().map(|status| match status {
                    MembershipStatus::Pending => view! {
                        <p class="notice notice-info" role="status">
                            "Votre demande attend l'accord du maître du jeu. Cette page se met "
                            "à jour d'elle-même."
                        </p>
                    }
                    .into_any(),
                    MembershipStatus::Approved => ().into_any(),
                    MembershipStatus::Refused => view! {
                        <div class="notice notice-info">
                            <p>"Le maître du jeu a refusé votre demande."</p>
                            <p>
                                "Pour la renouveler, saisissez à nouveau son code d'accès dans "
                                <A href="/joueur">"l'espace joueur"</A> "."
                            </p>
                        </div>
                    }
                    .into_any(),
                    MembershipStatus::Banned => ().into_any(),
                })}
            </div>
            <Show when=approved>
                {move || id.get().map(|campaign| view! { <PlayerNotifications campaign=campaign /> })}
                {move || id.get().map(|campaign| view! { <PlayerMapSlot campaign=campaign /> })}
                {move || sessions.get().and_then(|(live, next)| {
                    (live.is_some() || next.is_some()).then(|| view! {
                        <SessionNotice live=live next=next />
                    })
                })}
                {move || id.get().map(|campaign| view! {
                    <div class="panel">
                        <h2>{move || if my_ids.with(|ids| ids.len() > 1) { "Mes personnages" } else { "Mon personnage" }}</h2>
                        <For
                            each=move || my_ids.get()
                            key=|id| *id
                            children=move |character| view! {
                                <MyCharacter
                                    campaign=campaign
                                    id=character
                                    data=data
                                    can_edit=can_edit
                                    can_choose=can_choose
                                    on_changed=reload
                                />
                            }
                        />
                        <Show when=move || my_ids.with(Vec::is_empty)>
                            {move || match available.get() {
                                None => view! {
                                    <p class="muted">
                                        "Le maître du jeu ne vous a pas encore confié de personnage."
                                    </p>
                                }
                                .into_any(),
                                Some(free) if free.is_empty() => view! {
                                    <p class="muted">
                                        "Vous pourrez choisir votre personnage dès que le maître du "
                                        "jeu en aura créé."
                                    </p>
                                }
                                .into_any(),
                                Some(free) => view! {
                                    <ChooseCharacter campaign=campaign free=free on_changed=reload />
                                }
                                .into_any(),
                            }}
                        </Show>
                    </div>
                })}
                {move || id.get().map(|campaign| view! {
                    <PlayerMarketPanel campaign=campaign characters=my_characters on_changed=reload />
                })}
                {move || id.get().map(|campaign| view! { <PlayerWorldPanel campaign=campaign /> })}
                {move || id.get().map(|campaign| view! { <PlayerSocietyPanel campaign=campaign /> })}
                {move || id.get().map(|campaign| view! {
                    <JournalPanel campaign=campaign side=JournalSide::Player active=Signal::derive(|| true) />
                })}
                {move || id.get().map(|campaign| view! {
                    <DiceTable
                        campaign=campaign
                        side=DiceSide::Player
                        characters=roll_as
                        active=Signal::derive(|| true)
                    />
                })}
            </Show>
            {move || {
                let description = data.with(|d| {
                    d.as_ref().map(|d| d.public_description.clone()).unwrap_or_default()
                });
                (!description.is_empty()).then(|| view! {
                    <div class="panel">
                        <h2>"Présentation"</h2>
                        <p class="prose">{description}</p>
                    </div>
                })
            }}
            {move || party.get().map(|members| view! { <Party members=members /> })}
            {move || id.get().map(|id| view! { <LeavePanel id=id membership=membership /> })}
        </Show>
    }
}

/// Séance en cours et prochaine séance.
#[component]
fn SessionNotice(live: Option<SessionSummary>, next: Option<SessionSummary>) -> impl IntoView {
    view! {
        <div class="panel">
            <h2>"Séances"</h2>
            {live.map(|session| {
                let paused = session.status == jdr_core::GameSessionStatus::Paused;
                view! {
                    <p class="session-banner" class:session-paused=paused role="status">
                        <strong>{if paused { "Séance en pause : " } else { "Séance en cours : " }}</strong>
                        {session.title}
                    </p>
                }
            })}
            {next.map(|session| view! {
                <p>
                    <strong>"Prochaine séance : "</strong>
                    {session.title}
                    " — "
                    {match session.scheduled_for {
                        Some(date) => format!("le {}", js::format_date(&date.to_rfc3339())),
                        None => "date à fixer".to_owned(),
                    }}
                </p>
            })}
        </div>
    }
}

/// Un personnage confié au joueur : sa fiche, et sa modification si le MJ le
/// permet. Lit la vue à jour : le rafraîchissement régulier la met à jour sans
/// effacer une saisie en cours.
#[component]
fn MyCharacter(
    campaign: CampaignId,
    id: CharacterId,
    data: RwSignal<Option<PlayerCampaignView>>,
    can_edit: Memo<bool>,
    can_choose: Memo<bool>,
    on_changed: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let character = Memo::new(move |_| {
        data.with(|d| {
            d.as_ref()
                .and_then(|d| d.my_characters.iter().find(|c| c.id == id).cloned())
        })
    });
    let field = move |pick: fn(&OwnCharacter) -> String| {
        move || character.with(|c| c.as_ref().map(pick).unwrap_or_default())
    };
    let portrait = Signal::derive(move || character.with(|c| c.as_ref().and_then(|c| c.portrait)));
    let stats = Memo::new(move |_| {
        character.with(|c| c.as_ref().map(|c| c.stats.clone()).unwrap_or_default())
    });
    let current_sheet = Memo::new(move |_| {
        character.with(|c| c.as_ref().map(|c| c.sheet.clone()).unwrap_or_default())
    });
    // Champs que le MJ ouvre au joueur.
    let editable = Memo::new(move |_| {
        data.with(|d| d.as_ref().map(|d| d.editable_fields).unwrap_or_default())
    });
    let opens = move |field: SheetField| editable.with(|fields| fields.contains(field));
    // La fiche elle-même a des champs ouverts (le portrait, les compétences
    // et l'inventaire se changent à part).
    let edits_sheet = move || {
        can_edit.get()
            && editable.with(|fields| {
                fields.iter().any(|field| {
                    !matches!(
                        field,
                        SheetField::Portrait | SheetField::Abilities | SheetField::Inventory
                    )
                })
            })
    };
    let abilities = Memo::new(move |_| {
        character.with(|c| c.as_ref().map(|c| c.abilities.clone()).unwrap_or_default())
    });
    // Celles que l'équipement confère s'affichent avec les siennes.
    let granted = Memo::new(move |_| {
        character.with(|c| {
            c.as_ref()
                .map(|c| c.granted_abilities.clone())
                .unwrap_or_default()
        })
    });
    let shown_abilities = Signal::derive(move || {
        let mut all = abilities.get();
        all.extend(granted.get());
        all
    });
    let choosing = RwSignal::new(false);
    let inventory = Memo::new(move |_| {
        character.with(|c| c.as_ref().map(|c| c.inventory.clone()).unwrap_or_default())
    });
    let equipment_slots = Memo::new(move |_| {
        data.with(|d| {
            d.as_ref()
                .map(|d| d.equipment_slots.clone())
                .unwrap_or_default()
        })
    });
    let arranging = RwSignal::new(false);

    let editing = RwSignal::new(false);
    let releasing = RwSignal::new(false);
    let name = RwSignal::new(String::new());
    let concept = RwSignal::new(String::new());
    let description = RwSignal::new(String::new());
    let sheet = SheetInputs::new(&CharacterSheet::default());
    let field_errors = RwSignal::new(Vec::<FieldError>::new());
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);

    let fail = move |error: ClientError| {
        auth.handle(&error);
        failure.set(Some(error));
    };
    // La version sur laquelle la saisie a commencé : le serveur fusionne avec
    // ce que le MJ a pu enregistrer entre-temps.
    let profile_of = |c: &OwnCharacter| CharacterProfile {
        name: c.name.clone(),
        concept: c.concept.clone(),
        description: c.description.clone(),
        sheet: c.sheet.clone(),
    };
    let base = RwSignal::new(None::<CharacterProfile>);
    let conflict = RwSignal::new(None::<String>);
    let fill = move |profile: &CharacterProfile| {
        name.set(profile.name.clone());
        concept.set(profile.concept.clone());
        description.set(profile.description.clone());
        sheet.set(&profile.sheet);
    };
    // Le MJ a changé la fiche pendant la saisie.
    let outdated = Memo::new(move |_| {
        editing.get()
            && base.with(|base| {
                character.with(|c| match (base, c) {
                    (Some(base), Some(c)) => *base != profile_of(c),
                    _ => false,
                })
            })
    });
    let start_editing = move |_| {
        if let Some(current) = character.get_untracked() {
            let profile = profile_of(&current);
            fill(&profile);
            base.set(Some(profile));
        }
        field_errors.set(vec![]);
        failure.set(None);
        conflict.set(None);
        editing.set(true);
    };
    // La saisie, validée.
    let typed = move || -> Option<CharacterProfile> {
        let typed_sheet = match current_sheet.with_untracked(|current| sheet.read(current)) {
            Ok(typed) => typed,
            Err(errors) => {
                field_errors.set(errors);
                return None;
            }
        };
        // Les champs fermés repartent tels quels ; le serveur ne retient de
        // toute façon que les champs ouverts.
        let profile = CharacterProfile {
            name: name.get_untracked(),
            concept: concept.get_untracked(),
            description: description.get_untracked(),
            sheet: typed_sheet,
        };
        match profile.normalized() {
            Ok(profile) => Some(profile),
            Err(errors) => {
                field_errors.set(errors.fields);
                None
            }
        }
    };
    let save = move |profile: CharacterProfile| {
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        conflict.set(None);
        let update = ProfileUpdate {
            profile,
            base: base.get_untracked(),
        };
        busy.set(true);
        spawn_local(async move {
            match api::put::<_, OwnCharacter>(&routes::player_character(campaign, id), &update)
                .await
            {
                Ok(_) => {
                    editing.set(false);
                    on_changed();
                }
                Err(error) if error.code == Some(ErrorCode::Conflict) => {
                    conflict.set(Some(error.message));
                    on_changed();
                }
                Err(error) => {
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
        if let Some(profile) = typed() {
            save(profile);
        }
    };
    // Conflit : on part de la version du MJ, en gardant tout ce que la saisie
    // change ailleurs ; `keep` tranche les champs en conflit.
    let resolve = move |keep: Keep| {
        let (Some(theirs), Some(mine), Some(before)) =
            (character.get_untracked(), typed(), base.get_untracked())
        else {
            return;
        };
        let theirs = profile_of(&theirs);
        let resolved = mine.resolved(&before, &theirs, keep);
        fill(&resolved);
        base.set(Some(theirs));
        conflict.set(None);
        if keep == Keep::Mine {
            save(resolved);
        }
    };
    let upload = move |file: web_sys::File| {
        failure.set(None);
        busy.set(true);
        spawn_local(async move {
            match api::upload_image::<OwnCharacter>(
                &routes::player_character_portrait(campaign, id),
                &file,
            )
            .await
            {
                Ok(_) => on_changed(),
                Err(error) => fail(error),
            }
            busy.set(false);
        });
    };
    let remove_portrait = move |_| {
        failure.set(None);
        busy.set(true);
        spawn_local(async move {
            match api::delete_with(&routes::player_character_portrait(campaign, id), &Empty {})
                .await
            {
                Ok(()) => on_changed(),
                Err(error) => fail(error),
            }
            busy.set(false);
        });
    };
    let release = move |_| {
        failure.set(None);
        busy.set(true);
        spawn_local(async move {
            match api::post_unit(&routes::player_character_release(campaign, id), &Empty {}).await {
                Ok(()) => on_changed(),
                Err(error) => fail(error),
            }
            releasing.set(false);
            busy.set(false);
        });
    };

    let use_charge = Callback::new(move |entry: InventoryEntryId| {
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        busy.set(true);
        spawn_local(async move {
            let path = routes::player_inventory_use(campaign, id, entry);
            match api::post::<_, OwnCharacter>(&path, &Empty {}).await {
                Ok(_) => on_changed(),
                Err(error) => {
                    auth.handle(&error);
                    failure.set(Some(error));
                }
            }
            busy.set(false);
        });
    });

    view! {
        <div class="my-character">
            <div class="character-identity">
                <Portrait image=portrait name=Signal::derive(field(|c| c.name.clone())) size="portrait-large" />
                <div class="character-identity-text">
                    <h3>{field(|c| c.name.clone())}</h3>
                    <p class="muted">{field(|c| c.concept.clone())}</p>
                    <Show when=move || opens(SheetField::Portrait)>
                        <div class="form-actions">
                            <ImagePicker
                                label=Signal::derive(move || {
                                    if portrait.get().is_some() { "Changer le portrait" } else { "Ajouter un portrait" }
                                })
                                on_pick=upload
                                busy=busy
                            />
                            <Show when=move || portrait.get().is_some()>
                                <button
                                    type="button"
                                    class="button button-small"
                                    disabled=move || busy.get()
                                    on:click=remove_portrait
                                >
                                    "Retirer le portrait"
                                </button>
                            </Show>
                        </div>
                    </Show>
                </div>
            </div>
            <Show
                when=move || editing.get()
                fallback=move || view! {
                    {move || {
                        let text = field(|c| c.description.clone())();
                        (!text.is_empty()).then(|| view! { <p class="prose">{text}</p> })
                    }}
                    <div class="form-actions">
                        <Show when=edits_sheet>
                            <button type="button" class="button" on:click=start_editing>
                                "Modifier la fiche"
                            </button>
                        </Show>
                        <Show when=move || can_choose.get() && !releasing.get()>
                            <button type="button" class="button" on:click=move |_| releasing.set(true)>
                                "Rendre ce personnage…"
                            </button>
                        </Show>
                    </div>
                }
            >
                <form class="form" on:submit=submit novalidate>
                    <Show when=move || opens(SheetField::Name)>
                        <TextField label="Nom" name="name" value=name errors=field_errors />
                    </Show>
                    <Show when=move || opens(SheetField::Concept)>
                        <TextField label="Concept" name="concept" value=concept errors=field_errors />
                    </Show>
                    <Show when=move || opens(SheetField::Description)>
                        <TextArea label="Présentation" name="description" value=description errors=field_errors rows=6 />
                    </Show>
                    <SheetEditor inputs=sheet errors=field_errors fields=editable />
                    <Show when=move || outdated.get() && conflict.with(Option::is_none)>
                        <p class="notice notice-info" role="status">
                            "Le MJ a modifié cette fiche pendant votre saisie. À l'enregistrement, "
                            "vos changements s'ajouteront aux siens."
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
                                    "Prendre celle du MJ"
                                </button>
                            </div>
                        </div>
                    })}
                    <div class="form-actions">
                        <button type="submit" class="button button-primary" disabled=move || busy.get()>
                            "Enregistrer"
                        </button>
                        <button type="button" class="button" on:click=move |_| editing.set(false)>
                            "Annuler"
                        </button>
                    </div>
                </form>
            </Show>
            <SheetView sheet=current_sheet />
            <Show when=move || stats.with(|s| !s.is_empty())>
                <section class="character-stats" aria-label="Statistiques">
                    <h3>"Statistiques"</h3>
                    {move || view! { <StatList stats=stats.get() /> }}
                </section>
            </Show>
            <Show when=move || {
                !shown_abilities.with(Vec::is_empty) || opens(SheetField::Abilities)
            }>
                <section class="character-abilities" aria-label="Compétences et capacités">
                    <h3>"Compétences et capacités"</h3>
                    <Show
                        when=move || choosing.get()
                        fallback=move || view! {
                            <Show when=move || shown_abilities.with(Vec::is_empty)>
                                <p class="muted">"Aucune pour l'instant."</p>
                            </Show>
                            <AbilityList abilities=shown_abilities />
                            <Show when=move || opens(SheetField::Abilities)>
                                <div class="form-actions">
                                    <button type="button" class="button" on:click=move |_| choosing.set(true)>
                                        "Choisir mes compétences"
                                    </button>
                                </div>
                            </Show>
                        }
                    >
                        {move || {
                            let owned = abilities.get_untracked();
                            let choices = data.with_untracked(|d| {
                                d.as_ref().map(|d| d.ability_choices.clone()).unwrap_or_default()
                            });
                            view! {
                                <PlayerAbilitiesEditor
                                    campaign=campaign
                                    character=id
                                    owned=owned
                                    choices=choices
                                    on_done=move |changed| {
                                        choosing.set(false);
                                        if changed {
                                            on_changed();
                                        }
                                    }
                                />
                            }
                        }}
                    </Show>
                </section>
            </Show>
            <PlayerMagic
                campaign=campaign
                character=id
                magic=Signal::derive(move || character.with(|c| c.as_ref().map(|c| c.magic.clone()).unwrap_or_default()))
                states=Signal::derive(move || character.with(|c| c.as_ref().map(|c| c.states.clone()).unwrap_or_default()))
            />
            <Show when=move || !inventory.with(Vec::is_empty)>
                <section class="character-inventory" aria-label="Inventaire et équipement">
                    <h3>"Inventaire et équipement"</h3>
                    <Show
                        when=move || arranging.get()
                        fallback=move || view! {
                            {move || view! {
                                <InventoryView
                                    lines=inventory.get()
                                    slots=equipment_slots.get()
                                    on_use=opens(SheetField::Inventory).then_some(use_charge)
                                />
                            }}
                            <Show when=move || opens(SheetField::Inventory)>
                                <div class="form-actions">
                                    <button type="button" class="button" on:click=move |_| arranging.set(true)>
                                        "Ranger mon inventaire"
                                    </button>
                                </div>
                            </Show>
                        }
                    >
                        {move || view! {
                            <PlayerInventoryEditor
                                campaign=campaign
                                character=id
                                lines=inventory.get_untracked()
                                slots=equipment_slots.get_untracked()
                                on_done=move |changed| {
                                    arranging.set(false);
                                    if changed {
                                        on_changed();
                                    }
                                }
                            />
                        }}
                    </Show>
                </section>
            </Show>
            <Show when=move || releasing.get()>
                <div class="notice notice-info">
                    <p>
                        "Rendre ce personnage ? Il redeviendra libre, et un autre joueur pourra "
                        "le choisir."
                    </p>
                    <div class="form-actions">
                        <button
                            type="button"
                            class="button button-small button-danger"
                            disabled=move || busy.get()
                            on:click=release
                        >
                            "Rendre"
                        </button>
                        <button type="button" class="button button-small" on:click=move |_| releasing.set(false)>
                            "Annuler"
                        </button>
                    </div>
                </div>
            </Show>
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
        </div>
    }
}

/// Choix d'un personnage libre, quand le MJ le permet.
#[component]
fn ChooseCharacter(
    campaign: CampaignId,
    free: Vec<CharacterCard>,
    on_changed: impl Fn() + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let auth = use_auth();
    let failure = RwSignal::new(None::<ClientError>);
    let busy = RwSignal::new(false);
    let claim = move |character: CharacterId| {
        if busy.get_untracked() {
            return;
        }
        failure.set(None);
        busy.set(true);
        spawn_local(async move {
            match api::post::<_, OwnCharacter>(
                &routes::player_character_claim(campaign, character),
                &Empty {},
            )
            .await
            {
                Ok(_) => on_changed(),
                Err(error) => {
                    auth.handle(&error);
                    failure.set(Some(error));
                    // Un autre joueur a pu le prendre entre-temps.
                    on_changed();
                }
            }
            busy.set(false);
        });
    };

    view! {
        <p class="muted">"Choisissez votre personnage parmi ceux que le maître du jeu a préparés :"</p>
        {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
        <ul class="card-list">
            {free
                .into_iter()
                .map(|card| {
                    let id = card.id;
                    view! {
                        <li class="character-card">
                            <Portrait image=card.portrait name=card.name.clone() />
                            <span class="character-card-text">
                                <span class="character-card-name">{card.name}</span>
                                <span class="character-card-concept">{card.concept}</span>
                            </span>
                            <button
                                type="button"
                                class="button button-small button-primary"
                                disabled=move || busy.get()
                                on:click=move |_| claim(id)
                            >
                                "Choisir"
                            </button>
                        </li>
                    }
                })
                .collect_view()}
        </ul>
    }
}

/// Les joueurs acceptés et leurs personnages.
#[component]
fn Party(members: Vec<PartyMember>) -> impl IntoView {
    view! {
        <div class="panel">
            <h2>"Le groupe"</h2>
            <ul class="party-list">
                {members
                    .into_iter()
                    .map(|member| view! {
                        <li class="party-member">
                            <span class="party-player">{member.name}</span>
                            {if member.characters.is_empty() {
                                view! { <span class="muted">"Pas encore de personnage"</span> }.into_any()
                            } else {
                                member
                                    .characters
                                    .into_iter()
                                    .map(|card| view! {
                                        <span class="party-character">
                                            <Portrait image=card.portrait name=card.name.clone() size="portrait-small" />
                                            <span>
                                                <span class="character-card-name">{card.name}</span>
                                                {(!card.concept.is_empty()).then(|| view! {
                                                    <span class="character-card-concept">{card.concept}</span>
                                                })}
                                            </span>
                                        </span>
                                    })
                                    .collect_view()
                                    .into_any()
                            }}
                        </li>
                    })
                    .collect_view()}
            </ul>
        </div>
    }
}

/// Quitter la campagne, ou retirer sa demande.
#[component]
fn LeavePanel(id: CampaignId, membership: Memo<Option<MembershipStatus>>) -> impl IntoView {
    let confirming = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let failure = RwSignal::new(None::<ClientError>);
    let navigate = use_navigate();
    let pending = move || membership.get() == Some(MembershipStatus::Pending);

    let leave = move |_| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        failure.set(None);
        let navigate = navigate.clone();
        spawn_local(async move {
            match api::post_unit(&routes::player_campaign_leave(id), &Empty {}).await {
                Ok(()) => navigate("/joueur", Default::default()),
                Err(error) => {
                    busy.set(false);
                    failure.set(Some(error));
                }
            }
        });
    };

    view! {
        <div class="panel">
            {move || failure.get().map(|error| view! { <ErrorNotice error=error /> })}
            <Show
                when=move || confirming.get()
                fallback=move || view! {
                    <button type="button" class="button" on:click=move |_| confirming.set(true)>
                        {move || match membership.get() {
                            Some(MembershipStatus::Pending) => "Retirer ma demande",
                            Some(MembershipStatus::Refused) => "Retirer de mes campagnes",
                            _ => "Quitter la campagne",
                        }}
                    </button>
                }
            >
                <p class="muted">
                    "Pour revenir ensuite, il faudra de nouveau le code d'accès"
                    {move || (!pending()).then_some(" et, selon les règles du MJ, son accord")}
                    "."
                </p>
                <div class="form-actions">
                    <button
                        type="button"
                        class="button button-danger"
                        on:click=leave.clone()
                        disabled=move || busy.get()
                    >
                        "Confirmer"
                    </button>
                    <button type="button" class="button" on:click=move |_| confirming.set(false)>
                        "Annuler"
                    </button>
                </div>
            </Show>
        </div>
    }
}
