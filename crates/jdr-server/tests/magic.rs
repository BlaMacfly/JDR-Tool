//! Magie et états de bout en bout : le MJ tient les écoles, les sorts et les
//! états, et la magie de chaque personnage ; le joueur voit ses sorts, ce
//! qu'il peut en lancer, et ne lance que ceux auxquels il a accès.

mod common;

use axum::http::StatusCode;
use common::{Browser, TestServer};
use jdr_core::{Campaign, Character};
use jdr_shared::{
    ApiError, CharacterRulesView, DiceRollPage, DiceRollView, MagicCatalogView, PlayerCampaignView,
    StatSheetView, routes,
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
    let campaign = gm.create_campaign("Les Cendres").await;
    gm.put(
        &format!("/api/campaigns/{}", campaign.id),
        json!({ "name": "Les Cendres", "status": "active" }),
    )
    .await
    .expect(StatusCode::OK);
    gm.put(
        &routes::campaign_access(campaign.id),
        json!({ "join_policy": "open", "players_see_party": true }),
    )
    .await
    .expect(StatusCode::OK);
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

impl Table {
    async fn catalog(&self) -> MagicCatalogView {
        self.gm
            .get(&routes::campaign_magic(self.campaign.id))
            .await
            .expect(StatusCode::OK)
            .json()
    }

    async fn stats(&self) -> StatSheetView {
        self.gm
            .get(&routes::campaign_stats(self.campaign.id))
            .await
            .expect(StatusCode::OK)
            .json()
    }

    async fn spell(&self, body: Value) -> MagicCatalogView {
        self.gm
            .post(&routes::campaign_spells(self.campaign.id), body)
            .await
            .expect(StatusCode::CREATED)
            .json()
    }

    async fn rules(&self) -> CharacterRulesView {
        self.gm
            .get(&routes::campaign_character_rules(
                self.campaign.id,
                self.elara.id,
            ))
            .await
            .expect(StatusCode::OK)
            .json()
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
async fn spells_are_cast_only_by_those_who_have_access() {
    let server = TestServer::new().await;
    let table = table(&server).await;
    let id = table.campaign.id;

    // Les écoles et les états de départ sont là ; on n'en ajoute pas deux
    // fois.
    let catalog = table.catalog().await;
    assert_eq!(catalog.book.schools.len(), 17);
    assert_eq!(catalog.book.states.len(), 6);
    table
        .gm
        .post(&routes::campaign_schools_seed(id), json!({}))
        .await
        .expect(StatusCode::CONFLICT);
    let fire = catalog
        .book
        .schools
        .iter()
        .find(|s| s.name == "Feu")
        .unwrap()
        .clone();
    let sheet = table.stats().await.sheet;
    let ranks: Vec<_> = sheet.scales[0].ranks.iter().map(|r| r.id).collect();
    let intelligence = sheet
        .stats
        .iter()
        .find(|s| s.name == "Intelligence")
        .unwrap()
        .id;

    // Une formule fautive est expliquée, sur son champ.
    let reply = table
        .gm
        .post(
            &routes::campaign_spells(id),
            json!({ "school": fire.id, "name": "Boule de feu", "roll": "2d6 + [Sagesse" }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.json::<ApiError>().fields[0].field, "roll");

    table
        .spell(json!({
            "school": fire.id, "name": "Boule de feu", "icon": "🔥", "rank": ranks[1],
            "roll": "2d6 + [magie]", "cost": "3 points de magie",
        }))
        .await;
    table
        .spell(
            json!({ "school": fire.id, "name": "Mur de flammes", "rank": ranks[5],
                       "roll": "4d6" }),
        )
        .await;
    let catalog = table
        .spell(json!({ "school": fire.id, "name": "Étincelle", "roll": "1d4" }))
        .await;
    let spell = |name: &str| {
        catalog
            .book
            .spells
            .iter()
            .find(|s| s.name == name)
            .unwrap()
            .id
    };
    let (ball, wall, spark) = (
        spell("Boule de feu"),
        spell("Mur de flammes"),
        spell("Étincelle"),
    );

    // Elara pratique le Feu (troisième rang) et connaît deux sorts.
    table
        .gm
        .put(
            &routes::campaign_character_stats(id, table.elara.id),
            json!([{ "stat": intelligence, "rank": ranks[3] }]),
        )
        .await
        .expect(StatusCode::OK);
    let rules: CharacterRulesView = table
        .gm
        .put(
            &routes::campaign_character_magic(id, table.elara.id),
            json!({
                "schools": [{ "school": fire.id, "rank": ranks[2] }],
                "spells": [{ "spell": ball }, { "spell": wall, "note": "Pas encore" }],
            }),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(rules.view.spells.len(), 2);
    assert!(rules.view.spells[0].access.usable);
    // Sans système hybride, l'Intelligence vaut la place de son rang (4).
    assert_eq!(rules.view.spells[0].resolved.as_deref(), Some("2d6+4"));
    assert!(!rules.view.spells[1].access.usable);
    assert!(rules.view.spells[1].access.reasons[0].contains("Maîtrise"));

    // Le joueur voit ses sorts et ce qu'il peut en lancer.
    let view = table.player_view().await;
    let own = &view.my_characters[0];
    assert_eq!(own.magic.schools.len(), 1);
    assert_eq!(own.magic.spells.len(), 2);
    assert!(own.magic.spells[0].access.usable);

    // Il lance la boule de feu : le jet part dans les lancers de la table.
    let roll: DiceRollView = table
        .alice
        .post(
            &routes::player_spell_cast(id, table.elara.id, ball),
            json!({}),
        )
        .await
        .expect(StatusCode::CREATED)
        .json();
    assert_eq!(roll.label, "🔥 Boule de feu");
    assert_eq!(roll.roll.expression, "2d6+4");
    assert_eq!(roll.character_name.as_deref(), Some("Elara"));
    // Pas le mur (maîtrise insuffisante), ni l'étincelle (inconnue).
    let reply = table
        .alice
        .post(
            &routes::player_spell_cast(id, table.elara.id, wall),
            json!({}),
        )
        .await;
    reply.expect(StatusCode::CONFLICT);
    assert!(reply.text().contains("Maîtrise"));
    table
        .alice
        .post(
            &routes::player_spell_cast(id, table.elara.id, spark),
            json!({}),
        )
        .await
        .expect(StatusCode::CONFLICT);
    // Le MJ, lui, lance ce qu'il veut.
    table
        .gm
        .post(
            &routes::campaign_spell_cast(id, table.elara.id, spark),
            json!({ "visibility": "private" }),
        )
        .await
        .expect(StatusCode::CREATED);

    // Un état « Muet » empêche la boule de feu.
    let catalog: MagicCatalogView = table
        .gm
        .post(
            &routes::campaign_states(id),
            json!({ "name": "Muet", "icon": "🤐", "kind": "ailment" }),
        )
        .await
        .expect(StatusCode::CREATED)
        .json();
    let mute = catalog
        .book
        .states
        .iter()
        .find(|s| s.name == "Muet")
        .unwrap()
        .id;
    table
        .gm
        .put(
            &routes::campaign_spell(id, ball),
            json!({
                "school": fire.id, "name": "Boule de feu", "icon": "🔥", "rank": ranks[1],
                "roll": "2d6 + [magie]",
                "conditions": { "type": "state", "state": mute, "present": false },
            }),
        )
        .await
        .expect(StatusCode::OK);
    table
        .gm
        .put(
            &routes::campaign_character_states(id, table.elara.id),
            json!([{ "state": mute, "note": "Sortilège du silence" }]),
        )
        .await
        .expect(StatusCode::OK);
    let reply = table
        .alice
        .post(
            &routes::player_spell_cast(id, table.elara.id, ball),
            json!({}),
        )
        .await;
    reply.expect(StatusCode::CONFLICT);
    assert!(reply.text().contains("Muet"), "{}", reply.text());
    let view = table.player_view().await;
    assert_eq!(view.my_characters[0].states[0].name, "Muet");
    assert_eq!(view.my_characters[0].states[0].note, "Sortilège du silence");

    // Ces routes sont réservées au MJ.
    table
        .alice
        .get(&routes::campaign_magic(id))
        .await
        .expect(StatusCode::UNAUTHORIZED);
}

#[tokio::test(flavor = "multi_thread")]
async fn with_internal_values_players_see_only_the_formula_and_the_total() {
    let server = TestServer::new().await;
    let table = table(&server).await;
    let id = table.campaign.id;
    let fire = table
        .catalog()
        .await
        .book
        .schools
        .into_iter()
        .find(|s| s.name == "Feu")
        .unwrap();
    // Système hybride : les rangs ont une valeur interne.
    let view = table.stats().await;
    let ranks: Vec<_> = view.sheet.scales[0].ranks.iter().map(|r| r.id).collect();
    let intelligence = view
        .sheet
        .stats
        .iter()
        .find(|s| s.name == "Intelligence")
        .unwrap()
        .id;
    let body = json!({
        "internal_values": true,
        "stats": view.sheet.stats.iter().map(|stat| json!({
            "id": stat.id, "name": stat.name, "description": stat.description,
            "scale": stat.scale,
        })).collect::<Vec<_>>(),
    });
    table
        .gm
        .put(&routes::campaign_stats(id), body)
        .await
        .expect(StatusCode::OK);
    let catalog = table
        .spell(json!({ "school": fire.id, "name": "Boule de feu", "roll": "2d6 + [Intelligence]" }))
        .await;
    let ball = catalog.book.spells[0].id;
    table
        .gm
        .put(
            &routes::campaign_character_stats(id, table.elara.id),
            json!([{ "stat": intelligence, "rank": ranks[5], "value": 57 }]),
        )
        .await
        .expect(StatusCode::OK);
    table
        .gm
        .put(
            &routes::campaign_character_magic(id, table.elara.id),
            json!({ "schools": [{ "school": fire.id }], "spells": [{ "spell": ball }] }),
        )
        .await
        .expect(StatusCode::OK);

    // Le joueur ne voit ni « 2d6+57 » ni ses dés : la formule et le total.
    let roll: DiceRollView = table
        .alice
        .post(
            &routes::player_spell_cast(id, table.elara.id, ball),
            json!({}),
        )
        .await
        .expect(StatusCode::CREATED)
        .json();
    assert_eq!(roll.roll.expression, "2d6 + [Intelligence]");
    assert!(roll.roll.terms.is_empty());
    assert!((59..=69).contains(&roll.roll.total), "{}", roll.roll.total);
    let seen: DiceRollPage = table
        .alice
        .get(&format!("/api/player/campaigns/{id}/rolls"))
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(seen.rolls[0].roll.expression, "2d6 + [Intelligence]");
    assert!(seen.rolls[0].roll.terms.is_empty());
    // Le lancer lui-même (sans les identifiants ni les dates, qui peuvent
    // contenir n'importe quels chiffres) ne trahit pas la valeur interne.
    assert!(!format!("{:?}", seen.rolls[0].roll).contains("57"));
    // Le MJ voit le lancer résolu et les dés.
    let gm: DiceRollPage = table
        .gm
        .get(&format!("/api/campaigns/{id}/rolls"))
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(gm.rolls[0].roll.expression, "2d6+57");
    assert_eq!(gm.rolls[0].roll.terms.len(), 2);
    assert_eq!(gm.rolls[0].roll.total, roll.roll.total);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_game_master_sees_who_can_progress() {
    let server = TestServer::new().await;
    let table = table(&server).await;
    let id = table.campaign.id;
    let sheet = table.stats().await.sheet;
    let scale = &sheet.scales[0];
    let fire = table
        .catalog()
        .await
        .book
        .schools
        .into_iter()
        .find(|s| s.name == "Feu")
        .unwrap();
    table
        .gm
        .put(
            &routes::campaign_character_magic(id, table.elara.id),
            json!({ "schools": [{ "school": fire.id, "rank": scale.ranks[2].id }] }),
        )
        .await
        .expect(StatusCode::OK);

    let ranks = |condition: Value| -> Vec<Value> {
        scale
            .ranks
            .iter()
            .enumerate()
            .map(|(index, rank)| {
                json!({
                    "id": rank.id, "name": rank.name, "color": rank.color, "icon": rank.icon,
                    "value": rank.value,
                    "condition": if index == 3 { condition.clone() } else { Value::Null },
                })
            })
            .collect()
    };
    // Une condition qui désigne un état inconnu est refusée.
    let reply = table
        .gm
        .put(
            &routes::campaign_rank_scale(id, scale.id),
            json!({ "name": scale.name, "ranks": ranks(json!({
                "version": 1, "type": "state", "state": table.elara.id, "present": true
            })) }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        reply.json::<ApiError>().fields[0].field,
        "ranks.3.condition"
    );

    table
        .gm
        .put(
            &routes::campaign_rank_scale(id, scale.id),
            json!({ "name": scale.name, "ranks": ranks(json!({ "type": "level", "level": 2 })) }),
        )
        .await
        .expect(StatusCode::OK);
    let rules = table.rules().await;
    assert_eq!(rules.progress.len(), 1, "{:?}", rules.progress);
    assert_eq!(rules.progress[0].subject, "Feu");
    assert_eq!(rules.progress[0].progress.next, scale.ranks[3].name);
    assert!(!rules.progress[0].progress.ready);

    let mut draft: Value = serde_json::to_value(&table.elara).unwrap();
    draft["sheet"]["level"] = json!(2);
    table
        .gm
        .put(
            &routes::campaign_character(id, table.elara.id),
            json!({ "name": "Elara", "sheet": draft["sheet"] }),
        )
        .await
        .expect(StatusCode::OK);
    assert!(table.rules().await.progress[0].progress.ready);
}
