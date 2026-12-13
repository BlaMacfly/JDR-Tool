//! Accès d'un joueur à une campagne par son code.

use std::net::SocketAddr;

use axum::Router;
use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::routing::post;
use jdr_core::{AccessCode, Campaign, ChangeAction, MembershipStatus, Role};
use jdr_db::NewChange;
use jdr_shared::{CampaignPublicSummary, JoinLookupRequest, PlayerCampaignView};

use super::player::player_view;
use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::{Player, identity, peer_ip};
use crate::error::AppError;

const UNKNOWN_CODE: &str = "Aucune campagne ne correspond à ce code.";
const BANNED: &str = "Le maître du jeu vous a retiré l'accès à cette campagne.";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/join/lookup", post(join_lookup))
        .route("/join", post(join))
}

/// Campagne désignée par un code d'accès. Les codes inconnus sont comptés par
/// adresse : au-delà du quota, la recherche est suspendue un moment.
async fn campaign_for_code(state: &AppState, peer: SocketAddr, raw: &str) -> ApiResult<Campaign> {
    let code = AccessCode::parse(raw).map_err(|e| AppError::BadRequest(e.to_string()))?;
    let ip = peer_ip(peer);
    state.limits.code_failures.take(ip)?;
    match state.db.campaign_by_access_code(&code).await {
        Ok(campaign) => {
            state.limits.code_failures.refund(ip);
            Ok(campaign)
        }
        Err(jdr_db::DbError::NotFound) => Err(AppError::NotFound(UNKNOWN_CODE)),
        Err(other) => {
            state.limits.code_failures.refund(ip);
            Err(other.into())
        }
    }
}

/// Un joueur soumet un code d'accès ; on lui indique quelle campagne il désigne,
/// sans rien révéler d'autre que sa présentation publique.
async fn join_lookup(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    ApiJson(request): ApiJson<JoinLookupRequest>,
) -> ApiResult<ApiJson<CampaignPublicSummary>> {
    let campaign = campaign_for_code(&state, peer, &request.code).await?;
    let gm = state.db.campaign_gm(campaign.id).await?;
    let membership = match identity(&state, &headers, Role::Player).await? {
        Some(player) => state.db.membership(campaign.id, player.id).await?,
        None => None,
    };

    Ok(ApiJson(CampaignPublicSummary {
        name: campaign.name,
        universe: campaign.universe,
        status: campaign.status,
        public_description: campaign.public_description,
        gm_name: gm.display_name,
        join_policy: campaign.access.join_policy,
        membership,
    }))
}

/// Le joueur demande à rejoindre la campagne désignée par le code.
///
/// Selon les règles fixées par le MJ, il entre directement ou attend son
/// accord. Redemander ne change rien à une demande en cours ni à une place
/// acquise ; seul un refus peut être suivi d'une nouvelle demande.
async fn join(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Player(player): Player,
    ApiJson(request): ApiJson<JoinLookupRequest>,
) -> ApiResult<ApiJson<PlayerCampaignView>> {
    let campaign = campaign_for_code(&state, peer, &request.code).await?;

    let status = match state.db.membership(campaign.id, player.id).await? {
        Some(MembershipStatus::Banned) => return Err(AppError::Forbidden(BANNED)),
        Some(status @ (MembershipStatus::Approved | MembershipStatus::Pending)) => status,
        None | Some(MembershipStatus::Refused) => {
            if !campaign.status.accepts_players() {
                return Err(AppError::Forbidden(
                    "Cette campagne n'accueille pas de joueurs pour le moment : \
                     votre MJ doit d'abord la passer « En cours ».",
                ));
            }
            let Some(initial) = campaign.access.join_policy.new_request_status() else {
                return Err(AppError::Forbidden(
                    "Cette campagne n'accepte plus de nouveaux joueurs.",
                ));
            };
            let status = state
                .db
                .request_membership(campaign.id, player.id, initial)
                .await?;
            tracing::info!(
                campaign = %campaign.id,
                player = %player.id,
                status = status.as_str(),
                "demande d'accès à une campagne"
            );
            let action = if status == MembershipStatus::Approved {
                ChangeAction::MemberJoined
            } else {
                ChangeAction::MemberRequested
            };
            state
                .record(NewChange::in_campaign(
                    campaign.id,
                    &player,
                    action,
                    &player.display_name,
                ))
                .await;
            // Le MJ voit la demande ou l'arrivée sans attendre.
            state.live.changed(campaign.id, "members");
            status
        }
    };
    if status == MembershipStatus::Banned {
        return Err(AppError::Forbidden(BANNED));
    }

    Ok(ApiJson(
        player_view(&state, campaign, &player, status, true).await?,
    ))
}
