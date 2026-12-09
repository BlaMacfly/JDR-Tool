#!/usr/bin/env bash
# Essai du serveur autonome (jdr-server) : il démarre, sert l'interface web et
# l'API, enregistre une campagne et la retrouve après un redémarrage.
#
# Usage : server-smoke.sh <binaire jdr-server>
set -euo pipefail

binary="$1"
base="http://127.0.0.1:17979"
data="$(mktemp -d)"
server=""
trap 'if [ -n "$server" ]; then kill "$server" 2>/dev/null || true; fi' EXIT

start() {
    "$binary" --bind 127.0.0.1:17979 --data-dir "$data" &
    server=$!
    for _ in $(seq 1 40); do
        if curl -fsS "$base/api/health" > /dev/null 2>&1; then
            return 0
        fi
        if ! kill -0 "$server" 2>/dev/null; then
            echo "Le serveur s'est arrêté avant d'être prêt." >&2
            return 1
        fi
        sleep 0.5
    done
    echo "Le serveur ne répond pas." >&2
    return 1
}

stop() {
    kill "$server"
    wait "$server" 2>/dev/null || true
    server=""
}

echo "== Démarrage"
start
curl -fsS "$base/api/health"
echo

echo "== Interface web"
page="$(curl -fsS "$base/")"
grep -q '<title>JDR Tool</title>' <<< "$page"
# La page charge l'interface compilée en WebAssembly : le fichier doit être servi.
wasm="$(grep -o '/[A-Za-z0-9_.-]*_bg\.wasm' <<< "$page" | head -1)"
if [ -z "$wasm" ]; then
    echo "La page d'accueil ne référence aucun fichier WebAssembly." >&2
    exit 1
fi
size="$(curl -fsS "$base$wasm" | wc -c)"
echo "$wasm : $size octets"
[ "$size" -gt 100000 ]

echo "== Mise en cache"
# Seuls les fichiers dont le nom porte l'empreinte de leur contenu sont gardés
# indéfiniment ; les autres (page d'entrée, scripts annexes) sont revalidés,
# sans quoi un navigateur garderait d'anciens fichiers après une mise à jour.
header() { curl -fsSI "$base$1" | tr -d '\r' | grep -i "^$2:" | cut -d' ' -f2-; }
[ "$(header "$wasm" cache-control)" = "public, max-age=31536000, immutable" ]
[ "$(header / cache-control)" = "no-cache" ]
snippet="$(grep -o '/snippets/[A-Za-z0-9_./-]*\.js' <<< "$page" | head -1)"
if [ -n "$snippet" ]; then
    [ "$(header "$snippet" cache-control)" = "no-cache" ]
fi
etag="$(header / etag)"
status="$(curl -sS -o /dev/null -w '%{http_code}' -H "If-None-Match: $etag" "$base/")"
[ "$status" = 304 ]

echo "== Routes du MJ fermées sans session"
status="$(curl -sS -o /dev/null -w '%{http_code}' "$base/api/campaigns")"
if [ "$status" != 401 ]; then
    echo "Statut inattendu sans session : $status" >&2
    exit 1
fi

echo "== Connexion locale du MJ, création d'une campagne"
jar="$(mktemp)"
curl -fsS -c "$jar" -X POST -H 'Content-Type: application/json' -d '{}' \
    "$base/api/auth/gm/local" > /dev/null
curl -fsS -b "$jar" -X POST -H 'Content-Type: application/json' \
    -d '{"name":"Campagne du serveur autonome"}' "$base/api/campaigns"
echo

echo "== Redémarrage, puis relecture (la session du MJ survit)"
stop
start
curl -fsS -b "$jar" "$base/api/campaigns" | grep -q 'Campagne du serveur autonome'
stop
rm -f "$jar"

echo "Essai du serveur réussi."
