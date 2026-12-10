//! Le monde vu par un joueur : les factions et les personnages que le MJ lui
//! a fait connaître, leurs relations telles qu'il les perçoit, et la
//! chronique publique des événements.

use std::collections::HashMap;

use jdr_core::society::intensity_label;
use jdr_core::{CampaignId, CharacterId, FactionId, LocationId};
use jdr_shared::{PlayerSocietyView, routes};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::{self, ClientError, REFRESH_EVERY};
use crate::auth::use_auth;
use crate::components::{ErrorNotice, Portrait};
use crate::js;
use crate::live::{Topics, refresh_every};

/// Les noms connus du joueur.
struct Names {
    factions: HashMap<FactionId, String>,
    characters: HashMap<CharacterId, String>,
    places: HashMap<LocationId, String>,
}

impl Names {
    fn new(view: &PlayerSocietyView) -> Self {
        Self {
            factions: view
                .society
                .factions
                .iter()
                .map(|f| (f.id, f.name.clone()))
                .collect(),
            characters: view
                .society
                .characters
                .iter()
                .map(|c| (c.id, c.name.clone()))
                .collect(),
            places: view.places.iter().map(|p| (p.id, p.name.clone())).collect(),
        }
    }

    fn faction(&self, id: FactionId) -> Option<String> {
        self.factions.get(&id).cloned()
    }

    fn character(&self, id: CharacterId) -> Option<String> {
        self.characters.get(&id).cloned()
    }

    fn place(&self, id: LocationId) -> Option<String> {
        self.places.get(&id).cloned()
    }
}

fn is_empty(view: &PlayerSocietyView) -> bool {
    view.society.factions.is_empty() && view.society.characters.is_empty() && view.events.is_empty()
}

/// Factions, personnages connus et chronique, dans la page de campagne du
/// joueur. Rien ne s'affiche tant que le MJ n'a rien révélé.
#[component]
pub fn PlayerSocietyPanel(campaign: CampaignId) -> impl IntoView {
    let auth = use_auth();
    let society = RwSignal::new(None::<PlayerSocietyView>);
    let failure = RwSignal::new(None::<ClientError>);

    let load = move || {
        spawn_local(async move {
            match api::get::<PlayerSocietyView>(&routes::player_society(campaign)).await {
                Ok(view) => {
                    let _ = failure.try_set(None);
                    if society
                        .try_with_untracked(|s| s.as_ref() != Some(&view))
                        .unwrap_or(false)
                    {
                        society.set(Some(view));
                    }
                }
                Err(error) => {
                    auth.handle(&error);
                    let _ = failure.try_set(Some(error));
                }
            }
        });
    };
    load();
    refresh_every(
        Topics::Only(&[
            "society",
            "factions",
            "faction-relations",
            "bonds",
            "characters",
            "events",
            "simulation",
        ]),
        REFRESH_EVERY * 3,
        load,
    );

    let content = move || {
        society.with(|view| {
            let view = view.as_ref()?;
            if is_empty(view) {
                return None;
            }
            let names = Names::new(view);
            Some(view! {
                {(!view.society.factions.is_empty()).then(|| view! {
                    <h3>"Factions"</h3>
                    <ul class="society-list">{factions(view, &names)}</ul>
                })}
                {(!view.society.characters.is_empty()).then(|| view! {
                    <h3>"Personnages connus"</h3>
                    <ul class="society-list">{characters(view, &names)}</ul>
                })}
                {(!view.events.is_empty()).then(|| view! {
                    <h3>"Chronique"</h3>
                    <ol class="chronicle">{chronicle(view, &names)}</ol>
                })}
            })
        })
    };

    view! {
        <Show when=move || {
            failure.with(Option::is_some) || society.with(|s| s.as_ref().is_some_and(|s| !is_empty(s)))
        }>
            <div class="panel">
                <h2>"Le monde"</h2>
                {move || failure.get().map(|error| view! { <ErrorNotice error /> })}
                {content}
            </div>
        </Show>
    }
}

fn factions(view: &PlayerSocietyView, names: &Names) -> AnyView {
    view.society
        .factions
        .iter()
        .map(|faction| {
            let relations: Vec<String> = view
                .society
                .relations
                .iter()
                .filter_map(|r| {
                    let other = if r.a == faction.id {
                        r.b
                    } else if r.b == faction.id {
                        r.a
                    } else {
                        return None;
                    };
                    let mut line = format!(
                        "{} : {}",
                        names.faction(other)?,
                        r.standing.label().to_lowercase()
                    );
                    if r.insight
                        && let Some(official) = r.official
                    {
                        line.push_str(&format!(
                            " (officiellement : {})",
                            official.label().to_lowercase()
                        ));
                    }
                    Some(line)
                })
                .collect();
            // Le dirigeant, avec son rôle s'il en a un parmi les membres.
            let leader = faction.leader.and_then(|c| {
                let name = names.character(c)?;
                let role = faction
                    .members
                    .iter()
                    .find(|m| m.character == c && !m.role.is_empty())
                    .map(|m| m.role.as_str());
                Some(role.map_or_else(|| name.clone(), |r| format!("{name} ({r})")))
            });
            let members: Vec<String> = faction
                .members
                .iter()
                .filter(|m| Some(m.character) != faction.leader)
                .filter_map(|m| {
                    let name = names.character(m.character)?;
                    Some(if m.role.is_empty() {
                        name
                    } else {
                        format!("{name} ({})", m.role)
                    })
                })
                .collect();
            let territory: Vec<String> = faction
                .territory
                .iter()
                .filter_map(|l| names.place(*l))
                .collect();
            view! {
                <li class="society-entry">
                    <details>
                        <summary>
                            <Portrait image=faction.emblem name=faction.name.clone() size="portrait-small" />
                            <span class="society-name">{faction.name.clone()}</span>
                            <span class="tree-kind">{faction.kind.label()}</span>
                        </summary>
                        <div class="society-details">
                            {(!faction.description.is_empty()).then(|| view! { <p class="prose">{faction.description.clone()}</p> })}
                            {(!faction.history.is_empty()).then(|| view! {
                                <p class="field-label">"Histoire"</p>
                                <p class="prose">{faction.history.clone()}</p>
                            })}
                            <dl class="location-links">
                                {leader.map(|l| view! { <dt>"Dirigeant"</dt><dd>{l}</dd> })}
                                {(!members.is_empty()).then(|| view! { <dt>"Membres connus"</dt><dd>{members.join(", ")}</dd> })}
                                {(!territory.is_empty()).then(|| view! { <dt>"Territoire"</dt><dd>{territory.join(", ")}</dd> })}
                                {(!relations.is_empty()).then(|| view! {
                                    <dt>"Relations"</dt>
                                    <dd><ul class="plain-list">{relations.into_iter().map(|r| view! { <li>{r}</li> }).collect_view()}</ul></dd>
                                })}
                            </dl>
                        </div>
                    </details>
                </li>
            }
        })
        .collect_view()
        .into_any()
}

fn characters(view: &PlayerSocietyView, names: &Names) -> AnyView {
    view.society
        .characters
        .iter()
        .map(|character| {
            let bonds: Vec<String> = view
                .society
                .bonds
                .iter()
                .filter(|b| b.from == character.id)
                .filter_map(|b| {
                    Some(format!(
                        "{} envers {} ({})",
                        b.kind.label(),
                        names.character(b.to)?,
                        intensity_label(b.intensity).to_lowercase()
                    ))
                })
                .collect();
            let place = character.location.and_then(|l| names.place(l));
            let mut meta = vec![character.kind.label().to_owned()];
            if !character.concept.is_empty() {
                meta.push(character.concept.clone());
            }
            view! {
                <li class="society-entry">
                    <details>
                        <summary>
                            <Portrait image=character.portrait name=character.name.clone() size="portrait-small" />
                            <span class="society-name">{character.name.clone()}</span>
                            <span class="tree-kind">{meta.join(" · ")}</span>
                        </summary>
                        <div class="society-details">
                            {(!character.description.is_empty()).then(|| view! { <p class="prose">{character.description.clone()}</p> })}
                            <dl class="location-links">
                                {place.map(|p| view! { <dt>"Se trouve à"</dt><dd>{p}</dd> })}
                                {(!bonds.is_empty()).then(|| view! {
                                    <dt>"Liens"</dt>
                                    <dd><ul class="plain-list">{bonds.into_iter().map(|b| view! { <li>{b}</li> }).collect_view()}</ul></dd>
                                })}
                            </dl>
                        </div>
                    </details>
                </li>
            }
        })
        .collect_view()
        .into_any()
}

fn chronicle(view: &PlayerSocietyView, names: &Names) -> AnyView {
    view.events
        .iter()
        .map(|event| {
            let involved: Vec<String> = event
                .factions
                .iter()
                .filter_map(|f| names.faction(*f))
                .chain(event.locations.iter().filter_map(|l| names.place(*l)))
                .chain(event.characters.iter().filter_map(|c| names.character(*c)))
                .collect();
            let when = if event.date.is_empty() {
                js::format_day(&event.created_at.to_rfc3339())
            } else {
                event.date.clone()
            };
            view! {
                <li class="chronicle-entry">
                    <p class="chronicle-head">
                        <span class="chronicle-date">{when}</span>
                        " · "
                        <span class="tree-kind">{event.kind.label()}</span>
                    </p>
                    <p class="society-name">{event.title.clone()}</p>
                    {(!event.description.is_empty()).then(|| view! { <p class="prose">{event.description.clone()}</p> })}
                    {(!involved.is_empty()).then(|| view! { <p class="field-hint">{involved.join(", ")}</p> })}
                </li>
            }
        })
        .collect_view()
        .into_any()
}
