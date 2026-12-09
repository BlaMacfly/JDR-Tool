//! Tests des identités et des sessions de connexion.

use chrono::Duration;
use jdr_core::{CampaignDraft, Role};
use jdr_db::{DEFAULT_GM_NAME, Database};

#[tokio::test]
async fn the_gm_account_is_created_once() {
    let db = Database::in_memory().await.unwrap();
    let first = db.ensure_gm_account().await.unwrap();
    let second = db.ensure_gm_account().await.unwrap();

    assert_eq!(first, second);
    assert_eq!(first.role, Role::Gm);
    assert_eq!(first.display_name, DEFAULT_GM_NAME);
    assert_eq!(db.gm_account().await.unwrap(), first);
}

#[tokio::test]
async fn campaigns_from_before_accounts_are_given_to_the_gm() {
    // Base de la phase 1 : des campagnes existent, mais aucun compte.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("jdr-tool.db");
    {
        let db = Database::open(&path).await.unwrap();
        let gm = db.ensure_gm_account().await.unwrap();
        let campaign = db
            .create_campaign(
                &CampaignDraft {
                    name: "Ancienne".into(),
                    ..CampaignDraft::default()
                },
                gm.id,
            )
            .await
            .unwrap();
        // Simule l'état d'avant la phase 2 : ni compte, ni appartenance.
        db.close().await;
        let raw = forget_accounts(&path).await;
        assert_eq!(raw, campaign.id.to_string());
    }

    let db = Database::open(&path).await.unwrap();
    let gm = db.ensure_gm_account().await.unwrap();
    let campaigns = db.campaigns_of_gm(gm.id).await.unwrap();
    assert_eq!(campaigns.len(), 1);
    assert_eq!(campaigns[0].name, "Ancienne");
    db.close().await;
}

/// Efface comptes et appartenances directement en SQL (la crate n'expose
/// volontairement aucun accès brut), et renvoie l'identifiant de la campagne
/// restante.
async fn forget_accounts(path: &std::path::Path) -> String {
    use sqlx::{Connection, SqliteConnection};
    let mut connection = SqliteConnection::connect(&format!("sqlite://{}", path.display()))
        .await
        .unwrap();
    sqlx::query("DELETE FROM campaign_members")
        .execute(&mut connection)
        .await
        .unwrap();
    sqlx::query("DELETE FROM users")
        .execute(&mut connection)
        .await
        .unwrap();
    let id: String = sqlx::query_scalar("SELECT id FROM campaigns")
        .fetch_one(&mut connection)
        .await
        .unwrap();
    connection.close().await.unwrap();
    id
}

#[tokio::test]
async fn sessions_identify_their_user_until_they_expire() {
    let db = Database::in_memory().await.unwrap();
    let player = db.create_player("Aria").await.unwrap();

    db.create_auth_session(player.id, "empreinte-valide", Duration::days(30))
        .await
        .unwrap();
    db.create_auth_session(player.id, "empreinte-expiree", Duration::seconds(1))
        .await
        .unwrap();

    assert_eq!(
        db.user_for_token("empreinte-valide").await.unwrap(),
        Some(player.clone())
    );
    assert_eq!(db.user_for_token("inconnue").await.unwrap(), None);

    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    assert_eq!(db.user_for_token("empreinte-expiree").await.unwrap(), None);
    assert_eq!(
        db.user_for_token("empreinte-valide").await.unwrap(),
        Some(player)
    );
}

#[tokio::test]
async fn logging_out_and_revoking_sessions() {
    let db = Database::in_memory().await.unwrap();
    let gm = db.ensure_gm_account().await.unwrap();
    for hash in ["a", "b", "c"] {
        db.create_auth_session(gm.id, hash, Duration::days(1))
            .await
            .unwrap();
    }

    db.delete_auth_session("a").await.unwrap();
    assert_eq!(db.user_for_token("a").await.unwrap(), None);

    // Changement de mot de passe : seule la session en cours survit.
    assert_eq!(db.delete_user_sessions(gm.id, Some("b")).await.unwrap(), 1);
    assert!(db.user_for_token("b").await.unwrap().is_some());
    assert_eq!(db.user_for_token("c").await.unwrap(), None);

    assert_eq!(db.delete_user_sessions(gm.id, None).await.unwrap(), 1);
    assert_eq!(db.user_for_token("b").await.unwrap(), None);
}

#[tokio::test]
async fn passwords_and_names() {
    let db = Database::in_memory().await.unwrap();
    let gm = db.ensure_gm_account().await.unwrap();
    assert_eq!(db.password_hash(gm.id).await.unwrap(), None);

    db.set_password_hash(gm.id, Some("$argon2id$fictif"))
        .await
        .unwrap();
    assert_eq!(
        db.password_hash(gm.id).await.unwrap().as_deref(),
        Some("$argon2id$fictif")
    );
    db.set_password_hash(gm.id, None).await.unwrap();
    assert_eq!(db.password_hash(gm.id).await.unwrap(), None);

    let renamed = db.rename_user(gm.id, "Le Conteur").await.unwrap();
    assert_eq!(renamed.display_name, "Le Conteur");
    assert_eq!(db.gm_account().await.unwrap(), renamed);
}
