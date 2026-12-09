-- Campagnes.
--
-- Conventions du schéma (voir docs/DATABASE.md) :
--   * identifiants : UUID v7 au format texte ;
--   * dates : texte RFC 3339 en UTC ;
--   * énumérations : codes texte stables, contraints par CHECK.
-- Ces conventions n'utilisent que du SQL commun à SQLite et PostgreSQL.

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
);

CREATE INDEX idx_campaigns_updated_at ON campaigns (updated_at);
