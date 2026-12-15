//! Les règles personnalisées d'une campagne : conditions et formules du
//! moteur `jdr-rules`, appliquées à ses statistiques, compétences, écoles de
//! magie, objets et états.
//!
//! Une règle désigne les choses par leur identifiant : renommer une
//! statistique ne casse rien. Une chose supprimée depuis rend le test qui la
//! désigne impossible à remplir ; sa description le signale.

use uuid::Uuid;

pub use jdr_rules::{
    CONDITION_DEPTH_MAX, CONDITION_TESTS_MAX, Condition, FORMAT_VERSION, FORMULA_MAX_CHARS,
    Formula, FormulaError, FormulaSign, FormulaTerm, LEVEL_MAX, Reference, Stored, TooNew, Verdict,
    parse_formula,
};

use crate::abilities::{AbilityDefinition, CharacterAbility};
use crate::inventory::{ItemDefinition, StatBonus};
use crate::magic::{CharacterSchool, MagicSchool};
use crate::states::StateDefinition;
use crate::stats::{CharacterStat, Rank, RankScale, StatDefinition, StatSheet};
use crate::validation::collapse_spaces;
use crate::{AbilityId, ItemId, RankScaleId, SchoolId, StatId, StateId};

/// Une condition telle que la campagne la garde.
pub type RuleCondition = Condition<Uuid>;
/// Une formule telle que la campagne la garde.
pub type RuleFormula = Formula<Uuid>;

/// Ce que les règles d'une campagne peuvent désigner.
#[derive(Debug, Clone, Copy)]
pub struct RuleCatalog<'a> {
    pub sheet: &'a StatSheet,
    pub abilities: &'a [AbilityDefinition],
    pub schools: &'a [MagicSchool],
    pub items: &'a [ItemDefinition],
    pub states: &'a [StateDefinition],
}

const GONE: &str = "(supprimé)";

impl<'a> RuleCatalog<'a> {
    fn stat(&self, id: Uuid) -> Option<&'a StatDefinition> {
        self.sheet.stat(StatId::from_uuid(id))
    }

    fn ability(&self, id: Uuid) -> Option<&'a AbilityDefinition> {
        let id = AbilityId::from_uuid(id);
        self.abilities.iter().find(|a| a.id == id)
    }

    fn school(&self, id: Uuid) -> Option<&'a MagicSchool> {
        let id = SchoolId::from_uuid(id);
        self.schools.iter().find(|s| s.id == id)
    }

    fn item(&self, id: Uuid) -> Option<&'a ItemDefinition> {
        let id = ItemId::from_uuid(id);
        self.items.iter().find(|i| i.id == id)
    }

    fn state(&self, id: Uuid) -> Option<&'a StateDefinition> {
        let id = StateId::from_uuid(id);
        self.states.iter().find(|s| s.id == id)
    }

    fn scale(&self, id: Option<RankScaleId>) -> Option<&'a RankScale> {
        id.and_then(|id| self.sheet.scale(id))
    }

    /// Le rang `rank` de l'échelle `scale`, et sa place.
    fn rank_in(&self, scale: Option<RankScaleId>, rank: Uuid) -> Option<(usize, &'a Rank)> {
        self.scale(scale)?.rank(crate::RankId::from_uuid(rank))
    }

    /// Vérifie une condition saisie : sa forme, et que tout ce qu'elle
    /// désigne existe dans la campagne, chaque rang dans la bonne échelle.
    pub fn check_condition(&self, condition: &RuleCondition) -> Result<(), String> {
        condition.check().map_err(|e| e.to_string())?;
        for test in condition.tests() {
            match test {
                Condition::Stat { stat, rank } => {
                    let stat = self
                        .stat(*stat)
                        .ok_or("Une statistique de la condition n'existe plus.")?;
                    if self.rank_in(Some(stat.scale), *rank).is_none() {
                        return Err(format!(
                            "Ce rang n'appartient pas à l'échelle de « {} ».",
                            stat.name
                        ));
                    }
                }
                Condition::StatValue { stat, .. } => {
                    self.stat(*stat)
                        .ok_or("Une statistique de la condition n'existe plus.")?;
                }
                Condition::Ability { ability, rank } => {
                    let ability = self
                        .ability(*ability)
                        .ok_or("Une compétence de la condition n'existe plus.")?;
                    if let Some(rank) = rank
                        && self.rank_in(ability.scale, *rank).is_none()
                    {
                        return Err(format!(
                            "Ce rang n'appartient pas à l'échelle de maîtrise de « {} ».",
                            ability.name
                        ));
                    }
                }
                Condition::School { school, rank } => {
                    let school = self
                        .school(*school)
                        .ok_or("Une école de magie de la condition n'existe plus.")?;
                    if let Some(rank) = rank
                        && self.rank_in(school.scale, *rank).is_none()
                    {
                        return Err(format!(
                            "Ce rang n'appartient pas à l'échelle de maîtrise de « {} ».",
                            school.name
                        ));
                    }
                }
                Condition::Item { item, .. } => {
                    self.item(*item)
                        .ok_or("Un objet de la condition n'existe plus.")?;
                }
                Condition::State { state, .. } => {
                    self.state(*state)
                        .ok_or("Un état de la condition n'existe plus.")?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn rank_name(&self, scale: Option<RankScaleId>, rank: Uuid) -> String {
        self.rank_in(scale, rank)
            .map_or_else(|| GONE.to_owned(), |(_, r)| r.name.clone())
    }

    /// La condition en français : « Force : Expert ou mieux et niveau 5 ou
    /// plus ».
    pub fn describe(&self, condition: &RuleCondition) -> String {
        self.describe_at(condition, false)
    }

    fn describe_at(&self, condition: &RuleCondition, nested: bool) -> String {
        let group = |conditions: &[RuleCondition], word: &str| {
            let parts: Vec<String> = conditions
                .iter()
                .map(|c| self.describe_at(c, true))
                .collect();
            let text = parts.join(word);
            if nested && parts.len() > 1 {
                format!("({text})")
            } else {
                text
            }
        };
        match condition {
            Condition::All { conditions } => group(conditions, " et "),
            Condition::Any { conditions } => group(conditions, " ou "),
            Condition::Not { condition } => {
                format!("pas : {}", self.describe_at(condition, true))
            }
            Condition::Stat { stat, rank } => match self.stat(*stat) {
                Some(s) => format!(
                    "{} : {} ou mieux",
                    s.name,
                    self.rank_name(Some(s.scale), *rank)
                ),
                None => format!("statistique {GONE}"),
            },
            Condition::StatValue { stat, value } => format!(
                "{} (valeur interne) : {value} ou plus",
                self.stat(*stat).map_or(GONE, |s| s.name.as_str())
            ),
            Condition::Ability { ability, rank } => match (self.ability(*ability), rank) {
                (Some(a), Some(rank)) => {
                    format!("{} : {} ou mieux", a.name, self.rank_name(a.scale, *rank))
                }
                (Some(a), None) => format!("possède « {} »", a.name),
                (None, _) => format!("compétence {GONE}"),
            },
            Condition::School { school, rank } => match (self.school(*school), rank) {
                (Some(s), Some(rank)) => {
                    format!("{} : {} ou mieux", s.name, self.rank_name(s.scale, *rank))
                }
                (Some(s), None) => format!("pratique « {} »", s.name),
                (None, _) => format!("école de magie {GONE}"),
            },
            Condition::Level { level } => format!("niveau {level} ou plus"),
            Condition::Experience { experience } => format!("expérience {experience} ou plus"),
            Condition::Item { item, equipped } => {
                let name = self.item(*item).map_or(GONE, |i| i.name.as_str());
                if *equipped {
                    format!("porte « {name} » (équipé)")
                } else {
                    format!("possède « {name} »")
                }
            }
            Condition::State { state, present } => {
                let name = self.state(*state).map_or(GONE, |s| s.name.as_str());
                if *present {
                    format!("est « {name} »")
                } else {
                    format!("n'est pas « {name} »")
                }
            }
        }
    }

    /// Lit une formule saisie, les statistiques nommées entre crochets sans
    /// tenir compte de la casse ni des espaces en trop.
    pub fn parse_formula(&self, text: &str) -> Result<RuleFormula, FormulaError> {
        parse_formula(text, |name| {
            let wanted = collapse_spaces(name).to_lowercase();
            self.sheet
                .stats
                .iter()
                .find(|s| s.name.to_lowercase() == wanted)
                .map(|s| s.id.as_uuid())
        })
    }

    /// La formule écrite avec les noms actuels.
    pub fn render_formula(&self, formula: &RuleFormula) -> String {
        formula.render(|id| {
            self.stat(*id)
                .map_or_else(|| GONE.to_owned(), |s| s.name.clone())
        })
    }

    /// Vérifie une formule venue d'ailleurs (import) : sa forme, et que ses
    /// statistiques existent.
    pub fn check_formula(&self, formula: &RuleFormula) -> Result<(), String> {
        formula.check().map_err(|e| e.to_string())?;
        for reference in formula.references() {
            if let Reference::Stat { stat } = reference
                && self.stat(*stat).is_none()
            {
                return Err("Une statistique de la formule n'existe plus.".into());
            }
        }
        Ok(())
    }
}

/// Un personnage vu par les règles : ses statistiques (équipement et états
/// compris), compétences, écoles, niveau, inventaire et états.
#[derive(Debug, Clone, Copy)]
pub struct CharacterFacts<'a> {
    pub catalog: RuleCatalog<'a>,
    pub stats: &'a [CharacterStat],
    /// Rangs et valeurs gagnés ou perdus (équipement, états).
    pub bonuses: &'a [StatBonus],
    pub abilities: &'a [CharacterAbility],
    /// Capacités conférées par l'équipement.
    pub granted: &'a [AbilityId],
    pub schools: &'a [CharacterSchool],
    pub level: Option<i32>,
    pub experience: Option<i64>,
    /// Objets de l'inventaire, et s'ils sont équipés.
    pub items: &'a [(ItemId, bool)],
    pub states: &'a [StateId],
}

impl CharacterFacts<'_> {
    /// Place du rang (0 pour le plus bas) d'une statistique, équipement et
    /// états compris ; `None` si elle n'est pas évaluée.
    pub fn stat_position(&self, stat: StatId) -> Option<usize> {
        let definition = self.catalog.sheet.stat(stat)?;
        let scale = self.catalog.sheet.scale(definition.scale)?;
        let rank = self.stats.iter().find(|s| s.stat == stat)?.rank?;
        let (position, _) = scale.rank(rank)?;
        let shift = self
            .bonuses
            .iter()
            .find(|b| b.stat == stat)
            .map_or(0, |b| b.ranks);
        let last = scale.ranks.len().checked_sub(1)? as i64;
        Some((position as i64 + i64::from(shift)).clamp(0, last) as usize)
    }

    /// Valeur interne d'une statistique (système hybride) : celle du
    /// personnage, sinon celle de son rang, plus les bonus. Quand les effets
    /// ne donnent que des rangs (aucune valeur), la valeur suit le rang
    /// atteint : elle se déplace de l'écart entre la valeur du rang d'origine
    /// et celle de ce rang (quand les deux en ont une).
    pub fn stat_internal_value(&self, stat: StatId) -> Option<i64> {
        let entry = self.stats.iter().find(|s| s.stat == stat)?;
        let scale = self
            .catalog
            .sheet
            .stat(stat)
            .and_then(|definition| self.catalog.sheet.scale(definition.scale));
        let rank = scale
            .zip(entry.rank)
            .and_then(|(scale, rank)| scale.rank(rank));
        let base = match entry.value {
            Some(value) => value,
            None => rank?.1.value?,
        };
        let bonus = self.bonuses.iter().find(|b| b.stat == stat);
        let shift = match (bonus, scale, rank, self.stat_position(stat)) {
            (Some(bonus), _, _, _) if bonus.value != 0 => i64::from(bonus.value),
            (_, Some(scale), Some((from, from_rank)), Some(to)) if to != from => from_rank
                .value
                .zip(scale.ranks.get(to).and_then(|r| r.value))
                .map_or(0, |(from, to)| i64::from(to) - i64::from(from)),
            _ => 0,
        };
        Some(i64::from(base) + shift)
    }

    /// Ce que vaut une statistique dans une formule : sa valeur interne si le
    /// système hybride est actif et qu'elle en a une, sinon la place de son
    /// rang (1 pour le plus bas).
    pub fn stat_number(&self, stat: StatId) -> Option<i64> {
        if self.catalog.sheet.internal_values
            && let Some(value) = self.stat_internal_value(stat)
        {
            return Some(value);
        }
        self.stat_position(stat).map(|p| p as i64 + 1)
    }

    /// Place de la maîtrise du personnage dans une école (0 pour le plus
    /// bas) ; `None` s'il ne la pratique pas ou sans rang.
    pub fn school_position(&self, school: SchoolId) -> Option<usize> {
        let definition = self.catalog.schools.iter().find(|s| s.id == school)?;
        let rank = self.schools.iter().find(|s| s.school == school)?.rank?;
        let (position, _) = self.catalog.scale(definition.scale)?.rank(rank)?;
        Some(position)
    }

    fn practices(&self, school: SchoolId) -> bool {
        self.schools.iter().any(|s| s.school == school)
    }

    /// Valeur d'une référence de formule ; `school` : l'école du sort, pour
    /// `[maîtrise]` et `[magie]`.
    pub fn formula_value(
        &self,
        reference: &Reference<Uuid>,
        school: Option<&MagicSchool>,
    ) -> Option<i64> {
        match reference {
            Reference::Stat { stat } => self.stat_number(StatId::from_uuid(*stat)),
            Reference::Level => self.level.map(i64::from),
            Reference::Mastery => school
                .and_then(|s| self.school_position(s.id))
                .map(|p| p as i64 + 1),
            Reference::Magic => school
                .and_then(|s| s.stat)
                .and_then(|stat| self.stat_number(stat)),
        }
    }

    /// `None` si la condition est remplie ; sinon ce qui a manqué, en
    /// français.
    pub fn explain(&self, condition: &RuleCondition) -> Option<String> {
        let verdict = condition.evaluate(self);
        (!verdict.met).then(|| {
            verdict
                .failed
                .iter()
                .map(|c| self.catalog.describe(c))
                .collect::<Vec<_>>()
                .join(" ; ")
        })
    }
}

/// Le rang suivant d'une échelle, et si le personnage en remplit la
/// condition de progression.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Progress {
    /// Nom du rang suivant.
    pub next: String,
    pub ready: bool,
    /// Ce qui manque, en français, s'il n'est pas prêt.
    pub missing: Option<String>,
}

impl CharacterFacts<'_> {
    /// Le rang qui suit `current` dans `scale` (le premier, sans rang
    /// actuel), s'il a une condition de progression : le personnage la
    /// remplit-il ? `None` : pas de rang suivant, ou pas de règle.
    pub fn progress(
        &self,
        scale: Option<RankScaleId>,
        current: Option<crate::RankId>,
    ) -> Option<Progress> {
        let scale = self.catalog.scale(scale)?;
        let next = match current {
            None => 0,
            Some(rank) => scale.rank(rank)?.0 + 1,
        };
        let rank = scale.ranks.get(next)?;
        let condition = rank.condition.as_ref()?;
        let missing = self.explain(condition);
        Some(Progress {
            next: rank.name.clone(),
            ready: missing.is_none(),
            missing,
        })
    }
}

impl jdr_rules::Facts<Uuid> for CharacterFacts<'_> {
    fn holds(&self, leaf: &RuleCondition) -> bool {
        match leaf {
            Condition::Stat { stat, rank } => {
                let stat = StatId::from_uuid(*stat);
                let Some(definition) = self.catalog.sheet.stat(stat) else {
                    return false;
                };
                let wanted = self.catalog.rank_in(Some(definition.scale), *rank);
                match (self.stat_position(stat), wanted) {
                    (Some(have), Some((need, _))) => have >= need,
                    _ => false,
                }
            }
            Condition::StatValue { stat, value } => self
                .stat_internal_value(StatId::from_uuid(*stat))
                .is_some_and(|have| have >= i64::from(*value)),
            Condition::Ability { ability, rank } => {
                let id = AbilityId::from_uuid(*ability);
                let owned = self.abilities.iter().find(|a| a.ability == id);
                match rank {
                    None => owned.is_some() || self.granted.contains(&id),
                    Some(rank) => {
                        let Some(definition) = self.catalog.ability(*ability) else {
                            return false;
                        };
                        let scale = self.catalog.scale(definition.scale);
                        let have = owned
                            .and_then(|a| a.rank)
                            .and_then(|r| scale?.rank(r))
                            .map(|(p, _)| p);
                        let need = self
                            .catalog
                            .rank_in(definition.scale, *rank)
                            .map(|(p, _)| p);
                        matches!((have, need), (Some(h), Some(n)) if h >= n)
                    }
                }
            }
            Condition::School { school, rank } => {
                let id = SchoolId::from_uuid(*school);
                match rank {
                    None => self.practices(id),
                    Some(rank) => {
                        let Some(definition) = self.catalog.school(*school) else {
                            return false;
                        };
                        let need = self
                            .catalog
                            .rank_in(definition.scale, *rank)
                            .map(|(p, _)| p);
                        matches!((self.school_position(id), need), (Some(h), Some(n)) if h >= n)
                    }
                }
            }
            Condition::Level { level } => self
                .level
                .is_some_and(|have| i64::from(have) >= i64::from(*level)),
            Condition::Experience { experience } => self
                .experience
                .is_some_and(|have| u64::try_from(have).is_ok_and(|h| h >= *experience)),
            Condition::Item { item, equipped } => {
                let id = ItemId::from_uuid(*item);
                self.items
                    .iter()
                    .any(|(i, is_equipped)| *i == id && (!*equipped || *is_equipped))
            }
            Condition::State { state, present } => {
                let id = StateId::from_uuid(*state);
                // Un état supprimé n'est ni présent ni absent : le test
                // échoue.
                self.catalog.state(*state).is_some() && self.states.contains(&id) == *present
            }
            Condition::All { .. } | Condition::Any { .. } | Condition::Not { .. } => false,
        }
    }
}

/// Tout ce que les règles d'une campagne peuvent désigner, possédé (lu en
/// base) : [`RuleBook::catalog`] en donne la vue empruntée.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RuleBook {
    pub sheet: StatSheet,
    pub abilities: Vec<AbilityDefinition>,
    pub schools: Vec<MagicSchool>,
    pub spells: Vec<crate::magic::Spell>,
    pub items: Vec<ItemDefinition>,
    #[serde(default)]
    pub rarities: Vec<crate::rarity::Rarity>,
    #[serde(default)]
    pub qualities: Vec<crate::rarity::ItemQuality>,
    pub states: Vec<StateDefinition>,
}

impl RuleBook {
    /// Les objets, avec ce qui dit ce que vaut chaque exemplaire.
    pub fn item_rules(&self) -> crate::inventory::ItemRules<'_> {
        crate::inventory::ItemRules {
            items: &self.items,
            rarities: &self.rarities,
            qualities: &self.qualities,
        }
    }

    pub fn catalog(&self) -> RuleCatalog<'_> {
        RuleCatalog {
            sheet: &self.sheet,
            abilities: &self.abilities,
            schools: &self.schools,
            items: &self.items,
            states: &self.states,
        }
    }
}

/// Ce qu'un personnage a, possédé (lu en base), avec les effets de son
/// équipement et de ses états déjà cumulés.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CharacterRecord {
    pub stats: Vec<CharacterStat>,
    pub abilities: Vec<CharacterAbility>,
    pub magic: crate::magic::CharacterMagic,
    pub states: Vec<crate::states::CharacterState>,
    pub level: Option<i32>,
    pub experience: Option<i64>,
    /// Objets de l'inventaire, et s'ils sont équipés.
    pub items: Vec<(ItemId, bool)>,
    /// Effets de l'équipement et des états.
    pub bonuses: Vec<StatBonus>,
    /// Capacités conférées par l'équipement.
    pub granted: Vec<AbilityId>,
    state_ids: Vec<StateId>,
}

impl CharacterRecord {
    /// Assemble ce que le personnage a et cumule les effets de son
    /// équipement et de ses états.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        book: &RuleBook,
        stats: Vec<CharacterStat>,
        abilities: Vec<CharacterAbility>,
        magic: crate::magic::CharacterMagic,
        states: Vec<crate::states::CharacterState>,
        level: Option<i32>,
        experience: Option<i64>,
        inventory: &[crate::inventory::InventoryEntry],
    ) -> Self {
        let items: Vec<(ItemId, bool)> = inventory
            .iter()
            .map(|entry| (entry.item, entry.slot.is_some()))
            .collect();
        let effects = crate::inventory::equipment_effects(
            book.item_rules(),
            inventory
                .iter()
                .filter(|entry| entry.slot.is_some())
                .map(Into::into),
        );
        let mut bonuses = effects.stats;
        crate::states::add_state_effects(&mut bonuses, &book.states, &states);
        Self {
            granted: effects.grants.iter().map(|g| g.ability).collect(),
            state_ids: states.iter().map(|s| s.state).collect(),
            stats,
            abilities,
            magic,
            states,
            level,
            experience,
            items,
            bonuses,
        }
    }

    /// Le personnage vu par les règles de `book`.
    pub fn facts<'a>(&'a self, book: &'a RuleBook) -> CharacterFacts<'a> {
        CharacterFacts {
            catalog: book.catalog(),
            stats: &self.stats,
            bonuses: &self.bonuses,
            abilities: &self.abilities,
            granted: &self.granted,
            schools: &self.magic.schools,
            level: self.level,
            experience: self.experience,
            items: &self.items,
            states: &self.state_ids,
        }
    }
}

/// Une statistique, compétence ou école dont le rang suivant a une condition
/// de progression.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProgressLine {
    /// « Force », « Escrime », « Feu ».
    pub subject: String,
    /// Rang actuel (sans l'équipement ni les états) ; `None` : non évalué.
    pub current: Option<String>,
    pub progress: Progress,
}

impl CharacterFacts<'_> {
    /// Les progressions possibles du personnage : statistiques, compétences
    /// et écoles dont le rang suivant a une règle, prêtes ou non.
    pub fn progress_lines(&self) -> Vec<ProgressLine> {
        let catalog = self.catalog;
        let mut lines = Vec::new();
        let mut push = |subject: &str, scale: Option<RankScaleId>, rank: Option<crate::RankId>| {
            if let Some(progress) = self.progress(scale, rank) {
                let current = rank
                    .and_then(|rank| catalog.scale(scale)?.rank(rank))
                    .map(|(_, r)| r.name.clone());
                lines.push(ProgressLine {
                    subject: subject.to_owned(),
                    current,
                    progress,
                });
            }
        };
        for stat in &catalog.sheet.stats {
            let rank = self
                .stats
                .iter()
                .find(|s| s.stat == stat.id)
                .and_then(|s| s.rank);
            push(&stat.name, Some(stat.scale), rank);
        }
        for owned in self.abilities {
            if let Some(ability) = catalog.abilities.iter().find(|a| a.id == owned.ability) {
                push(&ability.name, ability.scale, owned.rank);
            }
        }
        for practiced in self.schools {
            if let Some(school) = catalog.schools.iter().find(|s| s.id == practiced.school) {
                push(&school.name, school.scale, practiced.rank);
            }
        }
        lines
    }
}

/// Une condition dans un fichier d'export : chaque chose désignée par sa
/// place dans sa liste (statistiques, compétences, écoles, objets, états),
/// chaque rang par sa place dans l'échelle de ce qu'il mesure.
pub type PlacedCondition = Condition<usize>;
/// Une formule dans un fichier d'export : statistiques par leur place.
pub type PlacedFormula = Formula<usize>;

impl RuleCatalog<'_> {
    fn stat_place(&self, id: Uuid) -> Option<usize> {
        self.sheet.stats.iter().position(|s| s.id.as_uuid() == id)
    }

    fn rank_place(&self, scale: Option<RankScaleId>, rank: Uuid) -> Option<usize> {
        self.rank_in(scale, rank).map(|(place, _)| place)
    }

    fn rank_at(&self, scale: Option<RankScaleId>, place: usize) -> Option<Uuid> {
        self.scale(scale)?.ranks.get(place).map(|r| r.id.as_uuid())
    }

    /// La condition pour un export. Les tests qui désignent une chose
    /// supprimée depuis sont retirés ; `None` s'il ne reste rien.
    pub fn place_condition(&self, condition: &RuleCondition) -> Option<PlacedCondition> {
        let kept = condition
            .clone()
            .retain(&mut |leaf| self.place_leaf(leaf).is_some())?;
        kept.try_map(&mut |leaf| self.place_leaf(leaf).ok_or(()))
            .ok()
    }

    fn place_leaf(&self, leaf: &RuleCondition) -> Option<PlacedCondition> {
        Some(match leaf {
            Condition::Stat { stat, rank } => {
                let place = self.stat_place(*stat)?;
                let scale = self.sheet.stats[place].scale;
                Condition::Stat {
                    stat: place,
                    rank: self.rank_place(Some(scale), *rank)?,
                }
            }
            Condition::StatValue { stat, value } => Condition::StatValue {
                stat: self.stat_place(*stat)?,
                value: *value,
            },
            Condition::Ability { ability, rank } => {
                let place = self
                    .abilities
                    .iter()
                    .position(|a| a.id.as_uuid() == *ability)?;
                let scale = self.abilities[place].scale;
                Condition::Ability {
                    ability: place,
                    rank: match rank {
                        Some(rank) => Some(self.rank_place(scale, *rank)?),
                        None => None,
                    },
                }
            }
            Condition::School { school, rank } => {
                let place = self
                    .schools
                    .iter()
                    .position(|s| s.id.as_uuid() == *school)?;
                let scale = self.schools[place].scale;
                Condition::School {
                    school: place,
                    rank: match rank {
                        Some(rank) => Some(self.rank_place(scale, *rank)?),
                        None => None,
                    },
                }
            }
            Condition::Level { level } => Condition::Level { level: *level },
            Condition::Experience { experience } => Condition::Experience {
                experience: *experience,
            },
            Condition::Item { item, equipped } => Condition::Item {
                item: self.items.iter().position(|i| i.id.as_uuid() == *item)?,
                equipped: *equipped,
            },
            Condition::State { state, present } => Condition::State {
                state: self.states.iter().position(|s| s.id.as_uuid() == *state)?,
                present: *present,
            },
            Condition::All { .. } | Condition::Any { .. } | Condition::Not { .. } => return None,
        })
    }

    /// La condition d'un export, rapportée à ce catalogue ; un message si
    /// elle désigne une place qui n'existe pas.
    pub fn unplace_condition(&self, condition: &PlacedCondition) -> Result<RuleCondition, String> {
        let missing = |what: &str| format!("{what} introuvable dans le fichier.");
        condition.try_map(&mut |leaf| {
            Ok(match leaf {
                Condition::Stat { stat, rank } => {
                    let found = self
                        .sheet
                        .stats
                        .get(*stat)
                        .ok_or_else(|| missing("statistique"))?;
                    Condition::Stat {
                        stat: found.id.as_uuid(),
                        rank: self.rank_at(Some(found.scale), *rank).ok_or_else(|| {
                            format!("rang absent de l'échelle de « {} ».", found.name)
                        })?,
                    }
                }
                Condition::StatValue { stat, value } => Condition::StatValue {
                    stat: self
                        .sheet
                        .stats
                        .get(*stat)
                        .ok_or_else(|| missing("statistique"))?
                        .id
                        .as_uuid(),
                    value: *value,
                },
                Condition::Ability { ability, rank } => {
                    let found = self
                        .abilities
                        .get(*ability)
                        .ok_or_else(|| missing("capacité"))?;
                    Condition::Ability {
                        ability: found.id.as_uuid(),
                        rank: match rank {
                            Some(rank) => {
                                Some(self.rank_at(found.scale, *rank).ok_or_else(|| {
                                    format!(
                                        "rang absent de l'échelle de maîtrise de « {} ».",
                                        found.name
                                    )
                                })?)
                            }
                            None => None,
                        },
                    }
                }
                Condition::School { school, rank } => {
                    let found = self
                        .schools
                        .get(*school)
                        .ok_or_else(|| missing("école de magie"))?;
                    Condition::School {
                        school: found.id.as_uuid(),
                        rank: match rank {
                            Some(rank) => {
                                Some(self.rank_at(found.scale, *rank).ok_or_else(|| {
                                    format!(
                                        "rang absent de l'échelle de maîtrise de « {} ».",
                                        found.name
                                    )
                                })?)
                            }
                            None => None,
                        },
                    }
                }
                Condition::Level { level } => Condition::Level { level: *level },
                Condition::Experience { experience } => Condition::Experience {
                    experience: *experience,
                },
                Condition::Item { item, equipped } => Condition::Item {
                    item: self
                        .items
                        .get(*item)
                        .ok_or_else(|| missing("objet"))?
                        .id
                        .as_uuid(),
                    equipped: *equipped,
                },
                Condition::State { state, present } => Condition::State {
                    state: self
                        .states
                        .get(*state)
                        .ok_or_else(|| missing("état"))?
                        .id
                        .as_uuid(),
                    present: *present,
                },
                Condition::All { .. } | Condition::Any { .. } | Condition::Not { .. } => {
                    return Err("condition mal formée.".to_owned());
                }
            })
        })
    }

    /// La formule pour un export ; `None` si elle désigne une statistique
    /// supprimée depuis.
    pub fn place_formula(&self, formula: &RuleFormula) -> Option<PlacedFormula> {
        formula.try_map(|id| self.stat_place(*id).ok_or(())).ok()
    }

    /// La formule d'un export, rapportée à ce catalogue.
    pub fn unplace_formula(&self, formula: &PlacedFormula) -> Result<RuleFormula, String> {
        formula.try_map(|place| {
            self.sheet
                .stats
                .get(*place)
                .map(|s| s.id.as_uuid())
                .ok_or_else(|| "statistique introuvable dans le fichier.".to_owned())
        })
    }
}
