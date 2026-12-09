#!/usr/bin/env bash
# Adapte le projet Android généré par `tauri android init` :
#   1. installe les icônes de l'application ;
#   2. autorise la WebView à joindre le serveur embarqué sur la boucle locale ;
#   3. remplace l'activité principale (barres du système, voir MainActivity.kt) ;
#   4. fait redimensionner le contenu quand le clavier à l'écran apparaît ;
#   5. donne à la fenêtre le fond sombre de l'application.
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

# Arrête tout si un fichier généré ne contient pas le texte attendu.
expect() {
    local file="$1" text="$2"
    if ! grep -qF -- "$text" "$file"; then
        echo "Le fichier généré $file ne contient pas « $text »." >&2
        echo "Le modèle Android de Tauri a changé : adaptez scripts/ci/android-prepare.sh." >&2
        echo "---- $file ----" >&2
        cat "$file" >&2
        exit 1
    fi
}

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
expect "$manifest" "$placeholder"
sed -i "s|${placeholder}|android:networkSecurityConfig=\"@xml/network_security_config\"|" "$manifest"
expect "$manifest" 'android:networkSecurityConfig="@xml/network_security_config"'

echo "== Activité principale"
activity="$(find gen/android/app/src/main/java -name MainActivity.kt)"
if [ -z "$activity" ] || [ "$(printf '%s\n' "$activity" | wc -l)" != 1 ]; then
    echo "Une seule activité MainActivity.kt était attendue ; trouvé : ${activity:-aucune}" >&2
    exit 1
fi
# L'activité de remplacement a été écrite à partir de celle-ci : si le modèle
# change, il faut la relire avant de l'écraser.
expect "$activity" 'package io.github.blamacfly.jdrtool'
expect "$activity" 'class MainActivity : TauriActivity()'
expect "$activity" 'enableEdgeToEdge()'
cp android/MainActivity.kt "$activity"

echo "== Clavier à l'écran"
# L'activité réserve elle-même la place du clavier (voir MainActivity.kt) ;
# « adjustResize » empêche Android de décaler en plus toute la fenêtre.
launch='android:launchMode="singleTask"'
expect "$manifest" "$launch"
sed -i "s|${launch}|${launch} android:windowSoftInputMode=\"adjustResize\"|" "$manifest"
expect "$manifest" 'android:windowSoftInputMode="adjustResize"'

echo "== Fond de la fenêtre"
# Fond sombre dès l'ouverture (écran de démarrage compris) et derrière les
# barres du système, au lieu du blanc du thème clair par défaut.
cp android/jdr_colors.xml "$res/values/jdr_colors.xml"
marker='<!-- Customize your theme here. -->'
for theme in "$res/values/themes.xml" "$res/values-night/themes.xml"; do
    expect "$theme" "$marker"
    sed -i "s|${marker}|<item name=\"android:windowBackground\">@color/jdr_window_background</item>|" "$theme"
    expect "$theme" '@color/jdr_window_background'
done

echo "Projet Android prêt."
