-- Schéma PostgreSQL de JDR Tool, équivalent aux migrations SQLite 0001 à 0018.
--
-- Traduction fidèle du schéma SQLite, à trois différences près :
-- * les entiers sont des BIGINT, les réels des DOUBLE PRECISION, les données
--   binaires des BYTEA ;
-- * les drapeaux 0/1 sont de vrais BOOLEAN ;
-- * les clés étrangères sont DEFERRABLE : une restauration recopie les tables
--   dans n'importe quel ordre et ne les vérifie qu'à la fin.
--
-- Deux contraintes portent un nom choisi : le programme reconnaît un doublon à
-- ce nom (« game_sessions.number », « game_sessions.campaign_id »), comme il le
-- lit dans le message de SQLite.
--
-- Les migrations suivantes vont par paires : 0019_x.sql ici et dans
-- migrations/, chacune dans le dialecte de son moteur.

CREATE TABLE campaigns (
    id          TEXT PRIMARY KEY NOT NULL,
    name        TEXT NOT NULL CHECK (length(name) > 0),
    description TEXT NOT NULL DEFAULT '',
    universe    TEXT NOT NULL DEFAULT '',
    access_code TEXT NOT NULL UNIQUE,
    status      TEXT NOT NULL DEFAULT 'preparation'
                CHECK (status IN ('preparation', 'active', 'archived')),
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
, public_description TEXT NOT NULL DEFAULT '', join_policy TEXT NOT NULL DEFAULT 'approval'
    CHECK (join_policy IN ('approval', 'open', 'closed')), players_see_party BOOLEAN NOT NULL DEFAULT TRUE, illustration_id TEXT, players_choose_characters BOOLEAN NOT NULL DEFAULT FALSE, players_edit_characters BOOLEAN NOT NULL DEFAULT FALSE, dice_rules TEXT NOT NULL DEFAULT '{}', internal_values BOOLEAN NOT NULL DEFAULT FALSE, player_fields TEXT NOT NULL
    DEFAULT '["name","concept","description","portrait"]');

CREATE TABLE users (
    id            TEXT PRIMARY KEY NOT NULL,
    display_name  TEXT NOT NULL CHECK (length(display_name) > 0),
    role          TEXT NOT NULL CHECK (role IN ('gm', 'player')),
    -- Empreinte Argon2id (format PHC) du mot de passe ; NULL si aucun.
    password_hash TEXT,
    created_at    TEXT NOT NULL
);

CREATE TABLE auth_sessions (
    id            TEXT PRIMARY KEY NOT NULL,
    user_id       TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE DEFERRABLE,
    token_hash    TEXT NOT NULL UNIQUE,
    -- Durée de vie sans activité ; chaque utilisation repousse l'expiration.
    lifetime_secs BIGINT NOT NULL CHECK (lifetime_secs > 0),
    created_at    TEXT NOT NULL,
    last_seen_at  TEXT NOT NULL,
    expires_at    TEXT NOT NULL
);

CREATE TABLE campaign_members (
    campaign_id  TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    user_id      TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE DEFERRABLE,
    role         TEXT NOT NULL CHECK (role IN ('gm', 'player')),
    status       TEXT NOT NULL
                 CHECK (status IN ('pending', 'approved', 'refused', 'banned')),
    requested_at TEXT NOT NULL,
    decided_at   TEXT,
    last_seen_at TEXT,
    PRIMARY KEY (campaign_id, user_id)
);

CREATE TABLE login_codes (
    code_hash  TEXT PRIMARY KEY NOT NULL,
    user_id    TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE DEFERRABLE,
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL
);

CREATE TABLE asset_blobs (
    sha256 TEXT PRIMARY KEY NOT NULL,
    data   BYTEA NOT NULL
);

CREATE TABLE assets (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    sha256      TEXT NOT NULL REFERENCES asset_blobs (sha256) DEFERRABLE,
    format      TEXT NOT NULL CHECK (format IN ('png', 'jpeg', 'webp', 'gif')),
    byte_size   BIGINT NOT NULL CHECK (byte_size > 0),
    width       BIGINT NOT NULL CHECK (width > 0),
    height      BIGINT NOT NULL CHECK (height > 0),
    created_at  TEXT NOT NULL
);

CREATE TABLE game_sessions (
    id            TEXT PRIMARY KEY NOT NULL,
    campaign_id   TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    number        BIGINT NOT NULL CHECK (number > 0),
    title         TEXT NOT NULL CHECK (title <> ''),
    status        TEXT NOT NULL DEFAULT 'planned'
        CHECK (status IN ('planned', 'open', 'paused', 'closed')),
    scheduled_for TEXT,
    opened_at     TEXT,
    closed_at     TEXT,
    created_at    TEXT NOT NULL,
    CONSTRAINT "game_sessions.number" UNIQUE (campaign_id, number)
);

CREATE TABLE characters (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    name        TEXT NOT NULL CHECK (name <> ''),
    concept     TEXT NOT NULL DEFAULT '',
    description TEXT NOT NULL DEFAULT '',
    gm_notes    TEXT NOT NULL DEFAULT '',
    portrait_id TEXT REFERENCES assets (id) ON DELETE SET NULL DEFERRABLE,
    owner_id    TEXT REFERENCES users (id) ON DELETE SET NULL DEFERRABLE,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
, sheet TEXT NOT NULL DEFAULT '{}', kind TEXT NOT NULL DEFAULT 'player'
    CHECK (kind IN ('player', 'npc', 'merchant', 'inhabitant', 'guard', 'noble', 'ruler',
                    'monster', 'creature', 'enemy', 'boss')), template BOOLEAN NOT NULL DEFAULT FALSE, revealed BOOLEAN NOT NULL DEFAULT FALSE, location_id TEXT, npc TEXT NOT NULL DEFAULT '{}');

CREATE TABLE change_log (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    actor_id    TEXT REFERENCES users (id) ON DELETE SET NULL DEFERRABLE,
    actor_name  TEXT,
    action      TEXT NOT NULL CHECK (action <> ''),
    subject     TEXT NOT NULL DEFAULT '',
    detail      TEXT NOT NULL DEFAULT '',
    created_at  TEXT NOT NULL
);

CREATE TABLE dice_rolls (
    id             TEXT PRIMARY KEY NOT NULL,
    campaign_id    TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    roller_id      TEXT REFERENCES users (id) ON DELETE SET NULL DEFERRABLE,
    roller_name    TEXT NOT NULL,
    by_gm          BOOLEAN NOT NULL,
    character_id   TEXT REFERENCES characters (id) ON DELETE SET NULL DEFERRABLE,
    character_name TEXT,
    label          TEXT NOT NULL DEFAULT '',
    visibility     TEXT NOT NULL CHECK (visibility IN ('public', 'private')),
    expression     TEXT NOT NULL CHECK (expression <> ''),
    total          BIGINT NOT NULL,
    detail         TEXT NOT NULL,
    created_at     TEXT NOT NULL
, shown_expression TEXT
    CHECK (shown_expression IS NULL OR shown_expression <> ''));

CREATE TABLE rank_scales (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    position    BIGINT NOT NULL,
    name        TEXT NOT NULL CHECK (name <> ''),
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE TABLE ranks (
    id          TEXT PRIMARY KEY NOT NULL,
    scale_id    TEXT NOT NULL REFERENCES rank_scales (id) ON DELETE CASCADE DEFERRABLE,
    position    BIGINT NOT NULL,
    name        TEXT NOT NULL CHECK (name <> ''),
    description TEXT NOT NULL DEFAULT '',
    color       TEXT NOT NULL DEFAULT '',
    icon        TEXT NOT NULL DEFAULT '',
    progression TEXT NOT NULL DEFAULT '',
    value       BIGINT
, condition TEXT);

CREATE TABLE stat_definitions (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    scale_id    TEXT NOT NULL REFERENCES rank_scales (id) DEFERRABLE,
    position    BIGINT NOT NULL,
    name        TEXT NOT NULL CHECK (name <> ''),
    description TEXT NOT NULL DEFAULT ''
);

CREATE TABLE character_stats (
    character_id TEXT NOT NULL REFERENCES characters (id) ON DELETE CASCADE DEFERRABLE,
    stat_id      TEXT NOT NULL REFERENCES stat_definitions (id) ON DELETE CASCADE DEFERRABLE,
    rank_id      TEXT REFERENCES ranks (id) ON DELETE SET NULL DEFERRABLE,
    value        BIGINT,
    updated_at   TEXT NOT NULL,
    PRIMARY KEY (character_id, stat_id)
);

CREATE TABLE ability_definitions (
    id              TEXT PRIMARY KEY NOT NULL,
    campaign_id     TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    kind            TEXT NOT NULL CHECK (kind IN ('skill', 'passive', 'active', 'talent',
                                                  'technique', 'power', 'racial', 'class')),
    name            TEXT NOT NULL CHECK (name <> ''),
    description     TEXT NOT NULL DEFAULT '',
    scale_id        TEXT REFERENCES rank_scales (id) DEFERRABLE,
    open_to_players BOOLEAN NOT NULL DEFAULT FALSE,
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL
);

CREATE TABLE character_abilities (
    character_id TEXT NOT NULL REFERENCES characters (id) ON DELETE CASCADE DEFERRABLE,
    ability_id   TEXT NOT NULL REFERENCES ability_definitions (id) ON DELETE CASCADE DEFERRABLE,
    rank_id      TEXT REFERENCES ranks (id) ON DELETE SET NULL DEFERRABLE,
    value        BIGINT,
    note         TEXT NOT NULL DEFAULT '',
    updated_at   TEXT NOT NULL,
    PRIMARY KEY (character_id, ability_id)
);

CREATE TABLE equipment_slots (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    position    BIGINT NOT NULL,
    name        TEXT NOT NULL CHECK (length(name) > 0),
    capacity    BIGINT NOT NULL DEFAULT 1 CHECK (capacity BETWEEN 1 AND 10),
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE TABLE item_definitions (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    category    TEXT NOT NULL CHECK (category IN ('weapon', 'armor', 'accessory',
                    'consumable', 'resource', 'quest', 'magic', 'material', 'misc')),
    name        TEXT NOT NULL CHECK (length(name) > 0),
    description TEXT NOT NULL DEFAULT '',
    image_id    TEXT REFERENCES assets (id) ON DELETE SET NULL DEFERRABLE,
    rarity      TEXT NOT NULL DEFAULT 'common' CHECK (rarity IN ('common', 'uncommon',
                    'rare', 'epic', 'legendary', 'unique')),
    weight      BIGINT CHECK (weight IS NULL OR weight BETWEEN 0 AND 100000000000),
    value       BIGINT CHECK (value IS NULL OR value BETWEEN 0 AND 100000000000),
    properties  TEXT NOT NULL DEFAULT '[]',
    effects     TEXT NOT NULL DEFAULT '',
    conditions  TEXT NOT NULL DEFAULT '',
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE TABLE item_slots (
    item_id TEXT NOT NULL REFERENCES item_definitions (id) ON DELETE CASCADE DEFERRABLE,
    slot_id TEXT NOT NULL REFERENCES equipment_slots (id) ON DELETE CASCADE DEFERRABLE,
    PRIMARY KEY (item_id, slot_id)
);

CREATE TABLE item_modifiers (
    item_id  TEXT NOT NULL REFERENCES item_definitions (id) ON DELETE CASCADE DEFERRABLE,
    stat_id  TEXT NOT NULL REFERENCES stat_definitions (id) ON DELETE CASCADE DEFERRABLE,
    position BIGINT NOT NULL,
    ranks    BIGINT NOT NULL CHECK (ranks BETWEEN -10 AND 10),
    value    BIGINT NOT NULL CHECK (value BETWEEN -1000000 AND 1000000),
    PRIMARY KEY (item_id, stat_id)
);

CREATE TABLE item_grants (
    item_id    TEXT NOT NULL REFERENCES item_definitions (id) ON DELETE CASCADE DEFERRABLE,
    ability_id TEXT NOT NULL REFERENCES ability_definitions (id) ON DELETE CASCADE DEFERRABLE,
    position   BIGINT NOT NULL,
    PRIMARY KEY (item_id, ability_id)
);

CREATE TABLE inventory_entries (
    id           TEXT PRIMARY KEY NOT NULL,
    character_id TEXT NOT NULL REFERENCES characters (id) ON DELETE CASCADE DEFERRABLE,
    item_id      TEXT NOT NULL REFERENCES item_definitions (id) ON DELETE CASCADE DEFERRABLE,
    position     BIGINT NOT NULL,
    quantity     BIGINT NOT NULL CHECK (quantity BETWEEN 1 AND 1000000),
    note         TEXT NOT NULL DEFAULT '',
    slot_id      TEXT REFERENCES equipment_slots (id) ON DELETE SET NULL DEFERRABLE,
    updated_at   TEXT NOT NULL
);

CREATE TABLE journal_entries (
    id             TEXT PRIMARY KEY NOT NULL,
    campaign_id    TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    character_id   TEXT REFERENCES characters (id) ON DELETE CASCADE DEFERRABLE,
    author_id      TEXT REFERENCES users (id) ON DELETE SET NULL DEFERRABLE,
    author_name    TEXT NOT NULL,
    by_game_master BOOLEAN NOT NULL DEFAULT FALSE,
    category       TEXT NOT NULL CHECK (category IN ('discovery', 'encounter', 'objective',
                       'quest', 'information', 'relation', 'note')),
    title          TEXT NOT NULL CHECK (length(title) > 0),
    body           TEXT NOT NULL DEFAULT '',
    visibility     TEXT NOT NULL DEFAULT 'private' CHECK (visibility IN ('private', 'public')),
    status         TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'succeeded', 'failed')),
    created_at     TEXT NOT NULL,
    updated_at     TEXT NOT NULL,
    CHECK (character_id IS NOT NULL OR (by_game_master AND visibility = 'public'))
);

CREATE TABLE campaign_ambiance (
    campaign_id TEXT PRIMARY KEY NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    track       TEXT NOT NULL CHECK (length(track) > 0),
    started_at  TEXT NOT NULL
);

CREATE TABLE location_types (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    position    BIGINT NOT NULL,
    name        TEXT NOT NULL CHECK (length(name) > 0),
    icon        TEXT NOT NULL DEFAULT '',
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE TABLE locations (
    id            TEXT PRIMARY KEY NOT NULL,
    campaign_id   TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    parent_id     TEXT REFERENCES locations (id) ON DELETE CASCADE DEFERRABLE,
    position      BIGINT NOT NULL,
    type_id       TEXT REFERENCES location_types (id) ON DELETE SET NULL DEFERRABLE,
    name          TEXT NOT NULL CHECK (length(name) > 0),
    image_id      TEXT REFERENCES assets (id) ON DELETE SET NULL DEFERRABLE,
    details       TEXT NOT NULL DEFAULT '{}',
    revealed      BOOLEAN NOT NULL DEFAULT FALSE,
    player_fields TEXT NOT NULL DEFAULT '["image","description"]',
    created_at    TEXT NOT NULL,
    updated_at    TEXT NOT NULL
);

CREATE TABLE location_neighbors (
    location_a TEXT NOT NULL REFERENCES locations (id) ON DELETE CASCADE DEFERRABLE,
    location_b TEXT NOT NULL REFERENCES locations (id) ON DELETE CASCADE DEFERRABLE,
    note       TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (location_a, location_b),
    CHECK (location_a < location_b)
);

CREATE TABLE maps (
    id               TEXT PRIMARY KEY NOT NULL,
    campaign_id      TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    location_id      TEXT REFERENCES locations (id) ON DELETE CASCADE DEFERRABLE,
    name             TEXT NOT NULL CHECK (length(name) > 0),
    width            BIGINT NOT NULL CHECK (width BETWEEN 64 AND 16384),
    height           BIGINT NOT NULL CHECK (height BETWEEN 64 AND 16384),
    background       TEXT NOT NULL DEFAULT 'none'
                         CHECK (background IN ('none', 'uploading', 'ready')),
    background_color TEXT NOT NULL DEFAULT '#e8dcc0',
    grid             TEXT NOT NULL DEFAULT '{}',
    scale            TEXT NOT NULL DEFAULT '{}',
    shown_to_players BOOLEAN NOT NULL DEFAULT FALSE,
    fog              BOOLEAN NOT NULL DEFAULT TRUE,
    fog_group        BYTEA NOT NULL DEFAULT ''::bytea,
    created_at       TEXT NOT NULL,
    updated_at       TEXT NOT NULL
);

CREATE TABLE map_tiles (
    map_id   TEXT NOT NULL REFERENCES maps (id) ON DELETE CASCADE DEFERRABLE,
    level    BIGINT NOT NULL CHECK (level BETWEEN 0 AND 31),
    x        BIGINT NOT NULL CHECK (x >= 0),
    y        BIGINT NOT NULL CHECK (y >= 0),
    asset_id TEXT NOT NULL REFERENCES assets (id) ON DELETE CASCADE DEFERRABLE,
    PRIMARY KEY (map_id, level, x, y)
);

CREATE TABLE map_layers (
    id               TEXT PRIMARY KEY NOT NULL,
    map_id           TEXT NOT NULL REFERENCES maps (id) ON DELETE CASCADE DEFERRABLE,
    position         BIGINT NOT NULL,
    kind             TEXT NOT NULL CHECK (kind IN ('geography', 'borders', 'politics',
                         'territories', 'factions', 'places', 'npcs', 'characters',
                         'events', 'fog', 'custom')),
    name             TEXT NOT NULL CHECK (length(name) > 0),
    visible          BOOLEAN NOT NULL DEFAULT TRUE,
    locked           BOOLEAN NOT NULL DEFAULT FALSE,
    shown_to_players BOOLEAN NOT NULL DEFAULT TRUE
);

CREATE TABLE map_elements (
    id            TEXT PRIMARY KEY NOT NULL,
    map_id        TEXT NOT NULL REFERENCES maps (id) ON DELETE CASCADE DEFERRABLE,
    layer_id      TEXT NOT NULL REFERENCES map_layers (id) ON DELETE CASCADE DEFERRABLE,
    position      BIGINT NOT NULL,
    kind          TEXT NOT NULL CHECK (kind IN ('zone', 'territory', 'forest', 'mountain',
                      'border', 'road', 'river', 'city', 'village', 'dungeon', 'marker',
                      'character', 'label')),
    points        TEXT NOT NULL,
    label         TEXT NOT NULL DEFAULT '',
    description   TEXT NOT NULL DEFAULT '',
    color         TEXT NOT NULL,
    size          DOUBLE PRECISION NOT NULL,
    rotation      DOUBLE PRECISION NOT NULL DEFAULT 0,
    opacity       BIGINT NOT NULL DEFAULT 100 CHECK (opacity BETWEEN 0 AND 100),
    location_id   TEXT REFERENCES locations (id) ON DELETE SET NULL DEFERRABLE,
    target_map_id TEXT REFERENCES maps (id) ON DELETE SET NULL DEFERRABLE,
    character_id  TEXT REFERENCES characters (id) ON DELETE SET NULL DEFERRABLE,
    secret        BOOLEAN NOT NULL DEFAULT FALSE,
    created_at    TEXT NOT NULL,
    updated_at    TEXT NOT NULL
);

CREATE TABLE map_fog_players (
    map_id   TEXT NOT NULL REFERENCES maps (id) ON DELETE CASCADE DEFERRABLE,
    user_id  TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE DEFERRABLE,
    revealed BYTEA NOT NULL,
    hidden   BYTEA NOT NULL,
    PRIMARY KEY (map_id, user_id)
);

CREATE TABLE factions (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    name        TEXT NOT NULL CHECK (name <> ''),
    kind        TEXT NOT NULL CHECK (kind IN ('kingdom', 'empire', 'guild', 'organization',
                    'army', 'religion', 'noble_house', 'people', 'civilization',
                    'corporation', 'criminal', 'other')),
    emblem_id   TEXT REFERENCES assets (id) ON DELETE SET NULL DEFERRABLE,
    details     TEXT NOT NULL DEFAULT '{}',
    leader_id   TEXT REFERENCES characters (id) ON DELETE SET NULL DEFERRABLE,
    power       BIGINT NOT NULL DEFAULT 50 CHECK (power BETWEEN 0 AND 100),
    stability   BIGINT NOT NULL DEFAULT 50 CHECK (stability BETWEEN 0 AND 100),
    revealed    BOOLEAN NOT NULL DEFAULT FALSE,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE TABLE faction_members (
    faction_id   TEXT NOT NULL REFERENCES factions (id) ON DELETE CASCADE DEFERRABLE,
    character_id TEXT NOT NULL REFERENCES characters (id) ON DELETE CASCADE DEFERRABLE,
    position     BIGINT NOT NULL,
    role         TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (faction_id, character_id)
);

CREATE TABLE faction_territories (
    location_id TEXT PRIMARY KEY NOT NULL REFERENCES locations (id) ON DELETE CASCADE DEFERRABLE,
    faction_id  TEXT NOT NULL REFERENCES factions (id) ON DELETE CASCADE DEFERRABLE
);

CREATE TABLE faction_relations (
    faction_a  TEXT NOT NULL REFERENCES factions (id) ON DELETE CASCADE DEFERRABLE,
    faction_b  TEXT NOT NULL REFERENCES factions (id) ON DELETE CASCADE DEFERRABLE,
    standing   TEXT NOT NULL CHECK (standing IN ('allied', 'very_friendly', 'friendly',
                   'neutral', 'wary', 'rival', 'hostile', 'at_war')),
    official   TEXT CHECK (official IS NULL OR official IN ('allied', 'very_friendly',
                   'friendly', 'neutral', 'wary', 'rival', 'hostile', 'at_war')),
    value      BIGINT CHECK (value IS NULL OR value BETWEEN -100 AND 100),
    secrecy    TEXT NOT NULL DEFAULT 'public' CHECK (secrecy IN ('public', 'secret', 'gm_only')),
    note       TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL,
    PRIMARY KEY (faction_a, faction_b),
    CHECK (faction_a < faction_b)
);

CREATE TABLE faction_relation_witnesses (
    faction_a    TEXT NOT NULL,
    faction_b    TEXT NOT NULL,
    character_id TEXT NOT NULL REFERENCES characters (id) ON DELETE CASCADE DEFERRABLE,
    PRIMARY KEY (faction_a, faction_b, character_id),
    FOREIGN KEY (faction_a, faction_b)
        REFERENCES faction_relations (faction_a, faction_b) ON DELETE CASCADE DEFERRABLE
);

CREATE TABLE character_bonds (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    from_id     TEXT NOT NULL REFERENCES characters (id) ON DELETE CASCADE DEFERRABLE,
    to_id       TEXT NOT NULL REFERENCES characters (id) ON DELETE CASCADE DEFERRABLE,
    kind        TEXT NOT NULL CHECK (kind IN ('friendship', 'love', 'rivalry', 'trust',
                    'distrust', 'respect', 'hatred', 'loyalty', 'debt', 'betrayal',
                    'kinship')),
    intensity   BIGINT NOT NULL CHECK (intensity BETWEEN 1 AND 5),
    secrecy     TEXT NOT NULL DEFAULT 'public' CHECK (secrecy IN ('public', 'private', 'gm_only')),
    note        TEXT NOT NULL DEFAULT '',
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL,
    UNIQUE (from_id, to_id, kind),
    CHECK (from_id <> to_id)
);

CREATE TABLE world_events (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    kind        TEXT NOT NULL CHECK (kind <> ''),
    title       TEXT NOT NULL CHECK (title <> ''),
    description TEXT NOT NULL DEFAULT '',
    date        TEXT NOT NULL DEFAULT '',
    public      BOOLEAN NOT NULL DEFAULT FALSE,
    effects     TEXT NOT NULL DEFAULT '[]',
    status      TEXT NOT NULL CHECK (status IN ('proposed', 'applied', 'narrative',
                    'cancelled', 'rejected')),
    origin      TEXT NOT NULL CHECK (origin IN ('gm', 'simulation')),
    rule        TEXT,
    turn        BIGINT,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE TABLE world_event_links (
    event_id     TEXT NOT NULL REFERENCES world_events (id) ON DELETE CASCADE DEFERRABLE,
    position     BIGINT NOT NULL,
    faction_id   TEXT REFERENCES factions (id) ON DELETE CASCADE DEFERRABLE,
    location_id  TEXT REFERENCES locations (id) ON DELETE CASCADE DEFERRABLE,
    character_id TEXT REFERENCES characters (id) ON DELETE CASCADE DEFERRABLE,
    CHECK (num_nonnulls(faction_id, location_id, character_id) = 1)
);

CREATE TABLE world_simulations (
    campaign_id     TEXT PRIMARY KEY NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    settings        TEXT NOT NULL,
    turn            BIGINT NOT NULL DEFAULT 0 CHECK (turn >= 0),
    scheduled_since TEXT,
    last_tick_at    TEXT,
    updated_at      TEXT NOT NULL
);

CREATE TABLE campaign_packs (
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    pack        TEXT NOT NULL CHECK (length(pack) BETWEEN 1 AND 200),
    position    BIGINT NOT NULL,
    PRIMARY KEY (campaign_id, pack)
);

CREATE TABLE magic_schools (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    name        TEXT NOT NULL CHECK (name <> ''),
    family      TEXT NOT NULL DEFAULT '',
    description TEXT NOT NULL DEFAULT '',
    origin      TEXT NOT NULL DEFAULT '',
    rules       TEXT NOT NULL DEFAULT '',
    image_id    TEXT REFERENCES assets (id) ON DELETE SET NULL DEFERRABLE,
    scale_id    TEXT REFERENCES rank_scales (id) DEFERRABLE,
    stat_id     TEXT REFERENCES stat_definitions (id) ON DELETE SET NULL DEFERRABLE,
    access      TEXT,
    access_note TEXT NOT NULL DEFAULT '',
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE TABLE spells (
    id           TEXT PRIMARY KEY NOT NULL,
    campaign_id  TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    school_id    TEXT NOT NULL REFERENCES magic_schools (id) ON DELETE CASCADE DEFERRABLE,
    name         TEXT NOT NULL CHECK (name <> ''),
    icon         TEXT NOT NULL DEFAULT '',
    description  TEXT NOT NULL DEFAULT '',
    rank_id      TEXT REFERENCES ranks (id) ON DELETE SET NULL DEFERRABLE,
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

CREATE TABLE character_schools (
    character_id TEXT NOT NULL REFERENCES characters (id) ON DELETE CASCADE DEFERRABLE,
    school_id    TEXT NOT NULL REFERENCES magic_schools (id) ON DELETE CASCADE DEFERRABLE,
    rank_id      TEXT REFERENCES ranks (id) ON DELETE SET NULL DEFERRABLE,
    value        BIGINT,
    updated_at   TEXT NOT NULL,
    PRIMARY KEY (character_id, school_id)
);

CREATE TABLE character_spells (
    character_id TEXT NOT NULL REFERENCES characters (id) ON DELETE CASCADE DEFERRABLE,
    spell_id     TEXT NOT NULL REFERENCES spells (id) ON DELETE CASCADE DEFERRABLE,
    position     BIGINT NOT NULL,
    note         TEXT NOT NULL DEFAULT '',
    updated_at   TEXT NOT NULL,
    PRIMARY KEY (character_id, spell_id)
);

CREATE TABLE state_definitions (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    kind        TEXT NOT NULL CHECK (kind IN ('ailment', 'blessing', 'curse', 'other')),
    name        TEXT NOT NULL CHECK (name <> ''),
    icon        TEXT NOT NULL DEFAULT '',
    color       TEXT NOT NULL DEFAULT '',
    description TEXT NOT NULL DEFAULT '',
    duration    TEXT NOT NULL DEFAULT '',
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE TABLE state_modifiers (
    state_id TEXT NOT NULL REFERENCES state_definitions (id) ON DELETE CASCADE DEFERRABLE,
    stat_id  TEXT NOT NULL REFERENCES stat_definitions (id) ON DELETE CASCADE DEFERRABLE,
    position BIGINT NOT NULL,
    ranks    BIGINT NOT NULL CHECK (ranks BETWEEN -10 AND 10),
    value    BIGINT NOT NULL CHECK (value BETWEEN -1000000 AND 1000000),
    PRIMARY KEY (state_id, stat_id)
);

CREATE TABLE character_states (
    character_id TEXT NOT NULL REFERENCES characters (id) ON DELETE CASCADE DEFERRABLE,
    state_id     TEXT NOT NULL REFERENCES state_definitions (id) ON DELETE CASCADE DEFERRABLE,
    position     BIGINT NOT NULL,
    note         TEXT NOT NULL DEFAULT '',
    updated_at   TEXT NOT NULL,
    PRIMARY KEY (character_id, state_id)
);

CREATE TABLE notifications (
    id             TEXT PRIMARY KEY NOT NULL,
    campaign_id    TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    -- NULL : toute la table.
    recipient_id   TEXT REFERENCES users (id) ON DELETE CASCADE DEFERRABLE,
    recipient_name TEXT,
    text           TEXT NOT NULL CHECK (text <> ''),
    created_at     TEXT NOT NULL
);

CREATE INDEX idx_campaigns_updated_at ON campaigns (updated_at);

CREATE INDEX idx_auth_sessions_user ON auth_sessions (user_id);

CREATE INDEX idx_auth_sessions_expires_at ON auth_sessions (expires_at);

CREATE INDEX idx_campaign_members_user ON campaign_members (user_id);

CREATE INDEX idx_login_codes_user ON login_codes (user_id);

CREATE INDEX idx_login_codes_expires_at ON login_codes (expires_at);

CREATE INDEX idx_assets_campaign ON assets (campaign_id);

CREATE INDEX idx_assets_sha256 ON assets (sha256);

CREATE UNIQUE INDEX "game_sessions.campaign_id" ON game_sessions (campaign_id)
    WHERE status IN ('open', 'paused');

CREATE INDEX idx_characters_campaign ON characters (campaign_id, name);

CREATE INDEX idx_characters_owner ON characters (owner_id);

CREATE INDEX idx_change_log_campaign ON change_log (campaign_id, id);

CREATE INDEX idx_change_log_created ON change_log (created_at);

CREATE INDEX idx_dice_rolls_campaign ON dice_rolls (campaign_id, id);

CREATE INDEX idx_dice_rolls_roller ON dice_rolls (roller_id);

CREATE INDEX idx_dice_rolls_character ON dice_rolls (character_id);

CREATE INDEX idx_rank_scales_campaign ON rank_scales (campaign_id, position);

CREATE INDEX idx_ranks_scale ON ranks (scale_id, position);

CREATE INDEX idx_stat_definitions_campaign ON stat_definitions (campaign_id, position);

CREATE INDEX idx_stat_definitions_scale ON stat_definitions (scale_id);

CREATE INDEX idx_character_stats_stat ON character_stats (stat_id);

CREATE INDEX idx_character_stats_rank ON character_stats (rank_id);

CREATE INDEX idx_ability_definitions_campaign ON ability_definitions (campaign_id);

CREATE INDEX idx_ability_definitions_scale ON ability_definitions (scale_id);

CREATE INDEX idx_character_abilities_ability ON character_abilities (ability_id);

CREATE INDEX idx_character_abilities_rank ON character_abilities (rank_id);

CREATE INDEX idx_equipment_slots_campaign ON equipment_slots (campaign_id, position);

CREATE INDEX idx_item_definitions_campaign ON item_definitions (campaign_id);

CREATE INDEX idx_item_definitions_image ON item_definitions (image_id);

CREATE INDEX idx_item_slots_slot ON item_slots (slot_id);

CREATE INDEX idx_item_modifiers_stat ON item_modifiers (stat_id);

CREATE INDEX idx_item_grants_ability ON item_grants (ability_id);

CREATE INDEX idx_inventory_entries_character ON inventory_entries (character_id, position);

CREATE INDEX idx_inventory_entries_item ON inventory_entries (item_id);

CREATE INDEX idx_inventory_entries_slot ON inventory_entries (slot_id);

CREATE INDEX idx_journal_entries_campaign ON journal_entries (campaign_id, id);

CREATE INDEX idx_journal_entries_character ON journal_entries (character_id, id);

CREATE INDEX idx_journal_entries_author ON journal_entries (author_id);

CREATE INDEX idx_location_types_campaign ON location_types (campaign_id, position);

CREATE INDEX idx_locations_campaign ON locations (campaign_id, position);

CREATE INDEX idx_locations_parent ON locations (parent_id);

CREATE INDEX idx_locations_type ON locations (type_id);

CREATE INDEX idx_locations_image ON locations (image_id);

CREATE INDEX idx_location_neighbors_b ON location_neighbors (location_b);

CREATE INDEX idx_maps_campaign ON maps (campaign_id);

CREATE INDEX idx_maps_location ON maps (location_id);

CREATE INDEX idx_map_tiles_asset ON map_tiles (asset_id);

CREATE INDEX idx_map_layers_map ON map_layers (map_id, position);

CREATE INDEX idx_map_elements_map ON map_elements (map_id, position);

CREATE INDEX idx_map_elements_layer ON map_elements (layer_id);

CREATE INDEX idx_map_elements_location ON map_elements (location_id);

CREATE INDEX idx_map_elements_target ON map_elements (target_map_id);

CREATE INDEX idx_map_elements_character ON map_elements (character_id);

CREATE INDEX idx_map_fog_players_user ON map_fog_players (user_id);

CREATE INDEX idx_characters_location ON characters (location_id);

CREATE INDEX idx_factions_campaign ON factions (campaign_id, name);

CREATE INDEX idx_factions_emblem ON factions (emblem_id);

CREATE INDEX idx_factions_leader ON factions (leader_id);

CREATE INDEX idx_faction_members_character ON faction_members (character_id);

CREATE INDEX idx_faction_territories_faction ON faction_territories (faction_id);

CREATE INDEX idx_faction_relations_b ON faction_relations (faction_b);

CREATE INDEX idx_faction_relation_witnesses_character ON faction_relation_witnesses (character_id);

CREATE INDEX idx_character_bonds_campaign ON character_bonds (campaign_id);

CREATE INDEX idx_character_bonds_to ON character_bonds (to_id);

CREATE INDEX idx_world_events_campaign ON world_events (campaign_id, created_at);

CREATE INDEX idx_world_event_links_event ON world_event_links (event_id, position);

CREATE INDEX idx_world_event_links_faction ON world_event_links (faction_id);

CREATE INDEX idx_world_event_links_location ON world_event_links (location_id);

CREATE INDEX idx_world_event_links_character ON world_event_links (character_id);

CREATE INDEX idx_campaign_packs_pack ON campaign_packs (pack);

CREATE INDEX idx_magic_schools_campaign ON magic_schools (campaign_id);

CREATE INDEX idx_magic_schools_scale ON magic_schools (scale_id);

CREATE INDEX idx_magic_schools_stat ON magic_schools (stat_id);

CREATE INDEX idx_magic_schools_image ON magic_schools (image_id);

CREATE INDEX idx_spells_campaign ON spells (campaign_id);

CREATE INDEX idx_spells_school ON spells (school_id);

CREATE INDEX idx_spells_rank ON spells (rank_id);

CREATE INDEX idx_character_schools_school ON character_schools (school_id);

CREATE INDEX idx_character_schools_rank ON character_schools (rank_id);

CREATE INDEX idx_character_spells_spell ON character_spells (spell_id);

CREATE INDEX idx_state_definitions_campaign ON state_definitions (campaign_id);

CREATE INDEX idx_state_modifiers_stat ON state_modifiers (stat_id);

CREATE INDEX idx_character_states_state ON character_states (state_id);

CREATE INDEX idx_notifications_campaign ON notifications (campaign_id, id);

-- Références ajoutées une fois les tables visées créées.
ALTER TABLE campaigns ADD FOREIGN KEY (illustration_id) REFERENCES assets (id) ON DELETE SET NULL DEFERRABLE;
ALTER TABLE characters ADD FOREIGN KEY (location_id) REFERENCES locations (id) ON DELETE SET NULL DEFERRABLE;
