//! Synchronisation en temps réel, côté interface.
//!
//! Une page de campagne (MJ ou joueur) ouvre le canal de la campagne
//! ([`provide_live`]) ; chaque écran déclare ce qu'il affiche
//! ([`refresh_on`]) et se relit dès que le serveur annonce un changement de
//! cette partie. Le canal coupé, les écrans reviennent à une relecture
//! régulière, et tout est relu à la reconnexion.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use jdr_shared::{LiveMessage, NotificationView};
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{CloseEvent, MessageEvent, WebSocket};

use crate::api::REFRESH_EVERY;

/// Relecture de sécurité quand le canal est ouvert, au cas où un avis se
/// serait perdu.
const SAFETY_REFRESH_TICKS: u32 = 12;
/// Attente avant de retenter une connexion, doublée à chaque échec.
const RETRY_FIRST_MS: i32 = 1_000;
const RETRY_MAX_MS: i32 = 30_000;
/// Notifications gardées à l'écran.
const NOTIFICATIONS_SHOWN: usize = 5;

/// Un avis reçu : quelles parties relire.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Event {
    /// Compteur, pour que deux avis identiques se suivent quand même.
    serial: u64,
    /// `None` : tout relire (connexion, avis manqués).
    topics: Option<Vec<String>>,
}

/// Canal temps réel de la campagne affichée.
#[derive(Debug, Clone, Copy)]
pub struct Live {
    event: RwSignal<Event>,
    /// Le canal est ouvert.
    pub connected: RwSignal<bool>,
    /// Notifications reçues pendant que la page est ouverte, la plus récente
    /// d'abord.
    pub notifications: RwSignal<Vec<NotificationView>>,
    /// Le serveur a fermé le canal pour de bon (accès retiré…).
    pub closed: RwSignal<Option<String>>,
}

impl Live {
    fn receive(&self, message: LiveMessage) {
        let topics = match message {
            LiveMessage::Hello => {
                self.connected.try_set(true);
                None
            }
            LiveMessage::Changed { topics, .. } => Some(topics),
            LiveMessage::Notification(notification) => {
                self.notifications.try_update(|list| {
                    list.insert(0, notification);
                    list.truncate(NOTIFICATIONS_SHOWN);
                });
                Some(vec!["notifications".to_owned()])
            }
            LiveMessage::Closed { reason } => {
                self.closed.try_set(Some(reason));
                None
            }
        };
        self.event.try_update(|event| {
            event.serial += 1;
            event.topics = topics;
        });
    }
}

/// Connexion en cours et de quoi la relancer.
#[derive(Default)]
struct Connection {
    socket: Option<WebSocket>,
    /// Fonctions appelées par le navigateur, gardées en vie avec la
    /// connexion.
    handlers: Vec<Box<dyn std::any::Any>>,
    retry: Option<TimeoutHandle>,
    delay: i32,
    stopped: bool,
}

impl Connection {
    fn close(&mut self) {
        if let Some(retry) = self.retry.take() {
            retry.clear();
        }
        if let Some(socket) = self.socket.take() {
            socket.set_onmessage(None);
            socket.set_onclose(None);
            let _ = socket.close();
        }
        self.handlers.clear();
    }
}

/// Adresse WebSocket d'un chemin de l'API, sur le serveur de la page.
fn socket_url(path: &str) -> Option<String> {
    let location = window().location();
    let scheme = if location.protocol().ok()? == "https:" {
        "wss"
    } else {
        "ws"
    };
    Some(format!("{scheme}://{}{path}", location.host().ok()?))
}

fn open(shared: &Rc<RefCell<Connection>>, path: &str, live: Live) {
    let mut connection = shared.borrow_mut();
    if connection.stopped {
        return;
    }
    connection.close();
    let socket = socket_url(path).and_then(|url| WebSocket::new(&url).ok());
    let Some(socket) = socket else {
        drop(connection);
        retry(shared, path, live);
        return;
    };
    let on_message = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
        if let Some(text) = event.data().as_string()
            && let Ok(message) = serde_json::from_str::<LiveMessage>(&text)
        {
            live.receive(message);
        }
    });
    let on_close = {
        let shared = Rc::downgrade(shared);
        let path = path.to_owned();
        Closure::<dyn FnMut(CloseEvent)>::new(move |_: CloseEvent| {
            live.connected.try_set(false);
            if let Some(shared) = shared.upgrade() {
                shared.borrow_mut().socket = None;
                // Fermé par le serveur pour de bon : on ne retente pas.
                if live.closed.try_with_untracked(Option::is_some) != Some(true) {
                    retry(&shared, &path, live);
                }
            }
        })
    };
    socket.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    socket.set_onclose(Some(on_close.as_ref().unchecked_ref()));
    connection.handlers = vec![Box::new(on_message), Box::new(on_close)];
    connection.socket = Some(socket);
}

fn retry(shared: &Rc<RefCell<Connection>>, path: &str, live: Live) {
    let mut connection = shared.borrow_mut();
    if connection.stopped {
        return;
    }
    let delay = connection.delay.clamp(RETRY_FIRST_MS, RETRY_MAX_MS);
    connection.delay = (delay * 2).min(RETRY_MAX_MS);
    let weak = Rc::downgrade(shared);
    let path = path.to_owned();
    connection.retry = set_timeout_with_handle(
        move || {
            if let Some(shared) = weak.upgrade() {
                shared.borrow_mut().retry = None;
                open(&shared, &path, live);
            }
        },
        Duration::from_millis(delay as u64),
    )
    .ok();
}

/// Ouvre le canal temps réel désigné par `path` (une route `…/live`), le
/// suit quand il change, et le met à disposition des écrans de la page.
pub fn provide_live(path: Signal<Option<String>>) -> Live {
    let live = Live {
        event: RwSignal::new(Event {
            serial: 0,
            topics: None,
        }),
        connected: RwSignal::new(false),
        notifications: RwSignal::new(vec![]),
        closed: RwSignal::new(None),
    };
    provide_context(live);
    let current = StoredValue::new_local(Rc::new(RefCell::new(Connection::default())));
    Effect::new(move |_| {
        let shared = current.get_value();
        match path.get() {
            Some(path) => {
                live.closed.set(None);
                live.notifications.set(vec![]);
                shared.borrow_mut().delay = RETRY_FIRST_MS;
                open(&shared, &path, live);
            }
            None => shared.borrow_mut().close(),
        }
    });
    on_cleanup(move || {
        current.try_with_value(|shared| {
            let mut connection = shared.borrow_mut();
            connection.stopped = true;
            connection.close();
        });
    });
    // Une connexion réussie remet le délai de reconnexion à zéro.
    let reset = current;
    Effect::new(move |_| {
        if live.connected.get() {
            reset.get_value().borrow_mut().delay = RETRY_FIRST_MS;
        }
    });
    live
}

/// Le canal temps réel de la page, s'il y en a un.
pub fn use_live() -> Option<Live> {
    use_context::<Live>()
}

/// Ce qu'un écran affiche, pour savoir quand le relire.
#[derive(Debug, Clone, Copy)]
pub enum Topics {
    /// Seulement ces parties de la campagne.
    Only(&'static [&'static str]),
    /// Tout, sauf ces parties.
    AllBut(&'static [&'static str]),
}

impl Topics {
    fn concern(self, changed: &[String]) -> bool {
        changed.iter().any(|topic| match self {
            Self::Only(list) => list.contains(&topic.as_str()),
            Self::AllBut(list) => !list.contains(&topic.as_str()),
        })
    }
}

/// Relit l'écran (`load`) quand ce qu'il affiche change : aussitôt sur avis
/// du serveur, régulièrement quand le canal est coupé ou absent.
pub fn refresh_on(topics: Topics, load: impl Fn() + Clone + 'static) {
    refresh_every(topics, REFRESH_EVERY, load);
}

/// Comme [`refresh_on`], avec un intervalle de relecture propre à l'écran
/// quand le canal est coupé.
pub fn refresh_every(topics: Topics, every: Duration, load: impl Fn() + Clone + 'static) {
    let live = use_live();
    if let Some(live) = live {
        let on_event = load.clone();
        Effect::watch(
            move || live.event.get(),
            move |event, _, _| {
                if event.serial == 0 {
                    return;
                }
                let concerned = match &event.topics {
                    None => true,
                    Some(changed) => topics.concern(changed),
                };
                if concerned {
                    on_event();
                }
            },
            false,
        );
    }
    let ticks = Cell::new(0u32);
    let tick = move || {
        let connected = live
            .and_then(|live| live.connected.try_get_untracked())
            .unwrap_or(false);
        if connected {
            // Canal ouvert : une relecture de loin en loin suffit.
            let count = ticks.get() + 1;
            ticks.set(count % SAFETY_REFRESH_TICKS);
            if count < SAFETY_REFRESH_TICKS {
                return;
            }
        }
        load();
    };
    if let Ok(handle) = set_interval_with_handle(tick, every) {
        on_cleanup(move || handle.clear());
    }
}
