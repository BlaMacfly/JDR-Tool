//! Séances de jeu, côté maître du jeu.

use axum::Router;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use jdr_core::{
    CampaignId, ChangeAction, GameSession, GameSessionDraft, GameSessionId, GameSessionStatus,
};
use jdr_db::{DbError, NewChange};
use jdr_shared::{Empty, SessionStatusChange};

use super::campaigns::{CAMPAIGN_NOT_FOUND, owned_campaign};
use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::Gm;
use crate::error::AppError;

const SESSION_NOT_FOUND: &str = "Cette séance n'existe pas ou a été supprimée.";
const ANOTHER_LIVE_SESSION: &str =
    "Une autre séance est déjà commencée : terminez-la avant d'en ouvrir une nouvelle.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/campaigns/{id}/sessions",
            get(list_sessions).post(create_session),
        )
        .route(
            "/campaigns/{id}/sessions/{session}",
            put(update_session).delete(delete_session),
        )
        .route(
            "/campaigns/{id}/sessions/{session}/status",
            post(change_status),
        )
}

/// Séance désignée dans l'adresse, au sein d'une campagne du MJ.
async fn campaign_session(
    state: &AppState,
    campaign: CampaignId,
    raw_id: &str,
) -> ApiResult<GameSession> {
    let id: GameSessionId = raw_id
        .parse()
        .map_err(|_| AppError::NotFound(SESSION_NOT_FOUND))?;
    state
        .db
        .session(campaign, id)
        .await
        .map_err(|e| AppError::from_db(e, SESSION_NOT_FOUND))
}

/// La séance a changé entre l'affichage et l'action du MJ.
fn changed_meanwhile() -> AppError {
    AppError::Conflict("Cette séance vient de changer : rechargez la page.".into())
}

async fn list_sessions(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<Vec<GameSession>>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    Ok(ApiJson(state.db.sessions(id).await?))
}

async fn create_session(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(draft): ApiJson<GameSessionDraft>,
) -> ApiResult<(StatusCode, ApiJson<GameSession>)> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let draft = draft.normalized()?;
    let session = state
        .db
        .create_session(id, &draft)
        .await
        .map_err(|e| match e {
            DbError::Conflict => changed_meanwhile(),
            other => AppError::from_db(other, CAMPAIGN_NOT_FOUND),
        })?;
    tracing::info!(campaign = %id, number = session.number, "séance prévue");
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::SessionPlanned,
            &session.title,
        ))
        .await;
    Ok((StatusCode::CREATED, ApiJson(session)))
}

async fn update_session(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, session)): Path<(String, String)>,
    ApiJson(draft): ApiJson<GameSessionDraft>,
) -> ApiResult<ApiJson<GameSession>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let session = campaign_session(&state, id, &session).await?;
    let draft = draft.normalized()?;
    let updated = state
        .db
        .update_session(id, session.id, &draft)
        .await
        .map_err(|e| AppError::from_db(e, SESSION_NOT_FOUND))?;
    if updated.title != session.title || updated.scheduled_for != session.scheduled_for {
        state
            .record(NewChange::in_campaign(
                id,
                &gm,
                ChangeAction::SessionUpdated,
                &updated.title,
            ))
            .await;
    }
    Ok(ApiJson(updated))
}

/// Ouvrir, mettre en pause, reprendre ou terminer une séance.
async fn change_status(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, session)): Path<(String, String)>,
    ApiJson(change): ApiJson<SessionStatusChange>,
) -> ApiResult<ApiJson<GameSession>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let session = campaign_session(&state, id, &session).await?;
    if !session.status.can_become(change.status) {
        return Err(AppError::Conflict(format!(
            "Une séance « {} » ne peut pas passer à « {} ».",
            session.status.label(),
            change.status.label()
        )));
    }
    if change.status == GameSessionStatus::Open {
        let campaign = state
            .db
            .campaign(id)
            .await
            .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
        if !campaign.status.accepts_players() {
            return Err(AppError::Conflict(
                "La campagne doit être « En cours » pour qu'une séance s'y joue.".into(),
            ));
        }
    }
    let updated = state
        .db
        .set_session_status(id, session.id, session.status, change.status)
        .await
        .map_err(|e| match e {
            DbError::NotFound => changed_meanwhile(),
            DbError::Conflict => AppError::Conflict(ANOTHER_LIVE_SESSION.into()),
            other => other.into(),
        })?;
    tracing::info!(
        campaign = %id,
        number = updated.number,
        status = updated.status.as_str(),
        "état d'une séance"
    );
    let action = match (session.status, updated.status) {
        (GameSessionStatus::Paused, GameSessionStatus::Open) => ChangeAction::SessionResumed,
        (_, GameSessionStatus::Open) => ChangeAction::SessionOpened,
        (_, GameSessionStatus::Paused) => ChangeAction::SessionPaused,
        (_, GameSessionStatus::Closed) => ChangeAction::SessionClosed,
        (_, GameSessionStatus::Planned) => ChangeAction::SessionUpdated,
    };
    state
        .record(NewChange::in_campaign(id, &gm, action, &updated.title))
        .await;
    Ok(ApiJson(updated))
}

async fn delete_session(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, session)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<StatusCode> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let session = campaign_session(&state, id, &session).await?;
    state
        .db
        .delete_session(id, session.id)
        .await
        .map_err(|e| match e {
            DbError::Conflict => AppError::Conflict(
                "Une séance commencée ne se supprime pas : terminez-la d'abord.".into(),
            ),
            other => AppError::from_db(other, SESSION_NOT_FOUND),
        })?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::SessionDeleted,
            &session.title,
        ))
        .await;
    Ok(StatusCode::NO_CONTENT)
}
