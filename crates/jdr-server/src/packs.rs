//! Bibliothèque des packs de ressources du serveur.
//!
//! Un pack est un sous-dossier de `packs/`, dans le dossier de données :
//! images, sons, musiques… dans l'arborescence de son choix. Le MJ y dépose
//! ses fichiers, puis demande une relecture ; le serveur calcule l'empreinte
//! BLAKE3 de chaque fichier, qui sert aux joueurs à vérifier ce qu'ils
//! reçoivent. Les empreintes sont gardées dans `packs/.index-jdr.json` avec la
//! taille et la date de chaque fichier : une relecture ne recalcule que ce qui
//! a changé, même pour des gigaoctets.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use jdr_shared::{PackFile, PackManifest, PackSummary, PacksView, valid_pack_component};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

/// Dossier des packs, dans le dossier de données.
pub const PACKS_DIR: &str = "packs";
const INDEX_FILE: &str = ".index-jdr.json";
/// Fichiers par pack, au plus.
const FILES_MAX: usize = 100_000;
/// Fichiers que les systèmes déposent d'eux-mêmes, ignorés sans le signaler.
const SYSTEM_FILES: [&str; 3] = ["Thumbs.db", "desktop.ini", ".DS_Store"];

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    size: u64,
    modified: u128,
    hash: String,
}

#[derive(Debug, Default)]
struct Library {
    manifests: Option<Vec<PackManifest>>,
    skipped: Vec<String>,
}

/// Les packs du serveur.
#[derive(Debug)]
pub struct Packs {
    root: PathBuf,
    library: Mutex<Library>,
}

impl Packs {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            library: Mutex::new(Library::default()),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Relit le dossier des packs.
    pub async fn scan(&self) -> io::Result<()> {
        let mut library = self.library.lock().await;
        let root = self.root.clone();
        let (manifests, skipped) = tokio::task::spawn_blocking(move || scan(&root))
            .await
            .map_err(io::Error::other)??;
        library.manifests = Some(manifests);
        library.skipped = skipped;
        Ok(())
    }

    /// Packs connus ; le dossier est lu à la première demande.
    pub async fn manifests(&self) -> io::Result<Vec<PackManifest>> {
        if self.library.lock().await.manifests.is_none() {
            self.scan().await?;
        }
        Ok(self
            .library
            .lock()
            .await
            .manifests
            .clone()
            .unwrap_or_default())
    }

    pub async fn view(&self) -> io::Result<PacksView> {
        let manifests = self.manifests().await?;
        Ok(PacksView {
            folder: self.root.display().to_string(),
            packs: manifests
                .iter()
                .map(|m| PackSummary {
                    name: m.name.clone(),
                    files: m.files.len() as u64,
                    bytes: m.bytes(),
                })
                .collect(),
            skipped: self.library.lock().await.skipped.clone(),
        })
    }

    /// Fichier d'un pack, s'il figure dans son manifeste (aucun autre chemin
    /// ne peut être servi).
    pub async fn file(&self, pack: &str, path: &str) -> io::Result<Option<PathBuf>> {
        let manifests = self.manifests().await?;
        let listed = manifests
            .iter()
            .find(|m| m.name == pack)
            .is_some_and(|m| m.files.iter().any(|f| f.path == path));
        Ok(listed.then(|| {
            let mut file = self.root.join(pack);
            file.extend(path.split('/'));
            file
        }))
    }
}

fn modified_ns(meta: &std::fs::Metadata) -> u128 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos())
}

/// Lit le dossier : un manifeste par pack, et la liste de ce qui a été écarté.
fn scan(root: &Path) -> io::Result<(Vec<PackManifest>, Vec<String>)> {
    std::fs::create_dir_all(root)?;
    let index_path = root.join(INDEX_FILE);
    let old: HashMap<String, Entry> = std::fs::read(&index_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let mut index = HashMap::new();
    let mut skipped = Vec::new();
    let mut manifests = Vec::new();

    let mut packs: Vec<_> = std::fs::read_dir(root)?.collect::<Result<_, _>>()?;
    packs.sort_by_key(|entry| entry.file_name());
    for entry in packs {
        let name = entry.file_name().to_string_lossy().into_owned();
        let kind = entry.file_type()?;
        if name == INDEX_FILE || name.starts_with('.') || SYSTEM_FILES.contains(&name.as_str()) {
            continue;
        }
        if !kind.is_dir() || kind.is_symlink() {
            skipped.push(format!(
                "{name} (hors d'un pack : rangez-le dans un sous-dossier)"
            ));
            continue;
        }
        if !valid_pack_component(&name) {
            skipped.push(format!("{name} (nom de pack refusé)"));
            continue;
        }
        let mut files = Vec::new();
        walk(&entry.path(), "", &mut files, &mut skipped, &name)?;
        files.sort();
        if files.len() > FILES_MAX {
            skipped.push(format!("{name} (plus de {FILES_MAX} fichiers)"));
            continue;
        }
        let mut manifest = PackManifest {
            name: name.clone(),
            files: Vec::with_capacity(files.len()),
        };
        for relative in files {
            let mut path = entry.path();
            path.extend(relative.split('/'));
            let meta = std::fs::metadata(&path)?;
            let key = format!("{name}/{relative}");
            let reuse = old
                .get(&key)
                .filter(|e| e.size == meta.len() && e.modified == modified_ns(&meta));
            let hash = match reuse {
                Some(entry) => entry.hash.clone(),
                None => {
                    let mut hasher = blake3::Hasher::new();
                    hasher.update_reader(std::fs::File::open(&path)?)?;
                    hasher.finalize().to_hex().to_string()
                }
            };
            index.insert(
                key,
                Entry {
                    size: meta.len(),
                    modified: modified_ns(&meta),
                    hash: hash.clone(),
                },
            );
            manifest.files.push(PackFile {
                path: relative,
                size: meta.len(),
                hash,
            });
        }
        manifests.push(manifest);
    }
    let tmp = root.join(format!("{INDEX_FILE}.tmp"));
    std::fs::write(&tmp, serde_json::to_vec(&index)?)?;
    std::fs::rename(&tmp, &index_path)?;
    Ok((manifests, skipped))
}

fn walk(
    dir: &Path,
    prefix: &str,
    files: &mut Vec<String>,
    skipped: &mut Vec<String>,
    pack: &str,
) -> io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let relative = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let kind = entry.file_type()?;
        if name.starts_with('.') || SYSTEM_FILES.contains(&name.as_str()) || name.ends_with(".part")
        {
            continue;
        }
        if kind.is_symlink() {
            skipped.push(format!("{pack}/{relative} (lien symbolique)"));
        } else if !valid_pack_component(&name) {
            skipped.push(format!(
                "{pack}/{relative} (nom refusé sur certains systèmes)"
            ));
        } else if kind.is_dir() {
            if relative.split('/').count() >= 32 {
                skipped.push(format!("{pack}/{relative} (trop profond)"));
            } else {
                walk(&entry.path(), &relative, files, skipped, pack)?;
            }
        } else if kind.is_file() {
            files.push(relative);
        }
        if files.len() > FILES_MAX {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn scans_packs_and_reuses_hashes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(PACKS_DIR);
        let write = |path: &str, bytes: &[u8]| {
            let file = root.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, bytes).unwrap();
        };
        write("Forêt/Musiques/Thème.ogg", b"musique");
        write("Forêt/carte.png", b"image");
        write("Forêt/.cache", b"cache");
        write("Forêt/Thumbs.db", b"vignettes");
        write("Forêt/en-cours.ogg.part", b"partiel");
        // Nom refusé (trop long) mais que tous les systèmes savent créer : un
        // « : » ferait, sous Windows, un flux NTFS secondaire et non un fichier.
        write(&format!("Forêt/{}.png", "n".repeat(201)), b"refuse");
        write("orphelin.txt", b"hors pack");

        let packs = Packs::new(root.clone());
        let view = packs.view().await.unwrap();
        assert_eq!(view.packs.len(), 1);
        assert_eq!(view.packs[0].name, "Forêt");
        assert_eq!(view.packs[0].files, 2);
        assert_eq!(view.packs[0].bytes, 12);
        assert_eq!(view.skipped.len(), 2, "{:?}", view.skipped);

        let manifest = &packs.manifests().await.unwrap()[0];
        assert_eq!(manifest.files[0].path, "Musiques/Thème.ogg");
        assert_eq!(
            manifest.files[0].hash,
            blake3::hash(b"musique").to_hex().to_string()
        );
        assert!(packs.file("Forêt", "carte.png").await.unwrap().is_some());
        assert!(
            packs
                .file("Forêt", "../orphelin.txt")
                .await
                .unwrap()
                .is_none()
        );
        assert!(packs.file("Forêt", ".cache").await.unwrap().is_none());

        // Index : une empreinte « fausse » mais de même taille et même date
        // est reprise telle quelle (preuve que rien n'est relu).
        let index_path = root.join(INDEX_FILE);
        let mut index: HashMap<String, Entry> =
            serde_json::from_slice(&std::fs::read(&index_path).unwrap()).unwrap();
        index.get_mut("Forêt/carte.png").unwrap().hash = "0".repeat(64);
        std::fs::write(&index_path, serde_json::to_vec(&index).unwrap()).unwrap();
        packs.scan().await.unwrap();
        let manifest = &packs.manifests().await.unwrap()[0];
        assert_eq!(manifest.files[1].hash, "0".repeat(64));

        // Un fichier modifié est relu.
        std::thread::sleep(std::time::Duration::from_millis(20));
        write("Forêt/carte.png", b"nouvelle image");
        packs.scan().await.unwrap();
        let manifest = &packs.manifests().await.unwrap()[0];
        assert_eq!(
            manifest.files[1].hash,
            blake3::hash(b"nouvelle image").to_hex().to_string()
        );
    }
}
