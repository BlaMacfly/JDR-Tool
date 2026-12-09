//! Tests du journal : qui lit quoi, modifications, limites, transfert.

use jdr_core::journal::{JOURNAL_CHARACTER_MAX, JOURNAL_TABLE_MAX};
use jdr_core::{
    CampaignDraft, CampaignId, CharacterDraft, CharacterId, CharacterProfile, JournalCategory,
    JournalEntry, JournalEntryDraft, JournalStatus, JournalVisibility, MembershipStatus, User,
};
use jdr_db::{Database, DbError, JournalReader, NewJournalEntry};

struct Table {
    db: Database,
    gm: User,
    campaign: CampaignId,
    alice: User,
    bruno: User,
    /// Confiée à Bruno.
    elara: CharacterId,
    /// Confié à Alice.
    kael: CharacterId,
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

async fn character(db: &Database, campaign: CampaignId, name: &str, owner: &User) -> CharacterId {
    let id = db
        .create_character(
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
        .id;
    db.set_character_owner(campaign, id, Some(owner.id))
        .await
        .unwrap();
    id
}

async fn table() -> Table {
    let db = Database::in_memory().await.unwrap();
    let gm = db.ensure_gm_account().await.unwrap();
    let campaign = campaign(&db, &gm, "La Marche grise").await;
    let alice = db.create_player("Alice").await.unwrap();
    let bruno = db.create_player("Bruno").await.unwrap();
    for player in [&alice, &bruno] {
        db.request_membership(campaign, player.id, MembershipStatus::Approved)
            .await
            .unwrap();
    }
    let elara = character(&db, campaign, "Elara", &bruno).await;
    let kael = character(&db, campaign, "Kael", &alice).await;
    Table {
        db,
        gm,
        campaign,
        alice,
        bruno,
        elara,
        kael,
    }
}

fn draft(
    character: Option<CharacterId>,
    title: &str,
    visibility: JournalVisibility,
) -> JournalEntryDraft {
    let mut draft = JournalEntryDraft::new(character, JournalCategory::Note);
    draft.title = title.into();
    draft.visibility = visibility;
    draft.normalized().unwrap()
}

impl Table {
    async fn write(
        &self,
        author: &User,
        character: Option<CharacterId>,
        title: &str,
        visibility: JournalVisibility,
    ) -> JournalEntry {
        self.db
            .create_journal_entry(NewJournalEntry {
                campaign: self.campaign,
                author,
                by_game_master: author.id == self.gm.id,
                draft: &draft(character, title, visibility),
            })
            .await
            .unwrap()
    }

    async fn titles(&self, reader: JournalReader) -> Vec<String> {
        self.db
            .journal(self.campaign, reader)
            .await
            .unwrap()
            .into_iter()
            .map(|entry| entry.title)
            .collect()
    }
}

#[tokio::test]
async fn each_reader_sees_only_what_is_meant_for_them() {
    use JournalVisibility::{Private, Public};
    let t = table().await;
    let all = [
        t.write(&t.bruno, Some(t.elara), "Soupçons", Private).await,
        t.write(&t.bruno, Some(t.elara), "Carte du port", Public)
            .await,
        t.write(&t.gm, Some(t.elara), "Message du baron", Private)
            .await,
        t.write(&t.gm, None, "Le roi est mort", Private).await,
        t.write(&t.alice, Some(t.kael), "Secret d'Alice", Private)
            .await,
        t.write(&t.gm, Some(t.kael), "Pour Alice", Private).await,
    ];
    let public = &all[1];
    let announcement = &all[3];

    // Ce que la base renvoie de chaque entrée.
    assert_eq!(public.character_name.as_deref(), Some("Elara"));
    assert_eq!(public.author, Some(t.bruno.id));
    assert_eq!(public.author_name, "Bruno");
    assert!(!public.by_game_master);
    assert!(announcement.by_game_master);
    assert_eq!(announcement.character, None);
    // Une publication pour toute la table est publique.
    assert_eq!(announcement.visibility, Public);

    // Le MJ ne lit pas les notes privées des joueurs. Du plus récent au plus
    // ancien.
    assert_eq!(
        t.titles(JournalReader::GameMaster).await,
        [
            "Pour Alice",
            "Le roi est mort",
            "Message du baron",
            "Carte du port"
        ]
    );
    assert_eq!(
        t.titles(JournalReader::Player(t.bruno.id)).await,
        [
            "Le roi est mort",
            "Message du baron",
            "Carte du port",
            "Soupçons"
        ]
    );
    assert_eq!(
        t.titles(JournalReader::Player(t.alice.id)).await,
        [
            "Pour Alice",
            "Secret d'Alice",
            "Le roi est mort",
            "Carte du port"
        ]
    );

    // Elara change de joueur : Alice lit ce que le MJ lui a adressé, pas les
    // notes privées de Bruno ; Bruno ne lit plus que ce qui est public.
    t.db.set_character_owner(t.campaign, t.elara, Some(t.alice.id))
        .await
        .unwrap();
    assert_eq!(
        t.titles(JournalReader::Player(t.alice.id)).await,
        [
            "Pour Alice",
            "Secret d'Alice",
            "Le roi est mort",
            "Message du baron",
            "Carte du port"
        ]
    );
    assert_eq!(
        t.titles(JournalReader::Player(t.bruno.id)).await,
        ["Le roi est mort", "Carte du port"]
    );

    // La requête applique exactement les règles du cœur (`readable_by_…`).
    let expected = |keep: &dyn Fn(&JournalEntry) -> bool| -> Vec<String> {
        all.iter()
            .rev()
            .filter(|entry| keep(entry))
            .map(|entry| entry.title.clone())
            .collect()
    };
    assert_eq!(
        t.titles(JournalReader::GameMaster).await,
        expected(&|entry| entry.readable_by_game_master())
    );
    for (player, characters) in [(&t.alice, vec![t.elara, t.kael]), (&t.bruno, vec![])] {
        assert_eq!(
            t.titles(JournalReader::Player(player.id)).await,
            expected(&|entry| entry.readable_by_player(player.id, &characters))
        );
    }
}

#[tokio::test]
async fn entries_are_rewritten_moved_and_removed() {
    let t = table().await;
    let entry = t
        .write(
            &t.bruno,
            Some(t.elara),
            "Brouillon",
            JournalVisibility::Private,
        )
        .await;

    let mut changed = JournalEntryDraft::from(&entry);
    changed.category = JournalCategory::Quest;
    changed.title = "Retrouver le baron".into();
    changed.body = "Il a quitté la ville de nuit.".into();
    changed.status = JournalStatus::Succeeded;
    changed.visibility = JournalVisibility::Public;
    let updated =
        t.db.update_journal_entry(t.campaign, entry.id, &changed)
            .await
            .unwrap();
    assert_eq!(updated.title, "Retrouver le baron");
    assert_eq!(updated.category, JournalCategory::Quest);
    assert_eq!(updated.status, JournalStatus::Succeeded);
    assert_eq!(updated.visibility, JournalVisibility::Public);
    assert_eq!(updated.body, "Il a quitté la ville de nuit.");
    assert_eq!(updated.created_at, entry.created_at);
    assert_eq!(updated.author_name, "Bruno");

    // Vers le journal d'un autre personnage de la campagne.
    changed.character = Some(t.kael);
    let moved =
        t.db.update_journal_entry(t.campaign, entry.id, &changed)
            .await
            .unwrap();
    assert_eq!(moved.character, Some(t.kael));
    assert_eq!(moved.character_name.as_deref(), Some("Kael"));

    // Pas vers un personnage d'une autre campagne, ni une entrée inconnue.
    let elsewhere = campaign(&t.db, &t.gm, "Ailleurs").await;
    t.db.request_membership(elsewhere, t.alice.id, MembershipStatus::Approved)
        .await
        .unwrap();
    let stranger = character(&t.db, elsewhere, "Inconnu", &t.alice).await;
    changed.character = Some(stranger);
    assert!(matches!(
        t.db.update_journal_entry(t.campaign, entry.id, &changed)
            .await,
        Err(DbError::NotFound)
    ));
    assert!(matches!(
        t.db.update_journal_entry(elsewhere, entry.id, &changed)
            .await,
        Err(DbError::NotFound)
    ));
    assert!(matches!(
        t.db.journal_entry(elsewhere, entry.id).await,
        Err(DbError::NotFound)
    ));
    assert!(matches!(
        t.db.create_journal_entry(NewJournalEntry {
            campaign: t.campaign,
            author: &t.alice,
            by_game_master: false,
            draft: &draft(Some(stranger), "Égarée", JournalVisibility::Private),
        })
        .await,
        Err(DbError::NotFound)
    ));

    t.db.delete_journal_entry(t.campaign, entry.id)
        .await
        .unwrap();
    assert!(matches!(
        t.db.delete_journal_entry(t.campaign, entry.id).await,
        Err(DbError::NotFound)
    ));
    assert!(t.titles(JournalReader::GameMaster).await.is_empty());

    // Supprimer un personnage efface son journal, pas celui de la table.
    t.write(
        &t.gm,
        Some(t.elara),
        "Pour Elara",
        JournalVisibility::Public,
    )
    .await;
    t.write(&t.gm, None, "Pour tous", JournalVisibility::Public)
        .await;
    t.db.delete_character(t.campaign, t.elara).await.unwrap();
    assert_eq!(t.titles(JournalReader::GameMaster).await, ["Pour tous"]);
}

#[tokio::test]
async fn journals_have_a_limit() {
    let t = table().await;
    let mut first = None;
    for n in 0..JOURNAL_CHARACTER_MAX {
        let entry = t
            .write(
                &t.bruno,
                Some(t.elara),
                &format!("Note {n}"),
                JournalVisibility::Private,
            )
            .await;
        first.get_or_insert(entry);
    }
    let extra = draft(Some(t.elara), "De trop", JournalVisibility::Private);
    let full = t.db.create_journal_entry(NewJournalEntry {
        campaign: t.campaign,
        author: &t.bruno,
        by_game_master: false,
        draft: &extra,
    });
    assert!(matches!(full.await, Err(DbError::Conflict)));
    // Une entrée déjà dans le journal plein peut toujours être modifiée…
    let first = first.unwrap();
    let mut changed = JournalEntryDraft::from(&first);
    changed.title = "Note relue".into();
    t.db.update_journal_entry(t.campaign, first.id, &changed)
        .await
        .unwrap();
    // … mais aucune n'y entre depuis un autre journal.
    let other = t
        .write(
            &t.alice,
            Some(t.kael),
            "Ailleurs",
            JournalVisibility::Private,
        )
        .await;
    let mut moved = JournalEntryDraft::from(&other);
    moved.character = Some(t.elara);
    assert!(matches!(
        t.db.update_journal_entry(t.campaign, other.id, &moved)
            .await,
        Err(DbError::Conflict)
    ));
    // Les autres journaux ne sont pas touchés.
    t.write(&t.gm, Some(t.kael), "Encore", JournalVisibility::Private)
        .await;

    for n in 0..JOURNAL_TABLE_MAX {
        t.write(
            &t.gm,
            None,
            &format!("Annonce {n}"),
            JournalVisibility::Public,
        )
        .await;
    }
    let extra = draft(None, "De trop", JournalVisibility::Public);
    let full = t.db.create_journal_entry(NewJournalEntry {
        campaign: t.campaign,
        author: &t.gm,
        by_game_master: true,
        draft: &extra,
    });
    assert!(matches!(full.await, Err(DbError::Conflict)));
}

#[tokio::test]
async fn the_journal_follows_a_transferred_character() {
    let t = table().await;
    t.write(
        &t.gm,
        Some(t.elara),
        "Message du baron",
        JournalVisibility::Private,
    )
    .await;
    t.write(
        &t.bruno,
        Some(t.elara),
        "Soupçons",
        JournalVisibility::Private,
    )
    .await;
    t.write(&t.gm, None, "Le roi est mort", JournalVisibility::Public)
        .await;
    let target = campaign(&t.db, &t.gm, "Les Terres brûlées").await;
    t.db.request_membership(target, t.bruno.id, MembershipStatus::Approved)
        .await
        .unwrap();

    t.db.transfer_character(t.campaign, t.elara, target)
        .await
        .unwrap();

    assert_eq!(
        t.titles(JournalReader::GameMaster).await,
        ["Le roi est mort"]
    );
    let arrived: Vec<_> =
        t.db.journal(target, JournalReader::Player(t.bruno.id))
            .await
            .unwrap()
            .into_iter()
            .map(|entry| entry.title)
            .collect();
    assert_eq!(arrived, ["Soupçons", "Message du baron"]);
}
