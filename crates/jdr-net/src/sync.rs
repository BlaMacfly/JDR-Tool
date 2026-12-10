//! Téléchargement des packs de ressources d'une campagne, côté joueur.
//!
//! Conçu pour des volumes de plusieurs gigaoctets sur des liaisons qui peuvent
//! tomber :
//!
//! - chaque fichier est reçu dans `nom.part`, puis renommé seulement quand sa
//!   taille et son empreinte BLAKE3 correspondent au manifeste du MJ ;
//! - un transfert interrompu reprend où il s'était arrêté (requête `Range`),
//!   après revérification de ce qui était déjà reçu ;
//! - quatre fichiers à la fois, chacun sur son propre flux QUIC ;
//! - jusqu'à [`ATTEMPTS`] essais par fichier, avec une attente croissante, la
//!   connexion étant rétablie au besoin ;
//! - un index (`index.json`) retient taille, date et empreinte des fichiers
//!   vérifiés : à la session suivante, seuls les fichiers nouveaux ou changés
//!   sont téléchargés, sans tout relire.
//!
//! Les chemins viennent du serveur du MJ : ils sont validés
//! ([`jdr_shared::valid_pack_path`]) avant d'écrire quoi que ce soit, pour
//! qu'aucun fichier ne sorte du dossier des packs.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use axum::http::HeaderValue;
use axum::http::header::{CONTENT_RANGE, COOKIE, HOST, RANGE};
use http_body_util::{BodyExt as _, Empty};
use hyper::StatusCode;
use hyper::body::Bytes;
use jdr_core::CampaignId;
use jdr_shared::{
    PackManifest, PackSyncStatus, SyncState, routes, valid_pack_component, valid_pack_hash,
    valid_pack_path,
};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use crate::tunnel::{Shared, file_key};

/// Fichiers téléchargés en même temps.
pub const PARALLEL: usize = 4;
/// Essais par fichier.
pub const ATTEMPTS: u32 = 6;
/// Taille maximale d'un manifeste accepté (protection contre un serveur fou).
const MANIFEST_MAX_BYTES: usize = 64 * 1024 * 1024;
const INDEX_FILE: &str = "index.json";

/// Progression, partagée entre les tâches de téléchargement.
#[derive(Debug, Default)]
pub(crate) struct Progress {
    state: SyncState,
    files_total: u64,
    files_done: u64,
    bytes_total: u64,
    /// Octets des fichiers terminés.
    bytes_completed: u64,
    /// Octets déjà écrits des fichiers en cours, par fichier.
    active: HashMap<usize, u64>,
    transferred: u64,
    current: Option<String>,
    error: Option<String>,
}

impl Progress {
    pub(crate) fn start(&mut self) {
        *self = Self {
            state: SyncState::Running,
            ..Self::default()
        };
    }

    pub(crate) fn status(&self) -> PackSyncStatus {
        PackSyncStatus {
            state: self.state,
            files_total: self.files_total,
            files_done: self.files_done,
            bytes_total: self.bytes_total,
            bytes_done: self.bytes_completed + self.active.values().sum::<u64>(),
            bytes_transferred: self.transferred,
            current: self.current.clone(),
            error: self.error.clone(),
        }
    }
}

/// Fichier vérifié, dans l'index du cache.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    size: u64,
    hash: String,
    /// Date de modification du fichier sur le disque, en nanosecondes.
    modified: u128,
}

type Index = HashMap<String, Entry>;

fn modified_ns(meta: &std::fs::Metadata) -> u128 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos())
}

async fn read_index(cache: &Path) -> Index {
    match tokio::fs::read(cache.join(INDEX_FILE)).await {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(_) => Index::new(),
    }
}

async fn write_index(cache: &Path, index: &Index) -> std::io::Result<()> {
    let tmp = cache.join(format!("{INDEX_FILE}.tmp"));
    tokio::fs::write(&tmp, serde_json::to_vec(index)?).await?;
    tokio::fs::rename(&tmp, cache.join(INDEX_FILE)).await
}

fn local_path(cache: &Path, pack: &str, path: &str) -> PathBuf {
    let mut out = cache.join(pack);
    for segment in path.split('/') {
        out.push(segment);
    }
    out
}

/// Le fichier local correspond-il encore à l'entrée de l'index ?
async fn still_valid(file: &Path, entry: &Entry) -> bool {
    tokio::fs::metadata(file).await.is_ok_and(|meta| {
        meta.is_file() && meta.len() == entry.size && modified_ns(&meta) == entry.modified
    })
}

/// Rend disponibles les fichiers téléchargés lors d'une session précédente.
pub(crate) async fn load_cached(shared: &Shared) {
    let index = read_index(&shared.cache).await;
    let mut available = HashMap::new();
    for (key, entry) in &index {
        let Some((pack, path)) = key.split_once('\n') else {
            continue;
        };
        if !valid_pack_component(pack) || !valid_pack_path(path) {
            continue;
        }
        let file = local_path(&shared.cache, pack, path);
        if still_valid(&file, entry).await {
            available.insert(key.clone(), file);
        }
    }
    *shared.files.write().expect("fichiers") = available;
}

struct Job {
    number: usize,
    pack: String,
    path: String,
    size: u64,
    hash: String,
}

/// Télécharge les packs de `campaign` dans le cache du tunnel.
pub(crate) async fn run(shared: Arc<Shared>, campaign: CampaignId, cookie: Option<HeaderValue>) {
    let outcome = sync(&shared, campaign, cookie).await;
    let mut progress = shared.progress.lock().expect("progression");
    progress.current = None;
    match outcome {
        Ok(()) if progress.error.is_none() => progress.state = SyncState::Done,
        Ok(()) => progress.state = SyncState::Failed,
        Err(error) => {
            tracing::warn!(%error, "téléchargement des packs impossible");
            progress.state = SyncState::Failed;
            progress.error = Some(error);
        }
    }
}

async fn sync(
    shared: &Arc<Shared>,
    campaign: CampaignId,
    cookie: Option<HeaderValue>,
) -> Result<(), String> {
    let manifests = fetch_manifests(shared, campaign, cookie.as_ref()).await?;
    for manifest in &manifests {
        if !valid_pack_component(&manifest.name) {
            return Err(format!("nom de pack refusé : {:?}", manifest.name));
        }
        if let Some(file) = manifest
            .files
            .iter()
            .find(|f| !valid_pack_path(&f.path) || !valid_pack_hash(&f.hash))
        {
            return Err(format!(
                "fichier refusé dans le pack {} : {:?}",
                manifest.name, file.path
            ));
        }
    }
    tokio::fs::create_dir_all(&shared.cache)
        .await
        .map_err(|e| format!("dossier des packs inaccessible : {e}"))?;

    let mut index = read_index(&shared.cache).await;
    let mut jobs = VecDeque::new();
    {
        let mut progress = shared.progress.lock().expect("progression");
        for manifest in &manifests {
            progress.files_total += manifest.files.len() as u64;
            progress.bytes_total += manifest.bytes();
        }
    }
    for manifest in &manifests {
        for file in &manifest.files {
            let key = file_key(&manifest.name, &file.path);
            let target = local_path(&shared.cache, &manifest.name, &file.path);
            let cached = index
                .get(&key)
                .filter(|e| e.size == file.size && e.hash == file.hash);
            if let Some(entry) = cached
                && still_valid(&target, entry).await
            {
                shared.files.write().expect("fichiers").insert(key, target);
                let mut progress = shared.progress.lock().expect("progression");
                progress.files_done += 1;
                progress.bytes_completed += file.size;
                continue;
            }
            index.remove(&key);
            shared.files.write().expect("fichiers").remove(&key);
            jobs.push_back(Job {
                number: jobs.len(),
                pack: manifest.name.clone(),
                path: file.path.clone(),
                size: file.size,
                hash: file.hash.clone(),
            });
        }
    }

    let jobs = Arc::new(std::sync::Mutex::new(jobs));
    let index = Arc::new(tokio::sync::Mutex::new(index));
    let mut workers = tokio::task::JoinSet::new();
    for _ in 0..PARALLEL {
        let shared = shared.clone();
        let jobs = jobs.clone();
        let index = index.clone();
        let cookie = cookie.clone();
        workers.spawn(async move {
            loop {
                let Some(job) = jobs.lock().expect("file").pop_front() else {
                    break;
                };
                match fetch_with_retries(&shared, &job, cookie.as_ref()).await {
                    Ok(entry) => {
                        let key = file_key(&job.pack, &job.path);
                        let target = local_path(&shared.cache, &job.pack, &job.path);
                        let mut index = index.lock().await;
                        index.insert(key.clone(), entry);
                        if let Err(error) = write_index(&shared.cache, &index).await {
                            tracing::warn!(%error, "index des packs non enregistré");
                        }
                        shared.files.write().expect("fichiers").insert(key, target);
                        let mut progress = shared.progress.lock().expect("progression");
                        progress.active.remove(&job.number);
                        progress.files_done += 1;
                        progress.bytes_completed += job.size;
                    }
                    Err(error) => {
                        let mut progress = shared.progress.lock().expect("progression");
                        progress.active.remove(&job.number);
                        progress
                            .error
                            .get_or_insert(format!("{}/{} : {error}", job.pack, job.path));
                    }
                }
            }
        });
    }
    while workers.join_next().await.is_some() {}
    Ok(())
}

async fn fetch_manifests(
    shared: &Shared,
    campaign: CampaignId,
    cookie: Option<&HeaderValue>,
) -> Result<Vec<PackManifest>, String> {
    let response = shared
        .send(request(
            shared,
            &routes::player_campaign_packs(campaign),
            cookie,
            None,
        ))
        .await
        .map_err(|e| format!("serveur du MJ injoignable : {e}"))?;
    match response.status() {
        StatusCode::OK => {}
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
            return Err("le MJ refuse : connectez-vous d'abord à la campagne".into());
        }
        status => return Err(format!("le serveur du MJ répond {status}")),
    }
    let body = http_body_util::Limited::new(response.into_body(), MANIFEST_MAX_BYTES)
        .collect()
        .await
        .map_err(|e| format!("manifeste incomplet : {e}"))?
        .to_bytes();
    serde_json::from_slice(&body).map_err(|e| format!("manifeste illisible : {e}"))
}

fn request(
    shared: &Shared,
    uri: &str,
    cookie: Option<&HeaderValue>,
    range_from: Option<u64>,
) -> hyper::Request<Empty<Bytes>> {
    let mut builder = hyper::Request::get(uri).header(HOST, shared.authority());
    if let Some(cookie) = cookie {
        builder = builder.header(COOKIE, cookie.clone());
    }
    if let Some(from) = range_from {
        builder = builder.header(RANGE, format!("bytes={from}-"));
    }
    builder.body(Empty::new()).expect("requête bien formée")
}

async fn fetch_with_retries(
    shared: &Shared,
    job: &Job,
    cookie: Option<&HeaderValue>,
) -> Result<Entry, String> {
    let mut last = String::new();
    for attempt in 0..ATTEMPTS {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(500 << attempt.min(5))).await;
            tracing::info!(pack = %job.pack, path = %job.path, attempt, "nouvel essai");
        }
        match fetch(shared, job, cookie).await {
            Ok(entry) => return Ok(entry),
            Err(Failure::Fatal(error)) => return Err(error),
            Err(Failure::Retry(error)) => last = error,
        }
    }
    Err(format!("abandon après {ATTEMPTS} essais : {last}"))
}

enum Failure {
    /// Vaut la peine de réessayer (réseau, contenu altéré).
    Retry(String),
    /// Inutile d'insister (refus du MJ, disque).
    Fatal(String),
}

fn part_path(target: &Path) -> PathBuf {
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    target.with_file_name(name)
}

/// Un essai : reprend `nom.part` s'il existe, puis vérifie et renomme.
async fn fetch(shared: &Shared, job: &Job, cookie: Option<&HeaderValue>) -> Result<Entry, Failure> {
    let disk = |e: std::io::Error| Failure::Fatal(format!("écriture impossible : {e}"));
    let target = local_path(&shared.cache, &job.pack, &job.path);
    if let Some(dir) = target.parent() {
        tokio::fs::create_dir_all(dir).await.map_err(disk)?;
    }
    let part = part_path(&target);
    shared.progress.lock().expect("progression").current =
        Some(format!("{}/{}", job.pack, job.path));

    // Reprise : on relit ce qui a déjà été reçu pour l'empreinte.
    let mut hasher = blake3::Hasher::new();
    let mut offset = match tokio::fs::metadata(&part).await {
        Ok(meta) if meta.len() <= job.size => meta.len(),
        Ok(_) => {
            tokio::fs::remove_file(&part).await.map_err(disk)?;
            0
        }
        Err(_) => 0,
    };
    if offset > 0 {
        let mut file = tokio::fs::File::open(&part).await.map_err(disk)?;
        let mut buffer = vec![0; 1 << 20];
        let mut read = 0u64;
        while read < offset {
            let n = file.read(&mut buffer).await.map_err(disk)?;
            if n == 0 {
                break;
            }
            hasher.update(&buffer[..n]);
            read += n as u64;
        }
        offset = read;
    }
    set_active(shared, job.number, offset);

    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&part)
        .await
        .map_err(disk)?;
    if offset < job.size {
        let uri = routes::pack_file(&job.pack, &job.path);
        let response = shared
            .send(request(
                shared,
                &uri,
                cookie,
                (offset > 0).then_some(offset),
            ))
            .await
            .map_err(Failure::Retry)?;
        match response.status() {
            StatusCode::PARTIAL_CONTENT => {
                let starts_at = response
                    .headers()
                    .get(CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.strip_prefix("bytes "))
                    .and_then(|v| v.split('-').next())
                    .and_then(|v| v.parse::<u64>().ok());
                if starts_at != Some(offset) {
                    return restart(&part, "reprise refusée par le serveur").await;
                }
            }
            StatusCode::OK => {
                // Le serveur renvoie tout : on repart de zéro.
                drop(file);
                tokio::fs::remove_file(&part).await.map_err(disk)?;
                file = tokio::fs::File::create(&part).await.map_err(disk)?;
                hasher = blake3::Hasher::new();
                offset = 0;
                set_active(shared, job.number, 0);
            }
            StatusCode::RANGE_NOT_SATISFIABLE => {
                return restart(&part, "le fichier a changé sur le serveur").await;
            }
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::NOT_FOUND => {
                return Err(Failure::Fatal(format!(
                    "le MJ refuse ce fichier ({})",
                    response.status()
                )));
            }
            status => return Err(Failure::Retry(format!("le serveur répond {status}"))),
        }
        let mut body = response.into_body();
        while let Some(frame) = body.frame().await {
            let frame = frame.map_err(|e| Failure::Retry(format!("transfert interrompu : {e}")))?;
            let Ok(data) = frame.into_data() else {
                continue;
            };
            if offset + data.len() as u64 > job.size {
                return restart(&part, "le serveur envoie plus que prévu").await;
            }
            file.write_all(&data).await.map_err(disk)?;
            hasher.update(&data);
            offset += data.len() as u64;
            let mut progress = shared.progress.lock().expect("progression");
            progress.transferred += data.len() as u64;
            progress.active.insert(job.number, offset);
        }
    }
    file.flush().await.map_err(disk)?;
    file.sync_all().await.map_err(disk)?;
    drop(file);
    if offset != job.size {
        return Err(Failure::Retry(format!(
            "transfert incomplet ({offset} octets sur {})",
            job.size
        )));
    }
    if hasher.finalize().to_hex().as_str() != job.hash {
        return restart(&part, "empreinte différente : contenu altéré en route").await;
    }
    tokio::fs::rename(&part, &target).await.map_err(disk)?;
    let meta = tokio::fs::metadata(&target).await.map_err(disk)?;
    Ok(Entry {
        size: job.size,
        hash: job.hash.clone(),
        modified: modified_ns(&meta),
    })
}

/// Abandonne le fichier partiel et demande un nouvel essai depuis le début.
async fn restart(part: &Path, why: &str) -> Result<Entry, Failure> {
    let _ = tokio::fs::remove_file(part).await;
    Err(Failure::Retry(why.to_owned()))
}

fn set_active(shared: &Shared, number: usize, bytes: u64) {
    shared
        .progress
        .lock()
        .expect("progression")
        .active
        .insert(number, bytes);
}
