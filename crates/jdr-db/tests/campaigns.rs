//! Tests de persistance des campagnes, sur de vraies bases SQLite.

use jdr_core::{AccessCode, CampaignDraft, CampaignId, CampaignStatus, CampaignUpdate};
use jdr_db::{Database, DbError};

fn draft(name: &str) -> CampaignDraft {
    CampaignDraft {
        name: name.to_owned(),
        description: "Une description.".to_owned(),
        universe: "Fantasy".to_owned(),
    }
}

#[tokio::test]
async fn creates_and_reads_back_a_campaign() {
    let db = Database::in_memory().await.unwrap();

    let created = db
        .create_campaign(&draft("Les Terres d'Émeraude"))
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
    let db = Database::in_memory().await.unwrap();
    let first = db.create_campaign(&draft("Première")).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let second = db.create_campaign(&draft("Seconde")).await.unwrap();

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
    let db = Database::in_memory().await.unwrap();
    let created = db.create_campaign(&draft("Avant")).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;

    let updated = db
        .update_campaign(
            created.id,
            &CampaignUpdate {
                name: "Après".into(),
                description: "Nouvelle description.".into(),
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
    assert_eq!(updated.universe, "Science-fiction");
    assert_eq!(updated.status, CampaignStatus::Archived);
    assert_eq!(db.campaign(created.id).await.unwrap(), updated);
}

#[tokio::test]
async fn delete_removes_only_the_target() {
    let db = Database::in_memory().await.unwrap();
    let kept = db.create_campaign(&draft("À garder")).await.unwrap();
    let removed = db.create_campaign(&draft("À supprimer")).await.unwrap();

    db.delete_campaign(removed.id).await.unwrap();

    assert!(matches!(
        db.campaign(removed.id).await,
        Err(DbError::NotFound)
    ));
    assert_eq!(db.campaigns().await.unwrap(), vec![kept]);
}

#[tokio::test]
async fn missing_campaigns_are_reported_as_not_found() {
    let db = Database::in_memory().await.unwrap();
    let unknown = CampaignId::new();
    let update = CampaignUpdate {
        name: "x".into(),
        description: String::new(),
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
    let db = Database::in_memory().await.unwrap();
    let mut codes = std::collections::HashSet::new();
    for i in 0..50 {
        let campaign = db
            .create_campaign(&draft(&format!("Campagne {i}")))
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
        let created = db.create_campaign(&draft("Persistante")).await.unwrap();
        db.close().await;
        created
    };

    // Réouverture : les migrations déjà appliquées ne doivent pas être rejouées.
    let db = Database::open(&path).await.unwrap();
    assert_eq!(db.campaigns().await.unwrap(), vec![created]);
    db.close().await;
}
