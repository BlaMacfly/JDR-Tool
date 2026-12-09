//! Tests de l'appartenance des joueurs aux campagnes et des codes de reconnexion.

use jdr_core::{CampaignDraft, CampaignId, MembershipStatus, PlayerCounts, User, UserId};
use jdr_db::{Database, DbError};

use MembershipStatus::{Approved, Banned, Pending, Refused};

struct Setup {
    db: Database,
    gm: User,
    campaign: CampaignId,
    alice: UserId,
    bruno: UserId,
}

async fn setup() -> Setup {
    let db = Database::in_memory().await.unwrap();
    let gm = db.ensure_gm_account().await.unwrap();
    let campaign = db
        .create_campaign(
            &CampaignDraft {
                name: "La Marche grise".into(),
                ..CampaignDraft::default()
            },
            gm.id,
        )
        .await
        .unwrap()
        .id;
    let alice = db.create_player("Alice").await.unwrap().id;
    let bruno = db.create_player("Bruno").await.unwrap().id;
    Setup {
        db,
        gm,
        campaign,
        alice,
        bruno,
    }
}

#[tokio::test]
async fn a_request_waits_for_the_game_master() {
    let s = setup().await;
    assert_eq!(s.db.membership(s.campaign, s.alice).await.unwrap(), None);

    let status =
        s.db.request_membership(s.campaign, s.alice, Pending)
            .await
            .unwrap();
    assert_eq!(status, Pending);

    let member = s.db.member(s.campaign, s.alice).await.unwrap();
    assert_eq!(member.user.display_name, "Alice");
    assert_eq!(member.status, Pending);
    assert_eq!(member.decided_at, None);

    let approved =
        s.db.decide_membership(s.campaign, s.alice, Pending, Approved)
            .await
            .unwrap();
    assert_eq!(approved.status, Approved);
    assert!(approved.decided_at.is_some());
    assert_eq!(
        s.db.membership(s.campaign, s.alice).await.unwrap(),
        Some(Approved)
    );
}

#[tokio::test]
async fn a_decision_applies_only_to_the_expected_state() {
    let s = setup().await;
    s.db.request_membership(s.campaign, s.alice, Pending)
        .await
        .unwrap();

    // Le MJ croit refuser une demande en attente, mais elle a été acceptée
    // entre-temps (depuis un autre onglet) : rien ne change.
    s.db.decide_membership(s.campaign, s.alice, Pending, Approved)
        .await
        .unwrap();
    assert!(matches!(
        s.db.decide_membership(s.campaign, s.alice, Pending, Refused)
            .await,
        Err(DbError::NotFound)
    ));
    assert_eq!(
        s.db.membership(s.campaign, s.alice).await.unwrap(),
        Some(Approved)
    );
}

#[tokio::test]
async fn asking_again_only_replaces_a_refusal() {
    let s = setup().await;

    // Accepté : une nouvelle demande ne change rien.
    s.db.request_membership(s.campaign, s.alice, Approved)
        .await
        .unwrap();
    assert_eq!(
        s.db.request_membership(s.campaign, s.alice, Pending)
            .await
            .unwrap(),
        Approved
    );

    // Refusé : le joueur peut redemander.
    s.db.request_membership(s.campaign, s.bruno, Pending)
        .await
        .unwrap();
    s.db.decide_membership(s.campaign, s.bruno, Pending, Refused)
        .await
        .unwrap();
    assert_eq!(
        s.db.request_membership(s.campaign, s.bruno, Pending)
            .await
            .unwrap(),
        Pending
    );

    // Exclu : la demande est ignorée.
    s.db.decide_membership(s.campaign, s.bruno, Pending, Banned)
        .await
        .unwrap();
    assert_eq!(
        s.db.request_membership(s.campaign, s.bruno, Approved)
            .await
            .unwrap(),
        Banned
    );
}

#[tokio::test]
async fn the_game_master_is_not_listed_as_a_player() {
    let s = setup().await;
    s.db.request_membership(s.campaign, s.bruno, Approved)
        .await
        .unwrap();
    s.db.request_membership(s.campaign, s.alice, Pending)
        .await
        .unwrap();

    let members = s.db.members(s.campaign).await.unwrap();
    let names: Vec<_> = members
        .iter()
        .map(|m| (m.user.display_name.as_str(), m.status))
        .collect();
    // Les demandes en attente d'abord.
    assert_eq!(names, [("Alice", Pending), ("Bruno", Approved)]);

    assert!(matches!(
        s.db.member(s.campaign, s.gm.id).await,
        Err(DbError::NotFound)
    ));
    assert!(matches!(
        s.db.remove_member(s.campaign, s.gm.id).await,
        Err(DbError::NotFound)
    ));
    assert_eq!(s.db.campaign_gm(s.campaign).await.unwrap(), s.gm);
}

#[tokio::test]
async fn the_party_lists_only_accepted_players() {
    let s = setup().await;
    s.db.request_membership(s.campaign, s.bruno, Approved)
        .await
        .unwrap();
    s.db.request_membership(s.campaign, s.alice, Pending)
        .await
        .unwrap();
    assert_eq!(
        s.db.approved_players(s.campaign).await.unwrap(),
        [(s.bruno, "Bruno".to_owned())]
    );

    s.db.decide_membership(s.campaign, s.alice, Pending, Approved)
        .await
        .unwrap();
    let names: Vec<String> =
        s.db.approved_players(s.campaign)
            .await
            .unwrap()
            .into_iter()
            .map(|(_, name)| name)
            .collect();
    assert_eq!(names, ["Alice", "Bruno"]);

    assert_eq!(
        s.db.player_counts_of_gm(s.gm.id).await.unwrap(),
        [(
            s.campaign,
            PlayerCounts {
                pending: 0,
                approved: 2
            }
        )]
    );
}

#[tokio::test]
async fn a_player_sees_their_campaigns_except_bans() {
    let s = setup().await;
    let other =
        s.db.create_campaign(
            &CampaignDraft {
                name: "Autre".into(),
                ..CampaignDraft::default()
            },
            s.gm.id,
        )
        .await
        .unwrap()
        .id;

    s.db.request_membership(s.campaign, s.alice, Pending)
        .await
        .unwrap();
    s.db.request_membership(other, s.alice, Pending)
        .await
        .unwrap();
    s.db.decide_membership(other, s.alice, Pending, Banned)
        .await
        .unwrap();

    let campaigns = s.db.player_campaigns(s.alice).await.unwrap();
    assert_eq!(campaigns.len(), 1);
    assert_eq!(campaigns[0].campaign.id, s.campaign);
    assert_eq!(campaigns[0].status, Pending);
    assert!(s.db.player_campaigns(s.bruno).await.unwrap().is_empty());
}

#[tokio::test]
async fn removing_a_player_lets_them_ask_again() {
    let s = setup().await;
    s.db.request_membership(s.campaign, s.alice, Approved)
        .await
        .unwrap();
    s.db.touch_membership(s.campaign, s.alice).await.unwrap();
    assert!(
        s.db.member(s.campaign, s.alice)
            .await
            .unwrap()
            .last_seen_at
            .is_some()
    );

    s.db.remove_member(s.campaign, s.alice).await.unwrap();
    assert_eq!(s.db.membership(s.campaign, s.alice).await.unwrap(), None);
    assert!(matches!(
        s.db.remove_member(s.campaign, s.alice).await,
        Err(DbError::NotFound)
    ));
    assert_eq!(
        s.db.request_membership(s.campaign, s.alice, Pending)
            .await
            .unwrap(),
        Pending
    );
}

#[tokio::test]
async fn deleting_a_campaign_removes_its_memberships() {
    let s = setup().await;
    s.db.request_membership(s.campaign, s.alice, Approved)
        .await
        .unwrap();
    s.db.delete_campaign(s.campaign).await.unwrap();
    assert!(s.db.player_campaigns(s.alice).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_login_code_works_once() {
    let s = setup().await;
    let expires =
        s.db.create_login_code(s.alice, "empreinte-1")
            .await
            .unwrap();
    assert!(expires > chrono::Utc::now());

    let user = s.db.consume_login_code("empreinte-1").await.unwrap();
    assert_eq!(user.map(|u| u.id), Some(s.alice));
    assert_eq!(s.db.consume_login_code("empreinte-1").await.unwrap(), None);
    assert_eq!(s.db.consume_login_code("inconnue").await.unwrap(), None);
}

#[tokio::test]
async fn an_expired_login_code_is_refused() {
    use sqlx::{Connection, SqliteConnection};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("jdr-tool.db");
    let db = Database::open(&path).await.unwrap();
    let alice = db.create_player("Alice").await.unwrap().id;
    db.create_login_code(alice, "perime").await.unwrap();
    db.create_login_code(db.create_player("Bruno").await.unwrap().id, "a-purger")
        .await
        .unwrap();

    // Vieillit les codes directement en SQL (la crate n'expose aucun accès brut).
    let mut raw = SqliteConnection::connect(&format!("sqlite://{}", path.display()))
        .await
        .unwrap();
    sqlx::query("UPDATE login_codes SET expires_at = '2000-01-01T00:00:00.000Z'")
        .execute(&mut raw)
        .await
        .unwrap();

    assert_eq!(db.consume_login_code("perime").await.unwrap(), None);
    // Le code expiré restant disparaît au nettoyage.
    assert_eq!(db.purge_expired_sessions().await.unwrap(), 1);
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM login_codes")
        .fetch_one(&mut raw)
        .await
        .unwrap();
    assert_eq!(left, 0);
    raw.close().await.unwrap();
    db.close().await;
}

#[tokio::test]
async fn a_new_login_code_cancels_the_previous_one() {
    let s = setup().await;
    s.db.create_login_code(s.alice, "ancien").await.unwrap();
    s.db.create_login_code(s.alice, "nouveau").await.unwrap();
    // Les codes d'une autre personne ne sont pas touchés.
    s.db.create_login_code(s.bruno, "de-bruno").await.unwrap();

    assert_eq!(s.db.consume_login_code("ancien").await.unwrap(), None);
    assert_eq!(
        s.db.consume_login_code("nouveau")
            .await
            .unwrap()
            .map(|u| u.id),
        Some(s.alice)
    );
    assert_eq!(
        s.db.consume_login_code("de-bruno")
            .await
            .unwrap()
            .map(|u| u.id),
        Some(s.bruno)
    );
}
