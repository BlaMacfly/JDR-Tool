//! Packs de contenu : faire un pack des règles et des créatures d'une
//! campagne, le ranger dans la bibliothèque, l'ajouter à une autre campagne
//! (fusion par nom), puis l'ajouter une seconde fois sans rien dupliquer.

use std::collections::HashMap;

use jdr_core::pack::{PackContents, PackManifest};
use jdr_core::{
    AbilityDraft, AbilityKind, CampaignDraft, CampaignId, CharacterAbility, CharacterDraft,
    CharacterKind, CharacterProfile, CharacterRole, CharacterStat, ContentPack, RankDraft,
    RankScaleDraft, StatDraft, StatsDraft, User,
};
use jdr_db::{Database, PackError};

fn rank(name: &str) -> RankDraft {
    RankDraft {
        name: name.into(),
        ..RankDraft::default()
    }
}

async fn campaign(db: &Database, gm: &User, name: &str) -> CampaignId {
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

/// Ajoute à la campagne une échelle, une statistique sur cette échelle et
/// une compétence qui s'y mesure.
async fn add_darkness(db: &Database, campaign: CampaignId, ranks: &[&str]) {
    let scale = db
        .create_rank_scale(
            campaign,
            &RankScaleDraft {
                name: "Puissance".into(),
                ranks: ranks.iter().map(|r| rank(r)).collect(),
            },
        )
        .await
        .unwrap();
    let sheet = db.stat_sheet(campaign).await.unwrap();
    let mut stats: Vec<StatDraft> = sheet
        .stats
        .iter()
        .map(|stat| StatDraft {
            id: Some(stat.id),
            name: stat.name.clone(),
            description: stat.description.clone(),
            scale: stat.scale,
        })
        .collect();
    stats.push(StatDraft {
        id: None,
        name: "Ténèbres".into(),
        description: String::new(),
        scale,
    });
    db.set_stats(
        campaign,
        &StatsDraft {
            internal_values: false,
            stats,
        },
    )
    .await
    .unwrap();
}

fn manifest(name: &str) -> PackManifest {
    PackManifest {
        id: uuid::Uuid::from_u128(0x1234),
        name: name.into(),
        version: "1.0".into(),
        author: "BlaMacfly".into(),
        description: String::new(),
        license: "CC BY 4.0".into(),
    }
}

#[tokio::test]
async fn a_pack_merges_into_another_campaign() {
    let db = Database::in_memory().await.unwrap();
    let gm = db.ensure_gm_account().await.unwrap();

    // Source : une créature avec une statistique et une compétence sur une
    // échelle propre au pack, et un personnage joueur.
    let source = campaign(&db, &gm, "Les Marais").await;
    add_darkness(&db, source, &["Faible", "Forte", "Écrasante"]).await;
    let sheet = db.stat_sheet(source).await.unwrap();
    let darkness = sheet.stats.iter().find(|s| s.name == "Ténèbres").unwrap();
    let power = sheet.scale(darkness.scale).unwrap();
    let bite = db
        .create_ability(
            source,
            &AbilityDraft {
                kind: AbilityKind::Active,
                name: "Morsure".into(),
                description: String::new(),
                scale: Some(power.id),
                open_to_players: false,
            },
        )
        .await
        .unwrap();
    let ghoul = db
        .create_character_with_role(
            source,
            &CharacterDraft {
                profile: CharacterProfile {
                    name: "Goule".into(),
                    ..CharacterProfile::default()
                },
                ..CharacterDraft::default()
            },
            &CharacterRole {
                kind: CharacterKind::Creature,
                ..CharacterRole::default()
            },
        )
        .await
        .unwrap();
    db.set_character_stats(
        source,
        ghoul.id,
        &[CharacterStat {
            stat: darkness.id,
            rank: Some(power.ranks[2].id),
            value: None,
        }],
    )
    .await
    .unwrap();
    db.set_character_abilities(
        source,
        ghoul.id,
        &[CharacterAbility {
            ability: bite.id,
            rank: Some(power.ranks[1].id),
            value: None,
            note: "Paralyse.".into(),
        }],
    )
    .await
    .unwrap();
    let hero = db
        .create_character(
            source,
            &CharacterDraft {
                profile: CharacterProfile {
                    name: "Aldric".into(),
                    ..CharacterProfile::default()
                },
                ..CharacterDraft::default()
            },
        )
        .await
        .unwrap();

    // Un personnage joueur ne va pas dans un pack.
    let refused = db
        .export_content_pack(source, manifest("Bestiaire"), &[hero.id], "essai")
        .await;
    assert!(matches!(refused, Err(PackError::Refused(m)) if m.contains("joueur")));

    let pack = db
        .export_content_pack(source, manifest("Bestiaire"), &[ghoul.id], "essai")
        .await
        .unwrap()
        .validated()
        .unwrap();
    assert_eq!(pack.characters.len(), 1);
    let file = serde_json::to_vec(&pack).unwrap();
    let pack: ContentPack = serde_json::from_slice(&file).unwrap();

    // Bibliothèque : rangé, relu, remplacé par une nouvelle version.
    let installed = db.install_content_pack(&pack, &file, &gm).await.unwrap();
    assert_eq!(installed.contents.adversaries, 1);
    assert_eq!(db.content_pack_file(pack.pack.id).await.unwrap(), file);
    let mut newer = pack.clone();
    newer.pack.version = "1.1".into();
    db.install_content_pack(&newer, &file, &gm).await.unwrap();
    let library = db.content_packs().await.unwrap();
    assert_eq!(library.len(), 1);
    assert_eq!(library[0].manifest.version, "1.1");

    // Cible : une échelle « Puissance » aux rangs différents, qui force le
    // pack à ajouter la sienne sous un autre nom.
    let target = campaign(&db, &gm, "Le Val").await;
    add_darkness(&db, target, &["Basse", "Haute"]).await;
    let before = db.stat_sheet(target).await.unwrap();

    let report = db
        .apply_content_pack(target, &pack, &HashMap::new(), &gm)
        .await
        .unwrap();
    assert_eq!(report.added.scales, 1);
    assert_eq!(report.added.stats, 1, "Ténèbres, sur l'échelle ajoutée");
    assert_eq!(report.added.abilities, 1);
    assert_eq!(report.added.adversaries, 1);
    assert_eq!(
        report.kept.stats as usize,
        before.stats.len() - 1,
        "les statistiques par défaut sont gardées"
    );
    assert!(
        report
            .renamed
            .contains(&"Puissance → Puissance (Bestiaire)".to_owned()),
        "{:?}",
        report.renamed
    );
    assert!(
        report
            .renamed
            .contains(&"Ténèbres → Ténèbres (Bestiaire)".to_owned()),
        "{:?}",
        report.renamed
    );

    // La goule arrive avec ses rangs, sur l'échelle du pack.
    let sheet = db.stat_sheet(target).await.unwrap();
    let new_scale = sheet
        .scales
        .iter()
        .find(|s| s.name == "Puissance (Bestiaire)")
        .unwrap();
    assert_eq!(new_scale.ranks.len(), 3);
    let new_stat = sheet
        .stats
        .iter()
        .find(|s| s.name == "Ténèbres (Bestiaire)")
        .unwrap();
    assert_eq!(new_stat.scale, new_scale.id);
    let characters = db.characters(target).await.unwrap();
    let ghoul = &characters
        .iter()
        .find(|c| c.character.name == "Goule")
        .unwrap()
        .character;
    assert_eq!(ghoul.role.kind, CharacterKind::Creature);
    let stats = db.character_stats(target, ghoul.id).await.unwrap();
    let darkness = stats.iter().find(|s| s.stat == new_stat.id).unwrap();
    assert_eq!(darkness.rank, Some(new_scale.ranks[2].id));
    let abilities = db.character_abilities(target, ghoul.id).await.unwrap();
    assert_eq!(abilities.len(), 1);
    assert_eq!(abilities[0].rank, Some(new_scale.ranks[1].id));
    assert_eq!(abilities[0].note, "Paralyse.");

    // Une seconde fois : tout est déjà là.
    let again = db
        .apply_content_pack(target, &pack, &HashMap::new(), &gm)
        .await
        .unwrap();
    assert_eq!(again.added, PackContents::default(), "{again:?}");
    assert!(again.renamed.is_empty());
    assert_eq!(again.kept.adversaries, 1);
    assert_eq!(db.characters(target).await.unwrap().len(), 1);
    let applied = db.applied_content_packs(target).await.unwrap();
    assert_eq!(applied.len(), 1);
    assert_eq!(applied[0].name, "Bestiaire");

    // Retiré de la bibliothèque, il reste dans la campagne.
    db.remove_content_pack(pack.pack.id, &gm).await.unwrap();
    assert!(db.content_packs().await.unwrap().is_empty());
    assert_eq!(db.applied_content_packs(target).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_refused_pack_leaves_nothing_behind() {
    let db = Database::in_memory().await.unwrap();
    let gm = db.ensure_gm_account().await.unwrap();
    let source = campaign(&db, &gm, "Les Marais").await;
    add_darkness(&db, source, &["Faible", "Forte"]).await;
    let pack = db
        .export_content_pack(source, manifest("Bestiaire"), &[], "essai")
        .await
        .unwrap();

    // Une campagne déjà pleine de statistiques : celle du pack n'y tient pas.
    let target = campaign(&db, &gm, "Le Val").await;
    let sheet = db.stat_sheet(target).await.unwrap();
    let scale = sheet.scales[0].id;
    let mut stats: Vec<StatDraft> = sheet
        .stats
        .iter()
        .map(|stat| StatDraft {
            id: Some(stat.id),
            name: stat.name.clone(),
            description: String::new(),
            scale: stat.scale,
        })
        .collect();
    while stats.len() < jdr_core::stats::STATS_MAX {
        stats.push(StatDraft {
            id: None,
            name: format!("Stat {}", stats.len()),
            description: String::new(),
            scale,
        });
    }
    db.set_stats(
        target,
        &StatsDraft {
            internal_values: false,
            stats,
        },
    )
    .await
    .unwrap();
    let before = db.stat_sheet(target).await.unwrap();

    let refused = db
        .apply_content_pack(target, &pack, &HashMap::new(), &gm)
        .await;
    assert!(
        matches!(&refused, Err(PackError::Refused(m)) if m.contains("statistiques")),
        "{refused:?}"
    );
    // L'échelle « Puissance », ajoutée avant la statistique, a été défaite.
    assert_eq!(db.stat_sheet(target).await.unwrap(), before);
    assert!(db.applied_content_packs(target).await.unwrap().is_empty());
}
