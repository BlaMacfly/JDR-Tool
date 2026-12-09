-- Séances de jeu, images importées et personnages (phase 2).

-- Contenu des images importées, stocké une seule fois par contenu identique
-- (clé : empreinte SHA-256 en hexadécimal). Les images vivent dans la base :
-- une sauvegarde de la base est ainsi une sauvegarde complète.
CREATE TABLE asset_blobs (
    sha256 TEXT PRIMARY KEY NOT NULL,
    data   BLOB NOT NULL
);

-- Images importées dans une campagne (illustration, portraits).
CREATE TABLE assets (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    sha256      TEXT NOT NULL REFERENCES asset_blobs (sha256),
    format      TEXT NOT NULL CHECK (format IN ('png', 'jpeg', 'webp', 'gif')),
    byte_size   INTEGER NOT NULL CHECK (byte_size > 0),
    width       INTEGER NOT NULL CHECK (width > 0),
    height      INTEGER NOT NULL CHECK (height > 0),
    created_at  TEXT NOT NULL
);

CREATE INDEX idx_assets_campaign ON assets (campaign_id);
CREATE INDEX idx_assets_sha256 ON assets (sha256);

-- Illustration de la campagne.
ALTER TABLE campaigns ADD COLUMN illustration_id TEXT
    REFERENCES assets (id) ON DELETE SET NULL;

-- Permissions des joueurs sur les personnages.
ALTER TABLE campaigns ADD COLUMN players_choose_characters INTEGER NOT NULL DEFAULT 0
    CHECK (players_choose_characters IN (0, 1));
ALTER TABLE campaigns ADD COLUMN players_edit_characters INTEGER NOT NULL DEFAULT 0
    CHECK (players_edit_characters IN (0, 1));

-- Séances de jeu.
CREATE TABLE game_sessions (
    id            TEXT PRIMARY KEY NOT NULL,
    campaign_id   TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    number        INTEGER NOT NULL CHECK (number > 0),
    title         TEXT NOT NULL CHECK (title <> ''),
    status        TEXT NOT NULL DEFAULT 'planned'
        CHECK (status IN ('planned', 'open', 'paused', 'closed')),
    scheduled_for TEXT,
    opened_at     TEXT,
    closed_at     TEXT,
    created_at    TEXT NOT NULL,
    UNIQUE (campaign_id, number)
);

-- Une seule séance commencée (en cours ou en pause) par campagne.
CREATE UNIQUE INDEX idx_game_sessions_live ON game_sessions (campaign_id)
    WHERE status IN ('open', 'paused');

-- Personnages.
CREATE TABLE characters (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    name        TEXT NOT NULL CHECK (name <> ''),
    concept     TEXT NOT NULL DEFAULT '',
    description TEXT NOT NULL DEFAULT '',
    gm_notes    TEXT NOT NULL DEFAULT '',
    portrait_id TEXT REFERENCES assets (id) ON DELETE SET NULL,
    owner_id    TEXT REFERENCES users (id) ON DELETE SET NULL,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE INDEX idx_characters_campaign ON characters (campaign_id, name);
CREATE INDEX idx_characters_owner ON characters (owner_id);
