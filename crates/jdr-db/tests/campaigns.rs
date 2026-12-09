//! Tests de persistance des campagnes, sur de vraies bases SQLite.

use jdr_core::{
    AccessCode, CampaignAccess, CampaignDraft, CampaignId, CampaignStatus, CampaignUpdate,
    JoinPolicy, SheetField, UserId,
};
use jdr_db::{Database, DbError};

/// Base en mémoire et compte du MJ.
async fn setup() -> (Database, UserId) {
    let db = Database::in_memory().await.unwrap();
    let gm = db.ensure_gm_account().await.unwrap().id;
    (db, gm)
}

fn draft(name: &str) -> CampaignDraft {
    CampaignDraft {
        name: name.to_owned(),
        description: "Une description.".to_owned(),
        universe: "Fantasy".to_owned(),
    }
}

#[tokio::test]
async fn creates_and_reads_back_a_campaign() {
    let (db, gm) = setup().await;

    let created = db
        .create_campaign(&draft("Les Terres d'Émeraude"), gm)
        .await
        .unwrap();
    assert_eq!(created.name, "Les Terres d'Émeraude");
    assert_eq!(created.description, "Une description.");
    assert_eq!(created.universe, "Fantasy");
    assert_eq!(created.status, CampaignStatus::Preparation);
    assert_eq!(created.created_at, created.updated_at);

    assert_eq!(db.campaign(created.id).await.unwrap(), created);
    assert_eq!(
        db.campaign_by_access_code(&created.access_code)
            .await
            .unwrap(),
        created
    );
}

#[tokio::test]
async fn lists_most_recently_updated_first() {
    let (db, gm) = setup().await;
    let first = db.create_campaign(&draft("Première"), gm).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let second = db.create_campaign(&draft("Seconde"), gm).await.unwrap();

    let names: Vec<_> = db
        .campaigns()
        .await
        .unwrap()
        .into_iter()
        .map(|c| c.name)
        .collect();
    assert_eq!(names, ["Seconde", "Première"]);

    // Modifier la première la fait remonter en tête.
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    db.update_campaign(
        first.id,
        &CampaignUpdate {
            name: "Première (révisée)".into(),
            description: String::new(),
            public_description: String::new(),
            universe: String::new(),
            status: CampaignStatus::Active,
        },
    )
    .await
    .unwrap();

    let ids: Vec<_> = db
        .campaigns()
        .await
        .unwrap()
        .into_iter()
        .map(|c| c.id)
        .collect();
    assert_eq!(ids, [first.id, second.id]);
}

#[tokio::test]
async fn update_changes_fields_but_keeps_identity_and_code() {
    let (db, gm) = setup().await;
    let created = db.create_campaign(&draft("Avant"), gm).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;

    let updated = db
        .update_campaign(
            created.id,
            &CampaignUpdate {
                name: "Après".into(),
                description: "Nouvelle description.".into(),
                public_description: "Pour les joueurs.".into(),
                universe: "Science-fiction".into(),
                status: CampaignStatus::Archived,
            },
        )
        .await
        .unwrap();

    assert_eq!(updated.id, created.id);
    assert_eq!(updated.access_code, created.access_code);
    assert_eq!(updated.created_at, created.created_at);
    assert!(updated.updated_at > created.updated_at);
    assert_eq!(updated.name, "Après");
    assert_eq!(updated.public_description, "Pour les joueurs.");
    assert_eq!(updated.universe, "Science-fiction");
    assert_eq!(updated.status, CampaignStatus::Archived);
    assert_eq!(db.campaign(created.id).await.unwrap(), updated);
}

#[tokio::test]
async fn access_rules_have_safe_defaults_and_can_change() {
    let (db, gm) = setup().await;
    let created = db.create_campaign(&draft("Accès"), gm).await.unwrap();
    assert_eq!(created.access, CampaignAccess::default());
    assert_eq!(created.public_description, "");

    // Chaque réglage est inversé par rapport à sa valeur par défaut.
    let access = CampaignAccess {
        join_policy: JoinPolicy::Closed,
        players_see_party: false,
        players_choose_characters: true,
        players_edit_characters: true,
        player_fields: [SheetField::Race, SheetField::Health].into_iter().collect(),
    };
    let updated = db
        .update_campaign_access(created.id, &access)
        .await
        .unwrap();
    assert_eq!(updated.access, access);
    assert_eq!(updated.name, created.name);
    assert_eq!(db.campaign(created.id).await.unwrap().access, access);
}

#[tokio::test]
async fn a_new_access_code_replaces_the_old_one() {
    let (db, gm) = setup().await;
    let created = db.create_campaign(&draft("Code"), gm).await.unwrap();

    let renewed = db.regenerate_access_code(created.id).await.unwrap();
    assert_ne!(renewed.access_code, created.access_code);
    assert!(matches!(
        db.campaign_by_access_code(&created.access_code).await,
        Err(DbError::NotFound)
    ));
    assert_eq!(
        db.campaign_by_access_code(&renewed.access_code)
            .await
            .unwrap()
            .id,
        created.id
    );
    assert!(matches!(
        db.regenerate_access_code(CampaignId::new()).await,
        Err(DbError::NotFound)
    ));
}

#[tokio::test]
async fn delete_removes_only_the_target() {
    let (db, gm) = setup().await;
    let kept = db.create_campaign(&draft("À garder"), gm).await.unwrap();
    let removed = db.create_campaign(&draft("À supprimer"), gm).await.unwrap();

    db.delete_campaign(removed.id).await.unwrap();

    assert!(matches!(
        db.campaign(removed.id).await,
        Err(DbError::NotFound)
    ));
    assert_eq!(db.campaigns().await.unwrap(), vec![kept]);
}

#[tokio::test]
async fn missing_campaigns_are_reported_as_not_found() {
    let (db, _gm) = setup().await;
    let unknown = CampaignId::new();
    let update = CampaignUpdate {
        name: "x".into(),
        description: String::new(),
        public_description: String::new(),
        universe: String::new(),
        status: CampaignStatus::Active,
    };

    assert!(matches!(db.campaign(unknown).await, Err(DbError::NotFound)));
    assert!(matches!(
        db.update_campaign(unknown, &update).await,
        Err(DbError::NotFound)
    ));
    assert!(matches!(
        db.delete_campaign(unknown).await,
        Err(DbError::NotFound)
    ));
    assert!(matches!(
        db.campaign_by_access_code(&AccessCode::parse("ABCDEFGH").unwrap())
            .await,
        Err(DbError::NotFound)
    ));
}

#[tokio::test]
async fn access_codes_are_unique_across_campaigns() {
    let (db, gm) = setup().await;
    let mut codes = std::collections::HashSet::new();
    for i in 0..50 {
        let campaign = db
            .create_campaign(&draft(&format!("Campagne {i}")), gm)
            .await
            .unwrap();
        assert!(codes.insert(campaign.access_code), "code d'accès en double");
    }
}

#[tokio::test]
async fn data_survives_closing_and_reopening_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("jdr-tool.db");

    let created = {
        let db = Database::open(&path).await.unwrap();
        let gm = db.ensure_gm_account().await.unwrap().id;
        let created = db.create_campaign(&draft("Persistante"), gm).await.unwrap();
        db.close().await;
        created
    };

    // Réouverture : les migrations déjà appliquées ne doivent pas être rejouées.
    let db = Database::open(&path).await.unwrap();
    assert_eq!(db.campaigns().await.unwrap(), vec![created]);
    db.close().await;
}

#[tokio::test]
async fn campaigns_belong_to_their_game_master() {
    let (db, gm) = setup().await;
    let player = db.create_player("Aria").await.unwrap();
    let campaign = db.create_campaign(&draft("À moi"), gm).await.unwrap();

    assert!(db.is_campaign_gm(campaign.id, gm).await.unwrap());
    assert!(!db.is_campaign_gm(campaign.id, player.id).await.unwrap());
    assert_eq!(db.campaigns_of_gm(gm).await.unwrap(), vec![campaign]);
    assert!(db.campaigns_of_gm(player.id).await.unwrap().is_empty());
}
