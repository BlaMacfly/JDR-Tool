//! Tests des statistiques qualitatives : échelles, statistiques, rangs des
//! personnages.

use std::path::Path;

use jdr_core::stats::{DEFAULT_SCALE_NAME, default_ranks, default_stats};
use jdr_core::{
    CampaignDraft, CampaignId, CharacterDraft, CharacterId, CharacterProfile, CharacterStat,
    RankDraft, RankScaleDraft, StatDraft, StatSheet, StatsDraft,
};
use jdr_db::{Database, DbError};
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

/// La fiche correspond aux valeurs par défaut de `jdr-core`.
fn assert_default_sheet(sheet: &StatSheet) {
    assert!(!sheet.internal_values);
    assert_eq!(sheet.scales.len(), 1);
    let scale = &sheet.scales[0];
    assert_eq!(scale.name, DEFAULT_SCALE_NAME);
    let expected = default_ranks();
    assert_eq!(scale.ranks.len(), expected.len());
    for (rank, expected) in scale.ranks.iter().zip(&expected) {
        assert_eq!(
            (
                &rank.name,
                &rank.description,
                &rank.color,
                &rank.icon,
                &rank.progression,
                rank.value
            ),
            (
                &expected.name,
                &expected.description,
                &expected.color,
                &expected.icon,
                &expected.progression,
                expected.value
            )
        );
    }
    let stats: Vec<(&str, &str)> = sheet
        .stats
        .iter()
        .map(|stat| (stat.name.as_str(), stat.description.as_str()))
        .collect();
    assert_eq!(stats, default_stats().collect::<Vec<_>>());
    assert!(sheet.stats.iter().all(|stat| stat.scale == scale.id));
}

fn draft_of(sheet: &StatSheet, index: usize) -> RankScaleDraft {
    let scale = &sheet.scales[index];
    RankScaleDraft {
        name: scale.name.clone(),
        ranks: scale
            .ranks
            .iter()
            .map(|rank| RankDraft {
                id: Some(rank.id),
                name: rank.name.clone(),
                description: rank.description.clone(),
                color: rank.color.clone(),
                icon: rank.icon.clone(),
                progression: rank.progression.clone(),
                condition: rank.condition.clone(),
                value: rank.value,
            })
            .collect(),
    }
}

fn stats_draft_of(sheet: &StatSheet) -> StatsDraft {
    StatsDraft {
        internal_values: sheet.internal_values,
        stats: sheet
            .stats
            .iter()
            .map(|stat| StatDraft {
                id: Some(stat.id),
                name: stat.name.clone(),
                description: stat.description.clone(),
                scale: stat.scale,
            })
            .collect(),
    }
}

#[tokio::test]
async fn a_new_campaign_starts_with_the_default_scale_and_stats() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "La Marche grise").await;
    assert_default_sheet(&db.stat_sheet(id).await.unwrap());
    assert!(matches!(
        db.stat_sheet(CampaignId::new()).await,
        Err(DbError::NotFound)
    ));
}

#[tokio::test]
async fn existing_campaigns_receive_the_same_defaults_on_upgrade() {
    let dir = tempfile::tempdir().unwrap();
    let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let old_steps = dir.path().join("anciennes");
    std::fs::create_dir(&old_steps).unwrap();
    for entry in std::fs::read_dir(&migrations).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        if name.as_str() < "0007" {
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
        for (id, code) in [
            ("01a25a00-3422-7156-95e5-3239c0f21f17", "ABCDEFGH"),
            ("01a25a00-3422-7156-95e5-3239c0f21f18", "ABCDEFGJ"),
        ] {
            sqlx::query(
                "INSERT INTO campaigns (id, name, access_code, status, created_at, updated_at) \
                 VALUES (?, 'Ancienne', ?, 'active', '2026-01-01T00:00:00.000Z', \
                 '2026-01-01T00:00:00.000Z')",
            )
            .bind(id)
            .bind(code)
            .execute(&mut conn)
            .await
            .unwrap();
        }
        conn.close().await.unwrap();
    }

    let db = Database::open(&path).await.unwrap();
    let campaigns = db.campaigns().await.unwrap();
    assert_eq!(campaigns.len(), 2);
    let first = db.stat_sheet(campaigns[0].id).await.unwrap();
    let second = db.stat_sheet(campaigns[1].id).await.unwrap();
    assert_default_sheet(&first);
    assert_default_sheet(&second);
    // Chaque campagne a ses propres échelles, rangs et statistiques.
    assert_ne!(first.scales[0].id, second.scales[0].id);
    assert_ne!(first.scales[0].ranks[0].id, second.scales[0].ranks[0].id);
    assert_ne!(first.stats[0].id, second.stats[0].id);
    db.close().await;
}

#[tokio::test]
async fn the_game_master_reshapes_a_scale_without_losing_ranked_characters() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "La Marche grise").await;
    let elara = character(&db, id, "Elara").await;
    let sheet = db.stat_sheet(id).await.unwrap();
    let force = sheet.stats[0].id;
    let charisme = sheet.stats[6].id;
    let expert = sheet.scales[0].ranks[7].id;
    let novice = sheet.scales[0].ranks[2].id;
    db.set_character_stats(
        id,
        elara,
        &[
            CharacterStat {
                stat: force,
                rank: Some(expert),
                value: Some(80),
            },
            CharacterStat {
                stat: charisme,
                rank: Some(novice),
                value: None,
            },
        ],
    )
    .await
    .unwrap();

    // Renommer « Expert », le déplacer en tête, supprimer « Novice », ajouter
    // un rang.
    let mut draft = draft_of(&sheet, 0);
    let mut expert_draft = draft.ranks.remove(7);
    expert_draft.name = "Virtuose".into();
    draft.ranks.insert(0, expert_draft);
    draft.ranks.retain(|rank| rank.id != Some(novice));
    draft.ranks.push(RankDraft {
        name: "Transcendant".into(),
        ..RankDraft::default()
    });
    db.update_rank_scale(id, sheet.scales[0].id, &draft)
        .await
        .unwrap();

    let sheet = db.stat_sheet(id).await.unwrap();
    let ranks = &sheet.scales[0].ranks;
    assert_eq!(ranks.len(), 13);
    assert_eq!((ranks[0].id, ranks[0].name.as_str()), (expert, "Virtuose"));
    assert_eq!(ranks[12].name, "Transcendant");
    assert!(ranks.iter().all(|rank| rank.id != novice));

    let stats = db.character_stats(id, elara).await.unwrap();
    assert_eq!(
        stats,
        [
            CharacterStat {
                stat: force,
                rank: Some(expert),
                value: Some(80)
            },
            // Le rang supprimé laisse la statistique « non évaluée ».
            CharacterStat {
                stat: charisme,
                rank: None,
                value: None
            }
        ]
    );
    let usage = db.stat_usage(id).await.unwrap();
    assert_eq!(usage.ranks.get(&expert), Some(&1));
    assert_eq!(usage.stats.get(&force), Some(&1));
}

#[tokio::test]
async fn stats_are_added_moved_renamed_and_removed() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "La Marche grise").await;
    let elara = character(&db, id, "Elara").await;
    let sheet = db.stat_sheet(id).await.unwrap();
    let default_scale = sheet.scales[0].id;
    let force = sheet.stats[0].id;
    let agilite = sheet.stats[1].id;
    db.set_character_stats(
        id,
        elara,
        &[
            CharacterStat {
                stat: force,
                rank: Some(sheet.scales[0].ranks[5].id),
                value: Some(55),
            },
            CharacterStat {
                stat: agilite,
                rank: Some(sheet.scales[0].ranks[5].id),
                value: None,
            },
        ],
    )
    .await
    .unwrap();

    // Une seconde échelle.
    let mastery = db
        .create_rank_scale(
            id,
            &RankScaleDraft {
                name: "Maîtrise".into(),
                ranks: vec![
                    RankDraft {
                        name: "Initié".into(),
                        ..RankDraft::default()
                    },
                    RankDraft {
                        name: "Maître".into(),
                        ..RankDraft::default()
                    },
                ],
            },
        )
        .await
        .unwrap();

    // Force passe dans la nouvelle échelle, Agilité disparaît, « Ruse »
    // arrive en tête ; système hybride activé.
    let mut draft = stats_draft_of(&sheet);
    draft.internal_values = true;
    draft.stats[0].scale = mastery;
    draft.stats.remove(1);
    draft.stats.insert(
        0,
        StatDraft {
            id: None,
            name: "Ruse".into(),
            description: String::new(),
            scale: default_scale,
        },
    );
    db.set_stats(id, &draft).await.unwrap();

    let sheet = db.stat_sheet(id).await.unwrap();
    assert!(sheet.internal_values);
    assert_eq!(sheet.scales.len(), 2);
    assert_eq!(sheet.scales[1].name, "Maîtrise");
    let names: Vec<&str> = sheet.stats.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(&names[..3], ["Ruse", "Force", "Constitution"]);
    assert_eq!(sheet.stats.len(), 13);
    assert_eq!(sheet.stats[1].scale, mastery);
    // Force a perdu son rang (autre échelle) mais garde sa valeur ; Agilité a
    // disparu avec ses rangs.
    assert_eq!(
        db.character_stats(id, elara).await.unwrap(),
        [CharacterStat {
            stat: force,
            rank: None,
            value: Some(55)
        }]
    );

    // Une échelle utilisée ne se supprime pas ; libérée, si.
    assert!(matches!(
        db.delete_rank_scale(id, mastery).await,
        Err(DbError::Conflict)
    ));
    let mut draft = stats_draft_of(&sheet);
    draft.stats[1].scale = default_scale;
    db.set_stats(id, &draft).await.unwrap();
    db.delete_rank_scale(id, mastery).await.unwrap();
    assert_eq!(db.stat_sheet(id).await.unwrap().scales.len(), 1);

    // Une échelle d'une autre campagne est refusée.
    let other = campaign(&db, "Autre").await;
    let foreign = db.stat_sheet(other).await.unwrap().scales[0].id;
    let mut draft = stats_draft_of(&db.stat_sheet(id).await.unwrap());
    draft.stats[0].scale = foreign;
    assert!(matches!(
        db.set_stats(id, &draft).await,
        Err(DbError::Conflict)
    ));
    assert!(matches!(
        db.delete_rank_scale(id, foreign).await,
        Err(DbError::NotFound)
    ));
    assert!(matches!(
        db.update_rank_scale(id, foreign, &draft_of(&sheet, 0))
            .await,
        Err(DbError::NotFound)
    ));
}

#[tokio::test]
async fn a_transferred_character_keeps_the_stats_that_exist_on_arrival() {
    let db = Database::in_memory().await.unwrap();
    let from = campaign(&db, "Départ").await;
    let to = campaign(&db, "Arrivée").await;
    let elara = character(&db, from, "Elara").await;
    let source = db.stat_sheet(from).await.unwrap();
    let rank = |name: &str| {
        source.scales[0]
            .ranks
            .iter()
            .find(|rank| rank.name == name)
            .unwrap()
            .id
    };
    db.set_character_stats(
        from,
        elara,
        &[
            CharacterStat {
                stat: source.stats[0].id, // Force : Expert
                rank: Some(rank("Expert")),
                value: Some(80),
            },
            CharacterStat {
                stat: source.stats[1].id, // Agilité : Novice
                rank: Some(rank("Novice")),
                value: None,
            },
            CharacterStat {
                stat: source.stats[2].id, // Constitution : Maître
                rank: Some(rank("Maître")),
                value: None,
            },
        ],
    )
    .await
    .unwrap();

    // À l'arrivée : pas d'Agilité, et « Maître » s'appelle « Sommité ».
    let target = db.stat_sheet(to).await.unwrap();
    let mut stats = stats_draft_of(&target);
    stats.stats.remove(1);
    db.set_stats(to, &stats).await.unwrap();
    let mut scale = draft_of(&target, 0);
    scale.ranks[8].name = "Sommité".into();
    db.update_rank_scale(to, target.scales[0].id, &scale)
        .await
        .unwrap();

    db.transfer_character(from, elara, to).await.unwrap();
    let target = db.stat_sheet(to).await.unwrap();
    let carried = db.character_stats(to, elara).await.unwrap();
    assert_eq!(
        carried,
        [
            CharacterStat {
                stat: target.stats[0].id,
                rank: Some(target.scales[0].ranks[7].id),
                value: Some(80)
            },
            CharacterStat {
                stat: target.stats[1].id,
                rank: None,
                value: None
            },
        ]
    );
    assert_eq!(target.stats[1].name, "Constitution");
    assert!(matches!(
        db.character_stats(from, elara).await,
        Err(DbError::NotFound)
    ));
}

#[tokio::test]
async fn deleting_a_campaign_or_a_character_takes_their_stats_along() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("jdr-tool.db"))
        .await
        .unwrap();
    let id = campaign(&db, "La Marche grise").await;
    let elara = character(&db, id, "Elara").await;
    let sheet = db.stat_sheet(id).await.unwrap();
    db.set_character_stats(
        id,
        elara,
        &[CharacterStat {
            stat: sheet.stats[0].id,
            rank: Some(sheet.scales[0].ranks[0].id),
            value: None,
        }],
    )
    .await
    .unwrap();
    db.delete_character(id, elara).await.unwrap();
    assert!(db.stat_usage(id).await.unwrap().stats.is_empty());

    db.delete_campaign(id).await.unwrap();
    db.close().await;

    let mut conn = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(dir.path().join("jdr-tool.db"))
        .connect()
        .await
        .unwrap();
    for query in [
        "SELECT COUNT(*) FROM rank_scales",
        "SELECT COUNT(*) FROM ranks",
        "SELECT COUNT(*) FROM stat_definitions",
        "SELECT COUNT(*) FROM character_stats",
    ] {
        let count: i64 = sqlx::query_scalar(query)
            .fetch_one(&mut conn)
            .await
            .unwrap();
        assert_eq!(count, 0, "{query}");
    }
    conn.close().await.unwrap();
}
