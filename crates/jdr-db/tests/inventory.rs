//! Tests de l'inventaire et de l'équipement : emplacements, catalogue
//! d'objets, inventaires, dons, transfert.

use jdr_core::{
    AbilityDraft, AbilityKind, CampaignDraft, CampaignId, CharacterDraft, CharacterId,
    CharacterProfile, EquipmentSlot, ImageFormat, ImageInfo, InventoryEntry, InventoryEntryDraft,
    ItemCategory, ItemDraft, ItemId, SlotDraft, SlotsDraft, StatModifier,
};
use jdr_db::{Database, DbError, NewImage};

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

async fn character(db: &Database, campaign: CampaignId, name: &str) -> CharacterId {
    db.create_character(
        campaign,
        &CharacterDraft {
            profile: CharacterProfile {
                name: name.into(),
                ..CharacterProfile::default()
            },
            ..CharacterDraft::default()
        },
    )
    .await
    .unwrap()
    .id
}

fn slot<'a>(slots: &'a [EquipmentSlot], name: &str) -> &'a EquipmentSlot {
    slots.iter().find(|slot| slot.name == name).unwrap()
}

fn item(category: ItemCategory, name: &str, slots: &[&EquipmentSlot]) -> ItemDraft {
    let mut draft = ItemDraft::new(category);
    draft.name = name.into();
    draft.slots = slots.iter().map(|slot| slot.id).collect();
    draft
}

fn entry(item: ItemId, quantity: u32, slot: Option<&EquipmentSlot>) -> InventoryEntryDraft {
    InventoryEntryDraft {
        id: None,
        item,
        rarity: None,
        quality: None,
        used: 0,
        quantity,
        note: String::new(),
        slot: slot.map(|slot| slot.id),
    }
}

fn kept(entries: &[InventoryEntry]) -> Vec<InventoryEntryDraft> {
    entries.iter().map(InventoryEntryDraft::from).collect()
}

/// Image factice : la base ne lit pas le contenu.
fn image(content: &[u8]) -> NewImage {
    NewImage {
        info: ImageInfo {
            format: ImageFormat::Png,
            width: 4,
            height: 3,
            byte_size: content.len() as u64,
        },
        sha256: content.iter().map(|b| format!("{b:02x}")).collect(),
        data: content.to_vec(),
    }
}

#[tokio::test]
async fn campaigns_start_with_slots_the_game_master_reshapes() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "La Marche grise").await;
    let slots = db.equipment_slots(id).await.unwrap();
    let names: Vec<&str> = slots.iter().map(|slot| slot.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Tête",
            "Torse",
            "Jambes",
            "Pieds",
            "Mains",
            "Main principale",
            "Main secondaire",
            "Accessoires"
        ]
    );
    let rings = slot(&slots, "Accessoires").clone();
    let head = slot(&slots, "Tête").clone();
    assert_eq!(rings.capacity, 4);

    let elara = character(&db, id, "Elara").await;
    let ring = db
        .create_item(id, &item(ItemCategory::Accessory, "Anneau", &[&rings]))
        .await
        .unwrap();
    let helm = db
        .create_item(id, &item(ItemCategory::Armor, "Heaume", &[&head]))
        .await
        .unwrap();
    db.set_inventory(
        id,
        elara,
        &[
            entry(ring.id, 1, Some(&rings)),
            entry(ring.id, 1, Some(&rings)),
            entry(ring.id, 1, Some(&rings)),
            entry(helm.id, 1, Some(&head)),
        ],
    )
    .await
    .unwrap();
    let usage = db.slot_usage(id).await.unwrap();
    assert_eq!(usage.get(&rings.id), Some(&3));

    // Moins de place pour les accessoires, plus de tête, un nouvel emplacement.
    let mut draft: Vec<SlotDraft> = slots
        .iter()
        .filter(|slot| slot.id != head.id)
        .map(|slot| SlotDraft {
            id: Some(slot.id),
            name: slot.name.clone(),
            capacity: if slot.id == rings.id {
                2
            } else {
                slot.capacity
            },
        })
        .collect();
    draft.push(SlotDraft {
        id: None,
        name: "Dos".into(),
        capacity: 1,
    });
    let reshaped = db
        .set_equipment_slots(id, &SlotsDraft { slots: draft })
        .await
        .unwrap();
    assert_eq!(reshaped.len(), 8);
    assert_eq!(reshaped.last().unwrap().name, "Dos");
    assert_eq!(
        slot(&reshaped, "Accessoires").id,
        rings.id,
        "même identifiant"
    );

    let inventory = db.inventory(id, elara).await.unwrap();
    let equipped: Vec<bool> = inventory.iter().map(|e| e.slot.is_some()).collect();
    // Les deux premiers anneaux restent, le troisième et le heaume vont au sac.
    assert_eq!(equipped, [true, true, false, false]);
    // Le heaume ne s'équipe plus nulle part.
    let catalog = db.items(id).await.unwrap();
    let helm = catalog.iter().find(|i| i.id == helm.id).unwrap();
    assert!(helm.slots.is_empty());
}

#[tokio::test]
async fn items_are_kept_given_and_removed() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "La Marche grise").await;
    let slots = db.equipment_slots(id).await.unwrap();
    let hand = slot(&slots, "Main principale").clone();
    let off_hand = slot(&slots, "Main secondaire").clone();
    let sheet = db.stat_sheet(id).await.unwrap();
    let strength = sheet.stats[0].id;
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

    let mut sword = item(ItemCategory::Weapon, "Épée du Corbeau", &[&hand, &off_hand]);
    let legendary = db.rarities(id).await.unwrap()[4].id;
    sword.rarity = Some(legendary);
    sword.weight = Some("1,5".parse().unwrap());
    sword.value = Some("250".parse().unwrap());
    sword.properties = vec!["Tranchant".into(), "Une main".into()];
    sword.effects = "Brille près des morts-vivants.".into();
    sword.conditions = "Réservée aux héritiers d'Orme.".into();
    sword.modifiers = vec![StatModifier {
        stat: strength,
        ranks: 1,
        value: 5,
    }];
    sword.grants = vec![sight.id];
    let sword = db.create_item(id, &sword).await.unwrap();
    assert_eq!(sword.rarity, legendary);
    assert_eq!(sword.weight.unwrap().to_string(), "1,5");
    assert_eq!(sword.slots, [hand.id, off_hand.id]);
    assert_eq!(sword.modifiers[0].value, 5);
    assert_eq!(sword.grants, [sight.id]);
    assert_eq!(sword.properties, ["Tranchant", "Une main"]);
    let potion = db
        .create_item(id, &item(ItemCategory::Consumable, "Potion de soins", &[]))
        .await
        .unwrap();
    let catalog = db.items(id).await.unwrap();
    let names: Vec<&str> = catalog.iter().map(|item| item.name.as_str()).collect();
    assert_eq!(
        names,
        ["Épée du Corbeau", "Potion de soins"],
        "par catégorie"
    );

    // Donner : une pile se forme dans le sac.
    let elara = character(&db, id, "Elara").await;
    db.give_item(id, potion.id.into(), elara, 2).await.unwrap();
    let given = db.give_item(id, potion.id.into(), elara, 3).await.unwrap();
    assert_eq!(given.len(), 1);
    assert_eq!(given[0].quantity, 5);
    let given = db.give_item(id, sword.id.into(), elara, 1).await.unwrap();
    assert_eq!(given.len(), 2);
    assert_eq!(db.item_usage(id).await.unwrap().get(&sword.id), Some(&1));

    // Réordonner et équiper : les entrées gardent leur identifiant.
    let mut entries = kept(&given);
    entries.swap(0, 1);
    entries[0].slot = Some(hand.id);
    entries[1].note = "Pour la route".into();
    let stored = db.set_inventory(id, elara, &entries).await.unwrap();
    assert_eq!(stored[0].id, given[1].id);
    assert_eq!(stored[0].slot, Some(hand.id));
    assert_eq!(stored[1].note, "Pour la route");
    // Une pile annotée n'est plus complétée : le don fait une nouvelle entrée.
    let given = db.give_item(id, potion.id.into(), elara, 1).await.unwrap();
    assert_eq!(given.len(), 3);

    // L'épée ne s'équipe plus qu'en main secondaire : elle retourne au sac.
    let mut changed = sword.draft();
    changed.slots = vec![off_hand.id];
    db.update_item(id, sword.id, &changed).await.unwrap();
    let inventory = db.inventory(id, elara).await.unwrap();
    assert_eq!(inventory[0].slot, None);

    // Une illustration, remplacée puis retirée avec l'objet.
    let with_image = db
        .set_item_image(id, sword.id, Some(&image(b"corbeau")))
        .await
        .unwrap();
    let first = with_image.image.unwrap();
    let replaced = db
        .set_item_image(id, sword.id, Some(&image(b"corbeau-2")))
        .await
        .unwrap();
    assert!(matches!(db.image(first).await, Err(DbError::NotFound)));
    let second = replaced.image.unwrap();
    db.delete_item(id, sword.id).await.unwrap();
    assert!(matches!(db.image(second).await, Err(DbError::NotFound)));
    let inventory = db.inventory(id, elara).await.unwrap();
    assert_eq!(inventory.len(), 2, "l'épée a quitté l'inventaire");
    assert!(matches!(
        db.delete_item(id, sword.id).await,
        Err(DbError::NotFound)
    ));

    // Un objet d'une autre campagne ne se donne pas.
    let other = campaign(&db, "Autre").await;
    let stranger = character(&db, other, "Gorm").await;
    assert!(matches!(
        db.give_item(id, potion.id.into(), stranger, 1).await,
        Err(DbError::NotFound)
    ));
}

#[tokio::test]
async fn transferred_characters_keep_their_belongings() {
    let db = Database::in_memory().await.unwrap();
    let from = campaign(&db, "La Marche grise").await;
    let to = campaign(&db, "Les Terres brûlées").await;
    let from_slots = db.equipment_slots(from).await.unwrap();
    let hand = slot(&from_slots, "Main principale").clone();
    let strength = db.stat_sheet(from).await.unwrap().stats[0].id;

    let mut sword = item(ItemCategory::Weapon, "Épée du Corbeau", &[&hand]);
    sword.modifiers = vec![StatModifier {
        stat: strength,
        ranks: 1,
        value: 0,
    }];
    let sword = db.create_item(from, &sword).await.unwrap();
    db.set_item_image(from, sword.id, Some(&image(b"corbeau")))
        .await
        .unwrap();
    let rope = db
        .create_item(from, &item(ItemCategory::Misc, "Corde", &[]))
        .await
        .unwrap();
    // La campagne d'arrivée a déjà sa corde.
    let mut their_rope = item(ItemCategory::Misc, "corde", &[]);
    their_rope.description = "Chanvre tressé.".into();
    let their_rope = db.create_item(to, &their_rope).await.unwrap();

    let elara = character(&db, from, "Elara").await;
    db.set_inventory(
        from,
        elara,
        &[entry(sword.id, 1, Some(&hand)), entry(rope.id, 2, None)],
    )
    .await
    .unwrap();
    db.transfer_character(from, elara, to).await.unwrap();

    let inventory = db.inventory(to, elara).await.unwrap();
    assert_eq!(inventory.len(), 2);
    let catalog = db.items(to).await.unwrap();
    let copied = catalog
        .iter()
        .find(|item| item.name == "Épée du Corbeau")
        .unwrap();
    assert_ne!(copied.id, sword.id, "recopiée dans la campagne d'arrivée");
    let to_slots = db.equipment_slots(to).await.unwrap();
    let their_hand = slot(&to_slots, "Main principale");
    assert_eq!(copied.slots, [their_hand.id]);
    let their_strength = db.stat_sheet(to).await.unwrap().stats[0].id;
    assert_eq!(copied.modifiers[0].stat, their_strength);
    let image = db.image(copied.image.unwrap()).await.unwrap();
    assert_eq!(image.campaign_id, to);
    assert_eq!(inventory[0].item, copied.id);
    assert_eq!(inventory[0].slot, Some(their_hand.id), "toujours équipée");
    assert_eq!(inventory[1].item, their_rope.id, "la corde existante");
    assert_eq!(inventory[1].quantity, 2);
    // La campagne de départ garde son catalogue.
    assert_eq!(db.items(from).await.unwrap().len(), 2);
    assert!(db.item_usage(from).await.unwrap().is_empty());
}
