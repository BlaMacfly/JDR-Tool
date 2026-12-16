//! Packs de contenu : règles et personnages (bestiaires, PNJ, modèles) à
//! partager d'une campagne à l'autre, d'un MJ à l'autre.
//!
//! Un pack est un fichier JSON, comme l'export d'une campagne (dont il
//! reprend les structures, voir [`crate::export`]), précédé d'un
//! **manifeste** qui l'identifie : identifiant stable, nom, version, auteur,
//! licence. Ce manifeste est la base d'une future boutique d'extensions : un
//! pack se reconnaît d'une version à l'autre par son identifiant.
//!
//! Un pack s'**ajoute** à une campagne existante (les éléments de même nom
//! déjà présents sont gardés tels quels) ou sert de point de départ à une
//! nouvelle campagne. Il ne contient ni joueurs, ni journal, ni séances, ni
//! univers : ce qui appartient à une partie en cours reste dans l'export de
//! campagne.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::export::{
    CampaignExport, EXPORT_FORMAT, EXPORT_VERSION, ExportedCampaign, ExportedCharacter,
    ExportedImage, ExportedRules, ImportError, invalid,
};
use crate::society::{CharacterKind, KindGroup};

/// Valeur du champ `format` d'un pack.
pub const PACK_FORMAT: &str = "jdr-tool/pack";
/// Version du format écrite par ce programme ; il lit jusqu'à celle-ci.
pub const PACK_VERSION: u32 = 1;
/// Extension proposée pour les fichiers de pack.
pub const PACK_FILE_SUFFIX: &str = ".jdrpack.json";

pub const PACK_NAME_MAX: usize = 80;
pub const PACK_VERSION_MAX: usize = 20;
pub const PACK_AUTHOR_MAX: usize = 80;
pub const PACK_DESCRIPTION_MAX: usize = 2_000;
pub const PACK_LICENSE_MAX: usize = 200;
/// Personnages d'un pack, au plus.
pub const PACK_CHARACTERS_MAX: usize = 500;
/// Packs dans la bibliothèque d'un serveur, au plus.
pub const LIBRARY_MAX: usize = 200;

/// Ce qui identifie et présente un pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackManifest {
    /// Identifiant stable : les versions successives d'un même pack le
    /// gardent.
    pub id: Uuid,
    pub name: String,
    /// Version, libre (« 1.0 », « 2026-12 »…).
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    /// Conditions de réutilisation (« CC BY 4.0 », « usage personnel »…).
    #[serde(default)]
    pub license: String,
}

/// Un pack de contenu.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContentPack {
    /// Toujours [`PACK_FORMAT`].
    pub format: String,
    /// Version du format ([`PACK_VERSION`] à l'écriture).
    pub version: u32,
    pub exported_at: DateTime<Utc>,
    #[serde(default)]
    pub generator: String,
    pub pack: PackManifest,
    /// Règles : échelles, statistiques, compétences, emplacements, objets,
    /// dés, magie, états. Mêmes structures que l'export d'une campagne.
    pub rules: ExportedRules,
    /// PNJ, créatures et modèles, avec leur fiche ; jamais de personnage
    /// joueur en partie.
    #[serde(default)]
    pub characters: Vec<ExportedCharacter>,
    #[serde(default)]
    pub images: Vec<ExportedImage>,
}

/// Juste l'en-tête d'un pack, pour expliquer un refus.
#[derive(Debug, Deserialize)]
pub struct PackHeader {
    pub format: String,
    pub version: u32,
}

impl PackHeader {
    pub fn check(&self) -> Result<(), ImportError> {
        if self.format == EXPORT_FORMAT {
            return invalid(
                "Ce fichier est l'export d'une campagne entière, pas un pack : importez-le \
                 depuis l'espace MJ (bouton « Importer »)."
                    .into(),
            );
        }
        if self.format != PACK_FORMAT || self.version == 0 {
            return invalid("Ce fichier n'est pas un pack de contenu de JDR Tool.".into());
        }
        if self.version > PACK_VERSION {
            return invalid(format!(
                "Ce pack vient d'une version plus récente de JDR Tool (format {}, cette \
                 version lit jusqu'au format {PACK_VERSION}) : mettez l'application à jour.",
                self.version
            ));
        }
        Ok(())
    }
}

/// Ce que contient un pack, pour le présenter avant de l'utiliser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PackContents {
    pub scales: u32,
    pub stats: u32,
    pub abilities: u32,
    pub slots: u32,
    #[serde(default)]
    pub rarities: u32,
    #[serde(default)]
    pub qualities: u32,
    #[serde(default)]
    pub currencies: u32,
    pub items: u32,
    pub schools: u32,
    pub spells: u32,
    pub states: u32,
    pub dice_presets: u32,
    pub npcs: u32,
    pub adversaries: u32,
    pub templates: u32,
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn text_field(value: &str, what: &str, min: usize, max: usize) -> Result<(), ImportError> {
    let length = value.trim().chars().count();
    if length < min {
        return invalid(format!("Le pack n'indique pas son {what}."));
    }
    if value.chars().count() > max {
        return invalid(format!(
            "Le {what} du pack est trop long ({max} caractères au plus)."
        ));
    }
    Ok(())
}

impl ContentPack {
    /// La campagne que décrirait ce pack seul : sert à en réutiliser la
    /// validation et l'import (« nouvelle campagne à partir d'un pack »).
    pub fn into_campaign(self) -> CampaignExport {
        CampaignExport {
            format: EXPORT_FORMAT.into(),
            version: EXPORT_VERSION,
            exported_at: self.exported_at,
            generator: self.generator,
            campaign: ExportedCampaign {
                name: self.pack.name.trim().chars().take(100).collect(),
                description: self.pack.description.chars().take(2_000).collect(),
                public_description: String::new(),
                universe: String::new(),
                status: Default::default(),
                access: Default::default(),
                illustration: None,
                created_at: self.exported_at,
            },
            rules: Some(self.rules),
            characters: self.characters,
            sessions: Vec::new(),
            journal: Vec::new(),
            history: Vec::new(),
            world: None,
            society: None,
            images: self.images,
        }
    }

    /// Vérifie tout le pack : manifeste, personnages, et chaque référence
    /// des règles et des fiches (comme pour l'import d'une campagne).
    pub fn validated(self) -> Result<Self, ImportError> {
        PackHeader {
            format: self.format.clone(),
            version: self.version,
        }
        .check()?;
        let manifest = &self.pack;
        text_field(&manifest.name, "nom", 1, PACK_NAME_MAX)?;
        text_field(&manifest.version, "numéro de version", 1, PACK_VERSION_MAX)?;
        text_field(&manifest.author, "auteur", 0, PACK_AUTHOR_MAX)?;
        if manifest.description.chars().count() > PACK_DESCRIPTION_MAX {
            return invalid(format!(
                "La description du pack est trop longue ({PACK_DESCRIPTION_MAX} caractères au plus)."
            ));
        }
        text_field(&manifest.license, "licence", 0, PACK_LICENSE_MAX)?;
        if self.characters.len() > PACK_CHARACTERS_MAX {
            return invalid(format!(
                "Trop de personnages dans le pack ({PACK_CHARACTERS_MAX} au plus)."
            ));
        }
        for character in &self.characters {
            let player = character
                .role
                .as_ref()
                .is_none_or(|role| role.kind == CharacterKind::Player && !role.template);
            if player {
                return invalid(format!(
                    "« {} » est un personnage joueur : un pack ne contient que des PNJ, des \
                     créatures et des modèles.",
                    character.name
                ));
            }
            if character
                .role
                .as_ref()
                .is_some_and(|r| r.location.is_some())
            {
                return invalid(format!(
                    "« {} » est placé dans un lieu : un pack n'a pas d'univers.",
                    character.name
                ));
            }
        }
        // Le reste (règles, fiches, images) se vérifie comme une campagne.
        let pack = self.pack.clone();
        let (format, version, exported_at) = (self.format.clone(), self.version, self.exported_at);
        let checked = self.into_campaign().validated()?;
        Ok(Self {
            format,
            version,
            exported_at,
            generator: checked.generator,
            pack,
            rules: checked
                .rules
                .unwrap_or_else(|| unreachable!("règles fournies")),
            characters: checked.characters,
            images: checked.images,
        })
    }

    /// Empreintes des images réellement utilisées.
    pub fn used_images(&self) -> HashSet<String> {
        self.clone_without_images()
            .into_campaign()
            .used_images()
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    fn clone_without_images(&self) -> Self {
        Self {
            format: self.format.clone(),
            version: self.version,
            exported_at: self.exported_at,
            generator: self.generator.clone(),
            pack: self.pack.clone(),
            rules: self.rules.clone(),
            characters: self.characters.clone(),
            images: Vec::new(),
        }
    }

    /// Ne garde que les images utilisées.
    pub fn without_unused_images(mut self) -> Self {
        let used = self.used_images();
        self.images.retain(|image| used.contains(&image.sha256));
        self
    }

    pub fn contents(&self) -> PackContents {
        let rules = &self.rules;
        let mut contents = PackContents {
            scales: count(rules.scales.len()),
            stats: count(rules.stats.len()),
            abilities: count(rules.abilities.len()),
            slots: count(rules.slots.len()),
            items: count(rules.items.len()),
            schools: count(rules.schools.as_ref().map_or(0, Vec::len)),
            spells: count(rules.spells.len()),
            states: count(rules.states.as_ref().map_or(0, Vec::len)),
            dice_presets: count(rules.dice.presets.len()),
            rarities: count(rules.rarities.as_ref().map_or(0, Vec::len)),
            qualities: count(rules.qualities.len()),
            currencies: count(rules.currencies.as_ref().map_or(0, Vec::len)),
            ..PackContents::default()
        };
        for role in self.characters.iter().filter_map(|c| c.role.as_ref()) {
            if role.template {
                contents.templates += 1;
            } else if role.kind.group() == KindGroup::Adversaries {
                contents.adversaries += 1;
            } else {
                contents.npcs += 1;
            }
        }
        contents
    }
}

/// Un pack installé dans la bibliothèque du serveur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryPack {
    pub manifest: PackManifest,
    pub contents: PackContents,
    /// Taille du fichier, en octets.
    pub size: u64,
    pub installed_at: DateTime<Utc>,
}

/// Ce qu'a fait l'ajout d'un pack à une campagne.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PackReport {
    /// Ajouté à la campagne.
    pub added: PackContents,
    /// Déjà présent sous le même nom : la version de la campagne est gardée.
    pub kept: PackContents,
    /// Éléments ajoutés sous un autre nom, parce que le nom était pris par un
    /// élément différent (« Force → Force (Bestiaire) »).
    pub renamed: Vec<String>,
}

/// Un pack déjà ajouté à une campagne.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppliedPack {
    pub id: Uuid,
    pub name: String,
    pub version: String,
    pub applied_at: DateTime<Utc>,
}

/// Nom de fichier proposé pour un pack, sans risque dans un en-tête HTTP.
pub fn pack_file_name(pack_name: &str) -> String {
    let stem = crate::export::export_file_name(pack_name);
    let stem = stem
        .strip_suffix(crate::export::EXPORT_FILE_SUFFIX)
        .unwrap_or(&stem);
    let stem = if stem == "campagne" { "pack" } else { stem };
    format!("{stem}{PACK_FILE_SUFFIX}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(characters: Vec<ExportedCharacter>) -> ContentPack {
        ContentPack {
            format: PACK_FORMAT.into(),
            version: PACK_VERSION,
            exported_at: DateTime::from_timestamp(0, 0).unwrap(),
            generator: String::new(),
            pack: PackManifest {
                id: Uuid::nil(),
                name: "Bestiaire des marais".into(),
                version: "1.0".into(),
                author: "BlaMacfly".into(),
                description: String::new(),
                license: "CC BY 4.0".into(),
            },
            rules: serde_json::from_str("{}").unwrap(),
            characters,
            images: Vec::new(),
        }
    }

    fn character(kind: CharacterKind, template: bool) -> ExportedCharacter {
        serde_json::from_value(serde_json::json!({
            "name": "Goule",
            "created_at": "2026-12-13T10:00:00Z",
            "role": {
                "kind": kind.code(),
                "template": template,
                "revealed": false,
                "location": null,
                "details": {}
            }
        }))
        .unwrap()
    }

    #[test]
    fn a_pack_holds_only_npcs_creatures_and_templates() {
        let ok = pack(vec![
            character(CharacterKind::Creature, false),
            character(CharacterKind::Npc, false),
            character(CharacterKind::Player, true),
        ])
        .validated()
        .unwrap();
        let contents = ok.contents();
        assert_eq!(
            (contents.adversaries, contents.npcs, contents.templates),
            (1, 1, 1)
        );

        let player = pack(vec![character(CharacterKind::Player, false)]).validated();
        assert!(matches!(player, Err(ImportError::Invalid(m)) if m.contains("joueur")));
    }

    #[test]
    fn headers_explain_refusals() {
        let mut campaign = pack(Vec::new());
        campaign.format = EXPORT_FORMAT.into();
        assert!(
            matches!(campaign.validated(), Err(ImportError::Invalid(m)) if m.contains("campagne entière"))
        );
        let mut newer = pack(Vec::new());
        newer.version = PACK_VERSION + 1;
        assert!(
            matches!(newer.validated(), Err(ImportError::Invalid(m)) if m.contains("plus récente"))
        );
        let mut nameless = pack(Vec::new());
        nameless.pack.name = "  ".into();
        assert!(nameless.validated().is_err());
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(
            pack_file_name("Bestiaire : marais !"),
            "bestiaire-marais.jdrpack.json"
        );
        assert_eq!(pack_file_name("???"), "pack.jdrpack.json");
    }
}
