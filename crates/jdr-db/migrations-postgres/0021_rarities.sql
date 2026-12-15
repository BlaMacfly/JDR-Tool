-- Raretés de la campagne, variantes des objets, qualités d'exemplaire et
-- charges (après la 1.0). Multiplicateurs en centièmes.

-- De la plus courante à la plus rare.
CREATE TABLE item_rarities (
    id             TEXT PRIMARY KEY NOT NULL,
    campaign_id    TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    position       BIGINT NOT NULL,
    name           TEXT NOT NULL CHECK (length(name) > 0),
    color          TEXT NOT NULL DEFAULT '',
    effects_factor BIGINT NOT NULL CHECK (effects_factor BETWEEN 1 AND 100000),
    price_factor   BIGINT NOT NULL CHECK (price_factor BETWEEN 1 AND 100000)
);

CREATE INDEX idx_item_rarities_campaign ON item_rarities (campaign_id, position);

-- Les six raretés de la 1.0, pour les campagnes existantes (l'ordre suit
-- `position`).
INSERT INTO item_rarities (id, campaign_id, position, name, color, effects_factor, price_factor)
WITH defaults (position, name, color, effects_factor, price_factor) AS (VALUES
    (0, 'Commun', '#a9a6b6', 100, 100),
    (1, 'Peu commun', '#6fbf8e', 150, 300),
    (2, 'Rare', '#6ea8ff', 200, 800),
    (3, 'Épique', '#b39bff', 250, 2000),
    (4, 'Légendaire', '#e0b35a', 300, 5000),
    (5, 'Unique', '#e2725b', 400, 10000)
)
SELECT gen_random_uuid()::text,
       c.id, d.position, d.name, d.color, d.effects_factor, d.price_factor
FROM campaigns c CROSS JOIN defaults d;

-- Chaque objet désigne désormais une rareté de sa campagne.
ALTER TABLE item_definitions ADD COLUMN rarity_id TEXT
    REFERENCES item_rarities (id) ON DELETE SET NULL DEFERRABLE;

UPDATE item_definitions SET rarity_id = (
    SELECT r.id FROM item_rarities r
    WHERE r.campaign_id = item_definitions.campaign_id
      AND r.position = CASE item_definitions.rarity
              WHEN 'uncommon' THEN 1
              WHEN 'rare' THEN 2
              WHEN 'epic' THEN 3
              WHEN 'legendary' THEN 4
              WHEN 'unique' THEN 5
              ELSE 0
          END);

ALTER TABLE item_definitions DROP COLUMN rarity;

-- Charges d'un exemplaire neuf ; NULL : il ne s'use pas.
ALTER TABLE item_definitions ADD COLUMN charges BIGINT
    CHECK (charges IS NULL OR charges BETWEEN 1 AND 1000);

CREATE INDEX idx_item_definitions_rarity ON item_definitions (rarity_id);

-- Un objet à une autre rareté que la sienne. Ce qui n'est pas fixé (valeur
-- NULL, `fixed_modifiers` faux) se calcule à partir de l'objet.
CREATE TABLE item_variants (
    item_id         TEXT NOT NULL REFERENCES item_definitions (id) ON DELETE CASCADE DEFERRABLE,
    rarity_id       TEXT NOT NULL REFERENCES item_rarities (id) ON DELETE CASCADE DEFERRABLE,
    name            TEXT NOT NULL DEFAULT '',
    value           BIGINT CHECK (value IS NULL OR value BETWEEN 0 AND 100000000000),
    effects         TEXT NOT NULL DEFAULT '',
    fixed_modifiers BOOLEAN NOT NULL DEFAULT FALSE,
    PRIMARY KEY (item_id, rarity_id)
);

CREATE INDEX idx_item_variants_rarity ON item_variants (rarity_id);

CREATE TABLE variant_modifiers (
    item_id   TEXT NOT NULL,
    rarity_id TEXT NOT NULL,
    stat_id   TEXT NOT NULL REFERENCES stat_definitions (id) ON DELETE CASCADE DEFERRABLE,
    position  BIGINT NOT NULL,
    ranks     BIGINT NOT NULL CHECK (ranks BETWEEN -10 AND 10),
    value     BIGINT NOT NULL CHECK (value BETWEEN -1000000 AND 1000000),
    PRIMARY KEY (item_id, rarity_id, stat_id),
    FOREIGN KEY (item_id, rarity_id) REFERENCES item_variants (item_id, rarity_id) ON DELETE CASCADE DEFERRABLE
);

CREATE INDEX idx_variant_modifiers_stat ON variant_modifiers (stat_id);

-- Capacités conférées en plus de celles de l'objet.
CREATE TABLE variant_grants (
    item_id    TEXT NOT NULL,
    rarity_id  TEXT NOT NULL,
    ability_id TEXT NOT NULL REFERENCES ability_definitions (id) ON DELETE CASCADE DEFERRABLE,
    position   BIGINT NOT NULL,
    PRIMARY KEY (item_id, rarity_id, ability_id),
    FOREIGN KEY (item_id, rarity_id) REFERENCES item_variants (item_id, rarity_id) ON DELETE CASCADE DEFERRABLE
);

CREATE INDEX idx_variant_grants_ability ON variant_grants (ability_id);

-- Qualités d'exemplaire (maudit, béni, antique…) : aucune au départ.
CREATE TABLE item_qualities (
    id             TEXT PRIMARY KEY NOT NULL,
    campaign_id    TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    position       BIGINT NOT NULL,
    name           TEXT NOT NULL CHECK (length(name) > 0),
    color          TEXT NOT NULL DEFAULT '',
    description    TEXT NOT NULL DEFAULT '',
    effects_factor BIGINT NOT NULL CHECK (effects_factor BETWEEN 1 AND 100000),
    price_factor   BIGINT NOT NULL CHECK (price_factor BETWEEN 1 AND 100000)
);

CREATE INDEX idx_item_qualities_campaign ON item_qualities (campaign_id, position);

CREATE TABLE quality_modifiers (
    quality_id TEXT NOT NULL REFERENCES item_qualities (id) ON DELETE CASCADE DEFERRABLE,
    stat_id    TEXT NOT NULL REFERENCES stat_definitions (id) ON DELETE CASCADE DEFERRABLE,
    position   BIGINT NOT NULL,
    ranks      BIGINT NOT NULL CHECK (ranks BETWEEN -10 AND 10),
    value      BIGINT NOT NULL CHECK (value BETWEEN -1000000 AND 1000000),
    PRIMARY KEY (quality_id, stat_id)
);

CREATE INDEX idx_quality_modifiers_stat ON quality_modifiers (stat_id);

-- Chaque exemplaire : sa rareté (NULL : celle de l'objet), sa qualité et les
-- charges dépensées.
ALTER TABLE inventory_entries ADD COLUMN rarity_id TEXT
    REFERENCES item_rarities (id) ON DELETE SET NULL DEFERRABLE;
ALTER TABLE inventory_entries ADD COLUMN quality_id TEXT
    REFERENCES item_qualities (id) ON DELETE SET NULL DEFERRABLE;
ALTER TABLE inventory_entries ADD COLUMN used BIGINT NOT NULL DEFAULT 0
    CHECK (used BETWEEN 0 AND 1000);

CREATE INDEX idx_inventory_entries_rarity ON inventory_entries (rarity_id);
CREATE INDEX idx_inventory_entries_quality ON inventory_entries (quality_id);
