-- Inventaire et équipement (phase 3).

-- Emplacements d'équipement de chaque campagne, dans l'ordre d'affichage.
CREATE TABLE equipment_slots (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    position    INTEGER NOT NULL,
    name        TEXT NOT NULL CHECK (length(name) > 0),
    capacity    INTEGER NOT NULL DEFAULT 1 CHECK (capacity BETWEEN 1 AND 10),
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE INDEX idx_equipment_slots_campaign ON equipment_slots (campaign_id, position);

-- Catalogue d'objets de la campagne. Poids et valeur en centièmes.
CREATE TABLE item_definitions (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    category    TEXT NOT NULL CHECK (category IN ('weapon', 'armor', 'accessory',
                    'consumable', 'resource', 'quest', 'magic', 'material', 'misc')),
    name        TEXT NOT NULL CHECK (length(name) > 0),
    description TEXT NOT NULL DEFAULT '',
    image_id    TEXT REFERENCES assets (id) ON DELETE SET NULL,
    rarity      TEXT NOT NULL DEFAULT 'common' CHECK (rarity IN ('common', 'uncommon',
                    'rare', 'epic', 'legendary', 'unique')),
    weight      INTEGER CHECK (weight IS NULL OR weight BETWEEN 0 AND 100000000000),
    value       INTEGER CHECK (value IS NULL OR value BETWEEN 0 AND 100000000000),
    properties  TEXT NOT NULL DEFAULT '[]',
    effects     TEXT NOT NULL DEFAULT '',
    conditions  TEXT NOT NULL DEFAULT '',
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE INDEX idx_item_definitions_campaign ON item_definitions (campaign_id);
CREATE INDEX idx_item_definitions_image ON item_definitions (image_id);

-- Emplacements où un objet s'équipe.
CREATE TABLE item_slots (
    item_id TEXT NOT NULL REFERENCES item_definitions (id) ON DELETE CASCADE,
    slot_id TEXT NOT NULL REFERENCES equipment_slots (id) ON DELETE CASCADE,
    PRIMARY KEY (item_id, slot_id)
);

CREATE INDEX idx_item_slots_slot ON item_slots (slot_id);

-- Effets d'un objet équipé sur les statistiques.
CREATE TABLE item_modifiers (
    item_id  TEXT NOT NULL REFERENCES item_definitions (id) ON DELETE CASCADE,
    stat_id  TEXT NOT NULL REFERENCES stat_definitions (id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    ranks    INTEGER NOT NULL CHECK (ranks BETWEEN -10 AND 10),
    value    INTEGER NOT NULL CHECK (value BETWEEN -1000000 AND 1000000),
    PRIMARY KEY (item_id, stat_id)
);

CREATE INDEX idx_item_modifiers_stat ON item_modifiers (stat_id);

-- Capacités conférées par un objet équipé.
CREATE TABLE item_grants (
    item_id    TEXT NOT NULL REFERENCES item_definitions (id) ON DELETE CASCADE,
    ability_id TEXT NOT NULL REFERENCES ability_definitions (id) ON DELETE CASCADE,
    position   INTEGER NOT NULL,
    PRIMARY KEY (item_id, ability_id)
);

CREATE INDEX idx_item_grants_ability ON item_grants (ability_id);

-- Inventaires des personnages, dans l'ordre choisi.
CREATE TABLE inventory_entries (
    id           TEXT PRIMARY KEY NOT NULL,
    character_id TEXT NOT NULL REFERENCES characters (id) ON DELETE CASCADE,
    item_id      TEXT NOT NULL REFERENCES item_definitions (id) ON DELETE CASCADE,
    position     INTEGER NOT NULL,
    quantity     INTEGER NOT NULL CHECK (quantity BETWEEN 1 AND 1000000),
    note         TEXT NOT NULL DEFAULT '',
    slot_id      TEXT REFERENCES equipment_slots (id) ON DELETE SET NULL,
    updated_at   TEXT NOT NULL
);

CREATE INDEX idx_inventory_entries_character ON inventory_entries (character_id, position);
CREATE INDEX idx_inventory_entries_item ON inventory_entries (item_id);
CREATE INDEX idx_inventory_entries_slot ON inventory_entries (slot_id);

-- Les emplacements par défaut, pour les campagnes existantes (UUID v4 : SQLite
-- ne sait pas produire d'UUID v7 ; l'ordre suit `position`).
INSERT INTO equipment_slots (id, campaign_id, position, name, capacity, created_at, updated_at)
WITH defaults (position, name, capacity) AS (VALUES
    (0, 'Tête', 1),
    (1, 'Torse', 1),
    (2, 'Jambes', 1),
    (3, 'Pieds', 1),
    (4, 'Mains', 1),
    (5, 'Main principale', 1),
    (6, 'Main secondaire', 1),
    (7, 'Accessoires', 4)
)
SELECT lower(hex(randomblob(4)) || '-' || hex(randomblob(2)) || '-4'
             || substr(hex(randomblob(2)), 2) || '-'
             || substr('89ab', 1 + (abs(random()) % 4), 1)
             || substr(hex(randomblob(2)), 2) || '-' || hex(randomblob(6))),
       c.id, d.position, d.name, d.capacity,
       strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
FROM campaigns c CROSS JOIN defaults d;
