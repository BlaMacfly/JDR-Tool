# Installer JDR Tool sur un serveur

Ce guide installe `jdr-server` sur une machine joignable par Internet (VPS,
serveur personnel), pour que les joueurs rejoignent les campagnes depuis leur
navigateur, en HTTPS, sans que l'ordinateur du MJ reste allumé. Il est écrit
pour Debian et Ubuntu ; les étapes sont les mêmes sur les autres distributions
Linux, aux commandes du gestionnaire de paquets près.

Le MJ garde ses données : tout est sur sa machine, rien ne passe par un
service tiers, à part Let's Encrypt qui délivre le certificat HTTPS.

## Ce qu'il faut

- Une machine Linux 64 bits (x86_64), 512 Mo de mémoire suffisent.
- Un nom de domaine (`jdr.exemple.fr`) dont l'enregistrement DNS `A` (et
  `AAAA` en IPv6) désigne l'adresse de la machine.
- Les ports **443** (HTTPS) et, de préférence, **80** (redirection vers
  HTTPS) ouverts sur Internet.

## 1. Installer le programme

Récupérez l'archive `jdr-server_<version>_linux_x86_64.tar.gz` (page des
versions du dépôt) ou compilez-la (`cargo build --release -p jdr-server`,
après avoir construit l'interface : voir le README). Puis :

```sh
tar -xzf jdr-server_*_linux_x86_64.tar.gz
sudo install -m 755 jdr-server /usr/local/bin/jdr-server
jdr-server --version
```

Le programme contient l'interface web : il n'y a rien d'autre à copier.

## 2. Créer un compte dédié

Le serveur tourne sous un compte sans droits particuliers, propriétaire de son
dossier de données :

```sh
sudo useradd --system --home-dir /var/lib/jdr-tool --create-home \
  --shell /usr/sbin/nologin jdr
sudo chmod 700 /var/lib/jdr-tool
```

## 3. Réglages

Les réglages sont lus dans des variables d'environnement, rangées dans un
fichier lisible par le seul compte `jdr` (il peut contenir le mot de passe de
la base) :

```sh
sudo mkdir -p /etc/jdr-tool
sudo install -m 640 -o root -g jdr /dev/null /etc/jdr-tool/jdr.env
sudoedit /etc/jdr-tool/jdr.env
```

```sh
# /etc/jdr-tool/jdr.env
JDR_BIND=0.0.0.0:443
JDR_DATA_DIR=/var/lib/jdr-tool
JDR_ACME_DOMAIN=jdr.exemple.fr
# Facultatif : Let's Encrypt prévient à cette adresse si un renouvellement échoue.
JDR_ACME_EMAIL=mj@exemple.fr
JDR_HTTP_REDIRECT=0.0.0.0:80
# Facultatif : PostgreSQL au lieu du fichier SQLite (voir l'étape 4).
#JDR_DATABASE_URL=postgres://jdr:mot-de-passe@localhost/jdr
```

Au premier démarrage, le serveur demande un certificat à Let's Encrypt, qui
vérifie le domaine en se connectant au port 443 (validation `tls-alpn-01`) :
le domaine doit déjà mener à la machine. Le certificat et le compte sont
gardés dans `/var/lib/jdr-tool/acme` et le certificat est renouvelé tout seul
avant son expiration.

**Premier essai** : ajoutez `JDR_ACME_STAGING=true`. Le certificat vient
alors de l'annuaire d'essai de Let's Encrypt : le navigateur l'affiche comme
non reconnu, mais l'installation est vérifiée sans risquer les limites de
l'annuaire réel (5 échecs par heure). Retirez la ligne une fois l'essai
réussi : le vrai certificat est demandé au redémarrage.

**En cas d'échec** (domaine qui ne mène pas encore à la machine, port 443
fermé), le journal l'indique (« certificat HTTPS automatique : échec ») et le
serveur réessaie, de plus en plus espacé (jusqu'à 18 heures entre deux
essais). Une fois le problème corrigé, redémarrez le service pour réessayer
aussitôt.

### Avec un certificat existant

Si un certificat est déjà géré sur la machine (certbot, autorité interne),
donnez-le à la place des lignes `JDR_ACME_…` :

```sh
JDR_TLS_CERT=/var/lib/jdr-tool/tls/fullchain.pem
JDR_TLS_KEY=/var/lib/jdr-tool/tls/privkey.pem
```

Les fichiers sont surveillés : un certificat renouvelé est pris en compte en
moins de dix minutes, sans redémarrer, une fois le certificat **et** la clé
remplacés. Le journal avertit deux semaines avant l'expiration. Avec certbot,
dont les fichiers ne sont lisibles que par `root`, un crochet de déploiement
les recopie pour le compte `jdr` :

```sh
# /etc/letsencrypt/renewal-hooks/deploy/jdr-tool.sh  (chmod 755)
#!/bin/sh
set -e
dir=/var/lib/jdr-tool/tls
install -d -m 700 -o jdr -g jdr "$dir"
install -m 600 -o jdr -g jdr "$RENEWED_LINEAGE/fullchain.pem" "$dir/fullchain.pem"
install -m 600 -o jdr -g jdr "$RENEWED_LINEAGE/privkey.pem" "$dir/privkey.pem"
```

## 4. Base de données (facultatif)

Sans `JDR_DATABASE_URL`, tout est dans le fichier
`/var/lib/jdr-tool/jdr-tool.db` : c'est suffisant pour quelques campagnes.
Pour PostgreSQL :

```sh
sudo apt install postgresql
sudo -u postgres createuser --pwprompt jdr
sudo -u postgres createdb --owner jdr jdr
```

puis décommentez `JDR_DATABASE_URL` dans `jdr.env` avec le mot de passe
choisi. Le schéma est créé au premier démarrage. Voir
[DATABASE.md](DATABASE.md).

## 5. Service

```ini
# /etc/systemd/system/jdr-tool.service
[Unit]
Description=JDR Tool
After=network-online.target postgresql.service
Wants=network-online.target

[Service]
User=jdr
Group=jdr
EnvironmentFile=/etc/jdr-tool/jdr.env
ExecStart=/usr/local/bin/jdr-server
Restart=on-failure
# Écouter sur les ports 443 et 80 sans être root.
AmbientCapabilities=CAP_NET_BIND_SERVICE
CapabilityBoundingSet=CAP_NET_BIND_SERVICE
# Le serveur n'écrit que dans son dossier de données.
NoNewPrivileges=true
ProtectSystem=strict
ProtectHome=true
PrivateTmp=true
ReadWritePaths=/var/lib/jdr-tool
# Laisse au serveur le temps de faire sa sauvegarde de fermeture.
TimeoutStopSec=60

[Install]
WantedBy=multi-user.target
```

```sh
sudo systemctl daemon-reload
sudo systemctl enable --now jdr-tool
journalctl -u jdr-tool -f
```

Le journal doit afficher « nouveau certificat HTTPS obtenu » puis
« JDR Tool écoute sur https://jdr.exemple.fr (HTTPS) ».

Si un pare-feu est actif :

```sh
sudo ufw allow 443/tcp
sudo ufw allow 80/tcp
```

## 6. Mot de passe du MJ

Sur un serveur, la connexion du MJ sans mot de passe est désactivée : il faut
en définir un. La commande lit les mêmes réglages que le service :

```sh
sudo -u jdr sh -c 'set -a; . /etc/jdr-tool/jdr.env; jdr-server set-gm-password'
```

Ouvrez ensuite `https://jdr.exemple.fr`, espace « Maître du jeu » : le mot de
passe est demandé. Les joueurs rejoignent par le code ou le lien d'invitation
de chaque campagne.

## 7. Reprendre une installation locale

Pour installer sur le serveur les campagnes préparées sur l'ordinateur du MJ :

1. sur l'ordinateur, page « Sauvegardes » de l'espace MJ, **Sauvegarder
   maintenant**, puis **Télécharger** ;
2. copiez le fichier dans `/var/lib/jdr-tool/sauvegardes/` (propriétaire
   `jdr`) ;
3. sur le serveur, page « Sauvegardes », **Restaurer** ce fichier.

Une sauvegarde passe de SQLite à PostgreSQL et inversement.

## Entretien

- **Sauvegardes** : automatiques (toutes les 6 heures s'il y a eu des
  changements, et à chaque arrêt), dans `/var/lib/jdr-tool/sauvegardes`.
  Recopiez-les régulièrement hors de la machine : une sauvegarde sur le même
  disque ne protège pas d'une panne du disque.
- **Mise à jour** : remplacez `/usr/local/bin/jdr-server`, puis
  `sudo systemctl restart jdr-tool`. La base est mise à jour au démarrage, en
  une seule transaction : une mise à jour qui échoue la laisse telle quelle.
  Une version plus ancienne du programme ne sait pas ouvrir une base mise à
  jour par une plus récente : avec SQLite, une sauvegarde « avant mise à
  jour » est faite automatiquement pour pouvoir revenir en arrière ; avec
  PostgreSQL, faites-en une vous-même avant (page « Sauvegardes »,
  **Sauvegarder maintenant**).
- **Journal** : `journalctl -u jdr-tool`. L'adresse de la base de données n'y
  figure jamais.

## Derrière un relais inverse existant

Si nginx ou Caddy sert déjà d'autres sites sur la machine et détient le port
443, laissez-lui le HTTPS :

- `JDR_BIND=0.0.0.0:7878`, avec le port 7878 fermé par le pare-feu : une
  écoute locale (`127.0.0.1`) n'accepte que les requêtes adressées à
  `localhost`, ce que n'est pas une requête relayée qui garde son `Host` ;
- laissez la connexion du MJ sans mot de passe désactivée (c'est le réglage
  par défaut, `JDR_LOCAL_GM_LOGIN` non défini ou `false`) : derrière un relais
  installé sur la même machine, toute requête d'Internet paraît locale ;
- le relais transmet l'en-tête `Host` d'origine et accepte les WebSocket
  (canal temps réel `/api/…/live`).

Exemple nginx :

```nginx
location / {
    proxy_pass http://127.0.0.1:7878;
    proxy_set_header Host $host;
    proxy_http_version 1.1;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection $connection_upgrade;
    # Un fichier de campagne importé peut atteindre 200 Mo.
    client_max_body_size 210m;
}
```

`$connection_upgrade` se définit au niveau `http` :
`map $http_upgrade $connection_upgrade { default upgrade; '' close; }`.
Derrière un relais, toutes les requêtes semblent venir de la même adresse :
la limite de tentatives de connexion devient globale.
