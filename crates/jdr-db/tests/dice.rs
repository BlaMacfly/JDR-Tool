//! Tests des lancers de dés et des règles de lancer.

use jdr_core::dice::DICE_ROLLS_KEPT;
use jdr_core::{
    CampaignDraft, CampaignId, CharacterDraft, CharacterProfile, DicePreset, DiceRules,
    RollVisibility, User,
};
use jdr_db::{Database, DbError, NewRoll, RollViewer};
use jdr_dice::{Expression, Roll};

struct Setup {
    db: Database,
    gm: User,
    campaign: CampaignId,
    alice: User,
    bruno: User,
}

async fn setup() -> Setup {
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
        .unwrap()
        .id;
    let alice = db.create_player("Alice").await.unwrap();
    let bruno = db.create_player("Bruno").await.unwrap();
    Setup {
        db,
        gm,
        campaign,
        alice,
        bruno,
    }
}

/// Lancer aux résultats connus : chaque dé fait `value`.
fn fixed(expression: &str, value: u32) -> Roll {
    Expression::parse(expression).unwrap().roll(&mut |_| value)
}

impl Setup {
    async fn roll(&self, roller: &User, label: &str, visibility: RollVisibility) -> Roll {
        let roll = fixed("1d20+2", 10);
        self.db
            .record_roll(NewRoll {
                campaign: self.campaign,
                roller,
                character: None,
                label,
                visibility,
                roll: &roll,
                shown_expression: None,
            })
            .await
            .unwrap();
        roll
    }

    async fn labels(&self, viewer: RollViewer) -> Vec<String> {
        self.db
            .dice_rolls(self.campaign, viewer, None, 50)
            .await
            .unwrap()
            .into_iter()
            .map(|roll| roll.label)
            .collect()
    }
}

#[tokio::test]
async fn rules_start_with_defaults_and_are_kept() {
    let s = setup().await;
    assert_eq!(
        s.db.dice_rules(s.campaign).await.unwrap(),
        DiceRules::default()
    );

    let rules = DiceRules {
        presets: vec![DicePreset {
            name: "Avantage".into(),
            expression: "2d20kh1".into(),
            for_players: true,
        }],
        players_roll_privately: false,
    };
    s.db.set_dice_rules(s.campaign, &rules).await.unwrap();
    assert_eq!(s.db.dice_rules(s.campaign).await.unwrap(), rules);

    let unknown = CampaignId::new();
    assert!(matches!(
        s.db.dice_rules(unknown).await,
        Err(DbError::NotFound)
    ));
    assert!(matches!(
        s.db.set_dice_rules(unknown, &rules).await,
        Err(DbError::NotFound)
    ));
}

#[tokio::test]
async fn each_one_sees_what_concerns_them() {
    let s = setup().await;
    s.roll(&s.alice, "public d'Alice", RollVisibility::Public)
        .await;
    s.roll(&s.alice, "privé d'Alice", RollVisibility::Private)
        .await;
    s.roll(&s.bruno, "privé de Bruno", RollVisibility::Private)
        .await;
    s.roll(&s.gm, "secret du MJ", RollVisibility::Private).await;
    s.roll(&s.gm, "public du MJ", RollVisibility::Public).await;

    assert_eq!(
        s.labels(RollViewer::Gm).await,
        [
            "public du MJ",
            "secret du MJ",
            "privé de Bruno",
            "privé d'Alice",
            "public d'Alice"
        ]
    );
    assert_eq!(
        s.labels(RollViewer::Player(s.alice.id)).await,
        ["public du MJ", "privé d'Alice", "public d'Alice"]
    );
    assert_eq!(
        s.labels(RollViewer::Player(s.bruno.id)).await,
        ["public du MJ", "privé de Bruno", "public d'Alice"]
    );
}

#[tokio::test]
async fn rolls_keep_their_detail_and_names() {
    let s = setup().await;
    let character =
        s.db.create_character(
            s.campaign,
            &CharacterDraft {
                profile: CharacterProfile {
                    name: "Elara".into(),
                    ..CharacterProfile::default()
                },
                gm_notes: String::new(),
            },
        )
        .await
        .unwrap();
    let roll = fixed("4d6dl1", 3);
    let stored =
        s.db.record_roll(NewRoll {
            campaign: s.campaign,
            roller: &s.alice,
            character: Some(&character),
            label: "Force",
            visibility: RollVisibility::Public,
            roll: &roll,
            shown_expression: None,
        })
        .await
        .unwrap();
    assert_eq!(stored.roll, roll);
    assert_eq!(stored.roll.total, 9);
    assert_eq!(stored.roller_name, "Alice");
    assert!(!stored.by_gm);
    assert_eq!(stored.character_name.as_deref(), Some("Elara"));

    // Le personnage disparaît, son nom reste sur le lancer.
    s.db.delete_character(s.campaign, character.id)
        .await
        .unwrap();
    let after = s.db.dice_roll(s.campaign, stored.id).await.unwrap();
    assert_eq!(after.character_id, None);
    assert_eq!(after.character_name.as_deref(), Some("Elara"));

    let by_gm = s.roll(&s.gm, "MJ", RollVisibility::Public).await;
    let latest = &s
        .db
        .dice_rolls(s.campaign, RollViewer::Gm, None, 1)
        .await
        .unwrap()[0];
    assert!(latest.by_gm);
    assert_eq!(latest.roll, by_gm);
}

#[tokio::test]
async fn pages_go_back_in_time_and_old_rolls_fade() {
    let s = setup().await;
    for index in 0..=DICE_ROLLS_KEPT {
        s.roll(&s.alice, &index.to_string(), RollVisibility::Public)
            .await;
    }
    let all =
        s.db.dice_rolls(s.campaign, RollViewer::Gm, None, DICE_ROLLS_KEPT + 10)
            .await
            .unwrap();
    // Le tout premier lancer a laissé sa place.
    assert_eq!(all.len(), DICE_ROLLS_KEPT as usize);
    assert_eq!(all[0].label, DICE_ROLLS_KEPT.to_string());
    assert_eq!(all.last().unwrap().label, "1");

    let first =
        s.db.dice_rolls(s.campaign, RollViewer::Gm, None, 2)
            .await
            .unwrap();
    let next =
        s.db.dice_rolls(s.campaign, RollViewer::Gm, Some(first[1].id), 2)
            .await
            .unwrap();
    assert_eq!(next[0].label, (DICE_ROLLS_KEPT - 2).to_string());

    // Les lancers disparaissent avec leur campagne.
    s.db.delete_campaign(s.campaign).await.unwrap();
    assert!(
        s.db.dice_rolls(s.campaign, RollViewer::Gm, None, 10)
            .await
            .unwrap()
            .is_empty()
    );
}
