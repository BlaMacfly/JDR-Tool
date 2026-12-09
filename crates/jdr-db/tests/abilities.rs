//! Tests des compétences et capacités : catalogue de la campagne, maîtrise
//! des personnages, transfert.

use jdr_core::abilities::ABILITIES_MAX;
use jdr_core::{
    AbilityDraft, AbilityKind, CampaignDraft, CampaignId, CharacterAbility, CharacterDraft,
    CharacterId, CharacterProfile, RankDraft, RankScaleDraft, RankScaleId, StatSheet,
};
use jdr_db::{Database, DbError};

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

fn mastery() -> RankScaleDraft {
    RankScaleDraft {
        name: "Maîtrise".into(),
        ranks: ["Initié", "Adepte", "Maître"]
            .into_iter()
            .map(|name| RankDraft {
                name: name.into(),
                ..RankDraft::default()
            })
            .collect(),
    }
}

fn skill(name: &str, scale: Option<RankScaleId>) -> AbilityDraft {
    AbilityDraft {
        kind: AbilityKind::Skill,
        name: name.into(),
        description: String::new(),
        scale,
        open_to_players: false,
    }
}

/// Le rang `index` de l'échelle `scale`.
fn rank(sheet: &StatSheet, scale: RankScaleId, index: usize) -> jdr_core::RankId {
    sheet.scale(scale).unwrap().ranks[index].id
}

#[tokio::test]
async fn the_catalog_is_kept_and_sorted() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "La Marche grise").await;
    let scale = db.create_rank_scale(id, &mastery()).await.unwrap();

    let sight = db
        .create_ability(
            id,
            &AbilityDraft {
                kind: AbilityKind::Racial,
                open_to_players: true,
                ..skill("Vision nocturne", None)
            },
        )
        .await
        .unwrap();
    let sword = db
        .create_ability(id, &skill("Escrime", Some(scale)))
        .await
        .unwrap();
    db.create_ability(id, &skill("acrobatie", None))
        .await
        .unwrap();
    assert!(sight.open_to_players);
    assert_eq!(sword.scale, Some(scale));

    let catalog = db.abilities(id).await.unwrap();
    let names: Vec<_> = catalog.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["acrobatie", "Escrime", "Vision nocturne"]);

    let renamed = db
        .update_ability(
            id,
            sword.id,
            &AbilityDraft {
                description: "L'art de la lame.".into(),
                kind: AbilityKind::Technique,
                ..skill("Escrime d'Orme", Some(scale))
            },
        )
        .await
        .unwrap();
    assert_eq!(renamed.kind, AbilityKind::Technique);
    assert_eq!(renamed.description, "L'art de la lame.");

    // Une échelle d'une autre campagne est refusée, comme une capacité
    // d'une autre campagne.
    let other = campaign(&db, "Autre").await;
    let foreign = db.create_rank_scale(other, &mastery()).await.unwrap();
    assert!(matches!(
        db.create_ability(id, &skill("Lancer", Some(foreign))).await,
        Err(DbError::Conflict)
    ));
    assert!(matches!(
        db.update_ability(other, sword.id, &skill("x", None)).await,
        Err(DbError::NotFound)
    ));
    assert!(matches!(
        db.delete_ability(other, sword.id).await,
        Err(DbError::NotFound)
    ));

    let deleted = db.delete_ability(id, sight.id).await.unwrap();
    assert_eq!(deleted.name, "Vision nocturne");
    assert_eq!(db.abilities(id).await.unwrap().len(), 2);
}

#[tokio::test]
async fn the_catalog_is_bounded() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "La Marche grise").await;
    for n in 0..ABILITIES_MAX {
        db.create_ability(id, &skill(&format!("Compétence {n}"), None))
            .await
            .unwrap();
    }
    assert!(matches!(
        db.create_ability(id, &skill("Une de trop", None)).await,
        Err(DbError::Conflict)
    ));
}

#[tokio::test]
async fn characters_keep_their_mastery_until_it_loses_its_meaning() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "La Marche grise").await;
    let scale = db.create_rank_scale(id, &mastery()).await.unwrap();
    let sword = db
        .create_ability(id, &skill("Escrime", Some(scale)))
        .await
        .unwrap();
    let herbs = db
        .create_ability(id, &skill("Herboristerie", Some(scale)))
        .await
        .unwrap();
    let elara = character(&db, id, "Elara").await;
    let sheet = db.stat_sheet(id).await.unwrap();

    let stored = db
        .set_character_abilities(
            id,
            elara,
            &[
                CharacterAbility {
                    ability: sword.id,
                    rank: Some(rank(&sheet, scale, 2)),
                    value: Some(70),
                    note: "Lame d'Orme".into(),
                },
                CharacterAbility {
                    ability: herbs.id,
                    rank: Some(rank(&sheet, scale, 0)),
                    value: None,
                    note: String::new(),
                },
            ],
        )
        .await
        .unwrap();
    assert_eq!(stored.len(), 2);
    assert_eq!(
        db.character_abilities(id, elara).await.unwrap(),
        stored,
        "relu tel qu'écrit"
    );

    // Usages : deux rangs désignés, deux capacités dans l'échelle, qui ne se
    // supprime donc pas.
    let usage = db.stat_usage(id).await.unwrap();
    assert_eq!(usage.ranks.get(&rank(&sheet, scale, 2)), Some(&1));
    assert_eq!(usage.ability_scales.get(&scale), Some(&2));
    assert_eq!(db.ability_usage(id).await.unwrap().get(&sword.id), Some(&1));
    assert!(matches!(
        db.delete_rank_scale(id, scale).await,
        Err(DbError::Conflict)
    ));

    // Un rang retiré de l'échelle laisse la maîtrise non évaluée.
    let mut without_master = mastery();
    without_master.ranks = sheet.scale(scale).unwrap().ranks[..2]
        .iter()
        .map(|r| RankDraft {
            id: Some(r.id),
            name: r.name.clone(),
            ..RankDraft::default()
        })
        .collect();
    db.update_rank_scale(id, scale, &without_master)
        .await
        .unwrap();
    let after = db.character_abilities(id, elara).await.unwrap();
    let sword_entry = after.iter().find(|e| e.ability == sword.id).unwrap();
    assert_eq!(sword_entry.rank, None);
    assert_eq!(sword_entry.value, Some(70));
    assert_eq!(sword_entry.note, "Lame d'Orme");

    // Une capacité qui change d'échelle perd ses rangs ; une capacité
    // supprimée disparaît des personnages.
    let other_scale = db.create_rank_scale(id, &mastery()).await.unwrap();
    db.update_ability(id, herbs.id, &skill("Herboristerie", Some(other_scale)))
        .await
        .unwrap();
    let after = db.character_abilities(id, elara).await.unwrap();
    assert!(after.iter().all(|e| e.rank.is_none()));
    db.delete_ability(id, sword.id).await.unwrap();
    let after = db.character_abilities(id, elara).await.unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].ability, herbs.id);

    // Une capacité d'une autre campagne est ignorée à l'écriture.
    let other = campaign(&db, "Autre").await;
    let foreign = db
        .create_ability(other, &skill("Lancer", None))
        .await
        .unwrap();
    let stored = db
        .set_character_abilities(
            id,
            elara,
            &[CharacterAbility {
                ability: foreign.id,
                rank: None,
                value: None,
                note: String::new(),
            }],
        )
        .await
        .unwrap();
    assert!(stored.is_empty());
    assert!(matches!(
        db.character_abilities(other, elara).await,
        Err(DbError::NotFound)
    ));
}

#[tokio::test]
async fn a_transfer_carries_abilities_found_on_arrival() {
    let db = Database::in_memory().await.unwrap();
    let from = campaign(&db, "Départ").await;
    let to = campaign(&db, "Arrivée").await;
    let from_scale = db.create_rank_scale(from, &mastery()).await.unwrap();
    let to_scale = db.create_rank_scale(to, &mastery()).await.unwrap();
    let sword = db
        .create_ability(from, &skill("Escrime", Some(from_scale)))
        .await
        .unwrap();
    let lost = db
        .create_ability(from, &skill("Chant elfique", None))
        .await
        .unwrap();
    let arrival = db
        .create_ability(to, &skill("escrime", Some(to_scale)))
        .await
        .unwrap();
    // Même nom, autre nature : pas la même capacité.
    db.create_ability(
        to,
        &AbilityDraft {
            kind: AbilityKind::Power,
            ..skill("Chant elfique", None)
        },
    )
    .await
    .unwrap();

    let elara = character(&db, from, "Elara").await;
    let sheet = db.stat_sheet(from).await.unwrap();
    db.set_character_abilities(
        from,
        elara,
        &[
            CharacterAbility {
                ability: sword.id,
                rank: Some(rank(&sheet, from_scale, 1)),
                value: Some(12),
                note: "Lame d'Orme".into(),
            },
            CharacterAbility {
                ability: lost.id,
                rank: None,
                value: None,
                note: String::new(),
            },
        ],
    )
    .await
    .unwrap();

    db.transfer_character(from, elara, to).await.unwrap();
    let carried = db.character_abilities(to, elara).await.unwrap();
    let to_sheet = db.stat_sheet(to).await.unwrap();
    assert_eq!(
        carried,
        [CharacterAbility {
            ability: arrival.id,
            rank: Some(rank(&to_sheet, to_scale, 1)),
            value: Some(12),
            note: "Lame d'Orme".into(),
        }]
    );
    assert_eq!(db.ability_usage(from).await.unwrap().len(), 0);
}
