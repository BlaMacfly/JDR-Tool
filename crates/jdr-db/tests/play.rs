//! Tests des séances, des images et des personnages.

use chrono::{TimeZone, Utc};
use jdr_core::{
    CampaignDraft, CampaignId, CharacterDraft, CharacterProfile, GameSessionDraft,
    GameSessionStatus, ImageFormat, ImageInfo, MembershipStatus, UserId,
};
use jdr_db::{Database, DbError, NewImage};

use GameSessionStatus::{Closed, Open, Paused, Planned};

struct Setup {
    db: Database,
    gm: UserId,
    campaign: CampaignId,
    alice: UserId,
    bruno: UserId,
}

async fn campaign(db: &Database, gm: UserId, name: &str) -> CampaignId {
    db.create_campaign(
        &CampaignDraft {
            name: name.into(),
            ..CampaignDraft::default()
        },
        gm,
    )
    .await
    .unwrap()
    .id
}

/// Une campagne, Alice et Bruno acceptés.
async fn setup() -> Setup {
    let db = Database::in_memory().await.unwrap();
    let gm = db.ensure_gm_account().await.unwrap().id;
    let campaign = campaign(&db, gm, "La Marche grise").await;
    let alice = db.create_player("Alice").await.unwrap().id;
    let bruno = db.create_player("Bruno").await.unwrap().id;
    for player in [alice, bruno] {
        db.request_membership(campaign, player, MembershipStatus::Approved)
            .await
            .unwrap();
    }
    Setup {
        db,
        gm,
        campaign,
        alice,
        bruno,
    }
}

/// Image factice : la base ne lit pas le contenu, et la clé n'a besoin que
/// d'être propre à chaque contenu (c'est le serveur qui calcule l'empreinte).
fn image(content: &[u8]) -> NewImage {
    NewImage {
        info: ImageInfo {
            format: ImageFormat::Png,
            width: 4,
            height: 3,
            byte_size: content.len() as u64,
        },
        sha256: hex(content),
        data: content.to_vec(),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn named(name: &str) -> CharacterDraft {
    CharacterDraft {
        profile: CharacterProfile {
            name: name.into(),
            concept: String::new(),
            description: String::new(),
            ..CharacterProfile::default()
        },
        gm_notes: "secret".into(),
    }
}

// ---------------------------------------------------------------- séances

#[tokio::test]
async fn sessions_are_numbered_and_titled() {
    let s = setup().await;
    let first =
        s.db.create_session(s.campaign, &GameSessionDraft::default())
            .await
            .unwrap();
    assert_eq!((first.number, first.title.as_str()), (1, "Séance 1"));
    assert_eq!(first.status, Planned);

    let date = Utc.with_ymd_and_hms(2027, 1, 15, 19, 30, 0).unwrap();
    let second =
        s.db.create_session(
            s.campaign,
            &GameSessionDraft {
                title: "Le bal des masques".into(),
                scheduled_for: Some(date),
            },
        )
        .await
        .unwrap();
    assert_eq!(second.number, 2);
    assert_eq!(second.title, "Le bal des masques");
    assert_eq!(second.scheduled_for, Some(date));

    // Effacer le titre rend le titre par défaut, avec le numéro de la séance.
    let renamed =
        s.db.update_session(s.campaign, second.id, &GameSessionDraft::default())
            .await
            .unwrap();
    assert_eq!(renamed.title, "Séance 2");
    assert_eq!(renamed.scheduled_for, None);

    // Un numéro n'est jamais réattribué.
    s.db.delete_session(s.campaign, second.id).await.unwrap();
    let third =
        s.db.create_session(s.campaign, &GameSessionDraft::default())
            .await
            .unwrap();
    assert_eq!(third.number, 2, "le plus grand numéro restant est 1");
    assert_eq!(s.db.sessions(s.campaign).await.unwrap().len(), 2);
}

#[tokio::test]
async fn only_one_session_is_live_at_a_time() {
    let s = setup().await;
    let first =
        s.db.create_session(s.campaign, &GameSessionDraft::default())
            .await
            .unwrap();
    let second =
        s.db.create_session(s.campaign, &GameSessionDraft::default())
            .await
            .unwrap();

    let opened =
        s.db.set_session_status(s.campaign, first.id, Planned, Open)
            .await
            .unwrap();
    assert_eq!(opened.status, Open);
    let opened_at = opened.opened_at.expect("date d'ouverture");
    assert_eq!(
        s.db.live_session(s.campaign).await.unwrap().map(|s| s.id),
        Some(first.id)
    );

    // Une deuxième séance ne peut pas commencer tant que la première dure.
    assert!(matches!(
        s.db.set_session_status(s.campaign, second.id, Planned, Open)
            .await,
        Err(DbError::Conflict)
    ));
    // Une séance commencée ne se supprime pas.
    assert!(matches!(
        s.db.delete_session(s.campaign, first.id).await,
        Err(DbError::Conflict)
    ));

    // Pause puis reprise : la date de première ouverture ne bouge pas.
    s.db.set_session_status(s.campaign, first.id, Open, Paused)
        .await
        .unwrap();
    let resumed =
        s.db.set_session_status(s.campaign, first.id, Paused, Open)
            .await
            .unwrap();
    assert_eq!(resumed.opened_at, Some(opened_at));

    // Un état de départ périmé est refusé.
    assert!(matches!(
        s.db.set_session_status(s.campaign, first.id, Paused, Closed)
            .await,
        Err(DbError::NotFound)
    ));

    let closed =
        s.db.set_session_status(s.campaign, first.id, Open, Closed)
            .await
            .unwrap();
    assert!(closed.closed_at.is_some());
    assert_eq!(s.db.live_session(s.campaign).await.unwrap(), None);

    // La séance suivante peut commencer.
    s.db.set_session_status(s.campaign, second.id, Planned, Open)
        .await
        .unwrap();
}

#[tokio::test]
async fn the_next_session_is_the_nearest_planned_one() {
    let s = setup().await;
    let undated =
        s.db.create_session(s.campaign, &GameSessionDraft::default())
            .await
            .unwrap();
    assert_eq!(
        s.db.next_session(s.campaign).await.unwrap().map(|s| s.id),
        Some(undated.id)
    );

    let later = Utc.with_ymd_and_hms(2027, 3, 1, 20, 0, 0).unwrap();
    let sooner = Utc.with_ymd_and_hms(2027, 2, 1, 20, 0, 0).unwrap();
    for date in [later, sooner] {
        s.db.create_session(
            s.campaign,
            &GameSessionDraft {
                title: String::new(),
                scheduled_for: Some(date),
            },
        )
        .await
        .unwrap();
    }
    let next = s.db.next_session(s.campaign).await.unwrap().unwrap();
    assert_eq!(next.scheduled_for, Some(sooner));
}

#[tokio::test]
async fn sessions_belong_to_their_campaign() {
    let s = setup().await;
    let other = campaign(&s.db, s.gm, "Autre").await;
    let session =
        s.db.create_session(other, &GameSessionDraft::default())
            .await
            .unwrap();
    assert!(matches!(
        s.db.session(s.campaign, session.id).await,
        Err(DbError::NotFound)
    ));
    assert!(matches!(
        s.db.set_session_status(s.campaign, session.id, Planned, Open)
            .await,
        Err(DbError::NotFound)
    ));
    assert!(matches!(
        s.db.delete_session(s.campaign, session.id).await,
        Err(DbError::NotFound)
    ));
}

// ---------------------------------------------------------------- images

#[tokio::test]
async fn an_illustration_can_be_replaced_and_removed() {
    let s = setup().await;
    let first =
        s.db.set_campaign_illustration(s.campaign, Some(&image(b"premiere")))
            .await
            .unwrap()
            .illustration
            .expect("illustration");
    let stored = s.db.image(first).await.unwrap();
    assert_eq!(stored.campaign_id, s.campaign);
    assert_eq!((stored.info.width, stored.info.height), (4, 3));
    assert_eq!(s.db.image_data(&stored).await.unwrap(), b"premiere");

    // Remplacer l'illustration supprime l'ancienne et son contenu.
    let second =
        s.db.set_campaign_illustration(s.campaign, Some(&image(b"seconde")))
            .await
            .unwrap()
            .illustration
            .unwrap();
    assert_ne!(first, second);
    assert!(matches!(s.db.image(first).await, Err(DbError::NotFound)));
    assert_eq!(s.db.stored_image_blobs().await.unwrap(), 1);

    let campaign =
        s.db.set_campaign_illustration(s.campaign, None)
            .await
            .unwrap();
    assert_eq!(campaign.illustration, None);
    assert_eq!(s.db.stored_image_blobs().await.unwrap(), 0);
}

#[tokio::test]
async fn identical_images_are_stored_once() {
    let s = setup().await;
    let character =
        s.db.create_character(s.campaign, &named("Elara"))
            .await
            .unwrap();
    s.db.set_campaign_illustration(s.campaign, Some(&image(b"meme")))
        .await
        .unwrap();
    s.db.set_character_portrait(s.campaign, character.id, Some(&image(b"meme")))
        .await
        .unwrap();
    assert_eq!(s.db.stored_image_blobs().await.unwrap(), 1);

    // Le contenu reste tant qu'une image s'en sert.
    s.db.set_campaign_illustration(s.campaign, None)
        .await
        .unwrap();
    assert_eq!(s.db.stored_image_blobs().await.unwrap(), 1);
    s.db.delete_character(s.campaign, character.id)
        .await
        .unwrap();
    assert_eq!(s.db.stored_image_blobs().await.unwrap(), 0);
}

#[tokio::test]
async fn deleting_a_campaign_deletes_its_images() {
    let s = setup().await;
    let character =
        s.db.create_character(s.campaign, &named("Elara"))
            .await
            .unwrap();
    s.db.set_campaign_illustration(s.campaign, Some(&image(b"illustration")))
        .await
        .unwrap();
    s.db.set_character_portrait(s.campaign, character.id, Some(&image(b"portrait")))
        .await
        .unwrap();
    s.db.create_session(s.campaign, &GameSessionDraft::default())
        .await
        .unwrap();
    assert_eq!(s.db.stored_image_blobs().await.unwrap(), 2);

    s.db.delete_campaign(s.campaign).await.unwrap();
    assert_eq!(s.db.stored_image_blobs().await.unwrap(), 0);
    assert!(s.db.characters(s.campaign).await.unwrap().is_empty());
    assert!(s.db.sessions(s.campaign).await.unwrap().is_empty());
}

// ---------------------------------------------------------------- personnages

#[tokio::test]
async fn the_game_master_creates_and_assigns_characters() {
    let s = setup().await;
    let elara =
        s.db.create_character(s.campaign, &named("Elara"))
            .await
            .unwrap();
    assert_eq!(elara.owner, None);
    assert_eq!(elara.gm_notes, "secret");

    let assigned =
        s.db.set_character_owner(s.campaign, elara.id, Some(s.alice))
            .await
            .unwrap();
    assert_eq!(assigned.owner, Some(s.alice));
    let listed = s.db.characters(s.campaign).await.unwrap();
    assert_eq!(listed[0].owner_name.as_deref(), Some("Alice"));
    assert_eq!(
        s.db.characters_of_player(s.campaign, s.alice)
            .await
            .unwrap()[0]
            .id,
        elara.id
    );

    // Pas de personnage pour quelqu'un qui n'est pas un joueur accepté.
    let stranger = s.db.create_player("Inconnu").await.unwrap().id;
    assert!(matches!(
        s.db.set_character_owner(s.campaign, elara.id, Some(stranger))
            .await,
        Err(DbError::NotFound)
    ));
    assert!(matches!(
        s.db.set_character_owner(s.campaign, elara.id, Some(s.gm))
            .await,
        Err(DbError::NotFound)
    ));

    let freed =
        s.db.set_character_owner(s.campaign, elara.id, None)
            .await
            .unwrap();
    assert_eq!(freed.owner, None);
}

#[tokio::test]
async fn a_player_claims_one_free_character() {
    let s = setup().await;
    let elara =
        s.db.create_character(s.campaign, &named("Elara"))
            .await
            .unwrap();
    let gorm =
        s.db.create_character(s.campaign, &named("Gorm"))
            .await
            .unwrap();

    assert!(
        s.db.claim_character(s.campaign, elara.id, s.alice)
            .await
            .unwrap()
    );
    // Déjà pris, ou joueur déjà pourvu : refusé.
    assert!(
        !s.db
            .claim_character(s.campaign, elara.id, s.bruno)
            .await
            .unwrap()
    );
    assert!(
        !s.db
            .claim_character(s.campaign, gorm.id, s.alice)
            .await
            .unwrap()
    );
    assert_eq!(
        s.db.unassigned_characters(s.campaign).await.unwrap()[0].id,
        gorm.id
    );

    // Un joueur en attente ne choisit rien.
    let pending = s.db.create_player("Chloé").await.unwrap().id;
    s.db.request_membership(s.campaign, pending, MembershipStatus::Pending)
        .await
        .unwrap();
    assert!(
        !s.db
            .claim_character(s.campaign, gorm.id, pending)
            .await
            .unwrap()
    );

    // Rendre un personnage : seulement le sien.
    assert!(
        !s.db
            .release_character(s.campaign, elara.id, s.bruno)
            .await
            .unwrap()
    );
    assert!(
        s.db.release_character(s.campaign, elara.id, s.alice)
            .await
            .unwrap()
    );
    assert!(
        s.db.claim_character(s.campaign, gorm.id, s.alice)
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn leaving_the_campaign_frees_the_characters() {
    let s = setup().await;
    let elara =
        s.db.create_character(s.campaign, &named("Elara"))
            .await
            .unwrap();
    let gorm =
        s.db.create_character(s.campaign, &named("Gorm"))
            .await
            .unwrap();
    s.db.set_character_owner(s.campaign, elara.id, Some(s.alice))
        .await
        .unwrap();
    s.db.set_character_owner(s.campaign, gorm.id, Some(s.bruno))
        .await
        .unwrap();

    s.db.remove_member(s.campaign, s.alice).await.unwrap();
    assert_eq!(
        s.db.character(s.campaign, elara.id).await.unwrap().owner,
        None
    );

    s.db.decide_membership(
        s.campaign,
        s.bruno,
        MembershipStatus::Approved,
        MembershipStatus::Banned,
    )
    .await
    .unwrap();
    assert_eq!(
        s.db.character(s.campaign, gorm.id).await.unwrap().owner,
        None
    );
}

#[tokio::test]
async fn only_the_owner_edits_the_profile() {
    let s = setup().await;
    let elara =
        s.db.create_character(s.campaign, &named("Elara"))
            .await
            .unwrap();
    let profile = CharacterProfile {
        name: "Elara la Grise".into(),
        concept: "Rôdeuse".into(),
        description: "Exilée.".into(),
        ..CharacterProfile::default()
    };
    assert!(matches!(
        s.db.update_character_profile(s.campaign, elara.id, s.alice, &profile)
            .await,
        Err(DbError::NotFound)
    ));
    s.db.set_character_owner(s.campaign, elara.id, Some(s.alice))
        .await
        .unwrap();
    let updated =
        s.db.update_character_profile(s.campaign, elara.id, s.alice, &profile)
            .await
            .unwrap();
    assert_eq!(updated.name, "Elara la Grise");
    // Les notes du MJ ne passent jamais par là.
    assert_eq!(updated.gm_notes, "secret");
}

#[tokio::test]
async fn a_character_moves_to_another_campaign_with_its_portrait() {
    let s = setup().await;
    let target = campaign(&s.db, s.gm, "Les Terres d'Émeraude").await;
    // Alice est aussi acceptée dans la campagne d'arrivée ; Bruno non.
    s.db.request_membership(target, s.alice, MembershipStatus::Approved)
        .await
        .unwrap();

    let elara =
        s.db.create_character(s.campaign, &named("Elara"))
            .await
            .unwrap();
    let gorm =
        s.db.create_character(s.campaign, &named("Gorm"))
            .await
            .unwrap();
    s.db.set_character_owner(s.campaign, elara.id, Some(s.alice))
        .await
        .unwrap();
    s.db.set_character_owner(s.campaign, gorm.id, Some(s.bruno))
        .await
        .unwrap();
    let portrait =
        s.db.set_character_portrait(s.campaign, elara.id, Some(&image(b"elara")))
            .await
            .unwrap()
            .portrait
            .unwrap();

    let moved =
        s.db.transfer_character(s.campaign, elara.id, target)
            .await
            .unwrap();
    assert_eq!(moved.campaign_id, target);
    assert_eq!(
        moved.owner,
        Some(s.alice),
        "Alice joue dans les deux campagnes"
    );
    assert_eq!(s.db.image(portrait).await.unwrap().campaign_id, target);
    assert!(matches!(
        s.db.character(s.campaign, elara.id).await,
        Err(DbError::NotFound)
    ));

    let moved =
        s.db.transfer_character(s.campaign, gorm.id, target)
            .await
            .unwrap();
    assert_eq!(
        moved.owner, None,
        "Bruno ne joue pas dans la campagne d'arrivée"
    );

    // Un personnage qui n'est pas (ou plus) dans la campagne de départ ne bouge pas.
    assert!(matches!(
        s.db.transfer_character(s.campaign, gorm.id, target).await,
        Err(DbError::NotFound)
    ));
}
