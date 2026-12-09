//! Ouverture de la base, sur de vrais fichiers SQLite.

use std::sync::Arc;

use jdr_core::CampaignDraft;
use jdr_db::Database;

fn draft(name: &str) -> CampaignDraft {
    CampaignDraft {
        name: name.to_owned(),
        description: String::new(),
        universe: String::new(),
    }
}

/// Une base toute neuve doit s'ouvrir à coup sûr.
///
/// Passer un fichier SQLite neuf en mode WAL exige un verrou exclusif que
/// SQLite n'attend pas : si deux connexions s'ouvraient en même temps au
/// démarrage, l'une échouait de temps en temps avec « database is locked » —
/// au tout premier lancement, donc. Ce test rejoue ce premier lancement un
/// grand nombre de fois.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_database_always_opens() {
    let dir = tempfile::tempdir().unwrap();

    for attempt in 0..300 {
        let path = dir.path().join(format!("neuve-{attempt}.db"));
        let db = Database::open(&path)
            .await
            .unwrap_or_else(|error| panic!("ouverture n° {attempt} : {error}"));
        db.close().await;
    }
}

/// Plusieurs ouvertures simultanées d'une même base neuve — deux lancements au
/// même instant, par exemple — réussissent toutes, et partagent ensuite la
/// même base.
///
/// C'est la forme certaine du défaut précédent : avant la correction, deux
/// ouvertures simultanées suffisaient à faire échouer l'une d'elles presque à
/// chaque fois.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn simultaneous_first_openings_all_succeed() {
    let dir = tempfile::tempdir().unwrap();

    for round in 0..40 {
        let path = dir.path().join(format!("neuve-{round}.db"));
        let openings: Vec<_> = (0..4)
            .map(|_| {
                let path = path.clone();
                tokio::spawn(async move { Database::open(&path).await })
            })
            .collect();

        let mut databases = Vec::new();
        for opening in openings {
            let db = opening
                .await
                .unwrap()
                .unwrap_or_else(|error| panic!("tour n° {round} : {error}"));
            databases.push(db);
        }

        for (index, db) in databases.iter().enumerate() {
            let gm = db.ensure_gm_account().await.unwrap().id;
            db.create_campaign(&draft(&format!("Campagne {index}")), gm)
                .await
                .unwrap();
        }
        for db in &databases {
            assert_eq!(db.campaigns().await.unwrap().len(), databases.len());
        }
        for db in databases {
            db.close().await;
        }
    }
}

/// Une fois la base créée, des requêtes simultanées ouvrent d'autres
/// connexions sans se gêner.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_requests_share_an_existing_database() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("partagee.db");

    for round in 0..20 {
        let db = Arc::new(Database::open(&path).await.unwrap());
        let gm = db.ensure_gm_account().await.unwrap().id;
        let tasks: Vec<_> = (0..16)
            .map(|task| {
                let db = Arc::clone(&db);
                tokio::spawn(async move {
                    db.create_campaign(&draft(&format!("Campagne {round}-{task}")), gm)
                        .await
                        .unwrap();
                    db.campaigns().await.unwrap().len()
                })
            })
            .collect();
        for task in tasks {
            assert!(task.await.unwrap() > 0);
        }
        db.close().await;
    }

    let db = Database::open(&path).await.unwrap();
    assert_eq!(db.campaigns().await.unwrap().len(), 20 * 16);
    db.close().await;
}
