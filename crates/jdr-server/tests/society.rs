//! Monde vivant de bout en bout : PNJ et modèles, factions, relations et
//! liens, événements et simulation. Un joueur ne reçoit que ce que le MJ lui
//! fait connaître, images comprises.

mod common;

use axum::http::StatusCode;
use common::{Browser, TestServer};
use jdr_core::{
    Campaign, ChangeEntry, Character, CharacterKind, EventOrigin, EventStatus, Faction, Standing,
};
use jdr_shared::{
    ApiError, ChronicleView, HistoryPage, PlayerSocietyView, SocietyView, TickOutcome, WorldView,
    routes,
};
use serde_json::{Value, json};

/// PNG de 1 × 1 pixel, marqué par `tag` pour que chaque image soit unique.
fn png(tag: u8) -> Vec<u8> {
    let mut data = vec![
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8,
        0xCF, 0xC0, 0xF0, 0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    data.push(tag);
    data
}

struct Table {
    gm: Browser,
    campaign: Campaign,
    alice: Browser,
    alice_id: String,
}

async fn table(server: &TestServer) -> Table {
    let gm = server.gm().await;
    let campaign = gm.create_campaign("Les Terres d'Ombre").await;
    gm.put(
        &routes::campaign(campaign.id),
        json!({ "name": "Les Terres d'Ombre", "status": "active" }),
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
    let alice_id = alice.me().await.player.unwrap().id.to_string();
    Table {
        gm,
        campaign,
        alice,
        alice_id,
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

fn faction<'a>(view: &'a SocietyView, name: &str) -> &'a Faction {
    view.factions.iter().find(|f| f.name == name).unwrap()
}

impl Table {
    async fn character(&self, body: Value) -> Character {
        self.gm
            .post(&routes::campaign_characters(self.campaign.id), body)
            .await
            .expect(StatusCode::CREATED)
            .json()
    }

    async fn society(&self) -> SocietyView {
        self.gm
            .get(&routes::campaign_society(self.campaign.id))
            .await
            .expect(StatusCode::OK)
            .json()
    }

    async fn player_society(&self) -> PlayerSocietyView {
        self.alice
            .get(&routes::player_society(self.campaign.id))
            .await
            .expect(StatusCode::OK)
            .json()
    }

    async fn create_faction(&self, body: Value) -> SocietyView {
        self.gm
            .post(&routes::campaign_factions(self.campaign.id), body)
            .await
            .expect(StatusCode::CREATED)
            .json()
    }

    async fn relation(&self, body: Value) -> SocietyView {
        self.gm
            .put(&routes::campaign_faction_relations(self.campaign.id), body)
            .await
            .expect(StatusCode::OK)
            .json()
    }

    async fn chronicle(&self) -> ChronicleView {
        self.gm
            .get(&routes::campaign_events(self.campaign.id))
            .await
            .expect(StatusCode::OK)
            .json()
    }

    async fn history(&self) -> Vec<ChangeEntry> {
        self.gm
            .get(&routes::campaign_history(self.campaign.id))
            .await
            .expect(StatusCode::OK)
            .json::<HistoryPage>()
            .entries
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn players_learn_only_what_the_gm_reveals_of_the_living_world() {
    let server = TestServer::new().await;
    let t = table(&server).await;
    let world: WorldView =
        t.gm.post(
            &routes::campaign_locations(t.campaign.id),
            json!({ "name": "Port-Sel", "revealed": true }),
        )
        .await
        .expect(StatusCode::CREATED)
        .json();
    let port = world.locations[0].id;

    let hero = t.character(json!({ "name": "Aela" })).await;
    t.gm.put(
        &routes::campaign_character_owner(t.campaign.id, hero.id),
        json!({ "owner": t.alice_id }),
    )
    .await
    .expect(StatusCode::OK);
    let brom = t
        .character(json!({
            "name": "Brom",
            "description": "Capitaine de la garde.",
            "gm_notes": "Vendu à la guilde.",
            "role": {
                "kind": "guard",
                "revealed": true,
                "location": port,
                "details": { "behavior": "Méfiant", "dialogues": ["Halte !"] }
            }
        }))
        .await;
    assert_eq!(brom.role.kind, CharacterKind::Guard);
    let spy = t
        .character(json!({ "name": "Mira", "role": { "kind": "npc" } }))
        .await;

    t.create_faction(json!({
        "name": "Royaume d'Aster",
        "kind": "kingdom",
        "revealed": true,
        "details": { "description": "Un vieux royaume.", "gm_notes": "Au bord de la ruine." },
        "leader": brom.id,
        "members": [
            { "character": brom.id, "role": "Capitaine" },
            { "character": spy.id, "role": "Espionne" }
        ],
        "territory": [port]
    }))
    .await;
    t.create_faction(json!({ "name": "Empire", "kind": "empire", "revealed": true }))
        .await;
    let society = t
        .create_faction(json!({ "name": "Guilde des Ombres", "kind": "criminal" }))
        .await;
    let aster = faction(&society, "Royaume d'Aster").id;
    let empire = faction(&society, "Empire").id;
    let guild = faction(&society, "Guilde des Ombres").id;

    // Hostiles en vérité, amis en façade.
    t.relation(json!({
        "a": aster, "b": empire,
        "terms": { "standing": "hostile", "official": "friendly", "secrecy": "public" }
    }))
    .await;
    t.relation(json!({ "a": aster, "b": guild, "terms": { "standing": "allied" } }))
        .await;
    t.gm.post(
        &routes::campaign_bonds(t.campaign.id),
        json!({ "from": hero.id, "to": brom.id, "kind": "friendship", "secrecy": "private" }),
    )
    .await
    .expect(StatusCode::CREATED);
    t.gm.post(
        &routes::campaign_bonds(t.campaign.id),
        json!({ "from": brom.id, "to": spy.id, "kind": "love", "secrecy": "gm_only" }),
    )
    .await
    .expect(StatusCode::CREATED);

    let seen = t.player_society().await;
    let names: Vec<&str> = seen
        .society
        .factions
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(names, ["Empire", "Royaume d'Aster"]);
    let kingdom = seen
        .society
        .factions
        .iter()
        .find(|f| f.id == aster)
        .unwrap();
    assert_eq!(kingdom.members.len(), 1, "l'espionne n'est pas connue");
    assert_eq!(kingdom.leader, Some(brom.id));
    assert_eq!(kingdom.territory, [port]);
    let body = serde_json::to_string(&seen).unwrap();
    assert!(!body.contains("Au bord de la ruine"));
    assert!(!body.contains("Vendu à la guilde"));
    assert!(!body.contains("Mira"));
    assert_eq!(seen.society.relations.len(), 1);
    assert_eq!(seen.society.relations[0].standing, Standing::Friendly);
    assert!(!seen.society.relations[0].insight);
    assert_eq!(seen.society.bonds.len(), 1);
    let known: Vec<&str> = seen
        .society
        .characters
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(known, ["Aela", "Brom"]);
    assert_eq!(seen.places.len(), 1);

    // Aela découvre la vérité.
    t.relation(json!({
        "a": empire, "b": aster,
        "terms": {
            "standing": "hostile", "official": "friendly", "secrecy": "public",
            "known_by": [hero.id]
        }
    }))
    .await;
    let seen = t.player_society().await;
    assert_eq!(seen.society.relations[0].standing, Standing::Hostile);
    assert!(seen.society.relations[0].insight);
    assert_eq!(seen.society.relations[0].official, Some(Standing::Friendly));

    // Images : emblème d'une faction connue, portrait d'un PNJ connu.
    t.gm.upload(
        &routes::campaign_faction_emblem(t.campaign.id, aster),
        "image/png",
        png(1),
    )
    .await
    .expect(StatusCode::OK);
    t.gm.upload(
        &routes::campaign_faction_emblem(t.campaign.id, guild),
        "image/png",
        png(2),
    )
    .await
    .expect(StatusCode::OK);
    let brom_face: Character =
        t.gm.upload(
            &routes::campaign_character_portrait(t.campaign.id, brom.id),
            "image/png",
            png(3),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    let mira_face: Character =
        t.gm.upload(
            &routes::campaign_character_portrait(t.campaign.id, spy.id),
            "image/png",
            png(4),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    let society = t.society().await;
    let visible = [
        faction(&society, "Royaume d'Aster").emblem.unwrap(),
        brom_face.portrait.unwrap(),
    ];
    let hidden = [
        faction(&society, "Guilde des Ombres").emblem.unwrap(),
        mira_face.portrait.unwrap(),
    ];
    for image in visible {
        t.alice
            .get(&routes::asset(image))
            .await
            .expect(StatusCode::OK);
    }
    for image in hidden {
        t.alice
            .get(&routes::asset(image))
            .await
            .expect(StatusCode::NOT_FOUND);
    }

    // Chronique : seuls les événements publics, appliqués ou narratifs.
    for (title, public, status) in [
        ("La guerre est déclarée", true, "applied"),
        ("Complot dans l'ombre", false, "applied"),
        ("Rumeur de famine", true, "proposed"),
    ] {
        t.gm.post(
            &routes::campaign_events(t.campaign.id),
            json!({
                "kind": "war_declared",
                "title": title,
                "public": public,
                "status": status,
                "factions": [aster, guild]
            }),
        )
        .await
        .expect(StatusCode::CREATED);
    }
    let seen = t.player_society().await;
    assert_eq!(seen.events.len(), 1);
    assert_eq!(seen.events[0].title, "La guerre est déclarée");
    assert_eq!(seen.events[0].factions, [aster], "la guilde reste cachée");
}

#[tokio::test(flavor = "multi_thread")]
async fn npcs_and_templates_follow_their_own_rules() {
    let server = TestServer::new().await;
    let t = table(&server).await;
    let merchant = t
        .character(json!({ "name": "Oswin", "role": { "kind": "merchant" } }))
        .await;
    let reply =
        t.gm.put(
            &routes::campaign_character_owner(t.campaign.id, merchant.id),
            json!({ "owner": t.alice_id }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["owner"]);

    // Un personnage joueur qui devient PNJ est repris à son joueur.
    let hero = t.character(json!({ "name": "Aela" })).await;
    t.gm.put(
        &routes::campaign_character_owner(t.campaign.id, hero.id),
        json!({ "owner": t.alice_id }),
    )
    .await
    .expect(StatusCode::OK);
    let npc: Character =
        t.gm.put(
            &routes::campaign_character_role(t.campaign.id, hero.id),
            json!({ "kind": "npc", "revealed": true }),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(npc.owner, None);
    let history = t.history().await;
    assert!(
        history
            .iter()
            .any(|e| e.action.as_str() == "character_role_changed")
    );
    assert!(
        history
            .iter()
            .any(|e| e.action.as_str() == "character_unassigned")
    );

    // Un lieu d'une autre campagne est refusé.
    let other = t.gm.create_campaign("Ailleurs").await;
    let elsewhere: WorldView =
        t.gm.post(
            &routes::campaign_locations(other.id),
            json!({ "name": "Nulle part" }),
        )
        .await
        .expect(StatusCode::CREATED)
        .json();
    let reply =
        t.gm.put(
            &routes::campaign_character_role(t.campaign.id, hero.id),
            json!({ "kind": "npc", "location": elsewhere.locations[0].id }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["location"]);

    let model = t
        .character(json!({
            "name": "Loup des neiges",
            "role": { "kind": "creature", "template": true, "details": { "danger": "high" } }
        }))
        .await;
    let copies: Vec<Character> =
        t.gm.post(
            &routes::campaign_character_copies(t.campaign.id, model.id),
            json!({ "count": 2, "kind": "enemy", "name": "Loup" }),
        )
        .await
        .expect(StatusCode::CREATED)
        .json();
    let names: Vec<&str> = copies.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Loup 1", "Loup 2"]);
    assert!(copies.iter().all(|c| c.role.kind == CharacterKind::Enemy));
    let reply =
        t.gm.post(
            &routes::campaign_character_copies(t.campaign.id, model.id),
            json!({ "count": 50, "kind": "enemy", "name": "Loup" }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["count"]);

    // Un modèle ne peut pas diriger une faction.
    let reply =
        t.gm.post(
            &routes::campaign_factions(t.campaign.id),
            json!({ "name": "Meute", "kind": "people", "leader": model.id }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["leader"]);

    // Les joueurs ne touchent à rien de tout cela.
    t.alice
        .get(&routes::campaign_society(t.campaign.id))
        .await
        .expect(StatusCode::UNAUTHORIZED);
}

#[tokio::test(flavor = "multi_thread")]
async fn events_change_the_world_and_can_be_undone() {
    let server = TestServer::new().await;
    let t = table(&server).await;
    t.create_faction(json!({ "name": "Nord", "kind": "kingdom", "power": 60 }))
        .await;
    let society = t
        .create_faction(json!({ "name": "Sud", "kind": "kingdom" }))
        .await;
    let north = faction(&society, "Nord").id;
    let south = faction(&society, "Sud").id;

    let chronicle: ChronicleView =
        t.gm.post(
            &routes::campaign_events(t.campaign.id),
            json!({
                "kind": "war_declared",
                "title": "Le Nord attaque",
                "status": "applied",
                "effects": [
                    { "type": "standing", "a": north, "b": south, "standing": "at_war" },
                    { "type": "power", "faction": north, "value": 80 }
                ]
            }),
        )
        .await
        .expect(StatusCode::CREATED)
        .json();
    let war = &chronicle.events[0];
    assert_eq!(war.status, EventStatus::Applied);
    let society = t.society().await;
    assert_eq!(faction(&society, "Nord").power, 80);
    assert_eq!(society.relations[0].terms.standing, Standing::AtWar);

    // La puissance change à la main : l'événement ne peut plus être défait.
    let mut north_draft = faction(&society, "Nord").draft();
    north_draft.power = 20;
    t.gm.put(
        &routes::campaign_faction(t.campaign.id, north),
        serde_json::to_value(&north_draft).unwrap(),
    )
    .await
    .expect(StatusCode::OK);
    let reply =
        t.gm.post(
            &routes::campaign_event_decision(t.campaign.id, war.id),
            json!({ "decision": "cancel" }),
        )
        .await;
    reply.expect(StatusCode::CONFLICT);
    assert!(reply.json::<ApiError>().message.contains("n° 2"));

    north_draft.power = 80;
    t.gm.put(
        &routes::campaign_faction(t.campaign.id, north),
        serde_json::to_value(&north_draft).unwrap(),
    )
    .await
    .expect(StatusCode::OK);
    let chronicle: ChronicleView =
        t.gm.post(
            &routes::campaign_event_decision(t.campaign.id, war.id),
            json!({ "decision": "cancel" }),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(chronicle.events[0].status, EventStatus::Cancelled);
    let society = t.society().await;
    assert_eq!(faction(&society, "Nord").power, 60);
    assert!(society.relations.is_empty());

    // Un événement appliqué ne se supprime pas.
    t.gm.post(
        &routes::campaign_event_decision(t.campaign.id, war.id),
        json!({ "decision": "apply" }),
    )
    .await
    .expect(StatusCode::OK);
    t.gm.delete_with(&routes::campaign_event(t.campaign.id, war.id), json!({}))
        .await
        .expect(StatusCode::CONFLICT);

    let actions: Vec<String> = t
        .history()
        .await
        .iter()
        .map(|e| e.action.as_str().to_owned())
        .collect();
    for action in ["event_created", "event_cancelled", "event_applied"] {
        assert!(actions.iter().any(|a| a == action), "{action}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_gm_plays_simulation_turns_on_demand() {
    let server = TestServer::new().await;
    let t = table(&server).await;
    for (name, power, stability) in [("Nord", 90, 10), ("Sud", 80, 15), ("Est", 70, 90)] {
        t.create_faction(json!({
            "name": name, "kind": "kingdom", "power": power, "stability": stability
        }))
        .await;
    }
    let chronicle: ChronicleView =
        t.gm.put(
            &routes::campaign_simulation(t.campaign.id),
            json!({
                "enabled": true,
                "paused": false,
                "interval_hours": 12,
                "auto_apply": false,
                "per_tick": 3,
                "max_pending": 3,
                "rules": []
            }),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert!(chronicle.simulation.next_tick.is_some());
    assert_eq!(
        chronicle.simulation.settings.rules.len(),
        jdr_core::RuleKind::ALL.len(),
        "règles absentes : réglages par défaut"
    );

    let outcome: TickOutcome =
        t.gm.post(&routes::campaign_simulation_tick(t.campaign.id), json!({}))
            .await
            .expect(StatusCode::OK)
            .json();
    assert_eq!(outcome.turn, 1);
    assert_eq!(outcome.chronicle.simulation.turn, 1);
    assert!(outcome.events <= 3);
    let proposed: Vec<_> = outcome
        .chronicle
        .events
        .iter()
        .filter(|e| e.origin == EventOrigin::Simulation)
        .collect();
    assert_eq!(proposed.len(), outcome.events);
    assert!(proposed.iter().all(|e| e.status == EventStatus::Proposed));
    assert!(proposed.iter().all(|e| e.turn == Some(1)));
    assert!(
        t.history()
            .await
            .iter()
            .any(|e| e.action.as_str() == "simulation_turn" && e.subject == "Tour 1")
    );

    // Invalide : intervalle trop long.
    let reply =
        t.gm.put(
            &routes::campaign_simulation(t.campaign.id),
            json!({
                "enabled": true, "paused": false, "interval_hours": 100000,
                "auto_apply": false, "per_tick": 3, "max_pending": 3, "rules": []
            }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["interval_hours"]);
    assert_eq!(t.chronicle().await.simulation.settings.interval_hours, 12);
}

/// Le monde vivant voyage dans le fichier d'export : rôles des personnages,
/// factions (emblème compris), relations, liens, chronique et simulation. Un
/// événement appliqué reste annulable dans la campagne importée.
#[tokio::test(flavor = "multi_thread")]
async fn the_living_world_travels_in_an_export_file() {
    let server = TestServer::new().await;
    let t = table(&server).await;
    let world: WorldView =
        t.gm.post(
            &routes::campaign_locations(t.campaign.id),
            json!({ "name": "Port-Brume", "revealed": true }),
        )
        .await
        .expect(StatusCode::CREATED)
        .json();
    let port = world.locations[0].id;
    let hero = t.character(json!({ "name": "Aela" })).await;
    let oswin = t
        .character(json!({
            "name": "Oswin",
            "role": {
                "kind": "merchant",
                "revealed": true,
                "location": port,
                "details": { "behavior": "Avare", "dialogues": ["Tout se vend."] }
            }
        }))
        .await;
    t.character(json!({ "name": "Gobelin", "role": { "kind": "monster", "template": true } }))
        .await;

    t.create_faction(json!({
        "name": "Nord",
        "kind": "kingdom",
        "power": 60,
        "revealed": true,
        "leader": oswin.id,
        "members": [{ "character": oswin.id, "role": "Trésorier" }],
        "territory": [port]
    }))
    .await;
    let society = t
        .create_faction(json!({ "name": "Sud", "kind": "guild" }))
        .await;
    let north = faction(&society, "Nord").id;
    let south = faction(&society, "Sud").id;
    t.gm.upload(
        &routes::campaign_faction_emblem(t.campaign.id, north),
        "image/png",
        png(42),
    )
    .await
    .expect(StatusCode::OK);
    t.relation(json!({
        "a": north, "b": south,
        "terms": { "standing": "hostile", "secrecy": "secret", "known_by": [oswin.id] }
    }))
    .await;
    t.gm.post(
        &routes::campaign_bonds(t.campaign.id),
        json!({ "from": oswin.id, "to": hero.id, "kind": "debt", "intensity": 4 }),
    )
    .await
    .expect(StatusCode::CREATED);
    t.gm.post(
        &routes::campaign_events(t.campaign.id),
        json!({
            "kind": "war_declared",
            "title": "Le Nord attaque",
            "public": true,
            "date": "An 1203",
            "status": "applied",
            "effects": [
                { "type": "standing", "a": south, "b": north, "standing": "at_war" },
                { "type": "power", "faction": north, "value": 80 }
            ]
        }),
    )
    .await
    .expect(StatusCode::CREATED);
    t.gm.post(
        &routes::campaign_events(t.campaign.id),
        json!({ "kind": "crisis", "title": "Disette", "status": "proposed",
                "effects": [{ "type": "stability", "faction": south, "value": 20 }] }),
    )
    .await
    .expect(StatusCode::CREATED);
    t.gm.put(
        &routes::campaign_simulation(t.campaign.id),
        json!({
            "enabled": true, "paused": true, "interval_hours": 12, "auto_apply": false,
            "per_tick": 2, "max_pending": 7, "rules": [],
            "custom": [{ "title": "Peste à {faction}", "kind": "crisis", "chance": 5,
                         "stability": -10 }]
        }),
    )
    .await
    .expect(StatusCode::OK);

    let file: Value =
        t.gm.get(&format!("/api/campaigns/{}/export", t.campaign.id))
            .await
            .expect(StatusCode::OK)
            .json();
    assert_eq!(file["society"]["factions"].as_array().unwrap().len(), 2);
    assert_eq!(file["society"]["events"][0]["title"], "Le Nord attaque");
    assert!(file["characters"][0].get("role").is_none_or(Value::is_null));
    assert_eq!(file["characters"][1]["role"]["kind"], "merchant");

    let imported: Campaign =
        t.gm.request_raw(
            axum::http::Method::POST,
            "/api/campaigns/import",
            Some("application/json"),
            serde_json::to_vec(&file).unwrap(),
            &[],
        )
        .await
        .expect(StatusCode::CREATED)
        .json();
    let society: SocietyView =
        t.gm.get(&routes::campaign_society(imported.id))
            .await
            .expect(StatusCode::OK)
            .json();
    let new_port = society.places[0].id;
    let merchant = society
        .characters
        .iter()
        .find(|c| c.name == "Oswin")
        .unwrap();
    assert_eq!(merchant.kind, CharacterKind::Merchant);
    assert_eq!(merchant.location, Some(new_port));
    assert!(
        society
            .characters
            .iter()
            .any(|c| c.name == "Gobelin" && c.template)
    );
    let nord = faction(&society, "Nord");
    assert_eq!(nord.power, 80);
    assert_eq!(nord.leader, Some(merchant.id));
    assert_eq!(nord.members[0].role, "Trésorier");
    assert_eq!(nord.territory, [new_port]);
    assert!(nord.emblem.is_some());
    assert_eq!(society.relations.len(), 1);
    assert_eq!(society.relations[0].terms.standing, Standing::AtWar);
    assert_eq!(society.relations[0].terms.known_by, [merchant.id]);
    assert_eq!(society.bonds.len(), 1);
    assert_eq!(society.bonds[0].draft.intensity, 4);

    let chronicle: ChronicleView =
        t.gm.get(&routes::campaign_events(imported.id))
            .await
            .expect(StatusCode::OK)
            .json();
    assert_eq!(chronicle.events.len(), 2);
    assert_eq!(
        chronicle.events[0].title, "Disette",
        "le plus récent d'abord"
    );
    assert_eq!(chronicle.events[0].status, EventStatus::Proposed);
    let settings = &chronicle.simulation.settings;
    assert!(settings.enabled && settings.paused);
    assert_eq!((settings.interval_hours, settings.max_pending), (12, 7));
    assert_eq!(settings.custom[0].title, "Peste à {faction}");

    // L'événement appliqué se défait dans la campagne importée.
    let war = &chronicle.events[1];
    assert_eq!(war.status, EventStatus::Applied);
    assert_eq!(war.factions.len(), 2);
    t.gm.post(
        &routes::campaign_event_decision(imported.id, war.id),
        json!({ "decision": "cancel" }),
    )
    .await
    .expect(StatusCode::OK);
    let society: SocietyView =
        t.gm.get(&routes::campaign_society(imported.id))
            .await
            .expect(StatusCode::OK)
            .json();
    assert_eq!(faction(&society, "Nord").power, 60);
    assert_eq!(society.relations[0].terms.standing, Standing::Hostile);
    assert_eq!(
        society.relations[0].terms.known_by.len(),
        1,
        "annuler ne touche qu'au niveau de la relation"
    );
}
