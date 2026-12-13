//! Service de l'interface web embarquée dans le binaire.

use axum::body::Body;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::sync::{Arc, LazyLock, Mutex, Once};

use axum::http::header::{
    ACCEPT_ENCODING, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_TYPE, ETAG, IF_NONE_MATCH, VARY,
    X_CONTENT_TYPE_OPTIONS,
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
    let hash = file.metadata.sha256_hash();
    let compressible = is_compressible(mime.essence_str()) && file.data.len() >= COMPRESS_MIN;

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

    // La version compressée que le navigateur accepte, si elle est prête
    // (sinon le fichier part tel quel, et sa compression est lancée).
    let encoded = if compressible {
        accepted_encoding(headers).and_then(|encoding| {
            compressed(hash, &file.data)
                .and_then(|variants| variants.get(encoding).map(|body| (encoding, body)))
        })
    } else {
        None
    };
    // Chaque version a son ETag : un cache ne doit pas les confondre.
    let etag = format!(
        "\"{}{}\"",
        hash[..16]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
        encoded
            .as_ref()
            .map_or("", |(encoding, _)| encoding.etag_suffix())
    );

    let unchanged = headers
        .get(IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.split(',').any(|tag| tag.trim() == etag));
    let mut builder = Response::builder()
        .header(CACHE_CONTROL, cache)
        .header(ETAG, &etag)
        .header(X_CONTENT_TYPE_OPTIONS, "nosniff");
    if compressible {
        builder = builder.header(VARY, "accept-encoding");
    }
    if unchanged {
        return builder
            .status(StatusCode::NOT_MODIFIED)
            .body(Body::empty())
            .expect("en-têtes statiques valides");
    }
    let builder = builder.header(CONTENT_TYPE, mime.as_ref());
    match encoded {
        Some((encoding, body)) => builder
            .header(CONTENT_ENCODING, encoding.token())
            .body(Body::from(body)),
        None => builder.body(Body::from(file.data.into_owned())),
    }
    .expect("en-têtes statiques valides")
}

// --------------------------------------------------------------------------
// Compression
//
// L'interface pèse plusieurs mégaoctets, que chaque joueur télécharge, parfois
// par un relais. Chaque fichier compressible est compressé une seule fois, en
// arrière-plan, et gardé en mémoire : Brotli pour les navigateurs qui
// l'acceptent (en HTTPS), gzip pour les autres (en HTTP, sur le réseau local,
// les navigateurs n'annoncent pas Brotli). Tant que la version compressée
// n'est pas prête, le fichier part tel quel.
// --------------------------------------------------------------------------

/// En dessous, la compression ne vaut pas l'en-tête qu'elle ajoute.
const COMPRESS_MIN: usize = 1024;

/// Qualité Brotli : proche du maximum pour une fraction du temps (le niveau
/// 11 prend plus d'une demi-minute pour le module WebAssembly).
const BROTLI_QUALITY: u32 = 9;
const BROTLI_WINDOW: u32 = 22;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Brotli,
    Gzip,
}

impl Encoding {
    fn token(self) -> &'static str {
        match self {
            Encoding::Brotli => "br",
            Encoding::Gzip => "gzip",
        }
    }

    fn etag_suffix(self) -> &'static str {
        match self {
            Encoding::Brotli => "-br",
            Encoding::Gzip => "-gz",
        }
    }
}

/// Les versions compressées d'un fichier ; une version absente n'était pas
/// plus petite que l'original.
#[derive(Default)]
struct Variants {
    brotli: Option<bytes::Bytes>,
    gzip: Option<bytes::Bytes>,
}

impl Variants {
    fn get(&self, encoding: Encoding) -> Option<bytes::Bytes> {
        match encoding {
            Encoding::Brotli => self.brotli.clone(),
            Encoding::Gzip => self.gzip.clone(),
        }
    }
}

/// Versions compressées, par empreinte du contenu : en développement, où les
/// fichiers sont relus sur le disque, un fichier modifié est recompressé.
#[derive(Default)]
struct Cache {
    ready: HashMap<[u8; 32], Arc<Variants>>,
    pending: HashSet<[u8; 32]>,
}

static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Mutex::default);

fn is_compressible(essence: &str) -> bool {
    essence.starts_with("text/")
        || matches!(
            essence,
            "application/javascript" | "application/wasm" | "application/json" | "image/svg+xml"
        )
}

/// L'encodage à employer d'après `Accept-Encoding` : Brotli d'abord.
fn accepted_encoding(headers: &HeaderMap) -> Option<Encoding> {
    let accepted: Vec<&str> = headers
        .get_all(ACCEPT_ENCODING)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .filter_map(|item| {
            let mut parts = item.split(';');
            let token = parts.next()?.trim();
            let refused = parts.any(|param| {
                param
                    .trim()
                    .strip_prefix("q=")
                    .and_then(|q| q.trim().parse::<f32>().ok())
                    .is_some_and(|q| q <= 0.0)
            });
            (!refused).then_some(token)
        })
        .collect();
    let accepts = |token: &str| accepted.iter().any(|item| item.eq_ignore_ascii_case(token));
    if accepts("br") {
        Some(Encoding::Brotli)
    } else if accepts("gzip") {
        Some(Encoding::Gzip)
    } else {
        None
    }
}

/// Les versions compressées si elles sont prêtes ; sinon lance leur calcul.
fn compressed(hash: [u8; 32], data: &[u8]) -> Option<Arc<Variants>> {
    {
        let mut cache = CACHE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(ready) = cache.ready.get(&hash) {
            return Some(ready.clone());
        }
        if !cache.pending.insert(hash) {
            return None;
        }
    }
    let data = data.to_vec();
    std::thread::spawn(move || store(hash, &data));
    None
}

fn store(hash: [u8; 32], data: &[u8]) {
    let variants = Arc::new(compress(data));
    let mut cache = CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    cache.pending.remove(&hash);
    cache.ready.insert(hash, variants);
}

fn compress(data: &[u8]) -> Variants {
    let smaller = |body: Vec<u8>| (body.len() < data.len()).then(|| bytes::Bytes::from(body));

    let mut brotli_out = Vec::new();
    {
        let mut writer = brotli::CompressorWriter::new(
            &mut brotli_out,
            64 * 1024,
            BROTLI_QUALITY,
            BROTLI_WINDOW,
        );
        // L'écriture vers un Vec ne peut pas échouer.
        let _ = writer.write_all(data);
    }

    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    let gzip_out = gzip.write_all(data).and_then(|()| gzip.finish()).ok();

    Variants {
        brotli: smaller(brotli_out),
        gzip: gzip_out.and_then(smaller),
    }
}

/// Compresse d'avance tous les fichiers de l'interface, dans un fil à part,
/// une seule fois par processus : le premier joueur après un démarrage reçoit
/// déjà les versions compressées, ou presque.
pub fn precompress_in_background() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        std::thread::spawn(|| {
            for path in Assets::iter() {
                let Some(file) = Assets::get(&path) else {
                    continue;
                };
                let mime = mime_guess::from_path(path.as_ref()).first_or_octet_stream();
                if !is_compressible(mime.essence_str()) || file.data.len() < COMPRESS_MIN {
                    continue;
                }
                let hash = file.metadata.sha256_hash();
                let claimed = CACHE
                    .lock()
                    .map(|mut cache| !cache.ready.contains_key(&hash) && cache.pending.insert(hash))
                    .unwrap_or(false);
                if claimed {
                    store(hash, &file.data);
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn accept(value: &str) -> Option<Encoding> {
        let mut headers = HeaderMap::new();
        headers.insert(ACCEPT_ENCODING, value.parse().unwrap());
        accepted_encoding(&headers)
    }

    #[test]
    fn brotli_is_preferred_then_gzip() {
        assert_eq!(accept("gzip, deflate, br, zstd"), Some(Encoding::Brotli));
        assert_eq!(accept("gzip, deflate"), Some(Encoding::Gzip));
        assert_eq!(accept("GZIP"), Some(Encoding::Gzip));
        assert_eq!(accept("br;q=0, gzip;q=0.5"), Some(Encoding::Gzip));
        assert_eq!(accept("br;q=0,gzip;q=0"), None);
        assert_eq!(accept("identity"), None);
        assert_eq!(accept("*"), None);
        assert_eq!(accepted_encoding(&HeaderMap::new()), None);
    }

    #[test]
    fn compressed_versions_decode_to_the_original() {
        let data = "fn main() { println!(\"Bonjour, aventuriers\"); }\n".repeat(400);
        let variants = compress(data.as_bytes());

        let brotli = variants.get(Encoding::Brotli).expect("Brotli plus petit");
        assert!(brotli.len() < data.len() / 10);
        let mut decoded = Vec::new();
        brotli::Decompressor::new(&brotli[..], 4096)
            .read_to_end(&mut decoded)
            .unwrap();
        assert_eq!(decoded, data.as_bytes());

        let gzip = variants.get(Encoding::Gzip).expect("gzip plus petit");
        let mut decoded = Vec::new();
        flate2::read::GzDecoder::new(&gzip[..])
            .read_to_end(&mut decoded)
            .unwrap();
        assert_eq!(decoded, data.as_bytes());
    }

    #[test]
    fn incompressible_data_is_sent_as_is() {
        let noise: Vec<u8> = (0..4096).map(|_| rand::random::<u8>()).collect();
        let variants = compress(&noise);
        assert!(variants.get(Encoding::Brotli).is_none());
        assert!(variants.get(Encoding::Gzip).is_none());
    }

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
