//! Tests des musiques d'ambiance d'une campagne et de celle qu'elle diffuse.

use jdr_core::ambiance::{MUSIC_CAMPAIGN_MAX_BYTES, MUSIC_PER_CAMPAIGN_MAX};
use jdr_core::{AudioFormat, CampaignDraft, CampaignId, MembershipStatus, MusicId};
use jdr_db::{Database, DbError, NewMusic};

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

fn music(title: &str, data: Vec<u8>) -> NewMusic {
    NewMusic {
        title: title.into(),
        format: AudioFormat::Mp3,
        sha256: "0".repeat(64),
        data,
    }
}

#[tokio::test]
async fn a_campaign_keeps_its_own_music() {
    let db = Database::in_memory().await.unwrap();
    let marche = campaign(&db, "La Marche grise").await;
    let other = campaign(&db, "Les Brumes").await;
    assert!(db.music_tracks(marche).await.unwrap().is_empty());

    let data: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
    let tavern = db
        .add_music(marche, &music("Taverne", data.clone()))
        .await
        .unwrap();
    let battle = db
        .add_music(marche, &music("Bataille", vec![1, 2, 3]))
        .await
        .unwrap();
    assert_eq!(tavern.byte_size, 1000);
    assert_eq!(tavern.format, AudioFormat::Mp3);
    assert_eq!(
        db.music_tracks(marche)
            .await
            .unwrap()
            .iter()
            .map(|t| t.title.as_str())
            .collect::<Vec<_>>(),
        ["Taverne", "Bataille"]
    );
    assert!(db.music_tracks(other).await.unwrap().is_empty());
    assert_eq!(db.music(tavern.id).await.unwrap().campaign_id, marche);
    let usage = db.music_usage(marche).await.unwrap();
    assert_eq!((usage.count, usage.bytes), (2, 1003));

    // Lecture par parts, comme pour une requête `Range`.
    assert_eq!(db.music_bytes(tavern.id, 0, 1000).await.unwrap(), data);
    assert_eq!(
        db.music_bytes(tavern.id, 500, 10).await.unwrap(),
        &data[500..510]
    );
    assert_eq!(
        db.music_bytes(tavern.id, 995, 100).await.unwrap(),
        &data[995..]
    );
    assert!(matches!(
        db.music_bytes(MusicId::new(), 0, 1).await,
        Err(DbError::NotFound)
    ));

    // Renommer, seulement dans sa campagne.
    assert_eq!(
        db.rename_music(marche, battle.id, "Combat final")
            .await
            .unwrap()
            .title,
        "Combat final"
    );
    assert!(matches!(
        db.rename_music(other, battle.id, "Volée").await,
        Err(DbError::NotFound)
    ));
    assert!(matches!(
        db.remove_music(other, battle.id).await,
        Err(DbError::NotFound)
    ));
    assert_eq!(
        db.remove_music(marche, battle.id).await.unwrap(),
        "Combat final"
    );
    assert_eq!(db.music_tracks(marche).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_campaign_plays_one_of_its_tracks_at_a_time() {
    let db = Database::in_memory().await.unwrap();
    let marche = campaign(&db, "La Marche grise").await;
    let other = campaign(&db, "Les Brumes").await;
    let tavern = db
        .add_music(marche, &music("Taverne", vec![1]))
        .await
        .unwrap();
    let battle = db
        .add_music(marche, &music("Bataille", vec![2]))
        .await
        .unwrap();
    let foreign = db.add_music(other, &music("Brume", vec![3])).await.unwrap();
    assert_eq!(db.ambiance(marche).await.unwrap(), None);

    let playing = db
        .set_ambiance(marche, Some(tavern.id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (playing.music, playing.title.as_str()),
        (tavern.id, "Taverne")
    );
    assert_eq!(db.ambiance(marche).await.unwrap(), Some(playing.clone()));
    assert_eq!(db.ambiance(other).await.unwrap(), None);

    // Une musique d'une autre campagne ne se diffuse pas ici.
    assert!(matches!(
        db.set_ambiance(marche, Some(foreign.id)).await,
        Err(DbError::NotFound)
    ));
    assert_eq!(db.ambiance(marche).await.unwrap(), Some(playing.clone()));

    let switched = db
        .set_ambiance(marche, Some(battle.id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(switched.music, battle.id);
    assert!(switched.started_at >= playing.started_at);

    // Retirer la musique diffusée la coupe.
    db.remove_music(marche, battle.id).await.unwrap();
    assert_eq!(db.ambiance(marche).await.unwrap(), None);

    db.set_ambiance(marche, Some(tavern.id)).await.unwrap();
    assert_eq!(db.set_ambiance(marche, None).await.unwrap(), None);
    assert_eq!(db.set_ambiance(marche, None).await.unwrap(), None);
}

#[tokio::test]
async fn only_approved_players_hear_the_music_being_played() {
    let db = Database::in_memory().await.unwrap();
    let marche = campaign(&db, "La Marche grise").await;
    let tavern = db
        .add_music(marche, &music("Taverne", vec![1]))
        .await
        .unwrap();
    let alice = db.create_player("Alice").await.unwrap();
    let bruno = db.create_player("Bruno").await.unwrap();
    db.request_membership(marche, alice.id, MembershipStatus::Approved)
        .await
        .unwrap();
    db.request_membership(marche, bruno.id, MembershipStatus::Pending)
        .await
        .unwrap();

    // Pas encore diffusée : personne ne l'entend.
    assert!(!db.player_may_hear_music(alice.id, tavern.id).await.unwrap());
    db.set_ambiance(marche, Some(tavern.id)).await.unwrap();
    assert!(db.player_may_hear_music(alice.id, tavern.id).await.unwrap());
    assert!(!db.player_may_hear_music(bruno.id, tavern.id).await.unwrap());
    db.set_ambiance(marche, None).await.unwrap();
    assert!(!db.player_may_hear_music(alice.id, tavern.id).await.unwrap());
}

#[tokio::test]
async fn a_campaign_has_limits_and_its_music_goes_with_it() {
    let db = Database::in_memory().await.unwrap();
    let marche = campaign(&db, "La Marche grise").await;
    for i in 0..MUSIC_PER_CAMPAIGN_MAX {
        db.add_music(marche, &music(&format!("Piste {i}"), vec![0]))
            .await
            .unwrap();
    }
    assert!(matches!(
        db.add_music(marche, &music("De trop", vec![0])).await,
        Err(DbError::Conflict)
    ));

    let brumes = campaign(&db, "Les Brumes").await;
    let usage = db.music_usage(brumes).await.unwrap();
    assert!(usage.room_for(MUSIC_CAMPAIGN_MAX_BYTES));
    assert!(!usage.room_for(MUSIC_CAMPAIGN_MAX_BYTES + 1));

    let tavern = db.music_tracks(marche).await.unwrap()[0].id;
    db.set_ambiance(marche, Some(tavern)).await.unwrap();
    db.delete_campaign(marche).await.unwrap();
    assert!(matches!(db.music(tavern).await, Err(DbError::NotFound)));
}
