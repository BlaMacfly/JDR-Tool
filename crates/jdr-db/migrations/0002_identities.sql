-- Identités, sessions de connexion et appartenance aux campagnes (phase 2).

-- Personnes connues du serveur : le maître du jeu et les joueurs.
CREATE TABLE users (
    id            TEXT PRIMARY KEY NOT NULL,
    display_name  TEXT NOT NULL CHECK (length(display_name) > 0),
    role          TEXT NOT NULL CHECK (role IN ('gm', 'player')),
    -- Empreinte Argon2id (format PHC) du mot de passe ; NULL si aucun.
    password_hash TEXT,
    created_at    TEXT NOT NULL
);

-- Sessions de connexion. Le jeton remis au navigateur n'est jamais stocké :
-- seule son empreinte SHA-256 (hexadécimal) l'est.
CREATE TABLE auth_sessions (
    id            TEXT PRIMARY KEY NOT NULL,
    user_id       TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    token_hash    TEXT NOT NULL UNIQUE,
    -- Durée de vie sans activité ; chaque utilisation repousse l'expiration.
    lifetime_secs INTEGER NOT NULL CHECK (lifetime_secs > 0),
    created_at    TEXT NOT NULL,
    last_seen_at  TEXT NOT NULL,
    expires_at    TEXT NOT NULL
);

CREATE INDEX idx_auth_sessions_user ON auth_sessions (user_id);
CREATE INDEX idx_auth_sessions_expires_at ON auth_sessions (expires_at);

-- Appartenance d'une personne à une campagne.
CREATE TABLE campaign_members (
    campaign_id  TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    user_id      TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    role         TEXT NOT NULL CHECK (role IN ('gm', 'player')),
    status       TEXT NOT NULL
                 CHECK (status IN ('pending', 'approved', 'refused', 'banned')),
    requested_at TEXT NOT NULL,
    decided_at   TEXT,
    last_seen_at TEXT,
    PRIMARY KEY (campaign_id, user_id)
);

CREATE INDEX idx_campaign_members_user ON campaign_members (user_id);
