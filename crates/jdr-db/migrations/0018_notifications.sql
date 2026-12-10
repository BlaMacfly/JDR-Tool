-- Notifications du MJ (phase 7) : un message court à toute la table ou à un
-- joueur. Diffusées en temps réel aux joueurs connectés, elles restent
-- lisibles ensuite ; au-delà de 200 par campagne, les plus anciennes
-- s'effacent.
CREATE TABLE notifications (
    id             TEXT PRIMARY KEY NOT NULL,
    campaign_id    TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    -- NULL : toute la table.
    recipient_id   TEXT REFERENCES users (id) ON DELETE CASCADE,
    recipient_name TEXT,
    text           TEXT NOT NULL CHECK (text <> ''),
    created_at     TEXT NOT NULL
);

CREATE INDEX idx_notifications_campaign ON notifications (campaign_id, id);
