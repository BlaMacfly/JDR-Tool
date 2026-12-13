//! Univers et cartes de bout en bout : le MJ bâtit l'arbre des lieux et ses
//! cartes (fond en tuiles, calques, éléments, brouillard) ; un joueur ne reçoit
//! que ce qui lui est révélé, images comprises.

mod common;

use axum::http::StatusCode;
use common::{Browser, TestServer};
use jdr_core::{Campaign, FogMask, GameMap, Location, MapElement, MapLayer};
use jdr_shared::{ApiError, MapView, PlayerMapView, PlayerWorldView, WorldView, routes};
use serde_json::{Value, json};

/// PNG de 1 × 1 pixel.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
    0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

/// En-tête PNG annonçant `width` × `height` pixels, marqué par `tag` pour que
/// chaque tuile ait son propre contenu (le serveur ne lit que l'en-tête).
fn png(width: u32, height: u32, tag: u8) -> Vec<u8> {
    let mut data = PNG.to_vec();
    data[16..20].copy_from_slice(&width.to_be_bytes());
    data[20..24].copy_from_slice(&height.to_be_bytes());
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

fn location<'a>(world: &'a WorldView, name: &str) -> &'a Location {
    world.locations.iter().find(|l| l.name == name).unwrap()
}

impl Table {
    async fn world(&self) -> WorldView {
        self.gm
            .get(&routes::campaign_world(self.campaign.id))
            .await
            .expect(StatusCode::OK)
            .json()
    }

    async fn player_world(&self) -> PlayerWorldView {
        self.alice
            .get(&routes::player_world(self.campaign.id))
            .await
            .expect(StatusCode::OK)
            .json()
    }

    async fn create_location(&self, body: Value) -> WorldView {
        self.gm
            .post(&routes::campaign_locations(self.campaign.id), body)
            .await
            .expect(StatusCode::CREATED)
            .json()
    }

    async fn create_map(&self, body: Value) -> MapView {
        self.gm
            .post(&routes::campaign_maps(self.campaign.id), body)
            .await
            .expect(StatusCode::CREATED)
            .json()
    }

    async fn player_map(&self, map: &GameMap) -> PlayerMapView {
        self.alice
            .get(&routes::player_map(self.campaign.id, map.id))
            .await
            .expect(StatusCode::OK)
            .json()
    }

    async fn fog(&self, map: &GameMap, change: Value) {
        self.gm
            .post(&routes::campaign_map_fog(self.campaign.id, map.id), change)
            .await
            .expect(StatusCode::OK);
    }

    async fn element(&self, map: &GameMap, body: Value) -> MapElement {
        self.gm
            .post(
                &routes::campaign_map_elements(self.campaign.id, map.id),
                body,
            )
            .await
            .expect(StatusCode::CREATED)
            .json()
    }
}

fn layer<'a>(view: &'a MapView, kind: &str) -> &'a MapLayer {
    view.layers.iter().find(|l| l.kind.code() == kind).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn players_see_only_the_revealed_locations_and_their_shown_fields() {
    let server = TestServer::new().await;
    let t = table(&server).await;
    let world = t.world().await;
    assert_eq!(world.types.len(), 11);
    assert!(world.locations.is_empty());
    let ville = world.types.iter().find(|k| k.name == "Ville").unwrap().id;

    let world = t
        .create_location(json!({ "name": "  Ithar  ", "revealed": true }))
        .await;
    let ithar = location(&world, "Ithar").id;
    let world = t
        .create_location(json!({ "name": "Royaume du Nord", "parent": ithar }))
        .await;
    let nord = location(&world, "Royaume du Nord").id;
    let world = t
        .create_location(json!({
            "name": "Port-Sombre",
            "parent": nord,
            "kind": ville,
            "revealed": true,
            "player_fields": ["image", "description", "neighbors"],
            "details": {
                "description": "Une cité noyée de brume.",
                "history": "Fondée par des contrebandiers.",
                "danger": "high"
            },
            "neighbors": [{ "location": ithar, "note": "par la côte" }]
        }))
        .await;
    let port = location(&world, "Port-Sombre").clone();
    assert_eq!(port.kind, Some(ville));
    assert_eq!(location(&world, "Ithar").neighbors.len(), 1);

    // Saisies refusées : nom vide, type inconnu, boucle dans l'arbre.
    let reply =
        t.gm.post(
            &routes::campaign_locations(t.campaign.id),
            json!({ "name": " " }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["name"]);
    let reply =
        t.gm.post(
            &routes::campaign_locations(t.campaign.id),
            json!({ "name": "Ailleurs", "kind": nord }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["kind"]);
    let reply =
        t.gm.put(
            &routes::campaign_location_place(t.campaign.id, ithar),
            json!({ "parent": port.id }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["parent"]);

    // L'image du lieu.
    let world: WorldView =
        t.gm.upload(
            &routes::campaign_location_image(t.campaign.id, port.id),
            "image/png",
            png(4, 3, 1),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    let image = location(&world, "Port-Sombre").image.unwrap();

    // Le joueur voit Ithar et Port-Sombre (rattaché à Ithar : le Nord reste
    // caché), sans l'histoire ni le danger.
    let seen = t.player_world().await;
    let names: Vec<&str> = seen.locations.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["Ithar", "Port-Sombre"]);
    let port_seen = &seen.locations[1];
    assert_eq!(port_seen.parent, Some(ithar));
    assert_eq!(port_seen.details.description, "Une cité noyée de brume.");
    assert_eq!(port_seen.details.history, "");
    assert_eq!(port_seen.details.danger, None);
    assert_eq!(port_seen.neighbors.len(), 1);
    assert_eq!(port_seen.image, Some(image));
    t.alice
        .get(&routes::asset(image))
        .await
        .expect(StatusCode::OK);

    // Le MJ cache l'image aux joueurs : elle devient introuvable pour eux.
    t.gm.put(
        &routes::campaign_location(t.campaign.id, port.id),
        json!({
            "name": "Port-Sombre",
            "kind": ville,
            "revealed": true,
            "player_fields": ["description"],
            "details": port.details,
            "neighbors": port.neighbors,
        }),
    )
    .await
    .expect(StatusCode::OK);
    assert_eq!(t.player_world().await.locations[1].image, None);
    t.alice
        .get(&routes::asset(image))
        .await
        .expect(StatusCode::NOT_FOUND);

    // Déplacement, puis suppression du Nord : Port-Sombre est rangé ailleurs
    // avant, et survit.
    let world: WorldView =
        t.gm.put(
            &routes::campaign_location_place(t.campaign.id, port.id),
            json!({ "parent": null, "index": 0 }),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(world.locations[0].name, "Port-Sombre");
    let world: WorldView =
        t.gm.delete_with(&routes::campaign_location(t.campaign.id, nord), json!({}))
            .await
            .expect(StatusCode::OK)
            .json();
    assert_eq!(world.locations.len(), 2);

    // Types de lieux : remplacés en bloc.
    let world: WorldView =
        t.gm.put(
            &routes::campaign_location_types(t.campaign.id),
            json!({ "types": [{ "id": ville, "name": "Cité" }, { "name": "Ruine", "icon": "⌘" }] }),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(world.types.len(), 2);
    assert_eq!(location(&world, "Port-Sombre").kind, Some(ville));

    // Le joueur n'a pas accès aux routes du MJ.
    t.alice
        .get(&routes::campaign_world(t.campaign.id))
        .await
        .expect(StatusCode::UNAUTHORIZED);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_map_background_is_sent_in_tiles_and_revealed_through_the_fog() {
    let server = TestServer::new().await;
    let t = table(&server).await;
    let view = t
        .create_map(json!({ "name": "Ithar", "width": 600, "height": 400 }))
        .await;
    let map = view.map.clone();
    assert_eq!(view.layers.len(), 10);
    assert_eq!(view.players.len(), 1);
    assert_eq!(view.players[0].name, "Alice");

    // Une carte non montrée n'existe pas pour le joueur.
    t.alice
        .get(&routes::player_map(t.campaign.id, map.id))
        .await
        .expect(StatusCode::NOT_FOUND);

    // Fond de 1200 × 700 : 3 × 2 tuiles, puis 2 × 1, puis 1.
    let tile =
        |level: u8, x: u32, y: u32| routes::campaign_map_tile(t.campaign.id, map.id, level, x, y);
    t.gm.upload(&tile(0, 0, 0), "image/png", png(512, 512, 0))
        .await
        .expect(StatusCode::CONFLICT);
    let started: MapView =
        t.gm.post(
            &routes::campaign_map_background(t.campaign.id, map.id),
            json!({ "width": 1200, "height": 700 }),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!((started.map.width, started.map.height), (1200, 700));
    let reply =
        t.gm.upload(&tile(0, 2, 0), "image/png", png(512, 512, 0))
            .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["image"]);
    t.gm.upload(&tile(0, 3, 0), "image/png", png(512, 512, 0))
        .await
        .expect(StatusCode::NOT_FOUND);
    let tiles = [
        (0, 0, 0, 512, 512),
        (0, 1, 0, 512, 512),
        (0, 2, 0, 176, 512),
        (0, 0, 1, 512, 188),
        (0, 1, 1, 512, 188),
        (0, 2, 1, 176, 188),
        (1, 0, 0, 512, 350),
        (1, 1, 0, 88, 350),
    ];
    for (n, (level, x, y, w, h)) in tiles.into_iter().enumerate() {
        t.gm.upload(&tile(level, x, y), "image/png", png(w, h, n as u8))
            .await
            .expect(StatusCode::NO_CONTENT);
    }
    t.gm.post(
        &routes::campaign_map_background_finish(t.campaign.id, map.id),
        json!({}),
    )
    .await
    .expect(StatusCode::CONFLICT);
    t.gm.upload(&tile(2, 0, 0), "image/png", png(300, 175, 9))
        .await
        .expect(StatusCode::NO_CONTENT);
    let ready: MapView =
        t.gm.post(
            &routes::campaign_map_background_finish(t.campaign.id, map.id),
            json!({}),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(ready.tiles.len(), 9);
    let map = ready.map.clone();

    // Éléments : une ville, un marqueur secret, un PNJ (calque caché aux
    // joueurs), et une ville tout à l'est.
    let places = layer(&ready, "places").id;
    let npcs = layer(&ready, "npcs").id;
    let fog_layer = layer(&ready, "fog").id;
    let city = t
        .element(
            &map,
            json!({ "layer": places, "kind": "city", "points": [[100, 100]], "label": "Port-Sombre" }),
        )
        .await;
    t.element(
        &map,
        json!({ "layer": places, "kind": "marker", "points": [[150, 150]], "secret": true }),
    )
    .await;
    t.element(
        &map,
        json!({ "layer": npcs, "kind": "marker", "points": [[200, 200]] }),
    )
    .await;
    let east = t
        .element(
            &map,
            json!({ "layer": places, "kind": "village", "points": [[1150, 650]] }),
        )
        .await;
    let reply =
        t.gm.post(
            &routes::campaign_map_elements(t.campaign.id, map.id),
            json!({ "layer": fog_layer, "kind": "marker", "points": [[1, 1]] }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["layer"]);
    let reply =
        t.gm.post(
            &routes::campaign_map_elements(t.campaign.id, map.id),
            json!({ "layer": places, "kind": "road", "points": [[1, 1], [5000, 1]] }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["points"]);

    // Le MJ montre la carte : tout est encore sous le brouillard.
    let mut settings = serde_json::to_value(&map).unwrap();
    settings["shown_to_players"] = json!(true);
    t.gm.put(&routes::campaign_map(t.campaign.id, map.id), settings)
        .await
        .expect(StatusCode::OK);
    let seen = t.player_map(&map).await;
    assert!(seen.tiles.is_empty());
    assert!(seen.elements.is_empty());
    assert_eq!(seen.fog.as_ref().unwrap().visible.count(), 0);
    assert!(
        seen.layers
            .iter()
            .all(|l| l.kind.code() != "npcs" && l.kind.code() != "fog")
    );
    let first_tile = ready
        .tiles
        .iter()
        .find(|t| (t.level, t.x, t.y) == (0, 0, 0))
        .unwrap()
        .asset;
    let far_tile = ready
        .tiles
        .iter()
        .find(|t| (t.level, t.x, t.y) == (0, 2, 1))
        .unwrap()
        .asset;
    t.alice
        .get(&routes::asset(first_tile))
        .await
        .expect(StatusCode::NOT_FOUND);

    // Le groupe découvre l'ouest.
    t.fog(
        &map,
        json!({ "audience": "group", "action": "reveal",
                "shape": { "type": "rect", "x": 0, "y": 0, "width": 400, "height": 300 } }),
    )
    .await;
    let seen = t.player_map(&map).await;
    let ids: Vec<_> = seen.elements.iter().map(|e| e.id).collect();
    assert_eq!(ids, [city.id], "ni le secret, ni le PNJ, ni l'est");
    let places_seen: Vec<_> = seen.tiles.iter().map(|t| (t.level, t.x, t.y)).collect();
    assert!(places_seen.contains(&(0, 0, 0)));
    assert!(!places_seen.contains(&(0, 2, 1)));
    t.alice
        .get(&routes::asset(first_tile))
        .await
        .expect(StatusCode::OK);
    t.alice
        .get(&routes::asset(far_tile))
        .await
        .expect(StatusCode::NOT_FOUND);

    // Alice seule découvre toute la carte ; le groupe n'y gagne rien.
    t.fog(
        &map,
        json!({ "audience": "player", "player": t.alice_id, "action": "reveal",
                "shape": { "type": "all" } }),
    )
    .await;
    let seen = t.player_map(&map).await;
    assert!(seen.elements.iter().any(|e| e.id == east.id));
    assert_eq!(seen.tiles.len(), 9);
    t.alice
        .get(&routes::asset(far_tile))
        .await
        .expect(StatusCode::OK);
    let view: MapView =
        t.gm.get(&routes::campaign_map(t.campaign.id, map.id))
            .await
            .expect(StatusCode::OK)
            .json();
    assert_eq!(view.fog.players.len(), 1);
    assert_ne!(view.fog.group, FogMask::full(view.fog.grid.len()));

    // Révéler à quelqu'un d'autre qu'un joueur accepté est refusé.
    let reply =
        t.gm.post(
            &routes::campaign_map_fog(t.campaign.id, map.id),
            json!({ "audience": "player", "player": city.id, "action": "reveal",
                    "shape": { "type": "all" } }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["player"]);

    // Calque verrouillé : ses éléments ne bougent plus.
    let mut layers: Vec<Value> = view
        .layers
        .iter()
        .map(|l| serde_json::to_value(l).unwrap())
        .collect();
    for layer in &mut layers {
        if layer["kind"] == "places" {
            layer["locked"] = json!(true);
        }
    }
    t.gm.put(
        &routes::campaign_map_layers(t.campaign.id, map.id),
        json!({ "layers": layers }),
    )
    .await
    .expect(StatusCode::OK);
    let mut moved = serde_json::to_value(&city).unwrap();
    moved["points"] = json!([[120, 120]]);
    let reply =
        t.gm.put(
            &routes::campaign_map_element(t.campaign.id, map.id, city.id),
            moved,
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["layer"]);
    t.gm.delete_with(
        &routes::campaign_map_element(t.campaign.id, map.id, city.id),
        json!({}),
    )
    .await
    .expect(StatusCode::UNPROCESSABLE_ENTITY);

    // Avec un fond, les dimensions ne changent pas ; retirer le fond libère
    // les tuiles.
    let mut settings = serde_json::to_value(&map).unwrap();
    settings["width"] = json!(800);
    t.gm.put(&routes::campaign_map(t.campaign.id, map.id), settings)
        .await
        .expect(StatusCode::CONFLICT);
    let blank: MapView =
        t.gm.delete_with(
            &routes::campaign_map_background(t.campaign.id, map.id),
            json!({}),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert!(blank.tiles.is_empty());
    t.alice
        .get(&routes::asset(first_tile))
        .await
        .expect(StatusCode::NOT_FOUND);

    // Suppression de la carte.
    let world: WorldView =
        t.gm.delete_with(&routes::campaign_map(t.campaign.id, map.id), json!({}))
            .await
            .expect(StatusCode::OK)
            .json();
    assert!(world.maps.is_empty());
    t.alice
        .get(&routes::player_map(t.campaign.id, map.id))
        .await
        .expect(StatusCode::NOT_FOUND);
}

/// Un pion montre où se tient un personnage, mais l'identifiant de ce
/// personnage (un PNJ que le joueur ne connaît peut-être pas) ne lui parvient
/// pas.
#[tokio::test(flavor = "multi_thread")]
async fn a_token_does_not_reveal_which_character_it_stands_for() {
    let server = TestServer::new().await;
    let t = table(&server).await;
    let spy: Value =
        t.gm.post(
            &format!("/api/campaigns/{}/characters", t.campaign.id),
            json!({ "name": "L'espionne", "concept": "Agente du Duc" }),
        )
        .await
        .expect(StatusCode::CREATED)
        .json();
    let map = t
        .create_map(
            json!({ "name": "Ithar", "width": 1000, "height": 1000, "fog": false,
                            "shown_to_players": true }),
        )
        .await;
    let tokens = layer(&map, "characters").id;
    let token = t
        .element(
            &map.map,
            json!({ "layer": tokens, "kind": "character", "points": [[400, 400]],
                    "character": spy["id"] }),
        )
        .await;
    assert!(token.character.is_some());

    let seen = t.player_map(&map.map).await;
    assert_eq!(seen.elements.len(), 1);
    assert_eq!(seen.elements[0].id, token.id);
    assert_eq!(seen.elements[0].character, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn nested_maps_lead_players_only_to_maps_they_are_shown() {
    let server = TestServer::new().await;
    let t = table(&server).await;
    let world = t
        .create_location(json!({ "name": "Port-Sombre", "revealed": false }))
        .await;
    let port = location(&world, "Port-Sombre").id;
    let outer = t
        .create_map(
            json!({ "name": "Ithar", "width": 1000, "height": 1000, "fog": false,
                            "shown_to_players": true }),
        )
        .await;
    let inner = t
        .create_map(json!({ "name": "Port-Sombre", "width": 500, "height": 500,
                            "location": port }))
        .await;
    let places = layer(&outer, "places").id;
    let city = t
        .element(
            &outer.map,
            json!({ "layer": places, "kind": "city", "points": [[300, 300]],
                    "location": port, "target": inner.map.id }),
        )
        .await;
    assert_eq!(city.target, Some(inner.map.id));

    // Ni la sous-carte (non montrée) ni le lieu (non révélé) ne sont donnés.
    let seen = t.player_map(&outer.map).await;
    assert!(seen.fog.is_none());
    assert_eq!(seen.elements.len(), 1);
    assert_eq!(seen.elements[0].target, None);
    assert_eq!(seen.elements[0].location, None);
    assert_eq!(t.player_world().await.maps.len(), 1);

    // Le MJ révèle le lieu et montre la sous-carte.
    let mut settings = serde_json::to_value(&inner.map).unwrap();
    settings["shown_to_players"] = json!(true);
    t.gm.put(&routes::campaign_map(t.campaign.id, inner.map.id), settings)
        .await
        .expect(StatusCode::OK);
    t.gm.put(
        &routes::campaign_location(t.campaign.id, port),
        json!({ "name": "Port-Sombre", "revealed": true }),
    )
    .await
    .expect(StatusCode::OK);
    let seen = t.player_map(&outer.map).await;
    assert_eq!(seen.elements[0].target, Some(inner.map.id));
    assert_eq!(seen.elements[0].location, Some(port));
    let world = t.player_world().await;
    assert_eq!(world.maps.len(), 2);
    let inner_seen = world.maps.iter().find(|m| m.id == inner.map.id).unwrap();
    assert_eq!(inner_seen.location, Some(port));

    // Une carte ne mène pas à elle-même ; un lieu inconnu est refusé.
    let reply =
        t.gm.post(
            &routes::campaign_map_elements(t.campaign.id, outer.map.id),
            json!({ "layer": places, "kind": "city", "points": [[1, 1]],
                    "target": outer.map.id, "location": city.id }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["location", "target"]);

    // Supprimer le lieu supprime la carte qui lui est rattachée.
    let world: WorldView =
        t.gm.delete_with(&routes::campaign_location(t.campaign.id, port), json!({}))
            .await
            .expect(StatusCode::OK)
            .json();
    assert_eq!(world.maps.len(), 1);
    let view: MapView =
        t.gm.get(&routes::campaign_map(t.campaign.id, outer.map.id))
            .await
            .expect(StatusCode::OK)
            .json();
    assert_eq!(view.elements[0].target, None);
    assert_eq!(view.elements[0].location, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_world_travels_in_the_export_file_and_tiles_keep_their_size() {
    let server = TestServer::new().await;
    let t = table(&server).await;
    let ithar = t
        .create_location(json!({ "name": "Ithar", "revealed": true }))
        .await;
    let ithar = location(&ithar, "Ithar").id;
    let view = t
        .create_map(json!({ "name": "Ithar", "width": 600, "height": 400, "location": ithar }))
        .await;
    let map = view.map.clone();

    // Fond de 600 × 400 : 2 × 1 tuiles, puis 1.
    t.gm.post(
        &routes::campaign_map_background(t.campaign.id, map.id),
        json!({ "width": 600, "height": 400 }),
    )
    .await
    .expect(StatusCode::OK);
    for (n, (level, x, y, w, h)) in [(0, 0, 0, 512, 400), (0, 1, 0, 88, 400), (1, 0, 0, 300, 200)]
        .into_iter()
        .enumerate()
    {
        t.gm.upload(
            &routes::campaign_map_tile(t.campaign.id, map.id, level, x, y),
            "image/png",
            png(w, h, n as u8),
        )
        .await
        .expect(StatusCode::NO_CONTENT);
    }
    t.gm.post(
        &routes::campaign_map_background_finish(t.campaign.id, map.id),
        json!({}),
    )
    .await
    .expect(StatusCode::OK);
    t.element(
        &map,
        json!({
            "layer": layer(&view, "places").id,
            "kind": "city",
            "points": [[100, 100]],
            "label": "Port-Sombre",
            "location": ithar,
        }),
    )
    .await;
    t.fog(
        &map,
        json!({ "audience": "group", "action": "reveal", "shape": { "type": "all" } }),
    )
    .await;

    let reply = t.gm.get(&routes::campaign_export(t.campaign.id)).await;
    reply.expect(StatusCode::OK);
    let file: Value = reply.json();
    assert_eq!(
        file["world"]["maps"][0]["tiles"].as_array().unwrap().len(),
        3
    );
    let import = |file: &Value| {
        t.gm.request_raw(
            axum::http::Method::POST,
            "/api/campaigns/import",
            Some("application/json"),
            serde_json::to_vec(file).unwrap(),
            &[],
        )
    };

    // Deux tuiles échangées : chacune a la taille de l'autre.
    let mut swapped = file.clone();
    let tiles = swapped["world"]["maps"][0]["tiles"].as_array_mut().unwrap();
    let first = tiles[0]["image"].clone();
    tiles[0]["image"] = tiles[1]["image"].clone();
    tiles[1]["image"] = first;
    let reply = import(&swapped).await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    let error: ApiError = reply.json();
    assert!(
        error.fields[0].message.contains("bonne taille"),
        "{}",
        error.fields[0].message
    );

    // Le fichier intact donne une copie complète.
    let imported: Campaign = import(&file).await.expect(StatusCode::CREATED).json();
    let world: WorldView =
        t.gm.get(&routes::campaign_world(imported.id))
            .await
            .expect(StatusCode::OK)
            .json();
    let copy = &world.maps[0];
    assert_eq!(copy.location, Some(location(&world, "Ithar").id));
    let copy: MapView =
        t.gm.get(&routes::campaign_map(imported.id, copy.id))
            .await
            .expect(StatusCode::OK)
            .json();
    assert_eq!(copy.tiles.len(), 3);
    assert_eq!(copy.elements.len(), 1);
    assert_eq!(copy.elements[0].label, "Port-Sombre");
    assert_eq!(copy.fog.group.count(), copy.fog.grid.len());
    // Les tuiles copiées se lisent.
    t.gm.get(&routes::asset(copy.tiles[0].asset))
        .await
        .expect(StatusCode::OK);
}
