#!/usr/bin/env python3
"""Régénère les images dérivées du logo (assets/logo.png).

    python scripts/make-logo-assets.py

Demande Python 3 avec Pillow, et Node.js (npm ci fait dans apps/native) pour
les icônes de l'application.

Le logo d'origine a un contour semi-transparent et irrégulier, pensé pour un
fond sombre : sur un fond clair il laisse voir un halo, et même sur un fond
sombre son bord se devine. Il n'est donc jamais montré tel quel en grand :

  - sur une tuile sombre aux coins arrondis, pour tout ce qui s'affiche sur un
    fond qu'on ne maîtrise pas : README, icône de l'application sur le bureau,
    icône d'onglet du navigateur ;
  - sur un fond sombre aux bords fondus, pour l'écran d'accueil ;
  - tel quel seulement en petit (en-tête de l'interface) et pour l'icône
    adaptative d'Android, où le système fournit le fond et la découpe.
"""

import json
import shutil
import subprocess
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parent.parent
SOURCE = ROOT / "assets" / "logo.png"
FRONTEND = ROOT / "apps" / "frontend" / "assets"
NATIVE = ROOT / "apps" / "native"
WORK = ROOT / "target" / "logo"

# Fond de l'application (variables CSS --night-900 et --night-950).
BACKGROUND = (10, 13, 24)
BACKGROUND_HEX = "#0a0d18"
DEEP_BACKGROUND = (7, 9, 18)


def resized(logo: Image.Image, size: int) -> Image.Image:
    return logo.resize((size, size), Image.LANCZOS)


def tile(logo: Image.Image, size: int) -> Image.Image:
    """Le logo sur une tuile sombre aux coins arrondis."""
    # Le masque est dessiné quatre fois plus grand puis réduit, pour un bord net.
    oversampling = 4
    big = size * oversampling
    mask = Image.new("L", (big, big), 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, big - 1, big - 1), radius=round(big * 0.18), fill=255)
    mask = mask.resize((size, size), Image.LANCZOS)

    image = Image.new("RGBA", (size, size), BACKGROUND + (255,))
    inner = round(size * 0.94)
    offset = (size - inner) // 2
    image.alpha_composite(resized(logo, inner), (offset, offset))
    image.putalpha(mask)
    return image


def aura(logo: Image.Image, size: int) -> Image.Image:
    """Le logo sur un fond sombre aux bords fondus, pour l'écran d'accueil.

    Le contour irrégulier du logo disparaît dans un fond de la couleur de la
    page, dont le bord s'estompe au lieu de s'arrêter net.
    """
    oversampling = 2
    big = size * oversampling
    margin = round(big * 0.05)
    mask = Image.new("L", (big, big), 0)
    ImageDraw.Draw(mask).rounded_rectangle(
        (margin, margin, big - 1 - margin, big - 1 - margin), radius=round(big * 0.24), fill=255
    )
    mask = mask.filter(ImageFilter.GaussianBlur(big * 0.045)).resize((size, size), Image.LANCZOS)

    image = Image.new("RGBA", (size, size), DEEP_BACKGROUND + (255,))
    image.putalpha(mask)
    inner = round(size * 0.90)
    offset = (size - inner) // 2
    layer = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    layer.alpha_composite(resized(logo, inner), (offset, offset))
    return Image.alpha_composite(image, layer)


def adaptive_foreground(logo: Image.Image, size: int) -> Image.Image:
    """Le calque de premier plan de l'icône adaptative d'Android.

    Le lanceur ne montre que la partie centrale du calque (un disque dont le
    diamètre vaut les deux tiers du côté, sur les appareils les plus stricts) :
    le logo est donc réduit pour y tenir en entier, bandeau du nom compris.
    """
    image = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    inner = round(size * 0.60)
    offset = (size - inner) // 2
    image.alpha_composite(resized(logo, inner), (offset, offset))
    return image


def save(image: Image.Image, path: Path, **options) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    image.save(path, **options)
    print(f"{path.relative_to(ROOT).as_posix():45s} {image.width}x{image.height}  {path.stat().st_size / 1024:6.0f} Ko")


def main() -> None:
    logo = Image.open(SOURCE).convert("RGBA")

    # README : affiché à 340 px de large, fourni au double pour les écrans denses.
    save(tile(logo, 680), ROOT / "assets" / "logo-readme.webp", format="WEBP", quality=88, method=6)

    # Interface : grand logo de l'accueil, petit logo de l'en-tête, icône d'onglet.
    save(aura(logo, 640), FRONTEND / "logo-640.webp", format="WEBP", quality=88, method=6)
    save(resized(logo, 96), FRONTEND / "logo-96.png", optimize=True)
    save(tile(logo, 64), FRONTEND / "favicon.png", optimize=True)

    # Icônes de l'application : la tuile pour le bureau ; pour l'icône adaptative
    # d'Android, le logo brut (avec sa marge) sur la couleur de fond.
    WORK.mkdir(parents=True, exist_ok=True)
    save(tile(logo, 1024), WORK / "icon.png")
    save(adaptive_foreground(logo, 1024), WORK / "android-foreground.png")
    manifest = WORK / "app-icon.json"
    manifest.write_text(
        json.dumps(
            {
                "default": "icon.png",
                "bg_color": BACKGROUND_HEX,
                "android_fg": "android-foreground.png",
                # Le calque fourni porte déjà sa marge : pas de réduction en plus.
                "android_fg_scale": 100,
            }
        ),
        encoding="utf-8",
    )
    npx = "npx.cmd" if sys.platform == "win32" else "npx"
    subprocess.run([npx, "tauri", "icon", str(manifest), "--output", str(NATIVE / "icons")], cwd=NATIVE, check=True)
    # L'application ne vise ni iOS, ni macOS, ni le Microsoft Store : leurs
    # icônes ne sont pas conservées (tauri.conf.json ne les référence pas).
    shutil.rmtree(NATIVE / "icons" / "ios", ignore_errors=True)
    for unused in [NATIVE / "icons" / "icon.icns", *(NATIVE / "icons").glob("*Logo.png")]:
        unused.unlink(missing_ok=True)


if __name__ == "__main__":
    main()
