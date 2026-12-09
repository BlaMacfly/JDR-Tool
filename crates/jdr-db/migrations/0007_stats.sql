-- Statistiques qualitatives (phase 3).
--
-- Système hybride : une valeur interne accompagne les rangs, au choix du MJ.
ALTER TABLE campaigns ADD COLUMN internal_values INTEGER NOT NULL DEFAULT 0
    CHECK (internal_values IN (0, 1));

-- Échelles de rangs d'une campagne (« Rangs », « Maîtrise »…).
CREATE TABLE rank_scales (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    position    INTEGER NOT NULL,
    name        TEXT NOT NULL CHECK (name <> ''),
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);
CREATE INDEX idx_rank_scales_campaign ON rank_scales (campaign_id, position);

-- Rangs d'une échelle, du plus bas (position 0) au plus haut.
CREATE TABLE ranks (
    id          TEXT PRIMARY KEY NOT NULL,
    scale_id    TEXT NOT NULL REFERENCES rank_scales (id) ON DELETE CASCADE,
    position    INTEGER NOT NULL,
    name        TEXT NOT NULL CHECK (name <> ''),
    description TEXT NOT NULL DEFAULT '',
    color       TEXT NOT NULL DEFAULT '',
    icon        TEXT NOT NULL DEFAULT '',
    progression TEXT NOT NULL DEFAULT '',
    value       INTEGER
);
CREATE INDEX idx_ranks_scale ON ranks (scale_id, position);

-- Statistiques d'une campagne. Une échelle utilisée par une statistique ne se
-- supprime pas (contrôle en fin d'instruction : la suppression d'une campagne
-- emporte les deux ensemble).
CREATE TABLE stat_definitions (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    scale_id    TEXT NOT NULL REFERENCES rank_scales (id),
    position    INTEGER NOT NULL,
    name        TEXT NOT NULL CHECK (name <> ''),
    description TEXT NOT NULL DEFAULT ''
);
CREATE INDEX idx_stat_definitions_campaign ON stat_definitions (campaign_id, position);
CREATE INDEX idx_stat_definitions_scale ON stat_definitions (scale_id);

-- Rang (et valeur interne facultative) d'un personnage pour une statistique.
-- Un rang supprimé laisse la statistique « non évaluée ».
CREATE TABLE character_stats (
    character_id TEXT NOT NULL REFERENCES characters (id) ON DELETE CASCADE,
    stat_id      TEXT NOT NULL REFERENCES stat_definitions (id) ON DELETE CASCADE,
    rank_id      TEXT REFERENCES ranks (id) ON DELETE SET NULL,
    value        INTEGER,
    updated_at   TEXT NOT NULL,
    PRIMARY KEY (character_id, stat_id)
);
CREATE INDEX idx_character_stats_stat ON character_stats (stat_id);
CREATE INDEX idx_character_stats_rank ON character_stats (rank_id);

-- Les campagnes existantes reçoivent l'échelle et les statistiques par défaut,
-- comme celles créées désormais (`jdr_core::stats::default_ranks` et
-- `default_stats`, dont un test vérifie l'égalité avec ce qui suit). SQLite ne
-- sait pas produire d'UUID v7 : ces identifiants-là sont des UUID v4
-- aléatoires, ce qui ne change rien (rangs et statistiques sont ordonnés par
-- `position`, pas par identifiant).
INSERT INTO rank_scales (id, campaign_id, position, name, created_at, updated_at)
SELECT lower(hex(randomblob(4)) || '-' || hex(randomblob(2)) || '-4'
             || substr(hex(randomblob(2)), 2) || '-'
             || substr('89ab', 1 + (abs(random()) % 4), 1)
             || substr(hex(randomblob(2)), 2) || '-' || hex(randomblob(6))),
       id, 0, 'Rangs',
       strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
FROM campaigns;

INSERT INTO ranks (id, scale_id, position, name, description, color, icon, value)
WITH defaults (position, name, color, icon, value, description) AS (VALUES
    (0, 'Déficient', '#6b6b7a', '▽', 5, 'Bien en dessous du commun.'),
    (1, 'Faible', '#8a8799', '◇', 15, 'En dessous du commun.'),
    (2, 'Novice', '#9fb3a0', '○', 25, 'Les premiers pas.'),
    (3, 'Apprenti', '#6fbf8e', '◔', 35, 'Des bases acquises, encore hésitantes.'),
    (4, 'Intermédiaire', '#4fa3a5', '◑', 45, 'Le niveau d''une personne exercée.'),
    (5, 'Confirmé', '#4a8fd0', '◕', 55, 'Fiable dans la plupart des situations.'),
    (6, 'Compétent', '#5a78e0', '●', 65, 'Un savoir-faire reconnu.'),
    (7, 'Expert', '#8f84ff', '★', 75, 'Parmi les meilleurs d''une région.'),
    (8, 'Maître', '#b36ae2', '✦', 85, 'Une référence, que d''autres viennent consulter.'),
    (9, 'Grand Maître', '#d45fa8', '✧', 92, 'Une poignée d''êtres à ce niveau par génération.'),
    (10, 'Légendaire', '#e0b35a', '♛', 96, 'Le sujet des chansons et des récits.'),
    (11, 'Mythique', '#f08a4b', '✺', 99, 'Au-delà de ce que les mortels atteignent.'),
    (12, 'Divin', '#f7f1d6', '☀', 100, 'Le domaine des dieux.')
)
SELECT lower(hex(randomblob(4)) || '-' || hex(randomblob(2)) || '-4'
             || substr(hex(randomblob(2)), 2) || '-'
             || substr('89ab', 1 + (abs(random()) % 4), 1)
             || substr(hex(randomblob(2)), 2) || '-' || hex(randomblob(6))),
       s.id, d.position, d.name, d.description, d.color, d.icon, d.value
FROM rank_scales s CROSS JOIN defaults d;

INSERT INTO stat_definitions (id, campaign_id, scale_id, position, name, description)
WITH defaults (position, name, description) AS (VALUES
    (0, 'Force', 'Puissance physique : soulever, frapper, forcer.'),
    (1, 'Agilité', 'Adresse, souplesse, précision des gestes.'),
    (2, 'Constitution', 'Robustesse du corps, résistance aux maladies et aux poisons.'),
    (3, 'Intelligence', 'Raisonnement, mémoire, savoir.'),
    (4, 'Sagesse', 'Jugement, intuition, connaissance de soi et des autres.'),
    (5, 'Perception', 'Voir, entendre, remarquer ce qui échappe aux autres.'),
    (6, 'Charisme', 'Présence, éloquence, influence sur autrui.'),
    (7, 'Volonté', 'Force de caractère, résistance à la peur et à la manipulation.'),
    (8, 'Chance', 'Ce que le destin accorde, ou refuse.'),
    (9, 'Résistance physique', 'Encaisser les coups, la fatigue, les blessures.'),
    (10, 'Résistance magique', 'Tenir face aux sorts et aux forces surnaturelles.'),
    (11, 'Vitesse', 'Rapidité de déplacement et de réaction.'),
    (12, 'Endurance', 'Tenir dans la durée : marches, combats, efforts prolongés.')
)
SELECT lower(hex(randomblob(4)) || '-' || hex(randomblob(2)) || '-4'
             || substr(hex(randomblob(2)), 2) || '-'
             || substr('89ab', 1 + (abs(random()) % 4), 1)
             || substr(hex(randomblob(2)), 2) || '-' || hex(randomblob(6))),
       s.campaign_id, s.id, d.position, d.name, d.description
FROM rank_scales s CROSS JOIN defaults d;
