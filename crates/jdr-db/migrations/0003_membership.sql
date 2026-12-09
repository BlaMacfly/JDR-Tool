-- Adhésion des joueurs aux campagnes (phase 2) : présentation publique, règles
-- d'accès, codes de reconnexion.

-- Présentation de la campagne destinée aux joueurs ; la description reste
-- réservée au MJ.
ALTER TABLE campaigns ADD COLUMN public_description TEXT NOT NULL DEFAULT '';

-- Qui peut entrer avec le code d'accès : sur approbation du MJ, directement,
-- ou personne.
ALTER TABLE campaigns ADD COLUMN join_policy TEXT NOT NULL DEFAULT 'approval'
    CHECK (join_policy IN ('approval', 'open', 'closed'));

-- Les joueurs acceptés voient-ils la liste des autres joueurs ?
ALTER TABLE campaigns ADD COLUMN players_see_party INTEGER NOT NULL DEFAULT 1
    CHECK (players_see_party IN (0, 1));

-- Codes de reconnexion à usage unique : ils permettent à un joueur de retrouver
-- son identité sur un autre appareil. Seule leur empreinte SHA-256 est stockée.
CREATE TABLE login_codes (
    code_hash  TEXT PRIMARY KEY NOT NULL,
    user_id    TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL
);

CREATE INDEX idx_login_codes_user ON login_codes (user_id);
CREATE INDEX idx_login_codes_expires_at ON login_codes (expires_at);
