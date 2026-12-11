//! Requêtes communes à SQLite et PostgreSQL.
//!
//! Le code écrit ses requêtes avec les paramètres de SQLite (`?`, `?1`…). Avant
//! l'envoi, [`numbered`] les réécrit en `$1`, `$2`… : PostgreSQL ne connaît que
//! cette forme, et SQLite la comprend aussi. Les deux moteurs reçoivent donc le
//! même texte, et les tests sous SQLite vérifient la réécriture.
//!
//! Les booléens sont des entiers 0/1 sous SQLite et de vrais booléens sous
//! PostgreSQL : [`Flag`] lit les deux.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, RwLock};

use sqlx::any::{AnyArguments, AnyRow, AnyTypeInfo, AnyTypeInfoKind, AnyValueRef};
use sqlx::error::BoxDynError;
use sqlx::query::{Query, QueryAs, QueryScalar};
use sqlx::{Any, AssertSqlSafe, Decode, FromRow, Type, ValueRef};

/// Moteur de base de données d'une connexion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Sqlite,
    Postgres,
}

/// Requêtes déjà réécrites, par texte d'origine. Le code n'en contient qu'un
/// nombre fini : la table cesse vite de grandir.
static NUMBERED: LazyLock<RwLock<HashMap<Box<str>, Arc<str>>>> = LazyLock::new(Default::default);

/// Texte prêt à l'envoi, réécrit une fois pour toutes.
fn prepared(sql: &str) -> AssertSqlSafe<Arc<str>> {
    if let Some(done) = NUMBERED.read().expect("verrou des requêtes").get(sql) {
        return AssertSqlSafe(done.clone());
    }
    let done: Arc<str> = match numbered(sql) {
        Cow::Borrowed(same) => Arc::from(same),
        Cow::Owned(text) => Arc::from(text),
    };
    NUMBERED
        .write()
        .expect("verrou des requêtes")
        .insert(sql.into(), done.clone());
    AssertSqlSafe(done)
}

/// Réécrit les paramètres `?` et `?N` en `$N`, avec la numérotation de SQLite :
/// un `?` seul prend le numéro qui suit le plus grand déjà employé.
///
/// Les chaînes (`'…'`), les identifiants entre guillemets (`"…"`) et les
/// commentaires sont laissés tels quels.
pub(crate) fn numbered(sql: &str) -> Cow<'_, str> {
    if !sql.contains('?') {
        return Cow::Borrowed(sql);
    }
    let bytes = sql.as_bytes();
    let mut out = String::with_capacity(sql.len() + 8);
    let mut highest = 0u32;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            quote @ (b'\'' | b'"') => {
                // Jusqu'au guillemet fermant ; un guillemet doublé en fait partie.
                let start = i;
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == quote {
                        if bytes.get(i + 1) == Some(&quote) {
                            i += 2;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                out.push_str(&sql[start..i]);
            }
            b'-' if bytes.get(i + 1) == Some(&b'-') => {
                let end = sql[i..].find('\n').map_or(bytes.len(), |n| i + n);
                out.push_str(&sql[i..end]);
                i = end;
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                let end = sql[i + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |n| i + 2 + n + 2);
                out.push_str(&sql[i..end]);
                i = end;
            }
            b'?' => {
                i += 1;
                let digits_end = sql[i..]
                    .find(|c: char| !c.is_ascii_digit())
                    .map_or(bytes.len(), |n| i + n);
                let number = if digits_end > i {
                    let n: u32 = sql[i..digits_end].parse().expect("numéro de paramètre");
                    i = digits_end;
                    n
                } else {
                    highest + 1
                };
                highest = highest.max(number);
                out.push('$');
                out.push_str(&number.to_string());
            }
            _ => {
                // Copie jusqu'au prochain caractère à examiner.
                let next = sql[i..]
                    .find(['\'', '"', '-', '/', '?'])
                    .map_or(bytes.len(), |n| i + n);
                let next = if next == i { i + 1 } else { next };
                out.push_str(&sql[i..next]);
                i = next;
            }
        }
    }
    Cow::Owned(out)
}

/// Requête sans résultat typé (voir [`sqlx::query`]).
pub(crate) fn query<'q>(sql: &str) -> Query<'q, Any, AnyArguments> {
    sqlx::query(prepared(sql))
}

/// Requête dont chaque ligne devient un `O` (voir [`sqlx::query_as`]).
pub(crate) fn query_as<'q, O>(sql: &str) -> QueryAs<'q, Any, O, AnyArguments>
where
    O: for<'r> FromRow<'r, AnyRow>,
{
    sqlx::query_as(prepared(sql))
}

/// Requête dont on lit la première colonne (voir [`sqlx::query_scalar`]).
pub(crate) fn query_scalar<'q, O>(sql: &str) -> QueryScalar<'q, Any, O, AnyArguments>
where
    (O,): for<'r> FromRow<'r, AnyRow>,
{
    sqlx::query_scalar(prepared(sql))
}

/// Booléen lu en base : entier 0/1 sous SQLite, booléen sous PostgreSQL.
///
/// Dans une ligne : `#[sqlx(try_from = "Flag")] champ: bool`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Flag(pub bool);

impl From<Flag> for bool {
    fn from(flag: Flag) -> Self {
        flag.0
    }
}

impl Type<Any> for Flag {
    fn type_info() -> AnyTypeInfo {
        <bool as Type<Any>>::type_info()
    }

    fn compatible(ty: &AnyTypeInfo) -> bool {
        ty.kind() == AnyTypeInfoKind::Bool || ty.kind().is_integer()
    }
}

impl<'r> Decode<'r, Any> for Flag {
    fn decode(value: AnyValueRef<'r>) -> Result<Self, BoxDynError> {
        if value.type_info().kind() == AnyTypeInfoKind::Bool {
            <bool as Decode<Any>>::decode(value).map(Flag)
        } else {
            <i64 as Decode<Any>>::decode(value).map(|n| Flag(n != 0))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::numbered;

    #[test]
    fn parameters_are_numbered_like_sqlite_does() {
        assert_eq!(numbered("SELECT 1"), "SELECT 1");
        assert_eq!(
            numbered("UPDATE t SET a = ? WHERE b = ? AND c = ?"),
            "UPDATE t SET a = $1 WHERE b = $2 AND c = $3"
        );
        assert_eq!(
            numbered("WHERE a = ?2 OR b = ?1 OR c = ?"),
            "WHERE a = $2 OR b = $1 OR c = $3"
        );
        assert_eq!(numbered("?3 ? ?1 ?"), "$3 $4 $1 $5");
        assert_eq!(numbered("x = ?10, y = ?"), "x = $10, y = $11");
    }

    #[test]
    fn quoted_text_and_comments_are_left_alone() {
        assert_eq!(
            numbered("SELECT '?', 'l''?', \"a?\" FROM t WHERE x = ? -- encore ?\n AND y = ?"),
            "SELECT '?', 'l''?', \"a?\" FROM t WHERE x = $1 -- encore ?\n AND y = $2"
        );
        assert_eq!(
            numbered("/* ? */ SELECT ? - 1, a/b, c-d"),
            "/* ? */ SELECT $1 - 1, a/b, c-d"
        );
    }
}
