//! Lecture et écriture des lancers.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::{MAX_CONSTANT, MAX_DICE, MAX_EXPRESSION_CHARS, MAX_SIDES, MAX_TERMS};

/// Signe d'un terme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sign {
    Plus,
    Minus,
}

impl Sign {
    pub fn apply(self, value: i64) -> i64 {
        match self {
            Sign::Plus => value,
            Sign::Minus => -value,
        }
    }

    fn symbol(self) -> char {
        match self {
            Sign::Plus => '+',
            Sign::Minus => '-',
        }
    }
}

/// Dés gardés d'un groupe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "rule", content = "dice")]
pub enum Keep {
    /// Garder les n meilleurs (`kh`).
    Highest(u32),
    /// Garder les n plus faibles (`kl`).
    Lowest(u32),
    /// Écarter les n meilleurs (`dh`).
    DropHighest(u32),
    /// Écarter les n plus faibles (`dl`).
    DropLowest(u32),
}

impl Keep {
    /// Nombre de dés gardés sur `pool` lancés.
    pub fn kept(self, pool: u32) -> u32 {
        match self {
            Keep::Highest(n) | Keep::Lowest(n) => n.min(pool),
            Keep::DropHighest(n) | Keep::DropLowest(n) => pool.saturating_sub(n),
        }
    }

    fn amount(self) -> u32 {
        match self {
            Keep::Highest(n) | Keep::Lowest(n) | Keep::DropHighest(n) | Keep::DropLowest(n) => n,
        }
    }
}

/// Seuil de réussite : le groupe compte ses dés réussis au lieu de les
/// additionner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "rule", content = "target")]
pub enum Success {
    /// Réussi à partir de ce résultat (`>=`).
    AtLeast(u32),
    /// Réussi jusqu'à ce résultat (`<=`).
    AtMost(u32),
}

impl Success {
    pub fn is_met(self, value: u32) -> bool {
        match self {
            Success::AtLeast(target) => value >= target,
            Success::AtMost(target) => value <= target,
        }
    }
}

/// Groupe de dés identiques, et ses règles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dice {
    pub count: u32,
    pub sides: u32,
    #[serde(default)]
    pub explode: bool,
    #[serde(default)]
    pub keep: Option<Keep>,
    #[serde(default)]
    pub success: Option<Success>,
}

impl Dice {
    /// Groupe sans règle particulière.
    pub fn plain(count: u32, sides: u32) -> Self {
        Self {
            count,
            sides,
            explode: false,
            keep: None,
            success: None,
        }
    }

    fn is_plain(&self) -> bool {
        !self.explode && self.keep.is_none() && self.success.is_none()
    }
}

impl fmt::Display for Dice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}d{}", self.count, self.sides)?;
        if self.explode {
            f.write_str("!")?;
        }
        match self.keep {
            Some(Keep::Highest(n)) => write!(f, "kh{n}")?,
            Some(Keep::Lowest(n)) => write!(f, "kl{n}")?,
            Some(Keep::DropHighest(n)) => write!(f, "dh{n}")?,
            Some(Keep::DropLowest(n)) => write!(f, "dl{n}")?,
            None => {}
        }
        match self.success {
            Some(Success::AtLeast(target)) => write!(f, ">={target}"),
            Some(Success::AtMost(target)) => write!(f, "<={target}"),
            None => Ok(()),
        }
    }
}

/// Contenu d'un terme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TermKind {
    Dice(Dice),
    Constant(u32),
}

/// Terme d'un lancer, avec son signe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Term {
    pub sign: Sign,
    pub kind: TermKind,
}

/// Lancer lu et vérifié : il contient au moins un dé, et reste dans les
/// limites (voir les constantes de la crate). Son affichage est sa forme
/// canonique (`d20 + 5` s'affiche `1d20+5`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expression {
    pub(crate) terms: Vec<Term>,
}

/// Lancer illisible ou hors des limites. Les messages s'adressent à la
/// personne qui l'a saisi.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DiceError {
    #[error("Saisissez un lancer, par exemple 1d20+5.")]
    Empty,
    #[error("Un lancer s'écrit en {} caractères au plus.", MAX_EXPRESSION_CHARS)]
    TooLong,
    #[error("« {found} » inattendu (position {position}).")]
    Unexpected { found: char, position: usize },
    #[error("Le lancer est incomplet : il manque un nombre à la fin.")]
    UnexpectedEnd,
    #[error("Ajoutez au moins un dé, par exemple 1d20.")]
    NoDice,
    #[error("Lancez au moins un dé : 0d6 ne lance rien.")]
    ZeroDice,
    #[error("{} dés au plus par lancer.", MAX_DICE)]
    TooManyDice,
    #[error("Un dé a de 2 à {} faces.", MAX_SIDES)]
    Sides,
    #[error("{} termes au plus dans un lancer.", MAX_TERMS)]
    TooManyTerms,
    #[error("Nombre trop grand : {} au plus.", MAX_CONSTANT)]
    NumberTooLarge,
    #[error("Impossible de garder ou d'écarter {asked} dés sur {count}.")]
    Keep { asked: u32, count: u32 },
    #[error("Le seuil de réussite doit être compris entre 1 et {sides}.")]
    Threshold { sides: u32 },
    #[error(
        "Chaque règle (« ! », garder ou écarter, seuil de réussite) ne s'écrit qu'une fois par groupe de dés."
    )]
    Duplicate,
}

impl Expression {
    /// Lit un lancer saisi.
    pub fn parse(input: &str) -> Result<Self, DiceError> {
        if input.chars().count() > MAX_EXPRESSION_CHARS {
            return Err(DiceError::TooLong);
        }
        // Les espaces sont permis entre les symboles (`2 d6 + 3`), pas entre
        // deux nombres : `1d20 5` n'est pas un dé à 205 faces.
        let mut chars: Vec<(usize, char)> = Vec::new();
        let mut after_space = false;
        for (index, c) in input.chars().enumerate() {
            if c.is_whitespace() {
                after_space = true;
                continue;
            }
            let follows_digit = chars.last().is_some_and(|&(_, last)| last.is_ascii_digit());
            if after_space && follows_digit && c.is_ascii_digit() {
                return Err(DiceError::Unexpected {
                    found: c,
                    position: index + 1,
                });
            }
            after_space = false;
            chars.push((index + 1, c.to_ascii_lowercase()));
        }
        if chars.is_empty() {
            return Err(DiceError::Empty);
        }
        let mut parser = Parser { chars, at: 0 };
        let mut terms = Vec::new();
        loop {
            let sign = match parser.peek() {
                Some('+') => {
                    parser.bump();
                    Sign::Plus
                }
                // Le tiret, et le signe moins typographique d'un copier-coller.
                Some('-' | '−' | '–') => {
                    parser.bump();
                    Sign::Minus
                }
                _ if terms.is_empty() => Sign::Plus,
                None => break,
                Some(_) => return Err(parser.unexpected()),
            };
            let kind = parser.operand()?;
            terms.push(Term { sign, kind });
            if terms.len() > MAX_TERMS {
                return Err(DiceError::TooManyTerms);
            }
        }
        let expression = Self { terms };
        match expression.dice_count() {
            0 => Err(DiceError::NoDice),
            count if count > MAX_DICE => Err(DiceError::TooManyDice),
            _ => Ok(expression),
        }
    }

    pub fn terms(&self) -> &[Term] {
        &self.terms
    }

    /// Dés lancés, explosions non comprises.
    pub fn dice_count(&self) -> u32 {
        self.terms
            .iter()
            .map(|term| match term.kind {
                TermKind::Dice(dice) => dice.count,
                TermKind::Constant(_) => 0,
            })
            .fold(0, u32::saturating_add)
    }

    /// Plus petit et plus grand résultats possibles ; aucun s'il y a des dés
    /// explosifs, qui n'ont pas de maximum.
    pub fn bounds(&self) -> Option<(i64, i64)> {
        let (mut min, mut max) = (0_i64, 0_i64);
        for term in &self.terms {
            let (low, high) = match term.kind {
                TermKind::Constant(value) => (i64::from(value), i64::from(value)),
                TermKind::Dice(dice) => {
                    if dice.explode {
                        return None;
                    }
                    let kept =
                        i64::from(dice.keep.map_or(dice.count, |keep| keep.kept(dice.count)));
                    if dice.success.is_some() {
                        (0, kept)
                    } else {
                        (kept, kept * i64::from(dice.sides))
                    }
                }
            };
            match term.sign {
                Sign::Plus => {
                    min += low;
                    max += high;
                }
                Sign::Minus => {
                    min -= high;
                    max -= low;
                }
            }
        }
        Some((min, max))
    }
}

impl FromStr for Expression {
    type Err = DiceError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        Self::parse(input)
    }
}

impl fmt::Display for Expression {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, term) in self.terms.iter().enumerate() {
            if index > 0 || term.sign == Sign::Minus {
                write!(f, "{}", term.sign.symbol())?;
            }
            match term.kind {
                TermKind::Dice(dice) => write!(f, "{dice}")?,
                TermKind::Constant(value) => write!(f, "{value}")?,
            }
        }
        Ok(())
    }
}

/// Lecture caractère par caractère, espaces retirés. Chaque caractère garde
/// sa position dans la saisie (à partir de 1), pour les messages d'erreur.
struct Parser {
    chars: Vec<(usize, char)>,
    at: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).map(|&(_, c)| c)
    }

    fn bump(&mut self) {
        self.at += 1;
    }

    /// Erreur sur le caractère courant (ou la fin de la saisie).
    fn unexpected(&self) -> DiceError {
        match self.chars.get(self.at) {
            Some(&(position, found)) => DiceError::Unexpected { found, position },
            None => DiceError::UnexpectedEnd,
        }
    }

    /// Nombre écrit à partir du caractère courant, s'il y en a un.
    fn number(&mut self) -> Result<Option<u32>, DiceError> {
        let mut value: Option<u32> = None;
        while let Some(digit) = self.peek().and_then(|c| c.to_digit(10)) {
            let next = value.unwrap_or(0) * 10 + digit;
            if next > MAX_CONSTANT {
                return Err(DiceError::NumberTooLarge);
            }
            value = Some(next);
            self.bump();
        }
        Ok(value)
    }

    fn required_number(&mut self) -> Result<u32, DiceError> {
        match self.number()? {
            Some(value) => Ok(value),
            None => Err(self.unexpected()),
        }
    }

    /// Groupe de dés ou nombre.
    fn operand(&mut self) -> Result<TermKind, DiceError> {
        let count = self.number()?;
        if self.peek() != Some('d') {
            return match count {
                Some(value) => Ok(TermKind::Constant(value)),
                None => Err(self.unexpected()),
            };
        }
        self.bump();
        let sides = if self.peek() == Some('%') {
            self.bump();
            100
        } else {
            self.required_number()?
        };
        let count = count.unwrap_or(1);
        if count == 0 {
            return Err(DiceError::ZeroDice);
        }
        if count > MAX_DICE {
            return Err(DiceError::TooManyDice);
        }
        if !(2..=MAX_SIDES).contains(&sides) {
            return Err(DiceError::Sides);
        }
        let mut dice = Dice::plain(count, sides);
        self.rules(&mut dice)?;
        Ok(TermKind::Dice(dice))
    }

    /// Règles écrites à la suite d'un groupe de dés.
    fn rules(&mut self, dice: &mut Dice) -> Result<(), DiceError> {
        loop {
            match self.peek() {
                Some('!') => {
                    if dice.explode {
                        return Err(DiceError::Duplicate);
                    }
                    self.bump();
                    dice.explode = true;
                }
                Some('k') => {
                    self.bump();
                    let lowest = match self.peek() {
                        Some('h') => {
                            self.bump();
                            false
                        }
                        Some('l') => {
                            self.bump();
                            true
                        }
                        _ => false,
                    };
                    let amount = self.number()?.unwrap_or(1);
                    let keep = if lowest {
                        Keep::Lowest(amount)
                    } else {
                        Keep::Highest(amount)
                    };
                    set_keep(dice, keep)?;
                }
                Some('d') => {
                    let here = self.unexpected();
                    self.bump();
                    let highest = match self.peek() {
                        Some('h') => true,
                        Some('l') => false,
                        _ => return Err(here),
                    };
                    self.bump();
                    let amount = self.number()?.unwrap_or(1);
                    let keep = if highest {
                        Keep::DropHighest(amount)
                    } else {
                        Keep::DropLowest(amount)
                    };
                    set_keep(dice, keep)?;
                }
                Some(symbol @ ('>' | '<')) => {
                    self.bump();
                    let or_equal = self.peek() == Some('=');
                    if or_equal {
                        self.bump();
                    }
                    let value = self.required_number()?;
                    let success = match (symbol, or_equal) {
                        ('>', true) => Success::AtLeast(value),
                        ('>', false) => Success::AtLeast(value + 1),
                        (_, true) => Success::AtMost(value),
                        (_, false) => Success::AtMost(value.saturating_sub(1)),
                    };
                    if dice.success.is_some() {
                        return Err(DiceError::Duplicate);
                    }
                    let (Success::AtLeast(target) | Success::AtMost(target)) = success;
                    if !(1..=dice.sides).contains(&target) {
                        return Err(DiceError::Threshold { sides: dice.sides });
                    }
                    dice.success = Some(success);
                }
                _ => return Ok(()),
            }
        }
    }
}

fn set_keep(dice: &mut Dice, keep: Keep) -> Result<(), DiceError> {
    if dice.keep.is_some() {
        return Err(DiceError::Duplicate);
    }
    let asked = keep.amount();
    let possible = match keep {
        // Garder au moins un dé, au plus tous.
        Keep::Highest(_) | Keep::Lowest(_) => (1..=dice.count).contains(&asked),
        // Écarter au moins un dé, et en garder au moins un.
        Keep::DropHighest(_) | Keep::DropLowest(_) => (1..dice.count).contains(&asked),
    };
    if !possible {
        return Err(DiceError::Keep {
            asked,
            count: dice.count,
        });
    }
    dice.keep = Some(keep);
    Ok(())
}

/// Ajoute un dé à `sides` faces à un lancer saisi, pour les boutons de dés :
/// `1d6` devient `2d6`, `1d20+5` devient `1d20+1d6+5`. Une saisie illisible
/// reçoit le dé à sa suite ; un lancer déjà au maximum reste tel quel.
pub fn add_die(input: &str, sides: u32) -> String {
    let input = input.trim();
    if input.is_empty() {
        return format!("1d{sides}");
    }
    let Ok(mut expression) = Expression::parse(input) else {
        return format!("{input}+1d{sides}");
    };
    if expression.dice_count() >= MAX_DICE {
        return expression.to_string();
    }
    for term in &mut expression.terms {
        if term.sign == Sign::Plus
            && let TermKind::Dice(dice) = &mut term.kind
            && dice.sides == sides
            && dice.is_plain()
        {
            dice.count += 1;
            return expression.to_string();
        }
    }
    if expression.terms.len() >= MAX_TERMS {
        return expression.to_string();
    }
    // Les dés avant les nombres : `1d20+1d6+5` plutôt que `1d20+5+1d6`.
    let position = expression
        .terms
        .iter()
        .rposition(|term| matches!(term.kind, TermKind::Dice(_)))
        .map_or(0, |index| index + 1);
    expression.terms.insert(
        position,
        Term {
            sign: Sign::Plus,
            kind: TermKind::Dice(Dice::plain(1, sides)),
        },
    );
    expression.to_string()
}

/// Avantage (`keep_highest`) ou désavantage : le d20 du lancer saisi devient
/// `2d20kh1` (ou `2d20kl1`), modificateurs gardés ; `1d20+5` devient
/// `2d20kh1+5`. Sans d20, il est ajouté en tête ; une saisie vide ou
/// illisible est remplacée.
pub fn advantage(input: &str, keep_highest: bool) -> String {
    let keep = if keep_highest {
        Keep::Highest(1)
    } else {
        Keep::Lowest(1)
    };
    let mut wanted = Dice::plain(2, 20);
    wanted.keep = Some(keep);
    let Ok(mut expression) = Expression::parse(input) else {
        return wanted.to_string();
    };
    let is_d20 = |dice: &Dice| {
        dice.sides == 20
            && !dice.explode
            && dice.success.is_none()
            && match dice.keep {
                None => dice.count == 1,
                Some(Keep::Highest(1) | Keep::Lowest(1)) => dice.count == 2,
                Some(_) => false,
            }
    };
    for term in &mut expression.terms {
        if term.sign == Sign::Plus
            && let TermKind::Dice(dice) = &mut term.kind
            && is_d20(dice)
        {
            *dice = wanted;
            return expression.to_string();
        }
    }
    if expression.terms.len() < MAX_TERMS && expression.dice_count() + 2 <= MAX_DICE {
        expression.terms.insert(
            0,
            Term {
                sign: Sign::Plus,
                kind: TermKind::Dice(wanted),
            },
        );
    }
    expression.to_string()
}

/// Ajoute `delta` au modificateur d'un lancer saisi (son dernier nombre) :
/// `1d20` et +1 donnent `1d20+1`, `1d20+1` et -1 donnent `1d20`. Une saisie
/// illisible reste telle quelle.
pub fn add_modifier(input: &str, delta: i64) -> String {
    let Ok(mut expression) = Expression::parse(input) else {
        return input.to_owned();
    };
    let last = expression
        .terms
        .iter()
        .rposition(|term| matches!(term.kind, TermKind::Constant(_)));
    let current = last.map_or(0, |index| {
        let term = expression.terms[index];
        match term.kind {
            TermKind::Constant(value) => term.sign.apply(i64::from(value)),
            TermKind::Dice(_) => 0,
        }
    });
    let wanted = (current + delta).clamp(-i64::from(MAX_CONSTANT), i64::from(MAX_CONSTANT));
    let term = Term {
        sign: if wanted < 0 { Sign::Minus } else { Sign::Plus },
        kind: TermKind::Constant(u32::try_from(wanted.unsigned_abs()).unwrap_or(MAX_CONSTANT)),
    };
    match (last, wanted) {
        (Some(index), 0) => {
            expression.terms.remove(index);
        }
        (Some(index), _) => expression.terms[index] = term,
        (None, 0) => {}
        (None, _) if expression.terms.len() < MAX_TERMS => expression.terms.push(term),
        (None, _) => {}
    }
    expression.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canonical(input: &str) -> String {
        Expression::parse(input)
            .unwrap_or_else(|error| panic!("{input} : {error}"))
            .to_string()
    }

    #[test]
    fn rolls_are_written_in_a_canonical_form() {
        for (input, expected) in [
            ("1d20+5", "1d20+5"),
            ("d20", "1d20"),
            (" 2 D 6 + 3 ", "2d6+3"),
            ("1D100", "1d100"),
            ("d%", "1d100"),
            ("3d8+5", "3d8+5"),
            ("2d20kh", "2d20kh1"),
            ("2d20k1", "2d20kh1"),
            ("2d20kl1", "2d20kl1"),
            ("4d6dl1", "4d6dl1"),
            ("4d6dh", "4d6dh1"),
            ("3d6!", "3d6!"),
            ("3d6!kh2", "3d6!kh2"),
            ("5d10>=8", "5d10>=8"),
            ("5d10>7", "5d10>=8"),
            ("3d6<4", "3d6<=3"),
            ("-1d4+2", "-1d4+2"),
            ("1d20−2", "1d20-2"),
            ("1d6+1d8-2", "1d6+1d8-2"),
        ] {
            assert_eq!(canonical(input), expected, "{input}");
        }
    }

    #[test]
    fn unreadable_rolls_are_explained() {
        let long = "1d6+".repeat(30);
        let many = vec!["1"; MAX_TERMS].join("+") + "+1d6";
        for (input, expected) in [
            ("", DiceError::Empty),
            ("   ", DiceError::Empty),
            (
                "abc",
                DiceError::Unexpected {
                    found: 'a',
                    position: 1,
                },
            ),
            ("1d", DiceError::UnexpectedEnd),
            ("1d20+", DiceError::UnexpectedEnd),
            (
                "1d20 5",
                DiceError::Unexpected {
                    found: '5',
                    position: 6,
                },
            ),
            (
                "2d6d6",
                DiceError::Unexpected {
                    found: 'd',
                    position: 4,
                },
            ),
            ("1d1", DiceError::Sides),
            ("1d1001", DiceError::Sides),
            ("0d6", DiceError::ZeroDice),
            ("5", DiceError::NoDice),
            ("201d6", DiceError::TooManyDice),
            ("100d6+101d6", DiceError::TooManyDice),
            ("999999", DiceError::NumberTooLarge),
            ("2d20kh3", DiceError::Keep { asked: 3, count: 2 }),
            ("2d20kh0", DiceError::Keep { asked: 0, count: 2 }),
            ("2d20dl2", DiceError::Keep { asked: 2, count: 2 }),
            ("1d6>=7", DiceError::Threshold { sides: 6 }),
            ("1d6<1", DiceError::Threshold { sides: 6 }),
            ("1d6!!", DiceError::Duplicate),
            ("2d6kh1kl1", DiceError::Duplicate),
            ("2d6>=3<=4", DiceError::Duplicate),
            (long.as_str(), DiceError::TooLong),
            (many.as_str(), DiceError::TooManyTerms),
        ] {
            assert_eq!(Expression::parse(input), Err(expected), "{input}");
        }
    }

    #[test]
    fn bounds_cover_every_possible_result() {
        let bounds = |input: &str| Expression::parse(input).unwrap().bounds();
        assert_eq!(bounds("3d8+5"), Some((8, 29)));
        assert_eq!(bounds("2d20kh1"), Some((1, 20)));
        assert_eq!(bounds("4d6dl1"), Some((3, 18)));
        assert_eq!(bounds("1d20-1d4"), Some((-3, 19)));
        assert_eq!(bounds("5d10>=8"), Some((0, 5)));
        assert_eq!(bounds("3d6!"), None);
    }

    #[test]
    fn dice_buttons_build_a_roll() {
        assert_eq!(add_die("", 6), "1d6");
        assert_eq!(add_die("1d6", 6), "2d6");
        assert_eq!(add_die("1d20+5", 6), "1d20+1d6+5");
        assert_eq!(add_die("2d20kh1", 20), "2d20kh1+1d20");
        assert_eq!(add_die("1d20-1d6", 6), "1d20-1d6+1d6");
        assert_eq!(add_die("abc", 6), "abc+1d6");
        assert_eq!(add_die("200d6", 6), "200d6");

        assert_eq!(add_modifier("1d20", 1), "1d20+1");
        assert_eq!(add_modifier("1d20+1", -1), "1d20");
        assert_eq!(add_modifier("1d20+2", -5), "1d20-3");
        assert_eq!(add_modifier("1d20+5+1d6", 1), "1d20+6+1d6");
        assert_eq!(add_modifier("x", 1), "x");

        assert_eq!(advantage("", true), "2d20kh1");
        assert_eq!(advantage("1d20+5", true), "2d20kh1+5");
        assert_eq!(advantage("2d20kh1+5", false), "2d20kl1+5");
        assert_eq!(advantage("1d6", true), "2d20kh1+1d6");
        assert_eq!(advantage("x", false), "2d20kl1");
    }
}
