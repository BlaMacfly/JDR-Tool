-- Packs de ressources (phase 7) : chaque campagne désigne, dans l'ordre, les
-- packs dont ses joueurs ont besoin ; leur application les télécharge en
-- rejoignant la partie. Le contenu des packs est dans le dossier `packs` du
-- serveur, pas dans la base : seul leur nom est retenu ici.
CREATE TABLE campaign_packs (
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    pack        TEXT NOT NULL CHECK (length(pack) BETWEEN 1 AND 200),
    position    INTEGER NOT NULL,
    PRIMARY KEY (campaign_id, pack)
);

CREATE INDEX idx_campaign_packs_pack ON campaign_packs (pack);
