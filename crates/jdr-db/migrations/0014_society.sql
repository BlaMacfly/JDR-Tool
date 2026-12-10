-- Monde vivant (phase 5) : PNJ et créatures, factions, relations entre
-- factions, liens entre personnages, événements et simulation du monde.

-- Les PNJ, monstres, créatures, ennemis et boss sont des personnages d'un
-- autre genre : même fiche, mêmes statistiques, compétences et inventaire.
-- `template` : modèle servant à créer des personnages semblables ;
-- `revealed` : connu des joueurs (hors personnages joueurs) ; `npc` : JSON
-- validé par `jdr_core::NpcDetails` (comportement, répliques, danger).
ALTER TABLE characters ADD COLUMN kind TEXT NOT NULL DEFAULT 'player'
    CHECK (kind IN ('player', 'npc', 'merchant', 'inhabitant', 'guard', 'noble', 'ruler',
                    'monster', 'creature', 'enemy', 'boss'));
ALTER TABLE characters ADD COLUMN template INTEGER NOT NULL DEFAULT 0
    CHECK (template IN (0, 1));
ALTER TABLE characters ADD COLUMN revealed INTEGER NOT NULL DEFAULT 0
    CHECK (revealed IN (0, 1));
ALTER TABLE characters ADD COLUMN location_id TEXT REFERENCES locations (id) ON DELETE SET NULL;
ALTER TABLE characters ADD COLUMN npc TEXT NOT NULL DEFAULT '{}';

CREATE INDEX idx_characters_location ON characters (location_id);

-- Factions. `details` : JSON validé par `jdr_core::FactionDetails`.
CREATE TABLE factions (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    name        TEXT NOT NULL CHECK (name <> ''),
    kind        TEXT NOT NULL CHECK (kind IN ('kingdom', 'empire', 'guild', 'organization',
                    'army', 'religion', 'noble_house', 'people', 'civilization',
                    'corporation', 'criminal', 'other')),
    emblem_id   TEXT REFERENCES assets (id) ON DELETE SET NULL,
    details     TEXT NOT NULL DEFAULT '{}',
    leader_id   TEXT REFERENCES characters (id) ON DELETE SET NULL,
    power       INTEGER NOT NULL DEFAULT 50 CHECK (power BETWEEN 0 AND 100),
    stability   INTEGER NOT NULL DEFAULT 50 CHECK (stability BETWEEN 0 AND 100),
    revealed    INTEGER NOT NULL DEFAULT 0 CHECK (revealed IN (0, 1)),
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE INDEX idx_factions_campaign ON factions (campaign_id, name);
CREATE INDEX idx_factions_emblem ON factions (emblem_id);
CREATE INDEX idx_factions_leader ON factions (leader_id);

-- Membres d'une faction, dans l'ordre choisi.
CREATE TABLE faction_members (
    faction_id   TEXT NOT NULL REFERENCES factions (id) ON DELETE CASCADE,
    character_id TEXT NOT NULL REFERENCES characters (id) ON DELETE CASCADE,
    position     INTEGER NOT NULL,
    role         TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (faction_id, character_id)
);

CREATE INDEX idx_faction_members_character ON faction_members (character_id);

-- Territoire : un lieu n'a qu'un maître.
CREATE TABLE faction_territories (
    location_id TEXT PRIMARY KEY NOT NULL REFERENCES locations (id) ON DELETE CASCADE,
    faction_id  TEXT NOT NULL REFERENCES factions (id) ON DELETE CASCADE
);

CREATE INDEX idx_faction_territories_faction ON faction_territories (faction_id);

-- Relations entre factions, une fois par paire (`faction_a < faction_b`).
CREATE TABLE faction_relations (
    faction_a  TEXT NOT NULL REFERENCES factions (id) ON DELETE CASCADE,
    faction_b  TEXT NOT NULL REFERENCES factions (id) ON DELETE CASCADE,
    standing   TEXT NOT NULL CHECK (standing IN ('allied', 'very_friendly', 'friendly',
                   'neutral', 'wary', 'rival', 'hostile', 'at_war')),
    official   TEXT CHECK (official IS NULL OR official IN ('allied', 'very_friendly',
                   'friendly', 'neutral', 'wary', 'rival', 'hostile', 'at_war')),
    value      INTEGER CHECK (value IS NULL OR value BETWEEN -100 AND 100),
    secrecy    TEXT NOT NULL DEFAULT 'public' CHECK (secrecy IN ('public', 'secret', 'gm_only')),
    note       TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL,
    PRIMARY KEY (faction_a, faction_b),
    CHECK (faction_a < faction_b)
);

CREATE INDEX idx_faction_relations_b ON faction_relations (faction_b);

-- Personnages qui connaissent la vérité d'une relation.
CREATE TABLE faction_relation_witnesses (
    faction_a    TEXT NOT NULL,
    faction_b    TEXT NOT NULL,
    character_id TEXT NOT NULL REFERENCES characters (id) ON DELETE CASCADE,
    PRIMARY KEY (faction_a, faction_b, character_id),
    FOREIGN KEY (faction_a, faction_b)
        REFERENCES faction_relations (faction_a, faction_b) ON DELETE CASCADE
);

CREATE INDEX idx_faction_relation_witnesses_character ON faction_relation_witnesses (character_id);

-- Liens orientés entre personnages : `from_id` éprouve `kind` envers `to_id`.
CREATE TABLE character_bonds (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    from_id     TEXT NOT NULL REFERENCES characters (id) ON DELETE CASCADE,
    to_id       TEXT NOT NULL REFERENCES characters (id) ON DELETE CASCADE,
    kind        TEXT NOT NULL CHECK (kind IN ('friendship', 'love', 'rivalry', 'trust',
                    'distrust', 'respect', 'hatred', 'loyalty', 'debt', 'betrayal',
                    'kinship')),
    intensity   INTEGER NOT NULL CHECK (intensity BETWEEN 1 AND 5),
    secrecy     TEXT NOT NULL DEFAULT 'public' CHECK (secrecy IN ('public', 'private', 'gm_only')),
    note        TEXT NOT NULL DEFAULT '',
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL,
    UNIQUE (from_id, to_id, kind),
    CHECK (from_id <> to_id)
);

CREATE INDEX idx_character_bonds_campaign ON character_bonds (campaign_id);
CREATE INDEX idx_character_bonds_to ON character_bonds (to_id);

-- Événements du monde. `effects` : JSON, liste de `jdr_core::AppliedEffect`
-- (l'effet et l'état trouvé à son application) ; les cibles qui y sont
-- nommées peuvent avoir été supprimées depuis.
CREATE TABLE world_events (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    kind        TEXT NOT NULL CHECK (kind <> ''),
    title       TEXT NOT NULL CHECK (title <> ''),
    description TEXT NOT NULL DEFAULT '',
    date        TEXT NOT NULL DEFAULT '',
    public      INTEGER NOT NULL DEFAULT 0 CHECK (public IN (0, 1)),
    effects     TEXT NOT NULL DEFAULT '[]',
    status      TEXT NOT NULL CHECK (status IN ('proposed', 'applied', 'narrative',
                    'cancelled', 'rejected')),
    origin      TEXT NOT NULL CHECK (origin IN ('gm', 'simulation')),
    rule        TEXT,
    turn        INTEGER,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE INDEX idx_world_events_campaign ON world_events (campaign_id, created_at);

-- Factions, lieux et personnages liés à un événement (un seul par ligne).
CREATE TABLE world_event_links (
    event_id     TEXT NOT NULL REFERENCES world_events (id) ON DELETE CASCADE,
    position     INTEGER NOT NULL,
    faction_id   TEXT REFERENCES factions (id) ON DELETE CASCADE,
    location_id  TEXT REFERENCES locations (id) ON DELETE CASCADE,
    character_id TEXT REFERENCES characters (id) ON DELETE CASCADE,
    CHECK ((faction_id IS NOT NULL) + (location_id IS NOT NULL)
           + (character_id IS NOT NULL) = 1)
);

CREATE INDEX idx_world_event_links_event ON world_event_links (event_id, position);
CREATE INDEX idx_world_event_links_faction ON world_event_links (faction_id);
CREATE INDEX idx_world_event_links_location ON world_event_links (location_id);
CREATE INDEX idx_world_event_links_character ON world_event_links (character_id);

-- Simulation du monde d'une campagne ; sans ligne, les réglages par défaut
-- (hors service). `settings` : JSON validé par
-- `jdr_core::SimulationSettings` ; `scheduled_since` : depuis quand les tours
-- automatiques sont prévus (mise en service, reprise, nouvel intervalle).
CREATE TABLE world_simulations (
    campaign_id     TEXT PRIMARY KEY NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    settings        TEXT NOT NULL,
    turn            INTEGER NOT NULL DEFAULT 0 CHECK (turn >= 0),
    scheduled_since TEXT,
    last_tick_at    TEXT,
    updated_at      TEXT NOT NULL
);
