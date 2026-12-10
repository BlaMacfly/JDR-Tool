//! Événements du monde, leurs effets, et l'état de la simulation.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use jdr_core::chronicle::{AppliedEffect, EVENTS_MAX, EffectsChange};
use jdr_core::society::pair;
use jdr_core::{
    BondDraft, BondSecrecy, CampaignId, CharacterId, Effect, EventDecision, EventKind, EventOrigin,
    EventStatus, FactionId, LocationId, RuleKind, SimulationSettings, SimulationState, Standing,
    WorldEvent, WorldEventDraft, WorldEventId,
};
use sqlx::{Acquire, SqliteConnection};

use crate::convert::{corrupt, format_timestamp, now, parse_id, parse_timestamp};
use crate::society::{insert_bond, set_territory};
use crate::{Database, DbError, DbResult};

/// Pourquoi un effet ne peut pas être appliqué ou annulé.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectProblem {
    /// Ce qu'il vise n'existe plus (faction, lieu ou personnage supprimé).
    Missing,
    /// Ce qu'il visait a changé depuis : un événement plus récent l'a
    /// modifié, ou le MJ directement.
    Changed,
}

/// Pourquoi une demande sur un événement est refusée.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventRefusal {
    /// La décision n'a pas de sens dans l'état de l'événement.
    Transition(EventStatus),
    /// Les effets d'un événement appliqué ne se changent pas : il faut
    /// d'abord l'annuler.
    AppliedEffects,
    /// Un événement appliqué ne se supprime pas : il faut d'abord l'annuler.
    Applied,
    Effect {
        index: usize,
        problem: EffectProblem,
    },
}

#[derive(sqlx::FromRow)]
struct EventRow {
    id: String,
    kind: String,
    title: String,
    description: String,
    date: String,
    public: bool,
    effects: String,
    status: String,
    origin: String,
    rule: Option<String>,
    turn: Option<i64>,
    created_at: String,
    updated_at: String,
}

#[derive(Default)]
struct Links {
    factions: Vec<FactionId>,
    locations: Vec<LocationId>,
    characters: Vec<CharacterId>,
}

#[derive(sqlx::FromRow)]
struct LinkRow {
    event_id: String,
    faction_id: Option<String>,
    location_id: Option<String>,
    character_id: Option<String>,
}

#[derive(sqlx::FromRow)]
struct DueRow {
    campaign_id: String,
    #[sqlx(flatten)]
    simulation: SimulationRow,
}

#[derive(sqlx::FromRow)]
struct SimulationRow {
    settings: String,
    turn: i64,
    scheduled_since: Option<String>,
    last_tick_at: Option<String>,
}

pub(crate) fn effects_json(effects: &[AppliedEffect]) -> DbResult<String> {
    serde_json::to_string(effects).map_err(|e| corrupt("world_events.effects", e.to_string()))
}

pub(crate) fn settings_json(settings: &SimulationSettings) -> DbResult<String> {
    serde_json::to_string(settings)
        .map_err(|e| corrupt("world_simulations.settings", e.to_string()))
}

async fn links_of(
    conn: &mut SqliteConnection,
    campaign: CampaignId,
    event: Option<WorldEventId>,
) -> DbResult<HashMap<String, Links>> {
    let rows: Vec<LinkRow> = sqlx::query_as(
        "SELECT k.event_id, k.faction_id, k.location_id, k.character_id \
         FROM world_event_links k JOIN world_events e ON e.id = k.event_id \
         WHERE e.campaign_id = ? AND (? IS NULL OR e.id = ?) \
         ORDER BY k.event_id, k.position",
    )
    .bind(campaign.to_string())
    .bind(event.map(|e| e.to_string()))
    .bind(event.map(|e| e.to_string()))
    .fetch_all(&mut *conn)
    .await?;
    let mut links: HashMap<String, Links> = HashMap::new();
    for row in rows {
        let entry = links.entry(row.event_id).or_default();
        if let Some(faction) = row.faction_id {
            entry
                .factions
                .push(parse_id("world_event_links.faction_id", &faction)?);
        } else if let Some(location) = row.location_id {
            entry
                .locations
                .push(parse_id("world_event_links.location_id", &location)?);
        } else if let Some(character) = row.character_id {
            entry
                .characters
                .push(parse_id("world_event_links.character_id", &character)?);
        }
    }
    Ok(links)
}

fn event_from(row: EventRow, links: Links) -> DbResult<WorldEvent> {
    Ok(WorldEvent {
        id: parse_id("world_events.id", &row.id)?,
        kind: EventKind::from_code(&row.kind)
            .ok_or_else(|| corrupt("world_events.kind", row.kind.clone()))?,
        title: row.title,
        description: row.description,
        date: row.date,
        public: row.public,
        factions: links.factions,
        locations: links.locations,
        characters: links.characters,
        effects: serde_json::from_str(&row.effects)
            .map_err(|e| corrupt("world_events.effects", e.to_string()))?,
        status: EventStatus::from_code(&row.status)
            .ok_or_else(|| corrupt("world_events.status", row.status.clone()))?,
        origin: EventOrigin::from_code(&row.origin)
            .ok_or_else(|| corrupt("world_events.origin", row.origin.clone()))?,
        rule: row
            .rule
            .as_deref()
            .map(|code| RuleKind::from_code(code).ok_or_else(|| corrupt("world_events.rule", code)))
            .transpose()?,
        turn: row
            .turn
            .map(|t| u32::try_from(t).map_err(|_| corrupt("world_events.turn", t.to_string())))
            .transpose()?,
        created_at: parse_timestamp("world_events.created_at", &row.created_at)?,
        updated_at: parse_timestamp("world_events.updated_at", &row.updated_at)?,
    })
}

/// Colonnes lues pour construire un [`WorldEvent`].
macro_rules! event_columns {
    () => {
        "id, kind, title, description, date, public, effects, status, origin, rule, turn, \
         created_at, updated_at"
    };
}

/// Les événements d'une campagne, du plus récent au plus ancien.
pub(crate) async fn events_of(
    conn: &mut SqliteConnection,
    campaign: CampaignId,
) -> DbResult<Vec<WorldEvent>> {
    let rows: Vec<EventRow> = sqlx::query_as(concat!(
        "SELECT ",
        event_columns!(),
        " FROM world_events WHERE campaign_id = ? ORDER BY created_at DESC, id DESC"
    ))
    .bind(campaign.to_string())
    .fetch_all(&mut *conn)
    .await?;
    let mut links = links_of(conn, campaign, None).await?;
    rows.into_iter()
        .map(|row| {
            let own = links.remove(&row.id).unwrap_or_default();
            event_from(row, own)
        })
        .collect()
}

async fn event_of(
    conn: &mut SqliteConnection,
    campaign: CampaignId,
    id: WorldEventId,
) -> DbResult<WorldEvent> {
    let row: Option<EventRow> = sqlx::query_as(concat!(
        "SELECT ",
        event_columns!(),
        " FROM world_events WHERE id = ? AND campaign_id = ?"
    ))
    .bind(id.to_string())
    .bind(campaign.to_string())
    .fetch_optional(&mut *conn)
    .await?;
    let row = row.ok_or(DbError::NotFound)?;
    let mut links = links_of(conn, campaign, Some(id)).await?;
    let own = links.remove(&row.id).unwrap_or_default();
    event_from(row, own)
}

pub(crate) async fn replace_links(
    conn: &mut SqliteConnection,
    id: WorldEventId,
    draft: &WorldEventDraft,
) -> DbResult<()> {
    sqlx::query("DELETE FROM world_event_links WHERE event_id = ?")
        .bind(id.to_string())
        .execute(&mut *conn)
        .await?;
    let rows = draft
        .factions
        .iter()
        .map(|f| (Some(f.to_string()), None, None))
        .chain(
            draft
                .locations
                .iter()
                .map(|l| (None, Some(l.to_string()), None)),
        )
        .chain(
            draft
                .characters
                .iter()
                .map(|c| (None, None, Some(c.to_string()))),
        );
    for (position, (faction, location, character)) in rows.enumerate() {
        sqlx::query(
            "INSERT INTO world_event_links \
             (event_id, position, faction_id, location_id, character_id) \
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(id.to_string())
        .bind(position as i64)
        .bind(faction)
        .bind(location)
        .bind(character)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

async fn exists(
    conn: &mut SqliteConnection,
    query: &'static str,
    id: String,
    campaign: &str,
) -> DbResult<bool> {
    let found: Option<i64> = sqlx::query_scalar(query)
        .bind(id)
        .bind(campaign)
        .fetch_optional(&mut *conn)
        .await?;
    Ok(found.is_some())
}

async fn faction_exists(
    conn: &mut SqliteConnection,
    campaign: &str,
    faction: FactionId,
) -> DbResult<bool> {
    exists(
        conn,
        "SELECT 1 FROM factions WHERE id = ? AND campaign_id = ?",
        faction.to_string(),
        campaign,
    )
    .await
}

async fn character_exists(
    conn: &mut SqliteConnection,
    campaign: &str,
    character: CharacterId,
) -> DbResult<bool> {
    exists(
        conn,
        "SELECT 1 FROM characters WHERE id = ? AND campaign_id = ? AND template = 0",
        character.to_string(),
        campaign,
    )
    .await
}

/// Tout ce que nomme l'événement existe encore dans la campagne.
async fn refs_exist(
    conn: &mut SqliteConnection,
    campaign: CampaignId,
    draft: &WorldEventDraft,
) -> DbResult<bool> {
    let campaign = campaign.to_string();
    for faction in &draft.factions {
        if !faction_exists(conn, &campaign, *faction).await? {
            return Ok(false);
        }
    }
    for location in &draft.locations {
        let found = exists(
            conn,
            "SELECT 1 FROM locations WHERE id = ? AND campaign_id = ?",
            location.to_string(),
            &campaign,
        )
        .await?;
        if !found {
            return Ok(false);
        }
    }
    for character in &draft.characters {
        if !character_exists(conn, &campaign, *character).await? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// L'état actuel de ce que vise un effet, sous la forme d'un effet ; `None`
/// si une chose qu'il nomme n'existe plus.
async fn current(
    conn: &mut SqliteConnection,
    campaign: CampaignId,
    effect: &Effect,
) -> DbResult<Option<Effect>> {
    let campaign = campaign.to_string();
    let state = match *effect {
        Effect::Standing { a, b, .. } => {
            let (a, b) = pair(a, b);
            if !faction_exists(conn, &campaign, a).await?
                || !faction_exists(conn, &campaign, b).await?
            {
                return Ok(None);
            }
            let code: Option<String> = sqlx::query_scalar(
                "SELECT standing FROM faction_relations WHERE faction_a = ? AND faction_b = ?",
            )
            .bind(a.to_string())
            .bind(b.to_string())
            .fetch_optional(&mut *conn)
            .await?;
            let standing = code
                .map(|code| {
                    Standing::from_code(&code)
                        .ok_or_else(|| corrupt("faction_relations.standing", code))
                })
                .transpose()?;
            Effect::Standing { a, b, standing }
        }
        Effect::Territory { location, faction } => {
            let place = exists(
                conn,
                "SELECT 1 FROM locations WHERE id = ? AND campaign_id = ?",
                location.to_string(),
                &campaign,
            )
            .await?;
            if !place {
                return Ok(None);
            }
            if let Some(faction) = faction
                && !faction_exists(conn, &campaign, faction).await?
            {
                return Ok(None);
            }
            let owner: Option<String> = sqlx::query_scalar(
                "SELECT faction_id FROM faction_territories WHERE location_id = ?",
            )
            .bind(location.to_string())
            .fetch_optional(&mut *conn)
            .await?;
            Effect::Territory {
                location,
                faction: owner
                    .map(|f| parse_id("faction_territories.faction_id", &f))
                    .transpose()?,
            }
        }
        Effect::Leader { faction, leader } => {
            if let Some(leader) = leader
                && !character_exists(conn, &campaign, leader).await?
            {
                return Ok(None);
            }
            let row: Option<Option<String>> = sqlx::query_scalar(
                "SELECT leader_id FROM factions WHERE id = ? AND campaign_id = ?",
            )
            .bind(faction.to_string())
            .bind(&campaign)
            .fetch_optional(&mut *conn)
            .await?;
            let Some(current) = row else {
                return Ok(None);
            };
            Effect::Leader {
                faction,
                leader: current
                    .map(|c| parse_id("factions.leader_id", &c))
                    .transpose()?,
            }
        }
        Effect::Power { faction, .. } | Effect::Stability { faction, .. } => {
            let row: Option<(i64, i64)> = sqlx::query_as(
                "SELECT power, stability FROM factions WHERE id = ? AND campaign_id = ?",
            )
            .bind(faction.to_string())
            .bind(&campaign)
            .fetch_optional(&mut *conn)
            .await?;
            let Some((power, stability)) = row else {
                return Ok(None);
            };
            let gauge = |v: i64| u8::try_from(v).map_err(|_| corrupt("factions", v.to_string()));
            match effect {
                Effect::Power { .. } => Effect::Power {
                    faction,
                    value: gauge(power)?,
                },
                _ => Effect::Stability {
                    faction,
                    value: gauge(stability)?,
                },
            }
        }
        Effect::Bond { from, to, kind, .. } => {
            if !character_exists(conn, &campaign, from).await?
                || !character_exists(conn, &campaign, to).await?
            {
                return Ok(None);
            }
            let intensity: Option<i64> = sqlx::query_scalar(
                "SELECT intensity FROM character_bonds WHERE from_id = ? AND to_id = ? \
                   AND kind = ?",
            )
            .bind(from.to_string())
            .bind(to.to_string())
            .bind(kind.code())
            .fetch_optional(&mut *conn)
            .await?;
            Effect::Bond {
                from,
                to,
                kind,
                intensity: intensity
                    .map(|i| {
                        u8::try_from(i)
                            .map_err(|_| corrupt("character_bonds.intensity", i.to_string()))
                    })
                    .transpose()?,
            }
        }
    };
    Ok(Some(state))
}

/// Met le monde dans l'état que décrit un effet.
async fn write(conn: &mut SqliteConnection, campaign: CampaignId, effect: &Effect) -> DbResult<()> {
    let now = now();
    match *effect {
        Effect::Standing { a, b, standing } => {
            let (a, b) = pair(a, b);
            match standing {
                Some(standing) => {
                    sqlx::query(
                        "INSERT INTO faction_relations (faction_a, faction_b, standing, updated_at) \
                         VALUES (?, ?, ?, ?) \
                         ON CONFLICT (faction_a, faction_b) DO UPDATE SET \
                           standing = excluded.standing, updated_at = excluded.updated_at",
                    )
                    .bind(a.to_string())
                    .bind(b.to_string())
                    .bind(standing.code())
                    .bind(&now)
                    .execute(&mut *conn)
                    .await?;
                }
                None => {
                    sqlx::query(
                        "DELETE FROM faction_relations WHERE faction_a = ? AND faction_b = ?",
                    )
                    .bind(a.to_string())
                    .bind(b.to_string())
                    .execute(&mut *conn)
                    .await?;
                }
            }
        }
        Effect::Territory { location, faction } => {
            set_territory(conn, location, faction).await?;
        }
        Effect::Leader { faction, leader } => {
            sqlx::query("UPDATE factions SET leader_id = ?, updated_at = ? WHERE id = ?")
                .bind(leader.map(|l| l.to_string()))
                .bind(&now)
                .bind(faction.to_string())
                .execute(&mut *conn)
                .await?;
        }
        Effect::Power { faction, value } => {
            sqlx::query("UPDATE factions SET power = ?, updated_at = ? WHERE id = ?")
                .bind(i64::from(value))
                .bind(&now)
                .bind(faction.to_string())
                .execute(&mut *conn)
                .await?;
        }
        Effect::Stability { faction, value } => {
            sqlx::query("UPDATE factions SET stability = ?, updated_at = ? WHERE id = ?")
                .bind(i64::from(value))
                .bind(&now)
                .bind(faction.to_string())
                .execute(&mut *conn)
                .await?;
        }
        Effect::Bond {
            from,
            to,
            kind,
            intensity,
        } => match intensity {
            Some(intensity) => {
                let updated = sqlx::query(
                    "UPDATE character_bonds SET intensity = ?, updated_at = ? \
                     WHERE from_id = ? AND to_id = ? AND kind = ?",
                )
                .bind(i64::from(intensity))
                .bind(&now)
                .bind(from.to_string())
                .bind(to.to_string())
                .bind(kind.code())
                .execute(&mut *conn)
                .await?;
                if updated.rows_affected() == 0 {
                    let draft = BondDraft {
                        from,
                        to,
                        kind,
                        intensity,
                        secrecy: BondSecrecy::Public,
                        note: String::new(),
                    };
                    insert_bond(conn, campaign, &draft).await?;
                }
            }
            None => {
                sqlx::query(
                    "DELETE FROM character_bonds WHERE from_id = ? AND to_id = ? AND kind = ?",
                )
                .bind(from.to_string())
                .bind(to.to_string())
                .bind(kind.code())
                .execute(&mut *conn)
                .await?;
            }
        },
    }
    Ok(())
}

/// Applique les effets en notant l'état trouvé. Tout ou rien : à la première
/// cible disparue, rien n'est écrit (la transaction de l'appelant est
/// abandonnée).
async fn apply_effects(
    conn: &mut SqliteConnection,
    campaign: CampaignId,
    effects: &mut [AppliedEffect],
) -> DbResult<Result<(), EventRefusal>> {
    for (index, applied) in effects.iter_mut().enumerate() {
        let Some(before) = current(conn, campaign, &applied.effect).await? else {
            return Ok(Err(EventRefusal::Effect {
                index,
                problem: EffectProblem::Missing,
            }));
        };
        write(conn, campaign, &applied.effect).await?;
        applied.before = Some(before);
    }
    Ok(Ok(()))
}

/// Rétablit l'état d'avant. Refusé si une chose visée a changé depuis ; une
/// chose supprimée depuis est laissée de côté.
async fn revert_effects(
    conn: &mut SqliteConnection,
    campaign: CampaignId,
    effects: &mut [AppliedEffect],
) -> DbResult<Result<(), EventRefusal>> {
    let mut to_write = Vec::new();
    for (index, applied) in effects.iter().enumerate() {
        let Some(before) = &applied.before else {
            continue;
        };
        match current(conn, campaign, &applied.effect).await? {
            None => {}
            Some(now) if now == applied.effect => to_write.push(before.clone()),
            Some(_) => {
                return Ok(Err(EventRefusal::Effect {
                    index,
                    problem: EffectProblem::Changed,
                }));
            }
        }
    }
    for before in to_write {
        // Un ancien dirigeant ou maître supprimé depuis ne revient pas.
        let before = match before {
            Effect::Leader {
                faction,
                leader: Some(leader),
            } if !character_exists(conn, &campaign.to_string(), leader).await? => Effect::Leader {
                faction,
                leader: None,
            },
            Effect::Territory {
                location,
                faction: Some(faction),
            } if !faction_exists(conn, &campaign.to_string(), faction).await? => {
                Effect::Territory {
                    location,
                    faction: None,
                }
            }
            other => other,
        };
        write(conn, campaign, &before).await?;
    }
    for applied in effects.iter_mut() {
        applied.before = None;
    }
    Ok(Ok(()))
}

/// Inscrit un événement ; saisie **déjà validée**, références vérifiées.
/// `Conflict` au-delà de [`EVENTS_MAX`].
async fn insert_event(
    conn: &mut SqliteConnection,
    campaign: CampaignId,
    draft: &WorldEventDraft,
    status: EventStatus,
    origin: EventOrigin,
    rule: Option<RuleKind>,
    turn: Option<u32>,
) -> DbResult<Result<WorldEventId, EventRefusal>> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM world_events WHERE campaign_id = ?")
        .bind(campaign.to_string())
        .fetch_one(&mut *conn)
        .await?;
    if count as usize >= EVENTS_MAX {
        return Err(DbError::Conflict);
    }
    let mut effects: Vec<AppliedEffect> = draft
        .effects
        .iter()
        .map(|effect| AppliedEffect {
            effect: effect.clone(),
            before: None,
        })
        .collect();
    if status == EventStatus::Applied
        && let Err(refusal) = apply_effects(conn, campaign, &mut effects).await?
    {
        return Ok(Err(refusal));
    }
    let id = WorldEventId::new();
    let now = now();
    sqlx::query(
        "INSERT INTO world_events \
         (id, campaign_id, kind, title, description, date, public, effects, status, origin, \
          rule, turn, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(id.to_string())
    .bind(campaign.to_string())
    .bind(draft.kind.code())
    .bind(&draft.title)
    .bind(&draft.description)
    .bind(&draft.date)
    .bind(draft.public)
    .bind(effects_json(&effects)?)
    .bind(status.code())
    .bind(origin.code())
    .bind(rule.map(RuleKind::code))
    .bind(turn.map(i64::from))
    .bind(&now)
    .bind(&now)
    .execute(&mut *conn)
    .await?;
    replace_links(conn, id, draft).await?;
    Ok(Ok(id))
}

pub(crate) fn schedulable(settings: &SimulationSettings) -> bool {
    settings.enabled && !settings.paused && settings.interval_hours > 0
}

fn state_from(row: Option<SimulationRow>) -> DbResult<SimulationState> {
    let Some(row) = row else {
        return Ok(SimulationState {
            settings: SimulationSettings::default(),
            turn: 0,
            last_tick: None,
            next_tick: None,
        });
    };
    let settings: SimulationSettings = serde_json::from_str(&row.settings)
        .map_err(|e| corrupt("world_simulations.settings", e.to_string()))?;
    let last_tick = row
        .last_tick_at
        .as_deref()
        .map(|t| parse_timestamp("world_simulations.last_tick_at", t))
        .transpose()?;
    let since = row
        .scheduled_since
        .as_deref()
        .map(|t| parse_timestamp("world_simulations.scheduled_since", t))
        .transpose()?;
    let next_tick =
        since.and_then(|since| SimulationState::next_tick_after(&settings, last_tick, since));
    Ok(SimulationState {
        settings,
        turn: u32::try_from(row.turn)
            .map_err(|_| corrupt("world_simulations.turn", row.turn.to_string()))?,
        last_tick,
        next_tick,
    })
}

/// Un tour de simulation à inscrire.
pub struct SimulationTurn {
    /// Le tour lu avant de simuler : si un autre tour a été joué entre-temps,
    /// celui-ci est abandonné (`Conflict`).
    pub expected_turn: u32,
    pub proposals: Vec<(Option<RuleKind>, WorldEventDraft)>,
    /// Appliquer les effets sans attendre la décision du MJ.
    pub auto_apply: bool,
}

impl Database {
    pub async fn world_events(&self, campaign: CampaignId) -> DbResult<Vec<WorldEvent>> {
        let mut conn = self.pool.acquire().await?;
        events_of(&mut conn, campaign).await
    }

    pub async fn world_event(
        &self,
        campaign: CampaignId,
        id: WorldEventId,
    ) -> DbResult<WorldEvent> {
        let mut conn = self.pool.acquire().await?;
        event_of(&mut conn, campaign, id).await
    }

    /// Crée un événement du MJ, dans l'état demandé (proposé, appliqué ou
    /// narratif) ; saisie **déjà validée**, références vérifiées.
    pub async fn create_world_event(
        &self,
        campaign: CampaignId,
        draft: &WorldEventDraft,
        status: EventStatus,
    ) -> DbResult<Result<WorldEvent, EventRefusal>> {
        let mut tx = self.pool.begin().await?;
        let id = match insert_event(
            &mut tx,
            campaign,
            draft,
            status,
            EventOrigin::Gm,
            None,
            None,
        )
        .await?
        {
            Ok(id) => id,
            Err(refusal) => return Ok(Err(refusal)),
        };
        let event = event_of(&mut tx, campaign, id).await?;
        tx.commit().await?;
        Ok(Ok(event))
    }

    /// Modifie le récit et les liens d'un événement, et ses effets s'il n'est
    /// pas appliqué ; saisie **déjà validée**, références vérifiées.
    pub async fn update_world_event(
        &self,
        campaign: CampaignId,
        id: WorldEventId,
        draft: &WorldEventDraft,
    ) -> DbResult<Result<WorldEvent, EventRefusal>> {
        let mut tx = self.pool.begin().await?;
        let event = event_of(&mut tx, campaign, id).await?;
        let effects = if event.status == EventStatus::Applied {
            let unchanged = event.effects.len() == draft.effects.len()
                && event
                    .effects
                    .iter()
                    .zip(&draft.effects)
                    .all(|(old, new)| old.effect == *new);
            if !unchanged {
                return Ok(Err(EventRefusal::AppliedEffects));
            }
            event.effects
        } else {
            draft
                .effects
                .iter()
                .map(|effect| AppliedEffect {
                    effect: effect.clone(),
                    before: None,
                })
                .collect()
        };
        sqlx::query(
            "UPDATE world_events SET kind = ?, title = ?, description = ?, date = ?, \
                 public = ?, effects = ?, updated_at = ? \
             WHERE id = ?",
        )
        .bind(draft.kind.code())
        .bind(&draft.title)
        .bind(&draft.description)
        .bind(&draft.date)
        .bind(draft.public)
        .bind(effects_json(&effects)?)
        .bind(now())
        .bind(id.to_string())
        .execute(&mut *tx)
        .await?;
        replace_links(&mut tx, id, draft).await?;
        let event = event_of(&mut tx, campaign, id).await?;
        tx.commit().await?;
        Ok(Ok(event))
    }

    /// Valide, rejette, annule un événement, ou le garde pour le récit, en
    /// appliquant ou défaisant ses effets.
    pub async fn decide_world_event(
        &self,
        campaign: CampaignId,
        id: WorldEventId,
        decision: EventDecision,
    ) -> DbResult<Result<WorldEvent, EventRefusal>> {
        let mut tx = self.pool.begin().await?;
        let mut event = event_of(&mut tx, campaign, id).await?;
        let Some((status, change)) = event.status.decide(decision) else {
            return Ok(Err(EventRefusal::Transition(event.status)));
        };
        let outcome = match change {
            EffectsChange::Apply => apply_effects(&mut tx, campaign, &mut event.effects).await?,
            EffectsChange::Revert => revert_effects(&mut tx, campaign, &mut event.effects).await?,
            EffectsChange::Keep => Ok(()),
        };
        if let Err(refusal) = outcome {
            return Ok(Err(refusal));
        }
        sqlx::query("UPDATE world_events SET status = ?, effects = ?, updated_at = ? WHERE id = ?")
            .bind(status.code())
            .bind(effects_json(&event.effects)?)
            .bind(now())
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        let event = event_of(&mut tx, campaign, id).await?;
        tx.commit().await?;
        Ok(Ok(event))
    }

    /// Supprime un événement qui n'est pas appliqué ; rend son titre.
    pub async fn delete_world_event(
        &self,
        campaign: CampaignId,
        id: WorldEventId,
    ) -> DbResult<Result<String, EventRefusal>> {
        let mut tx = self.pool.begin().await?;
        let event = event_of(&mut tx, campaign, id).await?;
        if event.status == EventStatus::Applied {
            return Ok(Err(EventRefusal::Applied));
        }
        sqlx::query("DELETE FROM world_events WHERE id = ?")
            .bind(id.to_string())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(Ok(event.title))
    }

    /// Événements qui attendent une décision, et les factions qu'ils
    /// concernent.
    pub async fn pending_world_events(
        &self,
        campaign: CampaignId,
    ) -> DbResult<(usize, HashSet<FactionId>)> {
        let events = self.world_events(campaign).await?;
        let pending: Vec<&WorldEvent> = events
            .iter()
            .filter(|e| e.status == EventStatus::Proposed)
            .collect();
        let busy = pending
            .iter()
            .flat_map(|e| e.factions.iter().copied())
            .collect();
        Ok((pending.len(), busy))
    }

    pub async fn simulation(&self, campaign: CampaignId) -> DbResult<SimulationState> {
        let row: Option<SimulationRow> = sqlx::query_as(
            "SELECT settings, turn, scheduled_since, last_tick_at FROM world_simulations \
             WHERE campaign_id = ?",
        )
        .bind(campaign.to_string())
        .fetch_optional(&self.pool)
        .await?;
        state_from(row)
    }

    /// Enregistre les réglages **déjà validés** de la simulation. Les tours
    /// automatiques repartent de maintenant quand ils reprennent (mise en
    /// service, fin de suspension) ou que leur intervalle change.
    pub async fn set_simulation_settings(
        &self,
        campaign: CampaignId,
        settings: &SimulationSettings,
    ) -> DbResult<SimulationState> {
        let previous = self.simulation(campaign).await?;
        let row: Option<Option<String>> = sqlx::query_scalar(
            "SELECT scheduled_since FROM world_simulations WHERE campaign_id = ?",
        )
        .bind(campaign.to_string())
        .fetch_optional(&self.pool)
        .await?;
        let restart = !schedulable(&previous.settings)
            || previous.settings.interval_hours != settings.interval_hours;
        let now = now();
        let since = match row.flatten() {
            Some(since) if !restart => since,
            _ => now.clone(),
        };
        sqlx::query(
            "INSERT INTO world_simulations (campaign_id, settings, scheduled_since, updated_at) \
             VALUES (?, ?, ?, ?) \
             ON CONFLICT (campaign_id) DO UPDATE SET settings = excluded.settings, \
               scheduled_since = excluded.scheduled_since, updated_at = excluded.updated_at",
        )
        .bind(campaign.to_string())
        .bind(settings_json(settings)?)
        .bind(&since)
        .bind(&now)
        .execute(&self.pool)
        .await?;
        self.simulation(campaign).await
    }

    /// Campagnes dont un tour automatique est dû à cette date.
    pub async fn simulations_due(&self, at: DateTime<Utc>) -> DbResult<Vec<CampaignId>> {
        let rows: Vec<DueRow> = sqlx::query_as(
            "SELECT campaign_id, settings, turn, scheduled_since, last_tick_at FROM world_simulations",
        )
        .fetch_all(&self.pool)
        .await?;
        let mut due = Vec::new();
        for row in rows {
            let state = state_from(Some(row.simulation))?;
            if state.next_tick.is_some_and(|next| next <= at) {
                due.push(parse_id("world_simulations.campaign_id", &row.campaign_id)?);
            }
        }
        Ok(due)
    }

    /// Inscrit un tour de simulation : le compteur avance, les propositions
    /// deviennent des événements (appliqués d'office si demandé et
    /// possible ; sinon proposés). Une proposition qui nomme une chose
    /// supprimée depuis le calcul du tour est abandonnée. `Conflict` si un
    /// autre tour a été joué entre-temps.
    pub async fn record_simulation_turn(
        &self,
        campaign: CampaignId,
        turn: &SimulationTurn,
    ) -> DbResult<(u32, Vec<WorldEvent>)> {
        let mut tx = self.pool.begin().await?;
        let at = format_timestamp(Utc::now());
        // Un tour à la demande avant tout réglage : la simulation garde ses
        // réglages par défaut, hors service.
        sqlx::query(
            "INSERT INTO world_simulations (campaign_id, settings, updated_at) VALUES (?, ?, ?)              ON CONFLICT (campaign_id) DO NOTHING",
        )
        .bind(campaign.to_string())
        .bind(settings_json(&SimulationSettings::default())?)
        .bind(&at)
        .execute(&mut *tx)
        .await?;
        let updated = sqlx::query(
            "UPDATE world_simulations SET turn = turn + 1, last_tick_at = ?, updated_at = ? \
             WHERE campaign_id = ? AND turn = ?",
        )
        .bind(&at)
        .bind(&at)
        .bind(campaign.to_string())
        .bind(i64::from(turn.expected_turn))
        .execute(&mut *tx)
        .await?;
        if updated.rows_affected() == 0 {
            return Err(DbError::Conflict);
        }
        let number = turn.expected_turn + 1;
        let mut ids = Vec::new();
        for (rule, draft) in &turn.proposals {
            if !refs_exist(&mut tx, campaign, draft).await? {
                continue;
            }
            let applied = if turn.auto_apply {
                // Point de reprise : un effet impossible n'en laisse aucun.
                let mut savepoint = (&mut tx).begin().await?;
                let inserted = insert_event(
                    &mut savepoint,
                    campaign,
                    draft,
                    EventStatus::Applied,
                    EventOrigin::Simulation,
                    *rule,
                    Some(number),
                )
                .await?;
                match inserted {
                    Ok(id) => {
                        savepoint.commit().await?;
                        Some(id)
                    }
                    Err(_) => {
                        savepoint.rollback().await?;
                        None
                    }
                }
            } else {
                None
            };
            let id = match applied {
                Some(id) => id,
                // Proposé, ou un effet impossible : la proposition attend le MJ.
                None => insert_event(
                    &mut tx,
                    campaign,
                    draft,
                    EventStatus::Proposed,
                    EventOrigin::Simulation,
                    *rule,
                    Some(number),
                )
                .await?
                .map_err(|_| DbError::Conflict)?,
            };
            ids.push(id);
        }
        let mut events = Vec::with_capacity(ids.len());
        for id in ids {
            events.push(event_of(&mut tx, campaign, id).await?);
        }
        tx.commit().await?;
        Ok((number, events))
    }
}
