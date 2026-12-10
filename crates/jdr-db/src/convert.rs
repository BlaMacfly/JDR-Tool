//! Conversions entre les valeurs stockées et les types du cœur métier.

use chrono::{DateTime, SecondsFormat, Utc};

use crate::{DbError, DbResult};

pub(crate) fn corrupt(context: &'static str, detail: impl Into<String>) -> DbError {
    DbError::Corrupt {
        context,
        detail: detail.into(),
    }
}

pub(crate) fn parse_timestamp(context: &'static str, value: &str) -> DbResult<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .map(|date| date.with_timezone(&Utc))
        .map_err(|e| corrupt(context, format!("{e} ({value})")))
}

pub(crate) fn parse_optional_timestamp(
    context: &'static str,
    value: Option<&str>,
) -> DbResult<Option<DateTime<Utc>>> {
    value
        .map(|value| parse_timestamp(context, value))
        .transpose()
}

/// Format de stockage des dates : RFC 3339, UTC, précision fixe à la
/// milliseconde, ce qui rend l'ordre lexicographique égal à l'ordre chronologique.
pub(crate) fn format_timestamp(date: DateTime<Utc>) -> String {
    date.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// Date courante au format de stockage.
pub(crate) fn now() -> String {
    format_timestamp(Utc::now())
}

/// Lit un identifiant typé stocké sous forme de texte.
pub(crate) fn parse_id<T: std::str::FromStr>(context: &'static str, value: &str) -> DbResult<T>
where
    T::Err: std::fmt::Display,
{
    value
        .parse()
        .map_err(|e: T::Err| corrupt(context, format!("{e} ({value})")))
}

/// Une règle du moteur (condition, formule) au format de stockage : JSON
/// dans l'enveloppe versionnée de `jdr-rules`.
pub(crate) fn store_rule<T: serde::Serialize>(rule: Option<&T>) -> Option<String> {
    rule.map(|rule| {
        serde_json::to_string(&jdr_core::rules::Stored::new(rule))
            .expect("une règle se convertit toujours en JSON")
    })
}

/// Relit une règle stockée par [`store_rule`].
pub(crate) fn load_rule<T: serde::de::DeserializeOwned>(
    context: &'static str,
    raw: Option<&str>,
) -> DbResult<Option<T>> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let stored: jdr_core::rules::Stored<T> =
        serde_json::from_str(raw).map_err(|e| corrupt(context, e.to_string()))?;
    stored
        .into_current()
        .map(Some)
        .map_err(|e| corrupt(context, e.to_string()))
}
