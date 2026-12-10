-- Magie, états et règles personnalisées (phase 6).
--
-- Les règles du moteur (conditions et formules) sont gardées en JSON, dans
-- l'enveloppe versionnée de `jdr-rules` : {"version": 1, "rule": {...}}. Elles
-- désignent statistiques, rangs, compétences, écoles, objets et états par
-- leur identifiant ; une chose supprimée depuis rend le test qui la désigne
-- impossible à remplir.

-- Condition pour atteindre un rang (« peut progresser »).
ALTER TABLE ranks ADD COLUMN condition TEXT;

-- Écoles de magie. Une échelle de maîtrise utilisée ne se supprime pas
-- (comme celles des compétences).
CREATE TABLE magic_schools (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    name        TEXT NOT NULL CHECK (name <> ''),
    family      TEXT NOT NULL DEFAULT '',
    description TEXT NOT NULL DEFAULT '',
    origin      TEXT NOT NULL DEFAULT '',
    rules       TEXT NOT NULL DEFAULT '',
    image_id    TEXT REFERENCES assets (id) ON DELETE SET NULL,
    scale_id    TEXT REFERENCES rank_scales (id),
    stat_id     TEXT REFERENCES stat_definitions (id) ON DELETE SET NULL,
    access      TEXT,
    access_note TEXT NOT NULL DEFAULT '',
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);
CREATE INDEX idx_magic_schools_campaign ON magic_schools (campaign_id);
CREATE INDEX idx_magic_schools_scale ON magic_schools (scale_id);
CREATE INDEX idx_magic_schools_stat ON magic_schools (stat_id);
CREATE INDEX idx_magic_schools_image ON magic_schools (image_id);

-- Sorts, rangés dans leur école. Un rang supprimé laisse le sort sans rang
-- requis.
CREATE TABLE spells (
    id           TEXT PRIMARY KEY NOT NULL,
    campaign_id  TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    school_id    TEXT NOT NULL REFERENCES magic_schools (id) ON DELETE CASCADE,
    name         TEXT NOT NULL CHECK (name <> ''),
    icon         TEXT NOT NULL DEFAULT '',
    description  TEXT NOT NULL DEFAULT '',
    rank_id      TEXT REFERENCES ranks (id) ON DELETE SET NULL,
    cost         TEXT NOT NULL DEFAULT '',
    range_text   TEXT NOT NULL DEFAULT '',
    duration     TEXT NOT NULL DEFAULT '',
    casting_time TEXT NOT NULL DEFAULT '',
    effect       TEXT NOT NULL DEFAULT '',
    roll         TEXT,
    conditions   TEXT,
    restrictions TEXT NOT NULL DEFAULT '',
    created_at   TEXT NOT NULL,
    updated_at   TEXT NOT NULL
);
CREATE INDEX idx_spells_campaign ON spells (campaign_id);
CREATE INDEX idx_spells_school ON spells (school_id);
CREATE INDEX idx_spells_rank ON spells (rank_id);

-- Écoles pratiquées par un personnage, avec sa maîtrise.
CREATE TABLE character_schools (
    character_id TEXT NOT NULL REFERENCES characters (id) ON DELETE CASCADE,
    school_id    TEXT NOT NULL REFERENCES magic_schools (id) ON DELETE CASCADE,
    rank_id      TEXT REFERENCES ranks (id) ON DELETE SET NULL,
    value        INTEGER,
    updated_at   TEXT NOT NULL,
    PRIMARY KEY (character_id, school_id)
);
CREATE INDEX idx_character_schools_school ON character_schools (school_id);
CREATE INDEX idx_character_schools_rank ON character_schools (rank_id);

-- Sorts connus d'un personnage, dans l'ordre où le MJ les a rangés.
CREATE TABLE character_spells (
    character_id TEXT NOT NULL REFERENCES characters (id) ON DELETE CASCADE,
    spell_id     TEXT NOT NULL REFERENCES spells (id) ON DELETE CASCADE,
    position     INTEGER NOT NULL,
    note         TEXT NOT NULL DEFAULT '',
    updated_at   TEXT NOT NULL,
    PRIMARY KEY (character_id, spell_id)
);
CREATE INDEX idx_character_spells_spell ON character_spells (spell_id);

-- États personnalisés (empoisonné, béni…).
CREATE TABLE state_definitions (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    kind        TEXT NOT NULL CHECK (kind IN ('ailment', 'blessing', 'curse', 'other')),
    name        TEXT NOT NULL CHECK (name <> ''),
    icon        TEXT NOT NULL DEFAULT '',
    color       TEXT NOT NULL DEFAULT '',
    description TEXT NOT NULL DEFAULT '',
    duration    TEXT NOT NULL DEFAULT '',
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);
CREATE INDEX idx_state_definitions_campaign ON state_definitions (campaign_id);

-- Effets d'un état sur les statistiques (comme ceux d'un objet).
CREATE TABLE state_modifiers (
    state_id TEXT NOT NULL REFERENCES state_definitions (id) ON DELETE CASCADE,
    stat_id  TEXT NOT NULL REFERENCES stat_definitions (id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    ranks    INTEGER NOT NULL CHECK (ranks BETWEEN -10 AND 10),
    value    INTEGER NOT NULL CHECK (value BETWEEN -1000000 AND 1000000),
    PRIMARY KEY (state_id, stat_id)
);
CREATE INDEX idx_state_modifiers_stat ON state_modifiers (stat_id);

-- États posés sur un personnage.
CREATE TABLE character_states (
    character_id TEXT NOT NULL REFERENCES characters (id) ON DELETE CASCADE,
    state_id     TEXT NOT NULL REFERENCES state_definitions (id) ON DELETE CASCADE,
    position     INTEGER NOT NULL,
    note         TEXT NOT NULL DEFAULT '',
    updated_at   TEXT NOT NULL,
    PRIMARY KEY (character_id, state_id)
);
CREATE INDEX idx_character_states_state ON character_states (state_id);
