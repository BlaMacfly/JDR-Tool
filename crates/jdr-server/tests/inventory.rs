//! Inventaire et équipement de bout en bout : le MJ tient le catalogue, les
//! emplacements et les inventaires ; le joueur voit le sien, avec les effets
//! de son équipement, et le range lui-même si le MJ le permet.

mod common;

use axum::http::StatusCode;
use common::{Browser, TestServer};
use jdr_core::{Campaign, Character, InventoryEntry, ItemDefinition};
use jdr_shared::{
    AbilityCatalogView, ApiError, ItemCatalogView, OwnCharacter, PlayerCampaignView, StatSheetView,
    routes,
};
use serde_json::{Value, json};

/// PNG de 1 × 1 pixel.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
    0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

struct Table {
    gm: Browser,
    campaign: Campaign,
    alice: Browser,
    elara: Character,
}

async fn table(server: &TestServer) -> Table {
    let gm = server.gm().await;
    let campaign = gm.create_campaign("La Marche grise").await;
    gm.put(
        &format!("/api/campaigns/{}", campaign.id),
        json!({ "name": "La Marche grise", "status": "active" }),
    )
    .await
    .expect(StatusCode::OK);
    set_access(&gm, &campaign, json!({})).await;
    let alice = server.player("Alice").await;
    alice
        .post(
            "/api/join",
            json!({ "code": campaign.access_code.to_string() }),
        )
        .await
        .expect(StatusCode::OK);
    let elara: Character = gm
        .post(
            &format!("/api/campaigns/{}/characters", campaign.id),
            json!({ "name": "Elara" }),
        )
        .await
        .expect(StatusCode::CREATED)
        .json();
    let alice_id = alice.me().await.player.unwrap().id;
    gm.put(
        &format!(
            "/api/campaigns/{}/characters/{}/owner",
            campaign.id, elara.id
        ),
        json!({ "owner": alice_id }),
    )
    .await
    .expect(StatusCode::OK);
    Table {
        gm,
        campaign,
        alice,
        elara,
    }
}

async fn set_access(gm: &Browser, campaign: &Campaign, extra: Value) {
    let mut access = json!({ "join_policy": "open", "players_see_party": true });
    access
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    gm.put(&routes::campaign_access(campaign.id), access)
        .await
        .expect(StatusCode::OK);
}

impl Table {
    async fn catalog(&self) -> ItemCatalogView {
        self.gm
            .get(&routes::campaign_items(self.campaign.id))
            .await
            .expect(StatusCode::OK)
            .json()
    }

    async fn create(&self, item: Value) -> ItemDefinition {
        let name = item["name"].as_str().unwrap().to_owned();
        let catalog: ItemCatalogView = self
            .gm
            .post(&routes::campaign_items(self.campaign.id), item)
            .await
            .expect(StatusCode::CREATED)
            .json();
        catalog
            .items
            .into_iter()
            .find(|item| item.name == name)
            .unwrap()
    }

    fn inventory(&self) -> String {
        routes::campaign_character_inventory(self.campaign.id, self.elara.id)
    }

    fn player_inventory(&self) -> String {
        routes::player_character_inventory(self.campaign.id, self.elara.id)
    }

    async fn player_view(&self) -> PlayerCampaignView {
        self.alice
            .get(&routes::player_campaign(self.campaign.id))
            .await
            .expect(StatusCode::OK)
            .json()
    }

    async fn own(&self) -> OwnCharacter {
        self.player_view().await.my_characters.remove(0)
    }

    fn slot(catalog: &ItemCatalogView, name: &str) -> jdr_core::EquipmentSlotId {
        catalog
            .slots
            .iter()
            .find(|slot| slot.name == name)
            .unwrap()
            .id
    }
}

fn fields(reply: &common::Reply) -> Vec<String> {
    reply
        .json::<ApiError>()
        .fields
        .into_iter()
        .map(|f| f.field)
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_game_master_keeps_items_slots_and_inventories() {
    let server = TestServer::new().await;
    let table = table(&server).await;
    let catalog = table.catalog().await;
    assert_eq!(catalog.slots.len(), 8);
    assert_eq!(catalog.stats.len(), 13, "pour décrire les effets");
    let hand = Table::slot(&catalog, "Main principale");

    // Saisie invalide : chaque champ fautif est désigné.
    let reply = table
        .gm
        .post(
            &routes::campaign_items(table.campaign.id),
            json!({
                "category": "weapon",
                "name": " ",
                "slots": [table.elara.id],
                "modifiers": [{ "stat": table.elara.id, "ranks": 1 }],
            }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["name"]);
    let reply = table
        .gm
        .post(
            &routes::campaign_items(table.campaign.id),
            json!({
                "category": "weapon",
                "name": "Épée",
                "slots": [table.elara.id],
                "modifiers": [{ "stat": table.elara.id, "ranks": 1 }],
            }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["slots", "modifiers.0.stat"]);

    let sword = table
        .create(json!({
            "category": "weapon",
            "name": "Épée du Corbeau",
            "rarity": catalog.rarities[4].id,
            "weight": 1.5,
            "value": 250,
            "properties": ["Tranchant"],
            "slots": [hand],
        }))
        .await;
    assert_eq!(sword.weight.unwrap().to_string(), "1,5");
    assert_eq!(catalog.rarities[4].name, "Légendaire");
    assert_eq!(sword.rarity, catalog.rarities[4].id);
    let potion = table
        .create(json!({ "category": "consumable", "name": "Potion de soins" }))
        .await;

    // Donner, puis ranger : la potion ne s'équipe pas en main.
    let catalog: ItemCatalogView = table
        .gm
        .post(
            &routes::campaign_item_give(table.campaign.id, potion.id),
            json!({ "character": table.elara.id, "quantity": 3 }),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(catalog.usage.get(&potion.id), Some(&1));
    let reply = table
        .gm
        .post(
            &routes::campaign_item_give(table.campaign.id, potion.id),
            json!({ "character": table.elara.id, "quantity": 0 }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["quantity"]);
    let inventory: Vec<InventoryEntry> = table
        .gm
        .get(&table.inventory())
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(inventory[0].quantity, 3);
    let reply = table
        .gm
        .put(
            &table.inventory(),
            json!([
                { "id": inventory[0].id, "item": potion.id, "quantity": 3, "slot": hand },
                { "item": sword.id, "quantity": 1, "slot": hand },
            ]),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["inventory.0.slot"]);
    let stored: Vec<InventoryEntry> = table
        .gm
        .put(
            &table.inventory(),
            json!([
                { "item": sword.id, "quantity": 1, "slot": hand },
                { "id": inventory[0].id, "item": potion.id, "quantity": 2, "note": "Pour Bruno" },
            ]),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(stored[1].id, inventory[0].id);
    assert_eq!(stored[1].note, "Pour Bruno");
    assert_eq!(stored[0].slot, Some(hand));

    // Plus de main principale : l'épée retourne au sac.
    let catalog = table.catalog().await;
    assert_eq!(catalog.slot_usage.get(&hand), Some(&1));
    let slots: Vec<Value> = catalog
        .slots
        .iter()
        .filter(|slot| slot.id != hand)
        .map(|slot| json!({ "id": slot.id, "name": slot.name, "capacity": slot.capacity }))
        .collect();
    let catalog: ItemCatalogView = table
        .gm
        .put(
            &routes::campaign_equipment_slots(table.campaign.id),
            json!({ "slots": slots }),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(catalog.slots.len(), 7);
    let inventory: Vec<InventoryEntry> = table
        .gm
        .get(&table.inventory())
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(inventory[0].slot, None);

    // Supprimer l'objet le retire des inventaires.
    table
        .gm
        .delete_with(
            &routes::campaign_item(table.campaign.id, potion.id),
            json!({}),
        )
        .await
        .expect(StatusCode::OK);
    let inventory: Vec<InventoryEntry> = table
        .gm
        .get(&table.inventory())
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(inventory.len(), 1);

    // L'historique garde la trace des dons.
    let history = table
        .gm
        .get(&format!("/api/campaigns/{}/history", table.campaign.id))
        .await
        .expect(StatusCode::OK)
        .text();
    assert!(history.contains("item_given"));
    assert!(history.contains("Elara (×3)"));
}

#[tokio::test(flavor = "multi_thread")]
async fn players_see_their_gear_and_what_it_does() {
    let server = TestServer::new().await;
    let table = table(&server).await;
    let sheet: StatSheetView = table
        .gm
        .get(&routes::campaign_stats(table.campaign.id))
        .await
        .expect(StatusCode::OK)
        .json();
    let strength = sheet.sheet.stats[0].clone();
    let ranks = &sheet.sheet.scales[0].ranks;
    table
        .gm
        .put(
            &routes::campaign_character_stats(table.campaign.id, table.elara.id),
            json!([{ "stat": strength.id, "rank": ranks[5].id }]),
        )
        .await
        .expect(StatusCode::OK);
    let abilities: AbilityCatalogView = table
        .gm
        .post(
            &routes::campaign_abilities(table.campaign.id),
            json!({ "kind": "racial", "name": "Vision nocturne" }),
        )
        .await
        .expect(StatusCode::CREATED)
        .json();
    let sight = abilities.abilities[0].id;
    let catalog = table.catalog().await;
    let hand = Table::slot(&catalog, "Main principale");
    let sword = table
        .create(json!({
            "category": "weapon",
            "name": "Épée du Corbeau",
            "slots": [hand],
            "modifiers": [{ "stat": strength.id, "ranks": 2, "value": 15 }],
            "grants": [sight],
        }))
        .await;
    let ring = table
        .create(json!({ "category": "magic", "name": "Anneau du Héron" }))
        .await;
    table
        .gm
        .upload(
            &routes::campaign_item_image(table.campaign.id, ring.id),
            "image/png",
            PNG.to_vec(),
        )
        .await
        .expect(StatusCode::OK);
    let ring_image = table
        .catalog()
        .await
        .items
        .into_iter()
        .find(|i| i.id == ring.id);
    let ring_image = ring_image.unwrap().image.unwrap();
    // Tant qu'Elara n'a pas l'anneau, son illustration reste cachée.
    table
        .alice
        .get(&routes::asset(ring_image))
        .await
        .expect(StatusCode::NOT_FOUND);

    table
        .gm
        .put(
            &table.inventory(),
            json!([
                { "item": sword.id, "quantity": 1, "slot": hand },
                { "item": ring.id, "quantity": 1 },
            ]),
        )
        .await
        .expect(StatusCode::OK);
    let view = table.player_view().await;
    assert_eq!(view.equipment_slots.len(), 8);
    let own = &view.my_characters[0];
    assert_eq!(own.inventory.len(), 2);
    assert_eq!(own.inventory[0].entry.slot, Some(hand));
    // L'effet sur le rang se voit, jamais la valeur interne.
    assert_eq!(own.inventory[0].item.modifiers[0].ranks, 2);
    assert_eq!(own.inventory[0].item.modifiers[0].value, 0);
    assert_eq!(
        own.inventory[0].effects,
        ["Force +2 rangs", "Confère « Vision nocturne »"]
    );
    let force = &own.stats[0];
    assert_eq!(force.bonus, 2);
    assert_eq!(force.bonus_sources, ["Épée du Corbeau"]);
    assert_eq!(force.rank.as_ref().unwrap().name, ranks[7].name);
    assert_eq!(own.granted_abilities.len(), 1);
    assert_eq!(own.granted_abilities[0].granted_by, ["Épée du Corbeau"]);
    assert!(own.abilities.is_empty());
    let raw = table
        .alice
        .get(&routes::player_campaign(table.campaign.id))
        .await
        .text();
    assert!(
        !raw.contains("\"value\":15"),
        "pas de valeur interne : {raw}"
    );
    // L'anneau est à Elara : son illustration se télécharge.
    table
        .alice
        .get(&routes::asset(ring_image))
        .await
        .expect(StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn players_arrange_their_inventory_when_allowed() {
    let server = TestServer::new().await;
    let table = table(&server).await;
    let catalog = table.catalog().await;
    let hand = Table::slot(&catalog, "Main principale");
    let sword = table
        .create(json!({ "category": "weapon", "name": "Épée", "slots": [hand] }))
        .await;
    let potion = table
        .create(json!({ "category": "consumable", "name": "Potion" }))
        .await;
    let letter = table
        .create(json!({ "category": "quest", "name": "Lettre scellée" }))
        .await;
    let stored: Vec<InventoryEntry> = table
        .gm
        .put(
            &table.inventory(),
            json!([
                { "item": sword.id, "quantity": 1 },
                { "item": potion.id, "quantity": 2 },
                { "item": letter.id, "quantity": 1 },
            ]),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    let (sword_entry, potion_entry, letter_entry) = (stored[0].id, stored[1].id, stored[2].id);

    // Sans permission, rien ne bouge.
    let arrange = json!([
        { "id": letter_entry, "quantity": 1 },
        { "id": sword_entry, "quantity": 1, "slot": hand, "note": "Héritage" },
        { "id": potion_entry, "quantity": 1 },
    ]);
    table
        .alice
        .put(&table.player_inventory(), arrange.clone())
        .await
        .expect(StatusCode::FORBIDDEN);
    set_access(
        &table.gm,
        &table.campaign,
        json!({ "players_edit_characters": true, "player_fields": ["inventory"] }),
    )
    .await;

    // Réordonner, équiper, boire une potion.
    let own: OwnCharacter = table
        .alice
        .put(&table.player_inventory(), arrange)
        .await
        .expect(StatusCode::OK)
        .json();
    let names: Vec<&str> = own.inventory.iter().map(|l| l.item.name.as_str()).collect();
    assert_eq!(names, ["Lettre scellée", "Épée", "Potion"]);
    assert_eq!(own.inventory[1].entry.slot, Some(hand));
    assert_eq!(own.inventory[1].entry.note, "Héritage");
    assert_eq!(own.inventory[2].entry.quantity, 1);

    // Jamais davantage, jamais une potion en main, jamais sans la lettre.
    let reply = table
        .alice
        .put(
            &table.player_inventory(),
            json!([
                { "id": letter_entry, "quantity": 1 },
                { "id": sword_entry, "quantity": 1 },
                { "id": potion_entry, "quantity": 5 },
            ]),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["inventory.2.quantity"]);
    let reply = table
        .alice
        .put(
            &table.player_inventory(),
            json!([
                { "id": letter_entry, "quantity": 1 },
                { "id": potion_entry, "quantity": 1, "slot": hand },
            ]),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["inventory.1.slot"]);
    let reply = table
        .alice
        .put(
            &table.player_inventory(),
            json!([{ "id": sword_entry, "quantity": 1 }]),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["inventory"]);

    // Jeter l'épée et la dernière potion.
    let own: OwnCharacter = table
        .alice
        .put(
            &table.player_inventory(),
            json!([{ "id": letter_entry, "quantity": 1 }]),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(own.inventory.len(), 1);
    let own = table.own().await;
    assert_eq!(own.inventory[0].item.name, "Lettre scellée");
}

#[tokio::test(flavor = "multi_thread")]
async fn rarities_and_qualities_change_what_a_copy_does() {
    let server = TestServer::new().await;
    let table = table(&server).await;
    let catalog = table.catalog().await;
    let hand = Table::slot(&catalog, "Main principale");
    let strength = catalog.stats[0].id;
    assert_eq!(catalog.rarities.len(), 6);
    assert!(catalog.qualities.is_empty(), "au MJ de les inventer");
    let (common, rare, epic) = (
        catalog.rarities[0].id,
        catalog.rarities[2].id,
        catalog.rarities[3].id,
    );

    // Réglages : erreurs désignées, puis enregistrés.
    let reply = table
        .gm
        .put(
            &routes::campaign_rarities(table.campaign.id),
            json!({ "rarities": [
                { "id": common, "name": "Commun", "effects": 0 },
                { "name": "commun", "color": "rouge" },
            ] }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        fields(&reply),
        ["rarities.0.effects", "rarities.1.name", "rarities.1.color"]
    );
    let reply = table
        .gm
        .put(
            &routes::campaign_item_qualities(table.campaign.id),
            json!({ "qualities": [
                { "name": "Maudit", "modifiers": [{ "stat": table.elara.id, "ranks": -1 }] },
            ] }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["qualities.0.modifiers.0.stat"]);
    let catalog: ItemCatalogView = table
        .gm
        .put(
            &routes::campaign_item_qualities(table.campaign.id),
            json!({ "qualities": [{
                "name": "Maudit",
                "color": "#aa3333",
                "description": "Il murmure la nuit.",
                "price": 0.5,
                "modifiers": [{ "stat": strength, "ranks": -1, "value": -15 }],
            }] }),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    let cursed = catalog.qualities[0].id;

    // Une rareté d'une autre campagne est refusée ; sans rareté, l'objet est
    // de la plus courante.
    let reply = table
        .gm
        .post(
            &routes::campaign_items(table.campaign.id),
            json!({
                "category": "weapon",
                "name": "Dague",
                "rarity": table.elara.id,
                "charges": 0,
            }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["charges"]);
    let dagger = table
        .create(json!({
            "category": "weapon",
            "name": "Dague",
            "value": 10,
            "charges": 2,
            "slots": [hand],
            "modifiers": [{ "stat": strength, "ranks": 1 }],
            "variants": [{ "rarity": common }, { "rarity": rare, "name": "Croc" }],
        }))
        .await;
    assert_eq!(dagger.rarity, common);
    assert_eq!(
        dagger.variants.len(),
        1,
        "la rareté de base n'en est pas une"
    );

    let give = routes::campaign_item_give(table.campaign.id, dagger.id);
    for (gift, field) in [
        (
            json!({ "character": table.elara.id, "quantity": 1, "rarity": epic }),
            "rarity",
        ),
        (
            json!({ "character": table.elara.id, "quantity": 1, "quality": table.elara.id }),
            "quality",
        ),
    ] {
        let reply = table.gm.post(&give, gift).await;
        reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(fields(&reply), [field]);
    }
    let catalog: ItemCatalogView = table
        .gm
        .post(
            &give,
            json!({
                "character": table.elara.id,
                "quantity": 2,
                "rarity": rare,
                "quality": cursed,
            }),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(catalog.quality_usage.get(&cursed), Some(&1));
    let inventory: Vec<InventoryEntry> = table
        .gm
        .get(&table.inventory())
        .await
        .expect(StatusCode::OK)
        .json();
    let entry = inventory[0].id;

    // Le MJ ne dépense pas plus de charges qu'il n'y en a.
    let equipped = |used: u32| {
        json!([{
            "id": entry, "item": dagger.id, "quantity": 2, "slot": hand,
            "rarity": rare, "quality": cursed, "used": used,
        }])
    };
    let reply = table.gm.put(&table.inventory(), equipped(3)).await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["inventory.0.used"]);
    table
        .gm
        .put(&table.inventory(), equipped(0))
        .await
        .expect(StatusCode::OK);

    // Ce qu'en voit la joueuse : 1 × 2 − 1 = un rang, 10 × 8 × 0,5 = 40.
    let own = table.own().await;
    let line = &own.inventory[0];
    assert_eq!(line.item.name, "Croc");
    assert_eq!(line.item.value.unwrap().to_string(), "40");
    assert_eq!(line.effects, ["Force +1 rang"]);
    assert_eq!(line.rarity.as_ref().unwrap().name, "Rare");
    assert_eq!(line.quality.as_ref().unwrap().name, "Maudit");
    assert!(line.item.variants.is_empty());
    assert_eq!(own.stats[0].bonus, 1);
    let raw = table
        .alice
        .get(&routes::player_campaign(table.campaign.id))
        .await
        .text();
    assert!(!raw.contains("\"value\":-15"), "valeur interne : {raw}");

    // Utiliser une charge demande la permission de ranger l'inventaire.
    let spend = routes::player_inventory_use(table.campaign.id, table.elara.id, entry);
    table
        .alice
        .post(&spend, json!({}))
        .await
        .expect(StatusCode::FORBIDDEN);
    set_access(
        &table.gm,
        &table.campaign,
        json!({ "players_edit_characters": true, "player_fields": ["inventory"] }),
    )
    .await;
    let own: OwnCharacter = table
        .alice
        .post(&spend, json!({}))
        .await
        .expect(StatusCode::OK)
        .json();
    let left: Vec<_> = own
        .inventory
        .iter()
        .map(|l| (l.entry.quantity, l.item.charges_left(l.entry.used)))
        .collect();
    assert_eq!(left, [(1, Some(1)), (1, Some(2))], "séparée de sa pile");
    table
        .alice
        .post(&spend, json!({}))
        .await
        .expect(StatusCode::OK);
    let reply = table.alice.post(&spend, json!({})).await;
    reply.expect(StatusCode::CONFLICT);
    assert!(reply.json::<ApiError>().message.contains("plus de charge"));

    // Ranger ne recharge pas, et un autre joueur n'y touche pas.
    let arrange: Vec<Value> = own
        .inventory
        .iter()
        .map(|l| json!({ "id": l.entry.id, "quantity": 1, "used": 0, "quality": null }))
        .collect();
    let own: OwnCharacter = table
        .alice
        .put(&table.player_inventory(), json!(arrange))
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(own.inventory[0].entry.used, 2);
    assert_eq!(own.inventory[0].entry.quality, Some(cursed));
    let bruno = server.player("Bruno").await;
    bruno
        .post(
            "/api/join",
            json!({ "code": table.campaign.access_code.to_string() }),
        )
        .await
        .expect(StatusCode::OK);
    bruno
        .post(&spend, json!({}))
        .await
        .expect(StatusCode::FORBIDDEN);

    let history = table
        .gm
        .get(&format!("/api/campaigns/{}/history", table.campaign.id))
        .await
        .expect(StatusCode::OK)
        .text();
    for expected in [
        "qualities_changed",
        "Elara (×2, Rare, Maudit)",
        "une charge de « Croc » utilisée",
    ] {
        assert!(history.contains(expected), "{expected} : {history}");
    }
}
