//! L'interface web (construite par Trunk dans `apps/frontend/dist`) est embarquée
//! dans le binaire du serveur. Ce script garantit que le dossier existe — pour
//! que le serveur compile même avant la première construction de l'interface —
//! et déclenche une recompilation quand son contenu change.

use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let dist = manifest_dir.join("../../apps/frontend/dist");

    if let Err(error) = std::fs::create_dir_all(&dist) {
        panic!("impossible de créer {} : {error}", dist.display());
    }

    println!("cargo:rerun-if-changed={}", dist.display());
    println!("cargo:rerun-if-changed=build.rs");
}
