-- Fiche complète des personnages (phase 3) : identité détaillée, progression,
-- état. Un document JSON validé par `jdr_core::CharacterSheet` : rien n'y est
-- référencé par d'autres tables, et `{}` est une fiche vide.
ALTER TABLE characters ADD COLUMN sheet TEXT NOT NULL DEFAULT '{}';

-- Champs de la fiche que les joueurs peuvent modifier quand le MJ le permet
-- (`players_edit_characters`). Par défaut, ce qui était modifiable jusqu'ici :
-- la présentation.
ALTER TABLE campaigns ADD COLUMN player_fields TEXT NOT NULL
    DEFAULT '["name","concept","description","portrait"]';
