# Architecture de JDR Tool

Ce document décrit comment le logiciel est découpé, pourquoi, et quelles règles
ce découpage impose. Les choix techniques et leurs alternatives sont détaillés
dans [TECHNICAL_DECISIONS.md](TECHNICAL_DECISIONS.md), le modèle de données dans
[DATABASE.md](DATABASE.md), l'avancement dans [ROADMAP.md](ROADMAP.md).

## Principe directeur

> **Une seule interface, toujours cliente d'un serveur ; un seul cœur métier,
> sans aucune dépendance à une plateforme.**

- L'interface est une application web compilée en WebAssembly. Le navigateur, la
  fenêtre de l'application de bureau et l'application Android affichent
  **exactement le même artefact**.
- Elle ne lit ni n'écrit jamais les données directement : elle passe toujours
  par l'API du serveur, y compris en mode local. Il n'existe donc qu'un seul
  chemin d'accès aux données, et c'est le serveur qui valide et autorise tout.
- Les règles métier vivent dans des crates Rust pures, compilables aussi bien en
  natif qu'en WebAssembly, et ne connaissent ni HTTP, ni SQL, ni l'interface.

## Vue d'ensemble

```
            Navigateur            Application native (Tauri 2)
                │                  Windows · Linux · Android
                │                 ┌──────────────────────────┐
                │                 │  WebView                 │
                ▼                 │    ▼                     │
   ┌────────────────────────┐     │  même interface          │
   │ Interface (WASM)       │◄────┤                          │
   │ apps/frontend · Leptos │     │  serveur local embarqué  │
   └───────────┬────────────┘     │  sur 127.0.0.1           │
               │ HTTP + WebSocket (temps réel)                │
               ▼                  └────────────┬─────────────┘
   ┌────────────────────────┐                  │
   │ Serveur                │◄─────────────────┘
   │ crates/jdr-server      │   la même bibliothèque, lancée soit par
   │ Axum · Tokio           │   l'application native, soit par le binaire
   └───────────┬────────────┘   `jdr-server` (hébergement par le MJ, VPS)
               │
   ┌───────────▼────────────┐      ┌─────────────────────────┐
   │ Persistance            │      │ Protocole               │
   │ crates/jdr-db · SQLx   │      │ crates/jdr-shared       │
   │ SQLite ou PostgreSQL   │      │ types échangés entre    │
   │ (pilote commun)        │      │ serveur et interface    │
   └───────────┬────────────┘      └────────────┬────────────┘
               │                                │
               └────────────┬───────────────────┘
                            ▼
              ┌──────────────────────────┐
              │ Cœur métier              │
              │ crates/jdr-core          │
              │ types du domaine, règles │
              │ de validation — aucune   │
              │ entrée/sortie            │
              └────────────┬─────────────┘
                           ▼
              ┌──────────────────────────┐
              │ Moteurs purs             │
              │ crates/jdr-dice (dés)    │
              └──────────────────────────┘
```

## Les crates et leurs responsabilités

| Crate | Rôle | Dépend de | Ne doit jamais |
|---|---|---|---|
| `crates/jdr-core` | Types du domaine (campagne, code d'accès, identifiants typés) et règles de validation. | `jdr-dice`, `serde`, `uuid`, `chrono` | faire d'entrée/sortie, dépendre d'un runtime asynchrone, d'une base ou d'une interface |
| `crates/jdr-dice` | Moteur de dés : lecture d'un lancer (`3d6!kh2+5`), bornes, tirage avec une source de hasard fournie par l'appelant. Le serveur tire, l'interface vérifie la saisie et calcule les bornes avec le même code. | `serde`, `thiserror` | faire d'entrée/sortie, choisir lui-même sa source de hasard |
| `crates/jdr-rules` | Moteur de règles : conditions (tests combinés par « toutes », « au moins une », « non ») et formules de jet (dés et valeurs du personnage), lues, vérifiées, décrites et évaluées ; enveloppe versionnée pour les garder. Générique en ce qu'une règle désigne ; `jdr-core` l'applique aux statistiques, compétences, écoles, objets et états d'une campagne. | `jdr-dice`, `serde`, `thiserror` | faire d'entrée/sortie, exécuter du code fourni par l'utilisateur |
| `crates/jdr-simulation` | Simulation du monde : à partir d'un instantané (factions, relations, territoires, événements en attente) et des réglages du MJ, propose des événements selon des règles fixes et des événements personnalisés. Le hasard est fourni par l'appelant. | `jdr-core` | écrire quoi que ce soit, choisir lui-même sa source de hasard |
| `crates/jdr-shared` | Protocole : routes de l'API, corps des requêtes et réponses, format d'erreur. | `jdr-core`, `jdr-dice` | contenir de la logique métier |
| `crates/jdr-db` | Schéma, migrations, requêtes SQL. Seule crate qui connaît SQL. | `jdr-core`, `sqlx` | exposer des types SQL à ses appelants, valider des règles métier |
| `crates/jdr-server` | API HTTP, autorisations, garde-fous réseau, service de l'interface embarquée. Bibliothèque + binaire `jdr-server`. | `jdr-core`, `jdr-shared`, `jdr-db`, `jdr-simulation`, `axum` | contenir des règles métier qui devraient être dans le cœur |
| `crates/jdr-net` | Connexion à distance sans redirection de port : nœud pair à pair (iroh, QUIC, percement de NAT, relais de secours), codes d'invitation, HTTP sur flux QUIC (hébergement et tunnel côté joueur), téléchargement vérifié et reprenable des packs de ressources. | `jdr-shared`, `iroh`, `hyper`, `axum` | connaître la base ou les règles métier : il transporte, le serveur décide |
| `apps/frontend` | Interface (Leptos, WebAssembly). | `jdr-core`, `jdr-shared`, `jdr-dice` | accéder aux données autrement que par l'API |
| `apps/native` | Application native Tauri : démarre le serveur local et ouvre la fenêtre. | `jdr-server`, `tauri` | offrir à l'interface un accès aux données qui contourne l'API |

Règle de dépendance : les flèches ne vont que **vers le cœur**. Le compilateur
la fait respecter : `jdr-core` n'a tout simplement pas accès aux autres crates.

### Ce que le partage du cœur apporte concrètement

`CampaignDraft::normalized()` (dans `jdr-core`) est appelé :

1. par l'interface, pour signaler une erreur de saisie sans aller-retour réseau ;
2. par le serveur, qui seul fait foi, avant tout enregistrement.

C'est le même code compilé deux fois (WebAssembly et natif) : les deux côtés ne
peuvent pas diverger. De même, les types de `jdr-shared` font qu'un changement
de protocole casse la compilation de l'interface au lieu de casser à l'exécution.

## Modes de fonctionnement

| Mode | Qui lance le serveur | Écoute | Données |
|---|---|---|---|
| **Local** | l'application native | `127.0.0.1:17878` (port de repli attribué par le système) | dossier de données de l'utilisateur |
| **Hébergé par le MJ** | l'application native ou `jdr-server` sur le poste du MJ | en plus de l'écoute locale, partage sur le réseau (`0.0.0.0:17879` par défaut) ouvert depuis les réglages du MJ ; **connexion à distance** par Internet sans réglage de la box (voir ci-dessous) | poste du MJ |
| **Serveur distant** *(phases 2 et 7)* | `jdr-server` sur un VPS | Internet | serveur du MJ |

Dans les trois cas le MJ garde ses données : il n'y a aucun service central, et
la base est un simple fichier SQLite (PostgreSQL en option pour un serveur :
`--database-url`, voir [DATABASE.md](DATABASE.md)).

Le serveur écoute par défaut sur la machine locale. Ouvert au réseau
(`--bind 0.0.0.0:7878`), il exige une identité pour toute route qui n'est pas
publique : voir [Sécurité](#sécurité).

**Partage sur le réseau.** L'application de bureau (ou `jdr-server` en écoute
locale) peut ouvrir, à la demande du MJ, une **seconde écoute** sur toutes les
cartes réseau (module `jdr-server::network`). Elle sert la même application,
avec les garde-fous d'un serveur exposé ; l'écoute locale et la fenêtre de
l'application ne changent pas. Le choix (ouvert ou non, port) est gardé dans
`reseau.json` et rétabli au lancement suivant ; si le port a été pris
entre-temps, le serveur démarre quand même et le signale dans les réglages. Les
adresses proposées aux joueurs viennent de la liste des cartes réseau, classées
(réseau local, Hamachi, ZeroTier, Tailscale, machines virtuelles).

**Connexion à distance sans redirection de port.** Le MJ l'active dans ses
réglages (module `jdr-server::remote`, crate `jdr-net`). Son serveur devient un
nœud pair à pair, désigné par une clé publique stable (`cle-distance.key`) ;
il donne à ses joueurs un **code d'invitation** (`jdr1-…`). Dans l'application
d'un joueur, ce code ouvre un **tunnel** : une adresse locale
(`http://127.77.0.x:port`) où s'affiche l'interface du serveur du MJ, chaque
requête traversant une connexion QUIC chiffrée de bout en bout.

```text
 application du joueur                                   serveur du MJ
 ┌──────────────────────────┐                          ┌──────────────────────┐
 │ fenêtre → 127.77.0.1:p   │  QUIC chiffré (iroh)     │ jdr-net::host        │
 │ jdr-net::tunnel ─────────┼──── direct, NAT percé ───┼→ un flux = une       │
 │  ├ /api/tunnel/…         │  ou par un relais        │  connexion HTTP      │
 │  └ packs-recus/ (cache)  │  (public ou auto-hébergé)│→ routeur jdr-server  │
 └──────────────────────────┘                          └──────────────────────┘
```

- **Établissement** : les deux nœuds joignent leur relais de rattachement,
  échangent leurs adresses, tentent le percement de NAT (UDP) en s'aidant de
  l'UPnP, du NAT-PMP ou du PCP ; le trafic bascule sur le chemin direct dès
  qu'il existe et reste sur le relais sinon. Le tunnel se reconnecte de
  lui-même si la connexion tombe.
- **Identité des joueurs à distance** : chaque pair reçoit une adresse
  virtuelle `fd4a:4452:…` dérivée de sa clé. Elle n'est jamais locale : la
  connexion du MJ sans mot de passe est impossible à travers le tunnel, et les
  limites par adresse s'appliquent à chaque joueur.
- **Packs de ressources** : sous-dossiers de `packs/`, dans le dossier de
  données du MJ ; chaque campagne désigne les siens. À l'ouverture de la page
  de la campagne, l'application du joueur télécharge ceux qui manquent dans
  `packs-recus/<clé du serveur>/`, quatre fichiers à la fois, avec reprise
  (`Range`) et vérification BLAKE3, puis les sert elle-même depuis le disque.
- **Retour à l'application** : la page distante vient du serveur du MJ, sous
  une autre origine. L'application native injecte dans chaque page de sa
  fenêtre un script (`initialization_script` de Tauri) qui, hors de sa propre
  origine, ajoute un bouton *Mon application* menant à son adresse locale.
- **Serveur ouvert par son adresse** (module `jdr-server::servers`) : avant que
  la fenêtre s'y rende, le serveur local de l'application interroge
  `/api/health` de l'adresse saisie (HTTPS supposé sans protocole, redirection
  vers HTTPS suivie, autorités de Mozilla par `webpki-roots`) et n'accepte
  qu'une réponse de JDR Tool ; les serveurs ouverts sont gardés dans
  `serveurs.json`. Réservé, comme les tunnels, à l'utilisateur de l'appareil.
  Sous Android, la configuration réseau de l'application n'autorise le HTTP
  qu'en boucle locale : l'interface y refuse les adresses `http://`.
- Les joueurs **par navigateur seul** ne peuvent pas utiliser cette connexion
  (un navigateur ne fait pas de percement de NAT) : pour eux, partage sur le
  réseau local, réseau privé virtuel, ou serveur distant.

### Dossier de données

| Plateforme | Emplacement |
|---|---|
| Windows | `%APPDATA%\JDR Tool\data\` |
| Linux | `~/.local/share/jdrtool/` |
| Android | dossier privé de l'application (`…/data/`) |

Il contient `jdr-tool.db` (la base), `jdr-tool.log` (journal de l'application
native), `reseau.json` (partage sur le réseau), `distance.json` et
`cle-distance.key` (connexion à distance ; la clé fait l'adresse du serveur, à
ne pas copier sur une autre machine), les dossiers `packs` (packs de ressources
du MJ) et `packs-recus` (packs téléchargés depuis les serveurs d'autres MJ), et
le dossier `sauvegardes`
(copies complètes de la base, voir [DATABASE.md](DATABASE.md#sauvegardes)). L'application de bureau et le binaire
`jdr-server` utilisent le même dossier par défaut : ils partagent donc les
mêmes campagnes et les mêmes sauvegardes.

## Cheminement d'une requête

Exemple : le MJ crée une campagne.

1. `apps/frontend` — le formulaire construit un `CampaignDraft`, le valide avec
   `jdr-core`, puis envoie `POST /api/campaigns`.
2. `jdr-server::guard` — vérifie la provenance de la requête : en écoute locale,
   qu'elle vient bien de la machine (en-têtes `Host` et `Origin`) ; ouvert au
   réseau, qu'une requête émise par une page vient d'une page de ce serveur.
3. `jdr-server::auth` — l'extracteur `Gm` lit le cookie de session du MJ et
   refuse la requête (401) sans session valide ; `owned_campaign` vérifie que la
   campagne visée est bien la sienne (sinon 404, sans révéler qu'elle existe).
4. `jdr-server::api` — désérialise le corps (JSON obligatoire), **revalide** avec
   `jdr-core`, appelle la persistance.
5. `jdr-db` — génère l'identifiant et le code d'accès, insère la campagne et
   l'appartenance du MJ dans une même transaction, relit et renvoie une `Campaign`.
6. Le serveur répond `201` avec la campagne ; en cas de refus, toujours le même
   format d'erreur (`jdr_shared::ApiError`), avec le détail par champ.

## Sécurité

| Menace | Réponse actuelle |
|---|---|
| Accès aux données du MJ par quelqu'un d'autre | chaque route du MJ exige une session de MJ (cookie `jdr_mj`) ; chaque campagne est vérifiée comme étant la sienne |
| Joueur se faisant passer pour le MJ | cookies distincts par rôle ; un jeton de joueur présenté comme jeton de MJ est refusé (tests de permissions) |
| Vol de jeton | jeton aléatoire de 256 bits dans un cookie `HttpOnly` et `SameSite=Strict` ; seule son empreinte SHA-256 est en base |
| Connexion sans mot de passe détournée | réservée aux requêtes directes depuis la machine du serveur (adresse de l'appelant, en-tête `Host`, absence d'en-têtes de relais), et seulement sur une écoute locale : jamais par le partage sur le réseau ni par le tunnel des joueurs, qu'un relais ou un tunnel installé sur la même machine ferait passer pour locaux ; désactivée par défaut pour le serveur en ligne de commande |
| Devinette du mot de passe du MJ | Argon2id ; 5 tentatives par quart d'heure et par adresse (un préfixe /64 en IPv6), comptées avant d'être jugées : des requêtes simultanées ne passent pas toutes ; une réussite rend sa place |
| Saturation de la mémoire par des connexions | deux calculs Argon2 au plus à la fois (une vingtaine de Mo chacun) ; messages du canal temps réel limités à 4 Kio |
| Devinette d'un code d'accès ou de reconnexion | environ 8,5 × 10¹¹ combinaisons ; 20 échecs par quart d'heure et par adresse, comptés avant d'être jugés, puis refus ; code de reconnexion à usage unique, valable 24 heures, stocké sous forme d'empreinte |
| Joueur exclu qui revient | l'exclusion est gardée par le serveur : nouvelle demande refusée même avec le bon code, même si le joueur « quitte » la campagne |
| Page web malveillante visant le serveur local (« DNS rebinding ») | contrôle de l'en-tête `Host` : seuls `127.0.0.1`, `localhost`, `::1` |
| Page web malveillante envoyant des requêtes au serveur | contrôle de l'en-tête `Origin` (ce serveur même, port compris, en écoute locale : une page d'un autre programme local est refusée ; même origine sinon) ; écritures acceptées en JSON uniquement (donc soumises au contrôle préalable du navigateur) ; cookies `SameSite=Strict` |
| Écoute des échanges sur le réseau | HTTPS intégré (`--acme-domain` : certificat Let's Encrypt automatique ; `--tls-cert` : certificat fourni), cookies `Secure`, `Strict-Transport-Security` ; la connexion à distance (iroh) est chiffrée de bout en bout ; sans HTTPS, le serveur avertit au démarrage dès qu'il est ouvert au réseau (voir TECHNICAL_DECISIONS.md, décision 29) |
| Données invalides ou malformées | validation serveur systématique, erreurs typées |
| Fuite d'informations du MJ vers un joueur | types de réponse dédiés (`CampaignPublicSummary`, `PlayerCampaignView`, `OwnCharacter`, `CharacterCard`), construits champ par champ : la description du MJ, ses notes sur les personnages et le code d'accès n'y figurent jamais, et un champ ajouté à la campagne ou au personnage n'est pas exposé par accident ; séances, personnages et groupe ne sont donnés qu'aux joueurs acceptés, le groupe seulement si le MJ l'autorise |
| Image vue par qui ne devrait pas | une image n'est servie qu'au MJ de sa campagne, ou à un joueur dont la vue de la campagne (`PlayerCampaignView::images`) ou un étal ouvert (`PlayerMarket::images`) la montre : même règle que l'affichage, donc pas de second jeu de droits à tenir à jour ; une image interdite répond « introuvable » ; cache du navigateur `private` |
| Fichier piégé envoyé comme image | format reconnu dans le contenu (PNG, JPEG, WebP, GIF ; jamais SVG ni HTML), servi avec ce type et `nosniff` ; 10 Mo et 8 192 pixels de côté au plus, refus avant de tout lire si le corps dépasse ; type déclaré obligatoirement « image », donc soumis au contrôle préalable du navigateur comme le JSON |
| Joueur qui choisit le résultat de ses dés | les dés sont tirés par le serveur (générateur aléatoire du système) ; un joueur n'envoie qu'une expression, revalidée et bornée (200 dés, 1 000 faces, 100 explosions au plus) ; il ne lance que pour ses personnages, en privé seulement si le MJ le permet ; un lancer privé n'est lu que par son auteur et le MJ, filtre appliqué par la requête SQL |
| Joueur qui lit les valeurs internes ou les conditions de progression | les routes des statistiques sont réservées au MJ ; la vue d'un joueur ne contient, pour ses seuls personnages, que des lignes `StatLine` (nom, rang, couleur, icône, place dans l'échelle), sans valeur interne ni condition de progression (vérifié par un test sur le corps de la réponse) |
| Joueur qui fixe son prix ou vide une bourse | un joueur n'envoie qu'un lot, une quantité et la somme qu'il a vue ; le serveur recalcule le prix dans la transaction et refuse si elle diffère ; il ne traite que pour ses personnages, aux étals ouverts des PNJ connus ; fiche et étal sont réservés avant lecture, un dernier exemplaire ne se vend donc qu'une fois (vérifié par un test de dix achats simultanés) ; catalogue, réglages et identité de qui a réservé ne quittent pas le serveur |
| Note privée du journal lue par un autre | filtre appliqué par la requête SQL selon le lecteur : une note privée n'est lue que par son auteur (pas par le MJ ni par le joueur suivant du personnage), une publication privée du MJ par le seul joueur du personnage ; une entrée que le lecteur ne voit pas répond « introuvable » ; les notes des joueurs ne sont pas écrites dans l'historique (vérifié par des tests de bout en bout) |
| Joueur qui agit sur le personnage d'un autre | le serveur vérifie à chaque requête que le personnage lui est confié et que le MJ permet l'action (choisir, rendre, modifier) ; attribution réservée aux joueurs acceptés, vérifiée dans la requête même |
| Partage sur le réseau ouvert par mégarde ou détourné | fermé par défaut ; ouvert, déplacé ou fermé par le MJ seul, inscrit au journal du serveur ; la seconde écoute applique les garde-fous d'un serveur exposé (même origine obligatoire, connexion du MJ sans mot de passe impossible depuis le réseau) ; l'espace MJ n'y est accessible qu'avec le mot de passe du MJ ; échanges non chiffrés, à réserver à un réseau de confiance (rappelé dans l'interface) |
| Accès aux sauvegardes et au journal du serveur | liste, création, téléchargement, restauration et suppression réservés au MJ du serveur ; un fichier n'est désigné que par un nom de la forme exacte `jdr-tool-AAAAMMJJ-HHMMSS-mmm-<origine>.db` (lettres, chiffres, tirets, points), donc jamais hors du dossier ; téléchargement non mis en cache (`no-store`) |
| Restauration d'un fichier inadapté ou piégé | fichier ouvert en lecture seule et vérifié avant toute écriture (SQLite intègre, migrations toutes connues avec la même empreinte) ; copie migrée à part, puis remplacement en une transaction ; sauvegarde de l'état actuel faite avant |
| Fichier d'import piégé ou incohérent | 200 Mo au plus, refusé avant lecture complète ; en-tête et version vérifiés ; textes revalidés par `jdr-core` comme à la saisie ; images décodées et contrôlées comme un envoi d'image, empreinte recalculée ; écriture en une transaction ; type JSON obligatoire, donc soumis au contrôle préalable du navigateur |
| Export emportant des données privées | export réservé au MJ de la campagne ; le fichier contient ses notes privées mais ni joueurs ni code d'accès ; non mis en cache (`no-store`) |
| Injection SQL | requêtes paramétrées exclusivement |
| Détails internes dans les erreurs | les erreurs de base sont journalisées, jamais renvoyées au client |
| Pion révélant un PNJ inconnu | la carte d'un joueur ne dit pas quel personnage un pion représente |
| Route du MJ oubliée sans contrôle | un test lit toutes les routes déclarées dans le code et vérifie que chacune (138) refuse un joueur, même membre de la campagne, et un visiteur anonyme |
| Dépendance porteuse d'une faille connue | `cargo audit` (base RustSec) à chaque envoi et chaque semaine, en intégration continue |
| Interface périmée après une mise à jour | seuls les fichiers dont le nom porte l'empreinte de leur contenu sont gardés en cache ; les autres sont revalidés (`ETag`) à chaque chargement |

Le détail des identités et de la connexion est dans
[TECHNICAL_DECISIONS.md](TECHNICAL_DECISIONS.md#7-identités-et-connexion).

## Structure de l'interface

```
apps/frontend/
├── index.html            point d'entrée Trunk
├── styles/main.css       thème « grimoire nocturne » (variables CSS)
├── assets/               logo, police Cinzel (licence OFL), effets sonores
│                         (`sounds/`, générés avec ElevenLabs)
└── src/
    ├── main.rs           montage de l'application
    ├── app.rs            routes, en-tête, pied de page (état du serveur)
    ├── api.rs            client HTTP typé
    ├── auth.rs           identité courante, connexion du MJ (`RequireGm`)
    ├── components.rs     champs de formulaire, pastilles, encarts
    ├── js.rs             les rares appels directs au navigateur (dont la
    │                     lecture du son)
    ├── audio.rs          réglages du son de l'appareil, bruitages, musique
    │                     d'ambiance suivie par la page affichée
    ├── map_canvas.rs     moteur de rendu des cartes (canvas 2D) : tuiles,
    │                     grille, éléments, brouillard, niveaux de détail ;
    │                     commun à l'éditeur et à la carte du joueur
    └── pages/            accueil, espace MJ (création, import), réglages du MJ,
                          sauvegardes et journal du serveur, fiche campagne en
                          onglets (campagne et export, joueurs, personnages,
                          statistiques, compétences, objets, lieux, cartes,
                          journal, séances, dés, ambiance, historique), espace
                          joueur, campagne vue du joueur (univers et cartes
                          compris), réglages du son, banc de mesure des cartes
```

Deux espaces distincts — MJ (`/mj…`) et Joueur (`/joueur…`) — partagent les
composants graphiques mais pas les écrans ; leurs droits sont appliqués par le
serveur, jamais par l'interface seule. En attendant la synchronisation en temps
réel (phase 7), les écrans qui suivent l'autre côté de la table (demandes des
joueurs, décisions du MJ, personnages choisis ou modifiés, séances) interrogent
le serveur toutes les 5 secondes ; un rafraîchissement ne remplace jamais une
saisie en cours.

## Modules prévus

Le découpage suit les responsabilités du cahier des charges. Les crates sont
créées **quand elles ont du contenu**, pas avant : un workspace rempli de
coquilles vides ne documente rien.

| Phase | Nouveau module | Emplacement |
|---|---|---|
| 3 | personnages, rangs qualitatifs, inventaire, équipement, journal | fait : modules de `jdr-core` (`sheet`, `stats`, `abilities`, `inventory`, `journal`) |
| 4 | lieux hiérarchiques, cartes, calques, brouillard de guerre | fait : modules de `jdr-core` (`world`, `maps`, `fog`, `export_world`) + moteur de rendu `apps/frontend/src/map_canvas.rs` |
| 5 | PNJ, factions, relations, événements, simulation | fait : modules de `jdr-core` (`society`, `chronicle`, `export_society`) + moteur pur `crates/jdr-simulation` |
| 6 | moteur de règles déclaratif, magie, états | fait : moteur pur `crates/jdr-rules` + modules de `jdr-core` (`rules`, `magic`, `states`) |
| 7 | synchronisation temps réel ✅ ; connexion sans redirection de port ✅ | `jdr-shared` (`LiveMessage`), `jdr-server::realtime` et `api::live`, `apps/frontend/src/live.rs` ✅ ; `crates/jdr-net` ✅ |

Chaque moteur (dés, règles, simulation) reste une crate pure : il se teste sans
serveur ni interface, et tourne à l'identique sur toutes les plateformes. Les
phases 3 et 4 n'ont pas apporté de moteur mais des types et des règles de
validation partagés par tous : ils sont restés dans `jdr-core`, déjà pur, où
une crate de plus n'aurait rien isolé. La phase 5 a fait de même pour les
habitants du monde et la chronique ; seul son moteur, la simulation, a sa
crate.

## Chaîne de construction

```
trunk build --release        (apps/frontend → dist/ : HTML, CSS, WASM)
        │
        ▼  embarqué par rust-embed
cargo build -p jdr-server    → binaire autonome : serveur + interface web
cargo tauri build            → installeurs Windows/Linux, APK Android
```

En développement, le serveur lit `dist/` sur le disque à chaque requête : on peut
reconstruire l'interface sans recompiler le serveur.
