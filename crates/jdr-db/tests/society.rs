//! Tests du monde vivant : rôle des personnages (PNJ, créatures, modèles),
//! factions, relations, liens, événements et leurs effets, simulation.

use chrono::{Duration, Utc};
use jdr_core::{
    BondDraft, BondKind, BondSecrecy, CampaignDraft, CampaignId, CharacterDraft, CharacterKind,
    CharacterProfile, CharacterRole, Effect, EventDecision, EventKind, EventOrigin, EventStatus,
    FactionDraft, FactionId, FactionKind, FactionMember, FactionRelationChange, ImageFormat,
    ImageInfo, LocationDraft, NpcDetails, RelationTerms, RuleKind, Secrecy, SimulationSettings,
    Standing, TemplateCopies, WorldEventDraft,
};
use jdr_db::{Database, DbError, EffectProblem, EventRefusal, NewImage, SimulationTurn};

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

fn sheet(name: &str) -> CharacterDraft {
    CharacterDraft {
        profile: CharacterProfile {
            name: name.into(),
            concept: "Garde de la porte nord".into(),
            ..CharacterProfile::default()
        },
        gm_notes: "Corrompu par la guilde.".into(),
    }
}

fn npc(kind: CharacterKind) -> CharacterRole {
    CharacterRole {
        kind,
        revealed: true,
        details: NpcDetails {
            behavior: "Méfiant.".into(),
            dialogues: vec!["Halte !".into()],
            danger: None,
        },
        ..CharacterRole::default()
    }
}

fn faction(name: &str) -> FactionDraft {
    FactionDraft {
        name: name.into(),
        kind: FactionKind::Kingdom,
        details: Default::default(),
        leader: None,
        power: 50,
        stability: 50,
        revealed: false,
        members: Vec::new(),
        territory: Vec::new(),
    }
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

fn event(title: &str, effects: Vec<Effect>) -> WorldEventDraft {
    WorldEventDraft {
        kind: EventKind::Other,
        title: title.into(),
        description: String::new(),
        date: String::new(),
        public: true,
        factions: Vec::new(),
        locations: Vec::new(),
        characters: Vec::new(),
        effects,
    }
    .normalized()
    .unwrap()
}

#[tokio::test]
async fn npcs_are_never_offered_to_players_nor_assigned() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "Les Terres d'Ombre").await;
    let hero = db.create_character(id, &sheet("Aela")).await.unwrap();
    let guard = db
        .create_character_with_role(id, &sheet("Brom"), &npc(CharacterKind::Guard))
        .await
        .unwrap();
    assert_eq!(guard.role.kind, CharacterKind::Guard);
    assert!(guard.role.revealed);
    assert_eq!(guard.role.details.dialogues, ["Halte !"]);

    let free: Vec<String> = db
        .unassigned_characters(id)
        .await
        .unwrap()
        .into_iter()
        .map(|c| c.name)
        .collect();
    assert_eq!(free, ["Aela"]);

    let player = db.ensure_gm_account().await.unwrap();
    assert!(matches!(
        db.set_character_owner(id, guard.id, Some(player.id)).await,
        Err(DbError::NotFound)
    ));
    assert_eq!(hero.role, CharacterRole::default());
}

#[tokio::test]
async fn a_character_that_becomes_a_template_leaves_its_factions_and_bonds() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "Les Terres d'Ombre").await;
    let brom = db
        .create_character_with_role(id, &sheet("Brom"), &npc(CharacterKind::Guard))
        .await
        .unwrap();
    let lia = db
        .create_character_with_role(id, &sheet("Lia"), &npc(CharacterKind::Noble))
        .await
        .unwrap();
    let mut draft = faction("Royaume d'Aster");
    draft.leader = Some(brom.id);
    draft.members = vec![FactionMember {
        character: brom.id,
        role: "Capitaine".into(),
    }];
    let kingdom = db.create_faction(id, &draft).await.unwrap();
    db.create_bond(
        id,
        &BondDraft {
            from: brom.id,
            to: lia.id,
            kind: BondKind::Loyalty,
            intensity: 4,
            secrecy: BondSecrecy::Public,
            note: String::new(),
        },
    )
    .await
    .unwrap();

    let template = CharacterRole {
        template: true,
        ..npc(CharacterKind::Guard)
    };
    db.set_character_role(id, brom.id, &template).await.unwrap();
    let kingdom = db.faction(id, kingdom.id).await.unwrap();
    assert_eq!(kingdom.leader, None);
    assert!(kingdom.members.is_empty());
    assert!(db.bonds(id).await.unwrap().is_empty());
    assert!(
        !db.living_character_ids(id)
            .await
            .unwrap()
            .contains(&brom.id)
    );
}

#[tokio::test]
async fn copies_of_a_template_get_their_own_portrait_and_inventory_ids() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "Les Terres d'Ombre").await;
    let model = db
        .create_character_with_role(
            id,
            &sheet("Gobelin"),
            &CharacterRole {
                template: true,
                ..npc(CharacterKind::Monster)
            },
        )
        .await
        .unwrap();
    let model = db
        .set_character_portrait(id, model.id, Some(&image(b"gobelin")))
        .await
        .unwrap();
    let copies = db
        .copy_template(
            id,
            model.id,
            &TemplateCopies {
                count: 3,
                kind: CharacterKind::Enemy,
                name: "Gobelin".into(),
            }
            .normalized()
            .unwrap(),
        )
        .await
        .unwrap();
    let names: Vec<&str> = copies.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Gobelin 1", "Gobelin 2", "Gobelin 3"]);
    for copy in &copies {
        assert_eq!(copy.role.kind, CharacterKind::Enemy);
        assert!(!copy.role.template);
        assert!(!copy.role.revealed, "à révéler un par un");
        assert_eq!(copy.role.details, model.role.details);
        assert_eq!(copy.concept, model.concept);
        assert!(copy.portrait.is_some());
        assert_ne!(copy.portrait, model.portrait);
    }
    // Supprimer une copie ne retire pas le portrait du modèle.
    db.delete_character(id, copies[0].id).await.unwrap();
    let image = db.image(model.portrait.unwrap()).await.unwrap();
    assert_eq!(image.id, model.portrait.unwrap());
}

#[tokio::test]
async fn territory_changes_hands_and_relations_keep_their_witnesses() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "Les Terres d'Ombre").await;
    let city = db
        .create_location(id, &LocationDraft::new("Port-Sel"))
        .await
        .unwrap();
    let spy = db
        .create_character_with_role(id, &sheet("Mira"), &npc(CharacterKind::Npc))
        .await
        .unwrap();
    let mut north = faction("Nord");
    north.territory = vec![city.id];
    let north = db.create_faction(id, &north).await.unwrap();
    let mut south = faction("Sud");
    south.territory = vec![city.id];
    let south = db.create_faction(id, &south).await.unwrap();
    assert!(db.faction(id, north.id).await.unwrap().territory.is_empty());
    assert_eq!(south.territory, [city.id]);

    let change = FactionRelationChange {
        a: south.id,
        b: north.id,
        terms: Some(RelationTerms {
            official: Some(Standing::Friendly),
            secrecy: Secrecy::Secret,
            known_by: vec![spy.id],
            ..RelationTerms::new(Standing::Hostile)
        }),
    }
    .normalized()
    .unwrap();
    db.set_faction_relation(id, &change).await.unwrap();
    let relations = db.faction_relations(id).await.unwrap();
    assert_eq!(relations.len(), 1);
    assert_eq!(relations[0].terms.standing, Standing::Hostile);
    assert_eq!(relations[0].terms.official, Some(Standing::Friendly));
    assert_eq!(relations[0].terms.known_by, [spy.id]);

    // Une faction d'une autre campagne est refusée.
    let other = campaign(&db, "Ailleurs").await;
    let stranger = db
        .create_faction(other, &faction("Étrangers"))
        .await
        .unwrap();
    let foreign = FactionRelationChange {
        a: north.id,
        b: stranger.id,
        terms: Some(RelationTerms::new(Standing::AtWar)),
    }
    .normalized()
    .unwrap();
    assert!(matches!(
        db.set_faction_relation(id, &foreign).await,
        Err(DbError::NotFound)
    ));

    let name = db.delete_faction(id, south.id).await.unwrap();
    assert_eq!(name, "Sud");
    assert!(db.faction_relations(id).await.unwrap().is_empty());
    assert_eq!(db.factions(id).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_pair_has_one_bond_of_each_kind() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "Les Terres d'Ombre").await;
    let a = db.create_character(id, &sheet("Aela")).await.unwrap();
    let b = db
        .create_character_with_role(id, &sheet("Brom"), &npc(CharacterKind::Npc))
        .await
        .unwrap();
    let mut draft = BondDraft {
        from: a.id,
        to: b.id,
        kind: BondKind::Debt,
        intensity: 2,
        secrecy: BondSecrecy::Private,
        note: "Lui doit la vie.".into(),
    };
    let bond = db.create_bond(id, &draft).await.unwrap();
    assert!(matches!(
        db.create_bond(id, &draft).await,
        Err(DbError::Conflict)
    ));
    draft.kind = BondKind::Respect;
    let respect = db.create_bond(id, &draft).await.unwrap();
    assert!(matches!(
        db.update_bond(
            id,
            respect.id,
            &BondDraft {
                kind: BondKind::Debt,
                ..draft.clone()
            }
        )
        .await,
        Err(DbError::Conflict)
    ));
    draft.intensity = 5;
    db.update_bond(id, respect.id, &draft).await.unwrap();
    db.delete_bond(id, bond.id).await.unwrap();
    let bonds = db.bonds(id).await.unwrap();
    assert_eq!(bonds.len(), 1);
    assert_eq!(bonds[0].draft.intensity, 5);
}

#[tokio::test]
async fn a_transferred_character_leaves_the_society_of_its_old_campaign() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "Les Terres d'Ombre").await;
    let other = campaign(&db, "Ailleurs").await;
    let brom = db
        .create_character_with_role(id, &sheet("Brom"), &npc(CharacterKind::Guard))
        .await
        .unwrap();
    let lia = db.create_character(id, &sheet("Lia")).await.unwrap();
    let mut draft = faction("Garde");
    draft.members = vec![FactionMember {
        character: brom.id,
        role: String::new(),
    }];
    let guard = db.create_faction(id, &draft).await.unwrap();
    db.create_bond(
        id,
        &BondDraft {
            from: lia.id,
            to: brom.id,
            kind: BondKind::Friendship,
            intensity: 3,
            secrecy: BondSecrecy::Public,
            note: String::new(),
        },
    )
    .await
    .unwrap();
    let mut story = event("Brom monte la garde", Vec::new());
    story.characters = vec![brom.id];
    db.create_world_event(id, &story, EventStatus::Narrative)
        .await
        .unwrap()
        .unwrap();

    db.transfer_character(id, brom.id, other).await.unwrap();
    assert!(db.faction(id, guard.id).await.unwrap().members.is_empty());
    assert!(db.bonds(id).await.unwrap().is_empty());
    assert!(db.world_events(id).await.unwrap()[0].characters.is_empty());
}

#[tokio::test]
async fn applied_effects_are_reverted_only_if_nothing_changed_since() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "Les Terres d'Ombre").await;
    let city = db
        .create_location(id, &LocationDraft::new("Port-Sel"))
        .await
        .unwrap();
    let north = db.create_faction(id, &faction("Nord")).await.unwrap();
    let south = db.create_faction(id, &faction("Sud")).await.unwrap();

    let war = event(
        "Le Nord prend Port-Sel",
        vec![
            Effect::Standing {
                a: north.id,
                b: south.id,
                standing: Some(Standing::AtWar),
            },
            Effect::Territory {
                location: city.id,
                faction: Some(north.id),
            },
            Effect::Power {
                faction: north.id,
                value: 70,
            },
        ],
    );
    assert_eq!(war.factions.len(), 2, "les cibles rejoignent les liens");
    let war = db
        .create_world_event(id, &war, EventStatus::Applied)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(war.status, EventStatus::Applied);
    assert_eq!(war.origin, EventOrigin::Gm);
    assert!(war.effects.iter().all(|e| e.before.is_some()));
    let now_north = db.faction(id, north.id).await.unwrap();
    assert_eq!(now_north.power, 70);
    assert_eq!(now_north.territory, [city.id]);
    assert_eq!(
        db.faction_relations(id).await.unwrap()[0].terms.standing,
        Standing::AtWar
    );

    // Un événement plus récent change la puissance : l'ancien ne se défait
    // plus.
    let decline = db
        .create_world_event(
            id,
            &event(
                "Famine au Nord",
                vec![Effect::Power {
                    faction: north.id,
                    value: 40,
                }],
            ),
            EventStatus::Applied,
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        db.decide_world_event(id, war.id, EventDecision::Cancel)
            .await
            .unwrap(),
        Err(EventRefusal::Effect {
            index: 2,
            problem: EffectProblem::Changed
        })
    );
    assert_eq!(
        db.delete_world_event(id, war.id).await.unwrap(),
        Err(EventRefusal::Applied)
    );

    db.decide_world_event(id, decline.id, EventDecision::Cancel)
        .await
        .unwrap()
        .unwrap();
    let cancelled = db
        .decide_world_event(id, war.id, EventDecision::Cancel)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(cancelled.status, EventStatus::Cancelled);
    let north = db.faction(id, north.id).await.unwrap();
    assert_eq!(north.power, 50);
    assert!(north.territory.is_empty());
    assert!(db.faction_relations(id).await.unwrap().is_empty());

    // Réappliquer, puis garder pour le récit : les effets sont défaits.
    db.decide_world_event(id, war.id, EventDecision::Apply)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(db.faction(id, north.id).await.unwrap().power, 70);
    let story = db
        .decide_world_event(id, war.id, EventDecision::Narrate)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(story.status, EventStatus::Narrative);
    assert_eq!(db.faction(id, north.id).await.unwrap().power, 50);
    assert_eq!(
        db.decide_world_event(id, war.id, EventDecision::Reject)
            .await
            .unwrap(),
        Err(EventRefusal::Transition(EventStatus::Narrative))
    );
    db.delete_world_event(id, war.id).await.unwrap().unwrap();
}

#[tokio::test]
async fn an_effect_on_a_deleted_target_cannot_be_applied() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "Les Terres d'Ombre").await;
    let north = db.create_faction(id, &faction("Nord")).await.unwrap();
    let proposed = db
        .create_world_event(
            id,
            &event(
                "Le Nord se relève",
                vec![Effect::Stability {
                    faction: north.id,
                    value: 80,
                }],
            ),
            EventStatus::Proposed,
        )
        .await
        .unwrap()
        .unwrap();
    db.delete_faction(id, north.id).await.unwrap();
    assert_eq!(
        db.decide_world_event(id, proposed.id, EventDecision::Apply)
            .await
            .unwrap(),
        Err(EventRefusal::Effect {
            index: 0,
            problem: EffectProblem::Missing
        })
    );
    let still = db.world_event(id, proposed.id).await.unwrap();
    assert_eq!(still.status, EventStatus::Proposed);
}

#[tokio::test]
async fn effects_of_an_applied_event_cannot_be_edited() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "Les Terres d'Ombre").await;
    let north = db.create_faction(id, &faction("Nord")).await.unwrap();
    let draft = event(
        "Couronnement",
        vec![Effect::Stability {
            faction: north.id,
            value: 75,
        }],
    );
    let crowned = db
        .create_world_event(id, &draft, EventStatus::Applied)
        .await
        .unwrap()
        .unwrap();
    let mut retitled = draft.clone();
    retitled.title = "Couronnement d'Aster".into();
    let updated = db
        .update_world_event(id, crowned.id, &retitled)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(updated.title, "Couronnement d'Aster");
    assert!(updated.effects[0].before.is_some(), "l'état d'avant reste");
    let mut stronger = retitled;
    stronger.effects = vec![Effect::Stability {
        faction: north.id,
        value: 90,
    }];
    assert_eq!(
        db.update_world_event(id, crowned.id, &stronger)
            .await
            .unwrap(),
        Err(EventRefusal::AppliedEffects)
    );
}

#[tokio::test]
async fn simulation_turns_are_scheduled_and_recorded_once() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "Les Terres d'Ombre").await;
    let state = db.simulation(id).await.unwrap();
    assert_eq!(state.settings, SimulationSettings::default());
    assert_eq!(state.turn, 0);
    assert_eq!(state.next_tick, None);

    let settings = SimulationSettings {
        enabled: true,
        interval_hours: 1,
        ..SimulationSettings::default()
    };
    let state = db.set_simulation_settings(id, &settings).await.unwrap();
    let next = state.next_tick.expect("tour prévu");
    assert!(next > Utc::now() + Duration::minutes(50));
    assert!(db.simulations_due(Utc::now()).await.unwrap().is_empty());
    assert_eq!(
        db.simulations_due(Utc::now() + Duration::hours(2))
            .await
            .unwrap(),
        [id]
    );

    let north = db.create_faction(id, &faction("Nord")).await.unwrap();
    let proposal = event(
        "Le Nord lève une armée",
        vec![Effect::Power {
            faction: north.id,
            value: 60,
        }],
    );
    let (turn, events) = db
        .record_simulation_turn(
            id,
            &SimulationTurn {
                expected_turn: 0,
                proposals: vec![(Some(RuleKind::Mobilization), proposal.clone())],
                auto_apply: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(turn, 1);
    assert_eq!(events[0].status, EventStatus::Proposed);
    assert_eq!(events[0].origin, EventOrigin::Simulation);
    assert_eq!(events[0].rule, Some(RuleKind::Mobilization));
    assert_eq!(events[0].turn, Some(1));
    assert_eq!(db.faction(id, north.id).await.unwrap().power, 50);
    let (pending, busy) = db.pending_world_events(id).await.unwrap();
    assert_eq!(pending, 1);
    assert!(busy.contains(&north.id));

    // Un tour calculé sur un état périmé est refusé.
    assert!(matches!(
        db.record_simulation_turn(
            id,
            &SimulationTurn {
                expected_turn: 0,
                proposals: Vec::new(),
                auto_apply: false,
            },
        )
        .await,
        Err(DbError::Conflict)
    ));

    // Appliqué d'office ; une proposition dont la cible a disparu entre le
    // calcul et l'inscription du tour est abandonnée.
    let gone = db.create_faction(id, &faction("Fantômes")).await.unwrap();
    let ghost = event(
        "Les Fantômes se renforcent",
        vec![Effect::Power {
            faction: gone.id,
            value: 90,
        }],
    );
    db.delete_faction(id, gone.id).await.unwrap();
    let (turn, events) = db
        .record_simulation_turn(
            id,
            &SimulationTurn {
                expected_turn: 1,
                proposals: vec![(None, proposal), (None, ghost)],
                auto_apply: true,
            },
        )
        .await
        .unwrap();
    assert_eq!(turn, 2);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].status, EventStatus::Applied);
    assert_eq!(db.faction(id, north.id).await.unwrap().power, 60);
    let state = db.simulation(id).await.unwrap();
    assert_eq!(state.turn, 2);
    assert!(state.last_tick.is_some());
    assert!(state.next_tick.unwrap() > Utc::now() + Duration::minutes(50));
}

#[tokio::test]
async fn a_manual_turn_works_before_any_setting_is_saved() {
    let db = Database::in_memory().await.unwrap();
    let id = campaign(&db, "Les Terres d'Ombre").await;
    let (turn, events) = db
        .record_simulation_turn(
            id,
            &SimulationTurn {
                expected_turn: 0,
                proposals: Vec::new(),
                auto_apply: false,
            },
        )
        .await
        .unwrap();
    assert_eq!((turn, events.len()), (1, 0));
    let state = db.simulation(id).await.unwrap();
    assert!(!state.settings.enabled);
    assert_eq!(state.next_tick, None);
    let _: FactionId = db.create_faction(id, &faction("Nord")).await.unwrap().id;
}
