//! Canal temps réel : avis de changement, notifications du MJ, droits.
//!
//! Le canal est un vrai WebSocket : le routeur est servi sur un port local,
//! les navigateurs de test font les modifications par l'API et prêtent leurs
//! cookies au client WebSocket.

mod common;

use std::net::SocketAddr;
use std::time::Duration;

use axum::http::StatusCode;
use common::{Browser, TestServer};
use futures_util::StreamExt;
use jdr_core::Campaign;
use jdr_server::HostPolicy;
use jdr_shared::{LiveMessage, Me, NotificationView};
use serde_json::json;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::header::COOKIE;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Routeur du serveur de test servi sur un port local.
struct Served {
    addr: SocketAddr,
    shutdown: tokio::sync::oneshot::Sender<()>,
    task: tokio::task::JoinHandle<()>,
}

impl Served {
    /// Arrête le service : la base peut ensuite se fermer et son dossier
    /// s'effacer. Les canaux doivent avoir été fermés avant.
    async fn stop(self) {
        let _ = self.shutdown.send(());
        tokio::time::timeout(Duration::from_secs(5), self.task)
            .await
            .expect("le service ne s'arrête pas")
            .unwrap();
    }
}

async fn serve(server: &TestServer) -> Served {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = jdr_server::router(server.state.clone(), HostPolicy::Any);
    let (shutdown, stopped) = tokio::sync::oneshot::channel();
    let task = tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async {
            let _ = stopped.await;
        })
        .await
        .unwrap();
    });
    Served {
        addr,
        shutdown,
        task,
    }
}

/// Ferme un canal et attend que le serveur l'ait lâché.
async fn close(mut socket: Socket) {
    let _ = socket.close(None).await;
    while let Ok(Some(_)) = tokio::time::timeout(Duration::from_secs(2), socket.next()).await {}
}

/// Ouvre le canal `path` avec les cookies de `browser`.
async fn connect(
    addr: SocketAddr,
    browser: &Browser,
    path: &str,
) -> Result<Socket, tokio_tungstenite::tungstenite::Error> {
    let mut request = format!("ws://{addr}{path}").into_client_request().unwrap();
    request
        .headers_mut()
        .insert(COOKIE, browser.cookie_header().parse().unwrap());
    tokio_tungstenite::connect_async(request)
        .await
        .map(|(socket, _)| socket)
}

/// Prochain message du serveur (les pings sont ignorés) ; `None` si le canal
/// se ferme.
async fn next(socket: &mut Socket) -> Option<LiveMessage> {
    loop {
        let message = tokio::time::timeout(Duration::from_secs(5), socket.next())
            .await
            .expect("aucun message du serveur en 5 s");
        match message {
            Some(Ok(Message::Text(text))) => return Some(serde_json::from_str(&text).unwrap()),
            Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return None,
            Some(Ok(_)) => continue,
        }
    }
}

/// Avis suivant qui n'est pas une arrivée ou un départ.
async fn next_change(socket: &mut Socket) -> Option<LiveMessage> {
    loop {
        match next(socket).await? {
            LiveMessage::Changed { topics, .. } if topics == ["presence"] => continue,
            other => return Some(other),
        }
    }
}

/// Rien d'autre n'arrive (hors présence) pendant un court instant.
async fn quiet(socket: &mut Socket) {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(300);
    loop {
        match tokio::time::timeout_at(deadline, socket.next()).await {
            Err(_) => return,
            Ok(Some(Ok(Message::Text(text)))) => {
                let message: LiveMessage = serde_json::from_str(&text).unwrap();
                assert!(
                    matches!(&message, LiveMessage::Changed { topics, .. } if *topics == ["presence"]),
                    "message inattendu : {message:?}"
                );
            }
            Ok(Some(Ok(_))) => {}
            Ok(other) => panic!("canal fermé : {other:?}"),
        }
    }
}

/// Une campagne en cours, et un joueur accepté.
async fn table(server: &TestServer) -> (Browser, Browser, Me, Campaign) {
    let gm = server.gm().await;
    let campaign = gm.create_campaign("La Marche grise").await;
    gm.put(
        &format!("/api/campaigns/{}", campaign.id),
        json!({ "name": "La Marche grise", "status": "active" }),
    )
    .await
    .expect(StatusCode::OK);
    let player = server.player("Bruno").await;
    player
        .post(
            "/api/join",
            json!({ "code": campaign.access_code.to_string() }),
        )
        .await
        .expect(StatusCode::OK);
    let me = player.me().await;
    let id = me.player.as_ref().unwrap().id;
    gm.put(
        &format!("/api/campaigns/{}/members/{id}", campaign.id),
        json!({ "status": "approved" }),
    )
    .await
    .expect(StatusCode::OK);
    (gm, player, me, campaign)
}

#[tokio::test(flavor = "multi_thread")]
async fn every_write_is_announced_to_everyone_at_the_table() {
    let server = TestServer::new().await;
    let served = serve(&server).await;
    let addr = served.addr;
    let (gm, player, _, campaign) = table(&server).await;
    let id = campaign.id;

    let mut gm_live = connect(addr, &gm, &format!("/api/campaigns/{id}/live"))
        .await
        .unwrap();
    let mut player_live = connect(addr, &player, &format!("/api/player/campaigns/{id}/live"))
        .await
        .unwrap();
    assert_eq!(next(&mut gm_live).await, Some(LiveMessage::Hello));
    assert_eq!(next(&mut player_live).await, Some(LiveMessage::Hello));

    // Le MJ écrit au journal.
    gm.post(
        &format!("/api/campaigns/{id}/journal"),
        json!({ "category": "note", "title": "Arrivée au village" }),
    )
    .await
    .expect(StatusCode::CREATED);
    let expected = LiveMessage::Changed {
        topics: vec!["journal".into()],
        by_gm: true,
    };
    assert_eq!(next_change(&mut gm_live).await, Some(expected.clone()));
    assert_eq!(next_change(&mut player_live).await, Some(expected));

    // Une écriture refusée n'est pas annoncée ; une lecture non plus.
    gm.post(&format!("/api/campaigns/{id}/journal"), json!({}))
        .await;
    gm.get(&format!("/api/campaigns/{id}/journal")).await;
    quiet(&mut player_live).await;

    // Le joueur lance un dé : le MJ le sait, marqué « joueur ».
    player
        .post(
            &format!("/api/player/campaigns/{id}/rolls"),
            json!({ "expression": "1d20" }),
        )
        .await
        .expect(StatusCode::CREATED);
    let rolled = Some(LiveMessage::Changed {
        topics: vec!["rolls".into()],
        by_gm: false,
    });
    assert_eq!(next_change(&mut gm_live).await, rolled);
    assert_eq!(next_change(&mut player_live).await, rolled);

    // Une autre campagne du MJ ne fait aucun bruit sur ce canal.
    let other = gm.create_campaign("Ailleurs").await;
    gm.post(
        &format!("/api/campaigns/{}/journal", other.id),
        json!({ "category": "note", "title": "Rien" }),
    )
    .await
    .expect(StatusCode::CREATED);
    quiet(&mut player_live).await;

    close(gm_live).await;
    close(player_live).await;
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn notifications_reach_only_their_recipients() {
    let server = TestServer::new().await;
    let served = serve(&server).await;
    let addr = served.addr;
    let (gm, bruno, bruno_me, campaign) = table(&server).await;
    let id = campaign.id;
    // Une seconde joueuse.
    let clara = server.player("Clara").await;
    clara
        .post(
            "/api/join",
            json!({ "code": campaign.access_code.to_string() }),
        )
        .await
        .expect(StatusCode::OK);
    let clara_id = clara.me().await.player.unwrap().id;
    gm.put(
        &format!("/api/campaigns/{id}/members/{clara_id}"),
        json!({ "status": "approved" }),
    )
    .await
    .expect(StatusCode::OK);

    let mut bruno_live = connect(addr, &bruno, &format!("/api/player/campaigns/{id}/live"))
        .await
        .unwrap();
    let mut clara_live = connect(addr, &clara, &format!("/api/player/campaigns/{id}/live"))
        .await
        .unwrap();
    next(&mut bruno_live).await;
    next(&mut clara_live).await;

    // À toute la table.
    let sent: NotificationView = gm
        .post(
            &format!("/api/campaigns/{id}/notifications"),
            json!({ "text": "  Vous entendez   des pas. " }),
        )
        .await
        .expect(StatusCode::CREATED)
        .json();
    assert_eq!(sent.text, "Vous entendez des pas.");
    for socket in [&mut bruno_live, &mut clara_live] {
        assert_eq!(
            next_change(socket).await,
            Some(LiveMessage::Notification(sent.clone()))
        );
        // Puis l'avis du changement lui-même.
        assert!(matches!(
            next_change(socket).await,
            Some(LiveMessage::Changed { topics, .. }) if topics == ["notifications"]
        ));
    }

    // À Bruno seul : Clara n'en sait rien, ni par le canal ni par l'API.
    let bruno_id = bruno_me.player.unwrap().id;
    let whisper: NotificationView = gm
        .post(
            &format!("/api/campaigns/{id}/notifications"),
            json!({ "text": "Une lettre glisse sous ta porte.", "recipient": bruno_id }),
        )
        .await
        .expect(StatusCode::CREATED)
        .json();
    assert_eq!(whisper.recipient_name.as_deref(), Some("Bruno"));
    assert_eq!(
        next_change(&mut bruno_live).await,
        Some(LiveMessage::Notification(whisper.clone()))
    );
    assert!(matches!(
        next_change(&mut clara_live).await,
        Some(LiveMessage::Changed { .. })
    ));
    quiet(&mut clara_live).await;

    let read = |browser: Browser| async move {
        browser
            .get(&format!("/api/player/campaigns/{id}/notifications"))
            .await
            .expect(StatusCode::OK)
            .json::<Vec<NotificationView>>()
    };
    assert_eq!(read(bruno.clone()).await, [whisper.clone(), sent.clone()]);
    assert_eq!(read(clara.clone()).await, std::slice::from_ref(&sent));
    let all: Vec<NotificationView> = gm
        .get(&format!("/api/campaigns/{id}/notifications"))
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(all, [whisper, sent]);

    // Pas de message vide, ni à un inconnu.
    gm.post(
        &format!("/api/campaigns/{id}/notifications"),
        json!({ "text": "   " }),
    )
    .await
    .expect(StatusCode::UNPROCESSABLE_ENTITY);
    gm.post(
        &format!("/api/campaigns/{id}/notifications"),
        json!({ "text": "Psst", "recipient": gm.me().await.gm.unwrap().id }),
    )
    .await
    .expect(StatusCode::UNPROCESSABLE_ENTITY);
    // Un joueur n'envoie pas de notification.
    bruno
        .post(
            &format!("/api/campaigns/{id}/notifications"),
            json!({ "text": "Je triche" }),
        )
        .await;
    assert_eq!(read(clara).await.len(), 1);

    close(bruno_live).await;
    close(clara_live).await;
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_admitted_people_follow_a_campaign() {
    let server = TestServer::new().await;
    let served = serve(&server).await;
    let addr = served.addr;
    let (gm, bruno, bruno_me, campaign) = table(&server).await;
    let id = campaign.id;

    // Sans session, avant d'être accepté, ou sur la route du MJ : refusé.
    let stranger = server.lan_browser();
    assert!(
        connect(addr, &stranger, &format!("/api/player/campaigns/{id}/live"))
            .await
            .is_err()
    );
    let newcomer = server.player("Dora").await;
    newcomer
        .post(
            "/api/join",
            json!({ "code": campaign.access_code.to_string() }),
        )
        .await
        .expect(StatusCode::OK);
    assert!(
        connect(addr, &newcomer, &format!("/api/player/campaigns/{id}/live"))
            .await
            .is_err()
    );
    assert!(
        connect(addr, &bruno, &format!("/api/campaigns/{id}/live"))
            .await
            .is_err()
    );

    // Le MJ voit qui est là.
    let mut bruno_live = connect(addr, &bruno, &format!("/api/player/campaigns/{id}/live"))
        .await
        .unwrap();
    next(&mut bruno_live).await;
    let bruno_id = bruno_me.player.unwrap().id;
    let online: Vec<jdr_core::UserId> = gm
        .get(&format!("/api/campaigns/{id}/presence"))
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(online, [bruno_id]);

    // Exclu, Bruno perd son canal aussitôt, avec la raison.
    gm.put(
        &format!("/api/campaigns/{id}/members/{bruno_id}"),
        json!({ "status": "banned" }),
    )
    .await
    .expect(StatusCode::OK);
    assert_eq!(
        next_change(&mut bruno_live).await,
        Some(LiveMessage::Closed {
            reason: "Vous n'avez plus accès à cette campagne.".into()
        })
    );
    assert_eq!(next(&mut bruno_live).await, None);
    // Et sa présence s'efface.
    for _ in 0..50 {
        let online: Vec<jdr_core::UserId> = gm
            .get(&format!("/api/campaigns/{id}/presence"))
            .await
            .json();
        if online.is_empty() {
            served.stop().await;
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("Bruno est resté présent après son exclusion");
}
