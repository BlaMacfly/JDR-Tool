//! Habitants du monde et chronique dans l'export d'une campagne (bloc
//! `society`, et rôle de chaque personnage).
//!
//! Comme dans le reste du format, un élément en désigne un autre par sa place
//! dans sa liste, à partir de 0 : une faction désigne son dirigeant, ses
//! membres (parmi les personnages) et son territoire (parmi les lieux de
//! l'univers) ; une relation, ses deux factions ; un événement, ce qu'il
//! concerne et ce que ses effets changent.
//!
//! Les effets d'un événement appliqué gardent l'état qu'ils ont remplacé
//! (`before`) : après import, le MJ peut toujours les annuler.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::chronicle::{
    AppliedEffect, EVENTS_MAX, Effect, EventKind, EventOrigin, EventStatus, RuleKind,
    SimulationSettings, WorldEventDraft,
};
use crate::export::{ImportError, check_image, describe, invalid};
use crate::id::{CharacterId, FactionId, LocationId};
use crate::society::{
    BONDS_MAX, BondDraft, BondKind, BondSecrecy, CharacterKind, CharacterRole, FACTIONS_MAX,
    FactionDetails, FactionDraft, FactionKind, FactionMember, NpcDetails, RelationTerms, Secrecy,
    Standing, pair,
};

/// Rôle d'un personnage dans le monde. Absent (fichiers antérieurs) : un
/// personnage joueur.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportedRole {
    pub kind: CharacterKind,
    pub template: bool,
    pub revealed: bool,
    /// Place du lieu où il se trouve, parmi les lieux de l'univers.
    pub location: Option<usize>,
    pub details: NpcDetails,
}

/// Factions, relations, liens, chronique et réglages de la simulation.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportedSociety {
    pub factions: Vec<ExportedFaction>,
    pub relations: Vec<ExportedRelation>,
    pub bonds: Vec<ExportedBond>,
    /// Du plus ancien au plus récent.
    pub events: Vec<ExportedEvent>,
    pub simulation: Option<ExportedSimulation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedFaction {
    pub name: String,
    pub kind: FactionKind,
    /// Empreinte de son emblème, parmi les images de l'export.
    #[serde(default)]
    pub emblem: Option<String>,
    #[serde(default)]
    pub details: FactionDetails,
    /// Place du dirigeant parmi les personnages.
    #[serde(default)]
    pub leader: Option<usize>,
    pub power: u8,
    pub stability: u8,
    #[serde(default)]
    pub revealed: bool,
    #[serde(default)]
    pub members: Vec<ExportedMember>,
    /// Places des lieux qu'elle contrôle. Un lieu n'a qu'un maître.
    #[serde(default)]
    pub territory: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedMember {
    pub character: usize,
    #[serde(default)]
    pub role: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedRelation {
    /// Places des deux factions.
    pub a: usize,
    pub b: usize,
    pub standing: Standing,
    #[serde(default)]
    pub official: Option<Standing>,
    #[serde(default)]
    pub value: Option<i32>,
    #[serde(default)]
    pub secrecy: Secrecy,
    /// Places des personnages qui en connaissent la vérité.
    #[serde(default)]
    pub known_by: Vec<usize>,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedBond {
    pub from: usize,
    pub to: usize,
    pub kind: BondKind,
    pub intensity: u8,
    #[serde(default)]
    pub secrecy: BondSecrecy,
    #[serde(default)]
    pub note: String,
}

/// Un effet d'événement, les choses désignées par leur place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ExportedEffect {
    Standing {
        a: usize,
        b: usize,
        standing: Option<Standing>,
    },
    Territory {
        location: usize,
        faction: Option<usize>,
    },
    Leader {
        faction: usize,
        leader: Option<usize>,
    },
    Power {
        faction: usize,
        value: u8,
    },
    Stability {
        faction: usize,
        value: u8,
    },
    Bond {
        from: usize,
        to: usize,
        kind: BondKind,
        intensity: Option<u8>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedAppliedEffect {
    pub effect: ExportedEffect,
    /// L'état remplacé, pour un événement appliqué.
    #[serde(default)]
    pub before: Option<ExportedEffect>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedEvent {
    pub kind: EventKind,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub public: bool,
    #[serde(default)]
    pub factions: Vec<usize>,
    #[serde(default)]
    pub locations: Vec<usize>,
    #[serde(default)]
    pub characters: Vec<usize>,
    #[serde(default)]
    pub effects: Vec<ExportedAppliedEffect>,
    pub status: EventStatus,
    pub origin: EventOrigin,
    #[serde(default)]
    pub rule: Option<RuleKind>,
    #[serde(default)]
    pub turn: Option<u32>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedSimulation {
    pub settings: SimulationSettings,
    #[serde(default)]
    pub turn: u32,
    #[serde(default)]
    pub last_tick: Option<DateTime<Utc>>,
}

/// Les correspondances entre identifiants et places, dans un sens ou dans
/// l'autre.
pub struct Places<F, L, C> {
    pub faction: F,
    pub location: L,
    pub character: C,
}

impl ExportedEffect {
    /// L'effet avec des identifiants ; `None` si une place est inconnue.
    pub fn to_effect<F, L, C>(&self, places: &Places<F, L, C>) -> Option<Effect>
    where
        F: Fn(usize) -> Option<FactionId>,
        L: Fn(usize) -> Option<LocationId>,
        C: Fn(usize) -> Option<CharacterId>,
    {
        let f = &places.faction;
        let c = &places.character;
        Some(match *self {
            Self::Standing { a, b, standing } => Effect::Standing {
                a: f(a)?,
                b: f(b)?,
                standing,
            },
            Self::Territory { location, faction } => Effect::Territory {
                location: (places.location)(location)?,
                faction: faction.map(f).map_or(Some(None), |id| id.map(Some))?,
            },
            Self::Leader { faction, leader } => Effect::Leader {
                faction: f(faction)?,
                leader: leader.map(c).map_or(Some(None), |id| id.map(Some))?,
            },
            Self::Power { faction, value } => Effect::Power {
                faction: f(faction)?,
                value,
            },
            Self::Stability { faction, value } => Effect::Stability {
                faction: f(faction)?,
                value,
            },
            Self::Bond {
                from,
                to,
                kind,
                intensity,
            } => Effect::Bond {
                from: c(from)?,
                to: c(to)?,
                kind,
                intensity,
            },
        })
    }

    /// L'effet avec des places ; `None` si un identifiant est inconnu.
    pub fn from_effect<F, L, C>(effect: &Effect, places: &Places<F, L, C>) -> Option<Self>
    where
        F: Fn(FactionId) -> Option<usize>,
        L: Fn(LocationId) -> Option<usize>,
        C: Fn(CharacterId) -> Option<usize>,
    {
        let f = &places.faction;
        let c = &places.character;
        Some(match *effect {
            Effect::Standing { a, b, standing } => Self::Standing {
                a: f(a)?,
                b: f(b)?,
                standing,
            },
            Effect::Territory { location, faction } => Self::Territory {
                location: (places.location)(location)?,
                faction: faction.map(f).map_or(Some(None), |p| p.map(Some))?,
            },
            Effect::Leader { faction, leader } => Self::Leader {
                faction: f(faction)?,
                leader: leader.map(c).map_or(Some(None), |p| p.map(Some))?,
            },
            Effect::Power { faction, value } => Self::Power {
                faction: f(faction)?,
                value,
            },
            Effect::Stability { faction, value } => Self::Stability {
                faction: f(faction)?,
                value,
            },
            Effect::Bond {
                from,
                to,
                kind,
                intensity,
            } => Self::Bond {
                from: c(from)?,
                to: c(to)?,
                kind,
                intensity,
            },
        })
    }
}

impl ExportedSociety {
    /// Empreintes des images utilisées : emblèmes des factions.
    pub fn used_images(&self) -> impl Iterator<Item = &str> {
        self.factions.iter().filter_map(|f| f.emblem.as_deref())
    }
}

/// Identifiant provisoire tiré d'une place, le temps d'une vérification.
fn provisional(place: usize) -> Uuid {
    Uuid::from_u128(place as u128 + 1)
}

/// La place qu'encode un identifiant provisoire.
fn place_of(uuid: Uuid) -> usize {
    (uuid.as_u128() - 1) as usize
}

fn short(name: &str) -> String {
    let name = name.trim();
    if name.chars().count() > 40 {
        format!("{}…", name.chars().take(40).collect::<String>())
    } else {
        name.to_owned()
    }
}

/// Vérifie le rôle d'un personnage. `locations` : nombre de lieux de
/// l'univers.
pub(crate) fn validate_role(
    role: ExportedRole,
    locations: usize,
    label: &str,
) -> Result<ExportedRole, ImportError> {
    if role.location.is_some_and(|l| l >= locations) {
        return invalid(format!("{label} : lieu introuvable."));
    }
    let normalized = CharacterRole {
        kind: role.kind,
        template: role.template,
        revealed: role.revealed,
        location: None,
        details: role.details,
    }
    .normalized()
    .map_err(|errors| ImportError::Invalid(format!("{label} — {}", describe(&errors))))?;
    Ok(ExportedRole {
        kind: normalized.kind,
        template: normalized.template,
        revealed: normalized.revealed,
        location: role.location,
        details: normalized.details,
    })
}

/// Vérifie le bloc `society` et en normalise les textes, avec les règles de
/// la saisie. `living` : pour chaque personnage de l'export, s'il peut
/// appartenir à une faction ou avoir des liens (pas un modèle) ; `locations` :
/// nombre de lieux de l'univers.
pub(crate) fn validate_society(
    society: ExportedSociety,
    keys: &HashSet<&str>,
    living: &[bool],
    locations: usize,
) -> Result<ExportedSociety, ImportError> {
    let alive = |place: usize| living.get(place).copied().unwrap_or(false);
    let faction_count = society.factions.len();
    let places = Places {
        faction: |p: usize| (p < faction_count).then(|| FactionId::from_uuid(provisional(p))),
        location: |p: usize| (p < locations).then(|| LocationId::from_uuid(provisional(p))),
        character: |p: usize| alive(p).then(|| CharacterId::from_uuid(provisional(p))),
    };
    let back = Places {
        faction: |id: FactionId| Some(place_of(id.as_uuid())),
        location: |id: LocationId| Some(place_of(id.as_uuid())),
        character: |id: CharacterId| Some(place_of(id.as_uuid())),
    };

    // Factions.
    if faction_count > FACTIONS_MAX {
        return invalid(format!("Trop de factions ({FACTIONS_MAX} au plus)."));
    }
    let mut masters = HashSet::new();
    let mut factions = Vec::with_capacity(faction_count);
    for (index, faction) in society.factions.into_iter().enumerate() {
        let label = format!("Faction {} (« {} »)", index + 1, short(&faction.name));
        check_image(keys, faction.emblem.as_ref(), &label)?;
        if faction.leader.is_some_and(|c| !alive(c))
            || faction.members.iter().any(|m| !alive(m.character))
        {
            return invalid(format!(
                "{label} : dirigeant ou membre introuvable (ou modèle de personnage)."
            ));
        }
        if let Some(place) = faction.territory.iter().find(|l| **l >= locations) {
            return invalid(format!("{label} : lieu n° {} introuvable.", place + 1));
        }
        let draft = FactionDraft {
            name: faction.name,
            kind: faction.kind,
            details: faction.details,
            leader: faction
                .leader
                .map(|c| CharacterId::from_uuid(provisional(c))),
            power: faction.power,
            stability: faction.stability,
            revealed: faction.revealed,
            members: faction
                .members
                .into_iter()
                .map(|m| FactionMember {
                    character: CharacterId::from_uuid(provisional(m.character)),
                    role: m.role,
                })
                .collect(),
            territory: faction
                .territory
                .iter()
                .map(|l| LocationId::from_uuid(provisional(*l)))
                .collect(),
        }
        .normalized()
        .map_err(|errors| ImportError::Invalid(format!("{label} — {}", describe(&errors))))?;
        let territory: Vec<usize> = draft
            .territory
            .iter()
            .map(|l| place_of(l.as_uuid()))
            .collect();
        for place in &territory {
            if !masters.insert(*place) {
                return invalid(format!(
                    "{label} : le lieu n° {} a déjà un maître (un lieu n'en a qu'un).",
                    place + 1
                ));
            }
        }
        factions.push(ExportedFaction {
            name: draft.name,
            kind: draft.kind,
            emblem: faction.emblem,
            details: draft.details,
            leader: draft.leader.map(|c| place_of(c.as_uuid())),
            power: draft.power,
            stability: draft.stability,
            revealed: draft.revealed,
            members: draft
                .members
                .into_iter()
                .map(|m| ExportedMember {
                    character: place_of(m.character.as_uuid()),
                    role: m.role,
                })
                .collect(),
            territory,
        });
    }

    // Relations : une par paire.
    let mut pairs = HashSet::new();
    let mut relations = Vec::with_capacity(society.relations.len());
    for (index, relation) in society.relations.into_iter().enumerate() {
        let label = format!("Relation {}", index + 1);
        if relation.a >= faction_count || relation.b >= faction_count {
            return invalid(format!("{label} : faction introuvable."));
        }
        if relation.a == relation.b {
            return invalid(format!(
                "{label} : une faction n'a pas de relation avec elle-même."
            ));
        }
        if !pairs.insert((relation.a.min(relation.b), relation.a.max(relation.b))) {
            return invalid(format!(
                "{label} : cette paire de factions figure deux fois."
            ));
        }
        if relation.known_by.iter().any(|c| !alive(*c)) {
            return invalid(format!("{label} : personnage introuvable."));
        }
        let terms = RelationTerms {
            standing: relation.standing,
            official: relation.official,
            value: relation.value,
            secrecy: relation.secrecy,
            known_by: relation
                .known_by
                .iter()
                .map(|c| CharacterId::from_uuid(provisional(*c)))
                .collect(),
            note: relation.note,
        }
        .normalized()
        .map_err(|errors| ImportError::Invalid(format!("{label} — {}", describe(&errors))))?;
        relations.push(ExportedRelation {
            a: relation.a,
            b: relation.b,
            standing: terms.standing,
            official: terms.official,
            value: terms.value,
            secrecy: terms.secrecy,
            known_by: terms
                .known_by
                .iter()
                .map(|c| place_of(c.as_uuid()))
                .collect(),
            note: terms.note,
        });
    }

    // Liens : un de chaque genre par paire orientée.
    if society.bonds.len() > BONDS_MAX {
        return invalid(format!("Trop de liens ({BONDS_MAX} au plus)."));
    }
    let mut seen = HashSet::new();
    let mut bonds = Vec::with_capacity(society.bonds.len());
    for (index, bond) in society.bonds.into_iter().enumerate() {
        let label = format!("Lien {}", index + 1);
        if !alive(bond.from) || !alive(bond.to) {
            return invalid(format!(
                "{label} : personnage introuvable (ou modèle de personnage)."
            ));
        }
        if !seen.insert((bond.from, bond.to, bond.kind)) {
            return invalid(format!("{label} : ce lien figure deux fois."));
        }
        let draft = BondDraft {
            from: CharacterId::from_uuid(provisional(bond.from)),
            to: CharacterId::from_uuid(provisional(bond.to)),
            kind: bond.kind,
            intensity: bond.intensity,
            secrecy: bond.secrecy,
            note: bond.note,
        }
        .normalized()
        .map_err(|errors| ImportError::Invalid(format!("{label} — {}", describe(&errors))))?;
        bonds.push(ExportedBond {
            note: draft.note,
            ..bond
        });
    }

    // Chronique.
    if society.events.len() > EVENTS_MAX {
        return invalid(format!("Trop d'événements ({EVENTS_MAX} au plus)."));
    }
    let mut events = Vec::with_capacity(society.events.len());
    for (index, event) in society.events.into_iter().enumerate() {
        let label = format!("Événement {} (« {} »)", index + 1, short(&event.title));
        let missing = || {
            ImportError::Invalid(format!(
                "{label} : faction, lieu ou personnage introuvable."
            ))
        };
        let applied = event.status == EventStatus::Applied;
        let mut befores = Vec::with_capacity(event.effects.len());
        let mut effects = Vec::with_capacity(event.effects.len());
        for applied_effect in &event.effects {
            let effect = applied_effect
                .effect
                .to_effect(&places)
                .ok_or_else(missing)?;
            let before = if applied {
                let before = applied_effect.before.ok_or_else(|| {
                    ImportError::Invalid(format!(
                        "{label} : un effet appliqué doit garder l'état qu'il a remplacé."
                    ))
                })?;
                let before = before.to_effect(&places).ok_or_else(missing)?;
                let before = match before {
                    Effect::Standing { a, b, standing } => {
                        let (a, b) = pair(a, b);
                        Effect::Standing { a, b, standing }
                    }
                    other => other,
                };
                if before.target() != effect.target() {
                    return invalid(format!(
                        "{label} : l'état remplacé ne porte pas sur la même chose que l'effet."
                    ));
                }
                Some(before)
            } else {
                None
            };
            befores.push(before);
            effects.push(effect);
        }
        let draft = WorldEventDraft {
            kind: event.kind,
            title: event.title,
            description: event.description,
            date: event.date,
            public: event.public,
            factions: event
                .factions
                .iter()
                .map(|f| (places.faction)(*f))
                .collect::<Option<_>>()
                .ok_or_else(missing)?,
            locations: event
                .locations
                .iter()
                .map(|l| (places.location)(*l))
                .collect::<Option<_>>()
                .ok_or_else(missing)?,
            characters: event
                .characters
                .iter()
                .map(|c| (places.character)(*c))
                .collect::<Option<_>>()
                .ok_or_else(missing)?,
            effects,
        }
        .normalized()
        .map_err(|errors| ImportError::Invalid(format!("{label} — {}", describe(&errors))))?;
        // La normalisation range les paires de factions : l'état remplacé
        // suit le même ordre.
        let to_places =
            |effect: &Effect| ExportedEffect::from_effect(effect, &back).ok_or_else(missing);
        let mut exported_effects = Vec::with_capacity(draft.effects.len());
        for (effect, before) in draft.effects.iter().zip(befores) {
            let applied = AppliedEffect {
                effect: effect.clone(),
                before,
            };
            exported_effects.push(ExportedAppliedEffect {
                effect: to_places(&applied.effect)?,
                before: applied.before.as_ref().map(to_places).transpose()?,
            });
        }
        events.push(ExportedEvent {
            kind: draft.kind,
            title: draft.title,
            description: draft.description,
            date: draft.date,
            public: draft.public,
            factions: draft
                .factions
                .iter()
                .map(|f| place_of(f.as_uuid()))
                .collect(),
            locations: draft
                .locations
                .iter()
                .map(|l| place_of(l.as_uuid()))
                .collect(),
            characters: draft
                .characters
                .iter()
                .map(|c| place_of(c.as_uuid()))
                .collect(),
            effects: exported_effects,
            status: event.status,
            origin: event.origin,
            rule: event
                .rule
                .filter(|_| event.origin == EventOrigin::Simulation),
            turn: event.turn,
            created_at: event.created_at,
        });
    }

    // Simulation.
    let simulation = society
        .simulation
        .map(|simulation| {
            let settings = simulation.settings.normalized().map_err(|errors| {
                ImportError::Invalid(format!("Simulation — {}", describe(&errors)))
            })?;
            Ok::<_, ImportError>(ExportedSimulation {
                settings,
                ..simulation
            })
        })
        .transpose()?;

    Ok(ExportedSociety {
        factions,
        relations,
        bonds,
        events,
        simulation,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(effects: Vec<ExportedAppliedEffect>, status: EventStatus) -> ExportedEvent {
        ExportedEvent {
            kind: EventKind::WarDeclared,
            title: "  La  guerre ".into(),
            description: String::new(),
            date: "An 3".into(),
            public: true,
            factions: vec![],
            locations: vec![],
            characters: vec![],
            effects,
            status,
            origin: EventOrigin::Gm,
            rule: Some(RuleKind::War),
            turn: None,
            created_at: "2026-12-10T12:00:00Z".parse().unwrap(),
        }
    }

    fn faction(name: &str) -> ExportedFaction {
        ExportedFaction {
            name: name.into(),
            kind: FactionKind::Kingdom,
            emblem: None,
            details: FactionDetails::default(),
            leader: Some(0),
            power: 50,
            stability: 50,
            revealed: true,
            members: vec![ExportedMember {
                character: 0,
                role: " roi ".into(),
            }],
            territory: vec![0],
        }
    }

    fn society() -> ExportedSociety {
        ExportedSociety {
            factions: vec![faction("Nord"), {
                let mut sud = faction("Sud");
                sud.leader = None;
                sud.members = vec![];
                sud.territory = vec![1];
                sud
            }],
            relations: vec![ExportedRelation {
                a: 1,
                b: 0,
                standing: Standing::AtWar,
                official: Some(Standing::AtWar),
                value: Some(-90),
                secrecy: Secrecy::Public,
                known_by: vec![0, 0],
                note: String::new(),
            }],
            bonds: vec![ExportedBond {
                from: 0,
                to: 1,
                kind: BondKind::Hatred,
                intensity: 4,
                secrecy: BondSecrecy::Public,
                note: " vieille haine ".into(),
            }],
            events: vec![event(
                vec![ExportedAppliedEffect {
                    effect: ExportedEffect::Standing {
                        a: 1,
                        b: 0,
                        standing: Some(Standing::AtWar),
                    },
                    before: Some(ExportedEffect::Standing {
                        a: 1,
                        b: 0,
                        standing: Some(Standing::Hostile),
                    }),
                }],
                EventStatus::Applied,
            )],
            simulation: Some(ExportedSimulation {
                settings: SimulationSettings::default(),
                turn: 4,
                last_tick: None,
            }),
        }
    }

    #[test]
    fn a_valid_society_is_normalized() {
        let checked = validate_society(society(), &HashSet::new(), &[true, true], 2).unwrap();
        assert_eq!(checked.factions[0].members[0].role, "roi");
        assert_eq!(checked.relations[0].known_by, vec![0]);
        assert_eq!(checked.relations[0].official, None);
        assert_eq!(checked.bonds[0].note, "vieille haine");
        let event = &checked.events[0];
        assert_eq!(event.title, "La guerre");
        assert_eq!(event.rule, None, "une règle ne vaut que pour la simulation");
        // Les factions visées par l'effet rejoignent les liens de l'événement.
        assert_eq!(event.factions.len(), 2);
        let (
            ExportedEffect::Standing { a, b, .. },
            Some(ExportedEffect::Standing { a: ba, b: bb, .. }),
        ) = (event.effects[0].effect, event.effects[0].before)
        else {
            panic!("effet inattendu");
        };
        assert_eq!((a, b), (ba, bb), "l'état remplacé suit l'ordre de l'effet");
    }

    #[test]
    fn references_are_checked() {
        let refused =
            |society: ExportedSociety, living: &[bool], locations: usize| match validate_society(
                society,
                &HashSet::new(),
                living,
                locations,
            ) {
                Err(ImportError::Invalid(message)) => message,
                other => panic!("refus attendu, obtenu {other:?}"),
            };
        // Un modèle ne dirige pas de faction.
        assert!(refused(society(), &[false, true], 2).contains("modèle"));
        // Lieu absent de l'univers.
        assert!(refused(society(), &[true, true], 1).contains("introuvable"));
        // Deux maîtres pour un lieu.
        let mut twice = society();
        twice.factions[1].territory = vec![0];
        assert!(refused(twice, &[true, true], 2).contains("maître"));
        // Un effet appliqué sans l'état qu'il a remplacé.
        let mut no_before = society();
        no_before.events[0].effects[0].before = None;
        assert!(refused(no_before, &[true, true], 2).contains("remplacé"));
        // Un effet qui vise une faction absente.
        let mut ghost = society();
        ghost.events[0].effects[0].effect = ExportedEffect::Power {
            faction: 9,
            value: 10,
        };
        assert!(refused(ghost, &[true, true], 2).contains("introuvable"));
        // Une image d'emblème absente du fichier.
        let mut emblem = society();
        emblem.factions[0].emblem = Some("abc".into());
        assert!(refused(emblem, &[true, true], 2).contains("image"));
    }

    #[test]
    fn proposed_events_drop_any_replaced_state() {
        let mut proposed = society();
        proposed.events[0].status = EventStatus::Proposed;
        let checked = validate_society(proposed, &HashSet::new(), &[true, true], 2).unwrap();
        assert_eq!(checked.events[0].effects[0].before, None);
    }

    #[test]
    fn roles_point_to_known_places() {
        let role = ExportedRole {
            kind: CharacterKind::Player,
            revealed: true,
            location: Some(3),
            ..ExportedRole::default()
        };
        assert!(validate_role(role.clone(), 2, "Personnage 1").is_err());
        let checked = validate_role(role, 4, "Personnage 1").unwrap();
        assert!(
            !checked.revealed,
            "un personnage joueur n'est pas « révélé »"
        );
    }
}
