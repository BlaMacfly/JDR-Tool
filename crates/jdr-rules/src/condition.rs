//! Conditions déclaratives : un arbre de tests combinés par « et », « ou »
//! et « non ».

use serde::{Deserialize, Serialize};

/// Profondeur maximale d'une condition (groupes imbriqués).
pub const CONDITION_DEPTH_MAX: usize = 5;
/// Tests au plus dans une condition.
pub const CONDITION_TESTS_MAX: usize = 30;
/// Niveau maximal qu'un test peut demander.
pub const LEVEL_MAX: u32 = 10_000;
/// Expérience maximale qu'un test peut demander.
pub const EXPERIENCE_MAX: u64 = 1_000_000_000_000;
/// Bornes d'une valeur interne demandée (en valeur absolue).
pub const VALUE_MAX: i32 = 1_000_000;

/// Une condition. `R` désigne les choses du jeu : statistiques, rangs,
/// compétences, écoles, objets, états.
///
/// Les tests de rang (`Stat`, `Ability`, `School`) demandent **au moins** ce
/// rang, dans l'échelle de la statistique, de la compétence ou de l'école.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Condition<R> {
    /// Toutes les conditions.
    All { conditions: Vec<Condition<R>> },
    /// Au moins une des conditions.
    Any { conditions: Vec<Condition<R>> },
    /// Le contraire de la condition.
    Not { condition: Box<Condition<R>> },
    /// Rang d'une statistique, au moins `rank`.
    Stat { stat: R, rank: R },
    /// Valeur interne d'une statistique (système hybride), au moins `value`.
    StatValue { stat: R, value: i32 },
    /// Possède la compétence ou capacité ; avec `rank`, au moins cette
    /// maîtrise.
    Ability {
        ability: R,
        #[serde(default)]
        rank: Option<R>,
    },
    /// Pratique l'école de magie ; avec `rank`, au moins cette maîtrise.
    School {
        school: R,
        #[serde(default)]
        rank: Option<R>,
    },
    /// Niveau au moins `level`.
    Level { level: u32 },
    /// Expérience au moins `experience`.
    Experience { experience: u64 },
    /// A l'objet dans son inventaire ; avec `equipped`, équipé.
    Item {
        item: R,
        #[serde(default)]
        equipped: bool,
    },
    /// Est sous l'effet de l'état (`present`), ou ne l'est pas.
    State {
        state: R,
        #[serde(default = "yes")]
        present: bool,
    },
}

const fn yes() -> bool {
    true
}

/// Condition mal formée. Les messages s'adressent au MJ qui l'a saisie.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConditionError {
    #[error("Un groupe « toutes » ou « au moins une » doit contenir au moins une condition.")]
    EmptyGroup,
    #[error("{CONDITION_DEPTH_MAX} niveaux de groupes au plus.")]
    TooDeep,
    #[error("{CONDITION_TESTS_MAX} tests au plus dans une condition.")]
    TooManyTests,
    #[error("Un niveau demandé va de 0 à {LEVEL_MAX}.")]
    Level,
    #[error("L'expérience demandée va de 0 à {EXPERIENCE_MAX}.")]
    Experience,
    #[error("Une valeur interne demandée va de −{VALUE_MAX} à {VALUE_MAX}.")]
    Value,
}

/// Ce que vaut chaque test pour un personnage donné : fourni par l'appelant,
/// qui connaît le personnage et le catalogue de la campagne.
pub trait Facts<R> {
    /// Le test `leaf` (jamais un groupe ni un « non ») est-il rempli ? Un
    /// test qui désigne une chose disparue ne l'est pas.
    fn holds(&self, leaf: &Condition<R>) -> bool;
}

impl<R, F: Fn(&Condition<R>) -> bool> Facts<R> for F {
    fn holds(&self, leaf: &Condition<R>) -> bool {
        self(leaf)
    }
}

/// Résultat d'une évaluation : remplie ou non, et ce qui a manqué.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict<'a, R> {
    pub met: bool,
    /// Les plus petites parties de la condition qui ont manqué : les tests
    /// d'un groupe « toutes », un groupe « au moins une » entier, un « non »
    /// entier. Vide si la condition est remplie.
    pub failed: Vec<&'a Condition<R>>,
}

impl<R> Condition<R> {
    /// Un test, pas un groupe ni un « non ».
    pub fn is_test(&self) -> bool {
        !matches!(self, Self::All { .. } | Self::Any { .. } | Self::Not { .. })
    }

    /// Vérifie la forme de la condition : groupes non vides, profondeur et
    /// nombre de tests bornés, nombres dans leurs bornes. Les références ne
    /// sont pas vérifiées ici (l'appelant sait ce qui existe).
    pub fn check(&self) -> Result<(), ConditionError> {
        let mut tests = 0;
        self.check_at(1, &mut tests)
    }

    fn check_at(&self, depth: usize, tests: &mut usize) -> Result<(), ConditionError> {
        if depth > CONDITION_DEPTH_MAX {
            return Err(ConditionError::TooDeep);
        }
        match self {
            Self::All { conditions } | Self::Any { conditions } => {
                if conditions.is_empty() {
                    return Err(ConditionError::EmptyGroup);
                }
                conditions
                    .iter()
                    .try_for_each(|c| c.check_at(depth + 1, tests))
            }
            Self::Not { condition } => condition.check_at(depth + 1, tests),
            leaf => {
                *tests += 1;
                if *tests > CONDITION_TESTS_MAX {
                    return Err(ConditionError::TooManyTests);
                }
                match leaf {
                    Self::Level { level } if *level > LEVEL_MAX => Err(ConditionError::Level),
                    Self::Experience { experience } if *experience > EXPERIENCE_MAX => {
                        Err(ConditionError::Experience)
                    }
                    Self::StatValue { value, .. } if value.unsigned_abs() > VALUE_MAX as u32 => {
                        Err(ConditionError::Value)
                    }
                    _ => Ok(()),
                }
            }
        }
    }

    /// Évalue la condition. Une condition se lit toujours en entier, en un
    /// temps borné par sa taille.
    pub fn evaluate<'a>(&'a self, facts: &impl Facts<R>) -> Verdict<'a, R> {
        let mut failed = Vec::new();
        let met = self.collect(facts, &mut failed);
        if met {
            failed.clear();
        }
        Verdict { met, failed }
    }

    fn collect<'a>(&'a self, facts: &impl Facts<R>, failed: &mut Vec<&'a Self>) -> bool {
        match self {
            Self::All { conditions } => {
                let mut met = true;
                for condition in conditions {
                    met &= condition.collect(facts, failed);
                }
                met
            }
            Self::Any { conditions } => {
                let met = conditions.iter().any(|c| c.collect(facts, &mut Vec::new()));
                if !met {
                    failed.push(self);
                }
                met
            }
            Self::Not { condition } => {
                let met = !condition.collect(facts, &mut Vec::new());
                if !met {
                    failed.push(self);
                }
                met
            }
            leaf => {
                let met = facts.holds(leaf);
                if !met {
                    failed.push(self);
                }
                met
            }
        }
    }

    /// Tous les tests de la condition, dans l'ordre.
    pub fn tests(&self) -> Vec<&Self> {
        let mut tests = Vec::new();
        self.gather(&mut tests);
        tests
    }

    fn gather<'a>(&'a self, tests: &mut Vec<&'a Self>) {
        match self {
            Self::All { conditions } | Self::Any { conditions } => {
                conditions.iter().for_each(|c| c.gather(tests));
            }
            Self::Not { condition } => condition.gather(tests),
            leaf => tests.push(leaf),
        }
    }

    /// La même condition, chaque test converti par `test` (d'identifiants en
    /// places, ou l'inverse). La première erreur arrête la conversion.
    pub fn try_map<S, E>(
        &self,
        test: &mut impl FnMut(&Self) -> Result<Condition<S>, E>,
    ) -> Result<Condition<S>, E> {
        Ok(match self {
            Self::All { conditions } => Condition::All {
                conditions: conditions
                    .iter()
                    .map(|c| c.try_map(test))
                    .collect::<Result<_, _>>()?,
            },
            Self::Any { conditions } => Condition::Any {
                conditions: conditions
                    .iter()
                    .map(|c| c.try_map(test))
                    .collect::<Result<_, _>>()?,
            },
            Self::Not { condition } => Condition::Not {
                condition: Box::new(condition.try_map(test)?),
            },
            leaf => test(leaf)?,
        })
    }

    /// La condition sans les tests que `keep` refuse (choses supprimées, par
    /// exemple) ; les groupes vidés disparaissent. `None` s'il ne reste rien.
    pub fn retain(self, keep: &mut impl FnMut(&Self) -> bool) -> Option<Self> {
        match self {
            Self::All { conditions } => {
                let conditions: Vec<_> = conditions
                    .into_iter()
                    .filter_map(|c| c.retain(keep))
                    .collect();
                (!conditions.is_empty()).then_some(Self::All { conditions })
            }
            Self::Any { conditions } => {
                let conditions: Vec<_> = conditions
                    .into_iter()
                    .filter_map(|c| c.retain(keep))
                    .collect();
                (!conditions.is_empty()).then_some(Self::Any { conditions })
            }
            Self::Not { condition } => condition.retain(keep).map(|condition| Self::Not {
                condition: Box::new(condition),
            }),
            leaf => keep(&leaf).then_some(leaf),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type C = Condition<&'static str>;

    fn stat(name: &'static str) -> C {
        C::Stat {
            stat: name,
            rank: "expert",
        }
    }

    /// Le personnage d'essai : Force experte, niveau 4, empoisonné.
    fn facts(leaf: &C) -> bool {
        match leaf {
            C::Stat { stat, .. } => *stat == "force",
            C::Level { level } => *level <= 4,
            C::State { state, present } => (*state == "poison") == *present,
            _ => false,
        }
    }

    #[test]
    fn groups_combine_tests_and_report_what_failed() {
        let rule = C::All {
            conditions: vec![
                stat("force"),
                C::Level { level: 5 },
                C::Any {
                    conditions: vec![stat("sagesse"), C::Level { level: 9 }],
                },
                C::Not {
                    condition: Box::new(C::State {
                        state: "poison",
                        present: true,
                    }),
                },
            ],
        };
        let verdict = rule.evaluate(&facts);
        assert!(!verdict.met);
        assert_eq!(
            verdict.failed.len(),
            3,
            "niveau, le groupe « ou », le « non »"
        );
        assert_eq!(verdict.failed[0], &C::Level { level: 5 });
        assert!(matches!(verdict.failed[1], C::Any { .. }));
        assert!(matches!(verdict.failed[2], C::Not { .. }));

        let easy = C::Any {
            conditions: vec![stat("sagesse"), C::Level { level: 3 }],
        };
        let verdict = easy.evaluate(&facts);
        assert!(verdict.met);
        assert!(verdict.failed.is_empty());
    }

    #[test]
    fn the_shape_is_checked() {
        assert_eq!(
            C::All { conditions: vec![] }.check(),
            Err(ConditionError::EmptyGroup)
        );
        let mut deep = C::Level { level: 1 };
        for _ in 0..CONDITION_DEPTH_MAX {
            deep = C::Not {
                condition: Box::new(deep),
            };
        }
        assert_eq!(deep.check(), Err(ConditionError::TooDeep));
        let many = C::All {
            conditions: vec![C::Level { level: 1 }; CONDITION_TESTS_MAX + 1],
        };
        assert_eq!(many.check(), Err(ConditionError::TooManyTests));
        assert_eq!(
            C::Level {
                level: LEVEL_MAX + 1
            }
            .check(),
            Err(ConditionError::Level)
        );
        assert_eq!(
            C::StatValue {
                stat: "force",
                value: -VALUE_MAX - 1
            }
            .check(),
            Err(ConditionError::Value)
        );
        assert!(
            C::All {
                conditions: vec![C::Level { level: 1 }; CONDITION_TESTS_MAX]
            }
            .check()
            .is_ok()
        );
    }

    #[test]
    fn references_are_converted_and_pruned() {
        let rule = C::All {
            conditions: vec![
                stat("force"),
                C::Any {
                    conditions: vec![stat("ancienne")],
                },
            ],
        };
        let mut to_places = |leaf: &C| match leaf {
            C::Stat { stat: "force", .. } => Ok(Condition::Stat { stat: 0, rank: 7 }),
            _ => Err("inconnue"),
        };
        assert_eq!(rule.try_map(&mut to_places), Err("inconnue"));
        let known = C::Not {
            condition: Box::new(stat("force")),
        };
        assert_eq!(
            known.try_map(&mut to_places),
            Ok(Condition::<usize>::Not {
                condition: Box::new(Condition::Stat { stat: 0, rank: 7 })
            })
        );

        let pruned = rule
            .clone()
            .retain(&mut |leaf| {
                !matches!(
                    leaf,
                    C::Stat {
                        stat: "ancienne",
                        ..
                    }
                )
            })
            .unwrap();
        assert_eq!(
            pruned,
            C::All {
                conditions: vec![stat("force")]
            }
        );
        assert_eq!(rule.tests().len(), 2);
        assert!(stat("x").retain(&mut |_| false).is_none());
    }

    #[test]
    fn json_is_readable() {
        let rule: Condition<String> = serde_json::from_str(
            r#"{"type":"all","conditions":[{"type":"state","state":"poison"},{"type":"item","item":"amulette"}]}"#,
        )
        .unwrap();
        assert_eq!(
            rule,
            Condition::All {
                conditions: vec![
                    Condition::State {
                        state: "poison".into(),
                        present: true
                    },
                    Condition::Item {
                        item: "amulette".into(),
                        equipped: false
                    },
                ]
            }
        );
    }
}
