#!/usr/bin/env python3
"""Touche un élément de l'écran d'un appareil Android relié par adb.

L'élément est cherché dans l'arbre d'accessibilité de l'écran (uiautomator),
qui contient aussi le contenu de la WebView : l'essai ne dépend donc d'aucune
coordonnée écrite en dur, et échoue si l'élément n'est pas réellement affiché.

Usage :
    android-tap.py text "Nouvelle campagne"       élément portant ce texte
    android-tap.py class android.widget.EditText  premier élément de cette classe
    android-tap.py see "https://"                 attend un texte qui contient
                                                  celui-ci, sans rien toucher
"""

import re
import subprocess
import sys
import time
import xml.etree.ElementTree as ET

REMOTE_DUMP = "/sdcard/jdr-tool-ecran.xml"
BOUNDS = re.compile(r"\[(-?\d+),(-?\d+)\]\[(-?\d+),(-?\d+)\]")
# La WebView ne construit son arbre d'accessibilité qu'à la première demande :
# les premières lectures peuvent donc ne rien contenir.
ATTEMPTS = 12
PAUSE_SECONDS = 2


def adb(*args):
    return subprocess.run(["adb", *args], capture_output=True, timeout=90, check=False)


def read_screen():
    """Renvoie l'arbre de l'écran, ou None s'il n'a pas pu être lu."""
    adb("shell", "rm", "-f", REMOTE_DUMP)
    adb("shell", "uiautomator", "dump", REMOTE_DUMP)
    raw = adb("exec-out", "cat", REMOTE_DUMP).stdout
    try:
        return ET.fromstring(raw)
    except ET.ParseError:
        return None


def normalized(text):
    return " ".join((text or "").split()).casefold()


def labels(node):
    return [node.get("text"), node.get("content-desc")]


def center(node):
    """Centre de l'élément, ou None s'il n'occupe aucune place à l'écran."""
    found = BOUNDS.fullmatch(node.get("bounds", ""))
    if not found:
        return None
    left, top, right, bottom = (int(value) for value in found.groups())
    if right <= left or bottom <= top:
        return None
    return (left + right) // 2, (top + bottom) // 2


def find(root, attribute, wanted):
    for node in root.iter("node"):
        if attribute == "see":
            hit = any(normalized(wanted) in normalized(label) for label in labels(node))
        elif attribute == "text":
            hit = normalized(wanted) in (normalized(label) for label in labels(node))
        else:
            hit = node.get(attribute) == wanted
        if hit and center(node):
            return node
    return None


APP_LABEL = "JDR Tool"


def frozen_app_dialog(root):
    """Fenêtre « … ne répond pas » d'Android : renvoie (titre, bouton
    « Attendre ») si elle est affichée, sinon None."""
    title = wait = None
    for node in root.iter("node"):
        resource = node.get("resource-id", "")
        if resource == "android:id/alertTitle":
            title = node.get("text") or ""
        elif resource == "android:id/aerr_wait":
            wait = node
    if wait is None or not center(wait):
        return None
    return title or "", wait


def main():
    if len(sys.argv) != 3 or sys.argv[1] not in ("text", "class", "see"):
        print(__doc__, file=sys.stderr)
        return 2
    attribute, wanted = sys.argv[1], sys.argv[2]

    root = None
    for attempt in range(1, ATTEMPTS + 1):
        root = read_screen()
        dialog = frozen_app_dialog(root) if root is not None else None
        if dialog is not None:
            title, wait = dialog
            # Une application du système figée par l'émulateur (le lanceur,
            # souvent) masque l'écran : on la laisse attendre et on continue.
            # Si c'est JDR Tool qui ne répond plus, l'essai échoue.
            if APP_LABEL.casefold() in title.casefold():
                print(f"JDR Tool ne répond plus : « {title} »", file=sys.stderr)
                return 1
            x, y = center(wait)
            print(f"Fenêtre du système « {title} » : « Attendre » touché")
            adb("shell", "input", "tap", str(x), str(y))
            time.sleep(PAUSE_SECONDS)
            continue
        node = find(root, attribute, wanted) if root is not None else None
        if node is not None and attribute == "see":
            print(f"« {wanted} » affiché : {node.get('text') or node.get('content-desc')}")
            return 0
        if node is not None:
            x, y = center(node)
            print(f"« {wanted} » affiché en {node.get('bounds')} : touché en ({x}, {y})")
            adb("shell", "input", "tap", str(x), str(y))
            return 0
        print(f"« {wanted} » introuvable à l'écran (lecture {attempt}/{ATTEMPTS})")
        time.sleep(PAUSE_SECONDS)

    print(f"Élément introuvable : {attribute} = {wanted}", file=sys.stderr)
    if root is None:
        print("L'écran n'a pas pu être lu.", file=sys.stderr)
    else:
        seen = sorted({label.strip() for node in root.iter("node") for label in labels(node) if label and label.strip()})
        print("Textes présents à l'écran : " + " | ".join(seen), file=sys.stderr)
    return 1


if __name__ == "__main__":
    sys.exit(main())
