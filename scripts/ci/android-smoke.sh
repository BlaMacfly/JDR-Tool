#!/usr/bin/env bash
# Essai de l'application Android sur un émulateur déjà démarré.
#
# Vérifie que l'application s'installe et démarre, que son serveur embarqué
# répond et enregistre dans sa base, puis capture ce que l'écran affiche.
#
# Usage : android-smoke.sh <fichier.apk> <dossier de sortie>
set -uo pipefail

apk="$1"
out="$2"
package="io.github.blamacfly.jdrtool"
api="http://127.0.0.1:17878/api"

mkdir -p "$out"

# Quoi qu'il arrive, on garde le journal du téléphone et une capture d'écran.
finish() {
    status=$?
    adb exec-out screencap -p > "$out/android-final.png" 2>/dev/null || true
    adb logcat -d > "$out/logcat.txt" 2>/dev/null || true
    if [ "$status" != 0 ]; then
        echo "== Dernières lignes du journal concernant l'application" >&2
        grep -iE "jdrtool|AndroidRuntime|FATAL|RustStdoutStderr|chromium" "$out/logcat.txt" | tail -80 >&2 || true
    fi
    exit "$status"
}
trap finish EXIT
set -e

echo "== Installation"
adb install -r "$apk"

echo "== Démarrage"
adb logcat -c || true
adb shell am start -W -n "$package/.MainActivity"
adb forward tcp:17878 tcp:17878

echo "== Attente du serveur embarqué"
ready=0
for _ in $(seq 1 90); do
    if curl -fsS "$api/health"; then
        ready=1
        break
    fi
    sleep 1
done
echo
if [ "$ready" != 1 ]; then
    echo "Le serveur embarqué ne répond pas." >&2
    exit 1
fi

echo "== Création d'une campagne, puis relecture"
curl -fsS -X POST -H 'Content-Type: application/json' \
    -d '{"name":"Campagne créée sous Android"}' "$api/campaigns"
echo
curl -fsS "$api/campaigns" | grep -q 'Campagne créée sous Android'

echo "== Capture de l'écran d'accueil"
sleep 15
adb exec-out screencap -p > "$out/android-accueil.png"

echo "== Navigation au clavier vers l'espace MJ"
adb shell input keyevent KEYCODE_TAB
adb shell input keyevent KEYCODE_TAB
adb shell input keyevent KEYCODE_ENTER
sleep 5
adb exec-out screencap -p > "$out/android-campagnes.png"

echo "== L'application tourne-t-elle toujours ?"
adb shell pidof "$package"

echo "Essai Android réussi."
