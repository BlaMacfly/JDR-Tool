"""Dessine le curseur animé de JDR Tool (applications Windows et Linux).

Dessin original, entièrement produit par ce script : une pointe à encoche en
or ciselé, sertie d'une gemme arcanique taillée en facettes, aux couleurs de
l'interface (`--gold-*`, `--arcane`). Un reflet irisé parcourt la gemme en
boucle, et une étincelle s'allume à la pointe.

Chaque image est rendue à 16 fois sa taille puis réduite (anticrénelage), en
deux tailles : 32 px (écrans à 100 %) et 64 px (écrans à 200 %). Le point
actif est la pointe, en (1, 1) à 32 px.

    python scripts/make-cursor.py [dossier de sortie] [planche.png]

Écrit `curseur-32-NN.png` et `curseur-64-NN.png` (NN = 00 à 11) dans
`apps/native/curseur/` par défaut et, si on le demande, une planche d'aperçu
agrandie sur fond sombre et sur fond clair. Demande Pillow et numpy.
"""

import colorsys
import math
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

FRAMES = 12
SCALE = 16  # rendu à 16 fois la taille de 32 px
SIZE = 32 * SCALE

# Contour de la pointe, en pixels d'une image de 32 px : la pointe, le bord
# gauche, l'encoche, l'aile droite.
OUTLINE = [(1.0, 1.0), (1.9, 24.0), (7.9, 18.0), (18.6, 16.6)]
GOLD_WIDTH = 2.5  # épaisseur de la monture
SHADOW = (1.1, 1.6)  # décalage de l'ombre portée

GOLD_LIGHT = np.array([0xF6, 0xDA, 0x96]) / 255
GOLD_MID = np.array([0xC8, 0x94, 0x3A]) / 255
GOLD_DARK = np.array([0x5E, 0x40, 0x16]) / 255
GEM_DEEP = np.array([0x1E, 0x17, 0x5C]) / 255
GEM_MID = np.array([0x4B, 0x43, 0xC8]) / 255
GEM_LIGHT = np.array([0xA9, 0xA2, 0xFF]) / 255


def scaled(points):
    return [(x * SCALE, y * SCALE) for x, y in points]


def inset(points, distance):
    """Polygone décalé vers l'intérieur (sommets à onglet)."""
    n = len(points)
    area = sum(points[i][0] * points[(i + 1) % n][1] - points[(i + 1) % n][0] * points[i][1] for i in range(n))
    side = 1 if area > 0 else -1
    lines = []
    for i in range(n):
        (x1, y1), (x2, y2) = points[i], points[(i + 1) % n]
        dx, dy = x2 - x1, y2 - y1
        length = math.hypot(dx, dy)
        nx, ny = -dy / length * side, dx / length * side
        lines.append(((x1 + nx * distance, y1 + ny * distance), (dx, dy)))
    result = []
    for i in range(n):
        (p, r), (q, s) = lines[i - 1], lines[i]
        cross = r[0] * s[1] - r[1] * s[0]
        t = ((q[0] - p[0]) * s[1] - (q[1] - p[1]) * s[0]) / cross
        result.append((p[0] + t * r[0], p[1] + t * r[1]))
    return result


def mask(points):
    image = Image.new("L", (SIZE, SIZE), 0)
    ImageDraw.Draw(image).polygon(scaled(points), fill=255)
    return np.asarray(image, dtype=np.float32) / 255


GRID_Y, GRID_X = np.mgrid[0:SIZE, 0:SIZE].astype(np.float32) / SCALE


def lerp(a, b, t):
    return a + (b - a) * t[..., None]


def gold_layer(outer, inner):
    """Monture : or éclairé d'en haut à gauche, biseau clair à l'extérieur,
    filet sombre contre la gemme."""
    ring = np.clip(outer - inner, 0, 1)
    light = np.clip(1.0 - (GRID_X * 0.55 + GRID_Y * 0.45) / 22, 0, 1)
    color = lerp(GOLD_MID, GOLD_LIGHT, light**1.4)
    # Filet sombre le long de la gemme, liseré clair le long du bord.
    near_gem = mask(inset(OUTLINE, GOLD_WIDTH * 0.62)) - inner
    color = lerp(color, GOLD_DARK, np.clip(near_gem, 0, 1) * 0.85)
    edge = outer - mask(inset(OUTLINE, 0.55))
    color = lerp(color, GOLD_LIGHT, np.clip(edge, 0, 1) * 0.55)
    return color, ring


def gem_layer(inner_points, phase):
    """Gemme taillée : une facette par côté autour d'un sommet central, le
    reflet irisé qui la traverse selon `phase` (0 → 1)."""
    center = (6.2, 11.4)
    color = np.zeros((SIZE, SIZE, 3), dtype=np.float32)
    n = len(inner_points)
    for i in range(n):
        a, b = inner_points[i], inner_points[(i + 1) % n]
        facet = mask([center, a, b])
        # Éclairage de la facette selon la direction de son côté extérieur.
        mx, my = (a[0] + b[0]) / 2 - center[0], (a[1] + b[1]) / 2 - center[1]
        norm = math.hypot(mx, my)
        facing = -(mx * 0.62 + my * 0.78) / norm  # lumière venue d'en haut à gauche
        shade = 0.45 + 0.5 * facing
        base = lerp(GEM_DEEP, GEM_MID, np.full((SIZE, SIZE), shade, dtype=np.float32))
        # Dégradé dans la facette : plus clair vers le centre.
        distance = np.hypot(GRID_X - center[0], GRID_Y - center[1])
        base = lerp(base, GEM_LIGHT, np.clip(0.42 - distance / 30, 0, 1))
        color += base * facet[..., None]
    # Reflet irisé : une bande diagonale qui balaie la gemme, dont la teinte
    # varie le long de la bande (cyan, violet, rose, or pâle).
    along = (GRID_X + GRID_Y - 2) / 32  # 0 à la pointe, 1 au bout
    across = (GRID_X - GRID_Y) / 24
    # Des bandes espacées de 0,55 qui avancent d'autant à chaque boucle : il y
    # a toujours un reflet en vue, et la boucle se referme sans saut.
    band = np.zeros_like(along)
    for offset in (-0.55, 0.0, 0.55, 1.1):
        sweep = phase * 0.55 + offset
        band = np.maximum(band, np.exp(-(((along - sweep) / 0.1) ** 2)))
    hue = (0.5 + across * 1.4 + along * 0.9 - phase * 0.3) % 1.0
    rainbow = np.stack(
        np.vectorize(lambda h: colorsys.hsv_to_rgb(h, 0.62, 1.0), otypes=[float, float, float])(hue),
        axis=-1,
    ).astype(np.float32)
    color = color + (rainbow - color) * (band * 0.78)[..., None]
    # Petit éclat fixe près de la pointe.
    glint = np.exp(-(((GRID_X - 3.6) ** 2 + (GRID_Y - 6.4) ** 2) / 1.1))
    color = lerp(color, np.ones(3, dtype=np.float32), glint * 0.55)
    return np.clip(color, 0, 1)


def sparkle(frame):
    """Étincelle à quatre branches sur la pointe, qui s'allume et s'éteint."""
    life = max(0.0, math.sin(math.pi * (frame - 6) / 5)) if 6 <= frame <= 11 else 0.0
    image = Image.new("L", (SIZE, SIZE), 0)
    if life <= 0:
        return np.zeros((SIZE, SIZE), dtype=np.float32)
    draw = ImageDraw.Draw(image)
    cx, cy = 5.2 * SCALE, 9.0 * SCALE
    long, short = 3.4 * SCALE * life, 0.5 * SCALE * life
    for dx, dy in ((1, 0), (0, 1)):
        draw.polygon(
            [
                (cx - dx * long, cy - dy * long),
                (cx + dy * short, cy + dx * short),
                (cx + dx * long, cy + dy * long),
                (cx - dy * short, cy - dx * short),
            ],
            fill=255,
        )
    image = image.filter(ImageFilter.GaussianBlur(SCALE * 0.25))
    return np.asarray(image, dtype=np.float32) / 255 * life


def frame_image(frame):
    outer = mask(OUTLINE)
    inner_points = inset(OUTLINE, GOLD_WIDTH)
    inner = mask(inner_points)
    phase = frame / FRAMES

    gold, ring = gold_layer(outer, inner)
    gem = gem_layer(inner_points, phase)
    color = gold * ring[..., None] + gem * inner[..., None]
    alpha = np.clip(ring + inner, 0, 1)

    # Ombre portée, sous la pointe, pour rester visible sur fond clair.
    shadow = Image.fromarray((outer * 255).astype(np.uint8)).filter(ImageFilter.GaussianBlur(SCALE * 0.9))
    shadow = np.roll(np.asarray(shadow, dtype=np.float32) / 255, (int(SHADOW[1] * SCALE), int(SHADOW[0] * SCALE)), (0, 1))
    shadow_alpha = shadow * 0.55 * (1 - alpha)

    spark = sparkle(frame)
    color = color * alpha[..., None] + (1 - color * alpha[..., None]) * 0  # prémultiplié
    out_alpha = alpha + shadow_alpha
    out_alpha = out_alpha + spark * (1 - out_alpha)
    color = color + (np.array([1.0, 0.97, 0.88], dtype=np.float32) - color) * spark[..., None]
    rgb = np.where(out_alpha[..., None] > 0, color / np.maximum(out_alpha, 1e-6)[..., None], 0)
    rgba = np.dstack([np.clip(rgb, 0, 1), np.clip(out_alpha, 0, 1)])
    return Image.fromarray((rgba * 255 + 0.5).astype(np.uint8), "RGBA")


def reduce(image, size):
    """Réduction en alpha prémultiplié (sans liseré sombre sur les bords)."""
    data = np.asarray(image, dtype=np.float32) / 255
    premultiplied = np.dstack([data[..., :3] * data[..., 3:], data[..., 3]])
    big = Image.fromarray((premultiplied * 255).astype(np.uint8), "RGBA")
    small = np.asarray(big.resize((size, size), Image.Resampling.BOX), dtype=np.float32) / 255
    alpha = small[..., 3:]
    rgb = np.where(alpha > 0, small[..., :3] / np.maximum(alpha, 1e-6), 0)
    return Image.fromarray((np.dstack([np.clip(rgb, 0, 1), alpha]) * 255 + 0.5).astype(np.uint8), "RGBA")


def main():
    root = Path(__file__).resolve().parent.parent
    out = Path(sys.argv[1]) if len(sys.argv) > 1 else root / "apps" / "native" / "curseur"
    out.mkdir(parents=True, exist_ok=True)
    sheet = Image.new("RGBA", (64 * FRAMES * 3, 64 * 3 * 2), (0, 0, 0, 0))
    for frame in range(FRAMES):
        image = frame_image(frame)
        for size in (32, 64):
            reduce(image, size).save(out / f"curseur-{size}-{frame:02d}.png", optimize=True)
        preview = reduce(image, 64).resize((64 * 3, 64 * 3), Image.Resampling.NEAREST)
        for row, background in enumerate(((0x12, 0x17, 0x29, 255), (0xEC, 0xE5, 0xD3, 255))):
            tile = Image.new("RGBA", preview.size, background)
            tile.alpha_composite(preview)
            sheet.paste(tile, (frame * 64 * 3, row * 64 * 3))
    if len(sys.argv) > 2:
        sheet.save(sys.argv[2])
    print(f"{FRAMES} images écrites dans {out}")


if __name__ == "__main__":
    main()
