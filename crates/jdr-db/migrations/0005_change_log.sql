-- Historique des modifications importantes (phase 2).
--
-- `campaign_id` est vide pour les événements du serveur (sauvegardes,
-- suppression d'une campagne) ; l'historique d'une campagne disparaît avec
-- elle. Le nom de l'auteur est recopié : l'entrée reste lisible même si la
-- personne change de nom ou disparaît.
CREATE TABLE change_log (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT REFERENCES campaigns (id) ON DELETE CASCADE,
    actor_id    TEXT REFERENCES users (id) ON DELETE SET NULL,
    actor_name  TEXT,
    action      TEXT NOT NULL CHECK (action <> ''),
    subject     TEXT NOT NULL DEFAULT '',
    detail      TEXT NOT NULL DEFAULT '',
    created_at  TEXT NOT NULL
);

-- Les identifiants (UUID v7) suivent l'ordre chronologique : l'historique se
-- lit page par page en remontant les identifiants.
CREATE INDEX idx_change_log_campaign ON change_log (campaign_id, id);
CREATE INDEX idx_change_log_created ON change_log (created_at);
