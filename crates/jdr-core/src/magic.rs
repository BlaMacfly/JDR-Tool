//! Magie : les écoles et les sorts de la campagne, définis par le MJ, et ce
//! qu'en sait chaque personnage.
//!
//! Une **école** (Feu, Nécromancie, Illusion…) a une illustration, une
//! origine, des règles en texte, des conditions d'accès (une règle du
//! moteur), une échelle de maîtrise et, au choix du MJ, une statistique dont
//! elle dépend. Un **sort** appartient à une école ; il a un rang (dans
//! l'échelle de son école), un coût, une portée, une durée, un temps
//! d'incantation, des conditions, et peut-être un jet (une formule).
//!
//! Un personnage pratique des écoles (avec une maîtrise) et connaît des
//! sorts. Il ne **lance** un sort que s'il le connaît, remplit les
//! conditions d'accès de son école, a la maîtrise demandée et remplit les
//! conditions du sort : [`spell_access`] le dit, et dit pourquoi.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::rules::{CharacterFacts, RuleCatalog, RuleCondition, RuleFormula};
use crate::stats::check_value;
use crate::validation::{Collector, collapse_spaces};
use crate::{AssetId, RankBadge, RankId, RankScaleId, SchoolId, SpellId, StatId, ValidationErrors};

/// Écoles au plus, par campagne.
pub const SCHOOLS_MAX: usize = 100;
/// Sorts au plus, par campagne.
pub const SPELLS_MAX: usize = 2_000;
/// Écoles pratiquées au plus par un personnage.
pub const CHARACTER_SCHOOLS_MAX: usize = 50;
/// Sorts connus au plus par un personnage.
pub const CHARACTER_SPELLS_MAX: usize = 300;
pub const SCHOOL_NAME_MAX_CHARS: usize = 60;
/// Famille d'une école (« Magie élémentaire »).
pub const SCHOOL_FAMILY_MAX_CHARS: usize = 60;
/// Description, origine, règles d'une école ; description et effet d'un sort.
pub const MAGIC_TEXT_MAX_CHARS: usize = 5_000;
/// Conditions d'accès et restrictions, en texte.
pub const MAGIC_NOTE_MAX_CHARS: usize = 1_000;
pub const SPELL_NAME_MAX_CHARS: usize = 80;
/// Coût, portée, durée, temps d'incantation.
pub const SPELL_SHORT_MAX_CHARS: usize = 120;
/// Une icône est un symbole (« 🔥 », « ✦ ») : quelques caractères au plus.
pub const SPELL_ICON_MAX_CHARS: usize = 4;
/// Note propre à un personnage (« appris auprès de maître Ilan »).
pub const SPELL_NOTE_MAX_CHARS: usize = 300;

/// Une école de magie.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MagicSchool {
    pub id: SchoolId,
    pub name: String,
    /// Famille, pour ranger les écoles (« Magie élémentaire »).
    pub family: String,
    pub description: String,
    pub origin: String,
    /// Règles propres à l'école, en texte.
    pub rules: String,
    pub image: Option<AssetId>,
    /// Échelle des rangs de maîtrise ; `None` : elle se pratique ou non.
    pub scale: Option<RankScaleId>,
    /// Statistique dont elle dépend (`[magie]` dans une formule) ; `None` :
    /// d'aucune.
    pub stat: Option<StatId>,
    /// Conditions d'accès vérifiées par le moteur.
    pub access: Option<RuleCondition>,
    /// Conditions d'accès en texte, pour ce que le moteur ne vérifie pas.
    pub access_note: String,
}

/// École saisie par le MJ (l'illustration s'envoie à part).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SchoolDraft {
    pub name: String,
    pub family: String,
    pub description: String,
    pub origin: String,
    pub rules: String,
    pub scale: Option<RankScaleId>,
    pub stat: Option<StatId>,
    pub access: Option<RuleCondition>,
    pub access_note: String,
}

impl SchoolDraft {
    /// Nettoie la saisie et la valide. Les erreurs portent sur `name`,
    /// `family`, `description`, `origin`, `rules` ou `access_note`.
    pub fn normalized(self) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        let name = collapse_spaces(&self.name);
        if name.is_empty() {
            errors.push("name", "Donnez un nom à l'école.");
        }
        errors.max_chars("name", &name, SCHOOL_NAME_MAX_CHARS);
        errors.no_control("name", &name);
        let family = collapse_spaces(&self.family);
        errors.max_chars("family", &family, SCHOOL_FAMILY_MAX_CHARS);
        errors.no_control("family", &family);
        let text = |errors: &mut Collector, field: &str, value: &str, max: usize| {
            let value = value.trim().to_owned();
            errors.max_chars(field, &value, max);
            value
        };
        let description = text(
            &mut errors,
            "description",
            &self.description,
            MAGIC_TEXT_MAX_CHARS,
        );
        let origin = text(&mut errors, "origin", &self.origin, MAGIC_TEXT_MAX_CHARS);
        let rules = text(&mut errors, "rules", &self.rules, MAGIC_TEXT_MAX_CHARS);
        let access_note = text(
            &mut errors,
            "access_note",
            &self.access_note,
            MAGIC_NOTE_MAX_CHARS,
        );
        errors.finish()?;
        Ok(Self {
            name,
            family,
            description,
            origin,
            rules,
            scale: self.scale,
            stat: self.stat,
            access: self.access,
            access_note,
        })
    }

    /// L'échelle, la statistique et les conditions d'accès désignent des
    /// choses de la campagne. Les erreurs portent sur `scale`, `stat` ou
    /// `access`.
    pub fn check_references(&self, catalog: &RuleCatalog<'_>) -> Result<(), ValidationErrors> {
        let mut errors = Collector::default();
        if self.scale.is_some_and(|s| catalog.sheet.scale(s).is_none()) {
            errors.push("scale", "Cette échelle n'existe plus : rechargez la page.");
        }
        if self.stat.is_some_and(|s| catalog.sheet.stat(s).is_none()) {
            errors.push(
                "stat",
                "Cette statistique n'existe plus : rechargez la page.",
            );
        }
        if let Some(access) = &self.access
            && let Err(message) = catalog.check_condition(access)
        {
            errors.push("access", message);
        }
        errors.finish()
    }
}

impl MagicSchool {
    pub fn draft(&self) -> SchoolDraft {
        SchoolDraft {
            name: self.name.clone(),
            family: self.family.clone(),
            description: self.description.clone(),
            origin: self.origin.clone(),
            rules: self.rules.clone(),
            scale: self.scale,
            stat: self.stat,
            access: self.access.clone(),
            access_note: self.access_note.clone(),
        }
    }
}

/// Un sort.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spell {
    pub id: SpellId,
    pub school: SchoolId,
    pub name: String,
    pub icon: String,
    pub description: String,
    /// Rang requis, dans l'échelle de maîtrise de son école.
    pub rank: Option<RankId>,
    pub cost: String,
    pub range: String,
    pub duration: String,
    pub casting_time: String,
    /// Ce que fait le sort, en texte.
    pub effect: String,
    /// Le jet de son effet (dégâts, soins…).
    pub roll: Option<RuleFormula>,
    /// Conditions pour le lancer, vérifiées par le moteur.
    pub conditions: Option<RuleCondition>,
    /// Restrictions, en texte.
    pub restrictions: String,
}

/// Sort saisi par le MJ. `roll` est le texte de la formule (`2d6 +
/// [magie] / 10`), vide s'il n'y a pas de jet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpellDraft {
    pub school: SchoolId,
    pub name: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub rank: Option<RankId>,
    #[serde(default)]
    pub cost: String,
    #[serde(default)]
    pub range: String,
    #[serde(default)]
    pub duration: String,
    #[serde(default)]
    pub casting_time: String,
    #[serde(default)]
    pub effect: String,
    #[serde(default)]
    pub roll: String,
    #[serde(default)]
    pub conditions: Option<RuleCondition>,
    #[serde(default)]
    pub restrictions: String,
}

impl SpellDraft {
    /// Un sort vide de l'école.
    pub fn new(school: SchoolId) -> Self {
        Self {
            school,
            name: String::new(),
            icon: String::new(),
            description: String::new(),
            rank: None,
            cost: String::new(),
            range: String::new(),
            duration: String::new(),
            casting_time: String::new(),
            effect: String::new(),
            roll: String::new(),
            conditions: None,
            restrictions: String::new(),
        }
    }

    /// Nettoie la saisie, la valide contre la campagne et donne le sort. Les
    /// erreurs portent sur le champ en cause (`name`, `school`, `rank`,
    /// `roll`, `conditions`…).
    pub fn validated(
        self,
        id: SpellId,
        catalog: &RuleCatalog<'_>,
    ) -> Result<Spell, ValidationErrors> {
        let mut errors = Collector::default();
        let name = collapse_spaces(&self.name);
        if name.is_empty() {
            errors.push("name", "Donnez un nom au sort.");
        }
        errors.max_chars("name", &name, SPELL_NAME_MAX_CHARS);
        errors.no_control("name", &name);
        let icon = self.icon.trim().to_owned();
        errors.max_chars("icon", &icon, SPELL_ICON_MAX_CHARS);
        errors.no_control("icon", &icon);
        let mut short = |field: &str, value: &str| {
            let value = collapse_spaces(value);
            errors.max_chars(field, &value, SPELL_SHORT_MAX_CHARS);
            errors.no_control(field, &value);
            value
        };
        let cost = short("cost", &self.cost);
        let range = short("range", &self.range);
        let duration = short("duration", &self.duration);
        let casting_time = short("casting_time", &self.casting_time);
        let description = self.description.trim().to_owned();
        errors.max_chars("description", &description, MAGIC_TEXT_MAX_CHARS);
        let effect = self.effect.trim().to_owned();
        errors.max_chars("effect", &effect, MAGIC_TEXT_MAX_CHARS);
        let restrictions = self.restrictions.trim().to_owned();
        errors.max_chars("restrictions", &restrictions, MAGIC_NOTE_MAX_CHARS);

        let school = catalog.schools.iter().find(|s| s.id == self.school);
        match school {
            None => errors.push("school", "Cette école n'existe plus : rechargez la page."),
            Some(school) => {
                if let Some(rank) = self.rank {
                    let known = school
                        .scale
                        .and_then(|s| catalog.sheet.scale(s))
                        .is_some_and(|scale| scale.rank(rank).is_some());
                    if !known {
                        errors.push(
                            "rank",
                            format!(
                                "Ce rang n'appartient pas à l'échelle de maîtrise de « {} ».",
                                school.name
                            ),
                        );
                    }
                }
            }
        }
        let roll = match self.roll.trim() {
            "" => None,
            text => match catalog.parse_formula(text) {
                Ok(formula) => Some(formula),
                Err(error) => {
                    errors.push("roll", error.to_string());
                    None
                }
            },
        };
        if let Some(conditions) = &self.conditions
            && let Err(message) = catalog.check_condition(conditions)
        {
            errors.push("conditions", message);
        }
        errors.finish()?;
        Ok(Spell {
            id,
            school: self.school,
            name,
            icon,
            description,
            rank: self.rank,
            cost,
            range,
            duration,
            casting_time,
            effect,
            roll,
            conditions: self.conditions,
            restrictions,
        })
    }
}

impl Spell {
    /// La saisie qui redonne ce sort, la formule écrite avec les noms
    /// actuels.
    pub fn draft(&self, catalog: &RuleCatalog<'_>) -> SpellDraft {
        SpellDraft {
            school: self.school,
            name: self.name.clone(),
            icon: self.icon.clone(),
            description: self.description.clone(),
            rank: self.rank,
            cost: self.cost.clone(),
            range: self.range.clone(),
            duration: self.duration.clone(),
            casting_time: self.casting_time.clone(),
            effect: self.effect.clone(),
            roll: self
                .roll
                .as_ref()
                .map(|f| catalog.render_formula(f))
                .unwrap_or_default(),
            conditions: self.conditions.clone(),
            restrictions: self.restrictions.clone(),
        }
    }
}

/// Une école pratiquée par un personnage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterSchool {
    pub school: SchoolId,
    /// Maîtrise, dans l'échelle de l'école.
    #[serde(default)]
    pub rank: Option<RankId>,
    /// Valeur interne propre au personnage (système hybride).
    #[serde(default)]
    pub value: Option<i32>,
}

/// Un sort connu d'un personnage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterSpell {
    pub spell: SpellId,
    #[serde(default)]
    pub note: String,
}

/// La magie d'un personnage : écoles pratiquées et sorts connus. La saisie
/// remplace le tout.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CharacterMagic {
    pub schools: Vec<CharacterSchool>,
    pub spells: Vec<CharacterSpell>,
}

impl CharacterMagic {
    /// Nettoie la saisie (une école, un sort une fois chacun ; la dernière
    /// saisie l'emporte) et la valide contre la campagne. Les erreurs portent
    /// sur `schools`, `schools.<n>.rank`, `schools.<n>.value`, `spells` ou
    /// `spells.<n>.note`.
    pub fn validated(
        self,
        catalog: &RuleCatalog<'_>,
        spells: &[Spell],
    ) -> Result<Self, ValidationErrors> {
        let mut errors = Collector::default();
        let mut schools: Vec<CharacterSchool> = Vec::with_capacity(self.schools.len());
        for (index, entry) in self.schools.into_iter().enumerate() {
            let field = |f: &str| format!("schools.{index}.{f}");
            match catalog.schools.iter().find(|s| s.id == entry.school) {
                None => errors.push(
                    &field("school"),
                    "Cette école n'existe plus : rechargez la page.",
                ),
                Some(school) => {
                    if let Some(rank) = entry.rank {
                        let known = school
                            .scale
                            .and_then(|s| catalog.sheet.scale(s))
                            .is_some_and(|scale| scale.rank(rank).is_some());
                        if !known {
                            errors.push(
                                &field("rank"),
                                format!(
                                    "Ce rang n'appartient pas à l'échelle de maîtrise de « {} ».",
                                    school.name
                                ),
                            );
                        }
                    }
                }
            }
            check_value(&mut errors, &field("value"), entry.value);
            schools.retain(|s| s.school != entry.school);
            schools.push(entry);
        }
        if schools.len() > CHARACTER_SCHOOLS_MAX {
            errors.push(
                "schools",
                format!("{CHARACTER_SCHOOLS_MAX} écoles au plus par personnage."),
            );
        }
        let mut seen = HashSet::new();
        let mut known = Vec::with_capacity(self.spells.len());
        for (index, entry) in self.spells.into_iter().rev().enumerate() {
            if !seen.insert(entry.spell) {
                continue;
            }
            if !spells.iter().any(|s| s.id == entry.spell) {
                errors.push(
                    "spells",
                    "Un de ces sorts n'existe plus : rechargez la page.",
                );
            }
            let note = collapse_spaces(&entry.note);
            errors.max_chars(&format!("spells.{index}.note"), &note, SPELL_NOTE_MAX_CHARS);
            known.push(CharacterSpell {
                spell: entry.spell,
                note,
            });
        }
        known.reverse();
        if known.len() > CHARACTER_SPELLS_MAX {
            errors.push(
                "spells",
                format!("{CHARACTER_SPELLS_MAX} sorts au plus par personnage."),
            );
        }
        errors.finish()?;
        Ok(Self {
            schools,
            spells: known,
        })
    }
}

/// Ce qu'un personnage peut faire d'un sort.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SpellAccess {
    pub known: bool,
    /// Il peut le lancer maintenant.
    pub usable: bool,
    /// Pourquoi il ne le peut pas, en français.
    pub reasons: Vec<String>,
}

/// Le personnage peut-il lancer ce sort ? Il doit le connaître, remplir les
/// conditions d'accès de son école, en avoir la maîtrise demandée et remplir
/// les conditions du sort.
pub fn spell_access(spell: &Spell, known: bool, facts: &CharacterFacts<'_>) -> SpellAccess {
    let mut reasons = Vec::new();
    if !known {
        reasons.push("Le personnage ne connaît pas ce sort.".to_owned());
    }
    let school = facts.catalog.schools.iter().find(|s| s.id == spell.school);
    match school {
        None => reasons.push("Son école de magie n'existe plus.".to_owned()),
        Some(school) => {
            if let Some(access) = &school.access
                && let Some(missing) = facts.explain(access)
            {
                reasons.push(format!("Accès à « {} » : {missing}.", school.name));
            }
            if let Some(rank) = spell.rank {
                let scale = school.scale.and_then(|s| facts.catalog.sheet.scale(s));
                let need = scale.and_then(|scale| scale.rank(rank));
                if let Some((need, rank)) = need {
                    if !facts.schools.iter().any(|s| s.school == school.id) {
                        reasons.push(format!("Ne pratique pas « {} ».", school.name));
                    } else if facts
                        .school_position(school.id)
                        .is_none_or(|have| have < need)
                    {
                        reasons.push(format!(
                            "Maîtrise de « {} » : il faut {} ou mieux.",
                            school.name, rank.name
                        ));
                    }
                }
            }
        }
    }
    if let Some(conditions) = &spell.conditions
        && let Some(missing) = facts.explain(conditions)
    {
        reasons.push(format!("Conditions du sort : {missing}."));
    }
    SpellAccess {
        known,
        usable: reasons.is_empty(),
        reasons,
    }
}

/// Le lancer du jet d'un sort pour ce personnage (`2d6+9`), et les valeurs
/// qui lui manquent (comptées pour 0), nommées. `None` : le sort n'a pas de
/// jet.
pub fn spell_roll(spell: &Spell, facts: &CharacterFacts<'_>) -> Option<(String, Vec<String>)> {
    let formula = spell.roll.as_ref()?;
    let school = facts.catalog.schools.iter().find(|s| s.id == spell.school);
    let resolved = formula.resolve(|r| facts.formula_value(r, school));
    let missing = resolved
        .missing
        .iter()
        .map(|reference| match reference {
            jdr_rules::Reference::Stat { stat } => facts
                .catalog
                .sheet
                .stat(StatId::from_uuid(*stat))
                .map_or_else(|| "statistique supprimée".to_owned(), |s| s.name.clone()),
            jdr_rules::Reference::Level => "niveau".to_owned(),
            jdr_rules::Reference::Mastery => "maîtrise".to_owned(),
            jdr_rules::Reference::Magic => "statistique de l'école".to_owned(),
        })
        .collect();
    Some((resolved.expression, missing))
}

/// Une école telle qu'un personnage la voit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchoolView {
    pub id: SchoolId,
    pub name: String,
    pub family: String,
    pub description: String,
    pub origin: String,
    pub rules: String,
    pub image: Option<AssetId>,
    /// Statistique dont elle dépend.
    pub stat: Option<String>,
    /// Maîtrise du personnage ; `None` sans rang.
    pub mastery: Option<RankBadge>,
    /// Le personnage la pratique.
    pub practiced: bool,
    /// Conditions d'accès, en français (règle et texte).
    pub access: Vec<String>,
}

/// Un sort tel qu'un personnage le voit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpellView {
    pub id: SpellId,
    pub school: SchoolId,
    pub name: String,
    pub icon: String,
    pub description: String,
    pub rank: Option<RankBadge>,
    pub cost: String,
    pub range: String,
    pub duration: String,
    pub casting_time: String,
    pub effect: String,
    /// La formule du jet, écrite avec les noms actuels.
    pub roll: Option<String>,
    /// Le lancer qu'elle donne pour ce personnage (`2d6+9`).
    pub resolved: Option<String>,
    pub conditions: Option<String>,
    pub restrictions: String,
    pub note: String,
    pub access: SpellAccess,
}

/// La magie d'un personnage : écoles pratiquées (ou dont il connaît un sort)
/// et sorts connus, avec ce qu'il peut en faire.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MagicView {
    pub schools: Vec<SchoolView>,
    pub spells: Vec<SpellView>,
}

/// Ce que le personnage sait de la magie.
pub fn magic_view(
    spells: &[Spell],
    known: &[CharacterSpell],
    facts: &CharacterFacts<'_>,
) -> MagicView {
    let catalog = facts.catalog;
    let mut views = Vec::new();
    for entry in known {
        let Some(spell) = spells.iter().find(|s| s.id == entry.spell) else {
            continue;
        };
        let school = catalog.schools.iter().find(|s| s.id == spell.school);
        let rank = school
            .and_then(|s| s.scale)
            .zip(spell.rank)
            .and_then(|(scale, rank)| catalog.sheet.badge(scale, rank));
        let roll = spell.roll.as_ref().map(|f| catalog.render_formula(f));
        views.push(SpellView {
            id: spell.id,
            school: spell.school,
            name: spell.name.clone(),
            icon: spell.icon.clone(),
            description: spell.description.clone(),
            rank,
            cost: spell.cost.clone(),
            range: spell.range.clone(),
            duration: spell.duration.clone(),
            casting_time: spell.casting_time.clone(),
            effect: spell.effect.clone(),
            roll,
            resolved: spell_roll(spell, facts).map(|(expression, _)| expression),
            conditions: spell.conditions.as_ref().map(|c| catalog.describe(c)),
            restrictions: spell.restrictions.clone(),
            note: entry.note.clone(),
            access: spell_access(spell, true, facts),
        });
    }
    let mut schools = Vec::new();
    for school in catalog.schools {
        let practiced = facts.schools.iter().find(|s| s.school == school.id);
        if practiced.is_none() && !views.iter().any(|v| v.school == school.id) {
            continue;
        }
        let mastery = practiced
            .and_then(|p| p.rank)
            .zip(school.scale)
            .and_then(|(rank, scale)| catalog.sheet.badge(scale, rank));
        let mut access = Vec::new();
        if let Some(rule) = &school.access {
            access.push(catalog.describe(rule));
        }
        if !school.access_note.is_empty() {
            access.push(school.access_note.clone());
        }
        schools.push(SchoolView {
            id: school.id,
            name: school.name.clone(),
            family: school.family.clone(),
            description: school.description.clone(),
            origin: school.origin.clone(),
            rules: school.rules.clone(),
            image: school.image,
            stat: school
                .stat
                .and_then(|s| catalog.sheet.stat(s))
                .map(|s| s.name.clone()),
            mastery,
            practiced: practiced.is_some(),
            access,
        });
    }
    MagicView {
        schools,
        spells: views,
    }
}

/// Une école proposée à la création d'une campagne : nom, famille,
/// description, statistique dont elle dépend (par son nom).
pub struct DefaultSchool {
    pub name: &'static str,
    pub family: &'static str,
    pub description: &'static str,
    pub stat: &'static str,
}

const ELEMENTAL: &str = "Magie élémentaire";

/// Les familles initiales du cahier des charges. Le MJ les modifie,
/// supprime ou complète à son gré.
pub const DEFAULT_SCHOOLS: [DefaultSchool; 17] = [
    DefaultSchool {
        name: "Feu",
        family: ELEMENTAL,
        description: "Flammes, chaleur et destruction.",
        stat: "Intelligence",
    },
    DefaultSchool {
        name: "Eau",
        family: ELEMENTAL,
        description: "Flots, marées et purification.",
        stat: "Sagesse",
    },
    DefaultSchool {
        name: "Glace",
        family: ELEMENTAL,
        description: "Froid, gel et immobilité.",
        stat: "Intelligence",
    },
    DefaultSchool {
        name: "Foudre",
        family: ELEMENTAL,
        description: "Éclairs, orages et vitesse.",
        stat: "Intelligence",
    },
    DefaultSchool {
        name: "Terre",
        family: ELEMENTAL,
        description: "Pierre, sol et endurance.",
        stat: "Volonté",
    },
    DefaultSchool {
        name: "Vent",
        family: ELEMENTAL,
        description: "Air, souffle et mouvement.",
        stat: "Agilité",
    },
    DefaultSchool {
        name: "Lumière",
        family: ELEMENTAL,
        description: "Clarté, guérison et révélation.",
        stat: "Sagesse",
    },
    DefaultSchool {
        name: "Ténèbres",
        family: ELEMENTAL,
        description: "Ombre, peur et dissimulation.",
        stat: "Volonté",
    },
    DefaultSchool {
        name: "Magie sacrée",
        family: "",
        description: "Prières, bénédictions et miracles accordés par une puissance supérieure.",
        stat: "Sagesse",
    },
    DefaultSchool {
        name: "Nécromancie",
        family: "",
        description: "La mort, les esprits des défunts et les morts-vivants.",
        stat: "Volonté",
    },
    DefaultSchool {
        name: "Magie temporelle",
        family: "",
        description: "Ralentir, accélérer ou entrevoir le cours du temps.",
        stat: "Intelligence",
    },
    DefaultSchool {
        name: "Magie spatiale",
        family: "",
        description: "Distances, passages et téléportation.",
        stat: "Intelligence",
    },
    DefaultSchool {
        name: "Magie spirituelle",
        family: "",
        description: "L'esprit, l'âme et les liens entre les êtres.",
        stat: "Sagesse",
    },
    DefaultSchool {
        name: "Invocation",
        family: "",
        description: "Appeler des créatures ou des objets d'ailleurs.",
        stat: "Volonté",
    },
    DefaultSchool {
        name: "Illusion",
        family: "",
        description: "Tromper les sens et l'esprit.",
        stat: "Charisme",
    },
    DefaultSchool {
        name: "Transmutation",
        family: "",
        description: "Changer la nature ou la forme de la matière.",
        stat: "Intelligence",
    },
    DefaultSchool {
        name: "Alchimie",
        family: "",
        description: "Potions, élixirs et réactifs.",
        stat: "Intelligence",
    },
];

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::StateId;
    use crate::inventory::{StatBonus, StatModifier};
    use crate::rules::Condition;
    use crate::states::{CharacterState, StateDraft, add_state_effects, check_character_states};
    use crate::stats::{CharacterStat, Rank, RankScale, StatDefinition, StatSheet};

    fn id(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    fn rank(n: u128, name: &str, value: i32) -> Rank {
        Rank {
            id: RankId::from_uuid(id(n)),
            name: name.into(),
            description: String::new(),
            color: String::new(),
            icon: String::new(),
            progression: String::new(),
            condition: None,
            value: Some(value),
        }
    }

    /// Une échelle de quatre rangs (100 à 103), Intelligence (200) et Force
    /// (201), l'école du Feu (300) qui dépend de l'Intelligence et demande
    /// Intelligence : Bon.
    fn sheet() -> StatSheet {
        StatSheet {
            internal_values: true,
            scales: vec![RankScale {
                id: RankScaleId::from_uuid(id(10)),
                name: "Rangs".into(),
                ranks: vec![
                    rank(100, "Faible", 10),
                    rank(101, "Moyen", 40),
                    rank(102, "Bon", 60),
                    rank(103, "Expert", 75),
                ],
            }],
            stats: vec![
                StatDefinition {
                    id: StatId::from_uuid(id(200)),
                    name: "Intelligence".into(),
                    description: String::new(),
                    scale: RankScaleId::from_uuid(id(10)),
                },
                StatDefinition {
                    id: StatId::from_uuid(id(201)),
                    name: "Force".into(),
                    description: String::new(),
                    scale: RankScaleId::from_uuid(id(10)),
                },
            ],
        }
    }

    fn fire() -> MagicSchool {
        MagicSchool {
            id: SchoolId::from_uuid(id(300)),
            name: "Feu".into(),
            family: "Magie élémentaire".into(),
            description: String::new(),
            origin: String::new(),
            rules: String::new(),
            image: None,
            scale: Some(RankScaleId::from_uuid(id(10))),
            stat: Some(StatId::from_uuid(id(200))),
            access: Some(Condition::Stat {
                stat: id(200),
                rank: id(102),
            }),
            access_note: "Avoir vu un incendie.".into(),
        }
    }

    fn stat(n: u128, rank: u128) -> CharacterStat {
        CharacterStat {
            stat: StatId::from_uuid(id(n)),
            rank: Some(RankId::from_uuid(id(rank))),
            value: None,
        }
    }

    #[test]
    fn a_spell_is_cast_only_with_access_mastery_and_conditions() {
        let sheet = sheet();
        let schools = [fire()];
        let catalog = RuleCatalog {
            sheet: &sheet,
            abilities: &[],
            schools: &schools,
            items: &[],
            states: &[],
        };
        let mut draft = SpellDraft::new(SchoolId::from_uuid(id(300)));
        draft.name = "  Boule   de feu ".into();
        draft.icon = "🔥".into();
        draft.rank = Some(RankId::from_uuid(id(101)));
        draft.roll = "2d6 + [magie] / 10 + [maîtrise]".into();
        draft.conditions = Some(Condition::Level { level: 3 });
        let spell = draft
            .clone()
            .validated(SpellId::from_uuid(id(400)), &catalog)
            .unwrap();
        assert_eq!(spell.name, "Boule de feu");
        assert_eq!(
            spell.draft(&catalog).roll,
            "2d6 + [magie] / 10 + [maîtrise]"
        );

        // Intelligence Moyen : l'accès à l'école manque, et le niveau.
        let stats = [stat(200, 101)];
        let schools_known = [CharacterSchool {
            school: SchoolId::from_uuid(id(300)),
            rank: Some(RankId::from_uuid(id(100))),
            value: None,
        }];
        let facts = CharacterFacts {
            catalog,
            stats: &stats,
            bonuses: &[],
            abilities: &[],
            granted: &[],
            schools: &schools_known,
            level: Some(2),
            experience: None,
            items: &[],
            states: &[],
        };
        let access = spell_access(&spell, true, &facts);
        assert!(!access.usable);
        assert_eq!(access.reasons.len(), 3, "{:?}", access.reasons);
        assert!(access.reasons[0].contains("Intelligence : Bon ou mieux"));
        assert!(access.reasons[1].contains("Moyen ou mieux"));
        assert!(access.reasons[2].contains("niveau 3 ou plus"));
        assert!(!spell_access(&spell, false, &facts).reasons.is_empty());

        // Intelligence Expert (75), Feu Moyen, niveau 3 : tout est rempli.
        let stats = [stat(200, 103)];
        let schools_known = [CharacterSchool {
            school: SchoolId::from_uuid(id(300)),
            rank: Some(RankId::from_uuid(id(101))),
            value: None,
        }];
        let facts = CharacterFacts {
            stats: &stats,
            schools: &schools_known,
            level: Some(3),
            ..facts
        };
        assert_eq!(
            spell_access(&spell, true, &facts),
            SpellAccess {
                known: true,
                usable: true,
                reasons: vec![]
            }
        );
        // 75 / 10 = 7, maîtrise Moyen = 2 : 2d6+9.
        assert_eq!(spell_roll(&spell, &facts), Some(("2d6+9".into(), vec![])));

        let view = magic_view(
            std::slice::from_ref(&spell),
            &[CharacterSpell {
                spell: spell.id,
                note: String::new(),
            }],
            &facts,
        );
        assert_eq!(view.schools.len(), 1);
        assert_eq!(view.schools[0].stat.as_deref(), Some("Intelligence"));
        assert_eq!(view.schools[0].access.len(), 2);
        assert_eq!(view.spells[0].resolved.as_deref(), Some("2d6+9"));
        assert!(view.spells[0].access.usable);

        // Une formule fautive ou un rang d'une autre échelle sont refusés.
        draft.roll = "[Sagesse] + 1d4".into();
        draft.rank = Some(RankId::from_uuid(id(999)));
        let errors = draft
            .validated(SpellId::from_uuid(id(401)), &catalog)
            .unwrap_err();
        assert!(errors.message_for("roll").unwrap().contains("Sagesse"));
        assert!(errors.message_for("rank").is_some());
    }

    #[test]
    fn states_change_stats_and_conditions() {
        let sheet = sheet();
        let mut draft = StateDraft {
            name: "Affaibli".into(),
            color: "A33A3A".into(),
            modifiers: vec![StatModifier {
                stat: StatId::from_uuid(id(201)),
                ranks: -2,
                value: -20,
            }],
            ..StateDraft::default()
        };
        let weak = draft
            .clone()
            .validated(StateId::from_uuid(id(500)), &sheet)
            .unwrap();
        assert_eq!(weak.color, "#a33a3a");
        draft.modifiers[0].ranks = 0;
        draft.modifiers[0].value = 0;
        assert!(
            draft
                .validated(StateId::from_uuid(id(501)), &sheet)
                .is_err()
        );

        let states = [weak];
        let active = check_character_states(
            vec![
                CharacterState {
                    state: StateId::from_uuid(id(500)),
                    note: "x".into(),
                },
                CharacterState {
                    state: StateId::from_uuid(id(500)),
                    note: "  morsure  ".into(),
                },
            ],
            &states,
        )
        .unwrap();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].note, "morsure");
        assert!(
            check_character_states(
                vec![CharacterState {
                    state: StateId::from_uuid(id(9)),
                    note: String::new()
                }],
                &states
            )
            .is_err()
        );

        let mut bonuses = Vec::new();
        add_state_effects(&mut bonuses, &states, &active);
        assert_eq!(bonuses[0].ranks, -2);
        assert_eq!(bonuses[0].sources, ["Affaibli"]);

        let catalog = RuleCatalog {
            sheet: &sheet,
            abilities: &[],
            schools: &[],
            items: &[],
            states: &states,
        };
        let stats = [stat(201, 103)];
        let ids = [StateId::from_uuid(id(500))];
        let facts = CharacterFacts {
            catalog,
            stats: &stats,
            bonuses: &bonuses,
            abilities: &[],
            granted: &[],
            schools: &[],
            level: None,
            experience: None,
            items: &[],
            states: &ids,
        };
        // Expert − 2 rangs = Moyen ; 75 − 20 = 55.
        assert_eq!(facts.stat_position(StatId::from_uuid(id(201))), Some(1));
        assert_eq!(facts.stat_number(StatId::from_uuid(id(201))), Some(55));
        // Sans valeur donnée, la valeur suit le rang atteint : Moyen, 40.
        let ranks_only = [StatBonus {
            value: 0,
            ..bonuses[0].clone()
        }];
        let by_rank = CharacterFacts {
            bonuses: &ranks_only,
            ..facts
        };
        assert_eq!(by_rank.stat_number(StatId::from_uuid(id(201))), Some(40));
        // Une valeur propre au personnage bouge d'autant : 70 − 35 = 35.
        let own = [CharacterStat {
            value: Some(70),
            ..stats[0]
        }];
        let own_value = CharacterFacts {
            stats: &own,
            ..by_rank
        };
        assert_eq!(own_value.stat_number(StatId::from_uuid(id(201))), Some(35));
        let strong = Condition::Stat {
            stat: id(201),
            rank: id(102),
        };
        assert_eq!(
            facts.explain(&strong).as_deref(),
            Some("Force : Bon ou mieux")
        );
        let healthy = Condition::State {
            state: id(500),
            present: false,
        };
        assert_eq!(
            facts.explain(&healthy).as_deref(),
            Some("n'est pas « Affaibli »")
        );
        // Un état supprimé du catalogue ne remplit aucun test.
        let gone = Condition::State {
            state: id(777),
            present: false,
        };
        assert!(facts.explain(&gone).is_some());
        assert!(catalog.check_condition(&gone).is_err());
        assert!(catalog.check_condition(&healthy).is_ok());
    }

    #[test]
    fn rank_progression_follows_its_rule() {
        let mut sheet = sheet();
        sheet.scales[0].ranks[2].condition = Some(Condition::All {
            conditions: vec![
                Condition::Level { level: 5 },
                Condition::Stat {
                    stat: id(201),
                    rank: id(101),
                },
            ],
        });
        let catalog = RuleCatalog {
            sheet: &sheet,
            abilities: &[],
            schools: &[],
            items: &[],
            states: &[],
        };
        let stats = [stat(201, 101)];
        let facts = CharacterFacts {
            catalog,
            stats: &stats,
            bonuses: &[],
            abilities: &[],
            granted: &[],
            schools: &[],
            level: Some(4),
            experience: None,
            items: &[],
            states: &[],
        };
        let scale = Some(RankScaleId::from_uuid(id(10)));
        let current = Some(RankId::from_uuid(id(101)));
        let progress = facts.progress(scale, current).unwrap();
        assert_eq!(progress.next, "Bon");
        assert!(!progress.ready);
        assert_eq!(progress.missing.as_deref(), Some("niveau 5 ou plus"));
        let facts = CharacterFacts {
            level: Some(5),
            ..facts
        };
        assert!(facts.progress(scale, current).unwrap().ready);
        // Pas de règle pour le rang suivant : rien à dire.
        assert_eq!(
            facts.progress(scale, Some(RankId::from_uuid(id(100)))),
            None
        );
        assert_eq!(
            facts.progress(scale, Some(RankId::from_uuid(id(103)))),
            None
        );
    }

    #[test]
    fn the_default_schools_cover_the_specification() {
        let names: Vec<_> = DEFAULT_SCHOOLS.iter().map(|s| s.name).collect();
        for wanted in [
            "Feu",
            "Nécromancie",
            "Alchimie",
            "Illusion",
            "Magie temporelle",
        ] {
            assert!(names.contains(&wanted), "{wanted}");
        }
        let unique: HashSet<_> = names.iter().collect();
        assert_eq!(unique.len(), names.len());
    }
}
