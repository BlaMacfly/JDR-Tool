//! Espace du joueur : ses campagnes, et ce qu'il a le droit d'en voir.

use axum::Router;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use jdr_core::{Campaign, CampaignId, MembershipStatus, User};
use jdr_shared::{Empty, PlayerCampaignView};

use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::Player;
use crate::error::AppError;

const NOT_A_MEMBER: &str = "Vous ne faites pas partie de cette campagne.";
const BANNED: &str = "Le maître du jeu vous a retiré l'accès à cette campagne.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/player/campaigns", get(my_campaigns))
        .route("/player/campaigns/{id}", get(my_campaign))
        .route("/player/campaigns/{id}/leave", post(leave_campaign))
}

/// Ce que le joueur voit d'une campagne, selon l'état de sa demande.
///
/// Construit champ par champ à partir de la campagne : la description du MJ
/// et le code d'accès n'y figurent jamais.
pub(crate) async fn player_view(
    state: &AppState,
    campaign: Campaign,
    membership: MembershipStatus,
    with_party: bool,
) -> ApiResult<PlayerCampaignView> {
    let gm = state.db.campaign_gm(campaign.id).await?;
    let party = if with_party
        && membership == MembershipStatus::Approved
        && campaign.access.players_see_party
    {
        Some(state.db.party(campaign.id).await?)
    } else {
        None
    };
    Ok(PlayerCampaignView {
        id: campaign.id,
        name: campaign.name,
        universe: campaign.universe,
        status: campaign.status,
        public_description: campaign.public_description,
        gm_name: gm.display_name,
        membership,
        party,
    })
}

/// Campagne dont le joueur est membre (exclusions comprises : à lui de le
/// savoir, mais il n'en voit rien de plus).
async fn joined_campaign(
    state: &AppState,
    player: &User,
    raw_id: &str,
) -> ApiResult<(Campaign, MembershipStatus)> {
    let id: CampaignId = raw_id
        .parse()
        .map_err(|_| AppError::NotFound(NOT_A_MEMBER))?;
    let Some(status) = state.db.membership(id, player.id).await? else {
        return Err(AppError::NotFound(NOT_A_MEMBER));
    };
    let campaign = state
        .db
        .campaign(id)
        .await
        .map_err(|e| AppError::from_db(e, NOT_A_MEMBER))?;
    Ok((campaign, status))
}

async fn my_campaigns(
    State(state): State<AppState>,
    Player(player): Player,
) -> ApiResult<ApiJson<Vec<PlayerCampaignView>>> {
    let mut views = Vec::new();
    for joined in state.db.player_campaigns(player.id).await? {
        views.push(player_view(&state, joined.campaign, joined.status, false).await?);
    }
    Ok(ApiJson(views))
}

async fn my_campaign(
    State(state): State<AppState>,
    Player(player): Player,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<PlayerCampaignView>> {
    let (campaign, status) = joined_campaign(&state, &player, &id).await?;
    if status == MembershipStatus::Banned {
        return Err(AppError::Forbidden(BANNED));
    }
    state.db.touch_membership(campaign.id, player.id).await?;
    Ok(ApiJson(player_view(&state, campaign, status, true).await?))
}

/// Le joueur quitte la campagne (ou retire sa demande).
async fn leave_campaign(
    State(state): State<AppState>,
    Player(player): Player,
    Path(id): Path<String>,
    ApiJson(Empty {}): ApiJson<Empty>,
) -> ApiResult<StatusCode> {
    let (campaign, status) = joined_campaign(&state, &player, &id).await?;
    // Une exclusion ne s'efface pas en partant : seul le MJ peut la lever.
    if status == MembershipStatus::Banned {
        return Err(AppError::Forbidden(BANNED));
    }
    state.db.remove_member(campaign.id, player.id).await?;
    tracing::info!(campaign = %campaign.id, player = %player.id, "un joueur quitte la campagne");
    Ok(StatusCode::NO_CONTENT)
}
