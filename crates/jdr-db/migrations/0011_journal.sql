-- Journal personnel des personnages et publications du MJ (phase 3).

-- Une entrée figure dans le journal d'un personnage, ou dans celui de toute
-- la table (`character_id` NULL : publication du MJ, toujours publique).
CREATE TABLE journal_entries (
    id             TEXT PRIMARY KEY NOT NULL,
    campaign_id    TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    character_id   TEXT REFERENCES characters (id) ON DELETE CASCADE,
    author_id      TEXT REFERENCES users (id) ON DELETE SET NULL,
    author_name    TEXT NOT NULL,
    by_game_master INTEGER NOT NULL DEFAULT 0 CHECK (by_game_master IN (0, 1)),
    category       TEXT NOT NULL CHECK (category IN ('discovery', 'encounter', 'objective',
                       'quest', 'information', 'relation', 'note')),
    title          TEXT NOT NULL CHECK (length(title) > 0),
    body           TEXT NOT NULL DEFAULT '',
    visibility     TEXT NOT NULL DEFAULT 'private' CHECK (visibility IN ('private', 'public')),
    status         TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'succeeded', 'failed')),
    created_at     TEXT NOT NULL,
    updated_at     TEXT NOT NULL,
    CHECK (character_id IS NOT NULL OR (by_game_master = 1 AND visibility = 'public'))
);

CREATE INDEX idx_journal_entries_campaign ON journal_entries (campaign_id, id);
CREATE INDEX idx_journal_entries_character ON journal_entries (character_id, id);
CREATE INDEX idx_journal_entries_author ON journal_entries (author_id);
