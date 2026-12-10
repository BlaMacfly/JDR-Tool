//! Habitants du monde et chronique dans l'export et l'import d'une campagne
//! (bloc `society` du format, rôle des personnages).

use std::collections::HashMap;
use std::hash::Hash;

use jdr_core::chronicle::AppliedEffect;
use jdr_core::export::{
    ExportedAppliedEffect, ExportedBond, ExportedEffect, ExportedEvent, ExportedFaction,
    ExportedMember, ExportedRelation, ExportedRole, ExportedSimulation, ExportedSociety, Places,
};
use jdr_core::society::pair;
use jdr_core::{
    BondDraft, CampaignId, CharacterId, CharacterKind, Effect, FactionDraft, FactionId,
    FactionMember, FactionRelationChange, LocationId, NpcDetails, RelationTerms,
    SimulationSettings, WorldEventDraft, WorldEventId,
};
use sqlx::SqliteConnection;

use crate::assets::{NewImage, insert_image};
use crate::chronicle::{effects_json, events_of, replace_links, schedulable, settings_json};
use crate::convert::{corrupt, format_timestamp, now, parse_optional_timestamp};
use crate::export::{CampaignImages, image_for, imported};
use crate::society::{
    bonds_of, factions_of, insert_bond, insert_faction, relations_of, write_relation,
};
use crate::{DbError, DbResult};

fn places<K: Hash + Eq>(keys: impl IntoIterator<Item = K>) -> HashMap<K, usize> {
    keys.into_iter()
        .enumerate()
        .map(|(place, key)| (key, place))
        .collect()
}

/// Le rôle d'un personnage tel que la base le garde, pour l'export ; `None`
/// pour un personnage joueur ordinaire (le défaut du format).
pub(crate) fn exported_role(
    kind: &str,
    template: bool,
    revealed: bool,
    location: Option<usize>,
    npc: &str,
) -> DbResult<Option<ExportedRole>> {
    let role = ExportedRole {
        kind: CharacterKind::from_code(kind)
            .ok_or_else(|| corrupt("characters.kind", kind.to_owned()))?,
        template,
        revealed,
        location,
        details: serde_json::from_str::<NpcDetails>(npc)
            .map_err(|e| corrupt("characters.npc", e.to_string()))?,
    };
    Ok((role != ExportedRole::default()).then_some(role))
}

/// Factions, relations, liens, chronique et simulation, chaque élément
/// désigné par sa place. `living` : pour chaque personnage, s'il peut
/// figurer dans une faction, un lien ou un événement (pas un modèle) ; ce qui
/// désigne un personnage absent ou un modèle est laissé de côté, de même
/// qu'un effet qui vise une chose disparue.
pub(crate) async fn society_of(
    conn: &mut SqliteConnection,
    campaign: CampaignId,
    characters: &[CharacterId],
    living: &[bool],
    locations: &[LocationId],
    images: &mut CampaignImages,
) -> DbResult<ExportedSociety> {
    // Les places restent celles de la liste complète des personnages.
    let character_at: HashMap<CharacterId, usize> = characters
        .iter()
        .zip(living)
        .enumerate()
        .filter(|(_, (_, alive))| **alive)
        .map(|(place, (id, _))| (*id, place))
        .collect();
    let location_at = places(locations.iter().copied());
    let factions = factions_of(conn, campaign).await?;
    let faction_at = places(factions.iter().map(|f| f.id));
    let character = |id: CharacterId| character_at.get(&id).copied();
    let to_places = Places {
        faction: |id: FactionId| faction_at.get(&id).copied(),
        location: |id: LocationId| location_at.get(&id).copied(),
        character,
    };

    let mut exported_factions = Vec::with_capacity(factions.len());
    for faction in &factions {
        exported_factions.push(ExportedFaction {
            name: faction.name.clone(),
            kind: faction.kind,
            emblem: images.reference(faction.emblem.map(|id| id.to_string()).as_deref())?,
            details: faction.details.clone(),
            leader: faction.leader.and_then(character),
            power: faction.power,
            stability: faction.stability,
            revealed: faction.revealed,
            members: faction
                .members
                .iter()
                .filter_map(|m| {
                    Some(ExportedMember {
                        character: character(m.character)?,
                        role: m.role.clone(),
                    })
                })
                .collect(),
            territory: faction
                .territory
                .iter()
                .filter_map(|l| location_at.get(l).copied())
                .collect(),
        });
    }

    let relations = relations_of(conn, campaign)
        .await?
        .into_iter()
        .filter_map(|r| {
            Some(ExportedRelation {
                a: *faction_at.get(&r.a)?,
                b: *faction_at.get(&r.b)?,
                standing: r.terms.standing,
                official: r.terms.official,
                value: r.terms.value,
                secrecy: r.terms.secrecy,
                known_by: r
                    .terms
                    .known_by
                    .iter()
                    .filter_map(|c| character(*c))
                    .collect(),
                note: r.terms.note,
            })
        })
        .collect();

    let bonds = bonds_of(conn, campaign)
        .await?
        .into_iter()
        .filter_map(|b| {
            Some(ExportedBond {
                from: character(b.draft.from)?,
                to: character(b.draft.to)?,
                kind: b.draft.kind,
                intensity: b.draft.intensity,
                secrecy: b.draft.secrecy,
                note: b.draft.note,
            })
        })
        .collect();

    // Du plus ancien au plus récent.
    let mut events: Vec<ExportedEvent> = events_of(conn, campaign)
        .await?
        .into_iter()
        .map(|event| {
            let applied = event.status == jdr_core::EventStatus::Applied;
            let effects = event
                .effects
                .iter()
                .filter_map(|e| {
                    let effect = ExportedEffect::from_effect(&e.effect, &to_places)?;
                    let before = match (&e.before, applied) {
                        (Some(before), true) => {
                            Some(ExportedEffect::from_effect(before, &to_places)?)
                        }
                        // Un effet appliqué sans état d'avant ne pourrait pas
                        // être annulé : il ne voyage pas.
                        (None, true) => return None,
                        (_, false) => None,
                    };
                    Some(ExportedAppliedEffect { effect, before })
                })
                .collect();
            ExportedEvent {
                kind: event.kind,
                title: event.title,
                description: event.description,
                date: event.date,
                public: event.public,
                factions: event
                    .factions
                    .iter()
                    .filter_map(|f| faction_at.get(f).copied())
                    .collect(),
                locations: event
                    .locations
                    .iter()
                    .filter_map(|l| location_at.get(l).copied())
                    .collect(),
                characters: event
                    .characters
                    .iter()
                    .filter_map(|c| character(*c))
                    .collect(),
                effects,
                status: event.status,
                origin: event.origin,
                rule: event.rule,
                turn: event.turn,
                created_at: event.created_at,
            }
        })
        .collect();
    events.reverse();

    let row: Option<(String, i64, Option<String>)> = sqlx::query_as(
        "SELECT settings, turn, last_tick_at FROM world_simulations WHERE campaign_id = ?",
    )
    .bind(campaign.to_string())
    .fetch_optional(&mut *conn)
    .await?;
    let simulation = row
        .map(|(settings, turn, last_tick)| {
            Ok::<_, DbError>(ExportedSimulation {
                settings: serde_json::from_str::<SimulationSettings>(&settings)
                    .map_err(|e| corrupt("world_simulations.settings", e.to_string()))?,
                turn: u32::try_from(turn)
                    .map_err(|_| corrupt("world_simulations.turn", turn.to_string()))?,
                last_tick: parse_optional_timestamp(
                    "world_simulations.last_tick_at",
                    last_tick.as_deref(),
                )?,
            })
        })
        .transpose()?;

    Ok(ExportedSociety {
        factions: exported_factions,
        relations,
        bonds,
        events,
        simulation,
    })
}

/// Le rôle des personnages importés : genre, modèle, révélé, détails, lieu.
pub(crate) async fn import_roles(
    conn: &mut SqliteConnection,
    roles: &[Option<ExportedRole>],
    characters: &[CharacterId],
    locations: &[LocationId],
) -> DbResult<()> {
    for (role, id) in roles.iter().zip(characters) {
        let Some(role) = role else { continue };
        let location = role
            .location
            .map(|l| imported(locations, l, "export.characters.role.location"))
            .transpose()?;
        sqlx::query(
            "UPDATE characters SET kind = ?, template = ?, revealed = ?, location_id = ?, \
             npc = ? WHERE id = ?",
        )
        .bind(role.kind.code())
        .bind(role.template)
        .bind(role.revealed)
        .bind(location.map(|l| l.to_string()))
        .bind(crate::characters::npc_json(&role.details)?)
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Une paire de factions rangée dans l'ordre de la base.
fn ordered(effect: Effect) -> Effect {
    match effect {
        Effect::Standing { a, b, standing } => {
            let (a, b) = pair(a, b);
            Effect::Standing { a, b, standing }
        }
        other => other,
    }
}

/// Recrée factions, relations, liens, chronique et simulation d'un export
/// **validé**. Les effets des événements appliqués ne sont pas rejoués : l'état
/// du monde exporté les contient déjà ; ils gardent de quoi être annulés.
pub(crate) async fn import_society(
    conn: &mut SqliteConnection,
    campaign: CampaignId,
    society: &ExportedSociety,
    images: &HashMap<String, NewImage>,
    characters: &[CharacterId],
    locations: &[LocationId],
) -> DbResult<()> {
    let character = |place: usize| imported(characters, place, "export.society.character");
    let location = |place: usize| imported(locations, place, "export.society.location");

    let mut faction_ids: Vec<FactionId> = Vec::with_capacity(society.factions.len());
    for faction in &society.factions {
        let draft = FactionDraft {
            name: faction.name.clone(),
            kind: faction.kind,
            details: faction.details.clone(),
            leader: faction.leader.map(character).transpose()?,
            power: faction.power,
            stability: faction.stability,
            revealed: faction.revealed,
            members: faction
                .members
                .iter()
                .map(|m| {
                    Ok(FactionMember {
                        character: character(m.character)?,
                        role: m.role.clone(),
                    })
                })
                .collect::<DbResult<_>>()?,
            territory: faction
                .territory
                .iter()
                .map(|l| location(*l))
                .collect::<DbResult<_>>()?,
        };
        let id = insert_faction(conn, campaign, &draft).await?;
        if let Some(key) = &faction.emblem {
            let asset = insert_image(conn, campaign, image_for(images, key)?).await?;
            sqlx::query("UPDATE factions SET emblem_id = ? WHERE id = ?")
                .bind(asset.to_string())
                .bind(id.to_string())
                .execute(&mut *conn)
                .await?;
        }
        faction_ids.push(id);
    }
    let faction = |place: usize| imported(&faction_ids, place, "export.society.faction");

    for relation in &society.relations {
        let (a, b) = pair(faction(relation.a)?, faction(relation.b)?);
        let terms = RelationTerms {
            standing: relation.standing,
            official: relation.official,
            value: relation.value,
            secrecy: relation.secrecy,
            known_by: relation
                .known_by
                .iter()
                .map(|c| character(*c))
                .collect::<DbResult<_>>()?,
            note: relation.note.clone(),
        };
        write_relation(
            conn,
            &FactionRelationChange {
                a,
                b,
                terms: Some(terms),
            },
        )
        .await?;
    }

    for bond in &society.bonds {
        let draft = BondDraft {
            from: character(bond.from)?,
            to: character(bond.to)?,
            kind: bond.kind,
            intensity: bond.intensity,
            secrecy: bond.secrecy,
            note: bond.note.clone(),
        };
        insert_bond(conn, campaign, &draft).await?;
    }

    let to_ids = Places {
        faction: |p: usize| faction_ids.get(p).copied(),
        location: |p: usize| locations.get(p).copied(),
        character: |p: usize| characters.get(p).copied(),
    };
    let unknown = || corrupt("export.society.events.effects", "place inconnue".to_owned());
    let now = now();
    for event in &society.events {
        let effects = event
            .effects
            .iter()
            .map(|e| {
                Ok(AppliedEffect {
                    effect: ordered(e.effect.to_effect(&to_ids).ok_or_else(unknown)?),
                    before: e
                        .before
                        .map(|b| b.to_effect(&to_ids).map(ordered).ok_or_else(unknown))
                        .transpose()?,
                })
            })
            .collect::<DbResult<Vec<_>>>()?;
        let id = WorldEventId::new();
        sqlx::query(
            "INSERT INTO world_events \
             (id, campaign_id, kind, title, description, date, public, effects, status, origin, \
              rule, turn, created_at, updated_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id.to_string())
        .bind(campaign.to_string())
        .bind(event.kind.code())
        .bind(&event.title)
        .bind(&event.description)
        .bind(&event.date)
        .bind(event.public)
        .bind(effects_json(&effects)?)
        .bind(event.status.code())
        .bind(event.origin.code())
        .bind(event.rule.map(|r| r.code()))
        .bind(event.turn.map(i64::from))
        .bind(format_timestamp(event.created_at))
        .bind(&now)
        .execute(&mut *conn)
        .await?;
        let links = WorldEventDraft {
            kind: event.kind,
            title: String::new(),
            description: String::new(),
            date: String::new(),
            public: false,
            factions: event
                .factions
                .iter()
                .map(|f| faction(*f))
                .collect::<DbResult<_>>()?,
            locations: event
                .locations
                .iter()
                .map(|l| location(*l))
                .collect::<DbResult<_>>()?,
            characters: event
                .characters
                .iter()
                .map(|c| character(*c))
                .collect::<DbResult<_>>()?,
            effects: Vec::new(),
        };
        replace_links(conn, id, &links).await?;
    }

    if let Some(simulation) = &society.simulation {
        // Les tours automatiques repartent de l'import.
        sqlx::query(
            "INSERT INTO world_simulations \
             (campaign_id, settings, turn, scheduled_since, last_tick_at, updated_at) \
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(campaign.to_string())
        .bind(settings_json(&simulation.settings)?)
        .bind(i64::from(simulation.turn))
        .bind(schedulable(&simulation.settings).then_some(&now))
        .bind(simulation.last_tick.map(format_timestamp))
        .bind(&now)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}
