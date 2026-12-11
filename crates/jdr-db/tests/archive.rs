//! Tests de l'historique, des sauvegardes et de l'export des campagnes.

use std::collections::HashMap;
use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use jdr_core::{
    CampaignDraft, CampaignId, ChangeAction, CharacterDraft, CharacterProfile, GameSessionDraft,
    GameSessionStatus, ImageFormat, ImageInfo, MembershipStatus, User,
};
use jdr_db::{
    Backend, BackupProblem, Database, DbError, NewChange, NewImage, backup_before_upgrade, testing,
};
use sqlx::{ConnectOptions, Connection};

const LIFETIME: chrono::TimeDelta = chrono::TimeDelta::hours(1);

/// Clé propre à chaque contenu, au format d'une empreinte SHA-256 (c'est le
/// serveur qui calcule la vraie).
fn key(bytes: &[u8]) -> String {
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("{hex:0<64}")
}

/// Image factice : la base ne lit pas le contenu.
fn image(content: &[u8]) -> NewImage {
    NewImage {
        info: ImageInfo {
            format: ImageFormat::Png,
            width: 4,
            height: 3,
            byte_size: content.len() as u64,
        },
        sha256: key(content),
        data: content.to_vec(),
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

fn character(name: &str) -> CharacterDraft {
    CharacterDraft {
        profile: CharacterProfile {
            name: name.into(),
            concept: "Rôdeuse".into(),
            description: "Venue du nord.".into(),
            ..CharacterProfile::default()
        },
        gm_notes: "Elle trahira le groupe.".into(),
    }
}

#[tokio::test]
async fn a_backup_is_only_reported_when_written() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::in_memory().await.unwrap();
    let path = dir.path().join("copie.db");
    let written = db.backup_into(&path).await;
    match db.backend() {
        // Une base SQLite en mémoire ne sait pas écrire de copie sur le
        // disque : l'échec doit se voir.
        Backend::Sqlite => assert!(matches!(written, Err(DbError::Io(_)))),
        // Une base PostgreSQL, elle, s'écrit dans un fichier SQLite neuf, qui
        // ne s'écrit pas par-dessus un fichier existant.
        Backend::Postgres => {
            written.unwrap();
            assert!(Database::check_backup(&path).await.unwrap().is_ok());
            assert!(db.backup_into(&path).await.is_err());
        }
    }
}

/// Une sauvegarde passe d'un moteur à l'autre : celle d'une installation
/// locale (fichier SQLite) se restaure dans la base des tests, et, sous
/// PostgreSQL, la sauvegarde de cette base se restaure dans un fichier SQLite.
#[tokio::test]
async fn a_backup_moves_between_database_engines() {
    let dir = tempfile::tempdir().unwrap();
    let local = Database::open(&dir.path().join("locale.db")).await.unwrap();
    let gm = local.ensure_gm_account().await.unwrap();
    let id = campaign(&local, &gm, "Voyageuse").await;
    local
        .set_campaign_illustration(id, Some(&image(b"carte du monde")))
        .await
        .unwrap();
    let elara = local
        .create_character(id, &character("Elara"))
        .await
        .unwrap();
    let alice = local.create_player("Alice").await.unwrap();
    local
        .request_membership(id, alice.id, MembershipStatus::Approved)
        .await
        .unwrap();
    let backup = dir.path().join("sauvegarde-locale.db");
    local.backup_into(&backup).await.unwrap();
    local.close().await;

    let check = |db: Database| async move {
        let campaigns = db.campaigns().await.unwrap();
        assert_eq!(campaigns.len(), 1);
        assert_eq!(campaigns[0].id, id);
        assert_eq!(
            db.character(id, elara.id).await.unwrap().gm_notes,
            "Elle trahira le groupe."
        );
        let illustration = db.image(campaigns[0].illustration.unwrap()).await.unwrap();
        assert_eq!(
            db.image_data(&illustration).await.unwrap(),
            b"carte du monde".to_vec()
        );
        assert_eq!(db.approved_players(id).await.unwrap().len(), 1);
        db
    };

    // Sous SQLite, la base des tests vit en mémoire, où une restauration n'a
    // pas de sens : un fichier la remplace, comme dans une vraie installation.
    let tests_db = match Database::in_memory().await.unwrap() {
        db if db.backend() == Backend::Postgres => db,
        _ => Database::open(&dir.path().join("serveur.db"))
            .await
            .unwrap(),
    };
    tests_db
        .restore_from(&backup, &dir.path().join("travail.db"))
        .await
        .unwrap()
        .unwrap();
    let tests_db = check(tests_db).await;

    if tests_db.backend() == Backend::Postgres {
        let back = dir.path().join("sauvegarde-serveur.db");
        tests_db.backup_into(&back).await.unwrap();
        let copy = Database::open(&dir.path().join("copie.db")).await.unwrap();
        copy.restore_from(&back, &dir.path().join("travail-2.db"))
            .await
            .unwrap()
            .unwrap();
        check(copy).await.close().await;
    }
    tests_db.close().await;
}

#[tokio::test]
async fn history_is_paged_and_scoped() {
    let db = Database::in_memory().await.unwrap();
    let gm = db.ensure_gm_account().await.unwrap();
    let first = campaign(&db, &gm, "Première").await;
    let second = campaign(&db, &gm, "Seconde").await;
    assert_eq!(db.last_change_at().await.unwrap(), None);
    assert!(db.has_campaigns().await.unwrap());

    for n in 0..5 {
        let subject = format!("Personnage {n}");
        db.record_change(&NewChange::in_campaign(
            first,
            &gm,
            ChangeAction::CharacterCreated,
            &subject,
        ))
        .await
        .unwrap();
    }
    db.record_change(
        &NewChange::in_campaign(second, &gm, ChangeAction::CampaignStatusChanged, "Seconde")
            .with_detail("En cours"),
    )
    .await
    .unwrap();
    db.record_change(&NewChange::on_server(
        None,
        ChangeAction::BackupCreated,
        "sauvegarde automatique",
    ))
    .await
    .unwrap();

    // Du plus récent au plus ancien, page par page.
    let page = db.campaign_history(first, None, 3).await.unwrap();
    let subjects: Vec<_> = page.iter().map(|e| e.subject.as_str()).collect();
    assert_eq!(subjects, ["Personnage 4", "Personnage 3", "Personnage 2"]);
    assert_eq!(page[0].actor.as_deref(), Some(gm.display_name.as_str()));
    let rest = db
        .campaign_history(first, Some(page[2].id), 3)
        .await
        .unwrap();
    let subjects: Vec<_> = rest.iter().map(|e| e.subject.as_str()).collect();
    assert_eq!(subjects, ["Personnage 1", "Personnage 0"]);

    let other = db.campaign_history(second, None, 10).await.unwrap();
    assert_eq!(other.len(), 1);
    assert_eq!(other[0].detail, "En cours");
    let server = db.server_history(None, 10).await.unwrap();
    assert_eq!(server.len(), 1);
    assert_eq!(server[0].actor, None);
    assert_eq!(server[0].campaign_id, None);
    assert!(db.last_change_at().await.unwrap().is_some());

    // L'historique d'une campagne disparaît avec elle ; celui du serveur reste.
    db.delete_campaign(first).await.unwrap();
    assert!(
        db.campaign_history(first, None, 10)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(db.server_history(None, 10).await.unwrap().len(), 1);
}

#[tokio::test]
async fn actions_unknown_to_this_version_are_left_aside() {
    // Une base restaurée depuis une version plus récente peut contenir des
    // actions que celle-ci ne connaît pas : l'historique reste lisible, sans
    // elles, et la pagination ne s'arrête pas trop tôt.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("jdr-tool.db");
    let db = Database::open(&path).await.unwrap();
    let gm = db.ensure_gm_account().await.unwrap();
    let id = campaign(&db, &gm, "Future").await;
    for name in ["Elara", "Brun"] {
        db.record_change(&NewChange::in_campaign(
            id,
            &gm,
            ChangeAction::CharacterCreated,
            name,
        ))
        .await
        .unwrap();
    }
    let mut conn = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(&path)
        .connect()
        .await
        .unwrap();
    for campaign_id in [Some(id.to_string()), Some(id.to_string()), None] {
        sqlx::query(
            "INSERT INTO change_log (id, campaign_id, action, subject, created_at) \
             VALUES (?, ?, 'action_d_une_version_future', 'Carte', '2026-12-09T10:00:00.000Z')",
        )
        .bind(jdr_core::LogEntryId::new().to_string())
        .bind(campaign_id)
        .execute(&mut conn)
        .await
        .unwrap();
    }
    conn.close().await.unwrap();

    let page = db.campaign_history(id, None, 2).await.unwrap();
    let subjects: Vec<_> = page.iter().map(|e| e.subject.as_str()).collect();
    assert_eq!(subjects, ["Brun", "Elara"]);
    assert!(db.server_history(None, 10).await.unwrap().is_empty());
    let export = db.export_campaign(id, "test").await.unwrap();
    assert_eq!(export.history.len(), 2);
    // Fermée avant l'effacement du dossier temporaire, qui échouerait sous
    // Windows tant que le fichier est ouvert.
    db.close().await;
}

#[tokio::test]
async fn a_backup_restores_everything_but_current_logins() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("jdr-tool.db"))
        .await
        .unwrap();
    let gm = db.ensure_gm_account().await.unwrap();
    let kept = campaign(&db, &gm, "À garder").await;
    db.set_campaign_illustration(kept, Some(&image(b"illustration")))
        .await
        .unwrap();
    let elara = db
        .create_character(kept, &character("Elara"))
        .await
        .unwrap();
    db.create_session(kept, &GameSessionDraft::default())
        .await
        .unwrap();
    let alice = db.create_player("Alice").await.unwrap();
    db.request_membership(kept, alice.id, MembershipStatus::Approved)
        .await
        .unwrap();
    db.create_auth_session(gm.id, "jeton-mj", LIFETIME)
        .await
        .unwrap();
    db.create_auth_session(alice.id, "jeton-alice", LIFETIME)
        .await
        .unwrap();

    let backup = dir.path().join("sauvegarde.db");
    db.backup_into(&backup).await.unwrap();
    let original = std::fs::read(&backup).unwrap();
    // Une sauvegarde ne s'écrit pas par-dessus un fichier existant.
    assert!(db.backup_into(&backup).await.is_err());

    // Après la sauvegarde : une erreur à réparer, et un nouveau joueur.
    db.delete_campaign(kept).await.unwrap();
    let later = campaign(&db, &gm, "Plus tard").await;
    let bruno = db.create_player("Bruno").await.unwrap();
    db.create_auth_session(bruno.id, "jeton-bruno", LIFETIME)
        .await
        .unwrap();

    let scratch = dir.path().join("travail.db");
    db.restore_from(&backup, &scratch).await.unwrap().unwrap();

    let campaigns = db.campaigns().await.unwrap();
    assert_eq!(campaigns.len(), 1);
    assert_eq!(campaigns[0].id, kept);
    assert!(matches!(db.campaign(later).await, Err(DbError::NotFound)));
    let restored = db.character(kept, elara.id).await.unwrap();
    assert_eq!(restored.gm_notes, "Elle trahira le groupe.");
    let illustration = db.image(campaigns[0].illustration.unwrap()).await.unwrap();
    assert_eq!(
        db.image_data(&illustration).await.unwrap(),
        b"illustration".to_vec()
    );
    assert_eq!(db.sessions(kept).await.unwrap().len(), 1);
    assert_eq!(db.approved_players(kept).await.unwrap().len(), 1);

    // Connexions : gardées pour qui figure dans la sauvegarde.
    assert_eq!(
        db.user_for_token("jeton-mj").await.unwrap().map(|u| u.id),
        Some(gm.id)
    );
    assert_eq!(
        db.user_for_token("jeton-alice")
            .await
            .unwrap()
            .map(|u| u.id),
        Some(alice.id)
    );
    assert_eq!(db.user_for_token("jeton-bruno").await.unwrap(), None);
    assert!(matches!(db.user(bruno.id).await, Err(DbError::NotFound)));

    // La sauvegarde elle-même est intacte, le fichier de travail effacé.
    assert_eq!(std::fs::read(&backup).unwrap(), original);
    assert!(!scratch.exists());

    // La base reste pleinement utilisable.
    campaign(&db, &gm, "Après restauration").await;
    db.close().await;
}

#[tokio::test]
async fn an_older_backup_is_brought_up_to_date() {
    let dir = tempfile::tempdir().unwrap();

    // Base créée par une version qui n'avait que les quatre premières étapes
    // du schéma (pas d'historique).
    let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let old_steps = dir.path().join("anciennes");
    std::fs::create_dir(&old_steps).unwrap();
    for entry in std::fs::read_dir(&migrations).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        if name.as_str() < "0005" {
            std::fs::copy(entry.path(), old_steps.join(&name)).unwrap();
        }
    }
    let old = dir.path().join("ancienne.db");
    {
        let mut conn = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&old)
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
             VALUES ('01a25a00-3422-7156-95e5-3239c0f21f17', 'Ancienne', 'ABCDEFGH', \
             'active', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        )
        .execute(&mut conn)
        .await
        .unwrap();
        conn.close().await.unwrap();
    }

    let db = Database::open(&dir.path().join("jdr-tool.db"))
        .await
        .unwrap();
    db.restore_from(&old, &dir.path().join("travail.db"))
        .await
        .unwrap()
        .unwrap();
    let campaigns = db.campaigns().await.unwrap();
    assert_eq!(campaigns.len(), 1);
    assert_eq!(campaigns[0].name, "Ancienne");
    // Les statistiques par défaut ont été ajoutées en chemin.
    let sheet = db.stat_sheet(campaigns[0].id).await.unwrap();
    assert_eq!((sheet.scales.len(), sheet.stats.len()), (1, 13));
    // Le schéma actuel est en place : l'historique fonctionne.
    let gm = db.ensure_gm_account().await.unwrap();
    db.record_change(&NewChange::in_campaign(
        campaigns[0].id,
        &gm,
        ChangeAction::CampaignUpdated,
        "Ancienne",
    ))
    .await
    .unwrap();
    db.close().await;
}

#[tokio::test]
async fn unsuitable_files_are_refused_without_changes() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("jdr-tool.db"))
        .await
        .unwrap();
    let gm = db.ensure_gm_account().await.unwrap();
    campaign(&db, &gm, "Intacte").await;
    let scratch = dir.path().join("travail.db");

    let text = dir.path().join("texte.db");
    std::fs::write(&text, "bonjour, je ne suis pas une base de données").unwrap();
    assert_eq!(
        db.restore_from(&text, &scratch).await.unwrap(),
        Err(BackupProblem::Unreadable)
    );

    let foreign = dir.path().join("autre.db");
    {
        let mut conn = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&foreign)
            .create_if_missing(true)
            .connect()
            .await
            .unwrap();
        sqlx::query("CREATE TABLE notes (texte TEXT)")
            .execute(&mut conn)
            .await
            .unwrap();
        conn.close().await.unwrap();
    }
    assert_eq!(
        db.restore_from(&foreign, &scratch).await.unwrap(),
        Err(BackupProblem::NotJdrTool)
    );

    // Sauvegarde d'une version future : une étape de schéma inconnue.
    let future = dir.path().join("future.db");
    db.backup_into(&future).await.unwrap();
    {
        let mut conn = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&future)
            .connect()
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO _sqlx_migrations \
             (version, description, success, checksum, execution_time) \
             VALUES (99999999999999, 'futur', 1, x'00', 0)",
        )
        .execute(&mut conn)
        .await
        .unwrap();
        conn.close().await.unwrap();
    }
    assert_eq!(
        Database::check_backup(&future).await.unwrap(),
        Err(BackupProblem::TooRecent)
    );
    assert_eq!(
        db.restore_from(&future, &scratch).await.unwrap(),
        Err(BackupProblem::TooRecent)
    );

    let names: Vec<_> = db
        .campaigns()
        .await
        .unwrap()
        .into_iter()
        .map(|c| c.name)
        .collect();
    assert_eq!(names, ["Intacte"]);
    db.close().await;
}

/// Images d'un export, vérifiées comme le ferait le serveur (ici sans lire
/// les dimensions).
fn decoded_images(export: &jdr_core::CampaignExport) -> HashMap<String, NewImage> {
    export
        .images
        .iter()
        .map(|exported| {
            let data = BASE64.decode(&exported.data).unwrap();
            let image = image(&data);
            assert_eq!(image.sha256, exported.sha256);
            (exported.sha256.clone(), image)
        })
        .collect()
}

#[tokio::test]
async fn a_campaign_survives_export_and_import() {
    let db = Database::in_memory().await.unwrap();
    let gm = db.ensure_gm_account().await.unwrap();
    let source = campaign(&db, &gm, "La Marche grise").await;
    let alice = db.create_player("Alice").await.unwrap();
    db.request_membership(source, alice.id, MembershipStatus::Approved)
        .await
        .unwrap();

    // Même contenu pour l'illustration et un portrait : exporté une fois.
    db.set_campaign_illustration(source, Some(&image(b"carte")))
        .await
        .unwrap();
    let elara = db
        .create_character(source, &character("Elara"))
        .await
        .unwrap();
    db.set_character_portrait(source, elara.id, Some(&image(b"carte")))
        .await
        .unwrap();
    db.set_character_owner(source, elara.id, Some(alice.id))
        .await
        .unwrap();
    let corvin = db
        .create_character(source, &character("Corvin"))
        .await
        .unwrap();
    db.set_character_portrait(source, corvin.id, Some(&image(b"corvin")))
        .await
        .unwrap();
    let first = db
        .create_session(source, &GameSessionDraft::default())
        .await
        .unwrap();
    db.set_session_status(
        source,
        first.id,
        GameSessionStatus::Planned,
        GameSessionStatus::Open,
    )
    .await
    .unwrap();
    db.record_change(&NewChange::in_campaign(
        source,
        &gm,
        ChangeAction::CharacterCreated,
        "Elara",
    ))
    .await
    .unwrap();

    let export = db
        .export_campaign(source, "JDR Tool (essai)")
        .await
        .unwrap();
    assert_eq!(export.images.len(), 2);
    assert_eq!(export.characters.len(), 2);
    let exported_elara = export
        .characters
        .iter()
        .find(|c| c.name == "Elara")
        .unwrap();
    assert_eq!(exported_elara.player.as_deref(), Some("Alice"));
    assert_eq!(exported_elara.portrait, export.campaign.illustration);
    assert_eq!(export.sessions[0].status, GameSessionStatus::Open);
    assert_eq!(export.history.len(), 1);

    // Le fichier passe par du JSON.
    let json = serde_json::to_vec(&export).unwrap();
    let export: jdr_core::CampaignExport = serde_json::from_slice(&json).unwrap();
    let export = export.validated().unwrap();
    let images = decoded_images(&export);

    let imported = db.import_campaign(&export, &images, &gm).await.unwrap();
    let original = db.campaign(source).await.unwrap();
    assert_ne!(imported.id, original.id);
    assert_ne!(imported.access_code, original.access_code);
    assert_eq!(imported.name, original.name);
    assert_eq!(imported.status, original.status);
    assert_eq!(imported.access, original.access);
    assert_eq!(imported.created_at, original.created_at);
    assert!(db.is_campaign_gm(imported.id, gm.id).await.unwrap());

    let characters = db.characters(imported.id).await.unwrap();
    assert_eq!(characters.len(), 2);
    for owned in &characters {
        assert_eq!(
            owned.character.owner, None,
            "les personnages arrivent libres"
        );
        assert_eq!(owned.character.gm_notes, "Elle trahira le groupe.");
        let portrait = db.image(owned.character.portrait.unwrap()).await.unwrap();
        assert_eq!(portrait.campaign_id, imported.id);
    }
    let illustration = db.image(imported.illustration.unwrap()).await.unwrap();
    assert_eq!(
        db.image_data(&illustration).await.unwrap(),
        b"carte".to_vec()
    );
    // Les contenus identiques ne sont stockés qu'une fois.
    assert_eq!(db.stored_image_blobs().await.unwrap(), 2);

    let sessions = db.sessions(imported.id).await.unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].status, GameSessionStatus::Open);
    assert!(db.live_session(imported.id).await.unwrap().is_some());

    let history = db.campaign_history(imported.id, None, 10).await.unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].action, ChangeAction::CampaignImported);
    assert_eq!(history[0].actor.as_deref(), Some(gm.display_name.as_str()));
    assert_eq!(history[1].action, ChangeAction::CharacterCreated);
    assert_eq!(history[1].actor.as_deref(), Some(gm.display_name.as_str()));

    // Un import qui échoue en route ne laisse rien.
    let before = db.campaigns().await.unwrap().len();
    let mut missing = images.clone();
    missing.retain(|key, _| Some(key) == export.campaign.illustration.as_ref());
    assert!(db.import_campaign(&export, &missing, &gm).await.is_err());
    assert_eq!(db.campaigns().await.unwrap().len(), before);
}

/// Une nouvelle version du programme copie la base avant d'en mettre le
/// schéma à jour, et seulement dans ce cas.
#[tokio::test]
async fn an_older_database_is_copied_before_its_upgrade() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("jdr-tool.db");
    let copy = dir.path().join("sauvegardes").join("avant.db");

    // Pas encore de base : rien à copier.
    assert!(!backup_before_upgrade(&path, &copy).await.unwrap());
    assert!(!copy.exists());

    // Une base laissée par la version précédente, avec un contenu repérable.
    let older = testing::migration_count() - 1;
    testing::create_older_database(&path, older).await.unwrap();
    {
        let mut conn = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&path)
            .connect()
            .await
            .unwrap();
        sqlx::query("CREATE TABLE repere (valeur TEXT); INSERT INTO repere VALUES ('avant')")
            .execute(&mut conn)
            .await
            .unwrap();
        conn.close().await.unwrap();
    }

    assert!(backup_before_upgrade(&path, &copy).await.unwrap());
    {
        let mut conn = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&copy)
            .read_only(true)
            .connect()
            .await
            .unwrap();
        let applied: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM _sqlx_migrations")
            .fetch_one(&mut conn)
            .await
            .unwrap();
        assert_eq!(
            applied as usize, older,
            "la copie garde le schéma d'origine"
        );
        let value: String = sqlx::query_scalar("SELECT valeur FROM repere")
            .fetch_one(&mut conn)
            .await
            .unwrap();
        assert_eq!(value, "avant");
        conn.close().await.unwrap();
    }
    // La copie est une sauvegarde valable : une restauration la mettrait à jour.
    assert!(Database::check_backup(&copy).await.unwrap().is_ok());

    // Mise à jour, puis plus rien à copier.
    let db = Database::open(&path).await.unwrap();
    db.close().await;
    let again = dir.path().join("sauvegardes").join("encore.db");
    assert!(!backup_before_upgrade(&path, &again).await.unwrap());
    assert!(!again.exists());

    // Un fichier SQLite étranger à JDR Tool n'est pas copié.
    let foreign = dir.path().join("etranger.db");
    {
        let mut conn = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&foreign)
            .create_if_missing(true)
            .connect()
            .await
            .unwrap();
        sqlx::query("CREATE TABLE t (x)")
            .execute(&mut conn)
            .await
            .unwrap();
        conn.close().await.unwrap();
    }
    let not_copied = dir.path().join("sauvegardes").join("etranger.db");
    assert!(!backup_before_upgrade(&foreign, &not_copied).await.unwrap());
    assert!(!not_copied.exists());
}
