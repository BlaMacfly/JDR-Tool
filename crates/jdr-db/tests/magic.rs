//! Tests de la magie et des états : écoles et sorts de la campagne, magie et
//! états des personnages, règles qui les lisent, transfert.

use jdr_core::magic::{
    CharacterMagic, CharacterSchool, CharacterSpell, DEFAULT_SCHOOLS, SchoolDraft, SpellDraft,
    spell_access, spell_roll,
};
use jdr_core::rules::Condition;
use jdr_core::states::{CharacterState, DEFAULT_STATES, StateDraft};
use jdr_core::{
    CampaignDraft, CampaignId, CharacterDraft, CharacterId, CharacterProfile, CharacterStat,
    RankScaleDraft, SpellId, StatModifier, StateId,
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

#[tokio::test]
async fn schools_spells_and_states_live_with_the_campaign() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "Les Cendres").await;

    // Les écoles et les états de départ sont proposés à la création.
    let schools = db.schools(id).await.unwrap();
    assert_eq!(schools.len(), DEFAULT_SCHOOLS.len());
    let sheet = db.stat_sheet(id).await.unwrap();
    let fire = schools.iter().find(|s| s.name == "Feu").unwrap();
    let intelligence = sheet
        .stats
        .iter()
        .find(|s| s.name == "Intelligence")
        .unwrap();
    assert_eq!(fire.stat, Some(intelligence.id));
    assert_eq!(fire.scale, Some(sheet.scales[0].id));
    assert_eq!(db.states(id).await.unwrap().len(), DEFAULT_STATES.len());
    assert_eq!(db.seed_schools(id).await.unwrap(), 0);

    // Une école avec ses conditions d'accès.
    let fourth = sheet.scales[0].ranks[3].id;
    let mut draft = fire.draft();
    draft.access = Some(Condition::Stat {
        stat: intelligence.id.as_uuid(),
        rank: fourth.as_uuid(),
    });
    draft.origin = "Le premier feu volé aux dieux.".into();
    let fire = db.update_school(id, fire.id, &draft).await.unwrap();
    assert_eq!(fire.access, draft.access);

    // Un sort, son jet et ses conditions.
    let book = db.rule_book(id).await.unwrap();
    let mut spell = SpellDraft::new(fire.id);
    spell.name = "Boule de feu".into();
    spell.rank = Some(sheet.scales[0].ranks[1].id);
    spell.roll = "2d6 + [magie]".into();
    spell.conditions = Some(Condition::Level { level: 2 });
    let spell = spell.validated(SpellId::new(), &book.catalog()).unwrap();
    let stored = db.create_spell(id, &spell).await.unwrap();
    assert_eq!(stored, spell);

    // Un état qui affaiblit l'Intelligence.
    let dazed = StateDraft {
        name: "Sonné".into(),
        modifiers: vec![StatModifier {
            stat: intelligence.id,
            ranks: -1,
            value: -10,
        }],
        ..StateDraft::default()
    }
    .validated(StateId::new(), &sheet)
    .unwrap();
    let dazed = db.create_state(id, &dazed).await.unwrap();
    assert_eq!(dazed.modifiers.len(), 1);

    // Un personnage qui connaît le sort, pratique l'école, est niveau 3.
    let elara = character(&db, id, "Elara").await;
    let mut draft = CharacterDraft {
        profile: db.character(id, elara).await.unwrap().profile(),
        gm_notes: String::new(),
    };
    draft.profile.sheet.level = Some(3);
    db.update_character(id, elara, &draft).await.unwrap();
    db.set_character_stats(
        id,
        elara,
        &[CharacterStat {
            stat: intelligence.id,
            rank: Some(fourth),
            value: None,
        }],
    )
    .await
    .unwrap();
    let magic = CharacterMagic {
        schools: vec![CharacterSchool {
            school: fire.id,
            rank: Some(sheet.scales[0].ranks[2].id),
            value: None,
        }],
        spells: vec![CharacterSpell {
            spell: spell.id,
            note: "Appris à l'académie".into(),
        }],
    };
    assert_eq!(
        db.set_character_magic(id, elara, &magic).await.unwrap(),
        magic
    );

    let book = db.rule_book(id).await.unwrap();
    let character = db.character(id, elara).await.unwrap();
    let record = db.character_record(&book, &character).await.unwrap();
    let facts = record.facts(&book);
    assert!(spell_access(&spell, true, &facts).usable);
    // Sans système hybride, une statistique vaut la place de son rang
    // (le quatrième rang de l'échelle vaut 4).
    assert_eq!(spell_roll(&spell, &facts).unwrap().0, "2d6+4");

    // Sonné : l'Intelligence descend d'un rang, l'accès à l'école se perd.
    db.set_character_states(
        id,
        elara,
        &[CharacterState {
            state: dazed.id,
            note: String::new(),
        }],
    )
    .await
    .unwrap();
    let record = db.character_record(&book, &character).await.unwrap();
    let book = db.rule_book(id).await.unwrap();
    let facts = record.facts(&book);
    let access = spell_access(&spell, true, &facts);
    assert!(!access.usable);
    assert!(access.reasons[0].contains("Intelligence"), "{access:?}");

    // Changer l'échelle de l'école efface maîtrises et rangs requis.
    let other = db
        .create_rank_scale(
            id,
            &RankScaleDraft {
                name: "Cercles".into(),
                ranks: vec![jdr_core::RankDraft {
                    name: "Premier cercle".into(),
                    ..Default::default()
                }],
            },
        )
        .await
        .unwrap();
    let mut draft = fire.draft();
    draft.scale = Some(other);
    db.update_school(id, fire.id, &draft).await.unwrap();
    let magic = db.character_magic(id, elara).await.unwrap();
    assert_eq!(magic.schools[0].rank, None);
    assert_eq!(db.spells(id).await.unwrap()[0].rank, None);
    // Une échelle utilisée par une école ne se supprime pas.
    assert!(matches!(
        db.delete_rank_scale(id, other).await,
        Err(DbError::Conflict)
    ));

    // Supprimer l'école emporte ses sorts et la magie des personnages.
    db.delete_school(id, fire.id).await.unwrap();
    assert!(db.spells(id).await.unwrap().is_empty());
    assert_eq!(
        db.character_magic(id, elara).await.unwrap(),
        CharacterMagic::default()
    );
    db.delete_state(id, dazed.id).await.unwrap();
    assert!(db.character_states(id, elara).await.unwrap().is_empty());
}

#[tokio::test]
async fn rank_conditions_are_stored_and_magic_follows_a_transfer() {
    let db = Database::in_memory().await.unwrap();
    let from = campaign(&db, "Avant").await;
    let to = campaign(&db, "Après").await;

    // Une condition de progression sur un rang.
    let sheet = db.stat_sheet(from).await.unwrap();
    let scale = &sheet.scales[0];
    let mut draft = RankScaleDraft {
        name: scale.name.clone(),
        ranks: scale
            .ranks
            .iter()
            .map(|rank| jdr_core::RankDraft {
                id: Some(rank.id),
                name: rank.name.clone(),
                description: rank.description.clone(),
                color: rank.color.clone(),
                icon: rank.icon.clone(),
                progression: rank.progression.clone(),
                condition: None,
                value: rank.value,
            })
            .collect(),
    };
    draft.ranks[1].condition = Some(Condition::Level { level: 4 });
    let draft = draft.normalized().unwrap();
    db.update_rank_scale(from, scale.id, &draft).await.unwrap();
    let sheet = db.stat_sheet(from).await.unwrap();
    assert_eq!(
        sheet.scales[0].ranks[1].condition,
        Some(Condition::Level { level: 4 })
    );

    // Magie et états suivent un personnage transféré, par le nom.
    let book = db.rule_book(from).await.unwrap();
    let fire = book.schools.iter().find(|s| s.name == "Feu").unwrap();
    let mut spell = SpellDraft::new(fire.id);
    spell.name = "Flammèche".into();
    spell.rank = Some(sheet.scales[0].ranks[0].id);
    let spell = spell.validated(SpellId::new(), &book.catalog()).unwrap();
    db.create_spell(from, &spell).await.unwrap();
    let target_book = db.rule_book(to).await.unwrap();
    let target_fire = target_book
        .schools
        .iter()
        .find(|s| s.name == "Feu")
        .unwrap();
    let mut twin = SpellDraft::new(target_fire.id);
    twin.name = "flammèche".into();
    let twin = twin
        .validated(SpellId::new(), &target_book.catalog())
        .unwrap();
    db.create_spell(to, &twin).await.unwrap();

    let hero = character(&db, from, "Héros").await;
    db.set_character_magic(
        from,
        hero,
        &CharacterMagic {
            schools: vec![CharacterSchool {
                school: fire.id,
                rank: Some(sheet.scales[0].ranks[1].id),
                value: Some(40),
            }],
            spells: vec![CharacterSpell {
                spell: spell.id,
                note: "x".into(),
            }],
        },
    )
    .await
    .unwrap();
    let poisoned = book.states.iter().find(|s| s.name == "Empoisonné").unwrap();
    db.set_character_states(
        from,
        hero,
        &[CharacterState {
            state: poisoned.id,
            note: "vouivre".into(),
        }],
    )
    .await
    .unwrap();

    db.transfer_character(from, hero, to).await.unwrap();
    let magic = db.character_magic(to, hero).await.unwrap();
    assert_eq!(magic.schools.len(), 1);
    assert_eq!(magic.schools[0].school, target_fire.id);
    let target_sheet = db.stat_sheet(to).await.unwrap();
    assert_eq!(
        magic.schools[0].rank,
        Some(target_sheet.scales[0].ranks[1].id)
    );
    assert_eq!(magic.spells[0].spell, twin.id);
    let states = db.character_states(to, hero).await.unwrap();
    assert_eq!(states.len(), 1);
    assert_eq!(states[0].note, "vouivre");
    assert_ne!(states[0].state, poisoned.id);
}

#[tokio::test]
async fn a_school_without_campaign_references_is_refused() {
    let db = Database::in_memory().await.unwrap();
    let one = campaign(&db, "Une").await;
    let two = campaign(&db, "Deux").await;
    let foreign = db.stat_sheet(two).await.unwrap();
    let draft = SchoolDraft {
        name: "Runes".into(),
        scale: Some(foreign.scales[0].id),
        ..SchoolDraft::default()
    };
    assert!(matches!(
        db.create_school(one, &draft).await,
        Err(DbError::Conflict)
    ));
    let draft = SchoolDraft {
        name: "Runes".into(),
        stat: Some(foreign.stats[0].id),
        ..SchoolDraft::default()
    };
    assert!(matches!(
        db.create_school(one, &draft).await,
        Err(DbError::Conflict)
    ));
}

fn image(content: &[u8]) -> jdr_db::NewImage {
    let hex: String = content.iter().map(|b| format!("{b:02x}")).collect();
    jdr_db::NewImage {
        info: jdr_core::ImageInfo {
            format: jdr_core::ImageFormat::Png,
            width: 4,
            height: 3,
            byte_size: content.len() as u64,
        },
        sha256: format!("{hex:0<64}"),
        data: content.to_vec(),
    }
}

#[tokio::test]
async fn magic_states_and_rank_conditions_survive_export_and_import() {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD as BASE64;

    let db = Database::in_memory().await.unwrap();
    let gm = db.ensure_gm_account().await.unwrap();
    let id = campaign(&db, "Les Cendres").await;
    let sheet = db.stat_sheet(id).await.unwrap();
    let scale = &sheet.scales[0];
    let intelligence = sheet
        .stats
        .iter()
        .find(|s| s.name == "Intelligence")
        .unwrap();
    let schools = db.schools(id).await.unwrap();
    let states = db.states(id).await.unwrap();
    let school = |name: &str| schools.iter().find(|s| s.name == name).unwrap().clone();
    let state = |name: &str| states.iter().find(|s| s.name == name).unwrap().id;
    let (fire, dark) = (school("Feu"), school("Nécromancie"));
    let (poisoned, blessed) = (state("Empoisonné"), state("Béni"));

    // Écoles : une illustration, des conditions d'accès qui se croisent.
    db.set_school_image(id, fire.id, Some(&image(b"feu")))
        .await
        .unwrap();
    let mut draft = fire.draft();
    draft.access = Some(Condition::Stat {
        stat: intelligence.id.as_uuid(),
        rank: scale.ranks[3].id.as_uuid(),
    });
    db.update_school(id, fire.id, &draft).await.unwrap();
    let mut draft = dark.draft();
    draft.access = Some(Condition::School {
        school: fire.id.as_uuid(),
        rank: Some(scale.ranks[1].id.as_uuid()),
    });
    db.update_school(id, dark.id, &draft).await.unwrap();

    // Un sort dont une condition désigne un état supprimé ensuite.
    let book = db.rule_book(id).await.unwrap();
    let mut spell = SpellDraft::new(fire.id);
    spell.name = "Boule de feu".into();
    spell.rank = Some(scale.ranks[1].id);
    spell.roll = "2d6 + [Intelligence] / 2".into();
    spell.conditions = Some(Condition::All {
        conditions: vec![
            Condition::State {
                state: poisoned.as_uuid(),
                present: false,
            },
            Condition::State {
                state: blessed.as_uuid(),
                present: true,
            },
        ],
    });
    let spell = spell.validated(SpellId::new(), &book.catalog()).unwrap();
    db.create_spell(id, &spell).await.unwrap();
    db.delete_state(id, blessed).await.unwrap();

    // Le dernier rang de l'échelle demande de pratiquer le Feu.
    let mut ranks: Vec<jdr_core::RankDraft> = scale
        .ranks
        .iter()
        .map(|rank| jdr_core::RankDraft {
            id: Some(rank.id),
            name: rank.name.clone(),
            description: rank.description.clone(),
            color: rank.color.clone(),
            icon: rank.icon.clone(),
            progression: rank.progression.clone(),
            value: rank.value,
            condition: rank.condition.clone(),
        })
        .collect();
    ranks.last_mut().unwrap().condition = Some(Condition::School {
        school: fire.id.as_uuid(),
        rank: None,
    });
    db.update_rank_scale(
        id,
        scale.id,
        &RankScaleDraft {
            name: scale.name.clone(),
            ranks,
        },
    )
    .await
    .unwrap();

    // Elara pratique le Feu, connaît le sort, est empoisonnée.
    let elara = character(&db, id, "Elara").await;
    db.set_character_magic(
        id,
        elara,
        &CharacterMagic {
            schools: vec![CharacterSchool {
                school: fire.id,
                rank: Some(scale.ranks[2].id),
                value: None,
            }],
            spells: vec![CharacterSpell {
                spell: spell.id,
                note: "Appris à l'académie".into(),
            }],
        },
    )
    .await
    .unwrap();
    db.set_character_states(
        id,
        elara,
        &[CharacterState {
            state: poisoned,
            note: "Morsure".into(),
        }],
    )
    .await
    .unwrap();

    let export = db.export_campaign(id, "tests").await.unwrap();
    let json = serde_json::to_vec(&export).unwrap();
    let export: jdr_core::CampaignExport = serde_json::from_slice(&json).unwrap();
    let export = export.validated().unwrap();
    let images = export
        .images
        .iter()
        .map(|exported| {
            let decoded = image(&BASE64.decode(&exported.data).unwrap());
            (exported.sha256.clone(), decoded)
        })
        .collect();
    let imported = db.import_campaign(&export, &images, &gm).await.unwrap().id;

    // Les règles disent la même chose, en français, des deux côtés.
    let (before, after) = (
        db.rule_book(id).await.unwrap(),
        db.rule_book(imported).await.unwrap(),
    );
    let said = |book: &jdr_core::rules::RuleBook| {
        let catalog = book.catalog();
        let schools: Vec<(String, Option<String>, bool)> = book
            .schools
            .iter()
            .map(|s| {
                (
                    s.name.clone(),
                    s.access.as_ref().map(|a| catalog.describe(a)),
                    s.image.is_some(),
                )
            })
            .collect();
        let spells: Vec<(String, Option<String>, Option<String>)> = book
            .spells
            .iter()
            .map(|s| {
                (
                    s.name.clone(),
                    s.roll.as_ref().map(|f| catalog.render_formula(f)),
                    s.conditions.as_ref().map(|c| catalog.describe(c)),
                )
            })
            .collect();
        let ranks: Vec<Option<String>> = book.sheet.scales[0]
            .ranks
            .iter()
            .map(|r| r.condition.as_ref().map(|c| catalog.describe(c)))
            .collect();
        let states: Vec<String> = book.states.iter().map(|s| s.name.clone()).collect();
        (schools, ranks, states, spells)
    };
    let (schools_before, ranks_before, states_before, _) = said(&before);
    let (schools_after, ranks_after, states_after, spells_after) = said(&after);
    assert_eq!(schools_after, schools_before);
    assert_eq!(ranks_after, ranks_before);
    assert_eq!(states_after, states_before);
    assert!(
        schools_after
            .iter()
            .any(|(name, _, image)| name == "Feu" && *image)
    );
    assert!(
        ranks_after
            .last()
            .unwrap()
            .as_deref()
            .unwrap()
            .contains("Feu")
    );
    // Le test qui désignait l'état supprimé n'a pas voyagé.
    let (name, roll, conditions) = &spells_after[0];
    assert_eq!(name, "Boule de feu");
    assert_eq!(roll.as_deref(), Some("2d6 + [Intelligence] / 2"));
    let conditions = conditions.as_deref().unwrap();
    assert!(conditions.contains("Empoisonné"), "{conditions}");
    assert!(!conditions.contains("supprimé"), "{conditions}");
    assert_eq!(
        after.spells[0].rank.map(|r| after
            .sheet
            .badge(
                after
                    .schools
                    .iter()
                    .find(|s| s.id == after.spells[0].school)
                    .unwrap()
                    .scale
                    .unwrap(),
                r
            )
            .unwrap()
            .name),
        Some(scale.ranks[1].name.clone())
    );

    // La fiche d'Elara.
    let characters = db.characters(imported).await.unwrap();
    let elara = characters[0].character.id;
    let magic = db.character_magic(imported, elara).await.unwrap();
    assert_eq!(magic.spells[0].note, "Appris à l'académie");
    assert_eq!(magic.spells[0].spell, after.spells[0].id);
    let fire_after = after.schools.iter().find(|s| s.name == "Feu").unwrap();
    assert_eq!(magic.schools[0].school, fire_after.id);
    assert_eq!(
        magic.schools[0].rank,
        Some(after.sheet.scale(fire_after.scale.unwrap()).unwrap().ranks[2].id)
    );
    let active = db.character_states(imported, elara).await.unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].note, "Morsure");
    let poisoned_after = after
        .states
        .iter()
        .find(|s| s.name == "Empoisonné")
        .unwrap();
    assert_eq!(active[0].state, poisoned_after.id);
}
