-- Lanceur de dés (phase 3).
--
-- Règles de lancer d'une campagne, fixées par le MJ : document JSON validé
-- par jdr-core (`DiceRules`). `{}` donne les règles par défaut.
ALTER TABLE campaigns ADD COLUMN dice_rules TEXT NOT NULL DEFAULT '{}';

-- Lancers enregistrés, tirés par le serveur. Les noms de qui lance et de son
-- personnage sont recopiés : le lancer reste lisible s'ils changent de nom ou
-- disparaissent. `detail` est le résultat complet (`jdr_dice::Roll`) en JSON ;
-- `expression` et `total` en sont recopiés pour être lisibles sans lui. Seuls
-- les derniers lancers de chaque campagne sont gardés (voir
-- `DICE_ROLLS_KEPT`).
CREATE TABLE dice_rolls (
    id             TEXT PRIMARY KEY NOT NULL,
    campaign_id    TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    roller_id      TEXT REFERENCES users (id) ON DELETE SET NULL,
    roller_name    TEXT NOT NULL,
    by_gm          INTEGER NOT NULL CHECK (by_gm IN (0, 1)),
    character_id   TEXT REFERENCES characters (id) ON DELETE SET NULL,
    character_name TEXT,
    label          TEXT NOT NULL DEFAULT '',
    visibility     TEXT NOT NULL CHECK (visibility IN ('public', 'private')),
    expression     TEXT NOT NULL CHECK (expression <> ''),
    total          INTEGER NOT NULL,
    detail         TEXT NOT NULL,
    created_at     TEXT NOT NULL
);

-- Les identifiants (UUID v7) suivent l'ordre chronologique : les lancers se
-- lisent page par page en remontant les identifiants.
CREATE INDEX idx_dice_rolls_campaign ON dice_rolls (campaign_id, id);
CREATE INDEX idx_dice_rolls_roller ON dice_rolls (roller_id);
CREATE INDEX idx_dice_rolls_character ON dice_rolls (character_id);
