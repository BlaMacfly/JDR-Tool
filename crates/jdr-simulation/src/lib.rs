//! Simulation du monde de JDR Tool.
//!
//! À chaque **tour**, le moteur regarde l'état du monde (factions, relations,
//! territoires) et propose des événements selon les règles que le MJ a
//! réglées ([`SimulationSettings`]) : une guerre entre factions hostiles, une
//! conquête, une crise dans une faction instable… Il ne modifie rien : ses
//! propositions ([`Proposal`]) passent par la même validation que les
//! événements du MJ, qui les applique ou non.
//!
//! - **Pas de hasard propre** : l'appelant fournit la source ([`Chance`]),
//!   comme pour les dés ; les tests en fournissent une scriptée.
//! - **Une faction, un événement par tour** : une faction concernée par une
//!   proposition (ou par un événement qui attend déjà une décision) est
//!   laissée en paix jusqu'au tour suivant. Les règles sont parcourues dans un
//!   ordre tiré au sort, pour qu'aucune ne passe toujours avant les autres.
//! - **Extensible** : un autre moteur (une intelligence artificielle, plus
//!   tard) n'aurait qu'à produire des [`Proposal`] à partir du même
//!   [`WorldSnapshot`].

use std::collections::{HashMap, HashSet};

use jdr_core::chronicle::{
    CONQUEST_MARGIN, COUP_MAX_STABILITY, CRISIS_MAX_STABILITY, CustomRule, Effect, EventKind,
    GROWTH_MIN_STABILITY, PEACE_MAX_STABILITY, REBELLION_MAX_STABILITY, RECOVERY_CEILING, RuleKind,
    SimulationSettings, WAR_MIN_POWER, WorldEventDraft,
};
use jdr_core::society::{GAUGE_MAX, Standing, pair};
use jdr_core::{CharacterId, Faction, FactionId, FactionKind, FactionRelation, LocationId};

/// Source de hasard d'un tour.
pub trait Chance {
    /// Vrai avec une probabilité de `percent` pour cent.
    fn below(&mut self, percent: u8) -> bool;
    /// Un indice entre 0 et `len - 1` ; `len` est au moins 1.
    fn pick(&mut self, len: usize) -> usize;
}

/// Une faction vue par la simulation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactionState {
    pub id: FactionId,
    pub name: String,
    pub kind: FactionKind,
    pub power: u8,
    pub stability: u8,
    pub leader: Option<CharacterId>,
    pub members: Vec<CharacterId>,
}

/// L'état du monde au début d'un tour.
#[derive(Debug, Clone, Default)]
pub struct WorldSnapshot {
    pub factions: Vec<FactionState>,
    /// Niveau réel des relations, une fois par paire.
    pub relations: Vec<(FactionId, FactionId, Standing)>,
    /// Maître de chaque lieu contrôlé.
    pub territory: Vec<(LocationId, FactionId)>,
    pub location_names: HashMap<LocationId, String>,
    pub character_names: HashMap<CharacterId, String>,
    /// Factions concernées par un événement qui attend une décision.
    pub busy: HashSet<FactionId>,
}

impl WorldSnapshot {
    /// L'état du monde d'après les factions et relations enregistrées.
    pub fn new(
        factions: &[Faction],
        relations: &[FactionRelation],
        location_names: HashMap<LocationId, String>,
        character_names: HashMap<CharacterId, String>,
        busy: HashSet<FactionId>,
    ) -> Self {
        Self {
            factions: factions
                .iter()
                .map(|f| FactionState {
                    id: f.id,
                    name: f.name.clone(),
                    kind: f.kind,
                    power: f.power,
                    stability: f.stability,
                    leader: f.leader,
                    members: f.members.iter().map(|m| m.character).collect(),
                })
                .collect(),
            relations: relations
                .iter()
                .map(|r| (r.a, r.b, r.terms.standing))
                .collect(),
            territory: factions
                .iter()
                .flat_map(|f| f.territory.iter().map(move |l| (*l, f.id)))
                .collect(),
            location_names,
            character_names,
            busy,
        }
    }
}

/// Un événement proposé par la simulation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    /// Règle intégrée qui l'a produit ; `None` : événement personnalisé.
    pub rule: Option<RuleKind>,
    pub event: WorldEventDraft,
}

/// Joue un tour : au plus `limit` propositions.
pub fn simulate(
    world: &WorldSnapshot,
    settings: &SimulationSettings,
    limit: usize,
    chance: &mut impl Chance,
) -> Vec<Proposal> {
    let mut state = Working::new(world);
    let mut proposals = Vec::new();
    if limit == 0 {
        return proposals;
    }
    let mut steps: Vec<Step> = settings
        .rules
        .iter()
        .filter(|r| r.enabled && r.chance > 0)
        .map(|r| Step::Rule(r.rule, r.chance))
        .chain(
            settings
                .custom
                .iter()
                .enumerate()
                .filter(|(_, c)| c.enabled && c.chance > 0)
                .map(|(index, _)| Step::Custom(index)),
        )
        .collect();
    shuffle(&mut steps, chance);
    for step in steps {
        match step {
            Step::Rule(rule, percent) => {
                let mut candidates = state.candidates(rule);
                shuffle(&mut candidates, chance);
                for candidate in candidates {
                    if proposals.len() >= limit {
                        return proposals;
                    }
                    if candidate.actors().iter().any(|f| state.busy.contains(f)) {
                        continue;
                    }
                    if !chance.below(percent) {
                        continue;
                    }
                    if let Some(event) = state.resolve(rule, candidate, chance) {
                        state.accept(&event, &candidate.actors());
                        proposals.push(Proposal {
                            rule: Some(rule),
                            event,
                        });
                    }
                }
            }
            Step::Custom(index) => {
                if proposals.len() >= limit {
                    return proposals;
                }
                let custom = &settings.custom[index];
                if !chance.below(custom.chance) {
                    continue;
                }
                if let Some(event) = state.custom(custom, chance) {
                    let actors = event.factions.clone();
                    state.accept(&event, &actors);
                    proposals.push(Proposal { rule: None, event });
                }
            }
        }
    }
    proposals
}

#[derive(Debug, Clone, Copy)]
enum Step {
    Rule(RuleKind, u8),
    Custom(usize),
}

/// Ce sur quoi une règle peut s'appliquer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Candidate {
    One(FactionId),
    /// Deux factions ; l'ordre compte pour certaines règles (l'agresseur
    /// d'abord).
    Two(FactionId, FactionId),
    /// Deux factions et leur ennemi commun.
    Allies(FactionId, FactionId, FactionId),
}

impl Candidate {
    /// Les factions que l'événement occupe pour le reste du tour.
    fn actors(self) -> Vec<FactionId> {
        match self {
            Self::One(a) => vec![a],
            Self::Two(a, b) | Self::Allies(a, b, _) => vec![a, b],
        }
    }
}

fn shuffle<T>(items: &mut [T], chance: &mut impl Chance) {
    for i in (1..items.len()).rev() {
        let j = chance.pick(i + 1).min(i);
        items.swap(i, j);
    }
}

fn shifted(value: u8, delta: i32) -> u8 {
    (i32::from(value) + delta).clamp(0, i32::from(GAUGE_MAX)) as u8
}

/// L'état du monde pendant le tour, mis à jour à chaque proposition.
struct Working<'a> {
    world: &'a WorldSnapshot,
    factions: HashMap<FactionId, FactionState>,
    /// Factions par nom : l'ordre de départ des candidats.
    order: Vec<FactionId>,
    relations: HashMap<(FactionId, FactionId), Standing>,
    territory: HashMap<LocationId, FactionId>,
    busy: HashSet<FactionId>,
}

impl<'a> Working<'a> {
    fn new(world: &'a WorldSnapshot) -> Self {
        let mut order: Vec<&FactionState> = world.factions.iter().collect();
        order.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
        Self {
            world,
            factions: world.factions.iter().map(|f| (f.id, f.clone())).collect(),
            order: order.into_iter().map(|f| f.id).collect(),
            relations: world
                .relations
                .iter()
                .map(|(a, b, s)| (pair(*a, *b), *s))
                .collect(),
            territory: world.territory.iter().copied().collect(),
            busy: world.busy.clone(),
        }
    }

    fn faction(&self, id: FactionId) -> &FactionState {
        &self.factions[&id]
    }

    fn name(&self, id: FactionId) -> &str {
        &self.faction(id).name
    }

    fn standing(&self, a: FactionId, b: FactionId) -> Option<Standing> {
        self.relations.get(&pair(a, b)).copied()
    }

    /// Paires (rangées par nom) de factions connues dont la relation vérifie
    /// `keep`.
    fn pairs(&self, keep: impl Fn(Standing) -> bool) -> Vec<(FactionId, FactionId)> {
        let mut pairs = Vec::new();
        for (i, a) in self.order.iter().enumerate() {
            for b in &self.order[i + 1..] {
                if let Some(standing) = self.standing(*a, *b)
                    && keep(standing)
                {
                    pairs.push((*a, *b));
                }
            }
        }
        pairs
    }

    fn at_war(&self, faction: FactionId) -> bool {
        self.order
            .iter()
            .any(|other| self.standing(faction, *other) == Some(Standing::AtWar))
    }

    fn has_enemy(&self, faction: FactionId) -> bool {
        self.order.iter().any(|other| {
            self.standing(faction, *other)
                .is_some_and(Standing::is_enmity)
        })
    }

    /// Lieux contrôlés par une faction, par nom.
    fn lands(&self, faction: FactionId) -> Vec<LocationId> {
        let mut lands: Vec<LocationId> = self
            .territory
            .iter()
            .filter(|(_, owner)| **owner == faction)
            .map(|(location, _)| *location)
            .collect();
        lands.sort_by(|a, b| self.place(*a).cmp(self.place(*b)).then(a.cmp(b)));
        lands
    }

    fn place(&self, location: LocationId) -> &str {
        self.world
            .location_names
            .get(&location)
            .map_or("un lieu", String::as_str)
    }

    fn person(&self, character: CharacterId) -> &str {
        self.world
            .character_names
            .get(&character)
            .map_or("Un inconnu", String::as_str)
    }

    fn singles(&self, keep: impl Fn(&FactionState) -> bool) -> Vec<Candidate> {
        self.order
            .iter()
            .filter(|id| keep(self.faction(**id)))
            .map(|id| Candidate::One(*id))
            .collect()
    }

    fn candidates(&self, rule: RuleKind) -> Vec<Candidate> {
        let two = |pairs: Vec<(FactionId, FactionId)>| -> Vec<Candidate> {
            pairs
                .into_iter()
                .map(|(a, b)| Candidate::Two(a, b))
                .collect()
        };
        match rule {
            RuleKind::Mobilization => two(self.pairs(|s| s == Standing::Hostile)),
            RuleKind::War => two(self
                .pairs(|s| s == Standing::Hostile)
                .into_iter()
                .filter(|(a, b)| {
                    self.faction(*a).power >= WAR_MIN_POWER
                        && self.faction(*b).power >= WAR_MIN_POWER
                })
                .collect()),
            RuleKind::WarToll => self.singles(|f| self.at_war(f.id)),
            RuleKind::Conquest => self
                .pairs(|s| s == Standing::AtWar)
                .into_iter()
                .flat_map(|(a, b)| [(a, b), (b, a)])
                .filter(|(attacker, defender)| {
                    let (attacker, defender) = (self.faction(*attacker), self.faction(*defender));
                    attacker.power >= defender.power.saturating_add(CONQUEST_MARGIN)
                        && !self.lands(defender.id).is_empty()
                })
                .map(|(a, b)| Candidate::Two(a, b))
                .collect(),
            RuleKind::Peace => two(self
                .pairs(|s| s == Standing::AtWar)
                .into_iter()
                .filter(|(a, b)| {
                    self.faction(*a).stability.min(self.faction(*b).stability)
                        <= PEACE_MAX_STABILITY
                })
                .collect()),
            RuleKind::Rupture => two(self.pairs(|s| s == Standing::Rival)),
            RuleKind::Alliance => two(self.pairs(|s| s == Standing::VeryFriendly)),
            RuleKind::Rapprochement => {
                let mut seen = HashSet::new();
                let mut found = Vec::new();
                for common in &self.order {
                    let foes: Vec<FactionId> = self
                        .order
                        .iter()
                        .copied()
                        .filter(|f| self.standing(*common, *f).is_some_and(Standing::is_enmity))
                        .collect();
                    for (i, a) in foes.iter().enumerate() {
                        for b in &foes[i + 1..] {
                            let open = matches!(
                                self.standing(*a, *b),
                                None | Some(Standing::Neutral | Standing::Wary)
                            );
                            if open && seen.insert(pair(*a, *b)) {
                                found.push(Candidate::Allies(*a, *b, *common));
                            }
                        }
                    }
                }
                found
            }
            RuleKind::Growth => self.singles(|f| {
                f.stability >= GROWTH_MIN_STABILITY && f.power < GAUGE_MAX && !self.at_war(f.id)
            }),
            RuleKind::Recovery => {
                self.singles(|f| f.stability < RECOVERY_CEILING && !self.at_war(f.id))
            }
            RuleKind::Crisis => self.singles(|f| f.stability <= CRISIS_MAX_STABILITY),
            RuleKind::Rebellion => self.singles(|f| {
                f.stability <= REBELLION_MAX_STABILITY && !self.lands(f.id).is_empty()
            }),
            RuleKind::Coup => {
                self.singles(|f| f.stability <= COUP_MAX_STABILITY && f.leader.is_some())
            }
            RuleKind::Assassination => self.singles(|f| f.leader.is_some() && self.has_enemy(f.id)),
        }
    }

    /// L'événement que produit une règle sur un candidat.
    fn resolve(
        &self,
        rule: RuleKind,
        candidate: Candidate,
        chance: &mut impl Chance,
    ) -> Option<WorldEventDraft> {
        let event =
            |kind: EventKind, title: String, description: String, public: bool| WorldEventDraft {
                kind,
                title,
                description,
                date: String::new(),
                public,
                factions: candidate.actors(),
                locations: Vec::new(),
                characters: Vec::new(),
                effects: Vec::new(),
            };
        let gauges = |faction: FactionId, power: i32, stability: i32| -> Vec<Effect> {
            let state = self.faction(faction);
            let mut effects = Vec::new();
            let new_power = shifted(state.power, power);
            if new_power != state.power {
                effects.push(Effect::Power {
                    faction,
                    value: new_power,
                });
            }
            let new_stability = shifted(state.stability, stability);
            if new_stability != state.stability {
                effects.push(Effect::Stability {
                    faction,
                    value: new_stability,
                });
            }
            effects
        };
        let standing = |a: FactionId, b: FactionId, standing: Standing| Effect::Standing {
            a,
            b,
            standing: Some(standing),
        };
        let draft = match (rule, candidate) {
            (RuleKind::Mobilization, Candidate::Two(a, b)) => {
                let (strong, weak) = if self.faction(a).power >= self.faction(b).power {
                    (a, b)
                } else {
                    (b, a)
                };
                let mut draft = event(
                    EventKind::WarPreparation,
                    format!(
                        "{} se prépare à la guerre contre {}",
                        self.name(strong),
                        self.name(weak)
                    ),
                    format!(
                        "Les forges tournent et les troupes se rassemblent : {} renforce son \
                         armée face à {}.",
                        self.name(strong),
                        self.name(weak)
                    ),
                    false,
                );
                draft.effects = gauges(strong, 5, 0);
                draft
            }
            (RuleKind::War, Candidate::Two(a, b)) => {
                let (strong, weak) = if self.faction(a).power >= self.faction(b).power {
                    (a, b)
                } else {
                    (b, a)
                };
                let mut draft = event(
                    EventKind::WarDeclared,
                    format!(
                        "{} déclare la guerre à {}",
                        self.name(strong),
                        self.name(weak)
                    ),
                    format!(
                        "Les tensions entre {} et {} dégénèrent en guerre ouverte.",
                        self.name(strong),
                        self.name(weak)
                    ),
                    true,
                );
                draft.effects = vec![standing(strong, weak, Standing::AtWar)];
                draft
            }
            (RuleKind::WarToll, Candidate::One(a)) => {
                let mut draft = event(
                    EventKind::Crisis,
                    format!("La guerre épuise {}", self.name(a)),
                    format!(
                        "Les combats coûtent cher à {} : les ressources s'amenuisent et la \
                         population s'inquiète.",
                        self.name(a)
                    ),
                    false,
                );
                draft.effects = gauges(a, -3, -5);
                draft
            }
            (RuleKind::Conquest, Candidate::Two(attacker, defender)) => {
                let lands = self.lands(defender);
                let location = *lands.get(chance.pick(lands.len().max(1)))?;
                let mut draft = event(
                    EventKind::Conquest,
                    format!(
                        "{} s'empare de {}",
                        self.name(attacker),
                        self.place(location)
                    ),
                    format!(
                        "Profitant de sa supériorité, {} prend {} à {}.",
                        self.name(attacker),
                        self.place(location),
                        self.name(defender)
                    ),
                    true,
                );
                draft.effects = vec![Effect::Territory {
                    location,
                    faction: Some(attacker),
                }];
                draft.effects.extend(gauges(attacker, 5, 0));
                draft.effects.extend(gauges(defender, -5, 0));
                draft
            }
            (RuleKind::Peace, Candidate::Two(a, b)) => {
                let mut draft = event(
                    EventKind::Treaty,
                    format!("Traité de paix entre {} et {}", self.name(a), self.name(b)),
                    "Épuisées, les deux parties signent une trêve. La méfiance demeure.".to_owned(),
                    true,
                );
                draft.effects = vec![standing(a, b, Standing::Hostile)];
                draft
            }
            (RuleKind::Rupture, Candidate::Two(a, b)) => {
                let mut draft = event(
                    EventKind::DiplomaticBreak,
                    format!(
                        "Rupture diplomatique entre {} et {}",
                        self.name(a),
                        self.name(b)
                    ),
                    format!(
                        "Les ambassadeurs sont rappelés : la rivalité entre {} et {} tourne à \
                         l'hostilité.",
                        self.name(a),
                        self.name(b)
                    ),
                    true,
                );
                draft.effects = vec![standing(a, b, Standing::Hostile)];
                draft
            }
            (RuleKind::Alliance, Candidate::Two(a, b)) => {
                let mut draft = event(
                    EventKind::Alliance,
                    format!("Alliance entre {} et {}", self.name(a), self.name(b)),
                    format!(
                        "{} et {} scellent une alliance.",
                        self.name(a),
                        self.name(b)
                    ),
                    true,
                );
                draft.effects = vec![standing(a, b, Standing::Allied)];
                draft
            }
            (RuleKind::Rapprochement, Candidate::Allies(a, b, common)) => {
                let now = self.standing(a, b).unwrap_or(Standing::Neutral);
                let mut draft = event(
                    EventKind::Rapprochement,
                    format!(
                        "{} et {} se rapprochent face à {}",
                        self.name(a),
                        self.name(b),
                        self.name(common)
                    ),
                    format!(
                        "Un ennemi commun, {}, rapproche {} et {}.",
                        self.name(common),
                        self.name(a),
                        self.name(b)
                    ),
                    false,
                );
                draft.factions.push(common);
                draft.effects = vec![standing(a, b, now.shifted(-1))];
                draft
            }
            (RuleKind::Growth, Candidate::One(a)) => {
                let mut draft = event(
                    EventKind::Influence,
                    format!("{} étend son influence", self.name(a)),
                    format!(
                        "Forte de sa stabilité, {} gagne en influence.",
                        self.name(a)
                    ),
                    false,
                );
                draft.effects = gauges(a, 5, 0);
                draft
            }
            (RuleKind::Recovery, Candidate::One(a)) => {
                let mut draft = event(
                    EventKind::Recovery,
                    format!("Apaisement au sein de {}", self.name(a)),
                    format!(
                        "Les tensions s'apaisent : {} retrouve un peu de stabilité.",
                        self.name(a)
                    ),
                    false,
                );
                draft.effects = gauges(a, 0, 5);
                draft
            }
            (RuleKind::Crisis, Candidate::One(a)) => {
                let mut draft = event(
                    EventKind::Crisis,
                    format!("Crise au sein de {}", self.name(a)),
                    format!("Troubles, disette et querelles minent {}.", self.name(a)),
                    false,
                );
                draft.effects = gauges(a, -5, -10);
                draft
            }
            (RuleKind::Rebellion, Candidate::One(a)) => {
                let lands = self.lands(a);
                let location = *lands.get(chance.pick(lands.len().max(1)))?;
                let mut draft = event(
                    EventKind::Rebellion,
                    format!(
                        "{} se soulève contre {}",
                        self.place(location),
                        self.name(a)
                    ),
                    format!(
                        "{} rejette l'autorité de {} et proclame son indépendance.",
                        self.place(location),
                        self.name(a)
                    ),
                    true,
                );
                draft.effects = vec![Effect::Territory {
                    location,
                    faction: None,
                }];
                draft.effects.extend(gauges(a, -10, 0));
                draft
            }
            (RuleKind::Coup, Candidate::One(a)) => {
                let faction = self.faction(a);
                let fallen = faction.leader?;
                let rivals: Vec<CharacterId> = faction
                    .members
                    .iter()
                    .copied()
                    .filter(|m| *m != fallen)
                    .collect();
                let successor = if rivals.is_empty() {
                    None
                } else {
                    Some(rivals[chance.pick(rivals.len()).min(rivals.len() - 1)])
                };
                let description = match successor {
                    Some(new) => format!(
                        "{} renverse {} et prend la tête de {}.",
                        self.person(new),
                        self.person(fallen),
                        self.name(a)
                    ),
                    None => format!(
                        "{} est renversé : {} se retrouve sans dirigeant.",
                        self.person(fallen),
                        self.name(a)
                    ),
                };
                let mut draft = event(
                    EventKind::Coup,
                    format!("Coup d'État au sein de {}", self.name(a)),
                    description,
                    true,
                );
                draft.characters.push(fallen);
                draft.effects = vec![Effect::Leader {
                    faction: a,
                    leader: successor,
                }];
                draft.effects.extend(gauges(a, 0, 10));
                draft
            }
            (RuleKind::Assassination, Candidate::One(a)) => {
                let victim = self.faction(a).leader?;
                let mut draft = event(
                    EventKind::Assassination,
                    format!("Assassinat du dirigeant de {}", self.name(a)),
                    format!(
                        "{}, à la tête de {}, est assassiné.",
                        self.person(victim),
                        self.name(a)
                    ),
                    true,
                );
                draft.characters.push(victim);
                draft.effects = vec![Effect::Leader {
                    faction: a,
                    leader: None,
                }];
                draft.effects.extend(gauges(a, 0, -15));
                draft
            }
            _ => return None,
        };
        if draft.effects.is_empty() {
            return None;
        }
        finish(draft)
    }

    /// L'événement personnalisé, sur une faction tirée au sort.
    fn custom(&self, rule: &CustomRule, chance: &mut impl Chance) -> Option<WorldEventDraft> {
        let targets: Vec<FactionId> = self
            .order
            .iter()
            .copied()
            .filter(|f| !self.busy.contains(f))
            .filter(|f| rule.target.is_none_or(|kind| self.faction(*f).kind == kind))
            .collect();
        if targets.is_empty() {
            return None;
        }
        let target = targets[chance.pick(targets.len()).min(targets.len() - 1)];
        let name = self.name(target);
        let state = self.faction(target);
        let mut effects = Vec::new();
        let power = shifted(state.power, i32::from(rule.power));
        if power != state.power {
            effects.push(Effect::Power {
                faction: target,
                value: power,
            });
        }
        let stability = shifted(state.stability, i32::from(rule.stability));
        if stability != state.stability {
            effects.push(Effect::Stability {
                faction: target,
                value: stability,
            });
        }
        finish(WorldEventDraft {
            kind: rule.kind,
            title: rule.title.replace("{faction}", name),
            description: rule.description.replace("{faction}", name),
            date: String::new(),
            public: false,
            factions: vec![target],
            locations: Vec::new(),
            characters: Vec::new(),
            effects,
        })
    }

    /// Tient compte d'une proposition pour la suite du tour.
    fn accept(&mut self, event: &WorldEventDraft, actors: &[FactionId]) {
        for effect in &event.effects {
            match *effect {
                Effect::Standing { a, b, standing } => match standing {
                    Some(standing) => {
                        self.relations.insert(pair(a, b), standing);
                    }
                    None => {
                        self.relations.remove(&pair(a, b));
                    }
                },
                Effect::Territory { location, faction } => match faction {
                    Some(faction) => {
                        self.territory.insert(location, faction);
                    }
                    None => {
                        self.territory.remove(&location);
                    }
                },
                Effect::Leader { faction, leader } => {
                    if let Some(state) = self.factions.get_mut(&faction) {
                        state.leader = leader;
                    }
                }
                Effect::Power { faction, value } => {
                    if let Some(state) = self.factions.get_mut(&faction) {
                        state.power = value;
                    }
                }
                Effect::Stability { faction, value } => {
                    if let Some(state) = self.factions.get_mut(&faction) {
                        state.stability = value;
                    }
                }
                Effect::Bond { .. } => {}
            }
        }
        self.busy.extend(actors.iter().copied());
    }
}

/// Valide une proposition. Les textes produits restent dans les limites : un
/// nom très long pourrait déborder du titre, qui est alors coupé.
fn finish(mut draft: WorldEventDraft) -> Option<WorldEventDraft> {
    let max = jdr_core::chronicle::EVENT_TITLE_MAX_CHARS;
    if draft.title.chars().count() > max {
        draft.title = draft.title.chars().take(max - 1).collect::<String>() + "…";
    }
    draft.normalized().ok()
}

#[cfg(test)]
mod tests {
    use jdr_core::chronicle::RuleSetting;
    use uuid::Uuid;

    use super::*;

    fn id<T: std::str::FromStr>(n: u128) -> T
    where
        T::Err: std::fmt::Debug,
    {
        Uuid::from_u128(n).to_string().parse().unwrap()
    }

    /// Tout réussit, et le premier choix est toujours pris.
    struct Always;

    impl Chance for Always {
        fn below(&mut self, _: u8) -> bool {
            true
        }
        fn pick(&mut self, _: usize) -> usize {
            0
        }
    }

    /// Réussit seulement sous `threshold` pour cent.
    struct Threshold(u8);

    impl Chance for Threshold {
        fn below(&mut self, percent: u8) -> bool {
            percent >= self.0
        }
        fn pick(&mut self, _: usize) -> usize {
            0
        }
    }

    fn faction(n: u128, name: &str, power: u8, stability: u8) -> FactionState {
        FactionState {
            id: id(n),
            name: name.to_owned(),
            kind: FactionKind::Kingdom,
            power,
            stability,
            leader: None,
            members: vec![],
        }
    }

    /// Seulement ces règles, à 100 %.
    fn only(rules: &[RuleKind]) -> SimulationSettings {
        SimulationSettings {
            enabled: true,
            rules: RuleKind::ALL
                .into_iter()
                .map(|rule| RuleSetting {
                    rule,
                    enabled: rules.contains(&rule),
                    chance: 100,
                })
                .collect(),
            ..Default::default()
        }
    }

    fn world(factions: Vec<FactionState>, relations: &[(u128, u128, Standing)]) -> WorldSnapshot {
        WorldSnapshot {
            factions,
            relations: relations
                .iter()
                .map(|(a, b, s)| (id(*a), id(*b), *s))
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn hostile_and_strong_factions_go_to_war() {
        let world = world(
            vec![
                faction(1, "Arcadie", 60, 50),
                faction(2, "Bréhant", 40, 50),
                faction(3, "Cendre", 10, 50),
            ],
            &[(1, 2, Standing::Hostile), (2, 3, Standing::Hostile)],
        );
        let proposals = simulate(&world, &only(&[RuleKind::War]), 10, &mut Always);
        assert_eq!(proposals.len(), 1, "Cendre est trop faible");
        let event = &proposals[0].event;
        assert_eq!(event.title, "Arcadie déclare la guerre à Bréhant");
        assert_eq!(event.kind, EventKind::WarDeclared);
        assert!(event.public);
        let (a, b) = pair(id(1), id(2));
        assert_eq!(
            event.effects,
            vec![Effect::Standing {
                a,
                b,
                standing: Some(Standing::AtWar)
            }]
        );
        assert_eq!(proposals[0].rule, Some(RuleKind::War));
    }

    #[test]
    fn nothing_happens_when_the_dice_say_no_or_rules_are_off() {
        let world = world(
            vec![faction(1, "A", 60, 10), faction(2, "B", 60, 10)],
            &[(1, 2, Standing::Hostile)],
        );
        let settings = SimulationSettings {
            enabled: true,
            ..Default::default()
        };
        // Toutes les chances par défaut sont sous 100 % : rien ne passe.
        assert!(simulate(&world, &settings, 10, &mut Threshold(100)).is_empty());
        assert!(simulate(&world, &only(&[]), 10, &mut Always).is_empty());
        assert!(simulate(&world, &only(&[RuleKind::War]), 0, &mut Always).is_empty());
    }

    #[test]
    fn a_faction_has_at_most_one_event_per_turn_and_busy_ones_are_left_alone() {
        let world = world(
            vec![faction(1, "A", 50, 10), faction(2, "B", 50, 60)],
            &[(1, 2, Standing::AtWar)],
        );
        let settings = only(&[
            RuleKind::WarToll,
            RuleKind::Crisis,
            RuleKind::Coup,
            RuleKind::Peace,
        ]);
        let proposals = simulate(&world, &settings, 10, &mut Always);
        let mut seen = HashSet::new();
        for proposal in &proposals {
            for faction in &proposal.event.factions {
                assert!(seen.insert(*faction), "{}", proposal.event.title);
            }
        }
        assert!(!proposals.is_empty());

        let mut busy = world.clone();
        busy.busy = HashSet::from([id(1), id(2)]);
        assert!(simulate(&busy, &settings, 10, &mut Always).is_empty());
    }

    #[test]
    fn the_limit_caps_a_turn() {
        let factions = (1..=6)
            .map(|n| faction(n, &format!("F{n}"), 50, 70))
            .collect();
        let world = world(factions, &[]);
        let proposals = simulate(&world, &only(&[RuleKind::Growth]), 4, &mut Always);
        assert_eq!(proposals.len(), 4);
        for proposal in &proposals {
            assert_eq!(proposal.event.kind, EventKind::Influence);
            assert!(matches!(
                proposal.event.effects[..],
                [Effect::Power { value: 55, .. }]
            ));
        }
    }

    #[test]
    fn a_stronger_side_conquers_a_place_of_the_weaker() {
        let mut world = world(
            vec![faction(1, "Arcadie", 70, 50), faction(2, "Bréhant", 40, 50)],
            &[(1, 2, Standing::AtWar)],
        );
        world.territory = vec![(id(10), id(2)), (id(11), id(2))];
        world.location_names = HashMap::from([
            (id(10), "Valdor".to_owned()),
            (id(11), "Aubépine".to_owned()),
        ]);
        let proposals = simulate(&world, &only(&[RuleKind::Conquest]), 10, &mut Always);
        assert_eq!(proposals.len(), 1);
        let event = &proposals[0].event;
        // Premier lieu par nom.
        assert_eq!(event.title, "Arcadie s'empare de Aubépine");
        assert_eq!(event.locations, vec![id::<LocationId>(11)]);
        assert!(event.effects.contains(&Effect::Territory {
            location: id(11),
            faction: Some(id(1))
        }));
        assert!(event.effects.contains(&Effect::Power {
            faction: id(2),
            value: 35
        }));
    }

    #[test]
    fn a_coup_puts_another_member_in_charge() {
        let mut shaky = faction(1, "Arcadie", 50, 10);
        shaky.leader = Some(id(20));
        shaky.members = vec![id(20), id(21)];
        let mut world = world(vec![shaky], &[]);
        world.character_names =
            HashMap::from([(id(20), "Aldric".to_owned()), (id(21), "Brune".to_owned())]);
        let proposals = simulate(&world, &only(&[RuleKind::Coup]), 10, &mut Always);
        let event = &proposals[0].event;
        assert_eq!(
            event.description,
            "Brune renverse Aldric et prend la tête de Arcadie."
        );
        assert!(event.effects.contains(&Effect::Leader {
            faction: id(1),
            leader: Some(id(21))
        }));
        assert!(event.effects.contains(&Effect::Stability {
            faction: id(1),
            value: 20
        }));
        assert!(event.characters.contains(&id(20)));
    }

    #[test]
    fn a_common_enemy_brings_two_factions_together() {
        let world = world(
            vec![
                faction(1, "A", 50, 50),
                faction(2, "B", 50, 50),
                faction(3, "C", 50, 50),
            ],
            &[(1, 3, Standing::AtWar), (2, 3, Standing::Hostile)],
        );
        let proposals = simulate(&world, &only(&[RuleKind::Rapprochement]), 10, &mut Always);
        assert_eq!(proposals.len(), 1);
        let event = &proposals[0].event;
        assert_eq!(event.title, "A et B se rapprochent face à C");
        let (a, b) = pair(id(1), id(2));
        assert_eq!(
            event.effects,
            vec![Effect::Standing {
                a,
                b,
                standing: Some(Standing::Friendly)
            }]
        );
        assert!(event.factions.contains(&id(3)));
    }

    #[test]
    fn custom_events_name_their_target_and_stay_within_bounds() {
        let mut guild = faction(2, "Guilde des Lames", 98, 50);
        guild.kind = FactionKind::Guild;
        let world = world(vec![faction(1, "Royaume", 50, 50), guild], &[]);
        let settings = SimulationSettings {
            custom: vec![CustomRule {
                title: "Pénurie de fer pour {faction}".to_owned(),
                kind: EventKind::Shortage,
                description: "{faction} manque de fer.".to_owned(),
                target: Some(FactionKind::Guild),
                chance: 100,
                power: 10,
                stability: -20,
                enabled: true,
            }],
            ..only(&[])
        };
        let proposals = simulate(&world, &settings, 10, &mut Always);
        assert_eq!(proposals.len(), 1);
        let event = &proposals[0].event;
        assert_eq!(event.title, "Pénurie de fer pour Guilde des Lames");
        assert_eq!(event.description, "Guilde des Lames manque de fer.");
        assert_eq!(proposals[0].rule, None);
        assert_eq!(
            event.effects,
            vec![
                Effect::Power {
                    faction: id(2),
                    value: 100
                },
                Effect::Stability {
                    faction: id(2),
                    value: 30
                }
            ]
        );
    }

    #[test]
    fn a_snapshot_reads_factions_and_relations() {
        use jdr_core::{FactionDetails, FactionMember, RelationTerms};
        let factions = vec![Faction {
            id: id(1),
            name: "Arcadie".to_owned(),
            kind: FactionKind::Kingdom,
            emblem: None,
            details: FactionDetails::default(),
            leader: Some(id(20)),
            power: 70,
            stability: 40,
            revealed: false,
            members: vec![FactionMember {
                character: id(20),
                role: String::new(),
            }],
            territory: vec![id(10)],
        }];
        let relations = vec![FactionRelation {
            a: id(1),
            b: id(2),
            terms: RelationTerms::new(Standing::Rival),
        }];
        let world = WorldSnapshot::new(
            &factions,
            &relations,
            HashMap::new(),
            HashMap::new(),
            HashSet::new(),
        );
        assert_eq!(world.factions[0].members, vec![id::<CharacterId>(20)]);
        assert_eq!(world.territory, vec![(id(10), id(1))]);
        assert_eq!(world.relations, vec![(id(1), id(2), Standing::Rival)]);
    }
}
