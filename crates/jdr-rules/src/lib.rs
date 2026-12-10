//! Moteur de règles de JDR Tool.
//!
//! Le MJ construit ses règles sans programmer, avec deux briques :
//!
//! - des **conditions** ([`Condition`]) : « Force au moins Expert, et niveau
//!   5 ou plus », « porte l'Amulette de lune », « n'est pas Épuisé ». Elles
//!   disent qui accède à une école de magie, qui lance un sort, ce qu'il faut
//!   pour atteindre un rang ;
//! - des **formules** ([`Formula`]) : un lancer de dés où entrent les valeurs
//!   du personnage, « 2d6 + [Intelligence] / 10 ».
//!
//! Les deux sont des **données**, jamais du code : une condition est un arbre
//! de tests connus d'avance, une formule une somme de dés, de nombres et de
//! valeurs. Rien ne s'exécute, rien ne boucle, la taille est bornée : une
//! règle se vérifie entièrement à la saisie ([`Condition::check`],
//! [`parse_formula`]) et s'évalue toujours en un temps borné.
//!
//! Les références (statistiques, rangs, compétences…) sont d'un type `R`
//! choisi par l'appelant : des identifiants dans la base, pour qu'un
//! renommage ne casse rien, des places dans un fichier d'export. Ce que vaut
//! un test pour un personnage est l'affaire de l'appelant ([`Facts`]) : la
//! crate combine les réponses, et dit lesquelles ont manqué.
//!
//! Les règles enregistrées portent la version de leur format
//! ([`FORMAT_VERSION`], [`Stored`]) : un programme plus ancien refuse une
//! règle qu'il ne saurait pas lire, un plus récent lit toutes les versions
//! antérieures.
//!
//! Aucune entrée/sortie, aucun hasard : elle compile à l'identique en natif
//! et en WebAssembly ; l'interface vérifie et prévisualise avec le même code
//! que le serveur.

mod condition;
mod formula;

pub use condition::{
    CONDITION_DEPTH_MAX, CONDITION_TESTS_MAX, Condition, ConditionError, Facts, LEVEL_MAX, Verdict,
};
pub use formula::{
    FORMULA_MAX_CHARS, FORMULA_TERMS_MAX, Formula, FormulaError, FormulaSign, FormulaTerm,
    Reference, Resolved, parse_formula,
};

use serde::{Deserialize, Serialize};

/// Version du format des règles. Elle augmente quand une règle écrite par
/// cette version serait mal lue par une version antérieure.
pub const FORMAT_VERSION: u32 = 1;

/// Une règle telle qu'on l'enregistre : la règle et la version de son format.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stored<T> {
    pub version: u32,
    pub rule: T,
}

/// Règle écrite par une version plus récente du programme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "Cette règle a été écrite par une version plus récente de JDR Tool (format {found}, \
     celle-ci lit jusqu'au format {FORMAT_VERSION}) : mettez l'application à jour."
)]
pub struct TooNew {
    pub found: u32,
}

impl<T> Stored<T> {
    /// Une règle au format actuel.
    pub fn new(rule: T) -> Self {
        Self {
            version: FORMAT_VERSION,
            rule,
        }
    }

    /// La règle, lisible par cette version. Les formats antérieurs se lisent
    /// tels quels tant qu'aucune version n'en a changé le sens ; une montée
    /// de version ajouterait ici sa conversion.
    pub fn into_current(self) -> Result<T, TooNew> {
        if self.version > FORMAT_VERSION {
            return Err(TooNew {
                found: self.version,
            });
        }
        Ok(self.rule)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_from_the_future_is_refused() {
        let rule = Stored {
            version: FORMAT_VERSION + 1,
            rule: Condition::<u8>::Level { level: 3 },
        };
        let error = rule.into_current().unwrap_err();
        assert!(error.to_string().contains("mettez l'application à jour"));
        let current = Stored::new(Condition::<u8>::Level { level: 3 });
        assert_eq!(
            current.into_current().unwrap(),
            Condition::Level { level: 3 }
        );
    }

    #[test]
    fn stored_rules_keep_their_version() {
        let json =
            serde_json::to_string(&Stored::new(Condition::<u8>::Level { level: 2 })).unwrap();
        assert_eq!(json, r#"{"version":1,"rule":{"type":"level","level":2}}"#);
    }
}
