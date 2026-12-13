<div align="center">

<img src="assets/logo-readme.webp" alt="Logo de JDR Tool" width="340">

# JDR Tool

**Plateforme universelle de création d'univers et de gestion de jeux de rôle**

[![CI](https://github.com/BlaMacfly/JDR-Tool/actions/workflows/ci.yml/badge.svg)](https://github.com/BlaMacfly/JDR-Tool/actions/workflows/ci.yml)
![Plateformes](https://img.shields.io/badge/plateformes-Windows%20%C2%B7%20Linux%20%C2%B7%20Android%20%C2%B7%20Web-8f84ff)
![Rust](https://img.shields.io/badge/Rust-2024-e0b35a?logo=rust)
[![Licence : consultation et utilisation](https://img.shields.io/badge/licence-consultation%20et%20utilisation-6aa36f)](LICENSE)

</div>

---

JDR Tool veut réunir, dans un seul outil, tout ce dont un maître du jeu et ses
joueurs ont besoin : table virtuelle, gestion de campagnes, création d'univers,
cartes interactives imbriquées, personnages, PNJ et créatures, factions et
politique, magie, règles — le tout **sans imposer aucun système de jeu** :
médiéval fantastique, science-fiction, horreur, contemporain ou univers
entièrement inventé, c'est le MJ qui définit ses règles.

Le même logiciel tourne sous **Windows**, **Linux**, **Android** et dans un
**navigateur**. Le MJ garde ses données : pas de compte en ligne, pas
d'abonnement, pas de serveur central.

## État du projet

> **En développement — aucune version publiée.** Les fondations sont posées
> (architecture, base de données, serveur, interface, application installable) ;
> campagnes, joueurs, séances, personnages et leur fiche de jeu (statistiques,
> compétences, inventaire, journal, dés), univers et cartes (lieux, éditeur,
> calques, cartes imbriquées, brouillard de guerre), monde vivant (PNJ et
> créatures, factions, relations, chronique et simulation), magie et moteur
> de règles (écoles, sorts, conditions, états), historique et sauvegardes
> fonctionnent. Le reste du cahier des charges est en cours de réalisation, phase
> par phase. La première version publiée sera l'application complète.

| Aujourd'hui | À venir |
|---|---|
| Créer, modifier, archiver, supprimer des campagnes ; illustration ; historique | |
| Compte du MJ, identités de joueurs sans mot de passe ; base SQLite en local ou PostgreSQL sur un serveur | |
| Serveur sur un VPS : HTTPS intégré, certificat Let's Encrypt obtenu et renouvelé tout seul ([guide d'installation](docs/INSTALLATION_SERVEUR.md)) | |
| Temps réel : chaque écran suit les changements des autres sans recharger, reconnexion automatique, notifications du MJ ; fiche modifiée à plusieurs sans rien écraser | |
| Rejoindre par code ou lien ; accepter, refuser, exclure des joueurs | |
| Séances : prévoir, ouvrir, mettre en pause, terminer | |
| Personnages : fiche complète (identité, progression, état), portrait, attribution, transfert entre campagnes ; champs modifiables par le joueur au choix du MJ ; compétences et capacités avec rang de maîtrise ; inventaire et équipement (catalogue d'objets illustrés, emplacements personnalisables, glisser-déposer, effets sur les statistiques) ; statistiques qualitatives (échelles de rangs personnalisables, couleurs, icônes, valeurs internes facultatives) ; lanceur de dés (publics ou privés, lancers prédéfinis, historique de la table) ; journal personnel (notes privées ou publiques, quêtes et objectifs, publications du MJ) ; effets sonores ; musiques d'ambiance apportées par le MJ (ses propres fichiers) et entendues par toute la table ; réglages du son sur chaque appareil | |
| Univers : arbre des lieux à types libres (de l'univers à la pièce), fiche de lieu, lieux voisins, ce que les joueurs en savent ; cartes : fond en tuiles jusqu'à 16 384 pixels, grille et échelle, zones, routes, rivières, villes, symboles et textes, calques, annulation, règle de mesure, cartes imbriquées avec fil d'Ariane, brouillard de guerre pour le groupe ou pour un joueur ; éditeur en plein écran et au doigt (pincement, poignées agrandies, rotation aimantée) ; carte vue du joueur ; banc de mesure des performances | |
| Monde vivant : PNJ, marchands, gardes, monstres, créatures, ennemis et boss (même fiche que les personnages, lieu, comportement, répliques, danger, modèles à copier) ; factions (emblème, dirigeant, membres, territoire, puissance, stabilité) ; relations entre factions publiques ou secrètes, avec façade officielle, et graphe interactif ; liens entre personnages ; chronique d'événements aux effets annulables ; simulation du monde par règles, suspendue, validée ou automatique au choix du MJ ; vue « Le monde » des joueurs, limitée à ce qu'ils savent | |
| Magie et règles : écoles (illustration, origine, conditions d'accès, maîtrise, statistique associée ou aucune ; 17 proposées au départ) et sorts (coût, portée, durée, incantation, effet, jet, conditions) ; le joueur ne lance que ce à quoi il a accès ; conditions de progression des rangs ; états personnalisés (empoisonné, béni…) aux effets sur les statistiques ; moteur de règles déclaratif, sans code, avec un éditeur qui se lit en français | |
| Sauvegardes automatiques et manuelles, restauration ; export et import de campagnes, règles, magie, fiches, journal, univers, cartes et monde vivant compris ([format](docs/EXPORT_FORMAT.md)) ; **packs de contenu** à partager entre MJ : règles, objets, magie, PNJ, créatures et modèles, ajoutés à une campagne sans doublon ([format](docs/PACK_FORMAT.md)) | |
| Application Windows et Linux, préversion Android, serveur avec interface web ; partage sur le réseau local (ou Hamachi, ZeroTier, Tailscale) ; **connexion à distance sans redirection de port** (directe à travers les NAT, relais sinon) et téléchargement automatique des packs de ressources de la campagne | |

Le détail, avec ce qui est vérifié et ce qui ne l'est pas, est dans la
[feuille de route](docs/ROADMAP.md).

## Aperçu

| Accueil | Espace maître du jeu |
|---|---|
| ![Écran d'accueil](docs/screenshots/accueil.png) | ![Liste des campagnes](docs/screenshots/campagnes.png) |

| Fiche d'une campagne | Espace joueur |
|---|---|
| ![Fiche d'une campagne](docs/screenshots/campagne.png) | ![Recherche d'une campagne par son code](docs/screenshots/joueur.png) |

<div align="center">
<img src="docs/screenshots/mobile.png" alt="Affichage sur téléphone" width="260">
</div>

## Télécharger

Aucune version n'est encore publiée : la première sera l'application complète.
D'ici là, JDR Tool se construit à partir des sources (voir plus bas). Elle sera
livrée sous cette forme :

| Plateforme | Fichier | Remarques |
|---|---|---|
| **Windows** 10/11 | `JDR-Tool_…_windows_x64-setup.exe` | installeur, sans droits d'administrateur |
| | `JDR-Tool_…_windows_x64.msi` | installeur MSI, pour toute la machine |
| **Linux** | `JDR-Tool_…_linux_x86_64.AppImage` | toutes distributions : rendre exécutable, puis lancer |
| | `JDR-Tool_…_linux_amd64.deb` | Debian, Ubuntu et dérivées |
| | `JDR-Tool_…_linux_x86_64.rpm` | Fedora |
| **Android** 7+ | `JDR-Tool_…_android.apk` | préversion, pour un usage seul sur l'appareil |
| **Web / serveur** | `jdr-server_…_windows_x64.zip`, `jdr-server_…_linux_x86_64.tar.gz` | serveur autonome avec l'interface web intégrée |

Chaque fichier sera essayé avant d'être publié — installé, lancé, utilisé ; les
notes de version diront sur quels systèmes, et ce qui n'a pas été essayé. Tous
les fichiers publiés seront signés numériquement : le certificat, son empreinte
et la marche à suivre pour vérifier un téléchargement sont dans
[docs/signing](docs/signing/README.md).

## Utiliser

### Application (Windows, Linux, Android)

Lancez JDR Tool : l'écran d'accueil propose l'**espace maître du jeu** et
l'**espace joueur** ; le lien « Aide », en haut de chaque page, ouvre les
guides du MJ et du joueur. Les campagnes sont enregistrées dans le dossier de données
de l'utilisateur (`%APPDATA%\JDR Tool\data` sous Windows,
`~/.local/share/jdrtool` sous Linux) ; sous Android, dans le stockage privé de
l'application, que la désinstallation efface.

**Jouer à plusieurs.** Dans l'espace MJ, *Réglages* → *Partage sur le réseau* :
JDR Tool s'ouvre alors aux appareils de votre réseau (même box, même Wi-Fi),
sur le port 17879 par défaut, et le lien d'invitation de chaque campagne
utilise l'adresse de cet ordinateur sur le réseau. Vos joueurs n'ont qu'à
l'ouvrir dans leur navigateur. Pour jouer à distance sans toucher à votre box,
rejoignez un même réseau privé virtuel (Hamachi, ZeroTier, Tailscale) : son
adresse apparaît dans la liste. À la première ouverture, le pare-feu de Windows
demande l'autorisation ; le choix est retenu d'un lancement à l'autre.

**Jouer à distance, sans réglage de la box.** *Réglages* → *Connexion à
distance* → *Accepter des joueurs à distance* : JDR Tool affiche un code
d'invitation (`jdr1-…`). Chaque joueur le colle dans son application JDR Tool
(*Joueur* ou *Maître du jeu* → *Rejoindre une partie à distance*) : la partie
s'ouvre dans sa fenêtre, et le bouton *Mon application*, en bas à droite, l'y
ramène. La connexion est chiffrée, directe quand les box le permettent, par
un relais sinon. Les **packs de ressources** sont des dossiers placés dans
`packs`, dans le dossier de données du MJ (un sous-dossier par pack) ; le MJ
coche ceux de chaque campagne, et les joueurs les téléchargent tout seuls en
ouvrant la campagne, une seule fois (seuls les fichiers nouveaux ou modifiés
repassent ensuite). Cette connexion demande l'application : un simple
navigateur ne peut pas l'utiliser.

**Rejoindre un serveur.** Quand le MJ héberge la partie sur un serveur
([INSTALLATION_SERVEUR.md](docs/INSTALLATION_SERVEUR.md)), le joueur colle son
adresse (`https://jdr.exemple.fr`) au même endroit : l'application vérifie
que c'est bien un serveur JDR Tool joignable, au certificat valide, puis
l'ouvre, et le garde dans sa liste pour la fois suivante. Sous Android, seules
les adresses en `https://` sont acceptées ; pour un MJ du même réseau local,
c'est son code d'invitation qui sert.

### Serveur et navigateur

```
jdr-server
```

puis ouvrez <http://127.0.0.1:7878> dans un navigateur.

| Option | Variable | Rôle |
|---|---|---|
| `--bind <adresse:port>` | `JDR_BIND` | adresse d'écoute (défaut `127.0.0.1:7878` : cette machine seulement ; `0.0.0.0:7878` : tout le réseau) |
| `--data-dir <dossier>` | `JDR_DATA_DIR` | dossier de données |
| `--local-gm-login <true\|false>` | `JDR_LOCAL_GM_LOGIN` | connexion du MJ sans mot de passe depuis la machine du serveur, pour un usage personnel (désactivée par défaut ; jamais quand l'écoute est ouverte au réseau) |
| `--share-ip <adresse>` | `JDR_SHARE_IP` | adresse du partage sur le réseau, quand le MJ l'active dans ses réglages (défaut `0.0.0.0` : toutes les cartes ; ou l'adresse Hamachi seule, par exemple) |
| `--database-url <adresse>` | `JDR_DATABASE_URL` | base PostgreSQL à la place du fichier SQLite ([DATABASE.md](docs/DATABASE.md)) |
| `--acme-domain <domaine>` | `JDR_ACME_DOMAIN` | HTTPS avec un certificat Let's Encrypt obtenu et renouvelé automatiquement (port 443) ; `--acme-email`, `--acme-staging` en complément |
| `--tls-cert <fichier>` `--tls-key <fichier>` | `JDR_TLS_CERT` `JDR_TLS_KEY` | HTTPS avec un certificat fourni (PEM), rechargé quand il change |
| `--http-redirect <adresse:port>` | `JDR_HTTP_REDIRECT` | écoute HTTP qui renvoie vers HTTPS (`0.0.0.0:80`) |

L'espace du maître du jeu demande son mot de passe, à définir avant le
premier lancement :

```
jdr-server set-gm-password
```

Pour un usage personnel, sur une seule machine et sans relais ni tunnel,
`--local-gm-login true` ouvre l'espace MJ sans mot de passe depuis cette
machine. Ce n'est pas le réglage par défaut : derrière un relais inverse ou un
tunnel installé sur la même machine (nginx, SSH, ngrok…), n'importe quelle
requête d'Internet paraîtrait locale. L'application de bureau, elle, s'ouvre
toujours sans mot de passe sur son propre poste.

Sans `--acme-domain` ni `--tls-cert`, les échanges ne sont pas chiffrés : à
réserver à la machine locale ou à un réseau de confiance. Pour un serveur sur
Internet, suivez le [guide d'installation](docs/INSTALLATION_SERVEUR.md)
(HTTPS, service systemd, PostgreSQL au choix).

## Compiler depuis les sources

Prérequis : [Rust](https://rustup.rs) stable, la cible WebAssembly,
[Trunk](https://trunkrs.dev), et pour l'application native
[Node.js](https://nodejs.org) ainsi que les
[dépendances système de Tauri](https://tauri.app/start/prerequisites/).

```sh
rustup target add wasm32-unknown-unknown
cargo install trunk --locked

# 1. Interface (WebAssembly)
cd apps/frontend
trunk build --release
cd ../..

# 2. Serveur autonome, interface web incluse
cargo run --release -p jdr-server

# 3. Application native et installeurs
cd apps/native
npm ci
npx tauri build
```

Tests et vérifications :

```sh
cargo test
cargo clippy --workspace --exclude jdr-frontend --all-targets -- -D warnings
cargo clippy -p jdr-frontend --target wasm32-unknown-unknown -- -D warnings
```

Pendant le développement de l'interface, `trunk serve` (dans `apps/frontend`)
recharge la page à chaque modification et relaie l'API vers un `jdr-server`
lancé à côté.

## Organisation du dépôt

```
crates/
  jdr-core/      cœur métier : types du domaine et validation, sans entrée/sortie
  jdr-shared/    protocole entre le serveur et l'interface
  jdr-db/        base de données : schéma, migrations, requêtes
  jdr-server/    serveur : API, garde-fous, interface web embarquée
apps/
  frontend/      interface (Leptos, WebAssembly) — la même partout
  native/        application native (Tauri) : Windows, Linux, Android
docs/            architecture, base de données, décisions, feuille de route
scripts/         intégration continue, signature, publication
```

Le principe : **un seul cœur métier en Rust, une seule interface, toujours
cliente d'un serveur**. L'application native embarque ce serveur ; un navigateur
s'y connecte de la même façon.

## Documentation

- [Guide du maître du jeu](docs/GUIDE_MJ.md) et [guide du joueur](docs/GUIDE_JOUEUR.md),
  aussi lisibles dans l'application (lien « Aide » en haut de chaque page)
- [Architecture](docs/ARCHITECTURE.md) — découpage, responsabilités, sécurité
- [Décisions techniques](docs/TECHNICAL_DECISIONS.md) — choix, alternatives, risques
- [Base de données](docs/DATABASE.md) — schéma, conventions, migrations, sauvegardes
- [Format d'export](docs/EXPORT_FORMAT.md) — fichier d'une campagne exportée
- [Format des packs de contenu](docs/PACK_FORMAT.md) — règles et personnages à partager entre campagnes
- [Feuille de route](docs/ROADMAP.md) — avancement, vérifications, limites connues
- [Signature des versions](docs/signing/README.md) — vérifier un téléchargement

## Technologies

Rust · [Leptos](https://leptos.dev) · [Axum](https://github.com/tokio-rs/axum) ·
[Tokio](https://tokio.rs) · [SQLx](https://github.com/launchbadge/sqlx) · SQLite ·
[Tauri](https://tauri.app) · [Trunk](https://trunkrs.dev)

## Auteur et licence

Développé par **BlaMacfly**.

JDR Tool est publié sous une [licence de consultation et d'utilisation](LICENSE) :
le code source est visible pour être étudié, et les versions officielles
peuvent être téléchargées et utilisées gratuitement pour jouer. Sa
reproduction, sa modification et sa redistribution ne sont pas permises sans
l'autorisation de l'auteur. Les révisions publiées jusqu'au 9 décembre 2026
(révision `bcdba17` incluse) restent sous licence MIT.

Les effets sonores ont été générés avec [ElevenLabs](https://elevenlabs.io) ;
ils ne sont fournis que pour être utilisés dans JDR Tool. Aucune musique
n'est fournie : chaque MJ ajoute les siennes, dont il doit avoir le droit
de les faire entendre.

La police des titres, [Cinzel](https://github.com/NDISCOVER/Cinzel), est
distribuée sous licence SIL Open Font License 1.1.
