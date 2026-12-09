-- Compétences et capacités (phase 3).

-- Catalogue de la campagne. Une échelle de maîtrise utilisée ne se supprime
-- pas (contrôle en fin d'instruction : la suppression d'une campagne emporte
-- les deux ensemble).
CREATE TABLE ability_definitions (
    id              TEXT PRIMARY KEY NOT NULL,
    campaign_id     TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    kind            TEXT NOT NULL CHECK (kind IN ('skill', 'passive', 'active', 'talent',
                                                  'technique', 'power', 'racial', 'class')),
    name            TEXT NOT NULL CHECK (name <> ''),
    description     TEXT NOT NULL DEFAULT '',
    scale_id        TEXT REFERENCES rank_scales (id),
    open_to_players INTEGER NOT NULL DEFAULT 0 CHECK (open_to_players IN (0, 1)),
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL
);
CREATE INDEX idx_ability_definitions_campaign ON ability_definitions (campaign_id);
CREATE INDEX idx_ability_definitions_scale ON ability_definitions (scale_id);

-- Compétences et capacités d'un personnage : maîtrise (et valeur interne
-- facultative), note. Un rang supprimé laisse la maîtrise « non évaluée ».
CREATE TABLE character_abilities (
    character_id TEXT NOT NULL REFERENCES characters (id) ON DELETE CASCADE,
    ability_id   TEXT NOT NULL REFERENCES ability_definitions (id) ON DELETE CASCADE,
    rank_id      TEXT REFERENCES ranks (id) ON DELETE SET NULL,
    value        INTEGER,
    note         TEXT NOT NULL DEFAULT '',
    updated_at   TEXT NOT NULL,
    PRIMARY KEY (character_id, ability_id)
);
CREATE INDEX idx_character_abilities_ability ON character_abilities (ability_id);
CREATE INDEX idx_character_abilities_rank ON character_abilities (rank_id);
