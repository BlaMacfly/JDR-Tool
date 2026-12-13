//! Canal temps réel d'une campagne (WebSocket) et notifications du MJ.
//!
//! Le canal n'envoie que des avis (voir [`crate::realtime`]) : l'interface
//! relit ensuite par l'API ce qui a changé. Les droits sont vérifiés à
//! l'ouverture, puis de nouveau à intervalles réguliers et dès que les
//! membres de la campagne changent : un joueur exclu ou déconnecté perd son
//! canal.

use std::time::Duration;

use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::get;
use futures_util::{SinkExt, StreamExt};
use jdr_core::{CampaignId, MembershipStatus, NotificationDraft, Role, User, UserId};
use jdr_shared::{LiveMessage, NotificationView};
use tokio::sync::broadcast::error::RecvError;

use super::campaigns::owned_campaign;
use super::player::approved_campaign;
use super::{ApiJson, ApiResult};
use crate::AppState;
use crate::auth::{Gm, Player, identity};
use crate::error::{AppError, field_error};
use crate::realtime::Signal;

/// Les droits sont revérifiés à cet intervalle.
const RECHECK_EVERY: Duration = Duration::from_secs(30);
/// Un ping régulier garde la connexion ouverte à travers les relais.
const PING_EVERY: Duration = Duration::from_secs(25);
/// Notifications renvoyées par une lecture.
const NOTIFICATIONS_SHOWN: u32 = 50;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/campaigns/{id}/live", get(gm_live))
        .route("/player/campaigns/{id}/live", get(player_live))
        .route(
            "/campaigns/{id}/notifications",
            get(gm_notifications).post(send_notification),
        )
        .route(
            "/player/campaigns/{id}/notifications",
            get(player_notifications),
        )
        .route("/campaigns/{id}/presence", get(presence))
}

/// Qui est connecté en ce moment (MJ compris).
async fn presence(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<Vec<UserId>>> {
    let campaign = owned_campaign(&state, &gm, &id).await?;
    Ok(ApiJson(state.live.online(campaign)))
}

/// Qui suit le canal.
#[derive(Debug, Clone, Copy)]
struct Viewer {
    user: UserId,
    role: Role,
}

async fn gm_live(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> ApiResult<Response> {
    let campaign = owned_campaign(&state, &gm, &id).await?;
    let viewer = Viewer {
        user: gm.id,
        role: Role::Gm,
    };
    Ok(limited(upgrade).on_upgrade(move |socket| serve(socket, state, campaign, viewer, headers)))
}

async fn player_live(
    State(state): State<AppState>,
    Player(player): Player,
    Path(id): Path<String>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> ApiResult<Response> {
    let campaign = approved_campaign(&state, &player, &id).await?.id;
    let viewer = Viewer {
        user: player.id,
        role: Role::Player,
    };
    Ok(limited(upgrade).on_upgrade(move |socket| serve(socket, state, campaign, viewer, headers)))
}

/// Les droits de `viewer` tiennent-ils toujours ? Sinon, la raison.
async fn still_allowed(
    state: &AppState,
    campaign: CampaignId,
    viewer: Viewer,
    headers: &HeaderMap,
) -> Result<(), String> {
    let ended = || "Votre session a pris fin : reconnectez-vous.".to_owned();
    match identity(state, headers, viewer.role).await {
        Ok(Some(user)) if user.id == viewer.user => {}
        Ok(_) => return Err(ended()),
        // Base momentanément indisponible : on ne coupe pas pour si peu.
        Err(_) => return Ok(()),
    }
    let allowed = match viewer.role {
        Role::Gm => state.db.is_campaign_gm(campaign, viewer.user).await,
        Role::Player => state
            .db
            .membership(campaign, viewer.user)
            .await
            .map(|status| status == Some(MembershipStatus::Approved)),
    };
    match allowed {
        Ok(false) => Err("Vous n'avez plus accès à cette campagne.".to_owned()),
        _ => Ok(()),
    }
}

async fn serve(
    socket: WebSocket,
    state: AppState,
    campaign: CampaignId,
    viewer: Viewer,
    headers: HeaderMap,
) {
    let mut signals = state.live.subscribe(campaign);
    let _presence = state.live.arrive(campaign, viewer.user);
    let (mut out, mut incoming) = socket.split();
    let mut recheck = tokio::time::interval(RECHECK_EVERY);
    let mut ping = tokio::time::interval(PING_EVERY);
    // Le premier coup des deux horloges est immédiat.
    recheck.tick().await;
    ping.tick().await;
    if send(&mut out, &LiveMessage::Hello).await.is_err() {
        return;
    }
    loop {
        let message = tokio::select! {
            signal = signals.recv() => match signal {
                Ok(Signal::Changed { topics, by_gm }) => {
                    if topics.iter().any(|topic| matches!(topic.as_str(), "members" | "campaign" | "leave"))
                        && let Err(reason) = still_allowed(&state, campaign, viewer, &headers).await
                    {
                        let _ = send(&mut out, &LiveMessage::Closed { reason }).await;
                        break;
                    }
                    LiveMessage::Changed { topics, by_gm }
                }
                Ok(Signal::Notification { recipient, view }) => {
                    let for_me = viewer.role == Role::Player
                        && recipient.is_none_or(|recipient| recipient == viewer.user);
                    if !for_me {
                        continue;
                    }
                    LiveMessage::Notification(view)
                }
                // Trop d'avis manqués : tout relire.
                Err(RecvError::Lagged(_)) => LiveMessage::Hello,
                Err(RecvError::Closed) => break,
            },
            incoming = incoming.next() => match incoming {
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                // Le client n'envoie rien d'utile : réponses aux pings.
                Some(Ok(_)) => continue,
            },
            _ = recheck.tick() => match still_allowed(&state, campaign, viewer, &headers).await {
                Ok(()) => continue,
                Err(reason) => {
                    let _ = send(&mut out, &LiveMessage::Closed { reason }).await;
                    break;
                }
            },
            _ = ping.tick() => {
                if out.send(Message::Ping(Default::default())).await.is_err() {
                    break;
                }
                continue;
            }
        };
        if send(&mut out, &message).await.is_err() {
            break;
        }
    }
    let _ = out.close().await;
}

async fn send<S>(out: &mut S, message: &LiveMessage) -> Result<(), ()>
where
    S: futures_util::Sink<Message> + Unpin,
{
    let text = serde_json::to_string(message).map_err(|_| ())?;
    out.send(Message::Text(text.into())).await.map_err(|_| ())
}

// --- Notifications ---

async fn send_notification(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
    ApiJson(draft): ApiJson<NotificationDraft>,
) -> ApiResult<(StatusCode, ApiJson<NotificationView>)> {
    let campaign = owned_campaign(&state, &gm, &id).await?;
    let draft = draft.normalized()?;
    let recipient: Option<User> = match draft.recipient {
        Some(user) => match state.db.member(campaign, user).await {
            Ok(member) if member.status == MembershipStatus::Approved => Some(member.user),
            _ => {
                return Err(field_error(
                    "recipient",
                    "Ce joueur ne fait pas partie de la table.",
                ));
            }
        },
        None => None,
    };
    let notification = state
        .db
        .add_notification(campaign, recipient.as_ref(), &draft.text)
        .await?;
    let recipient = notification.recipient;
    let view = NotificationView::from(notification);
    state.live.publish(
        campaign,
        Signal::Notification {
            recipient,
            view: view.clone(),
        },
    );
    Ok((StatusCode::CREATED, ApiJson(view)))
}

async fn gm_notifications(
    State(state): State<AppState>,
    Gm(gm): Gm,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<Vec<NotificationView>>> {
    let campaign = owned_campaign(&state, &gm, &id).await?;
    let list = state
        .db
        .notifications(campaign, None, NOTIFICATIONS_SHOWN)
        .await
        .map_err(AppError::from)?;
    Ok(ApiJson(
        list.into_iter().map(NotificationView::from).collect(),
    ))
}

async fn player_notifications(
    State(state): State<AppState>,
    Player(player): Player,
    Path(id): Path<String>,
) -> ApiResult<ApiJson<Vec<NotificationView>>> {
    let campaign = approved_campaign(&state, &player, &id).await?;
    let list = state
        .db
        .notifications(campaign.id, Some(player.id), NOTIFICATIONS_SHOWN)
        .await?;
    Ok(ApiJson(
        list.into_iter().map(NotificationView::from).collect(),
    ))
}

/// Le canal ne transporte que des annonces du serveur : ce que le navigateur
/// envoie (pings, fermeture) tient en quelques octets. Les valeurs par défaut
/// (64 Mio par message) laisseraient un client remplir la mémoire.
const LIVE_MESSAGE_MAX: usize = 4 * 1024;

fn limited(upgrade: WebSocketUpgrade) -> WebSocketUpgrade {
    upgrade
        .max_message_size(LIVE_MESSAGE_MAX)
        .max_frame_size(LIVE_MESSAGE_MAX)
}
