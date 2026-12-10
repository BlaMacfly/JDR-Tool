//! Tests de l'univers et des cartes : types et arbre des lieux, cartes, fond
//! en tuiles, calques, éléments et brouillard de guerre.

use std::path::Path;

use jdr_core::world::default_location_types;
use jdr_core::{
    BackgroundState, CampaignDraft, CampaignId, ElementDraft, ElementKind, FogAction, FogAudience,
    FogChange, FogShape, ImageFormat, ImageInfo, LayerKind, LayersDraft, LocationDraft,
    LocationField, LocationMove, LocationTypeDraft, LocationTypesDraft, MapDraft, MapPoint,
    Neighbor,
};
use jdr_db::{Database, DbError, NewImage};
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

fn place(name: &str, parent: Option<jdr_core::LocationId>) -> LocationDraft {
    LocationDraft {
        parent,
        ..LocationDraft::new(name)
    }
}

#[tokio::test]
async fn a_new_campaign_starts_with_the_example_hierarchy_of_location_types() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "Les Terres d'Ombre").await;
    let types = db.location_types(id).await.unwrap();
    let names: Vec<(&str, &str)> = types
        .iter()
        .map(|t| (t.name.as_str(), t.icon.as_str()))
        .collect();
    let expected: Vec<(String, String)> = default_location_types()
        .into_iter()
        .map(|t| (t.name, t.icon))
        .collect();
    let expected: Vec<(&str, &str)> = expected
        .iter()
        .map(|(n, i)| (n.as_str(), i.as_str()))
        .collect();
    assert_eq!(names, expected);
    assert_eq!(names[0].0, "Univers");
    assert_eq!(names[10].0, "Pièce");
}

#[tokio::test]
async fn existing_campaigns_receive_the_location_types_on_upgrade() {
    let dir = tempfile::tempdir().unwrap();
    let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let old_steps = dir.path().join("anciennes");
    std::fs::create_dir(&old_steps).unwrap();
    for entry in std::fs::read_dir(&migrations).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        if name.as_str() < "0013" {
            std::fs::copy(entry.path(), old_steps.join(&name)).unwrap();
        }
    }
    let path = dir.path().join("jdr-tool.db");
    {
        let mut conn = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true)
            .connect()
            .await
            .unwrap();
        let migrator = sqlx::migrate::Migrator::new(old_steps.as_path())
            .await
            .unwrap();
        migrator.run_direct(None, &mut conn, false).await.unwrap();
        sqlx::query(
            "INSERT INTO campaigns (id, name, access_code, status, created_at, updated_at) \
             VALUES ('01a25a00-3422-7156-95e5-3239c0f21f17', 'Ancienne', 'ABCDEFGH', 'active', \
             '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        )
        .execute(&mut conn)
        .await
        .unwrap();
        conn.close().await.unwrap();
    }

    let db = Database::open(&path).await.unwrap();
    let id = db.campaigns().await.unwrap()[0].id;
    let types = db.location_types(id).await.unwrap();
    let expected = default_location_types();
    assert_eq!(types.len(), expected.len());
    for (kind, default) in types.iter().zip(&expected) {
        assert_eq!(kind.name, default.name);
        assert_eq!(kind.icon, default.icon);
    }
    db.close().await;
}

#[tokio::test]
async fn the_game_master_reshapes_location_types_without_losing_locations() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "Les Terres d'Ombre").await;
    let types = db.location_types(id).await.unwrap();
    let ville = types.iter().find(|t| t.name == "Ville").unwrap().clone();
    let pays = types.iter().find(|t| t.name == "Pays").unwrap().clone();
    let mut draft = place("Port-Sombre", None);
    draft.kind = Some(ville.id);
    let port = db.create_location(id, &draft).await.unwrap();
    let mut draft = place("Valmire", None);
    draft.kind = Some(pays.id);
    let valmire = db.create_location(id, &draft).await.unwrap();

    // « Ville » devient « Cité », « Pays » disparaît, « Ruine » apparaît.
    let updated = db
        .set_location_types(
            id,
            &LocationTypesDraft {
                types: vec![
                    LocationTypeDraft {
                        id: None,
                        name: "Ruine".into(),
                        icon: "⌘".into(),
                    },
                    LocationTypeDraft {
                        id: Some(ville.id),
                        name: "Cité".into(),
                        icon: "🏰".into(),
                    },
                ],
            },
        )
        .await
        .unwrap();
    assert_eq!(updated.len(), 2);
    assert_eq!(updated[0].name, "Ruine");
    assert_eq!(updated[1].id, ville.id);
    assert_eq!(updated[1].name, "Cité");
    assert_eq!(db.location(id, port.id).await.unwrap().kind, Some(ville.id));
    assert_eq!(db.location(id, valmire.id).await.unwrap().kind, None);
}

#[tokio::test]
async fn locations_form_a_tree_with_symmetric_neighbors() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "Les Terres d'Ombre").await;
    let monde = db.create_location(id, &place("Ithar", None)).await.unwrap();
    let nord = db
        .create_location(id, &place("Royaume du Nord", Some(monde.id)))
        .await
        .unwrap();
    let sud = db
        .create_location(id, &place("Marches du Sud", Some(monde.id)))
        .await
        .unwrap();
    let mut draft = place("Port-Sombre", Some(nord.id));
    draft.details.description = "Une cité portuaire noyée de brume.".into();
    draft.details.danger = Some(jdr_core::DangerLevel::High);
    draft.revealed = true;
    draft.player_fields.set(LocationField::Neighbors, true);
    draft.neighbors = vec![Neighbor {
        location: sud.id,
        note: "deux jours de cheval".into(),
    }];
    let port = db.create_location(id, &draft).await.unwrap();
    assert_eq!(port.parent, Some(nord.id));
    assert_eq!(port.details.danger, Some(jdr_core::DangerLevel::High));
    assert!(port.player_fields.contains(LocationField::Neighbors));
    assert!(port.player_fields.contains(LocationField::Description));
    assert_eq!(port.neighbors.len(), 1);

    // Le voisinage se lit des deux côtés.
    let sud = db.location(id, sud.id).await.unwrap();
    assert_eq!(
        sud.neighbors,
        vec![Neighbor {
            location: port.id,
            note: "deux jours de cheval".into(),
        }]
    );

    // L'ordre de l'arbre : chaque parent avant ses enfants, les frères dans
    // leur ordre.
    let names: Vec<String> = db
        .locations(id)
        .await
        .unwrap()
        .into_iter()
        .map(|l| l.name)
        .collect();
    assert_eq!(
        names,
        ["Ithar", "Royaume du Nord", "Port-Sombre", "Marches du Sud"]
    );

    // Modifier la fiche remplace ses voisins.
    let mut draft = place("Port-Sombre", None);
    draft.neighbors = Vec::new();
    let port = db.update_location(id, port.id, &draft).await.unwrap();
    assert_eq!(
        port.parent,
        Some(nord.id),
        "la fiche ne déplace pas le lieu"
    );
    assert!(port.neighbors.is_empty());
    assert!(db.location(id, sud.id).await.unwrap().neighbors.is_empty());

    // Déplacer : sous le Sud, puis en tête des lieux racines.
    let port = db
        .move_location(
            id,
            port.id,
            LocationMove {
                parent: Some(sud.id),
                index: 0,
            },
        )
        .await
        .unwrap();
    assert_eq!(port.parent, Some(sud.id));
    db.move_location(
        id,
        sud.id,
        LocationMove {
            parent: None,
            index: 0,
        },
    )
    .await
    .unwrap();
    let names: Vec<String> = db
        .locations(id)
        .await
        .unwrap()
        .into_iter()
        .map(|l| l.name)
        .collect();
    assert_eq!(
        names,
        ["Marches du Sud", "Port-Sombre", "Ithar", "Royaume du Nord"]
    );

    // Un lieu d'une autre campagne est introuvable.
    let other = campaign(&db, "Autre").await;
    assert!(matches!(
        db.location(other, port.id).await,
        Err(DbError::NotFound)
    ));
    assert!(matches!(
        db.update_location(other, port.id, &place("X", None)).await,
        Err(DbError::NotFound)
    ));
}

#[tokio::test]
async fn deleting_a_location_removes_its_subtree_images_and_maps() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "Les Terres d'Ombre").await;
    let monde = db.create_location(id, &place("Ithar", None)).await.unwrap();
    let nord = db
        .create_location(id, &place("Royaume du Nord", Some(monde.id)))
        .await
        .unwrap();
    let port = db
        .create_location(id, &place("Port-Sombre", Some(nord.id)))
        .await
        .unwrap();
    let autre = db
        .create_location(id, &place("Ailleurs", None))
        .await
        .unwrap();
    db.set_location_image(id, port.id, Some(&image(b"port")))
        .await
        .unwrap();
    let mut draft = MapDraft::new("Plan du port", 1000, 800);
    draft.location = Some(port.id);
    let map = db.create_map(id, &draft).await.unwrap();
    db.begin_map_background(id, map.id, 1000, 800)
        .await
        .unwrap();
    db.put_map_tile(id, map.id, (0, 0, 0), &image(b"tuile"))
        .await
        .unwrap();
    let free = db
        .create_map(id, &MapDraft::new("Carte libre", 500, 500))
        .await
        .unwrap();
    assert_eq!(db.stored_image_blobs().await.unwrap(), 2);

    let (name, count) = db.delete_location(id, nord.id).await.unwrap();
    assert_eq!(name, "Royaume du Nord");
    assert_eq!(count, 2);
    let left: Vec<_> = db
        .locations(id)
        .await
        .unwrap()
        .into_iter()
        .map(|l| l.id)
        .collect();
    assert_eq!(left, [monde.id, autre.id]);
    assert!(matches!(db.map(id, map.id).await, Err(DbError::NotFound)));
    assert!(db.map(id, free.id).await.is_ok());
    assert_eq!(db.stored_image_blobs().await.unwrap(), 0);
    assert!(matches!(
        db.delete_location(id, nord.id).await,
        Err(DbError::NotFound)
    ));
}

#[tokio::test]
async fn a_location_image_replaces_the_previous_one() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "Les Terres d'Ombre").await;
    let port = db
        .create_location(id, &place("Port-Sombre", None))
        .await
        .unwrap();
    let first = db
        .set_location_image(id, port.id, Some(&image(b"un")))
        .await
        .unwrap()
        .image
        .unwrap();
    let second = db
        .set_location_image(id, port.id, Some(&image(b"deux")))
        .await
        .unwrap()
        .image
        .unwrap();
    assert_ne!(first, second);
    assert!(matches!(db.image(first).await, Err(DbError::NotFound)));
    assert_eq!(db.stored_image_blobs().await.unwrap(), 1);
    let cleared = db.set_location_image(id, port.id, None).await.unwrap();
    assert_eq!(cleared.image, None);
    assert_eq!(db.stored_image_blobs().await.unwrap(), 0);
}

#[tokio::test]
async fn a_map_starts_blank_with_the_default_layers() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "Les Terres d'Ombre").await;
    let map = db
        .create_map(id, &MapDraft::new("Ithar", 4000, 3000))
        .await
        .unwrap();
    assert_eq!(map.background, BackgroundState::None);
    assert!(map.fog);
    assert!(!map.shown_to_players);
    let layers = db.map_layers(map.id).await.unwrap();
    let kinds: Vec<LayerKind> = layers.iter().map(|l| l.kind).collect();
    assert_eq!(
        kinds,
        [
            LayerKind::Geography,
            LayerKind::Borders,
            LayerKind::Politics,
            LayerKind::Territories,
            LayerKind::Factions,
            LayerKind::Places,
            LayerKind::Npcs,
            LayerKind::Characters,
            LayerKind::Events,
            LayerKind::Fog,
        ]
    );
    let npcs = layers.iter().find(|l| l.kind == LayerKind::Npcs).unwrap();
    assert!(!npcs.shown_to_players, "les PNJ restent au MJ par défaut");
    // Tout est caché tant que le MJ ne révèle rien.
    let fog = db.map_fog(&map).await.unwrap();
    assert!(fog.group.is_empty());
    assert!(fog.players.is_empty());
}

#[tokio::test]
async fn elements_are_drawn_edited_and_removed() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "Les Terres d'Ombre").await;
    let port = db
        .create_location(id, &place("Port-Sombre", None))
        .await
        .unwrap();
    let map = db
        .create_map(id, &MapDraft::new("Ithar", 2000, 1500))
        .await
        .unwrap();
    let inner = db
        .create_map(id, &MapDraft::new("Port-Sombre", 800, 800))
        .await
        .unwrap();
    let layers = db.map_layers(map.id).await.unwrap();
    let places = layers.iter().find(|l| l.kind == LayerKind::Places).unwrap();
    let geography = layers
        .iter()
        .find(|l| l.kind == LayerKind::Geography)
        .unwrap();

    let mut city = ElementDraft::new(places.id, ElementKind::City, vec![MapPoint(400.0, 300.0)]);
    city.label = "Port-Sombre".into();
    city.location = Some(port.id);
    city.target = Some(inner.id);
    let city = city.normalized(map.width, map.height).unwrap();
    let city = db.create_map_element(id, map.id, &city).await.unwrap();
    assert_eq!(city.size, ElementKind::City.default_size());
    assert_eq!(city.color, ElementKind::City.default_color());

    let river = ElementDraft::new(
        geography.id,
        ElementKind::River,
        vec![
            MapPoint(0.0, 0.0),
            MapPoint(500.5, 200.25),
            MapPoint(1999.0, 900.0),
        ],
    )
    .normalized(map.width, map.height)
    .unwrap();
    let river = db.create_map_element(id, map.id, &river).await.unwrap();
    assert_eq!(river.points[1], MapPoint(500.5, 200.3));

    // Ordre d'affichage : calque par calque (géographie sous les lieux).
    let elements = db.map_elements(map.id).await.unwrap();
    assert_eq!(elements.len(), 2);
    assert_eq!(elements[0].id, river.id);
    assert_eq!(elements[1], city);

    let mut moved = city.draft();
    moved.points = vec![MapPoint(410.0, 320.0)];
    moved.rotation = 45.0;
    let moved = db
        .update_map_element(id, map.id, city.id, &moved)
        .await
        .unwrap();
    assert_eq!(db.map_elements(map.id).await.unwrap()[1], moved);

    // La carte ne peut plus rétrécir sous un élément.
    let mut smaller = MapDraft::new("Ithar", 1000, 1500);
    smaller.fog = true;
    assert!(matches!(
        db.update_map(id, map.id, &smaller).await,
        Err(DbError::Conflict)
    ));
    let removed = db.delete_map_element(id, map.id, river.id).await.unwrap();
    assert_eq!(removed, river);
    let resized = db.update_map(id, map.id, &smaller).await.unwrap();
    assert_eq!((resized.width, resized.height), (1000, 1500));

    // Supprimer la carte intérieure laisse la ville, sans lien.
    db.delete_map(id, inner.id).await.unwrap();
    let elements = db.map_elements(map.id).await.unwrap();
    assert_eq!(elements[0].target, None);
    assert_eq!(elements[0].location, Some(port.id));

    // Supprimer le lieu laisse aussi la ville, sans lien.
    db.delete_location(id, port.id).await.unwrap();
    assert_eq!(db.map_elements(map.id).await.unwrap()[0].location, None);

    // Introuvable depuis une autre campagne.
    let other = campaign(&db, "Autre").await;
    assert!(matches!(
        db.delete_map_element(other, map.id, city.id).await,
        Err(DbError::NotFound)
    ));
}

#[tokio::test]
async fn layers_are_reordered_renamed_and_removed_with_their_elements() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "Les Terres d'Ombre").await;
    let map = db
        .create_map(id, &MapDraft::new("Ithar", 1000, 1000))
        .await
        .unwrap();
    let layers = db.map_layers(map.id).await.unwrap();
    let geography = layers[0].clone();
    let places = layers
        .iter()
        .find(|l| l.kind == LayerKind::Places)
        .unwrap()
        .clone();
    let fog = layers.last().unwrap().clone();
    let marker = ElementDraft::new(places.id, ElementKind::Marker, vec![MapPoint(10.0, 10.0)])
        .normalized(1000, 1000)
        .unwrap();
    db.create_map_element(id, map.id, &marker).await.unwrap();
    let forest = ElementDraft::new(
        geography.id,
        ElementKind::Forest,
        vec![
            MapPoint(1.0, 1.0),
            MapPoint(50.0, 1.0),
            MapPoint(25.0, 40.0),
        ],
    )
    .normalized(1000, 1000)
    .unwrap();
    db.create_map_element(id, map.id, &forest).await.unwrap();

    let draft = |layers: Vec<&jdr_core::MapLayer>| LayersDraft {
        layers: layers
            .into_iter()
            .map(|l| jdr_core::LayerDraft {
                id: Some(l.id),
                kind: l.kind,
                name: l.name.clone(),
                visible: l.visible,
                locked: l.locked,
                shown_to_players: l.shown_to_players,
            })
            .collect(),
    };

    // Les lieux passent sous la géographie, verrouillés et renommés ; un
    // calque libre s'ajoute ; les autres calques disparaissent.
    let mut renamed = places.clone();
    renamed.name = "Cités".into();
    renamed.locked = true;
    let mut next = draft(vec![&renamed, &geography, &fog]);
    next.layers.insert(
        2,
        jdr_core::LayerDraft {
            id: None,
            kind: LayerKind::Custom,
            name: "Notes".into(),
            visible: false,
            locked: false,
            shown_to_players: false,
        },
    );
    let updated = db.set_map_layers(id, map.id, &next).await.unwrap();
    let names: Vec<&str> = updated.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(
        names,
        ["Cités", "Géographie", "Notes", "Brouillard de guerre"]
    );
    assert!(updated[0].locked);
    assert!(!updated[2].visible);
    let elements = db.map_elements(map.id).await.unwrap();
    assert_eq!(elements[0].kind, ElementKind::Marker, "ordre des calques");

    // Retirer la géographie retire sa forêt.
    let updated = db
        .set_map_layers(id, map.id, &draft(vec![&updated[0], &updated[3]]))
        .await
        .unwrap();
    assert_eq!(updated.len(), 2);
    assert_eq!(db.map_elements(map.id).await.unwrap().len(), 1);

    // Un calque qui porte des éléments ne devient pas le brouillard.
    let mut wrong = draft(vec![&updated[0], &updated[1]]);
    wrong.layers[0].kind = LayerKind::Fog;
    wrong.layers[1].kind = LayerKind::Custom;
    assert!(matches!(
        db.set_map_layers(id, map.id, &wrong).await,
        Err(DbError::Conflict)
    ));
}

#[tokio::test]
async fn a_background_is_sent_tile_by_tile_and_released_with_the_map() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "Les Terres d'Ombre").await;
    let map = db
        .create_map(id, &MapDraft::new("Ithar", 600, 400))
        .await
        .unwrap();

    // Pas de tuile hors d'un envoi.
    assert!(matches!(
        db.put_map_tile(id, map.id, (0, 0, 0), &image(b"a")).await,
        Err(DbError::Conflict)
    ));

    let started = db
        .begin_map_background(id, map.id, 1200, 700)
        .await
        .unwrap();
    assert_eq!(started.background, BackgroundState::Uploading);
    assert_eq!((started.width, started.height), (1200, 700));
    // Niveau 0 : 3 × 2 tuiles ; niveau 1 : 2 × 1 ; niveau 2 : 1.
    let tiles = [
        (0, 0, 0),
        (0, 1, 0),
        (0, 2, 0),
        (0, 0, 1),
        (0, 1, 1),
        (0, 2, 1),
        (1, 0, 0),
        (1, 1, 0),
        (2, 0, 0),
    ];
    for (n, tile) in tiles.iter().enumerate() {
        db.put_map_tile(id, map.id, *tile, &image(&[n as u8 + 1]))
            .await
            .unwrap();
    }
    // Une tuile renvoyée remplace la précédente.
    db.put_map_tile(id, map.id, (2, 0, 0), &image(b"z"))
        .await
        .unwrap();
    assert_eq!(db.stored_image_blobs().await.unwrap(), 9);
    assert!(matches!(
        db.finish_map_background(id, map.id, 10).await,
        Err(DbError::Conflict)
    ));
    let ready = db.finish_map_background(id, map.id, 9).await.unwrap();
    assert_eq!(ready.background, BackgroundState::Ready);
    let stored = db.map_tiles(map.id).await.unwrap();
    assert_eq!(stored.len(), 9);
    let (owner, of_map, tile) = db.tile_of_asset(stored[0].asset).await.unwrap().unwrap();
    assert_eq!((owner, of_map), (id, map.id));
    assert_eq!((tile.level, tile.x, tile.y), (0, 0, 0));

    // Avec un fond, la carte garde ses dimensions.
    assert!(matches!(
        db.update_map(id, map.id, &MapDraft::new("Ithar", 800, 700))
            .await,
        Err(DbError::Conflict)
    ));
    let renamed = db
        .update_map(id, map.id, &MapDraft::new("Ithar l'ancienne", 1200, 700))
        .await
        .unwrap();
    assert_eq!(renamed.name, "Ithar l'ancienne");
    assert_eq!(renamed.background, BackgroundState::Ready);

    let blank = db.remove_map_background(id, map.id).await.unwrap();
    assert_eq!(blank.background, BackgroundState::None);
    assert!(db.map_tiles(map.id).await.unwrap().is_empty());
    assert_eq!(db.stored_image_blobs().await.unwrap(), 0);

    db.begin_map_background(id, map.id, 300, 200).await.unwrap();
    db.put_map_tile(id, map.id, (0, 0, 0), &image(b"seule"))
        .await
        .unwrap();
    db.finish_map_background(id, map.id, 1).await.unwrap();
    db.delete_map(id, map.id).await.unwrap();
    assert_eq!(db.stored_image_blobs().await.unwrap(), 0);
}

#[tokio::test]
async fn the_fog_is_revealed_to_the_group_or_to_a_single_player() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "Les Terres d'Ombre").await;
    let alice = db.create_player("Alice").await.unwrap().id;
    let bruno = db.create_player("Bruno").await.unwrap().id;
    let map = db
        .create_map(id, &MapDraft::new("Ithar", 1024, 1024))
        .await
        .unwrap();
    let fog = db.map_fog(&map).await.unwrap();
    let cells = fog.grid.len();
    assert!(cells > 0);

    let change = |audience, action, shape| FogChange {
        audience,
        action,
        shape,
    };
    let west = FogShape::Rect {
        x: 0.0,
        y: 0.0,
        width: 512.0,
        height: 1024.0,
    };
    let fog = db
        .change_map_fog(
            id,
            map.id,
            &change(FogAudience::Group, FogAction::Reveal, west.clone()),
        )
        .await
        .unwrap();
    let half = fog.group.count();
    assert!(half > cells / 3 && half < cells * 2 / 3);

    // Alice voit tout ; Bruno ne voit pas l'ouest.
    db.change_map_fog(
        id,
        map.id,
        &change(
            FogAudience::Player { player: alice },
            FogAction::Reveal,
            FogShape::All,
        ),
    )
    .await
    .unwrap();
    db.change_map_fog(
        id,
        map.id,
        &change(
            FogAudience::Player { player: bruno },
            FogAction::Hide,
            west.clone(),
        ),
    )
    .await
    .unwrap();
    // Relu depuis la base.
    let fog = db.map_fog(&map).await.unwrap();
    assert_eq!(fog.players.len(), 2);
    assert_eq!(fog.visible_for(alice).count(), cells);
    assert_eq!(fog.visible_for(bruno).count(), 0);
    assert_eq!(db.visible_fog(&map, alice).await.unwrap().count(), cells);

    // Bruno revoit l'ouest, mais en propre : il reste dans la liste.
    let fog = db
        .change_map_fog(
            id,
            map.id,
            &change(
                FogAudience::Player { player: bruno },
                FogAction::Reveal,
                west,
            ),
        )
        .await
        .unwrap();
    assert_eq!(fog.players.len(), 2, "Bruno voit l'ouest en propre");
    assert_eq!(fog.visible_for(bruno).count(), half);

    // Le groupe masque tout ; Alice garde sa vue propre.
    let fog = db
        .change_map_fog(
            id,
            map.id,
            &change(FogAudience::Group, FogAction::Hide, FogShape::All),
        )
        .await
        .unwrap();
    assert!(fog.group.is_empty());
    assert_eq!(fog.visible_for(alice).count(), cells);

    // Changer les dimensions efface le brouillard.
    let resized = db
        .update_map(id, map.id, &MapDraft::new("Ithar", 2048, 1024))
        .await
        .unwrap();
    let fog = db.map_fog(&resized).await.unwrap();
    assert!(fog.group.is_empty());
    assert!(fog.players.is_empty());
    assert_ne!(fog.grid.len(), cells);
}

/// Image de test dont l'empreinte a la forme d'un SHA-256 (64 caractères).
fn image64(content: &[u8]) -> NewImage {
    let hex: String = content.iter().map(|b| format!("{b:02x}")).collect();
    NewImage {
        sha256: format!("{hex:0<64}"),
        ..image(content)
    }
}

#[tokio::test]
async fn the_world_and_its_maps_survive_export_and_import() {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD as BASE64;
    use jdr_core::{CampaignExport, CharacterDraft, CharacterProfile};

    let db = Database::in_memory().await.unwrap();
    let gm = db.ensure_gm_account().await.unwrap();
    let id = campaign(&db, "Les Terres d'Ombre").await;
    let alice = db.create_player("Alice").await.unwrap().id;
    let elara = db
        .create_character(
            id,
            &CharacterDraft {
                profile: CharacterProfile {
                    name: "Elara".into(),
                    ..CharacterProfile::default()
                },
                gm_notes: String::new(),
            },
        )
        .await
        .unwrap()
        .id;

    // Lieux : un royaume, deux villes voisines, une image.
    let types = db.location_types(id).await.unwrap();
    let kingdom = db
        .create_location(
            id,
            &LocationDraft {
                kind: Some(types[5].id),
                ..place("Ithar", None)
            },
        )
        .await
        .unwrap()
        .id;
    let haute = db
        .create_location(id, &place("Brume-Haute", Some(kingdom)))
        .await
        .unwrap()
        .id;
    let port = db
        .create_location(
            id,
            &LocationDraft {
                kind: Some(types[7].id),
                revealed: true,
                neighbors: vec![Neighbor {
                    location: haute,
                    note: "deux jours de cheval".into(),
                }],
                ..place("Port-Sombre", Some(kingdom))
            },
        )
        .await
        .unwrap()
        .id;
    db.set_location_image(id, port, Some(&image64(b"port")))
        .await
        .unwrap();

    // Cartes : le royaume, avec un fond complet, et la ville, vierge.
    let realm = db
        .create_map(
            id,
            &MapDraft {
                location: Some(kingdom),
                ..MapDraft::new("Ithar", 600, 400)
            },
        )
        .await
        .unwrap();
    let city = db
        .create_map(
            id,
            &MapDraft {
                location: Some(port),
                shown_to_players: true,
                ..MapDraft::new("Port-Sombre", 800, 800)
            },
        )
        .await
        .unwrap();
    db.begin_map_background(id, realm.id, 1200, 700)
        .await
        .unwrap();
    let tiles = [
        (0, 0, 0),
        (0, 1, 0),
        (0, 2, 0),
        (0, 0, 1),
        (0, 1, 1),
        (0, 2, 1),
        (1, 0, 0),
        (1, 1, 0),
        (2, 0, 0),
    ];
    for (n, tile) in tiles.iter().enumerate() {
        db.put_map_tile(id, realm.id, *tile, &image64(&[n as u8 + 1]))
            .await
            .unwrap();
    }
    db.finish_map_background(id, realm.id, tiles.len())
        .await
        .unwrap();

    // Calques retouchés, éléments liés au lieu, à la carte et au pion.
    let layers = db.map_layers(realm.id).await.unwrap();
    let mut draft = LayersDraft {
        layers: layers
            .iter()
            .map(|l| jdr_core::LayerDraft {
                id: Some(l.id),
                kind: l.kind,
                name: l.name.clone(),
                visible: l.visible,
                locked: l.locked,
                shown_to_players: l.shown_to_players,
            })
            .collect(),
    };
    draft.layers[0].name = "Relief".into();
    draft.layers[1].locked = true;
    let layers = db.set_map_layers(id, realm.id, &draft).await.unwrap();
    let of_kind = |kind: LayerKind| layers.iter().find(|l| l.kind == kind).unwrap().id;
    let mut town = ElementDraft::new(
        of_kind(LayerKind::Places),
        ElementKind::City,
        vec![MapPoint(900.0, 300.0)],
    );
    town.label = "Port-Sombre".into();
    town.location = Some(port);
    town.target = Some(city.id);
    town.rotation = 30.0;
    db.create_map_element(id, realm.id, &town).await.unwrap();
    let mut pawn = ElementDraft::new(
        of_kind(LayerKind::Characters),
        ElementKind::Character,
        vec![MapPoint(880.0, 320.0)],
    );
    pawn.character = Some(elara);
    db.create_map_element(id, realm.id, &pawn).await.unwrap();
    let mut woods = ElementDraft::new(
        of_kind(LayerKind::Geography),
        ElementKind::Forest,
        vec![
            MapPoint(10.0, 10.0),
            MapPoint(200.0, 20.0),
            MapPoint(150.0, 180.0),
        ],
    );
    woods.secret = true;
    db.create_map_element(id, realm.id, &woods).await.unwrap();

    // Brouillard : une moitié pour le groupe, tout pour Alice.
    let change = |audience, shape| FogChange {
        audience,
        action: FogAction::Reveal,
        shape,
    };
    db.change_map_fog(
        id,
        realm.id,
        &change(
            FogAudience::Group,
            FogShape::Rect {
                x: 0.0,
                y: 0.0,
                width: 600.0,
                height: 700.0,
            },
        ),
    )
    .await
    .unwrap();
    db.change_map_fog(
        id,
        realm.id,
        &change(FogAudience::Player { player: alice }, FogShape::All),
    )
    .await
    .unwrap();

    // Aller…
    let export = db.export_campaign(id, "tests").await.unwrap();
    let world = export.world.clone().unwrap();
    assert_eq!(world.location_types.len(), types.len());
    let names: Vec<&str> = world.locations.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["Ithar", "Brume-Haute", "Port-Sombre"]);
    assert_eq!(world.locations[2].parent, Some(0));
    assert_eq!(world.locations[2].neighbors[0].location, 1);
    let maps: Vec<&str> = world.maps.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(maps, ["Ithar", "Port-Sombre"]);
    assert_eq!(world.maps[0].tiles.len(), tiles.len());
    assert!(world.maps[1].tiles.is_empty());
    let town = &world.maps[0].elements[1];
    assert_eq!(
        (town.location, town.target, town.rotation),
        (Some(2), Some(1), 30.0)
    );

    // … et retour, par le fichier.
    let json = serde_json::to_vec(&export).unwrap();
    let export: CampaignExport = serde_json::from_slice(&json).unwrap();
    let export = export.validated().unwrap();
    let images: std::collections::HashMap<String, NewImage> = export
        .images
        .iter()
        .map(|exported| {
            let image = image64(&BASE64.decode(&exported.data).unwrap());
            assert_eq!(image.sha256, exported.sha256);
            (exported.sha256.clone(), image)
        })
        .collect();
    let imported = db.import_campaign(&export, &images, &gm).await.unwrap().id;

    // Le monde relu est le même, place pour place.
    let again = db.export_campaign(imported, "tests").await.unwrap();
    assert_eq!(again.world, export.world);

    // Le brouillard propre à Alice n'a pas voyagé ; celui du groupe, si.
    let maps = db.maps(imported).await.unwrap();
    let realm = maps.iter().find(|m| m.name == "Ithar").unwrap();
    assert_eq!(realm.background, BackgroundState::Ready);
    let fog = db.map_fog(realm).await.unwrap();
    assert!(fog.players.is_empty());
    assert!(fog.group.count() > 0 && fog.group.count() < fog.grid.len());
    // Les liens visent les nouveaux identifiants.
    let elements = db.map_elements(realm.id).await.unwrap();
    let town = elements
        .iter()
        .find(|e| e.kind == ElementKind::City)
        .unwrap();
    let city = maps.iter().find(|m| m.name == "Port-Sombre").unwrap();
    assert_eq!(town.target, Some(city.id));
    let locations = db.locations(imported).await.unwrap();
    assert_eq!(
        town.location,
        locations
            .iter()
            .find(|l| l.name == "Port-Sombre")
            .map(|l| l.id)
    );
    let characters = db.characters(imported).await.unwrap();
    let pawn = elements
        .iter()
        .find(|e| e.kind == ElementKind::Character)
        .unwrap();
    assert_eq!(pawn.character, Some(characters[0].character.id));
}
