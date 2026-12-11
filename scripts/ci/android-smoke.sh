#!/usr/bin/env bash
# Essai de l'application Android sur un émulateur déjà démarré.
#
# Vérifie que l'application s'installe et démarre, que son serveur embarqué
# répond et enregistre dans sa base, puis utilise l'application comme le
# ferait une personne — au doigt et au clavier à l'écran — en capturant ce
# que l'écran affiche à chaque étape.
#
# Usage : android-smoke.sh <fichier.apk> <dossier de sortie>
set -uo pipefail

apk="$1"
out="$2"
here="$(cd "$(dirname "$0")" && pwd)"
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

# Cookies de la session du MJ ouverte par ce script (voir plus bas).
jar="$(mktemp)"

# Nombre de campagnes enregistrées, lu dans l'API.
campaign_count() {
    curl -fsS -b "$jar" "$api/campaigns" | python3 -c 'import json, sys; print(len(json.load(sys.stdin)))'
}

echo "== Installation"
adb install -r "$apk"

echo "== Démarrage"
adb logcat -c || true
# Le clavier à l'écran doit apparaître même si l'émulateur a un clavier physique.
adb shell settings put secure show_ime_with_hard_keyboard 1 || true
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

echo "== Connexion locale du MJ, création d'une campagne par l'API, puis relecture"
# Le transfert de port d'adb fait arriver les requêtes sur l'adresse locale du
# téléphone : c'est bien la connexion locale du MJ qui s'applique.
curl -fsS -c "$jar" -X POST -H 'Content-Type: application/json' -d '{}' \
    "$api/auth/gm/local" > /dev/null
curl -fsS -b "$jar" -X POST -H 'Content-Type: application/json' \
    -d '{"name":"Campagne créée sous Android"}' "$api/campaigns"
echo
curl -fsS -b "$jar" "$api/campaigns" | grep -q 'Campagne créée sous Android'

echo "== Capture de l'écran d'accueil"
sleep 15
adb exec-out screencap -p > "$out/android-accueil.png"

echo "== Au doigt : ouverture de l'espace du maître du jeu"
python3 "$here/android-tap.py" text "Maître du jeu"
sleep 5
adb exec-out screencap -p > "$out/android-campagnes.png"

echo "== Au doigt et au clavier à l'écran : création d'une campagne"
before="$(campaign_count)"
python3 "$here/android-tap.py" text "Nouvelle campagne"
sleep 3
# Le premier champ de saisie du formulaire est le nom de la campagne.
python3 "$here/android-tap.py" class android.widget.EditText
sleep 5
adb shell input text 'Campagne%ssaisie%sau%sclavier'
sleep 3
adb exec-out screencap -p > "$out/android-saisie.png"

# La touche Entrée valide le formulaire.
adb shell input keyevent KEYCODE_ENTER
created=0
for _ in $(seq 1 20); do
    if [ "$(campaign_count)" = "$((before + 1))" ]; then
        created=1
        break
    fi
    sleep 1
done
echo "Campagnes enregistrées :"
curl -fsS -b "$jar" "$api/campaigns" | python3 -c 'import json, sys; [print("  -", c["name"]) for c in json.load(sys.stdin)]'
if [ "$created" != 1 ]; then
    echo "Le formulaire validé au clavier n'a pas créé de campagne." >&2
    exit 1
fi
sleep 5
adb exec-out screencap -p > "$out/android-campagne.png"

echo "== Espace joueur : rejoindre une partie à distance"
# Le panneau est le premier de l'espace joueur dans l'application. Sur
# Android, une adresse en HTTP hors de l'appareil est refusée avant toute
# connexion (la fenêtre ne pourrait pas l'ouvrir), avec la marche à suivre.
python3 "$here/android-tap.py" text "Joueur"
sleep 5
python3 "$here/android-tap.py" see "Code d'invitation ou adresse du serveur"
python3 "$here/android-tap.py" class android.widget.EditText
sleep 3
adb shell input text 'http://192.168.1.20:7878'
sleep 2
# Tabulation vers le bouton « Rejoindre », puis Entrée : rien ne dépend de la
# place que laisse le clavier à l'écran.
adb shell input keyevent KEYCODE_TAB
adb shell input keyevent KEYCODE_ENTER
sleep 2
python3 "$here/android-tap.py" see "n'ouvre que les serveurs en https"
adb exec-out screencap -p > "$out/android-rejoindre.png"

echo "== L'application tourne-t-elle toujours ?"
adb shell pidof "$package"

echo "Essai Android réussi."
