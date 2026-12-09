//! Lanceur de dés de JDR Tool.
//!
//! Un lancer s'écrit comme une somme de termes : des groupes de dés (`2d6`) et
//! des nombres (`+5`), additionnés ou soustraits. Un groupe de dés peut porter
//! des règles, écrites à sa suite :
//!
//! | Écriture | Effet |
//! |---|---|
//! | `d%` | dé à 100 faces |
//! | `!` | dé explosif : chaque résultat maximal fait lancer un dé de plus |
//! | `kh2`, `kl1` (ou `k2`) | ne garder que les 2 meilleurs, le plus faible… |
//! | `dh1`, `dl1` | écarter le meilleur, le plus faible… |
//! | `>=8`, `<=3` (ou `>7`, `<4`) | compter les réussites au lieu d'additionner |
//!
//! Exemples : `1d20+5`, `2d20kh1` (avantage), `4d6dl1`, `3d6!`, `5d10>=8`.
//! Majuscules et espaces sont permis : `2 D6 + 3` vaut `2d6+3`.
//!
//! La crate ne tire rien au hasard elle-même : un tirage reçoit sa source
//! ([`DieSource`]). Le serveur, seul à lancer pour de bon, utilise un
//! générateur cryptographique ; l'interface se sert de la crate pour vérifier
//! un lancer pendant la saisie. Aucune entrée/sortie : elle compile à
//! l'identique en natif et en WebAssembly.

mod expression;
mod roll;

pub use expression::{
    Dice, DiceError, Expression, Keep, Sign, Success, Term, TermKind, add_die, add_modifier,
    advantage,
};
pub use roll::{Die, DieSource, Roll, RolledKind, RolledTerm};

/// Dés usuels, proposés en boutons.
pub const STANDARD_DICE: [u32; 8] = [2, 4, 6, 8, 10, 12, 20, 100];
/// Longueur maximale d'un lancer, en caractères.
pub const MAX_EXPRESSION_CHARS: usize = 100;
/// Termes au plus dans un lancer.
pub const MAX_TERMS: usize = 20;
/// Dés au plus dans un lancer, explosions non comprises.
pub const MAX_DICE: u32 = 200;
/// Faces au plus pour un dé.
pub const MAX_SIDES: u32 = 1000;
/// Valeur maximale d'un nombre.
pub const MAX_CONSTANT: u32 = 100_000;
/// Dés lancés en plus, au plus, par un groupe de dés explosifs.
pub const MAX_EXPLOSIONS: u32 = 100;
