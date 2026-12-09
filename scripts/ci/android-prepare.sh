#!/usr/bin/env bash
# Adapte le projet Android généré par `tauri android init` :
#   1. installe les icônes de l'application ;
#   2. autorise la WebView à joindre le serveur embarqué sur la boucle locale.
#
# Le projet généré n'est pas versionné : ce script porte les seules
# différences avec le modèle de Tauri, et échoue bruyamment si ce modèle a
# changé au point de ne plus pouvoir les appliquer.
set -euo pipefail

cd "$(dirname "$0")/../../apps/native"

manifest=gen/android/app/src/main/AndroidManifest.xml
res=gen/android/app/src/main/res

if [ ! -f "$manifest" ]; then
    echo "Projet Android introuvable : lancez d'abord « tauri android init »." >&2
    exit 1
fi

echo "== Icônes"
cp -r icons/android/. "$res/"

echo "== Configuration réseau"
# Par défaut Android interdit le HTTP non chiffré. L'interface de l'application
# est servie par son propre serveur, sur 127.0.0.1 : on l'autorise pour la
# boucle locale uniquement, et rien d'autre.
mkdir -p "$res/xml"
cp android/network_security_config.xml "$res/xml/network_security_config.xml"

# shellcheck disable=SC2016  # le texte `${usesCleartextTraffic}` est littéral
placeholder='android:usesCleartextTraffic="${usesCleartextTraffic}"'
if ! grep -qF "$placeholder" "$manifest"; then
    echo "Le manifeste généré ne contient plus « $placeholder »." >&2
    echo "Le modèle Android de Tauri a changé : adaptez scripts/ci/android-prepare.sh." >&2
    echo "---- $manifest ----" >&2
    cat "$manifest" >&2
    exit 1
fi
sed -i "s|${placeholder}|android:networkSecurityConfig=\"@xml/network_security_config\"|" "$manifest"

grep -qF 'android:networkSecurityConfig="@xml/network_security_config"' "$manifest"
echo "Projet Android prêt."
