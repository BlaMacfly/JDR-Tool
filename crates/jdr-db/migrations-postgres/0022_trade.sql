-- Monnaies, bourses et étals des marchands (après la 1.0). Valeurs et
-- acomptes en centièmes, dans l'unité de la valeur des objets.

-- Poids d'une rareté dans les tirages au sort. Au départ, chacune est deux
-- fois moins fréquente que la précédente.
ALTER TABLE item_rarities ADD COLUMN frequency BIGINT NOT NULL DEFAULT 1
    CHECK (frequency BETWEEN 0 AND 10000);

UPDATE item_rarities SET frequency = 1::bigint << (
    SELECT COUNT(*)::int FROM item_rarities r
    WHERE r.campaign_id = item_rarities.campaign_id AND r.position > item_rarities.position);

CREATE TABLE currencies (
    id          TEXT PRIMARY KEY NOT NULL,
    campaign_id TEXT NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE DEFERRABLE,
    position    BIGINT NOT NULL,
    name        TEXT NOT NULL CHECK (length(name) > 0),
    symbol      TEXT NOT NULL CHECK (length(symbol) > 0),
    -- NULL : hors du change.
    value       BIGINT CHECK (value IS NULL OR value BETWEEN 1 AND 100000000)
);

CREATE INDEX idx_currencies_campaign ON currencies (campaign_id, position);

-- Les monnaies de départ, pour les campagnes existantes (l'ordre suit
-- `position`).
INSERT INTO currencies (id, campaign_id, position, name, symbol, value)
WITH defaults (position, name, symbol, value) AS (VALUES
    (0, 'Pièce d''or', 'po', 100),
    (1, 'Pièce d''argent', 'pa', 10),
    (2, 'Pièce de cuivre', 'pc', 1)
)
SELECT gen_random_uuid()::text,
       c.id, d.position, d.name, d.symbol, d.value
FROM campaigns c CROSS JOIN defaults d;

-- Les pièces de chaque personnage ; pas de ligne : il n'en a pas.
CREATE TABLE character_purses (
    character_id TEXT NOT NULL REFERENCES characters (id) ON DELETE CASCADE DEFERRABLE,
    currency_id  TEXT NOT NULL REFERENCES currencies (id) ON DELETE CASCADE DEFERRABLE,
    coins        BIGINT NOT NULL CHECK (coins BETWEEN 1 AND 1000000000),
    PRIMARY KEY (character_id, currency_id)
);

CREATE INDEX idx_character_purses_currency ON character_purses (currency_id);

-- Étal d'un PNJ.
CREATE TABLE stalls (
    character_id    TEXT PRIMARY KEY NOT NULL REFERENCES characters (id) ON DELETE CASCADE DEFERRABLE,
    open            BOOLEAN NOT NULL,
    slots           BIGINT NOT NULL CHECK (slots BETWEEN 1 AND 50),
    adjustment      BIGINT NOT NULL CHECK (adjustment BETWEEN -90 AND 1000),
    -- NULL : pas de plafond.
    max_rarity_id   TEXT REFERENCES item_rarities (id) ON DELETE SET NULL DEFERRABLE,
    buys            BOOLEAN NOT NULL,
    buy_percent     BIGINT NOT NULL CHECK (buy_percent BETWEEN 1 AND 200),
    -- Codes des catégories rachetées, en JSON ; vide : toutes.
    buy_categories  TEXT NOT NULL DEFAULT '[]',
    resells         BOOLEAN NOT NULL,
    reserves        BOOLEAN NOT NULL,
    deposit_percent BIGINT NOT NULL CHECK (deposit_percent BETWEEN 0 AND 100),
    restocked_at    TEXT,
    updated_at      TEXT NOT NULL
);

CREATE INDEX idx_stalls_max_rarity ON stalls (max_rarity_id);

-- Ce que l'étal peut vendre.
CREATE TABLE stall_offers (
    character_id TEXT NOT NULL REFERENCES stalls (character_id) ON DELETE CASCADE DEFERRABLE,
    item_id      TEXT NOT NULL REFERENCES item_definitions (id) ON DELETE CASCADE DEFERRABLE,
    position     BIGINT NOT NULL,
    max_quantity BIGINT NOT NULL CHECK (max_quantity BETWEEN 1 AND 1000),
    PRIMARY KEY (character_id, item_id)
);

CREATE INDEX idx_stall_offers_item ON stall_offers (item_id);

-- Ce qu'il vend maintenant.
CREATE TABLE stall_stock (
    id           TEXT PRIMARY KEY NOT NULL,
    character_id TEXT NOT NULL REFERENCES stalls (character_id) ON DELETE CASCADE DEFERRABLE,
    item_id      TEXT NOT NULL REFERENCES item_definitions (id) ON DELETE CASCADE DEFERRABLE,
    rarity_id    TEXT REFERENCES item_rarities (id) ON DELETE SET NULL DEFERRABLE,
    quality_id   TEXT REFERENCES item_qualities (id) ON DELETE SET NULL DEFERRABLE,
    position     BIGINT NOT NULL,
    quantity     BIGINT NOT NULL CHECK (quantity BETWEEN 1 AND 1000000),
    -- Pour qui l'exemplaire est mis de côté, et l'acompte versé.
    reserved_for TEXT REFERENCES characters (id) ON DELETE SET NULL DEFERRABLE,
    deposit      BIGINT NOT NULL DEFAULT 0 CHECK (deposit BETWEEN 0 AND 100000000000)
);

CREATE INDEX idx_stall_stock_stall ON stall_stock (character_id, position);
CREATE INDEX idx_stall_stock_item ON stall_stock (item_id);
CREATE INDEX idx_stall_stock_rarity ON stall_stock (rarity_id);
CREATE INDEX idx_stall_stock_quality ON stall_stock (quality_id);
CREATE INDEX idx_stall_stock_reserved ON stall_stock (reserved_for);
