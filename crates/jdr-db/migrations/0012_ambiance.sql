-- Musique d'ambiance diffusée par une campagne.

-- Au plus une ligne par campagne : sa présence veut dire « en cours de
-- diffusion ». La piste est un code de la banque fournie avec l'application
-- (`jdr-core`, `ambiance.rs`), vérifié par le serveur.
CREATE TABLE campaign_ambiance (
    campaign_id TEXT PRIMARY KEY NOT NULL REFERENCES campaigns (id) ON DELETE CASCADE,
    track       TEXT NOT NULL CHECK (length(track) > 0),
    started_at  TEXT NOT NULL
);
