//! Export et import d'une campagne avec ses règles (statistiques, compétences,
//! objets, dés), les fiches de ses personnages et son journal.

use std::collections::HashMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use jdr_core::{
    AbilityDraft, AbilityKind, CampaignDraft, CampaignExport, CampaignId, CharacterAbility,
    CharacterDraft, CharacterProfile, CharacterStat, DicePreset, DiceRules, ImageFormat, ImageInfo,
    InventoryEntryDraft, ItemCategory, ItemDraft, JournalCategory, JournalEntryDraft,
    JournalVisibility, MembershipStatus, RankDraft, RankScaleDraft, StatDraft, StatModifier,
    StatsDraft, User,
};
use jdr_db::{Database, JournalReader, NewImage, NewJournalEntry};

fn image(content: &[u8]) -> NewImage {
    let hex: String = content.iter().map(|b| format!("{b:02x}")).collect();
    NewImage {
        info: ImageInfo {
            format: ImageFormat::Png,
            width: 4,
            height: 3,
            byte_size: content.len() as u64,
        },
        sha256: format!("{hex:0<64}"),
        data: content.to_vec(),
    }
}

/// Images d'un export, telles que le serveur les aurait vérifiées.
fn decoded_images(export: &CampaignExport) -> HashMap<String, NewImage> {
    export
        .images
        .iter()
        .map(|exported| {
            let image = image(&BASE64.decode(&exported.data).unwrap());
            assert_eq!(image.sha256, exported.sha256);
            (exported.sha256.clone(), image)
        })
        .collect()
}

fn rank(name: &str) -> RankDraft {
    RankDraft {
        name: name.into(),
        ..RankDraft::default()
    }
}

/// Le journal tel que le MJ le lit, du plus ancien au plus récent : (titre,
/// personnage, auteur).
async fn journal_titles(
    db: &Database,
    campaign: CampaignId,
) -> Vec<(String, Option<String>, String)> {
    let mut entries = db
        .journal(campaign, JournalReader::GameMaster)
        .await
        .unwrap();
    entries.reverse();
    entries
        .into_iter()
        .map(|entry| (entry.title, entry.character_name, entry.author_name))
        .collect()
}

/// Nom, couleur et valeur interne d'un rang.
type RankShape = (String, String, Option<i32>);

struct Table {
    db: Database,
    gm: User,
    campaign: CampaignId,
}

/// Une campagne qui a tout : une seconde échelle, des statistiques en système
/// hybride, une compétence avec maîtrise, une épée illustrée qui s'équipe en
/// main principale, donne de la Force et confère la compétence, des lancers
/// prédéfinis, un personnage complet et un journal.
async fn rich_campaign() -> Table {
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

    let mastery = db
        .create_rank_scale(
            campaign,
            &RankScaleDraft {
                name: "Maîtrise".into(),
                ranks: vec![rank("Novice"), rank("Adepte"), rank("Maître")],
            },
        )
        .await
        .unwrap();
    let sheet = db.stat_sheet(campaign).await.unwrap();
    let mut stats: Vec<StatDraft> = sheet
        .stats
        .iter()
        .map(|stat| StatDraft {
            id: Some(stat.id),
            name: stat.name.clone(),
            description: stat.description.clone(),
            scale: stat.scale,
        })
        .collect();
    stats.push(StatDraft {
        id: None,
        name: "Magie".into(),
        description: "Le don.".into(),
        scale: mastery,
    });
    db.set_stats(
        campaign,
        &StatsDraft {
            internal_values: true,
            stats,
        },
    )
    .await
    .unwrap();
    let sheet = db.stat_sheet(campaign).await.unwrap();

    let fencing = db
        .create_ability(
            campaign,
            &AbilityDraft {
                kind: AbilityKind::Skill,
                name: "Escrime".into(),
                description: "Se battre à l'épée.".into(),
                scale: Some(mastery),
                open_to_players: true,
            },
        )
        .await
        .unwrap();

    let slots = db.equipment_slots(campaign).await.unwrap();
    let hand = slots
        .iter()
        .find(|slot| slot.name == "Main principale")
        .unwrap();
    let strength = sheet
        .stats
        .iter()
        .find(|stat| stat.name == "Force")
        .unwrap();
    let sword = db
        .create_item(
            campaign,
            &ItemDraft {
                name: "Épée longue".into(),
                properties: vec!["Tranchant".into()],
                slots: vec![hand.id],
                modifiers: vec![StatModifier {
                    stat: strength.id,
                    ranks: 1,
                    value: 3,
                }],
                grants: vec![fencing.id],
                ..ItemDraft::new(ItemCategory::Weapon)
            },
        )
        .await
        .unwrap();
    db.set_item_image(campaign, sword.id, Some(&image(b"epee")))
        .await
        .unwrap();
    let potion = db
        .create_item(
            campaign,
            &ItemDraft {
                name: "Potion".into(),
                ..ItemDraft::new(ItemCategory::Consumable)
            },
        )
        .await
        .unwrap();
    db.set_dice_rules(
        campaign,
        &DiceRules {
            presets: vec![DicePreset {
                name: "Attaque".into(),
                expression: "1d20+5".into(),
                for_players: false,
            }],
            players_roll_privately: false,
        },
    )
    .await
    .unwrap();

    let elara = db
        .create_character(
            campaign,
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
    let scale = sheet.scale(strength.scale).unwrap();
    let magic = sheet
        .stats
        .iter()
        .find(|stat| stat.name == "Magie")
        .unwrap();
    let adept = sheet.scale(mastery).unwrap().ranks[1].id;
    db.set_character_stats(
        campaign,
        elara.id,
        &[
            CharacterStat {
                stat: strength.id,
                rank: Some(scale.ranks[7].id),
                value: Some(42),
            },
            CharacterStat {
                stat: magic.id,
                rank: Some(adept),
                value: None,
            },
        ],
    )
    .await
    .unwrap();
    db.set_character_abilities(
        campaign,
        elara.id,
        &[CharacterAbility {
            ability: fencing.id,
            rank: Some(sheet.scale(mastery).unwrap().ranks[2].id),
            value: Some(7),
            note: "École du Nord".into(),
        }],
    )
    .await
    .unwrap();
    db.set_inventory(
        campaign,
        elara.id,
        &[
            InventoryEntryDraft {
                id: None,
                item: potion.id,
                rarity: None,
                quality: None,
                used: 0,
                quantity: 3,
                note: "Au fond du sac".into(),
                slot: None,
            },
            InventoryEntryDraft {
                id: None,
                item: sword.id,
                rarity: None,
                quality: None,
                used: 0,
                quantity: 1,
                note: String::new(),
                slot: Some(hand.id),
            },
        ],
    )
    .await
    .unwrap();

    // Journal : une publication pour la table, une pour Elara seule, une note
    // publique d'Alice et une note privée d'Alice.
    let alice = db.create_player("Alice").await.unwrap();
    db.request_membership(campaign, alice.id, MembershipStatus::Approved)
        .await
        .unwrap();
    db.set_character_owner(campaign, elara.id, Some(alice.id))
        .await
        .unwrap();
    let write = |author: &'static str, title: &'static str, character, visibility| {
        let mut draft = JournalEntryDraft::new(character, JournalCategory::Note);
        draft.title = title.into();
        draft.visibility = visibility;
        (author, draft)
    };
    for (author, draft) in [
        write("gm", "Le bal approche", None, JournalVisibility::Public),
        write(
            "gm",
            "Une lettre pour Elara",
            Some(elara.id),
            JournalVisibility::Private,
        ),
        write(
            "alice",
            "Le meunier ment",
            Some(elara.id),
            JournalVisibility::Public,
        ),
        write(
            "alice",
            "Mon secret",
            Some(elara.id),
            JournalVisibility::Private,
        ),
    ] {
        let (writer, by_game_master) = if author == "gm" {
            (&gm, true)
        } else {
            (&alice, false)
        };
        db.create_journal_entry(NewJournalEntry {
            campaign,
            author: writer,
            by_game_master,
            draft: &draft.normalized().unwrap(),
        })
        .await
        .unwrap();
    }
    Table { db, gm, campaign }
}

#[tokio::test]
async fn rules_sheets_and_journal_survive_export_and_import() {
    let Table { db, gm, campaign } = rich_campaign().await;
    let export = db.export_campaign(campaign, "tests").await.unwrap();

    // Jamais les notes privées des joueurs.
    let titles: Vec<&str> = export.journal.iter().map(|e| e.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Le bal approche",
            "Une lettre pour Elara",
            "Le meunier ment"
        ]
    );
    assert!(
        !serde_json::to_string(&export)
            .unwrap()
            .contains("Mon secret")
    );

    let json = serde_json::to_vec(&export).unwrap();
    let export: CampaignExport = serde_json::from_slice(&json).unwrap();
    let export = export.validated().unwrap();
    let imported = db
        .import_campaign(&export, &decoded_images(&export), &gm)
        .await
        .unwrap()
        .id;

    // Règles.
    let (before, after) = (
        db.stat_sheet(campaign).await.unwrap(),
        db.stat_sheet(imported).await.unwrap(),
    );
    assert!(after.internal_values);
    let shape = |sheet: &jdr_core::StatSheet| {
        let scales: Vec<(String, Vec<RankShape>)> = sheet
            .scales
            .iter()
            .map(|scale| {
                (
                    scale.name.clone(),
                    scale
                        .ranks
                        .iter()
                        .map(|rank| (rank.name.clone(), rank.color.clone(), rank.value))
                        .collect(),
                )
            })
            .collect();
        let stats: Vec<(String, String)> = sheet
            .stats
            .iter()
            .map(|stat| {
                (
                    stat.name.clone(),
                    sheet.scale(stat.scale).unwrap().name.clone(),
                )
            })
            .collect();
        (scales, stats)
    };
    assert_eq!(shape(&after), shape(&before));

    let abilities = db.abilities(imported).await.unwrap();
    assert_eq!(abilities.len(), 1);
    assert_eq!(abilities[0].name, "Escrime");
    assert!(abilities[0].open_to_players);
    assert_eq!(
        after.scale(abilities[0].scale.unwrap()).unwrap().name,
        "Maîtrise"
    );

    let slots = db.equipment_slots(imported).await.unwrap();
    let names: Vec<String> = slots.iter().map(|slot| slot.name.clone()).collect();
    let before_slots: Vec<String> = db
        .equipment_slots(campaign)
        .await
        .unwrap()
        .into_iter()
        .map(|slot| slot.name)
        .collect();
    assert_eq!(names, before_slots);

    let items = db.items(imported).await.unwrap();
    let sword = items
        .iter()
        .find(|item| item.name == "Épée longue")
        .unwrap();
    assert_eq!(sword.properties, ["Tranchant"]);
    let slot_name = |id| {
        slots
            .iter()
            .find(|slot| slot.id == id)
            .unwrap()
            .name
            .clone()
    };
    assert_eq!(slot_name(sword.slots[0]), "Main principale");
    assert_eq!(after.stat(sword.modifiers[0].stat).unwrap().name, "Force");
    assert_eq!((sword.modifiers[0].ranks, sword.modifiers[0].value), (1, 3));
    assert_eq!(sword.grants, [abilities[0].id]);
    let picture = db.image(sword.image.unwrap()).await.unwrap();
    assert_eq!(picture.campaign_id, imported);
    assert_eq!(db.image_data(&picture).await.unwrap(), b"epee".to_vec());

    assert_eq!(
        db.dice_rules(imported).await.unwrap(),
        db.dice_rules(campaign).await.unwrap()
    );

    // Fiche d'Elara.
    let elara = db.characters(imported).await.unwrap()[0].character.clone();
    assert_eq!(elara.owner, None);
    let lines = after.lines(&db.character_stats(imported, elara.id).await.unwrap());
    let rank_of = |name: &str| {
        lines
            .iter()
            .find(|line| line.name == name)
            .and_then(|line| line.rank.as_ref())
            .map(|rank| rank.name.clone())
    };
    let original = before.lines(
        &db.character_stats(
            campaign,
            db.characters(campaign).await.unwrap()[0].character.id,
        )
        .await
        .unwrap(),
    );
    let original_force = original
        .iter()
        .find(|line| line.name == "Force")
        .and_then(|line| line.rank.clone())
        .unwrap()
        .name;
    assert_eq!(rank_of("Force"), Some(original_force));
    assert_eq!(rank_of("Magie").as_deref(), Some("Adepte"));
    let values = db.character_stats(imported, elara.id).await.unwrap();
    assert!(values.iter().any(|value| value.value == Some(42)));

    let owned = db.character_abilities(imported, elara.id).await.unwrap();
    assert_eq!(owned.len(), 1);
    assert_eq!(owned[0].note, "École du Nord");
    assert_eq!(owned[0].value, Some(7));
    let mastery = after.scale(abilities[0].scale.unwrap()).unwrap();
    assert_eq!(
        mastery.rank(owned[0].rank.unwrap()).unwrap().1.name,
        "Maître"
    );

    let inventory = db.inventory(imported, elara.id).await.unwrap();
    let item_name = |id| {
        items
            .iter()
            .find(|item| item.id == id)
            .unwrap()
            .name
            .clone()
    };
    assert_eq!(inventory.len(), 2);
    assert_eq!(item_name(inventory[0].item), "Potion");
    assert_eq!(inventory[0].quantity, 3);
    assert_eq!(inventory[0].note, "Au fond du sac");
    assert_eq!(inventory[0].slot, None);
    assert_eq!(item_name(inventory[1].item), "Épée longue");
    assert_eq!(slot_name(inventory[1].slot.unwrap()), "Main principale");

    // Journal : même ordre, mêmes auteurs ; le MJ garde la main sur ses
    // publications.
    assert_eq!(
        journal_titles(&db, imported).await,
        [
            ("Le bal approche".to_owned(), None, gm.display_name.clone()),
            (
                "Une lettre pour Elara".to_owned(),
                Some("Elara".to_owned()),
                gm.display_name.clone()
            ),
            (
                "Le meunier ment".to_owned(),
                Some("Elara".to_owned()),
                "Alice".to_owned()
            ),
        ]
    );
    let entries = db
        .journal(imported, JournalReader::GameMaster)
        .await
        .unwrap();
    assert!(entries.iter().all(|entry| entry.author.is_none()));
    let letter = entries
        .iter()
        .find(|entry| entry.title == "Une lettre pour Elara")
        .unwrap();
    assert!(letter.editable_by_game_master());
    assert_eq!(letter.visibility, JournalVisibility::Private);
}

#[tokio::test]
async fn a_file_without_rules_gets_the_default_ones() {
    let Table { db, gm, campaign } = rich_campaign().await;
    let mut export = db.export_campaign(campaign, "tests").await.unwrap();
    // Un fichier d'une version antérieure : ni règles, ni fiches, ni journal.
    export.rules = None;
    export.journal.clear();
    for character in &mut export.characters {
        character.stats.clear();
        character.abilities.clear();
        character.inventory.clear();
    }
    let export = export.validated().unwrap();
    let imported = db
        .import_campaign(&export, &decoded_images(&export), &gm)
        .await
        .unwrap()
        .id;

    let sheet = db.stat_sheet(imported).await.unwrap();
    assert_eq!(sheet.scales.len(), 1);
    assert_eq!(sheet.stats.len(), 13);
    assert!(!sheet.internal_values);
    assert_eq!(db.equipment_slots(imported).await.unwrap().len(), 8);
    assert!(db.abilities(imported).await.unwrap().is_empty());
    assert!(db.items(imported).await.unwrap().is_empty());
    assert_eq!(db.dice_rules(imported).await.unwrap(), DiceRules::default());
    // Ni magie ni états dans le fichier : ceux de départ.
    assert_eq!(
        db.schools(imported).await.unwrap().len(),
        jdr_core::magic::DEFAULT_SCHOOLS.len()
    );
    assert_eq!(
        db.states(imported).await.unwrap().len(),
        jdr_core::states::DEFAULT_STATES.len()
    );
}
