//! Musique d'ambiance de bout en bout : le MJ envoie ses musiques, en
//! diffuse une ; les joueurs acceptés la reçoivent avec la vue de la
//! campagne et en lisent le fichier, par plages comme un navigateur.

mod common;

use axum::http::{Method, StatusCode, header};
use common::{Browser, TestServer};
use jdr_core::{Ambiance, AudioFormat, Campaign, MusicId, MusicTrack};
use jdr_shared::{ApiError, PlayerCampaignView, routes};
use serde_json::json;

async fn join(server: &TestServer, campaign: &Campaign, name: &str) -> Browser {
    let player = server.player(name).await;
    player
        .post(
            "/api/join",
            json!({ "code": campaign.access_code.to_string() }),
        )
        .await
        .expect(StatusCode::OK);
    player
}

/// Une campagne « En cours », qui accueille des joueurs.
async fn campaign(gm: &Browser) -> Campaign {
    let campaign = gm.create_campaign("La Marche grise").await;
    gm.put(
        &format!("/api/campaigns/{}", campaign.id),
        json!({ "name": "La Marche grise", "status": "active" }),
    )
    .await
    .expect(StatusCode::OK);
    campaign
}

async fn view(player: &Browser, campaign: &Campaign) -> PlayerCampaignView {
    player
        .get(&routes::player_campaign(campaign.id))
        .await
        .expect(StatusCode::OK)
        .json()
}

/// Un « MP3 » : une étiquette ID3, puis des octets qui se suivent.
fn mp3(len: usize) -> Vec<u8> {
    let mut data = b"ID3\x04\x00".to_vec();
    data.extend((0..len.saturating_sub(5)).map(|i| (i % 251) as u8));
    data
}

async fn send_music(gm: &Browser, campaign: &Campaign, title: &str, data: Vec<u8>) -> MusicTrack {
    gm.request_raw(
        Method::POST,
        &format!(
            "{}?title={}",
            routes::campaign_music(campaign.id),
            title.replace(' ', "%20")
        ),
        Some("audio/mpeg"),
        data,
        &[],
    )
    .await
    .expect(StatusCode::OK)
    .json()
}

async fn play(gm: &Browser, campaign: &Campaign, music: Option<MusicId>) -> Option<Ambiance> {
    gm.put(
        &routes::campaign_ambiance(campaign.id),
        json!({ "music": music }),
    )
    .await
    .expect(StatusCode::OK)
    .json()
}

async fn open_campaign(server: &TestServer, gm: &Browser) -> (Campaign, Browser, Browser) {
    let campaign = campaign(gm).await;
    // Carole attend d'être acceptée ; Alice entre ensuite, la campagne
    // devenue ouverte.
    let carole = join(server, &campaign, "Carole").await;
    gm.put(
        &routes::campaign_access(campaign.id),
        json!({ "join_policy": "open", "players_see_party": false }),
    )
    .await
    .expect(StatusCode::OK);
    let alice = join(server, &campaign, "Alice").await;
    (campaign, alice, carole)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_game_master_plays_his_own_music_for_the_table() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let (campaign, alice, carole) = open_campaign(&server, &gm).await;

    let silent: Option<Ambiance> = gm
        .get(&routes::campaign_ambiance(campaign.id))
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(silent, None);
    assert_eq!(view(&alice, &campaign).await.ambiance, None);

    let data = mp3(10_000);
    let tavern = send_music(&gm, &campaign, "Taverne du port", data.clone()).await;
    assert_eq!(tavern.title, "Taverne du port");
    assert_eq!(tavern.format, AudioFormat::Mp3);
    assert_eq!(tavern.byte_size, 10_000);
    let dungeon = send_music(&gm, &campaign, "Donjon", mp3(100)).await;
    let list: Vec<MusicTrack> = gm
        .get(&routes::campaign_music(campaign.id))
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(list, [tavern.clone(), dungeon.clone()]);

    // Pas encore diffusée : le fichier n'est qu'au MJ.
    let file = routes::music_file(tavern.id);
    alice.get(&file).await.expect(StatusCode::NOT_FOUND);
    let whole = gm.get(&file).await;
    whole.expect(StatusCode::OK);
    assert_eq!(whole.body, data);
    assert_eq!(whole.headers[header::CONTENT_TYPE], "audio/mpeg");
    assert_eq!(whole.headers[header::ACCEPT_RANGES], "bytes");

    let playing = play(&gm, &campaign, Some(tavern.id)).await.unwrap();
    assert_eq!(
        (playing.music, playing.title.as_str()),
        (tavern.id, "Taverne du port")
    );
    assert_eq!(
        view(&alice, &campaign).await.ambiance,
        Some(playing.clone())
    );
    // Qui n'est pas accepté n'en sait rien, et ne l'entend pas.
    assert_eq!(view(&carole, &campaign).await.ambiance, None);
    carole.get(&file).await.expect(StatusCode::NOT_FOUND);

    // Alice la lit par plages, comme le fait un navigateur.
    let part = alice
        .request(Method::GET, &file, None, &[("range", "bytes=100-199")])
        .await;
    part.expect(StatusCode::PARTIAL_CONTENT);
    assert_eq!(part.body, &data[100..200]);
    assert_eq!(part.headers[header::CONTENT_RANGE], "bytes 100-199/10000");
    let tail = alice
        .request(Method::GET, &file, None, &[("range", "bytes=9990-")])
        .await;
    tail.expect(StatusCode::PARTIAL_CONTENT);
    assert_eq!(tail.body, &data[9990..]);
    alice
        .request(Method::GET, &file, None, &[("range", "bytes=20000-")])
        .await
        .expect(StatusCode::RANGE_NOT_SATISFIABLE);
    // Déjà reçue : rien à renvoyer.
    let etag = whole.headers[header::ETAG].to_str().unwrap().to_owned();
    alice
        .request(Method::GET, &file, None, &[("if-none-match", &etag)])
        .await
        .expect(StatusCode::NOT_MODIFIED);
    // L'autre musique, pas diffusée, reste au MJ.
    alice
        .get(&routes::music_file(dungeon.id))
        .await
        .expect(StatusCode::NOT_FOUND);

    let switched = play(&gm, &campaign, Some(dungeon.id)).await.unwrap();
    assert_eq!(view(&alice, &campaign).await.ambiance, Some(switched));
    alice.get(&file).await.expect(StatusCode::NOT_FOUND);

    // Renommer, puis retirer la musique diffusée : elle se tait.
    let renamed: MusicTrack = gm
        .put(
            &routes::campaign_music_track(campaign.id, dungeon.id),
            json!({ "title": "  Crypte   oubliée " }),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(renamed.title, "Crypte oubliée");
    assert_eq!(
        view(&alice, &campaign).await.ambiance.unwrap().title,
        "Crypte oubliée"
    );
    gm.delete_with(
        &routes::campaign_music_track(campaign.id, dungeon.id),
        json!({}),
    )
    .await
    .expect(StatusCode::OK);
    assert_eq!(view(&alice, &campaign).await.ambiance, None);
    gm.get(&routes::music_file(dungeon.id))
        .await
        .expect(StatusCode::NOT_FOUND);

    play(&gm, &campaign, Some(tavern.id)).await.unwrap();
    assert_eq!(play(&gm, &campaign, None).await, None);
    assert_eq!(view(&alice, &campaign).await.ambiance, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_audio_files_of_the_campaign_are_played() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let (campaign, alice, _) = open_campaign(&server, &gm).await;
    let music = routes::campaign_music(campaign.id);

    // Un type qui n'est pas audio, un contenu qui n'est pas de la musique,
    // un fichier vide, un titre vide.
    gm.request_raw(Method::POST, &music, Some("text/plain"), mp3(100), &[])
        .await
        .expect(StatusCode::BAD_REQUEST);
    for (uri, data, field) in [
        (
            music.clone(),
            b"\x89PNG\r\n\x1a\nnot music".to_vec(),
            "file",
        ),
        (music.clone(), Vec::new(), "file"),
        (format!("{music}?title=%20%20"), mp3(100), "title"),
    ] {
        let reply = gm
            .request_raw(Method::POST, &uri, Some("audio/mpeg"), data, &[])
            .await;
        reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
        let error: ApiError = reply.json();
        assert_eq!(error.fields[0].field, field, "{}", reply.text());
    }
    assert!(gm.get(&music).await.json::<Vec<MusicTrack>>().is_empty());

    // Une musique d'une autre campagne ne se diffuse pas ici.
    let other = gm.create_campaign("Les Brumes").await;
    let foreign = send_music(&gm, &other, "Brume", mp3(50)).await;
    gm.put(
        &routes::campaign_ambiance(campaign.id),
        json!({ "music": foreign.id }),
    )
    .await
    .expect(StatusCode::NOT_FOUND);
    gm.put(
        &routes::campaign_music_track(campaign.id, foreign.id),
        json!({ "title": "Volée" }),
    )
    .await
    .expect(StatusCode::NOT_FOUND);

    // Un joueur n'envoie pas de musique, n'en choisit pas, ne lit pas la
    // route du MJ.
    alice
        .request_raw(Method::POST, &music, Some("audio/mpeg"), mp3(100), &[])
        .await
        .expect(StatusCode::UNAUTHORIZED);
    alice
        .put(
            &routes::campaign_ambiance(campaign.id),
            json!({ "music": foreign.id }),
        )
        .await
        .expect(StatusCode::UNAUTHORIZED);
    alice.get(&music).await.expect(StatusCode::UNAUTHORIZED);

    // Pas de musique pour une campagne inconnue.
    gm.put(
        &routes::campaign_ambiance("01a25a00-0000-7000-8000-000000000000"),
        json!({ "music": null }),
    )
    .await
    .expect(StatusCode::NOT_FOUND);
    assert_eq!(view(&alice, &campaign).await.ambiance, None);
}
