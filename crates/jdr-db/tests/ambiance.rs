//! Tests de la musique d'ambiance diffusée par une campagne.

use jdr_core::{CampaignDraft, CampaignId};
use jdr_db::Database;

async fn campaign(db: &Database, name: &str) -> CampaignId {
    let gm = db.ensure_gm_account().await.unwrap();
    db.create_campaign(
        &CampaignDraft {
            name: name.into(),
            ..CampaignDraft::default()
        },
        gm.id,
    )
    .await
    .unwrap()
    .id
}

#[tokio::test]
async fn a_campaign_plays_one_track_at_a_time() {
    let db = Database::in_memory().await.unwrap();
    let marche = campaign(&db, "La Marche grise").await;
    let other = campaign(&db, "Les Brumes").await;
    assert_eq!(db.ambiance(marche).await.unwrap(), None);

    let tavern = db
        .set_ambiance(marche, Some("tavern"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(tavern.track, "tavern");
    assert_eq!(db.ambiance(marche).await.unwrap(), Some(tavern.clone()));
    assert_eq!(db.ambiance(other).await.unwrap(), None);

    // Une autre piste remplace la première ; la même repart du début.
    let battle = db
        .set_ambiance(marche, Some("battle"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(battle.track, "battle");
    assert!(battle.started_at >= tavern.started_at);
    let again = db
        .set_ambiance(marche, Some("battle"))
        .await
        .unwrap()
        .unwrap();
    assert!(again.started_at >= battle.started_at);

    assert_eq!(db.set_ambiance(marche, None).await.unwrap(), None);
    assert_eq!(db.ambiance(marche).await.unwrap(), None);
    // Couper ce qui ne joue pas n'est pas une erreur.
    assert_eq!(db.set_ambiance(marche, None).await.unwrap(), None);
}

#[tokio::test]
async fn the_music_stops_with_its_campaign() {
    let db = Database::in_memory().await.unwrap();
    let marche = campaign(&db, "La Marche grise").await;
    db.set_ambiance(marche, Some("forest")).await.unwrap();
    db.delete_campaign(marche).await.unwrap();
    // La ligne a disparu avec la campagne (suppression en cascade).
    assert_eq!(db.ambiance(marche).await.unwrap(), None);
}
