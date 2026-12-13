-- Packs de contenu (phase 9) : règles et personnages à partager d'une
-- campagne à l'autre. La bibliothèque garde le fichier tel qu'il a été
-- reçu ; chaque campagne note les packs qui lui ont été ajoutés (sans lien
-- vers la bibliothèque : un pack retiré reste dans l'histoire de la
-- campagne).
CREATE TABLE content_packs (
    id           TEXT PRIMARY KEY NOT NULL,
    name         TEXT NOT NULL CHECK (name <> ''),
    version      TEXT NOT NULL,
    author       TEXT NOT NULL,
    description  TEXT NOT NULL,
    license      TEXT NOT NULL,
    -- Ce que contient le pack (JSON), pour le présenter sans relire le fichier.
    contents     TEXT NOT NULL,
    byte_size    INTEGER NOT NULL CHECK (byte_size > 0),
    data         BLOB    NOT NULL,
    installed_at TEXT NOT NULL
);

CREATE TABLE campaign_content_packs (
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    pack_id     TEXT NOT NULL,
    name        TEXT NOT NULL,
    version     TEXT NOT NULL,
    applied_at  TEXT NOT NULL,
    PRIMARY KEY (campaign_id, pack_id)
);
