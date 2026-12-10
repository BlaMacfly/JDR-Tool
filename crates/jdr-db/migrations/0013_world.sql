-- Univers et cartes (phase 4).

-- Types de lieux de chaque campagne, dans l'ordre choisi.
CREATE TABLE location_types (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    position    INTEGER NOT NULL,
    name        TEXT NOT NULL CHECK (length(name) > 0),
    icon        TEXT NOT NULL DEFAULT '',
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE INDEX idx_location_types_campaign ON location_types (campaign_id, position);

-- Arbre des lieux. Supprimer un lieu supprime ses sous-lieux. `details` :
-- la fiche en JSON (description, histoire, géographie…) ; `player_fields` :
-- les rubriques montrées aux joueurs quand le lieu est connu (`revealed`).
CREATE TABLE locations (
    id            TEXT PRIMARY KEY NOT NULL,
    campaign_id   TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    parent_id     TEXT REFERENCES locations (id) ON DELETE CASCADE,
    position      INTEGER NOT NULL,
    type_id       TEXT REFERENCES location_types (id) ON DELETE SET NULL,
    name          TEXT NOT NULL CHECK (length(name) > 0),
    image_id      TEXT REFERENCES assets (id) ON DELETE SET NULL,
    details       TEXT NOT NULL DEFAULT '{}',
    revealed      INTEGER NOT NULL DEFAULT 0 CHECK (revealed IN (0, 1)),
    player_fields TEXT NOT NULL DEFAULT '["image","description"]',
    created_at    TEXT NOT NULL,
    updated_at    TEXT NOT NULL
);

CREATE INDEX idx_locations_campaign ON locations (campaign_id, position);
CREATE INDEX idx_locations_parent ON locations (parent_id);
CREATE INDEX idx_locations_type ON locations (type_id);
CREATE INDEX idx_locations_image ON locations (image_id);

-- Lieux voisins : relation symétrique, chaque paire une fois (plus petit
-- identifiant d'abord), avec une précision commune.
CREATE TABLE location_neighbors (
    location_a TEXT NOT NULL REFERENCES locations (id) ON DELETE CASCADE,
    location_b TEXT NOT NULL REFERENCES locations (id) ON DELETE CASCADE,
    note       TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (location_a, location_b),
    CHECK (location_a < location_b)
);

CREATE INDEX idx_location_neighbors_b ON location_neighbors (location_b);

-- Cartes. `grid` et `scale` en JSON ; `fog_group` : cellules révélées au
-- groupe, un bit par cellule (voir `jdr_core::fog`).
CREATE TABLE maps (
    id               TEXT PRIMARY KEY NOT NULL,
    campaign_id      TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    location_id      TEXT REFERENCES locations (id) ON DELETE CASCADE,
    name             TEXT NOT NULL CHECK (length(name) > 0),
    width            INTEGER NOT NULL CHECK (width BETWEEN 64 AND 16384),
    height           INTEGER NOT NULL CHECK (height BETWEEN 64 AND 16384),
    background       TEXT NOT NULL DEFAULT 'none'
                         CHECK (background IN ('none', 'uploading', 'ready')),
    background_color TEXT NOT NULL DEFAULT '#e8dcc0',
    grid             TEXT NOT NULL DEFAULT '{}',
    scale            TEXT NOT NULL DEFAULT '{}',
    shown_to_players INTEGER NOT NULL DEFAULT 0 CHECK (shown_to_players IN (0, 1)),
    fog              INTEGER NOT NULL DEFAULT 1 CHECK (fog IN (0, 1)),
    fog_group        BLOB NOT NULL DEFAULT x'',
    created_at       TEXT NOT NULL,
    updated_at       TEXT NOT NULL
);

CREATE INDEX idx_maps_campaign ON maps (campaign_id);
CREATE INDEX idx_maps_location ON maps (location_id);

-- Tuiles du fond : niveau de détail (0 = pleine résolution), colonne, ligne.
CREATE TABLE map_tiles (
    map_id   TEXT NOT NULL REFERENCES maps (id) ON DELETE CASCADE,
    level    INTEGER NOT NULL CHECK (level BETWEEN 0 AND 31),
    x        INTEGER NOT NULL CHECK (x >= 0),
    y        INTEGER NOT NULL CHECK (y >= 0),
    asset_id TEXT NOT NULL REFERENCES assets (id) ON DELETE CASCADE,
    PRIMARY KEY (map_id, level, x, y)
);

CREATE INDEX idx_map_tiles_asset ON map_tiles (asset_id);

-- Calques, du dessous au-dessus.
CREATE TABLE map_layers (
    id               TEXT PRIMARY KEY NOT NULL,
    map_id           TEXT NOT NULL REFERENCES maps (id) ON DELETE CASCADE,
    position         INTEGER NOT NULL,
    kind             TEXT NOT NULL CHECK (kind IN ('geography', 'borders', 'politics',
                         'territories', 'factions', 'places', 'npcs', 'characters',
                         'events', 'fog', 'custom')),
    name             TEXT NOT NULL CHECK (length(name) > 0),
    visible          INTEGER NOT NULL DEFAULT 1 CHECK (visible IN (0, 1)),
    locked           INTEGER NOT NULL DEFAULT 0 CHECK (locked IN (0, 1)),
    shown_to_players INTEGER NOT NULL DEFAULT 1 CHECK (shown_to_players IN (0, 1))
);

CREATE INDEX idx_map_layers_map ON map_layers (map_id, position);

-- Éléments dessinés ; `points` en JSON (`[[x, y], …]`), `position` : ordre
-- d'affichage dans la carte.
CREATE TABLE map_elements (
    id            TEXT PRIMARY KEY NOT NULL,
    map_id        TEXT NOT NULL REFERENCES maps (id) ON DELETE CASCADE,
    layer_id      TEXT NOT NULL REFERENCES map_layers (id) ON DELETE CASCADE,
    position      INTEGER NOT NULL,
    kind          TEXT NOT NULL CHECK (kind IN ('zone', 'territory', 'forest', 'mountain',
                      'border', 'road', 'river', 'city', 'village', 'dungeon', 'marker',
                      'character', 'label')),
    points        TEXT NOT NULL,
    label         TEXT NOT NULL DEFAULT '',
    description   TEXT NOT NULL DEFAULT '',
    color         TEXT NOT NULL,
    size          REAL NOT NULL,
    rotation      REAL NOT NULL DEFAULT 0,
    opacity       INTEGER NOT NULL DEFAULT 100 CHECK (opacity BETWEEN 0 AND 100),
    location_id   TEXT REFERENCES locations (id) ON DELETE SET NULL,
    target_map_id TEXT REFERENCES maps (id) ON DELETE SET NULL,
    character_id  TEXT REFERENCES characters (id) ON DELETE SET NULL,
    secret        INTEGER NOT NULL DEFAULT 0 CHECK (secret IN (0, 1)),
    created_at    TEXT NOT NULL,
    updated_at    TEXT NOT NULL
);

CREATE INDEX idx_map_elements_map ON map_elements (map_id, position);
CREATE INDEX idx_map_elements_layer ON map_elements (layer_id);
CREATE INDEX idx_map_elements_location ON map_elements (location_id);
CREATE INDEX idx_map_elements_target ON map_elements (target_map_id);
CREATE INDEX idx_map_elements_character ON map_elements (character_id);

-- Brouillard propre à un joueur : ce qui lui est révélé ou masqué en plus du
-- groupe.
CREATE TABLE map_fog_players (
    map_id   TEXT NOT NULL REFERENCES maps (id) ON DELETE CASCADE,
    user_id  TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    revealed BLOB NOT NULL,
    hidden   BLOB NOT NULL,
    PRIMARY KEY (map_id, user_id)
);

CREATE INDEX idx_map_fog_players_user ON map_fog_players (user_id);

-- Les types de lieux par défaut, pour les campagnes existantes (UUID v4 :
-- SQLite ne sait pas produire d'UUID v7 ; l'ordre suit `position`).
INSERT INTO location_types (id, campaign_id, position, name, icon, created_at, updated_at)
WITH defaults (position, name, icon) AS (VALUES
    (0, 'Univers', '🌌'),
    (1, 'Dimension', '✴'),
    (2, 'Planète', '🪐'),
    (3, 'Continent', '🗺'),
    (4, 'Pays', '⚑'),
    (5, 'Royaume', '♛'),
    (6, 'Région', '⛰'),
    (7, 'Ville', '🏰'),
    (8, 'Quartier', '▦'),
    (9, 'Bâtiment', '🏠'),
    (10, 'Pièce', '🚪')
)
SELECT lower(hex(randomblob(4)) || '-' || hex(randomblob(2)) || '-4'
             || substr(hex(randomblob(2)), 2) || '-'
             || substr('89ab', 1 + (abs(random()) % 4), 1)
             || substr(hex(randomblob(2)), 2) || '-' || hex(randomblob(6))),
       c.id, d.position, d.name, d.icon,
       strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
FROM campaigns c CROSS JOIN defaults d;
