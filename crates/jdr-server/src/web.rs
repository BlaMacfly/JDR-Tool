//! Service de l'interface web embarquée dans le binaire.

use axum::body::Body;
use axum::http::header::{
    CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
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
pub async fn serve(method: Method, uri: Uri, headers: HeaderMap) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }

    let path = uri.path().trim_start_matches('/');
    if !path.is_empty()
        && let Some(file) = Assets::get(path)
    {
        return file_response(path, file, &headers);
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
        Some(index) => file_response(INDEX, index, &headers),
        None => (StatusCode::SERVICE_UNAVAILABLE, Html(MISSING_UI)).into_response(),
    }
}

/// Vrai pour les fichiers dont le nom porte une empreinte de leur contenu,
/// ajoutée par Trunk (`jdr-frontend-0123abcd_bg.wasm`, `main-0123abcd.css`).
///
/// Seuls ceux-là peuvent être gardés indéfiniment par le navigateur : un autre
/// contenu aurait un autre nom. Les autres (page d'entrée, `snippets/…`,
/// `assets/…`) gardent le même nom d'une version à l'autre.
fn is_fingerprinted(path: &str) -> bool {
    if path.contains('/') {
        return false;
    }
    let stem = path.split('.').next().unwrap_or(path);
    let stem = stem.strip_suffix("_bg").unwrap_or(stem);
    stem.rsplit_once('-').is_some_and(|(name, hash)| {
        !name.is_empty() && hash.len() >= 8 && hash.bytes().all(|b| b.is_ascii_hexdigit())
    })
}

fn file_response(path: &str, file: rust_embed::EmbeddedFile, headers: &HeaderMap) -> Response {
    let mime = mime_guess::from_path(path).first_or_octet_stream();

    // Les fichiers à empreinte sont gardés indéfiniment ; tous les autres sont
    // revalidés à chaque chargement, au moyen de l'empreinte de leur contenu
    // (`ETag`) : sans cela, un navigateur garderait après une mise à jour un
    // ancien script dont l'intégrité ne correspondrait plus à la page, et
    // l'interface ne démarrerait pas.
    let cache = if is_fingerprinted(path) {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let hash = file.metadata.sha256_hash();
    let etag = format!(
        "\"{}\"",
        hash[..16]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );

    let unchanged = headers
        .get(IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.split(',').any(|tag| tag.trim() == etag));
    let builder = Response::builder()
        .header(CACHE_CONTROL, cache)
        .header(ETAG, &etag)
        .header(X_CONTENT_TYPE_OPTIONS, "nosniff");
    if unchanged {
        return builder
            .status(StatusCode::NOT_MODIFIED)
            .body(Body::empty())
            .expect("en-têtes statiques valides");
    }
    builder
        .header(CONTENT_TYPE, mime.as_ref())
        .body(Body::from(file.data.into_owned()))
        .expect("en-têtes statiques valides")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_trunk_fingerprinted_files_are_immutable() {
        for name in [
            "jdr-frontend-d19cd2859004fe6c_bg.wasm",
            "jdr-frontend-9914a0ce13daf3f.js",
            "main-b84ec058a54dc7ea.css",
            "favicon-f569ade3e3a01e6a.png",
        ] {
            assert!(is_fingerprinted(name), "{name}");
        }
        for name in [
            "index.html",
            "snippets/jdr-frontend-8ec91f7fdf23c46d/inline0.js",
            "assets/logo-96.png",
            "assets/fonts/cinzel-latin-wght-normal.woff2",
            "jdr-frontend.js",
            "-0123456789abcdef.js",
            "logo-96.png",
        ] {
            assert!(!is_fingerprinted(name), "{name}");
        }
    }
}
