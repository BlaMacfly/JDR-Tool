#!/usr/bin/env bash
# Essai de l'application de bureau Linux dans un affichage virtuel.
#
# Vérifie que l'application démarre, que son serveur embarqué répond et
# enregistre, puis capture ce que la fenêtre affiche réellement.
#
# Usage (sous xvfb-run) : linux-smoke.sh <binaire jdr-tool> <dossier de sortie>
set -euo pipefail

binary="$1"
out="$2"
api="http://127.0.0.1:17878/api"

# Une fenêtre restée vide — moteur de rendu en panne — donne une capture
# presque unie, de quelques dizaines de couleurs ; l'interface en affiche des
# milliers.
check_capture() {
    local file="$1" colors
    colors="$(identify -format '%k' "$file")"
    echo "$file : $colors couleurs distinctes"
    if [ "$colors" -lt 1000 ]; then
        echo "La capture $file est presque unie : la fenêtre n'affiche pas l'interface." >&2
        exit 1
    fi
}

mkdir -p "$out"
export JDR_DATA_DIR
JDR_DATA_DIR="$(mktemp -d)"
# Pas de carte graphique dans l'affichage virtuel.
export WEBKIT_DISABLE_COMPOSITING_MODE=1
export WEBKIT_DISABLE_DMABUF_RENDERER=1

# Un gestionnaire de fenêtres, pour que la fenêtre reçoive le clavier.
openbox &
sleep 1

"$binary" &
app=$!
trap 'kill "$app" 2>/dev/null || true' EXIT

echo "== Attente du serveur embarqué"
ready=0
for _ in $(seq 1 60); do
    if curl -fsS "$api/health"; then
        ready=1
        break
    fi
    if ! kill -0 "$app" 2>/dev/null; then
        echo "L'application s'est arrêtée avant d'être prête." >&2
        exit 1
    fi
    sleep 0.5
done
echo
if [ "$ready" != 1 ]; then
    echo "Le serveur embarqué ne répond pas." >&2
    exit 1
fi

echo "== Connexion locale du MJ, création d'une campagne, puis relecture"
jar="$(mktemp)"
curl -fsS -c "$jar" -X POST -H 'Content-Type: application/json' -d '{}' \
    "$api/auth/gm/local" > /dev/null
curl -fsS -b "$jar" -X POST -H 'Content-Type: application/json' \
    -d '{"name":"Campagne créée sous Linux"}' "$api/campaigns"
echo
curl -fsS -b "$jar" "$api/campaigns" | grep -q 'Campagne créée sous Linux'

echo "== Capture de l'écran d'accueil"
sleep 12
import -window root "$out/linux-accueil.png"
check_capture "$out/linux-accueil.png"

echo "== Navigation au clavier vers l'espace MJ"
xdotool mousemove 640 410
xdotool key Tab
xdotool key Tab
xdotool key Return
sleep 4
import -window root "$out/linux-campagnes.png"
check_capture "$out/linux-campagnes.png"

if ! kill -0 "$app" 2>/dev/null; then
    echo "L'application s'est arrêtée pendant l'essai." >&2
    exit 1
fi

echo "== Journal de l'application"
cat "$JDR_DATA_DIR/jdr-tool.log" || true
echo "Essai Linux réussi."
