//! Tests des raretés, variantes, qualités d'exemplaire et charges.

use std::collections::HashMap;

use jdr_core::inventory::INVENTORY_MAX;
use jdr_core::pack::PackManifest;
use jdr_core::rarity::default_rarities;
use jdr_core::{
    AbilityDraft, AbilityKind, CampaignDraft, CampaignExport, CampaignId, CharacterDraft,
    CharacterId, CharacterKind, CharacterProfile, CharacterRole, InventoryEntryDraft, ItemCategory,
    ItemDefinition, ItemDraft, ItemPick, ItemVariant, QualitiesDraft, QualityDraft, RaritiesDraft,
    Rarity, RarityDraft, RarityId, StatModifier, TemplateCopies,
};
use jdr_db::{Database, DbError};
use sqlx::{ConnectOptions, Connection};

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

fn named(name: &str) -> CharacterDraft {
    CharacterDraft {
        profile: CharacterProfile {
            name: name.into(),
            ..CharacterProfile::default()
        },
        ..CharacterDraft::default()
    }
}

async fn character(db: &Database, campaign: CampaignId, name: &str) -> CharacterId {
    db.create_character(campaign, &named(name))
        .await
        .unwrap()
        .id
}

fn rarity<'a>(rarities: &'a [Rarity], name: &str) -> &'a Rarity {
    rarities.iter().find(|rarity| rarity.name == name).unwrap()
}

/// Une dague commune qui donne un rang de Force, existe en rare, et porte
/// trois charges.
async fn dagger(db: &Database, campaign: CampaignId) -> ItemDefinition {
    let rarities = db.rarities(campaign).await.unwrap();
    let strength = db.stat_sheet(campaign).await.unwrap().stats[0].id;
    let hand = db.equipment_slots(campaign).await.unwrap();
    let hand = hand.iter().find(|s| s.name == "Main principale").unwrap();
    let mut draft = ItemDraft::new(ItemCategory::Weapon);
    draft.name = "Dague".into();
    draft.value = Some("10".parse().unwrap());
    draft.charges = Some(3);
    draft.slots = vec![hand.id];
    draft.modifiers = vec![StatModifier {
        stat: strength,
        ranks: 1,
        value: 0,
    }];
    draft.variants = vec![ItemVariant::new(rarity(&rarities, "Rare").id)];
    db.create_item(campaign, &draft).await.unwrap()
}

fn curse(stat: jdr_core::StatId) -> QualityDraft {
    QualityDraft {
        name: "Maudit".into(),
        color: "#aa3333".into(),
        description: "Il murmure la nuit.".into(),
        price: "0,5".parse().unwrap(),
        modifiers: vec![StatModifier {
            stat,
            ranks: -2,
            value: 0,
        }],
        ..QualityDraft::new()
    }
}

#[tokio::test]
async fn a_campaign_from_version_1_0_keeps_its_rarities() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("jdr-tool.db");
    // La 1.0 connaissait vingt migrations.
    jdr_db::testing::create_older_database(&path, 20)
        .await
        .unwrap();
    let mut conn = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(&path)
        .connect()
        .await
        .unwrap();
    for statement in [
        "INSERT INTO campaigns (id, name, access_code, status, created_at, updated_at) VALUES \
         ('01a25a00-3422-7156-95e5-3239c0f21f17', 'Ancienne', 'ABCDEFGH', 'active', \
          '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'), \
         ('01a25a00-3422-7156-95e5-3239c0f21f18', 'Vide', 'ABCDEFGJ', 'active', \
          '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        "INSERT INTO item_definitions \
             (id, campaign_id, category, name, rarity, created_at, updated_at) VALUES \
         ('01a25a00-3422-7156-95e5-000000000001', '01a25a00-3422-7156-95e5-3239c0f21f17', \
          'weapon', 'Dague', 'common', 'x', 'x'), \
         ('01a25a00-3422-7156-95e5-000000000002', '01a25a00-3422-7156-95e5-3239c0f21f17', \
          'weapon', 'Épée', 'legendary', 'x', 'x'), \
         ('01a25a00-3422-7156-95e5-000000000003', '01a25a00-3422-7156-95e5-3239c0f21f17', \
          'weapon', 'Hache', 'uncommon', 'x', 'x')",
    ] {
        sqlx::query(statement).execute(&mut conn).await.unwrap();
    }
    conn.close().await.unwrap();

    let db = Database::open(&path).await.unwrap();
    let mut seen = Vec::new();
    for campaign in db.campaigns().await.unwrap() {
        let rarities = db.rarities(campaign.id).await.unwrap();
        let drafts: Vec<RarityDraft> = rarities
            .iter()
            .map(|rarity| RarityDraft {
                id: None,
                ..RarityDraft::from(rarity)
            })
            .collect();
        assert_eq!(drafts, default_rarities(), "les mêmes que pour une neuve");
        for item in db.items(campaign.id).await.unwrap() {
            let name = &rarities.iter().find(|r| r.id == item.rarity).unwrap().name;
            seen.push(format!("{} {name}", item.name));
            assert_eq!(item.charges, None);
            assert!(item.variants.is_empty());
        }
    }
    seen.sort();
    assert_eq!(
        seen,
        ["Dague Commun", "Hache Peu commun", "Épée Légendaire"]
    );
    db.close().await;
}

#[tokio::test]
async fn the_game_master_reshapes_rarities() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "La Marche grise").await;
    let other = campaign(&db, "Autre").await;
    let before = db.rarities(id).await.unwrap();
    let dagger = dagger(&db, id).await;
    let (common, rare) = (rarity(&before, "Commun").id, rarity(&before, "Rare").id);
    assert_eq!(dagger.rarity, common, "la plus courante, par défaut");
    assert_eq!(dagger.variants, [ItemVariant::new(rare)]);

    // Une variante fixée à la main, relue telle quelle.
    let strength = dagger.modifiers[0].stat;
    let sight = db
        .create_ability(
            id,
            &AbilityDraft {
                kind: AbilityKind::Racial,
                name: "Vision nocturne".into(),
                description: String::new(),
                scale: None,
                open_to_players: false,
            },
        )
        .await
        .unwrap();
    let mut draft = dagger.draft();
    draft.variants[0] = ItemVariant {
        rarity: rare,
        name: "Croc de nuit".into(),
        value: Some("95,5".parse().unwrap()),
        effects: "Luit dans le noir.".into(),
        modifiers: Some(vec![StatModifier {
            stat: strength,
            ranks: 3,
            value: 0,
        }]),
        grants: vec![sight.id],
    };
    let stored = db.update_item(id, dagger.id, &draft).await.unwrap();
    assert_eq!(stored.variants, draft.variants);
    // Des effets fixés à « aucun » ne sont pas des effets calculés.
    draft.variants[0].modifiers = Some(Vec::new());
    let stored = db.update_item(id, dagger.id, &draft).await.unwrap();
    assert_eq!(stored.variants[0].modifiers, Some(Vec::new()));

    let elara = character(&db, id, "Elara").await;
    let pick = |rarity: Option<RarityId>| ItemPick {
        rarity,
        ..dagger.id.into()
    };
    db.give_item(id, pick(Some(rare)), elara, 1).await.unwrap();
    // Donner la rareté de base, c'est donner l'objet lui-même.
    db.give_item(id, pick(Some(common)), elara, 1)
        .await
        .unwrap();
    let inventory = db.give_item(id, pick(None), elara, 1).await.unwrap();
    let shape: Vec<_> = inventory.iter().map(|e| (e.rarity, e.quantity)).collect();
    assert_eq!(shape, [(Some(rare), 1), (None, 2)]);
    // Elle n'existe pas en épique.
    assert!(matches!(
        db.give_item(id, pick(Some(rarity(&before, "Épique").id)), elara, 1)
            .await,
        Err(DbError::NotFound)
    ));

    // Renommer, réordonner, ajouter : les objets suivent.
    let mut drafts: Vec<RarityDraft> = before.iter().map(Into::into).collect();
    drafts.retain(|r| r.id == Some(common) || r.id == Some(rare));
    drafts[0].name = "Ordinaire".into();
    drafts.insert(
        0,
        RarityDraft {
            id: None,
            name: "Médiocre".into(),
            color: String::new(),
            effects: "0,5".parse().unwrap(),
            price: "0,25".parse().unwrap(),
            frequency: 40,
        },
    );
    let after = db
        .set_rarities(id, &RaritiesDraft { rarities: drafts })
        .await
        .unwrap();
    let names: Vec<&str> = after.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Médiocre", "Ordinaire", "Rare"]);
    assert_eq!(after[0].effects.to_string(), "0,5");
    assert_eq!(after[1].id, common);
    let item = &db.items(id).await.unwrap()[0];
    assert_eq!((item.rarity, item.variants.len()), (common, 1));

    // Supprimer la rareté de base et celle de la variante : il reste un
    // objet de la plus courante, et des exemplaires ordinaires.
    let after = db
        .set_rarities(
            id,
            &RaritiesDraft {
                rarities: vec![(&after[0]).into()],
            },
        )
        .await
        .unwrap();
    let item = &db.items(id).await.unwrap()[0];
    assert_eq!(item.rarity, after[0].id);
    assert!(item.variants.is_empty());
    let inventory = db.inventory(id, elara).await.unwrap();
    assert!(inventory.iter().all(|entry| entry.rarity.is_none()));
    assert_eq!(db.rarities(other).await.unwrap().len(), 6, "à part");
}

#[tokio::test]
async fn copies_have_a_quality_and_charges() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "La Marche grise").await;
    let dagger = dagger(&db, id).await;
    let strength = dagger.modifiers[0].stat;
    assert!(db.item_qualities(id).await.unwrap().is_empty());
    let qualities = db
        .set_item_qualities(
            id,
            &QualitiesDraft {
                qualities: vec![curse(strength)],
            },
        )
        .await
        .unwrap();
    assert_eq!(qualities[0].description, "Il murmure la nuit.");
    assert_eq!(qualities[0].modifiers[0].ranks, -2);
    let cursed = qualities[0].id;

    // Des exemplaires maudits ne rejoignent pas les autres.
    let elara = character(&db, id, "Elara").await;
    db.give_item(id, dagger.id.into(), elara, 3).await.unwrap();
    let pick = ItemPick {
        quality: Some(cursed),
        ..dagger.id.into()
    };
    let inventory = db.give_item(id, pick, elara, 1).await.unwrap();
    assert_eq!(inventory.len(), 2);
    assert_eq!(inventory[1].quality, Some(cursed));
    assert_eq!(db.quality_usage(id).await.unwrap()[&cursed], 1);

    // Une charge d'une pile équipée : l'exemplaire se sépare et reste en main.
    let mut entries: Vec<InventoryEntryDraft> = inventory.iter().map(Into::into).collect();
    entries[0].slot = Some(dagger.slots[0]);
    entries[0].note = "Trouvées au col".into();
    let inventory = db.set_inventory(id, elara, &entries).await.unwrap();
    let used = db
        .use_item_charge(id, elara, inventory[0].id)
        .await
        .unwrap();
    let shape: Vec<_> = used
        .iter()
        .map(|e| (e.quantity, e.used, e.slot.is_some(), e.note.as_str()))
        .collect();
    assert_eq!(
        shape,
        [
            (1, 1, true, "Trouvées au col"),
            (2, 0, false, "Trouvées au col"),
            (1, 0, false, ""),
        ]
    );
    assert_eq!(used[0].id, inventory[0].id);
    for expected in [2, 3] {
        let used = db
            .use_item_charge(id, elara, inventory[0].id)
            .await
            .unwrap();
        assert_eq!((used.len(), used[0].used), (3, expected));
    }
    assert!(matches!(
        db.use_item_charge(id, elara, inventory[0].id).await,
        Err(DbError::Conflict)
    ));
    let gorm = character(&db, id, "Gorm").await;
    assert!(matches!(
        db.use_item_charge(id, gorm, inventory[0].id).await,
        Err(DbError::NotFound)
    ));
    // Un don ne complète pas une dague entamée.
    let given = db.give_item(id, dagger.id.into(), elara, 1).await.unwrap();
    assert_eq!(given.len(), 4);

    // Moins de charges au catalogue : personne n'en a dépensé davantage.
    let mut draft = dagger.draft();
    draft.charges = Some(2);
    db.update_item(id, dagger.id, &draft).await.unwrap();
    assert_eq!(db.inventory(id, elara).await.unwrap()[0].used, 2);
    draft.charges = None;
    db.update_item(id, dagger.id, &draft).await.unwrap();
    let inventory = db.inventory(id, elara).await.unwrap();
    assert!(inventory.iter().all(|entry| entry.used == 0));
    assert!(matches!(
        db.use_item_charge(id, elara, inventory[0].id).await,
        Err(DbError::Conflict)
    ));

    // La qualité disparaît : l'exemplaire redevient ordinaire.
    db.set_item_qualities(id, &QualitiesDraft { qualities: vec![] })
        .await
        .unwrap();
    let inventory = db.inventory(id, elara).await.unwrap();
    assert_eq!(inventory.len(), 4);
    assert!(inventory.iter().all(|entry| entry.quality.is_none()));
}

#[tokio::test]
async fn a_full_bag_cannot_split_a_stack() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "La Marche grise").await;
    let dagger = dagger(&db, id).await;
    let elara = character(&db, id, "Elara").await;
    let entries: Vec<InventoryEntryDraft> = (0..INVENTORY_MAX)
        .map(|n| InventoryEntryDraft {
            id: None,
            item: dagger.id,
            rarity: None,
            quality: None,
            used: 0,
            quantity: 2,
            note: format!("n° {n}"),
            slot: None,
        })
        .collect();
    let inventory = db.set_inventory(id, elara, &entries).await.unwrap();
    assert!(matches!(
        db.use_item_charge(id, elara, inventory[0].id).await,
        Err(DbError::Conflict)
    ));
    assert_eq!(
        db.inventory(id, elara).await.unwrap(),
        inventory,
        "rien n'a changé"
    );
}

/// Les noms de ce que porte un personnage : objet, rareté, qualité, charges
/// dépensées.
async fn belongings(
    db: &Database,
    campaign: CampaignId,
    character: CharacterId,
) -> Vec<(String, Option<String>, Option<String>, u32)> {
    let rarities = db.rarities(campaign).await.unwrap();
    let qualities = db.item_qualities(campaign).await.unwrap();
    let items = db.items(campaign).await.unwrap();
    db.inventory(campaign, character)
        .await
        .unwrap()
        .into_iter()
        .map(|entry| {
            let name = |id| rarities.iter().find(|r| r.id == id).unwrap().name.clone();
            let quality = |id| qualities.iter().find(|q| q.id == id).unwrap().name.clone();
            (
                items
                    .iter()
                    .find(|i| i.id == entry.item)
                    .unwrap()
                    .name
                    .clone(),
                entry.rarity.map(name),
                entry.quality.map(quality),
                entry.used,
            )
        })
        .collect()
}

/// Elara, avec une dague rare, maudite et entamée.
async fn cursed_elara(db: &Database, id: CampaignId) -> (ItemDefinition, CharacterId) {
    let dagger = dagger(db, id).await;
    let qualities = db
        .set_item_qualities(
            id,
            &QualitiesDraft {
                qualities: vec![curse(dagger.modifiers[0].stat)],
            },
        )
        .await
        .unwrap();
    let elara = character(db, id, "Elara").await;
    db.set_inventory(
        id,
        elara,
        &[InventoryEntryDraft {
            id: None,
            item: dagger.id,
            rarity: Some(dagger.variants[0].rarity),
            quality: Some(qualities[0].id),
            used: 2,
            quantity: 1,
            note: String::new(),
            slot: None,
        }],
    )
    .await
    .unwrap();
    (dagger, elara)
}

fn line(name: &str, rarity: &str) -> (String, Option<String>, Option<String>, u32) {
    (name.into(), Some(rarity.into()), Some("Maudit".into()), 2)
}

#[tokio::test]
async fn a_transferred_character_keeps_the_nature_of_each_copy() {
    let db = Database::in_memory().await.unwrap();
    let from = campaign(&db, "La Marche grise").await;
    let to = campaign(&db, "Les Terres brûlées").await;
    let (_, elara) = cursed_elara(&db, from).await;
    // Là-bas, trois raretés seulement : « Rare » y tient la troisième place.
    let theirs = ["Banal", "Notable", "Fabuleux"].map(|name| RarityDraft {
        id: None,
        name: name.into(),
        ..default_rarities()[0].clone()
    });
    db.set_rarities(
        to,
        &RaritiesDraft {
            rarities: theirs.into(),
        },
    )
    .await
    .unwrap();
    db.transfer_character(from, elara, to).await.unwrap();
    assert_eq!(
        belongings(&db, to, elara).await,
        [line("Dague", "Fabuleux")]
    );
    let quality = &db.item_qualities(to).await.unwrap()[0];
    let strength = db.stat_sheet(to).await.unwrap().stats[0].id;
    assert_eq!(quality.modifiers[0].stat, strength);
    assert_eq!(quality.price.to_string(), "0,5");

    // Une dague sans variante l'attend dans une troisième campagne.
    let last = campaign(&db, "Le Val").await;
    let mut plain = ItemDraft::new(ItemCategory::Weapon);
    plain.name = "dague".into();
    db.create_item(last, &plain).await.unwrap();
    db.transfer_character(to, elara, last).await.unwrap();
    assert_eq!(
        belongings(&db, last, elara).await,
        [("dague".to_owned(), None, Some("Maudit".to_owned()), 0)]
    );
}

#[tokio::test]
async fn rarities_survive_export_and_import() {
    let db = Database::in_memory().await.unwrap();
    let gm = db.ensure_gm_account().await.unwrap();
    let id = campaign(&db, "La Marche grise").await;
    cursed_elara(&db, id).await;
    let mut drafts: Vec<RarityDraft> = db
        .rarities(id)
        .await
        .unwrap()
        .iter()
        .map(Into::into)
        .collect();
    drafts.truncate(3);
    drafts[2].name = "Étrange".into();
    db.set_rarities(id, &RaritiesDraft { rarities: drafts })
        .await
        .unwrap();

    let export = db.export_campaign(id, "tests").await.unwrap();
    let json = serde_json::to_vec(&export).unwrap();
    let export: CampaignExport = serde_json::from_slice(&json).unwrap();
    let export = export.validated().unwrap();
    let copy = db
        .import_campaign(&export, &HashMap::new(), &gm)
        .await
        .unwrap()
        .id;
    let names: Vec<String> = db
        .rarities(copy)
        .await
        .unwrap()
        .into_iter()
        .map(|r| r.name)
        .collect();
    assert_eq!(names, ["Commun", "Peu commun", "Étrange"]);
    let elara = db.characters(copy).await.unwrap()[0].character.id;
    assert_eq!(
        belongings(&db, copy, elara).await,
        [line("Dague", "Étrange")]
    );

    // Un fichier de la 1.0, sans raretés : celles de départ.
    let mut old = export.clone();
    let rules = old.rules.as_mut().unwrap();
    rules.rarities = None;
    rules.qualities.clear();
    rules.items[0].rarity_at = None;
    rules.items[0].variants.clear();
    rules.items[0].rarity = jdr_core::export::RarityCode::Epic;
    old.characters[0].inventory.clear();
    let old = old.validated().unwrap();
    let copy = db
        .import_campaign(&old, &HashMap::new(), &gm)
        .await
        .unwrap()
        .id;
    let rarities = db.rarities(copy).await.unwrap();
    assert_eq!(rarities.len(), 6);
    assert_eq!(
        db.items(copy).await.unwrap()[0].rarity,
        rarity(&rarities, "Épique").id
    );
}

#[tokio::test]
async fn a_pack_brings_only_the_rarities_it_needs() {
    let db = Database::in_memory().await.unwrap();
    let gm = db.ensure_gm_account().await.unwrap();
    let source = campaign(&db, "Les Marais").await;
    let mut drafts: Vec<RarityDraft> = default_rarities();
    drafts.insert(
        1,
        RarityDraft {
            name: "Trempé".into(),
            ..drafts[0].clone()
        },
    );
    drafts.push(RarityDraft {
        name: "Divin".into(),
        ..drafts[0].clone()
    });
    let rarities = db
        .set_rarities(source, &RaritiesDraft { rarities: drafts })
        .await
        .unwrap();
    let dagger = dagger(&db, source).await;
    let mut draft = dagger.draft();
    draft.variants = vec![ItemVariant::new(rarity(&rarities, "Trempé").id)];
    db.update_item(source, dagger.id, &draft).await.unwrap();
    db.set_item_qualities(
        source,
        &QualitiesDraft {
            qualities: vec![curse(dagger.modifiers[0].stat)],
        },
    )
    .await
    .unwrap();
    let ghoul = db
        .create_character_with_role(
            source,
            &named("Goule"),
            &CharacterRole {
                kind: CharacterKind::Creature,
                ..CharacterRole::default()
            },
        )
        .await
        .unwrap();
    let cursed = db.item_qualities(source).await.unwrap()[0].id;
    db.set_inventory(
        source,
        ghoul.id,
        &[InventoryEntryDraft {
            id: None,
            item: dagger.id,
            rarity: Some(rarity(&rarities, "Trempé").id),
            quality: Some(cursed),
            used: 2,
            quantity: 1,
            note: String::new(),
            slot: Some(dagger.slots[0]),
        }],
    )
    .await
    .unwrap();
    let manifest = PackManifest {
        id: uuid::Uuid::from_u128(0x77),
        name: "Bestiaire".into(),
        version: "1.0".into(),
        author: "BlaMacfly".into(),
        description: String::new(),
        license: "CC BY 4.0".into(),
    };
    let pack = db
        .export_content_pack(source, manifest, &[ghoul.id], "essai")
        .await
        .unwrap()
        .validated()
        .unwrap();
    assert_eq!(pack.contents().rarities, 8);
    assert_eq!(pack.contents().qualities, 1);

    let target = campaign(&db, "Le Val").await;
    let report = db
        .apply_content_pack(target, &pack, &HashMap::new(), &gm)
        .await
        .unwrap();
    assert_eq!(report.added.rarities, 1);
    assert_eq!(report.added.qualities, 1);
    let names: Vec<String> = db
        .rarities(target)
        .await
        .unwrap()
        .into_iter()
        .map(|r| r.name)
        .collect();
    assert_eq!(
        names[..3],
        ["Commun", "Trempé", "Peu commun"],
        "à son rang, sans « Divin »"
    );
    assert_eq!(names.len(), 7);
    let theirs = db.characters(target).await.unwrap()[0].character.id;
    assert_eq!(
        belongings(&db, target, theirs).await,
        [line("Dague", "Trempé")]
    );

    // Une campagne qui a déjà sa dague la garde : celle de la goule s'y plie.
    let last = campaign(&db, "La Côte").await;
    let mut plain = ItemDraft::new(ItemCategory::Weapon);
    plain.name = "Dague".into();
    db.create_item(last, &plain).await.unwrap();
    let report = db
        .apply_content_pack(last, &pack, &HashMap::new(), &gm)
        .await
        .unwrap();
    assert_eq!(report.added.rarities, 0);
    let theirs = db.characters(last).await.unwrap()[0].character.id;
    let inventory = db.inventory(last, theirs).await.unwrap();
    assert_eq!(
        (inventory[0].rarity, inventory[0].used, inventory[0].slot),
        (None, 0, None)
    );
    assert!(inventory[0].quality.is_some());
}

#[tokio::test]
async fn a_template_gives_its_copies_to_those_made_from_it() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "La Marche grise").await;
    let (dagger, _) = cursed_elara(&db, id).await;
    let template = db
        .create_character_with_role(
            id,
            &named("Bandit"),
            &CharacterRole {
                kind: CharacterKind::Creature,
                template: true,
                ..CharacterRole::default()
            },
        )
        .await
        .unwrap();
    let cursed = db.item_qualities(id).await.unwrap()[0].id;
    db.set_inventory(
        id,
        template.id,
        &[InventoryEntryDraft {
            id: None,
            item: dagger.id,
            rarity: Some(dagger.variants[0].rarity),
            quality: Some(cursed),
            used: 2,
            quantity: 1,
            note: String::new(),
            slot: None,
        }],
    )
    .await
    .unwrap();
    let made = db
        .copy_template(
            id,
            template.id,
            &TemplateCopies {
                name: "Bandit".into(),
                count: 2,
                kind: CharacterKind::Creature,
            },
        )
        .await
        .unwrap();
    for bandit in made {
        assert_eq!(
            belongings(&db, id, bandit.id).await,
            [line("Dague", "Rare")]
        );
    }
}
