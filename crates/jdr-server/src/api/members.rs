//! Gestion des joueurs d'une campagne par son maître du jeu : demandes,
//! décisions, règles d'accès, code d'accès, codes de reconnexion.

use axum::Router;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use jdr_core::{
    Campaign, CampaignAccess, CampaignId, ChangeAction, Member, MembershipStatus, UserId,
};
use jdr_db::NewChange;
use jdr_shared::{Empty, LoginCode, MemberDecision};

use super::campaigns::{CAMPAIGN_NOT_FOUND, owned_campaign};
use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::{Gm, new_login_code, token_hash};
use crate::error::AppError;

const MEMBER_NOT_FOUND: &str = "Ce joueur ne fait pas partie de la campagne.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/campaigns/{id}/members", get(list_members))
        .route(
            "/campaigns/{id}/members/{user}",
            put(decide).delete(remove_member),
        )
        .route(
            "/campaigns/{id}/members/{user}/code",
            post(member_login_code),
        )
        .route("/campaigns/{id}/access", put(update_access))
        .route("/campaigns/{id}/access-code", post(regenerate_access_code))
}

/// Joueur désigné dans l'adresse, au sein d'une campagne du MJ.
async fn campaign_member(
    state: &AppState,
    campaign: CampaignId,
    raw_user: &str,
) -> ApiResult<Member> {
    let user: UserId = raw_user
        .parse()
        .map_err(|_| AppError::NotFound(MEMBER_NOT_FOUND))?;
    state
        .db
        .member(campaign, user)
        .await
        .map_err(|e| AppError::from_db(e, MEMBER_NOT_FOUND))
}

async fn list_members(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<Vec<Member>>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    Ok(ApiJson(state.db.members(id).await?))
}

/// Le MJ accepte, refuse ou exclut un joueur.
async fn decide(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, user)): Path<(String, String)>,
    ApiJson(decision): ApiJson<MemberDecision>,
) -> ApiResult<ApiJson<Member>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let member = campaign_member(&state, id, &user).await?;
    if !member.status.can_become(decision.status) {
        return Err(AppError::Conflict(format!(
            "Impossible de passer de « {} » à « {} ».",
            member.status.label(),
            decision.status.label()
        )));
    }
    let updated = state
        .db
        .decide_membership(id, member.user.id, member.status, decision.status)
        .await
        .map_err(|e| match e {
            jdr_db::DbError::NotFound => AppError::Conflict(
                "La situation de ce joueur vient de changer : rechargez la page.".into(),
            ),
            other => other.into(),
        })?;
    tracing::info!(
        campaign = %id,
        player = %updated.user.id,
        status = updated.status.as_str(),
        "décision du MJ sur un joueur"
    );
    let action = match updated.status {
        MembershipStatus::Approved => Some(ChangeAction::MemberApproved),
        MembershipStatus::Refused => Some(ChangeAction::MemberRefused),
        MembershipStatus::Banned => Some(ChangeAction::MemberBanned),
        MembershipStatus::Pending => None,
    };
    if let Some(action) = action {
        state
            .record(NewChange::in_campaign(
                id,
                &gm,
                action,
                &updated.user.display_name,
            ))
            .await;
    }
    Ok(ApiJson(updated))
}

/// Le MJ retire un joueur de la campagne (ou lève une exclusion) : le joueur
/// pourra redemander à entrer avec le code d'accès.
async fn remove_member(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, user)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<StatusCode> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let member = campaign_member(&state, id, &user).await?;
    state
        .db
        .remove_member(id, member.user.id)
        .await
        .map_err(|e| AppError::from_db(e, MEMBER_NOT_FOUND))?;
    tracing::info!(campaign = %id, player = %member.user.id, "joueur retiré de la campagne");
    let action = if member.status == MembershipStatus::Banned {
        ChangeAction::MemberUnbanned
    } else {
        ChangeAction::MemberRemoved
    };
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            action,
            &member.user.display_name,
        ))
        .await;
    Ok(StatusCode::NO_CONTENT)
}

/// Le MJ remet à un joueur un code pour retrouver son identité sur un autre
/// appareil (navigateur effacé, changement de téléphone…).
async fn member_login_code(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path((id, user)): Path<(String, String)>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<LoginCode>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let member = campaign_member(&state, id, &user).await?;
    if member.status == MembershipStatus::Banned {
        return Err(AppError::Forbidden(
            "Ce joueur est exclu de la campagne : levez d'abord l'exclusion.",
        ));
    }
    let code = new_login_code();
    let expires_at = state
        .db
        .create_login_code(member.user.id, &token_hash(code.as_str()))
        .await?;
    tracing::info!(campaign = %id, player = %member.user.id, "code de reconnexion remis par le MJ");
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::LoginCodeIssued,
            &member.user.display_name,
        ))
        .await;
    Ok(ApiJson(LoginCode {
        code: code.to_string(),
        expires_at,
    }))
}

async fn update_access(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(access): ApiJson<CampaignAccess>,
) -> ApiResult<ApiJson<Campaign>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let campaign = state
        .db
        .update_campaign_access(id, &access)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::CampaignAccessChanged,
            &campaign.name,
        ))
        .await;
    Ok(ApiJson(campaign))
}

/// Remplace le code d'accès (par exemple s'il a circulé trop largement).
async fn regenerate_access_code(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<ApiJson<Campaign>> {
    let id = owned_campaign(&state, &gm, &id).await?;
    let campaign = state
        .db
        .regenerate_access_code(id)
        .await
        .map_err(|e| AppError::from_db(e, CAMPAIGN_NOT_FOUND))?;
    tracing::info!(%id, "code d'accès renouvelé");
    state
        .record(NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::AccessCodeRenewed,
            &campaign.name,
        ))
        .await;
    Ok(ApiJson(campaign))
}
