//! Chronique du monde : événements du MJ et de la simulation, leurs effets,
//! et les tours de simulation (à la demande ou automatiques).

use std::collections::HashMap;
use std::time::Duration;

use axum::Router;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use chrono::Utc;
use jdr_core::chronicle::check_event_refs;
use jdr_core::{
    CampaignId, ChangeAction, Effect, EventDecision, EventStatus, NewWorldEvent,
    SimulationSettings, User, WorldEvent, WorldEventDraft, WorldEventId,
};
use jdr_db::{DbError, EffectProblem, EventRefusal, NewChange, SimulationTurn};
use jdr_shared::{ChronicleView, Empty, EventDecisionRequest, TickOutcome};
use jdr_simulation::{Chance, WorldSnapshot, simulate};
use rand::RngExt;

use super::campaigns::{CAMPAIGN_NOT_FOUND, owned_campaign};
use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::Gm;
use crate::error::{AppError, field_error};

const EVENT_NOT_FOUND: &str = "Cet événement n'existe pas ou a été supprimé.";

/// Intervalle entre deux recherches de tours automatiques dus.
pub(crate) const SIMULATION_CHECK_EVERY: Duration = Duration::from_secs(5 * 60);

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/campaigns/{id}/events",
            get(get_chronicle).post(create_event),
        )
        .route(
            "/campaigns/{id}/events/{event}",
            put(update_event).delete(delete_event),
        )
        .route(
            "/campaigns/{id}/events/{event}/decision",
            post(decide_event),
        )
        .route("/campaigns/{id}/simulation", put(set_simulation))
        .route("/campaigns/{id}/simulation/tick", post(tick))
}

fn event_id(raw: &str) -> ApiResult<WorldEventId> {
    raw.parse().map_err(|_| AppError::NotFound(EVENT_NOT_FOUND))
}

pub(crate) async fn chronicle_view(
    state: &AppState,
    campaign: CampaignId,
) -> ApiResult<ChronicleView> {
    Ok(ChronicleView {
        events: state.db.world_events(campaign).await?,
        simulation: state.db.simulation(campaign).await?,
    })
}

/// Ce que change un effet, en quelques mots.
fn effect_label(effect: &Effect) -> &'static str {
    match effect {
        Effect::Standing { .. } => "relation entre factions",
        Effect::Territory { .. } => "maître d'un lieu",
        Effect::Leader { .. } => "dirigeant d'une faction",
        Effect::Power { .. } => "puissance d'une faction",
        Effect::Stability { .. } => "stabilité d'une faction",
        Effect::Bond { .. } => "lien entre personnages",
    }
}

/// Explique un refus ; `effects` : les effets de l'événement concerné.
fn refused(refusal: EventRefusal, effects: &[Effect]) -> AppError {
    let message = match refusal {
        EventRefusal::Transition(status) => format!(
            "Cette décision ne s'applique pas à un événement dans cet état ({}).",
            status.label().to_lowercase()
        ),
        EventRefusal::AppliedEffects => "Les effets d'un événement appliqué ne se modifient pas : \
                                         annulez-le d'abord."
            .to_owned(),
        EventRefusal::Applied => {
            "Un événement appliqué ne se supprime pas : annulez-le d'abord.".to_owned()
        }
        EventRefusal::Effect { index, problem } => {
            let what = effects.get(index).map_or("effet", effect_label);
            match problem {
                EffectProblem::Missing => format!(
                    "L'effet n° {} ({what}) vise une faction, un lieu ou un personnage qui \
                     n'existe plus : retirez-le de l'événement.",
                    index + 1
                ),
                EffectProblem::Changed => format!(
                    "L'effet n° {} ({what}) ne peut pas être défait : ce qu'il avait changé a \
                     été modifié depuis, par un événement plus récent ou à la main. Annulez \
                     d'abord les événements plus récents qui y touchent.",
                    index + 1
                ),
            }
        }
    };
    AppError::Conflict(message)
}

async fn checked_event(
    state: &AppState,
    campaign: CampaignId,
    draft: WorldEventDraft,
) -> ApiResult<WorldEventDraft> {
    let draft = draft.normalized()?;
    check_event_refs(
        &draft,
        &state.db.faction_ids(campaign).await?,
        &state.db.location_ids(campaign).await?,
        &state.db.living_character_ids(campaign).await?,
    )?;
    Ok(draft)
}

async fn get_chronicle(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<ChronicleView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    Ok(ApiJson(chronicle_view(&state, id).await?))
}

async fn create_event(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(new): ApiJson<NewWorldEvent>,
) -> ApiResult<(StatusCode, ApiJson<ChronicleView>)> {
    let id = owned_campaign(&state, &gm, &id).await?;
    if !matches!(
        new.status,
        EventStatus::Proposed | EventStatus::Applied | EventStatus::Narrative
    ) {
        return Err(field_error(
            "status",
            "Un événement commence proposé, appliqué ou narratif.",
        ));
    }
    let draft = checked_event(&state, id, new.draft).await?;
    let event = state
        .db
        .create_world_event(id, &draft, new.status)
        .await
        .map_err(|e| match e {
            DbError::Conflict => AppError::Conflict(format!(
                "Une campagne compte au plus {} événements.",
                jdr_core::chronicle::EVENTS_MAX
            )),
            other => AppError::from_db(other, CAMPAIGN_NOT_FOUND),
        })?
        .map_err(|refusal| refused(refusal, &draft.effects))?;
    state
        .record(
            NewChange::in_campaign(id, &gm, ChangeAction::EventCreated, &event.title)
                .with_detail(&event.status.label().to_lowercase()),
        )
        .await;
    Ok((
        StatusCode::CREATED,
        ApiJson(chronicle_view(&state, id).await?),
    ))
}

async fn update_event(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, event)): Path<(String, String)>,
    ApiJson(draft): ApiJson<WorldEventDraft>,
) -> ApiResult<ApiJson<ChronicleView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let event = event_id(&event)?;
    let before = state
        .db
        .world_event(id, event)
        .await
        .map_err(|e| AppError::from_db(e, EVENT_NOT_FOUND))?;
    let draft = checked_event(&state, id, draft).await?;
    let updated = state
        .db
        .update_world_event(id, event, &draft)
        .await
        .map_err(|e| AppError::from_db(e, EVENT_NOT_FOUND))?
        .map_err(|refusal| refused(refusal, &draft.effects))?;
    if updated.draft() != before.draft() {
        state
            .record(NewChange::in_campaign(
                id,
                &gm,
                ChangeAction::EventUpdated,
                &updated.title,
            ))
            .await;
    }
    Ok(ApiJson(chronicle_view(&state, id).await?))
}

async fn decide_event(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, event)): Path<(String, String)>,
    ApiJson(EventDecisionRequest { decision }): ApiJson<EventDecisionRequest>,
) -> ApiResult<ApiJson<ChronicleView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let event = event_id(&event)?;
    let before = state
        .db
        .world_event(id, event)
        .await
        .map_err(|e| AppError::from_db(e, EVENT_NOT_FOUND))?;
    let effects: Vec<Effect> = before.effects.iter().map(|e| e.effect.clone()).collect();
    let decided = state
        .db
        .decide_world_event(id, event, decision)
        .await
        .map_err(|e| AppError::from_db(e, EVENT_NOT_FOUND))?
        .map_err(|refusal| refused(refusal, &effects))?;
    let action = match decision {
        EventDecision::Apply => ChangeAction::EventApplied,
        EventDecision::Reject => ChangeAction::EventRejected,
        EventDecision::Cancel => ChangeAction::EventCancelled,
        EventDecision::Narrate => ChangeAction::EventNarrated,
    };
    state
        .record(NewChange::in_campaign(id, &gm, action, &decided.title))
        .await;
    Ok(ApiJson(chronicle_view(&state, id).await?))
}

async fn delete_event(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, event)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<ChronicleView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let event = event_id(&event)?;
    let title = state
        .db
        .delete_world_event(id, event)
        .await
        .map_err(|e| AppError::from_db(e, EVENT_NOT_FOUND))?
        .map_err(|refusal| refused(refusal, &[]))?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::EventDeleted,
            &title,
        ))
        .await;
    Ok(ApiJson(chronicle_view(&state, id).await?))
}

async fn set_simulation(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(settings): ApiJson<SimulationSettings>,
) -> ApiResult<ApiJson<ChronicleView>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let settings = settings.normalized()?;
    let before = state.db.simulation(id).await?;
    state.db.set_simulation_settings(id, &settings).await?;
    if before.settings != settings {
        let campaign = state.db.campaign(id).await?;
        state
            .record(NewChange::in_campaign(
                id,
                &gm,
                ChangeAction::SimulationChanged,
                &campaign.name,
            ))
            .await;
    }
    Ok(ApiJson(chronicle_view(&state, id).await?))
}

/// Le hasard des tours de simulation.
struct ServerChance;

impl Chance for ServerChance {
    fn below(&mut self, percent: u8) -> bool {
        rand::rng().random_range(0..100u8) < percent
    }

    fn pick(&mut self, len: usize) -> usize {
        rand::rng().random_range(0..len)
    }
}

/// Joue un tour de simulation : propositions du moteur, inscrites comme
/// événements (appliqués d'office si les réglages le demandent). `gm` :
/// `None` pour un tour automatique. `Conflict` si un autre tour a été joué
/// entre-temps.
pub(crate) async fn run_turn(
    state: &AppState,
    campaign: CampaignId,
    gm: Option<&User>,
) -> ApiResult<(u32, Vec<WorldEvent>)> {
    let simulation = state.db.simulation(campaign).await?;
    let settings = &simulation.settings;
    let (pending, busy) = state.db.pending_world_events(campaign).await?;
    let per_tick = settings.per_tick as usize;
    let limit = if settings.auto_apply {
        per_tick
    } else {
        per_tick.min((settings.max_pending as usize).saturating_sub(pending))
    };
    if limit == 0 && per_tick > 0 {
        return Err(AppError::Conflict(format!(
            "{pending} événements attendent votre décision (la limite est réglée à {}) : validez ou rejetez-en avant de jouer un tour.",
            settings.max_pending
        )));
    }
    let factions = state.db.factions(campaign).await?;
    let relations = state.db.faction_relations(campaign).await?;
    let location_names = state
        .db
        .locations(campaign)
        .await?
        .into_iter()
        .map(|l| (l.id, l.name))
        .collect();
    let character_names: HashMap<_, _> = state
        .db
        .characters(campaign)
        .await?
        .into_iter()
        .map(|entry| (entry.character.id, entry.character.name))
        .collect();
    let world = WorldSnapshot::new(&factions, &relations, location_names, character_names, busy);
    let proposals = simulate(&world, settings, limit, &mut ServerChance);
    let turn = SimulationTurn {
        expected_turn: simulation.turn,
        proposals: proposals.into_iter().map(|p| (p.rule, p.event)).collect(),
        auto_apply: settings.auto_apply,
    };
    let (number, events) = state
        .db
        .record_simulation_turn(campaign, &turn)
        .await
        .map_err(|e| match e {
            DbError::Conflict => {
                AppError::Conflict("Un autre tour vient d'être joué : rechargez la page.".into())
            }
            other => other.into(),
        })?;
    tracing::info!(%campaign, turn = number, events = events.len(), "tour de simulation joué");
    let subject = format!("Tour {number}");
    let detail = match events.len() {
        0 => "aucun événement".to_owned(),
        1 => "1 événement".to_owned(),
        n => format!("{n} événements"),
    };
    state
        .record(NewChange {
            campaign: Some(campaign),
            actor: gm,
            action: ChangeAction::SimulationTurn,
            subject: &subject,
            detail: &detail,
        })
        .await;
    Ok((number, events))
}

/// Un tour à la demande du MJ, même si la simulation est hors service ou
/// suspendue.
async fn tick(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<TickOutcome>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let (turn, events) = run_turn(&state, id, Some(&gm)).await?;
    Ok(ApiJson(TickOutcome {
        turn,
        events: events.len(),
        chronicle: chronicle_view(&state, id).await?,
    }))
}

/// Joue les tours automatiques dus. Une erreur sur une campagne n'arrête
/// pas les autres.
pub(crate) async fn run_due_simulations(state: &AppState) {
    let due = match state.db.simulations_due(Utc::now()).await {
        Ok(due) => due,
        Err(error) => {
            tracing::error!(%error, "simulation : lecture des tours dus impossible");
            return;
        }
    };
    for campaign in due {
        match run_turn(state, campaign, None).await {
            // Le monde a bougé : MJ et joueurs connectés le voient aussitôt.
            Ok(_) => state.live.changed(campaign, "simulation"),
            // Trop d'événements en attente, ou tour joué entre-temps : on
            // réessaiera.
            Err(AppError::Conflict(reason)) => {
                tracing::debug!(%campaign, %reason, "simulation : tour automatique reporté");
            }
            Err(error) => {
                tracing::warn!(%campaign, ?error, "simulation : tour automatique impossible");
            }
        }
    }
}
