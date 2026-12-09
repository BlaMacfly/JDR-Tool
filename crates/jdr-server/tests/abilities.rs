//! Compétences et capacités de bout en bout : le MJ tient le catalogue et la
//! maîtrise des personnages ; le joueur voit les siennes, sans valeur interne,
//! et choisit celles que le MJ lui ouvre.

mod common;

use axum::http::StatusCode;
use common::{Browser, TestServer};
use jdr_core::{AbilityKind, Campaign, Character, CharacterAbility};
use jdr_shared::{
    AbilityCatalogView, ApiError, OwnCharacter, PlayerCampaignView, StatSheetView, routes,
};
use serde_json::{Value, json};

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
    async fn stats(&self) -> StatSheetView {
        self.gm
            .get(&routes::campaign_stats(self.campaign.id))
            .await
            .expect(StatusCode::OK)
            .json()
    }

    async fn create(&self, ability: Value) -> AbilityCatalogView {
        self.gm
            .post(&routes::campaign_abilities(self.campaign.id), ability)
            .await
            .expect(StatusCode::CREATED)
            .json()
    }

    fn character_abilities(&self) -> String {
        routes::campaign_character_abilities(self.campaign.id, self.elara.id)
    }

    async fn player_view(&self) -> PlayerCampaignView {
        self.alice
            .get(&routes::player_campaign(self.campaign.id))
            .await
            .expect(StatusCode::OK)
            .json()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_game_master_keeps_the_catalog() {
    let server = TestServer::new().await;
    let table = table(&server).await;
    let scale = table.stats().await.sheet.scales[0].id;

    // Saisie invalide : chaque champ fautif est désigné.
    let reply = table
        .gm
        .post(
            &routes::campaign_abilities(table.campaign.id),
            json!({ "kind": "skill", "name": " ", "description": "x".repeat(2001) }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    let error: ApiError = reply.json();
    let fields: Vec<&str> = error.fields.iter().map(|f| f.field.as_str()).collect();
    assert_eq!(fields, ["name", "description"]);
    let reply = table
        .gm
        .post(
            &routes::campaign_abilities(table.campaign.id),
            json!({ "kind": "skill", "name": "Escrime", "scale": table.elara.id }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.json::<ApiError>().fields[0].field, "scale");

    table
        .create(json!({ "kind": "skill", "name": "Escrime", "scale": scale }))
        .await;
    let catalog = table
        .create(json!({ "kind": "racial", "name": "Vision nocturne", "open_to_players": true }))
        .await;
    assert_eq!(catalog.abilities.len(), 2);
    let sight = catalog
        .abilities
        .iter()
        .find(|a| a.name == "Vision nocturne")
        .unwrap()
        .clone();
    assert_eq!(sight.kind, AbilityKind::Racial);
    assert!(sight.open_to_players);

    let updated: AbilityCatalogView = table
        .gm
        .put(
            &routes::campaign_ability(table.campaign.id, sight.id),
            json!({ "kind": "talent", "name": "Nyctalopie", "description": "Voit sans lumière." }),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    let renamed = updated.abilities.iter().find(|a| a.id == sight.id).unwrap();
    assert_eq!(renamed.name, "Nyctalopie");
    assert!(!renamed.open_to_players);

    // L'échelle de l'escrime ne se supprime plus ; le MJ le sait d'avance.
    assert_eq!(
        table.stats().await.ability_scale_usage.get(&scale),
        Some(&1)
    );
    let reply = table
        .gm
        .delete_with(
            &routes::campaign_rank_scale(table.campaign.id, scale),
            json!({}),
        )
        .await;
    reply.expect(StatusCode::CONFLICT);
    assert!(reply.text().contains("compétences"));

    let after: AbilityCatalogView = table
        .gm
        .delete_with(
            &routes::campaign_ability(table.campaign.id, sight.id),
            json!({}),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(after.abilities.len(), 1);
    table
        .gm
        .delete_with(
            &routes::campaign_ability(table.campaign.id, sight.id),
            json!({}),
        )
        .await
        .expect(StatusCode::NOT_FOUND);

    // Le catalogue est réservé au MJ.
    table
        .alice
        .get(&routes::campaign_abilities(table.campaign.id))
        .await
        .expect(StatusCode::UNAUTHORIZED);
}

#[tokio::test(flavor = "multi_thread")]
async fn players_see_their_mastery_and_choose_what_is_open() {
    let server = TestServer::new().await;
    let table = table(&server).await;
    let stats = table.stats().await;
    let scale = &stats.sheet.scales[0];
    table
        .create(json!({ "kind": "skill", "name": "Escrime", "scale": scale.id }))
        .await;
    table
        .create(json!({ "kind": "skill", "name": "Escalade", "open_to_players": true }))
        .await;
    let catalog = table
        .create(json!({ "kind": "power", "name": "Sang maudit" }))
        .await;
    let id_of = |name: &str| {
        catalog
            .abilities
            .iter()
            .find(|a| a.name == name)
            .unwrap()
            .id
    };

    // Un rang d'une autre échelle est refusé, à sa place dans la saisie.
    let reply = table
        .gm
        .put(
            &table.character_abilities(),
            json!([
                { "ability": id_of("Sang maudit") },
                { "ability": id_of("Sang maudit"), "rank": scale.ranks[0].id },
            ]),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.json::<ApiError>().fields[0].field, "abilities.1.rank");

    let stored: Vec<CharacterAbility> = table
        .gm
        .put(
            &table.character_abilities(),
            json!([
                { "ability": id_of("Escrime"), "rank": scale.ranks[8].id, "value": 4242 },
                { "ability": id_of("Sang maudit"), "note": "Hérité de sa mère" },
            ]),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(stored.len(), 2);

    // Le joueur voit ses capacités et la maîtrise, jamais la valeur interne ;
    // rien à choisir tant que le MJ ne l'ouvre pas.
    let reply = table
        .alice
        .get(&routes::player_campaign(table.campaign.id))
        .await;
    assert!(!reply.text().contains("4242"));
    let view: PlayerCampaignView = reply.json();
    let mine = &view.my_characters[0].abilities;
    let names: Vec<_> = mine.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["Escrime", "Sang maudit"]);
    let badge = mine[0].rank.as_ref().unwrap();
    assert_eq!((badge.position, badge.out_of), (9, 13));
    assert_eq!(mine[1].note, "Hérité de sa mère");
    assert!(view.ability_choices.is_empty());
    let choose = routes::player_character_abilities(table.campaign.id, table.elara.id);
    table
        .alice
        .put(&choose, json!([]))
        .await
        .expect(StatusCode::FORBIDDEN);

    set_access(
        &table.gm,
        &table.campaign,
        json!({ "players_edit_characters": true, "player_fields": ["abilities"] }),
    )
    .await;
    let view = table.player_view().await;
    let choices: Vec<_> = view
        .ability_choices
        .iter()
        .map(|a| a.name.as_str())
        .collect();
    assert_eq!(choices, ["Escalade"]);

    // Une capacité fermée ne se prend pas.
    let reply = table
        .alice
        .put(
            &choose,
            json!([{ "ability": id_of("Sang maudit") }, { "ability": id_of("Escrime") }]),
        )
        .await;
    reply.expect(StatusCode::OK);

    let reply = table
        .alice
        .put(
            &choose,
            json!([{ "ability": id_of("Escalade"), "note": "Falaises du nord" }]),
        )
        .await;
    let mine: OwnCharacter = reply.expect(StatusCode::OK).json();
    // Les capacités attribuées par le MJ restent, avec leur maîtrise.
    let names: Vec<_> = mine.abilities.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["Escalade", "Escrime", "Sang maudit"]);
    assert_eq!(mine.abilities[1].rank.as_ref().unwrap().position, 9);
    assert_eq!(mine.abilities[0].note, "Falaises du nord");

    let stored: Vec<CharacterAbility> = table
        .gm
        .get(&table.character_abilities())
        .await
        .expect(StatusCode::OK)
        .json();
    let sword = stored
        .iter()
        .find(|e| e.ability == id_of("Escrime"))
        .unwrap();
    assert_eq!(sword.value, Some(4242));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_player_cannot_take_a_closed_ability() {
    let server = TestServer::new().await;
    let table = table(&server).await;
    let catalog = table
        .create(json!({ "kind": "power", "name": "Sang maudit" }))
        .await;
    set_access(
        &table.gm,
        &table.campaign,
        json!({ "players_edit_characters": true, "player_fields": ["abilities"] }),
    )
    .await;
    let reply = table
        .alice
        .put(
            &routes::player_character_abilities(table.campaign.id, table.elara.id),
            json!([{ "ability": catalog.abilities[0].id }]),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        reply.json::<ApiError>().fields[0].field,
        "abilities.0.ability"
    );
    assert!(
        table.player_view().await.my_characters[0]
            .abilities
            .is_empty()
    );
}
