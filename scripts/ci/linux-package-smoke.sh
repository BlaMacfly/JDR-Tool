#!/usr/bin/env bash
# Installe un livrable Linux dans la distribution courante, puis essaie
# l'application ainsi installée dans un affichage virtuel.
#
# Prévu pour un conteneur jetable, en tant que root : le paquet est installé
# par le gestionnaire de paquets de la distribution, ce qui vérifie au passage
# que ses dépendances déclarées existent et suffisent.
#
# Le serveur autonome (archive .tar.gz), s'il est fourni, est essayé lui aussi.
#
# Usage : linux-package-smoke.sh <deb|rpm|appimage> <fichier> <dossier de sortie> [jdr-server.tar.gz]
set -euo pipefail

kind="$1"
file="$(realpath "$2")"
out="$3"
server_archive="${4:-}"
here="$(cd "$(dirname "$0")" && pwd)"

echo "== Distribution"
grep -E '^(PRETTY_NAME|VERSION_ID)=' /etc/os-release || true

case "$kind" in
    deb)
        export DEBIAN_FRONTEND=noninteractive
        apt-get update
        echo "== Installation du paquet"
        apt-get install -y "$file"
        echo "== Outils de l'essai"
        apt-get install -y xvfb xauth openbox xdotool imagemagick curl ca-certificates openssl fonts-dejavu-core tar gzip
        binary=/usr/bin/jdr-tool
        ;;
    rpm)
        echo "== Installation du paquet"
        dnf install -y "$file"
        echo "== Outils de l'essai"
        dnf install -y xorg-x11-server-Xvfb openbox xdotool ImageMagick dejavu-sans-fonts tar gzip openssl
        # L'image de Fedora fournit déjà curl, dans une variante qui entre en
        # conflit avec le paquet « curl » : on ne l'installe que s'il manque.
        command -v curl > /dev/null || dnf install -y curl
        binary=/usr/bin/jdr-tool
        ;;
    appimage)
        # L'AppImage embarque le moteur web ; elle attend du système ce que
        # tout poste de bureau possède déjà (ici : les dépendances de GTK).
        echo "== Bibliothèques de bureau et outils de l'essai"
        pacman -Syu --noconfirm gtk3 xorg-server-xvfb xorg-xauth openbox xdotool imagemagick curl openssl ttf-dejavu tar gzip
        chmod +x "$file"
        # Pas de FUSE dans un conteneur : l'AppImage se décompresse elle-même.
        export APPIMAGE_EXTRACT_AND_RUN=1
        binary="$file"
        ;;
    *)
        echo "Genre de livrable inconnu : $kind" >&2
        exit 2
        ;;
esac

echo "== Essai de l'application installée"
xvfb-run -a -s "-screen 0 1280x820x24" bash "$here/linux-smoke.sh" "$binary" "$out"

if [ -n "$server_archive" ]; then
    echo "== Essai du serveur autonome"
    server_dir="$(mktemp -d)"
    tar -xzf "$server_archive" -C "$server_dir"
    bash "$here/server-smoke.sh" "$server_dir/jdr-server"
fi
