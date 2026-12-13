#!/usr/bin/env bash
# Essai du serveur autonome (jdr-server) : il démarre, sert l'interface web et
# l'API, enregistre une campagne, s'arrête proprement sur SIGTERM (sauvegarde
# de fermeture), retrouve la campagne après un redémarrage, et sert en HTTPS.
#
# Usage : server-smoke.sh <binaire jdr-server>
set -euo pipefail

binary="$1"
base="http://127.0.0.1:17979"
data="$(mktemp -d)"
server=""
trap 'if [ -n "$server" ]; then kill "$server" 2>/dev/null || true; fi' EXIT

start() {
    # Essai sur une seule machine : la connexion du MJ sans mot de passe est
    # demandée explicitement (elle est désactivée par défaut).
    "$binary" --bind 127.0.0.1:17979 --data-dir "$data" --local-gm-login true &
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

echo "== Compression"
# Compressé en arrière-plan au démarrage : quelques secondes au plus.
encoding=""
for _ in $(seq 1 40); do
    encoding="$(curl -fsS -o /dev/null -D - -H 'Accept-Encoding: gzip' "$base$wasm" \
        | tr -d '\r' | grep -i '^content-encoding:' | cut -d' ' -f2- || true)"
    [ "$encoding" = gzip ] && break
    sleep 0.5
done
if [ "$encoding" != gzip ]; then
    echo "Le fichier WebAssembly n'est jamais servi compressé." >&2
    exit 1
fi
compressed="$(curl -fsS -H 'Accept-Encoding: gzip' "$base$wasm" | wc -c)"
echo "$wasm compressé : $compressed octets"
[ "$compressed" -lt "$size" ]
[ "$(curl -fsS --compressed "$base$wasm" | wc -c)" = "$size" ]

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

echo "== Arrêt par SIGTERM (systemd, Docker) : sauvegarde de fermeture"
stop
if ! ls "$data"/sauvegardes/jdr-tool-*-auto.db > /dev/null 2>&1; then
    echo "Aucune sauvegarde de fermeture : l'arrêt n'a pas été propre." >&2
    exit 1
fi

echo "== Redémarrage, puis relecture (la session du MJ survit)"
start
curl -fsS -b "$jar" "$base/api/campaigns" | grep -q 'Campagne du serveur autonome'
stop
rm -f "$jar"

echo "== HTTPS avec un certificat fourni, redirection depuis HTTP"
tls="$(mktemp -d)"
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 2 \
    -subj "/CN=localhost" -addext "subjectAltName=DNS:localhost" \
    -keyout "$tls/privkey.pem" -out "$tls/fullchain.pem" 2> /dev/null
"$binary" --bind 127.0.0.1:17980 --data-dir "$data" --local-gm-login true \
    --tls-cert "$tls/fullchain.pem" --tls-key "$tls/privkey.pem" \
    --http-redirect 127.0.0.1:17981 &
server=$!
https="https://localhost:17980"
for _ in $(seq 1 40); do
    if curl -fsS --cacert "$tls/fullchain.pem" "$https/api/health" > /dev/null 2>&1; then
        break
    fi
    sleep 0.5
done
curl -fsS --cacert "$tls/fullchain.pem" "$https/api/health"
echo
headers="$(curl -fsSI --cacert "$tls/fullchain.pem" "$https/" | tr -d '\r')"
grep -qi '^strict-transport-security: max-age=31536000$' <<< "$headers"
cookie="$(curl -fsS --cacert "$tls/fullchain.pem" -D - -o /dev/null -X POST \
    -H 'Content-Type: application/json' -d '{}' "$https/api/auth/gm/local" \
    | tr -d '\r' | grep -i '^set-cookie:')"
grep -q '; Secure$' <<< "$cookie"
curl -fsS --cacert "$tls/fullchain.pem" "$https/" | grep -q '<title>JDR Tool</title>'
location="$(curl -sS -o /dev/null -w '%{redirect_url}' "http://localhost:17981/mj?x=1")"
[ "$location" = "$https/mj?x=1" ]
stop
rm -rf "$tls"

echo "Essai du serveur réussi."
