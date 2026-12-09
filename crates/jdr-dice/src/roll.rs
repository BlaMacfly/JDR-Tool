//! Tirages.

use serde::{Deserialize, Serialize};

use crate::MAX_EXPLOSIONS;
use crate::expression::{Dice, Expression, Keep, Sign, TermKind};

/// Source d'aléa d'un tirage : rend un résultat entre 1 et `sides`. Un
/// résultat hors de ces bornes y est ramené.
pub trait DieSource {
    fn roll(&mut self, sides: u32) -> u32;
}

impl<F: FnMut(u32) -> u32> DieSource for F {
    fn roll(&mut self, sides: u32) -> u32 {
        self(sides)
    }
}

/// Un dé lancé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Die {
    pub value: u32,
    /// Compté dans le résultat, c'est-à-dire pas écarté par une règle
    /// « garder » ou « écarter ».
    pub kept: bool,
    /// Lancé en plus, parce qu'un dé explosif a fait son maximum.
    #[serde(default)]
    pub extra: bool,
    /// Réussite ou échec, quand le groupe compte ses réussites.
    #[serde(default)]
    pub success: Option<bool>,
}

/// Contenu d'un terme tiré.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum RolledKind {
    Dice { dice: Dice, results: Vec<Die> },
    Constant { value: u32 },
}

/// Terme tiré.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RolledTerm {
    pub sign: Sign,
    pub kind: RolledKind,
    /// Ce que le terme apporte au total, signe compris.
    pub value: i64,
}

/// Résultat détaillé d'un lancer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Roll {
    /// Le lancer, sous sa forme canonique (`1d20+5`).
    pub expression: String,
    pub terms: Vec<RolledTerm>,
    pub total: i64,
}

impl Expression {
    /// Lance les dés.
    pub fn roll(&self, source: &mut impl DieSource) -> Roll {
        let mut terms = Vec::with_capacity(self.terms.len());
        let mut total = 0_i64;
        for term in &self.terms {
            let (kind, magnitude) = match term.kind {
                TermKind::Constant(value) => (RolledKind::Constant { value }, i64::from(value)),
                TermKind::Dice(dice) => {
                    let results = roll_dice(dice, source);
                    let magnitude = score(dice, &results);
                    (RolledKind::Dice { dice, results }, magnitude)
                }
            };
            let value = term.sign.apply(magnitude);
            total += value;
            terms.push(RolledTerm {
                sign: term.sign,
                kind,
                value,
            });
        }
        Roll {
            expression: self.to_string(),
            terms,
            total,
        }
    }
}

fn draw(source: &mut impl DieSource, sides: u32) -> Die {
    Die {
        value: source.roll(sides).clamp(1, sides),
        kept: true,
        extra: false,
        success: None,
    }
}

fn roll_dice(dice: Dice, source: &mut impl DieSource) -> Vec<Die> {
    let mut results: Vec<Die> = (0..dice.count).map(|_| draw(source, dice.sides)).collect();

    // Chaque maximum, y compris celui d'un dé ajouté, fait lancer un dé de
    // plus ; le nombre de dés ajoutés est borné.
    if dice.explode {
        let mut explosions = 0;
        let mut index = 0;
        while index < results.len() && explosions < MAX_EXPLOSIONS {
            if results[index].value == dice.sides {
                results.push(Die {
                    extra: true,
                    ..draw(source, dice.sides)
                });
                explosions += 1;
            }
            index += 1;
        }
    }

    if let Some(keep) = dice.keep {
        // Du meilleur au plus faible ; à égalité, le premier lancé d'abord.
        let mut order: Vec<usize> = (0..results.len()).collect();
        order.sort_by(|&a, &b| {
            results[b]
                .value
                .cmp(&results[a].value)
                .then_with(|| a.cmp(&b))
        });
        let pool = u32::try_from(results.len()).unwrap_or(u32::MAX);
        let kept = usize::try_from(keep.kept(pool)).unwrap_or(usize::MAX);
        let chosen = match keep {
            Keep::Highest(_) | Keep::DropLowest(_) => &order[..kept],
            Keep::Lowest(_) | Keep::DropHighest(_) => &order[order.len() - kept..],
        };
        for die in &mut results {
            die.kept = false;
        }
        for &index in chosen {
            results[index].kept = true;
        }
    }

    if let Some(success) = dice.success {
        for die in results.iter_mut().filter(|die| die.kept) {
            die.success = Some(success.is_met(die.value));
        }
    }
    results
}

/// Valeur d'un groupe : somme des dés gardés, ou nombre de réussites.
fn score(dice: Dice, results: &[Die]) -> i64 {
    if dice.success.is_some() {
        let successes = results
            .iter()
            .filter(|die| die.success == Some(true))
            .count();
        i64::try_from(successes).unwrap_or(i64::MAX)
    } else {
        results
            .iter()
            .filter(|die| die.kept)
            .map(|die| i64::from(die.value))
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Résultats connus d'avance, dans l'ordre des lancers.
    fn scripted(values: &[u32]) -> impl FnMut(u32) -> u32 + '_ {
        let mut values = values.iter();
        move |_| *values.next().expect("plus de dés lancés que prévu")
    }

    fn roll(input: &str, values: &[u32]) -> Roll {
        Expression::parse(input)
            .unwrap()
            .roll(&mut scripted(values))
    }

    fn dice(roll: &Roll, term: usize) -> Vec<(u32, bool)> {
        match &roll.terms[term].kind {
            RolledKind::Dice { results, .. } => results.iter().map(|d| (d.value, d.kept)).collect(),
            RolledKind::Constant { .. } => panic!("le terme {term} n'est pas un groupe de dés"),
        }
    }

    #[test]
    fn dice_and_modifiers_add_up() {
        let result = roll("3d8+5", &[2, 8, 4]);
        assert_eq!(result.total, 19);
        assert_eq!(result.expression, "3d8+5");
        assert_eq!(result.terms[0].value, 14);
        assert_eq!(result.terms[1].value, 5);

        let result = roll("1d20-1d4", &[10, 3]);
        assert_eq!(result.total, 7);
        assert_eq!(result.terms[1].value, -3);
    }

    #[test]
    fn keeping_and_dropping_choose_the_right_dice() {
        let advantage = roll("2d20kh1", &[7, 15]);
        assert_eq!(advantage.total, 15);
        assert_eq!(dice(&advantage, 0), [(7, false), (15, true)]);

        assert_eq!(roll("2d20kl1", &[7, 15]).total, 7);

        let stats = roll("4d6dl1", &[3, 1, 6, 4]);
        assert_eq!(stats.total, 13);
        assert_eq!(
            dice(&stats, 0),
            [(3, true), (1, false), (6, true), (4, true)]
        );

        assert_eq!(roll("4d6dh1", &[3, 1, 6, 4]).total, 8);

        // À égalité, le premier dé lancé est gardé.
        assert_eq!(dice(&roll("2d20kh1", &[9, 9]), 0), [(9, true), (9, false)]);
    }

    #[test]
    fn exploding_dice_roll_again_on_their_maximum() {
        let result = roll("2d6!", &[6, 3, 6, 2]);
        assert_eq!(result.total, 17);
        let RolledKind::Dice { results, .. } = &result.terms[0].kind else {
            unreachable!()
        };
        let extra: Vec<bool> = results.iter().map(|d| d.extra).collect();
        assert_eq!(extra, [false, false, true, true]);

        // Toujours le maximum : le nombre de dés ajoutés reste borné.
        let endless = Expression::parse("1d2!").unwrap().roll(&mut |sides| sides);
        let RolledKind::Dice { results, .. } = &endless.terms[0].kind else {
            unreachable!()
        };
        assert_eq!(results.len(), 1 + MAX_EXPLOSIONS as usize);
    }

    #[test]
    fn success_thresholds_count_dice() {
        let result = roll("5d10>=8", &[8, 3, 10, 7, 8]);
        assert_eq!(result.total, 3);
        let RolledKind::Dice { results, .. } = &result.terms[0].kind else {
            unreachable!()
        };
        let successes: Vec<Option<bool>> = results.iter().map(|d| d.success).collect();
        assert_eq!(
            successes,
            [Some(true), Some(false), Some(true), Some(false), Some(true)]
        );

        // Seuls les dés gardés comptent.
        assert_eq!(roll("3d6kh2<=2", &[1, 2, 6]).total, 1);
    }

    #[test]
    fn out_of_range_sources_are_clamped() {
        let low = Expression::parse("1d6").unwrap().roll(&mut |_| 0);
        assert_eq!(low.total, 1);
        let high = Expression::parse("1d6").unwrap().roll(&mut |_| 50);
        assert_eq!(high.total, 6);
    }

    #[test]
    fn rolls_survive_storage() {
        let result = roll("2d20kh1!+3", &[20, 4, 11]);
        let json = serde_json::to_string(&result).unwrap();
        let back: Roll = serde_json::from_str(&json).unwrap();
        assert_eq!(back, result);
        assert_eq!(result.total, 23);
    }
}
