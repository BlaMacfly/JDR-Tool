-- Lancers masqués aux joueurs (phase 6).
--
-- Avec le système hybride, le lancer d'un sort résolu pour un personnage
-- (`2d6+21`) et le détail de ses dés trahiraient des valeurs internes. Les
-- joueurs voient alors la formule écrite (`2d6 + [Intelligence] / 2`) et le
-- total ; le MJ voit tout. NULL : rien à masquer.
ALTER TABLE dice_rolls ADD COLUMN shown_expression TEXT
    CHECK (shown_expression IS NULL OR shown_expression <> '');
