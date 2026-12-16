//! Synchronisation en temps réel.
//!
//! Chaque modification réussie d'une campagne, quelle que soit la route qui
//! l'a faite, est annoncée sur le canal de la campagne (intergiciel
//! [`announce_changes`]). L'avis ne porte que le nom de la partie modifiée
//! (`characters`, `maps`…) : chaque interface connectée relit ce qui la
//! concerne par l'API, avec ses propres droits. Rien de secret ne transite
//! donc par le canal, et un joueur ne peut pas y apprendre ce que l'API lui
//! cache.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::extract::{Request, State};
use axum::http::Method;
use axum::middleware::Next;
use axum::response::Response;
use jdr_core::{CampaignId, UserId};
use jdr_shared::NotificationView;
use tokio::sync::broadcast;

use crate::AppState;

/// Avis gardés en attente pour une interface lente ; au-delà, elle relit
/// tout.
const CHANNEL_CAPACITY: usize = 256;

/// Ce qui circule sur le canal d'une campagne.
#[derive(Debug, Clone)]
pub(crate) enum Signal {
    Changed {
        topics: Vec<String>,
        by_gm: bool,
    },
    Notification {
        /// `None` : toute la table.
        recipient: Option<UserId>,
        view: NotificationView,
    },
}

/// Canaux des campagnes suivies par au moins une interface, et qui y est
/// connecté.
#[derive(Debug, Default)]
pub struct Hub {
    channels: Mutex<HashMap<CampaignId, broadcast::Sender<Signal>>>,
    /// Nombre de canaux ouverts par personne (plusieurs onglets, appareils).
    presence: Mutex<HashMap<CampaignId, HashMap<UserId, usize>>>,
}

/// Présence d'une personne sur le canal d'une campagne, tant que la valeur
/// vit. Les arrivées et départs sont annoncés sous le nom `presence`.
#[derive(Debug)]
pub(crate) struct Presence {
    hub: Arc<Hub>,
    campaign: CampaignId,
    user: UserId,
}

impl Drop for Presence {
    fn drop(&mut self) {
        let gone = {
            let mut presence = self.hub.presence.lock().expect("présence");
            let Some(users) = presence.get_mut(&self.campaign) else {
                return;
            };
            let gone = match users.get_mut(&self.user) {
                Some(count) if *count > 1 => {
                    *count -= 1;
                    false
                }
                Some(_) => {
                    users.remove(&self.user);
                    true
                }
                None => false,
            };
            if users.is_empty() {
                presence.remove(&self.campaign);
            }
            gone
        };
        if gone {
            self.hub.changed(self.campaign, "presence");
        }
    }
}

impl Hub {
    /// Annonce `signal` aux interfaces qui suivent la campagne.
    pub(crate) fn publish(&self, campaign: CampaignId, signal: Signal) {
        let mut channels = self.channels.lock().expect("canaux temps réel");
        if let Some(sender) = channels.get(&campaign)
            && sender.send(signal).is_err()
        {
            // Plus personne n'écoute.
            channels.remove(&campaign);
        }
    }

    /// Annonce qu'une partie de la campagne a changé, hors d'une requête
    /// (simulation automatique…).
    pub(crate) fn changed(&self, campaign: CampaignId, topic: &str) {
        self.publish(
            campaign,
            Signal::Changed {
                topics: vec![topic.to_owned()],
                by_gm: true,
            },
        );
    }

    /// Inscrit la présence de `user` sur le canal de la campagne.
    pub(crate) fn arrive(self: &Arc<Self>, campaign: CampaignId, user: UserId) -> Presence {
        let first = {
            let mut presence = self.presence.lock().expect("présence");
            let count = presence
                .entry(campaign)
                .or_default()
                .entry(user)
                .or_insert(0);
            *count += 1;
            *count == 1
        };
        if first {
            self.changed(campaign, "presence");
        }
        Presence {
            hub: self.clone(),
            campaign,
            user,
        }
    }

    /// Personnes connectées au canal de la campagne.
    pub fn online(&self, campaign: CampaignId) -> Vec<UserId> {
        self.presence
            .lock()
            .expect("présence")
            .get(&campaign)
            .map(|users| users.keys().copied().collect())
            .unwrap_or_default()
    }

    pub(crate) fn subscribe(&self, campaign: CampaignId) -> broadcast::Receiver<Signal> {
        self.channels
            .lock()
            .expect("canaux temps réel")
            .entry(campaign)
            .or_insert_with(|| broadcast::channel(CHANNEL_CAPACITY).0)
            .subscribe()
    }
}

/// Parties de campagne modifiées par une requête d'écriture : campagne,
/// parties, et si c'est une route du MJ.
fn target_of(method: &Method, path: &str) -> Option<(CampaignId, Vec<String>, bool)> {
    if !matches!(
        *method,
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    ) {
        return None;
    }
    let rest = path.strip_prefix("/api/")?;
    let (rest, by_gm) = match rest.strip_prefix("player/campaigns/") {
        Some(rest) => (rest, false),
        None => (rest.strip_prefix("campaigns/")?, true),
    };
    let mut segments = rest.split('/');
    let campaign: CampaignId = segments.next()?.parse().ok()?;
    let topic = match segments.next() {
        None | Some("") => "campaign",
        Some(topic) => topic,
    };
    let valid = topic.len() <= 32
        && topic
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !valid {
        return None;
    }
    let mut topics = vec![topic.to_owned()];
    // Lancer un sort lance aussi ses dés.
    if path.ends_with("/cast") {
        topics.push("rolls".to_owned());
    }
    // Une affaire change aussi la bourse et le sac des personnages.
    if topic == "market" {
        topics.push("characters".to_owned());
    }
    Some((campaign, topics, by_gm))
}

/// Intergiciel : annonce chaque écriture réussie sur une campagne.
pub(crate) async fn announce_changes(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let target = target_of(request.method(), request.uri().path());
    let response = next.run(request).await;
    if let Some((campaign, topics, by_gm)) = target
        && response.status().is_success()
    {
        state
            .live
            .publish(campaign, Signal::Changed { topics, by_gm });
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_name_the_part_of_the_campaign_they_change() {
        let id = CampaignId::new();
        assert_eq!(
            target_of(&Method::PUT, &format!("/api/campaigns/{id}/characters/x")),
            Some((id, vec!["characters".to_owned()], true))
        );
        assert_eq!(
            target_of(&Method::POST, &format!("/api/player/campaigns/{id}/rolls")),
            Some((id, vec!["rolls".to_owned()], false))
        );
        assert_eq!(
            target_of(
                &Method::POST,
                &format!("/api/player/campaigns/{id}/market/stalls/x/buy")
            ),
            Some((
                id,
                vec!["market".to_owned(), "characters".to_owned()],
                false
            ))
        );
        assert_eq!(
            target_of(&Method::PUT, &format!("/api/campaigns/{id}")),
            Some((id, vec!["campaign".to_owned()], true))
        );
        assert_eq!(
            target_of(
                &Method::POST,
                &format!("/api/player/campaigns/{id}/characters/c/spells/s/cast")
            ),
            Some((id, vec!["characters".to_owned(), "rolls".to_owned()], false))
        );
        // Lectures, campagnes inconnues, chemins étrangers : rien.
        assert_eq!(
            target_of(&Method::GET, &format!("/api/campaigns/{id}/maps")),
            None
        );
        assert_eq!(target_of(&Method::POST, "/api/campaigns"), None);
        assert_eq!(target_of(&Method::POST, "/api/campaigns/abc/maps"), None);
        assert_eq!(target_of(&Method::POST, "/api/join"), None);
        assert_eq!(
            target_of(&Method::POST, &format!("/api/campaigns/{id}/<script>")),
            None
        );
    }

    #[tokio::test]
    async fn only_followed_campaigns_get_signals() {
        let hub = Hub::default();
        let (a, b) = (CampaignId::new(), CampaignId::new());
        let mut followed = hub.subscribe(a);
        hub.changed(a, "maps");
        hub.changed(b, "maps");
        match followed.recv().await.unwrap() {
            Signal::Changed { topics, .. } => assert_eq!(topics, ["maps"]),
            other => panic!("{other:?}"),
        }
        assert!(followed.try_recv().is_err());
        // Le canal d'une campagne que plus personne ne suit disparaît.
        drop(followed);
        hub.changed(a, "maps");
        assert!(hub.channels.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn presence_counts_every_open_channel() {
        let hub = Arc::new(Hub::default());
        let campaign = CampaignId::new();
        let user = UserId::new();
        let mut signals = hub.subscribe(campaign);
        let first = hub.arrive(campaign, user);
        let second = hub.arrive(campaign, user);
        assert_eq!(hub.online(campaign), [user]);
        // Une seule arrivée annoncée pour deux onglets.
        assert!(matches!(signals.try_recv(), Ok(Signal::Changed { .. })));
        assert!(signals.try_recv().is_err());
        drop(first);
        assert_eq!(hub.online(campaign), [user]);
        assert!(signals.try_recv().is_err());
        drop(second);
        assert!(hub.online(campaign).is_empty());
        assert!(matches!(signals.try_recv(), Ok(Signal::Changed { .. })));
    }
}
