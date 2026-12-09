//! Codes d'accès permettant aux joueurs de rejoindre une campagne.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Alphabet sans caractères ambigus à la lecture ou à la dictée
/// (pas de `0`/`O`, `1`/`I`/`L`).
const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";

/// Nombre de caractères significatifs d'un code.
const LENGTH: usize = 8;

/// Code d'accès d'une campagne, toujours stocké sous forme canonique
/// (8 caractères majuscules, sans séparateur).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AccessCode(String);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AccessCodeError {
    #[error("Un code d'accès comporte {LENGTH} caractères ({0} saisis).")]
    WrongLength(usize),
    #[error("Le caractère « {0} » n'existe pas dans les codes d'accès.")]
    InvalidCharacter(char),
}

impl AccessCode {
    /// Génère un code. `pick(n)` doit renvoyer un entier uniforme dans `0..n` ;
    /// la source d'aléa est fournie par l'appelant pour que le cœur métier reste
    /// sans dépendance système.
    pub fn generate_with(mut pick: impl FnMut(usize) -> usize) -> Self {
        let code = (0..LENGTH)
            .map(|_| ALPHABET[pick(ALPHABET.len()) % ALPHABET.len()] as char)
            .collect();
        Self(code)
    }

    /// Interprète une saisie utilisateur : espaces et tirets sont ignorés, la
    /// casse est indifférente.
    pub fn parse(input: &str) -> Result<Self, AccessCodeError> {
        let mut code = String::with_capacity(LENGTH);
        for c in input.chars() {
            if c.is_whitespace() || c == '-' {
                continue;
            }
            let upper = c.to_ascii_uppercase();
            if !upper.is_ascii() || !ALPHABET.contains(&(upper as u8)) {
                return Err(AccessCodeError::InvalidCharacter(c));
            }
            code.push(upper);
        }
        if code.len() != LENGTH {
            return Err(AccessCodeError::WrongLength(code.len()));
        }
        Ok(Self(code))
    }

    /// Forme canonique, sans séparateur (celle qui est stockée).
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Affichage lisible : `ABCD-EFGH`.
impl fmt::Display for AccessCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (left, right) = self.0.split_at(LENGTH / 2);
        write!(f, "{left}-{right}")
    }
}

impl TryFrom<String> for AccessCode {
    type Error = AccessCodeError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value)
    }
}

impl From<AccessCode> for String {
    fn from(code: AccessCode) -> Self {
        code.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_user_input_leniently() {
        let code = AccessCode::parse(" abcd-efgh ").unwrap();
        assert_eq!(code.as_str(), "ABCDEFGH");
        assert_eq!(code.to_string(), "ABCD-EFGH");
    }

    #[test]
    fn rejects_wrong_length() {
        assert_eq!(
            AccessCode::parse("ABC"),
            Err(AccessCodeError::WrongLength(3))
        );
        assert_eq!(
            AccessCode::parse("ABCDEFGHJ"),
            Err(AccessCodeError::WrongLength(9))
        );
        assert_eq!(AccessCode::parse(""), Err(AccessCodeError::WrongLength(0)));
    }

    #[test]
    fn rejects_ambiguous_and_foreign_characters() {
        for (input, bad) in [("ABCDEFG0", '0'), ("ABCDEFGO", 'O'), ("ABCDEFGé", 'é')] {
            assert_eq!(
                AccessCode::parse(input),
                Err(AccessCodeError::InvalidCharacter(bad))
            );
        }
    }

    #[test]
    fn generated_codes_are_valid() {
        let mut state = 7usize;
        let code = AccessCode::generate_with(|n| {
            state = state.wrapping_mul(31).wrapping_add(11);
            state % n
        });
        assert_eq!(AccessCode::parse(code.as_str()).unwrap(), code);
    }

    #[test]
    fn json_goes_through_validation() {
        let code: AccessCode = serde_json::from_str("\"abcd-efgh\"").unwrap();
        assert_eq!(serde_json::to_string(&code).unwrap(), "\"ABCDEFGH\"");
        assert!(serde_json::from_str::<AccessCode>("\"nope\"").is_err());
    }
}
