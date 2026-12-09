//! Service de l'interface web embarquée dans le binaire.

use axum::body::Body;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS};
use axum::http::{Method, StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use rust_embed::RustEmbed;

/// Fichiers produits par `trunk build` (voir `apps/frontend`).
///
/// En compilation de développement ils sont lus sur le disque à chaque requête,
/// ce qui évite de recompiler le serveur après chaque modification de
/// l'interface ; en compilation optimisée ils sont inclus dans l'exécutable.
#[derive(RustEmbed)]
#[folder = "$CARGO_MANIFEST_DIR/../../apps/frontend/dist"]
struct Assets;

const INDEX: &str = "index.html";

/// Page affichée quand le serveur a été compilé sans l'interface.
const MISSING_UI: &str = "<!doctype html><html lang=\"fr\"><meta charset=\"utf-8\">\
<title>JDR Tool</title><body style=\"font-family:sans-serif;background:#0b0e1a;color:#e8e2d0;padding:3rem\">\
<h1>Interface non construite</h1>\
<p>Le serveur fonctionne, mais l'interface web n'a pas été compilée.</p>\
<p>Depuis <code>apps/frontend</code>, lancez <code>trunk build --release</code>, \
puis recompilez le serveur.</p></body></html>";

/// Sert un fichier de l'interface, ou la page d'entrée pour toute adresse
/// inconnue (la navigation entre écrans est gérée côté client).
pub async fn serve(method: Method, uri: Uri) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }

    let path = uri.path().trim_start_matches('/');
    if !path.is_empty()
        && let Some(file) = Assets::get(path)
    {
        return file_response(path, file);
    }

    // Un fichier statique manquant (image, script…) est une vraie erreur 404 :
    // lui répondre par la page d'entrée masquerait le problème.
    if path
        .rsplit('/')
        .next()
        .is_some_and(|name| name.contains('.'))
    {
        return StatusCode::NOT_FOUND.into_response();
    }

    match Assets::get(INDEX) {
        Some(index) => file_response(INDEX, index),
        None => (StatusCode::SERVICE_UNAVAILABLE, Html(MISSING_UI)).into_response(),
    }
}

fn file_response(path: &str, file: rust_embed::EmbeddedFile) -> Response {
    let mime = mime_guess::from_path(path).first_or_octet_stream();

    // Trunk suffixe les fichiers générés d'une empreinte de leur contenu : ils
    // peuvent être mis en cache indéfiniment. La page d'entrée, elle, doit
    // toujours être revalidée pour pointer vers les fichiers à jour.
    let cache = if path == INDEX {
        "no-cache"
    } else {
        "public, max-age=31536000, immutable"
    };

    Response::builder()
        .header(CONTENT_TYPE, mime.as_ref())
        .header(CACHE_CONTROL, cache)
        .header(X_CONTENT_TYPE_OPTIONS, "nosniff")
        .body(Body::from(file.data.into_owned()))
        .expect("en-têtes statiques valides")
}
