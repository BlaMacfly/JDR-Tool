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
               │ HTTP (+ WebSocket en phase 7)                │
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
   │ SQLite (PostgreSQL     │      │ types échangés entre    │
   │ prévu)                 │      │ serveur et interface    │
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
              └──────────────────────────┘
```

## Les crates et leurs responsabilités

| Crate | Rôle | Dépend de | Ne doit jamais |
|---|---|---|---|
| `crates/jdr-core` | Types du domaine (campagne, code d'accès, identifiants typés) et règles de validation. | `serde`, `uuid`, `chrono` | faire d'entrée/sortie, dépendre d'un runtime asynchrone, d'une base ou d'une interface |
| `crates/jdr-shared` | Protocole : routes de l'API, corps des requêtes et réponses, format d'erreur. | `jdr-core` | contenir de la logique métier |
| `crates/jdr-db` | Schéma, migrations, requêtes SQL. Seule crate qui connaît SQL. | `jdr-core`, `sqlx` | exposer des types SQL à ses appelants, valider des règles métier |
| `crates/jdr-server` | API HTTP, autorisations, garde-fous réseau, service de l'interface embarquée. Bibliothèque + binaire `jdr-server`. | `jdr-core`, `jdr-shared`, `jdr-db`, `axum` | contenir des règles métier qui devraient être dans le cœur |
| `apps/frontend` | Interface (Leptos, WebAssembly). | `jdr-core`, `jdr-shared` | accéder aux données autrement que par l'API |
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
| **Hébergé par le MJ** *(phases 2 et 7)* | l'application native ou `jdr-server` sur le poste du MJ | réseau local ou Internet | poste du MJ |
| **Serveur distant** *(phases 2 et 7)* | `jdr-server` sur un VPS | Internet | serveur du MJ |

Dans les trois cas le MJ garde ses données : il n'y a aucun service central, et
la base est un simple fichier SQLite (PostgreSQL en option pour un serveur).

Tant que l'authentification n'existe pas (phase 2), le serveur **refuse**
d'écouter ailleurs que sur la machine locale, sauf option explicite
`--unsafe-allow-remote`.

### Dossier de données

| Plateforme | Emplacement |
|---|---|
| Windows | `%APPDATA%\JDR Tool\data\` |
| Linux | `~/.local/share/jdrtool/` |
| Android | dossier privé de l'application (`…/data/`) |

Il contient `jdr-tool.db` (la base) et `jdr-tool.log` (journal de l'application
native). L'application de bureau et le binaire `jdr-server` utilisent le même
dossier par défaut : ils partagent donc les mêmes campagnes.

## Cheminement d'une requête

Exemple : le MJ crée une campagne.

1. `apps/frontend` — le formulaire construit un `CampaignDraft`, le valide avec
   `jdr-core`, puis envoie `POST /api/campaigns`.
2. `jdr-server::guard` — vérifie que la requête vient bien de la machine locale
   (en-têtes `Host` et `Origin`).
3. `jdr-server::api` — désérialise le corps (JSON obligatoire), **revalide** avec
   `jdr-core`, appelle la persistance.
4. `jdr-db` — génère l'identifiant et le code d'accès, insère la ligne, relit et
   renvoie une `Campaign`.
5. Le serveur répond `201` avec la campagne ; en cas de refus, toujours le même
   format d'erreur (`jdr_shared::ApiError`), avec le détail par champ.

## Sécurité

| Menace | Réponse actuelle |
|---|---|
| Accès au serveur depuis le réseau sans authentification | écoute locale uniquement par défaut ; refus explicite sinon |
| Page web malveillante visant le serveur local (« DNS rebinding ») | contrôle de l'en-tête `Host` : seuls `127.0.0.1`, `localhost`, `::1` |
| Page web malveillante envoyant des requêtes à `127.0.0.1` | contrôle de l'en-tête `Origin` ; écritures acceptées en JSON uniquement (donc soumises au contrôle préalable du navigateur) |
| Données invalides ou malformées | validation serveur systématique, erreurs typées |
| Fuite d'informations du MJ vers un joueur | types de réponse dédiés (`CampaignPublicSummary`) : un champ ajouté à la campagne n'est pas exposé par accident |
| Injection SQL | requêtes paramétrées exclusivement |
| Détails internes dans les erreurs | les erreurs de base sont journalisées, jamais renvoyées au client |

À partir de la phase 2 s'ajoutent l'identité des joueurs, les jetons de session
et la séparation MJ/joueur ; les routes réservées au MJ sont déjà regroupées
dans `api::gm_routes` pour que la garde s'y branche en un seul point.

## Structure de l'interface

```
apps/frontend/
├── index.html            point d'entrée Trunk
├── styles/main.css       thème « grimoire nocturne » (variables CSS)
├── assets/               logo, police Cinzel (licence OFL)
└── src/
    ├── main.rs           montage de l'application
    ├── app.rs            routes, en-tête, pied de page (état du serveur)
    ├── api.rs            client HTTP typé
    ├── components.rs     champs de formulaire, pastilles, encarts
    ├── js.rs             les rares appels directs au navigateur
    └── pages/            accueil, espace MJ, fiche campagne, espace joueur
```

Deux espaces distincts — MJ (`/mj…`) et Joueur (`/joueur…`) — partagent les
composants graphiques mais pas les écrans ; leurs droits sont appliqués par le
serveur, jamais par l'interface seule.

## Modules prévus

Le découpage suit les responsabilités du cahier des charges. Les crates sont
créées **quand elles ont du contenu**, pas avant : un workspace rempli de
coquilles vides ne documente rien.

| Phase | Nouveau module | Emplacement prévu |
|---|---|---|
| 2 | identités, sessions de jeu, permissions | `jdr-core::identity`, `jdr-core::session`, garde dans `jdr-server` |
| 3 | personnages, rangs qualitatifs, inventaire, équipement, journal | `crates/jdr-character` (pur) |
| 3 | lanceur de dés (analyse d'expressions, tirages) | `crates/jdr-dice` (pur) |
| 4 | lieux hiérarchiques, cartes, calques, brouillard de guerre | `crates/jdr-world` (pur) + moteur de rendu dans `apps/frontend` |
| 5 | PNJ, factions, relations, événements, simulation | `crates/jdr-world`, `crates/jdr-simulation` (pur) |
| 6 | moteur de règles déclaratif, magie | `crates/jdr-rules` (pur) |
| 7 | synchronisation temps réel, connexion sans redirection de port | `jdr-shared` (messages), `jdr-server::realtime`, `crates/jdr-relay` |

Chaque moteur (dés, règles, simulation) reste une crate pure : il se teste sans
serveur ni interface, et tourne à l'identique sur toutes les plateformes.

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
