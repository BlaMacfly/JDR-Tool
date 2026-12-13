-- Musiques d'ambiance apportées par le MJ (phase 9) : la banque fournie
-- avec l'application est retirée, chaque campagne a ses propres fichiers.

CREATE TABLE campaign_music (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    title       TEXT NOT NULL CHECK (length(title) > 0),
    -- Format reconnu au contenu (`jdr-core`, `AudioFormat`).
    format      TEXT NOT NULL,
    byte_size   INTEGER NOT NULL CHECK (byte_size > 0),
    sha256      TEXT NOT NULL,
    data        BLOB NOT NULL,
    created_at  TEXT NOT NULL
);

CREATE INDEX campaign_music_by_campaign ON campaign_music (campaign_id, created_at);

-- La musique diffusée désigne désormais une musique de la campagne : les
-- pistes de l'ancienne banque n'existent plus, rien ne reste diffusé.
DROP TABLE campaign_ambiance;

CREATE TABLE campaign_ambiance (
    campaign_id TEXT PRIMARY KEY NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    music_id    TEXT NOT NULL REFERENCES campaign_music (id) ON DELETE CASCADE,
    started_at  TEXT NOT NULL
);

CREATE INDEX campaign_ambiance_by_music ON campaign_ambiance (music_id);
