//! Fiche complète d'un personnage : écrite par le MJ, modifiée en partie par
//! son joueur, transportée par l'export.

use std::collections::HashMap;

use jdr_core::{
    CampaignDraft, CharacterDraft, CharacterProfile, CharacterSheet, MembershipStatus, SheetField,
};
use jdr_db::Database;

async fn setup() -> (Database, jdr_core::CampaignId, jdr_core::User) {
    let db = Database::in_memory().await.unwrap();
    let gm = db.ensure_gm_account().await.unwrap();
    let campaign = db
        .create_campaign(
            &CampaignDraft {
                name: "La Marche grise".into(),
                ..CampaignDraft::default()
            },
            gm.id,
        )
        .await
        .unwrap();
    (db, campaign.id, gm)
}

fn sheet() -> CharacterSheet {
    CharacterSheet {
        race: "Elfe".into(),
        class: "Rôdeuse".into(),
        level: Some(4),
        experience: Some(2_300),
        titles: vec!["Lame d'Orme".into()],
        health: "Légèrement blessée".into(),
        curses: vec!["Marque du Corbeau".into()],
        ..CharacterSheet::default()
    }
}

#[tokio::test]
async fn the_sheet_is_stored_and_updated() {
    let (db, campaign, _) = setup().await;
    let created = db
        .create_character(
            campaign,
            &CharacterDraft {
                profile: CharacterProfile {
                    name: "Elara".into(),
                    sheet: sheet(),
                    ..CharacterProfile::default()
                },
                gm_notes: String::new(),
            },
        )
        .await
        .unwrap();
    assert_eq!(created.sheet, sheet());
    assert_eq!(
        db.character(campaign, created.id).await.unwrap().sheet,
        sheet()
    );

    let mut changed = created.profile();
    changed.sheet.health = "Indemne".into();
    changed.sheet.curses.clear();
    let updated = db
        .update_character(
            campaign,
            created.id,
            &CharacterDraft {
                profile: changed.clone(),
                gm_notes: String::new(),
            },
        )
        .await
        .unwrap();
    assert_eq!(updated.sheet, changed.sheet);
}

#[tokio::test]
async fn a_player_changes_only_what_the_game_master_opens() {
    let (db, campaign, _) = setup().await;
    let alice = db.create_player("Alice").await.unwrap();
    let elara = db
        .create_character(
            campaign,
            &CharacterDraft {
                profile: CharacterProfile {
                    name: "Elara".into(),
                    sheet: sheet(),
                    ..CharacterProfile::default()
                },
                gm_notes: String::new(),
            },
        )
        .await
        .unwrap();
    db.request_membership(campaign, alice.id, MembershipStatus::Approved)
        .await
        .unwrap();
    db.set_character_owner(campaign, elara.id, Some(alice.id))
        .await
        .unwrap();

    let mut proposed = elara.profile();
    proposed.name = "Elara la Grande".into();
    proposed.sheet.level = Some(99);
    proposed.sheet.health = "Indemne".into();
    let allowed = [SheetField::Health].into_iter().collect();
    let kept = proposed.restricted_to(&elara.profile(), allowed);
    let stored = db
        .update_character_profile(campaign, elara.id, alice.id, &kept)
        .await
        .unwrap();
    assert_eq!(stored.name, "Elara");
    assert_eq!(stored.sheet.level, Some(4));
    assert_eq!(stored.sheet.health, "Indemne");
}

#[tokio::test]
async fn the_export_carries_the_sheet() {
    let (db, campaign, gm) = setup().await;
    db.create_character(
        campaign,
        &CharacterDraft {
            profile: CharacterProfile {
                name: "Elara".into(),
                sheet: sheet(),
                ..CharacterProfile::default()
            },
            gm_notes: String::new(),
        },
    )
    .await
    .unwrap();
    let export = db.export_campaign(campaign, "tests").await.unwrap();
    assert_eq!(export.characters[0].sheet, sheet());

    let export = export.validated().unwrap();
    let imported = db
        .import_campaign(&export, &HashMap::new(), &gm)
        .await
        .unwrap();
    let characters = db.characters(imported.id).await.unwrap();
    assert_eq!(characters[0].character.sheet, sheet());
}
