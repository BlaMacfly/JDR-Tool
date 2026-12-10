//! Musique d'ambiance de bout en bout : le MJ choisit une piste de la banque,
//! les joueurs acceptés la reçoivent avec la vue de la campagne.

mod common;

use axum::http::StatusCode;
use common::{Browser, TestServer};
use jdr_core::{Ambiance, Campaign};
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

async fn play(gm: &Browser, campaign: &Campaign, track: Option<&str>) -> Option<Ambiance> {
    gm.put(
        &routes::campaign_ambiance(campaign.id),
        json!({ "track": track }),
    )
    .await
    .expect(StatusCode::OK)
    .json()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_game_master_plays_music_for_the_table() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = campaign(&gm).await;
    // Carole attend d'être acceptée ; Alice entre ensuite, la campagne
    // devenue ouverte.
    let carole = join(&server, &campaign, "Carole").await;
    gm.put(
        &routes::campaign_access(campaign.id),
        json!({ "join_policy": "open", "players_see_party": false }),
    )
    .await
    .expect(StatusCode::OK);
    let alice = join(&server, &campaign, "Alice").await;

    let silent: Option<Ambiance> = gm
        .get(&routes::campaign_ambiance(campaign.id))
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(silent, None);
    assert_eq!(view(&alice, &campaign).await.ambiance, None);

    let tavern = play(&gm, &campaign, Some("tavern")).await.unwrap();
    assert_eq!(tavern.track, "tavern");
    assert_eq!(view(&alice, &campaign).await.ambiance, Some(tavern.clone()));
    // Qui n'est pas accepté n'en sait rien.
    assert_eq!(view(&carole, &campaign).await.ambiance, None);

    let dungeon = play(&gm, &campaign, Some("dungeon")).await.unwrap();
    assert_eq!(dungeon.track, "dungeon");
    assert_eq!(
        gm.get(&routes::campaign_ambiance(campaign.id))
            .await
            .expect(StatusCode::OK)
            .json::<Option<Ambiance>>(),
        Some(dungeon.clone())
    );
    assert_eq!(view(&alice, &campaign).await.ambiance, Some(dungeon));

    assert_eq!(play(&gm, &campaign, None).await, None);
    assert_eq!(view(&alice, &campaign).await.ambiance, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_tracks_of_the_bank_are_played_by_the_game_master() {
    let server = TestServer::new().await;
    let gm = server.gm().await;
    let campaign = campaign(&gm).await;
    gm.put(
        &routes::campaign_access(campaign.id),
        json!({ "join_policy": "open", "players_see_party": false }),
    )
    .await
    .expect(StatusCode::OK);
    let alice = join(&server, &campaign, "Alice").await;

    for track in ["../../secret", "", "Tavern"] {
        let reply = gm
            .put(
                &routes::campaign_ambiance(campaign.id),
                json!({ "track": track }),
            )
            .await;
        reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
        let error: ApiError = reply.json();
        assert_eq!(error.fields[0].field, "track");
    }

    // Un joueur ne choisit pas la musique, et ne lit pas la route du MJ.
    alice
        .put(
            &routes::campaign_ambiance(campaign.id),
            json!({ "track": "battle" }),
        )
        .await
        .expect(StatusCode::UNAUTHORIZED);
    alice
        .get(&routes::campaign_ambiance(campaign.id))
        .await
        .expect(StatusCode::UNAUTHORIZED);

    // Pas de musique pour la campagne d'un autre, ni pour une campagne
    // inconnue.
    gm.put(
        &routes::campaign_ambiance("01a25a00-0000-7000-8000-000000000000"),
        json!({ "track": "battle" }),
    )
    .await
    .expect(StatusCode::NOT_FOUND);
    assert_eq!(view(&alice, &campaign).await.ambiance, None);
}
