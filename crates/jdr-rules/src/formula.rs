//! Formules : un lancer de dés où entrent les valeurs d'un personnage.
//!
//! Une formule s'écrit comme un lancer, avec en plus des **valeurs entre
//! crochets**, multipliées ou divisées par des nombres :
//!
//! | Écriture | Sens |
//! |---|---|
//! | `[Intelligence]` | la statistique : sa valeur interne (système hybride), sinon la place de son rang (1 pour le plus bas) |
//! | `[niveau]` | le niveau du personnage |
//! | `[maîtrise]` | la maîtrise du personnage dans l'école du sort (place du rang) |
//! | `[magie]` | la statistique dont dépend l'école du sort (comme `[Intelligence]`) |
//! | `[Force] / 10`, `2 * [niveau]` | multiplié ou divisé par un nombre, arrondi vers le bas |
//!
//! Exemple : `2d6 + [Intelligence] / 10 + 2`. Pour un personnage dont
//! l'Intelligence vaut 75, elle donne le lancer `2d6+9`.

use serde::{Deserialize, Serialize};

use jdr_dice::{DiceError, Expression, MAX_CONSTANT, TermKind};

/// Longueur maximale d'une formule, en caractères.
pub const FORMULA_MAX_CHARS: usize = 200;
/// Termes au plus dans une formule.
pub const FORMULA_TERMS_MAX: usize = 20;
/// Plus grand nombre écrit dans une formule.
const NUMBER_MAX: i64 = 1_000_000;

/// Une valeur du personnage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Reference<R> {
    Stat {
        stat: R,
    },
    Level,
    Mastery,
    /// La statistique dont dépend l'école du sort.
    Magic,
}

/// Signe d'un terme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FormulaSign {
    Plus,
    Minus,
}

/// Un terme d'une formule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FormulaTerm<R> {
    /// Un groupe de dés, sous sa forme canonique (`2d6`, `1d20kh1`).
    Dice {
        sign: FormulaSign,
        dice: String,
    },
    Number {
        sign: FormulaSign,
        value: i64,
    },
    /// `of` × `times` ÷ `per`, arrondi vers le bas.
    Value {
        sign: FormulaSign,
        of: Reference<R>,
        times: i64,
        per: i64,
    },
}

/// Une formule lue et vérifiée : au moins un dé, dans les limites.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Formula<R> {
    pub terms: Vec<FormulaTerm<R>>,
}

/// Le lancer d'une formule pour un personnage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved<'a, R> {
    /// Lancer prêt pour le moteur de dés (`2d6+9`).
    pub expression: String,
    /// Les valeurs que le personnage n'a pas (statistique non évaluée…),
    /// comptées pour 0.
    pub missing: Vec<&'a Reference<R>>,
}

/// Formule illisible ou hors des limites. Les messages s'adressent au MJ.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FormulaError {
    #[error("Saisissez une formule, par exemple 2d6 + [Force].")]
    Empty,
    #[error("Une formule s'écrit en {FORMULA_MAX_CHARS} caractères au plus.")]
    TooLong,
    #[error("{FORMULA_TERMS_MAX} termes au plus dans une formule.")]
    TooManyTerms,
    #[error("Une formule lance au moins un dé, par exemple 1d20 + [Force].")]
    NoDice,
    #[error("Un terme manque autour d'un « + » ou d'un « − ».")]
    EmptyTerm,
    #[error("Un crochet « [ » n'est pas refermé.")]
    Unclosed,
    #[error("« {0} » n'est ni une statistique de la campagne, ni [niveau], [maîtrise] ou [magie].")]
    Unknown(String),
    #[error(
        "« {0} » n'est ni un lancer de dés (2d6), ni un nombre, ni une valeur entre crochets ([Force])."
    )]
    BadTerm(String),
    #[error("« {term} » : {error}")]
    Dice { term: String, error: DiceError },
    #[error("Division par zéro.")]
    DivisionByZero,
    #[error(
        "Un produit ne contient qu'une valeur entre crochets ([Force] * 2, pas [Force] * [Agilité])."
    )]
    TwoValues,
    #[error("On ne divise que par un nombre : [Force] / 10.")]
    DividedByValue,
    #[error("Nombre trop grand : {NUMBER_MAX} au plus.")]
    NumberTooLarge,
}

/// Lit une formule saisie. `name` reconnaît le nom d'une statistique entre
/// crochets (sans tenir compte de la casse, de préférence) ; `[niveau]` et
/// `[maîtrise]` sont reconnus d'office.
pub fn parse_formula<R>(
    input: &str,
    name: impl Fn(&str) -> Option<R>,
) -> Result<Formula<R>, FormulaError> {
    if input.chars().count() > FORMULA_MAX_CHARS {
        return Err(FormulaError::TooLong);
    }
    if input.trim().is_empty() {
        return Err(FormulaError::Empty);
    }
    // Découpe aux « + » et « − » hors des crochets.
    let mut chunks: Vec<(FormulaSign, String)> = Vec::new();
    let mut sign = FormulaSign::Plus;
    let mut current = String::new();
    let mut depth = 0usize;
    let mut started = false;
    for c in input.chars() {
        match c {
            '[' => {
                depth += 1;
                current.push(c);
            }
            ']' => {
                depth = depth.saturating_sub(1);
                current.push(c);
            }
            '+' | '-' | '−' | '–' if depth == 0 => {
                let next = if c == '+' {
                    FormulaSign::Plus
                } else {
                    FormulaSign::Minus
                };
                if current.trim().is_empty() {
                    // Un signe en tête est permis (« -2 + 1d6 »), pas deux de
                    // suite.
                    if started {
                        return Err(FormulaError::EmptyTerm);
                    }
                    sign = next;
                } else {
                    chunks.push((sign, std::mem::take(&mut current)));
                    sign = next;
                }
                started = true;
            }
            _ => current.push(c),
        }
    }
    if depth > 0 {
        return Err(FormulaError::Unclosed);
    }
    if current.trim().is_empty() {
        return Err(FormulaError::EmptyTerm);
    }
    chunks.push((sign, current));
    if chunks.len() > FORMULA_TERMS_MAX {
        return Err(FormulaError::TooManyTerms);
    }
    let terms = chunks
        .into_iter()
        .map(|(sign, chunk)| term(sign, chunk.trim(), &name))
        .collect::<Result<Vec<_>, _>>()?;
    if !terms.iter().any(|t| matches!(t, FormulaTerm::Dice { .. })) {
        return Err(FormulaError::NoDice);
    }
    Ok(Formula { terms })
}

fn number(text: &str) -> Result<i64, FormulaError> {
    let value: i64 = text.parse().map_err(|_| FormulaError::NumberTooLarge)?;
    if value > NUMBER_MAX {
        return Err(FormulaError::NumberTooLarge);
    }
    Ok(value)
}

fn term<R>(
    sign: FormulaSign,
    chunk: &str,
    name: &impl Fn(&str) -> Option<R>,
) -> Result<FormulaTerm<R>, FormulaError> {
    if chunk.contains(['[', '*', '/', '×', '÷']) {
        return product(sign, chunk, name);
    }
    if chunk.chars().all(|c| c.is_ascii_digit()) {
        return Ok(FormulaTerm::Number {
            sign,
            value: number(chunk)?,
        });
    }
    let expression = Expression::parse(chunk).map_err(|error| match error {
        DiceError::Unexpected { .. } | DiceError::UnexpectedEnd => {
            FormulaError::BadTerm(chunk.to_owned())
        }
        error => FormulaError::Dice {
            term: chunk.to_owned(),
            error,
        },
    })?;
    match expression.terms() {
        [single] => match single.kind {
            TermKind::Dice(dice) => Ok(FormulaTerm::Dice {
                sign,
                dice: dice.to_string(),
            }),
            TermKind::Constant(_) => Err(FormulaError::BadTerm(chunk.to_owned())),
        },
        _ => Err(FormulaError::BadTerm(chunk.to_owned())),
    }
}

/// Un produit : des nombres et au plus une valeur entre crochets, liés par
/// « * » et « / » (division par un nombre seulement).
fn product<R>(
    sign: FormulaSign,
    chunk: &str,
    name: &impl Fn(&str) -> Option<R>,
) -> Result<FormulaTerm<R>, FormulaError> {
    let mut of: Option<Reference<R>> = None;
    let mut times: i64 = 1;
    let mut per: i64 = 1;
    let mut rest = chunk.trim();
    let mut operator: Option<char> = None;
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            return Err(FormulaError::EmptyTerm);
        }
        // Un facteur : `[nom]` ou un nombre.
        if let Some(inside) = rest.strip_prefix('[') {
            let end = inside.find(']').ok_or(FormulaError::Unclosed)?;
            let label = inside[..end].trim();
            if operator == Some('/') {
                return Err(FormulaError::DividedByValue);
            }
            if of.is_some() {
                return Err(FormulaError::TwoValues);
            }
            of = Some(reference(label, name)?);
            rest = &inside[end + 1..];
        } else {
            let end = rest
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len());
            if end == 0 {
                return Err(FormulaError::BadTerm(chunk.to_owned()));
            }
            let value = number(&rest[..end])?;
            match operator {
                Some('/') => {
                    if value == 0 {
                        return Err(FormulaError::DivisionByZero);
                    }
                    per = per.saturating_mul(value).min(NUMBER_MAX);
                }
                _ => times = times.saturating_mul(value).min(NUMBER_MAX),
            }
            rest = &rest[end..];
        }
        rest = rest.trim_start();
        let Some(next) = rest.chars().next() else {
            break;
        };
        operator = Some(match next {
            '*' | '×' => '*',
            '/' | '÷' => '/',
            _ => return Err(FormulaError::BadTerm(chunk.to_owned())),
        });
        rest = &rest[next.len_utf8()..];
    }
    Ok(match of {
        Some(of) => FormulaTerm::Value {
            sign,
            of,
            times,
            per,
        },
        None => FormulaTerm::Number {
            sign,
            value: times.div_euclid(per),
        },
    })
}

fn reference<R>(
    label: &str,
    name: &impl Fn(&str) -> Option<R>,
) -> Result<Reference<R>, FormulaError> {
    let lower = label.to_lowercase();
    match lower.as_str() {
        "niveau" => Ok(Reference::Level),
        "maîtrise" | "maitrise" => Ok(Reference::Mastery),
        "magie" => Ok(Reference::Magic),
        _ => name(label)
            .map(|stat| Reference::Stat { stat })
            .ok_or_else(|| FormulaError::Unknown(label.to_owned())),
    }
}

impl FormulaSign {
    fn apply(self, value: i64) -> i64 {
        match self {
            Self::Plus => value,
            Self::Minus => -value,
        }
    }
}

impl<R> FormulaTerm<R> {
    fn sign(&self) -> FormulaSign {
        match self {
            Self::Dice { sign, .. } | Self::Number { sign, .. } | Self::Value { sign, .. } => *sign,
        }
    }
}

impl<R> Formula<R> {
    /// La formule telle qu'on l'écrit, avec les noms actuels des
    /// statistiques : `2d6 + [Intelligence] / 10`.
    pub fn render(&self, name: impl Fn(&R) -> String) -> String {
        let mut text = String::new();
        for (index, term) in self.terms.iter().enumerate() {
            match (index, term.sign()) {
                (0, FormulaSign::Plus) => {}
                (0, FormulaSign::Minus) => text.push('-'),
                (_, FormulaSign::Plus) => text.push_str(" + "),
                (_, FormulaSign::Minus) => text.push_str(" - "),
            }
            match term {
                FormulaTerm::Dice { dice, .. } => text.push_str(dice),
                FormulaTerm::Number { value, .. } => text.push_str(&value.to_string()),
                FormulaTerm::Value { of, times, per, .. } => {
                    if *times != 1 {
                        text.push_str(&format!("{times} * "));
                    }
                    match of {
                        Reference::Stat { stat } => {
                            text.push('[');
                            text.push_str(&name(stat));
                            text.push(']');
                        }
                        Reference::Level => text.push_str("[niveau]"),
                        Reference::Mastery => text.push_str("[maîtrise]"),
                        Reference::Magic => text.push_str("[magie]"),
                    }
                    if *per != 1 {
                        text.push_str(&format!(" / {per}"));
                    }
                }
            }
        }
        text
    }

    /// Les valeurs dont la formule a besoin.
    pub fn references(&self) -> impl Iterator<Item = &Reference<R>> {
        self.terms.iter().filter_map(|term| match term {
            FormulaTerm::Value { of, .. } => Some(of),
            _ => None,
        })
    }

    /// Le lancer pour un personnage : chaque valeur remplacée par ce que
    /// donne `value` (une valeur absente compte pour 0), les nombres
    /// additionnés. Le résultat est un lancer valide pour le moteur de dés.
    pub fn resolve(&self, value: impl Fn(&Reference<R>) -> Option<i64>) -> Resolved<'_, R> {
        let mut dice = String::new();
        let mut constant: i64 = 0;
        let mut missing = Vec::new();
        for term in &self.terms {
            match term {
                FormulaTerm::Dice { sign, dice: group } => {
                    match (dice.is_empty(), sign) {
                        (true, FormulaSign::Plus) => {}
                        (_, FormulaSign::Minus) => dice.push('-'),
                        (false, FormulaSign::Plus) => dice.push('+'),
                    }
                    dice.push_str(group);
                }
                FormulaTerm::Number { sign, value } => {
                    constant = constant.saturating_add(sign.apply(*value));
                }
                FormulaTerm::Value {
                    sign,
                    of,
                    times,
                    per,
                } => {
                    let base = value(of).unwrap_or_else(|| {
                        missing.push(of);
                        0
                    });
                    let scaled = (i128::from(base) * i128::from(*times))
                        .div_euclid(i128::from((*per).max(1)));
                    let scaled = i64::try_from(
                        scaled.clamp(-i128::from(NUMBER_MAX), i128::from(NUMBER_MAX)),
                    )
                    .unwrap_or(0);
                    constant = constant.saturating_add(sign.apply(scaled));
                }
            }
        }
        let limit = i64::from(MAX_CONSTANT);
        let constant = constant.clamp(-limit, limit);
        let expression = match constant {
            0 => dice,
            c if c > 0 => format!("{dice}+{c}"),
            c => format!("{dice}{c}"),
        };
        Resolved {
            expression,
            missing,
        }
    }

    /// La même formule, chaque statistique convertie par `stat`.
    pub fn try_map<S, E>(&self, mut stat: impl FnMut(&R) -> Result<S, E>) -> Result<Formula<S>, E> {
        let terms = self
            .terms
            .iter()
            .map(|term| {
                Ok(match term {
                    FormulaTerm::Dice { sign, dice } => FormulaTerm::Dice {
                        sign: *sign,
                        dice: dice.clone(),
                    },
                    FormulaTerm::Number { sign, value } => FormulaTerm::Number {
                        sign: *sign,
                        value: *value,
                    },
                    FormulaTerm::Value {
                        sign,
                        of,
                        times,
                        per,
                    } => FormulaTerm::Value {
                        sign: *sign,
                        of: match of {
                            Reference::Stat { stat: s } => Reference::Stat { stat: stat(s)? },
                            Reference::Level => Reference::Level,
                            Reference::Mastery => Reference::Mastery,
                            Reference::Magic => Reference::Magic,
                        },
                        times: *times,
                        per: *per,
                    },
                })
            })
            .collect::<Result<_, E>>()?;
        Ok(Formula { terms })
    }

    /// Vérifie une formule venue d'ailleurs (un fichier importé) : elle doit
    /// être celle qu'aurait donnée la saisie de son texte.
    pub fn check(&self) -> Result<(), FormulaError>
    where
        R: Clone,
    {
        if self.terms.len() > FORMULA_TERMS_MAX {
            return Err(FormulaError::TooManyTerms);
        }
        if !self
            .terms
            .iter()
            .any(|t| matches!(t, FormulaTerm::Dice { .. }))
        {
            return Err(FormulaError::NoDice);
        }
        for term in &self.terms {
            match term {
                FormulaTerm::Dice { dice, .. } => {
                    let parsed = Expression::parse(dice).map_err(|error| FormulaError::Dice {
                        term: dice.clone(),
                        error,
                    })?;
                    if parsed.terms().len() != 1 || parsed.to_string() != *dice {
                        return Err(FormulaError::BadTerm(dice.clone()));
                    }
                }
                FormulaTerm::Number { value, .. } => {
                    if !(0..=NUMBER_MAX).contains(value) {
                        return Err(FormulaError::NumberTooLarge);
                    }
                }
                FormulaTerm::Value { times, per, .. } => {
                    if *per == 0 {
                        return Err(FormulaError::DivisionByZero);
                    }
                    if !(1..=NUMBER_MAX).contains(per) || !(0..=NUMBER_MAX).contains(times) {
                        return Err(FormulaError::NumberTooLarge);
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats(name: &str) -> Option<&'static str> {
        match name.to_lowercase().as_str() {
            "intelligence" => Some("int"),
            "force" => Some("for"),
            _ => None,
        }
    }

    fn values(reference: &Reference<&str>) -> Option<i64> {
        match reference {
            Reference::Stat { stat: "int" } => Some(75),
            Reference::Stat { .. } => None,
            Reference::Level => Some(4),
            Reference::Mastery => Some(3),
            Reference::Magic => Some(12),
        }
    }

    #[test]
    fn a_formula_becomes_a_roll() {
        let formula = parse_formula("2d6 + [Intelligence] / 10 + 2", stats).unwrap();
        assert_eq!(formula.terms.len(), 3);
        assert_eq!(formula.resolve(values).expression, "2d6+9");

        let formula = parse_formula("1d20 + 2*[niveau] - [Maîtrise] + 1D4", stats).unwrap();
        let resolved = formula.resolve(values);
        assert_eq!(resolved.expression, "1d20+1d4+5");
        let magic = parse_formula("1d8 + [magie] / 4", stats).unwrap();
        assert_eq!(magic.resolve(values).expression, "1d8+3");
        assert_eq!(magic.render(|_| String::new()), "1d8 + [magie] / 4");
        assert!(resolved.missing.is_empty());

        // Une statistique non évaluée compte pour 0, et se signale.
        let formula = parse_formula("d20 - [force] * 3 / 2", stats).unwrap();
        let resolved = formula.resolve(values);
        assert_eq!(resolved.expression, "1d20");
        assert_eq!(resolved.missing, vec![&Reference::Stat { stat: "for" }]);

        // Un total négatif reste un lancer valide.
        let formula = parse_formula("1d6 - 9", stats).unwrap();
        let roll = formula.resolve(values).expression;
        assert_eq!(roll, "1d6-9");
        assert!(Expression::parse(&roll).is_ok());
    }

    #[test]
    fn the_text_is_rendered_with_current_names() {
        let formula = parse_formula("2d6+ 3*[intelligence]/2 - 1", stats).unwrap();
        assert_eq!(
            formula.render(|s| if *s == "int" {
                "Esprit".into()
            } else {
                "?".into()
            }),
            "2d6 + 3 * [Esprit] / 2 - 1"
        );
        // Le texte rendu se relit en la même formule.
        let again = parse_formula(&formula.render(|_| "Intelligence".into()), stats).unwrap();
        assert_eq!(again, formula);
        assert!(formula.check().is_ok());
    }

    #[test]
    fn mistakes_are_explained() {
        let error = |text| parse_formula(text, stats).unwrap_err();
        assert_eq!(error(""), FormulaError::Empty);
        assert_eq!(error("[Force] + 2"), FormulaError::NoDice);
        assert_eq!(
            error("1d6 + [Charisme]"),
            FormulaError::Unknown("Charisme".into())
        );
        assert_eq!(error("1d6 + [Force"), FormulaError::Unclosed);
        assert_eq!(
            error("1d6 + [Force] * [Intelligence]"),
            FormulaError::TwoValues
        );
        assert_eq!(error("1d6 + 10 / [Force]"), FormulaError::DividedByValue);
        assert_eq!(error("1d6 + [Force] / 0"), FormulaError::DivisionByZero);
        assert_eq!(error("1d6 + + 2"), FormulaError::EmptyTerm);
        assert_eq!(error("1d6 +"), FormulaError::EmptyTerm);
        assert_eq!(error("1d6 + abc"), FormulaError::BadTerm("abc".into()));
        assert!(matches!(error("0d6"), FormulaError::Dice { .. }));
        let long = "1d6+".repeat(60);
        assert_eq!(
            parse_formula(&long, stats).unwrap_err(),
            FormulaError::TooLong
        );
        assert!(error("1d6 + [Charisme]").to_string().contains("Charisme"));
    }

    #[test]
    fn imported_formulas_are_checked() {
        let bad: Formula<&str> = Formula {
            terms: vec![FormulaTerm::Dice {
                sign: FormulaSign::Plus,
                dice: "2d6+1".into(),
            }],
        };
        assert!(bad.check().is_err());
        let zero: Formula<&str> = Formula {
            terms: vec![
                FormulaTerm::Dice {
                    sign: FormulaSign::Plus,
                    dice: "1d6".into(),
                },
                FormulaTerm::Value {
                    sign: FormulaSign::Plus,
                    of: Reference::Level,
                    times: 1,
                    per: 0,
                },
            ],
        };
        assert_eq!(zero.check(), Err(FormulaError::DivisionByZero));
        let mapped = parse_formula("1d6+[force]", stats)
            .unwrap()
            .try_map(|_| Ok::<_, ()>(7usize))
            .unwrap();
        assert_eq!(
            mapped.references().next(),
            Some(&Reference::Stat { stat: 7 })
        );
    }
}
