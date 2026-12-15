//! Erreurs de validation des données saisies.
//!
//! Les mêmes règles sont appliquées par l'interface (retour immédiat à
//! l'utilisateur) et par le serveur (qui seul fait foi).

use std::fmt;

use serde::{Deserialize, Serialize};

/// Erreur portant sur un champ précis d'un formulaire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldError {
    /// Nom technique du champ (`name`, `description`…).
    pub field: String,
    /// Message destiné à l'utilisateur.
    pub message: String,
}

/// Ensemble non vide d'erreurs de validation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub struct ValidationErrors {
    pub fields: Vec<FieldError>,
}

impl fmt::Display for ValidationErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut first = true;
        for error in &self.fields {
            if !first {
                f.write_str(" ; ")?;
            }
            first = false;
            write!(f, "{} : {}", error.field, error.message)?;
        }
        Ok(())
    }
}

impl ValidationErrors {
    /// Message associé à un champ, s'il est en erreur.
    pub fn message_for(&self, field: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|error| error.field == field)
            .map(|error| error.message.as_str())
    }
}

/// Accumulateur utilisé par les fonctions de validation.
#[derive(Debug, Default)]
pub(crate) struct Collector {
    fields: Vec<FieldError>,
}

impl Collector {
    pub(crate) fn push(&mut self, field: &str, message: impl Into<String>) {
        self.fields.push(FieldError {
            field: field.to_owned(),
            message: message.into(),
        });
    }

    /// Vérifie qu'un texte ne dépasse pas `max` caractères.
    pub(crate) fn max_chars(&mut self, field: &str, value: &str, max: usize) {
        let count = value.chars().count();
        if count > max {
            self.push(
                field,
                format!("{max} caractères au maximum ({count} saisis)."),
            );
        }
    }

    /// Refuse les caractères de contrôle (sauts de ligne compris).
    pub(crate) fn no_control(&mut self, field: &str, value: &str) {
        if value.chars().any(char::is_control) {
            self.push(field, "Ce texte contient des caractères non autorisés.");
        }
    }

    /// Reprend les erreurs d'une validation partielle.
    pub(crate) fn extend(&mut self, errors: ValidationErrors) {
        self.fields.extend(errors.fields);
    }

    /// Reprend les erreurs d'une partie, rangées sous `prefix`.
    pub(crate) fn extend_under(&mut self, prefix: &str, part: Self) {
        for error in part.fields {
            self.push(&format!("{prefix}.{}", error.field), error.message);
        }
    }

    pub(crate) fn finish(self) -> Result<(), ValidationErrors> {
        if self.fields.is_empty() {
            Ok(())
        } else {
            Err(ValidationErrors {
                fields: self.fields,
            })
        }
    }
}

/// Supprime les espaces en début et fin et réduit les suites d'espaces à un seul.
pub(crate) fn collapse_spaces(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}
