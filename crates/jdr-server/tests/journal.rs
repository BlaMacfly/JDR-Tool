//! Journal de bout en bout : le MJ publie dans le journal d'un personnage ou
//! de toute la table ; chaque joueur tient le journal de ses personnages, en
//! notes privées ou publiques, et ne lit que ce qui lui est destiné.

mod common;

use axum::http::StatusCode;
use common::{Browser, TestServer};
use jdr_core::{Campaign, Character, JournalStatus, JournalVisibility};
use jdr_shared::{ApiError, JournalEntryView, JournalView, routes};
use serde_json::{Value, json};

struct Table {
    gm: Browser,
    campaign: Campaign,
    /// Joue Elara.
    alice: Browser,
    /// Joue Kael.
    bruno: Browser,
    /// Acceptée, sans personnage.
    carole: Browser,
    elara: Character,
    kael: Character,
}

async fn joined(server: &TestServer, campaign: &Campaign, name: &str) -> Browser {
    let player = server.player(name).await;
    player
        .post(
            "/api/join",
            json!({ "code": campaign.access_code.to_string() }),
        )
        .await
        .expect(StatusCode::OK);
    player
}

async fn character(gm: &Browser, campaign: &Campaign, name: &str, player: &Browser) -> Character {
    let character: Character = gm
        .post(
            &routes::campaign_characters(campaign.id),
            json!({ "name": name }),
        )
        .await
        .expect(StatusCode::CREATED)
        .json();
    let owner = player.me().await.player.unwrap().id;
    gm.put(
        &routes::campaign_character_owner(campaign.id, character.id),
        json!({ "owner": owner }),
    )
    .await
    .expect(StatusCode::OK);
    character
}

async fn table(server: &TestServer) -> Table {
    let gm = server.gm().await;
    let campaign = gm.create_campaign("La Marche grise").await;
    gm.put(
        &format!("/api/campaigns/{}", campaign.id),
        json!({ "name": "La Marche grise", "status": "active" }),
    )
    .await
    .expect(StatusCode::OK);
    gm.put(
        &routes::campaign_access(campaign.id),
        json!({ "join_policy": "open", "players_see_party": false }),
    )
    .await
    .expect(StatusCode::OK);
    let alice = joined(server, &campaign, "Alice").await;
    let bruno = joined(server, &campaign, "Bruno").await;
    let carole = joined(server, &campaign, "Carole").await;
    let elara = character(&gm, &campaign, "Elara", &alice).await;
    let kael = character(&gm, &campaign, "Kael", &bruno).await;
    Table {
        gm,
        campaign,
        alice,
        bruno,
        carole,
        elara,
        kael,
    }
}

fn fields(reply: &common::Reply) -> Vec<String> {
    reply
        .json::<ApiError>()
        .fields
        .into_iter()
        .map(|f| f.field)
        .collect()
}

fn titles(view: &JournalView) -> Vec<&str> {
    view.entries
        .iter()
        .map(|entry| entry.title.as_str())
        .collect()
}

fn entry<'a>(view: &'a JournalView, title: &str) -> &'a JournalEntryView {
    view.entries
        .iter()
        .find(|entry| entry.title == title)
        .unwrap_or_else(|| panic!("« {title} » absent du journal"))
}

impl Table {
    async fn gm_journal(&self) -> JournalView {
        self.gm
            .get(&routes::campaign_journal(self.campaign.id))
            .await
            .expect(StatusCode::OK)
            .json()
    }

    async fn journal_of(&self, player: &Browser) -> JournalView {
        player
            .get(&routes::player_journal(self.campaign.id))
            .await
            .expect(StatusCode::OK)
            .json()
    }

    async fn publish(&self, body: Value) -> JournalView {
        self.gm
            .post(&routes::campaign_journal(self.campaign.id), body)
            .await
            .expect(StatusCode::CREATED)
            .json()
    }

    async fn write(&self, player: &Browser, body: Value) -> JournalView {
        player
            .post(&routes::player_journal(self.campaign.id), body)
            .await
            .expect(StatusCode::CREATED)
            .json()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_game_master_publishes_to_a_character_or_to_everyone() {
    let server = TestServer::new().await;
    let t = table(&server).await;

    let empty = t.gm_journal().await;
    assert!(empty.entries.is_empty());
    let recipients: Vec<_> = empty.recipients.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(recipients, ["Elara", "Kael"]);

    t.publish(json!({
        "character": t.elara.id, "category": "information",
        "title": "  Message   du baron ", "body": "Il vous attend au port.\r\nSeul."
    }))
    .await;
    // Adressée à toute la table : publique, quoi qu'envoie le client.
    t.publish(json!({
        "category": "information", "title": "Le roi est mort", "visibility": "private"
    }))
    .await;
    let view = t
        .publish(json!({
            "character": t.kael.id, "category": "quest", "title": "Rumeur publique",
            "visibility": "public", "status": "failed"
        }))
        .await;
    assert_eq!(
        titles(&view),
        ["Rumeur publique", "Le roi est mort", "Message du baron"]
    );
    let message = entry(&view, "Message du baron");
    assert_eq!(message.body, "Il vous attend au port.\nSeul.");
    assert_eq!(message.character_name.as_deref(), Some("Elara"));
    assert_eq!(message.visibility, JournalVisibility::Private);
    assert!(message.by_game_master && message.editable && message.removable);
    let king = entry(&view, "Le roi est mort");
    assert_eq!(king.visibility, JournalVisibility::Public);
    assert_eq!(king.character, None);
    assert_eq!(
        entry(&view, "Rumeur publique").status,
        JournalStatus::Failed
    );

    // Saisies refusées.
    let reply =
        t.gm.post(
            &routes::campaign_journal(t.campaign.id),
            json!({ "category": "note", "title": "  ", "body": "x".repeat(10_001) }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["title", "body"]);
    let elsewhere = t.gm.create_campaign("Ailleurs").await;
    let stranger: Character =
        t.gm.post(
            &routes::campaign_characters(elsewhere.id),
            json!({ "name": "Inconnu" }),
        )
        .await
        .expect(StatusCode::CREATED)
        .json();
    t.gm.post(
        &routes::campaign_journal(t.campaign.id),
        json!({ "character": stranger.id, "category": "note", "title": "Égarée" }),
    )
    .await
    .expect(StatusCode::NOT_FOUND);

    // Chacun lit ce qui lui est adressé, et ce qui est public.
    let alice = t.journal_of(&t.alice).await;
    assert_eq!(
        titles(&alice),
        ["Rumeur publique", "Le roi est mort", "Message du baron"]
    );
    assert!(alice.entries.iter().all(|e| !e.editable && !e.removable));
    let recipients: Vec<_> = alice.recipients.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(recipients, ["Elara"]);
    assert_eq!(
        titles(&t.journal_of(&t.bruno).await),
        ["Rumeur publique", "Le roi est mort"]
    );
    let carole = t.journal_of(&t.carole).await;
    assert_eq!(titles(&carole), ["Rumeur publique", "Le roi est mort"]);
    assert!(carole.recipients.is_empty());

    // Le MJ modifie sa publication, et peut l'adresser à toute la table.
    let id = message.id;
    let view: JournalView =
        t.gm.put(
            &routes::campaign_journal_entry(t.campaign.id, id),
            json!({ "category": "encounter", "title": "Le baron, au port" }),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    let moved = entry(&view, "Le baron, au port");
    assert_eq!(moved.character, None);
    assert_eq!(moved.visibility, JournalVisibility::Public);
    assert!(
        titles(&t.journal_of(&t.bruno).await).contains(&"Le baron, au port"),
        "devenue publique, Bruno la lit"
    );

    // Il la retire.
    let view: JournalView =
        t.gm.delete_with(
            &routes::campaign_journal_entry(t.campaign.id, id),
            json!({}),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(titles(&view), ["Rumeur publique", "Le roi est mort"]);
    t.gm.delete_with(
        &routes::campaign_journal_entry(t.campaign.id, id),
        json!({}),
    )
    .await
    .expect(StatusCode::NOT_FOUND);

    // Le journal du MJ lui est réservé, celui des joueurs à eux.
    t.alice
        .get(&routes::campaign_journal(t.campaign.id))
        .await
        .expect(StatusCode::UNAUTHORIZED);
    let outsider = server.player("Dimitri").await;
    outsider
        .get(&routes::player_journal(t.campaign.id))
        .await
        .expect(StatusCode::NOT_FOUND);

    let history =
        t.gm.get(&format!("/api/campaigns/{}/history", t.campaign.id))
            .await
            .expect(StatusCode::OK)
            .text();
    for expected in [
        "journal_published",
        "journal_publication_updated",
        "journal_entry_removed",
        "toute la table",
        "Elara",
    ] {
        assert!(
            history.contains(expected),
            "{expected} absent de l'historique"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn players_keep_private_and_public_notes() {
    let server = TestServer::new().await;
    let t = table(&server).await;
    let publication = t
        .publish(json!({
            "character": t.elara.id, "category": "objective", "title": "Pour Alice"
        }))
        .await
        .entries
        .remove(0);

    let view = t
        .write(
            &t.alice,
            json!({
                "character": t.elara.id, "category": "quest", "title": "Soupçons",
                "body": "Le baron ment.", "status": "succeeded"
            }),
        )
        .await;
    let secret = entry(&view, "Soupçons");
    assert!(secret.editable && secret.removable && !secret.by_game_master);
    assert_eq!(secret.author_name, "Alice");
    assert_eq!(secret.visibility, JournalVisibility::Private);
    assert_eq!(secret.status, JournalStatus::Succeeded);
    let secret = secret.id;
    let shared = entry(
        &t.write(
            &t.alice,
            json!({
                "character": t.elara.id, "category": "discovery", "title": "Carte du port",
                "visibility": "public"
            }),
        )
        .await,
        "Carte du port",
    )
    .id;

    // Pas dans le journal d'un autre, ni sans personnage, ni sans titre.
    t.alice
        .post(
            &routes::player_journal(t.campaign.id),
            json!({ "character": t.kael.id, "category": "note", "title": "Intrusion" }),
        )
        .await
        .expect(StatusCode::FORBIDDEN);
    let reply = t
        .alice
        .post(
            &routes::player_journal(t.campaign.id),
            json!({ "category": "note", "title": "Sans journal" }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["character"]);
    let reply = t
        .alice
        .post(
            &routes::player_journal(t.campaign.id),
            json!({ "character": t.elara.id, "category": "note", "title": "" }),
        )
        .await;
    reply.expect(StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(fields(&reply), ["title"]);
    t.carole
        .post(
            &routes::player_journal(t.campaign.id),
            json!({ "character": t.elara.id, "category": "note", "title": "Moi aussi" }),
        )
        .await
        .expect(StatusCode::FORBIDDEN);

    // Le MJ et les autres joueurs lisent la note publique, pas la privée.
    let gm = t.gm_journal().await;
    assert_eq!(titles(&gm), ["Carte du port", "Pour Alice"]);
    let card = entry(&gm, "Carte du port");
    assert!(!card.editable && card.removable);
    let bruno = t.journal_of(&t.bruno).await;
    assert_eq!(titles(&bruno), ["Carte du port"]);
    assert!(!bruno.entries[0].editable);

    // Chacun ne modifie que ses propres notes.
    let rewrite =
        |title: &str| json!({ "character": t.elara.id, "category": "note", "title": title });
    t.alice
        .put(
            &routes::player_journal_entry(t.campaign.id, secret),
            json!({
                "character": t.elara.id, "category": "quest", "title": "Soupçons fondés",
                "status": "failed"
            }),
        )
        .await
        .expect(StatusCode::OK);
    t.alice
        .put(
            &routes::player_journal_entry(t.campaign.id, publication.id),
            rewrite("Réécrite"),
        )
        .await
        .expect(StatusCode::FORBIDDEN);
    t.bruno
        .put(
            &routes::player_journal_entry(t.campaign.id, shared),
            rewrite("Réécrite"),
        )
        .await
        .expect(StatusCode::FORBIDDEN);
    t.bruno
        .put(
            &routes::player_journal_entry(t.campaign.id, secret),
            rewrite("Réécrite"),
        )
        .await
        .expect(StatusCode::NOT_FOUND);
    t.gm.put(
        &routes::campaign_journal_entry(t.campaign.id, shared),
        rewrite("Réécrite"),
    )
    .await
    .expect(StatusCode::FORBIDDEN);
    t.gm.put(
        &routes::campaign_journal_entry(t.campaign.id, secret),
        rewrite("Réécrite"),
    )
    .await
    .expect(StatusCode::NOT_FOUND);
    t.gm.delete_with(
        &routes::campaign_journal_entry(t.campaign.id, secret),
        json!({}),
    )
    .await
    .expect(StatusCode::NOT_FOUND);
    let alice = t.journal_of(&t.alice).await;
    let rewritten = entry(&alice, "Soupçons fondés");
    assert_eq!(rewritten.status, JournalStatus::Failed);
    assert_eq!(rewritten.body, "", "le texte suit la saisie");

    // Le MJ retire une note publique ; Alice supprime sa note privée.
    t.gm.delete_with(
        &routes::campaign_journal_entry(t.campaign.id, shared),
        json!({}),
    )
    .await
    .expect(StatusCode::OK);
    let view: JournalView = t
        .alice
        .delete_with(
            &routes::player_journal_entry(t.campaign.id, secret),
            json!({}),
        )
        .await
        .expect(StatusCode::OK)
        .json();
    assert_eq!(titles(&view), ["Pour Alice"]);

    // Elara change de joueur : Bruno lit ce que le MJ lui a adressé, pas les
    // notes privées d'Alice ; Alice ne peut plus écrire dans son journal.
    t.write(
        &t.alice,
        json!({ "character": t.elara.id, "category": "note", "title": "Pense-bête" }),
    )
    .await;
    let bruno_id = t.bruno.me().await.player.unwrap().id;
    t.gm.put(
        &routes::campaign_character_owner(t.campaign.id, t.elara.id),
        json!({ "owner": bruno_id }),
    )
    .await
    .expect(StatusCode::OK);
    assert_eq!(titles(&t.journal_of(&t.bruno).await), ["Pour Alice"]);
    let alice = t.journal_of(&t.alice).await;
    assert!(alice.entries.is_empty() && alice.recipients.is_empty());

    // Les notes des joueurs ne sont pas dans l'historique.
    let history =
        t.gm.get(&format!("/api/campaigns/{}/history", t.campaign.id))
            .await
            .expect(StatusCode::OK)
            .text();
    assert!(!history.contains("Soupçons"));
    assert!(!history.contains("Pense-bête"));
    assert!(history.contains("Carte du port"), "retrait du MJ noté");
}
