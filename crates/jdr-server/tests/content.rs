//! Packs de contenu, de bout en bout à travers l'API : faire un pack d'une
//! campagne, le télécharger, le ranger, l'ajouter à une autre campagne, en
//! tirer une campagne neuve, le retirer.

mod common;

use axum::http::{Method, StatusCode, header};
use common::Browser;
use jdr_core::{Campaign, Character, ContentPack};
use jdr_shared::{
    ApiError, AppliedPack, GmCharacter, ItemCatalogView, LibraryPack, PackReport, routes,
};
use serde_json::{Value, json};

async fn upload(gm: &Browser, file: &[u8]) -> common::Reply {
    gm.request_raw(
        Method::POST,
        routes::LIBRARY,
        Some("application/json"),
        file.to_vec(),
        &[],
    )
    .await
}

async fn character(gm: &Browser, campaign: &Campaign, body: Value) -> Character {
    gm.post(&routes::campaign_characters(campaign.id), body)
        .await
        .expect(StatusCode::CREATED)
        .json()
}

async fn names(gm: &Browser, campaign: &Campaign) -> Vec<String> {
    let characters: Vec<GmCharacter> = gm
        .get(&routes::campaign_characters(campaign.id))
        .await
        .expect(StatusCode::OK)
        .json();
    characters.into_iter().map(|c| c.character.name).collect()
}

async fn item_names(gm: &Browser, campaign: &Campaign) -> Vec<String> {
    let catalog: ItemCatalogView = gm
        .get(&routes::campaign_items(campaign.id))
        .await
        .expect(StatusCode::OK)
        .json();
    catalog.items.into_iter().map(|i| i.name).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pack_travels_between_campaigns() {
    let server = common::TestServer::new().await;
    let gm = server.gm().await;

    let source = gm.create_campaign("Les Marais").await;
    gm.post(
        &routes::campaign_items(source.id),
        json!({ "name": "Croc de goule", "category": "weapon" }),
    )
    .await
    .expect(StatusCode::CREATED);
    let ghoul = character(
        &gm,
        &source,
        json!({ "name": "Goule", "role": { "kind": "creature" } }),
    )
    .await;
    let hero = character(&gm, &source, json!({ "name": "Aldric" })).await;

    // Un personnage joueur ne va pas dans un pack.
    let refused = gm
        .post(
            &routes::campaign_content_pack(source.id),
            json!({ "name": "Bestiaire", "version": "1.0", "characters": [hero.id] }),
        )
        .await;
    refused.expect(StatusCode::CONFLICT);
    assert!(refused.json::<ApiError>().message.contains("joueur"));

    let made: LibraryPack = gm
        .post(
            &routes::campaign_content_pack(source.id),
            json!({
                "name": "Bestiaire",
                "version": "1.0",
                "author": "BlaMacfly",
                "license": "CC BY 4.0",
                "characters": [ghoul.id],
            }),
        )
        .await
        .expect(StatusCode::CREATED)
        .json();
    assert_eq!(made.contents.adversaries, 1);
    assert_eq!(made.contents.items, 1);
    let library: Vec<LibraryPack> = gm.get(routes::LIBRARY).await.expect(StatusCode::OK).json();
    assert_eq!(library, vec![made.clone()]);

    // Le fichier se télécharge sous un nom sûr et se relit.
    let file = gm.get(&routes::library_pack_file(made.manifest.id)).await;
    file.expect(StatusCode::OK);
    let disposition = file.headers[header::CONTENT_DISPOSITION].to_str().unwrap();
    assert!(
        disposition.contains("bestiaire.jdrpack.json"),
        "{disposition}"
    );
    let pack: ContentPack = file.json();
    assert_eq!(pack.pack.id, made.manifest.id);
    assert_eq!(pack.characters.len(), 1);

    // Ajouté à une autre campagne, puis une seconde fois sans doublon.
    let target = gm.create_campaign("Le Val").await;
    let report: PackReport = gm
        .post(
            &routes::campaign_content(target.id),
            json!({ "pack": made.manifest.id }),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(report.added.items, 1);
    assert_eq!(report.added.adversaries, 1);
    assert!(report.kept.stats > 0, "statistiques par défaut gardées");
    assert_eq!(names(&gm, &target).await, ["Goule"]);
    assert!(
        item_names(&gm, &target)
            .await
            .contains(&"Croc de goule".into())
    );
    let again: PackReport = gm
        .post(
            &routes::campaign_content(target.id),
            json!({ "pack": made.manifest.id }),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(again.added, Default::default());
    assert_eq!(names(&gm, &target).await, ["Goule"]);
    let applied: Vec<AppliedPack> = gm
        .get(&routes::campaign_content(target.id))
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(applied.len(), 1);
    assert_eq!(applied[0].name, "Bestiaire");

    // Une campagne neuve, faite du pack seul.
    let fresh: Campaign = gm
        .post(&routes::library_pack_campaign(made.manifest.id), json!({}))
        .await
        .expect(StatusCode::CREATED)
        .json();
    assert_eq!(fresh.name, "Bestiaire");
    assert_eq!(names(&gm, &fresh).await, ["Goule"]);
    assert_eq!(item_names(&gm, &fresh).await, ["Croc de goule"]);

    // Ranger le fichier téléchargé remplace le pack de même identifiant.
    let reinstalled: LibraryPack = upload(&gm, &file.body)
        .await
        .expect(StatusCode::CREATED)
        .json();
    assert_eq!(reinstalled.manifest, made.manifest);
    let library: Vec<LibraryPack> = gm.get(routes::LIBRARY).await.json();
    assert_eq!(library.len(), 1);

    // Un export de campagne n'est pas un pack ; un fichier quelconque non plus.
    let export = gm.get(&routes::campaign_export(source.id)).await;
    let refused = upload(&gm, &export.body).await;
    refused.expect(StatusCode::UNPROCESSABLE_ENTITY);
    let error: ApiError = refused.json();
    assert!(
        error.fields[0].message.contains("campagne entière"),
        "{error:?}"
    );
    let refused = upload(&gm, br#"{"bonjour": 1}"#).await;
    refused.expect(StatusCode::UNPROCESSABLE_ENTITY);
    let error: ApiError = refused.json();
    assert!(error.fields[0].message.contains("pas un pack"), "{error:?}");

    // Les joueurs n'y ont pas accès.
    let player = server.player("Alice").await;
    player
        .get(routes::LIBRARY)
        .await
        .expect(StatusCode::UNAUTHORIZED);

    // Retiré de la bibliothèque, il reste noté dans la campagne.
    gm.delete(&routes::library_pack(made.manifest.id))
        .await
        .expect(StatusCode::NO_CONTENT);
    let library: Vec<LibraryPack> = gm.get(routes::LIBRARY).await.json();
    assert!(library.is_empty());
    let applied: Vec<AppliedPack> = gm.get(&routes::campaign_content(target.id)).await.json();
    assert_eq!(applied.len(), 1);
    gm.post(
        &routes::campaign_content(target.id),
        json!({ "pack": made.manifest.id }),
    )
    .await
    .expect(StatusCode::NOT_FOUND);
}
