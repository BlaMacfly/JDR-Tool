# Décisions techniques

Chaque décision indique son contexte, ce qui a été retenu, ce qui a été écarté
et ce qu'elle coûte. Une décision peut être révisée : on ajoute alors une entrée
qui remplace l'ancienne, on ne réécrit pas l'histoire.

Sommaire :

1. [Interface : Leptos, dans une coquille Tauri](#1-interface--leptos-dans-une-coquille-tauri)
2. [L'interface est toujours cliente du serveur](#2-linterface-est-toujours-cliente-du-serveur)
3. [Serveur : Axum et Tokio](#3-serveur--axum-et-tokio)
4. [Persistance : SQLx, SQLite d'abord, PostgreSQL ensuite](#4-persistance--sqlx-sqlite-dabord-postgresql-ensuite)
5. [Identifiants UUID v7, dates en texte](#5-identifiants-uuid-v7-dates-en-texte)
6. [Validation partagée entre interface et serveur](#6-validation-partagée-entre-interface-et-serveur)
7. [Identités et connexion](#7-identités-et-connexion)
8. [Interface embarquée dans le binaire du serveur](#8-interface-embarquée-dans-le-binaire-du-serveur)
9. [Signature numérique des versions publiées](#9-signature-numérique-des-versions-publiées)
10. [Images stockées dans la base](#10-images-stockées-dans-la-base)
11. [Historique noté à côté des modifications](#11-historique-noté-à-côté-des-modifications)
12. [Sauvegarde à chaud, restauration sans arrêt](#12-sauvegarde-à-chaud-restauration-sans-arrêt)
13. [Export de campagne en un fichier JSON](#13-export-de-campagne-en-un-fichier-json)
14. [Partage sur le réseau par une seconde écoute](#14-partage-sur-le-réseau-par-une-seconde-écoute)
15. [Dés tirés par le serveur, moteur partagé](#15-dés-tirés-par-le-serveur-moteur-partagé)
16. [Statistiques qualitatives en tables, valeurs internes cachées](#16-statistiques-qualitatives-en-tables-valeurs-internes-cachées)
17. [Fiche du personnage en JSON, champs ouverts un à un](#17-fiche-du-personnage-en-json-champs-ouverts-un-à-un)
18. [Compétences : un catalogue, des maîtrises en tables](#18-compétences--un-catalogue-des-maîtrises-en-tables)
19. [Objets : un catalogue, des inventaires ordonnés, des effets calculés](#19-objets--un-catalogue-des-inventaires-ordonnés-des-effets-calculés)
20. [Journal : qui lit quoi, décidé par la requête](#20-journal--qui-lit-quoi-décidé-par-la-requête)
21. [Son : une banque intégrée, des réglages par appareil](#21-son--une-banque-intégrée-des-réglages-par-appareil)
22. [Univers et cartes : un arbre, des tuiles, un brouillard en cellules](#22-univers-et-cartes--un-arbre-des-tuiles-un-brouillard-en-cellules)
23. [Rendu des cartes : Canvas 2D, mesuré](#23-rendu-des-cartes--canvas-2d-mesuré)
24. [Connexion à distance : iroh, HTTP sur QUIC, packs vérifiés](#24-connexion-à-distance--iroh-http-sur-quic-packs-vérifiés)
25. [Monde vivant : des personnages d'un autre genre, des effets réversibles, une simulation pure](#25-monde-vivant--des-personnages-dun-autre-genre-des-effets-réversibles-une-simulation-pure)
26. [Moteur de règles : des conditions et des formules en données](#26-moteur-de-règles--des-conditions-et-des-formules-en-données)
27. [Temps réel : des avis, pas des données](#27-temps-réel--des-avis-pas-des-données)
28. [PostgreSQL : un seul code, deux moteurs](#28-postgresql--un-seul-code-deux-moteurs)
29. [HTTPS intégré au serveur](#29-https-intégré-au-serveur)
30. [Packs de contenu : fusion par nom](#30-packs-de-contenu--fusion-par-nom)
31. [Interface : plus légère, compressée, servie avec soin](#31-interface--plus-légère-compressée-servie-avec-soin)
32. [Raretés, qualités et charges : des exemplaires calculés](#32-raretés-qualités-et-charges--des-exemplaires-calculés)
33. [Monnaies et marchands : des sommes exactes, des affaires entières](#33-monnaies-et-marchands--des-sommes-exactes-des-affaires-entières)
34. [Décisions ouvertes](#34-décisions-ouvertes)
35. [Risques techniques identifiés](#35-risques-techniques-identifiés)

---

## 1. Interface : Leptos, dans une coquille Tauri

**Contexte.** Le logiciel doit tourner sous Windows, Linux, Android et dans un
navigateur, avec une expérience cohérente et un cœur en Rust. Le cahier des
charges demande de comparer Dioxus, Leptos et Tauri avant de choisir.

**Comparaison** (versions stables au 9 décembre 2026 : Leptos 0.8, Dioxus 0.7,
Tauri 2 ; Leptos 0.9, Dioxus 0.8 et Tauri 3 sont en préversion).

| Critère | Leptos | Dioxus | Tauri 2 |
|---|---|---|---|
| Nature | framework d'interface web (WebAssembly) | framework d'interface multi-cibles | coquille native + outillage, sans framework d'interface |
| Navigateur | cible première | pris en charge (WebAssembly) | — |
| Bureau | via une coquille (Tauri) | natif : le code d'interface s'exécute hors WebAssembly et pilote une WebView | Windows, Linux, macOS — installeurs MSI, NSIS, deb, rpm, AppImage |
| Android | via une coquille (Tauri) | pris en charge, plus récent | pris en charge (APK/AAB), outillage Gradle généré |
| Réactivité | fine (signaux), sans DOM virtuel | DOM virtuel + signaux | — |
| Empaquetage, signature | — | outil `dx` | bundler complet, signature, mise à jour |

Dioxus et Tauri se recouvrent : tous deux fournissent la coquille native. Les
combiner reviendrait à avoir deux réponses au même besoin.

**Décision.** Interface en **Leptos** (rendu côté client, WebAssembly),
empaquetée par **Tauri 2** pour Windows, Linux et Android.

**Pourquoi.**

- Le navigateur est une cible à part entière : un joueur doit pouvoir rejoindre
  une partie sans rien installer. L'interface est donc de toute façon une
  application web. Avec Leptos, **le même fichier WebAssembly** est servi au
  navigateur et affiché par la WebView de Tauri sur le bureau et sur Android :
  un seul artefact, un seul comportement à tester. Avec Dioxus, les versions
  bureau et mobile exécutent l'interface nativement, par un autre chemin que la
  version web : deux modes d'exécution à maintenir cohérents.
- L'outillage de Tauri pour l'empaquetage, la signature et Android est le plus
  mûr de l'écosystème Rust.
- La réactivité fine de Leptos convient à une interface mise à jour en continu
  par le serveur (phase 7) : seul ce qui change est redessiné.
- Une seule technologie par besoin, conformément au cahier des charges.

**Ce que ça coûte.**

- Le fichier WebAssembly pèse plusieurs centaines de kilo-octets : acceptable,
  à surveiller (optimisation `wasm-opt`, mesure à chaque version).
- Leptos évolue vite (0.9 en préversion) : les montées de version demanderont du
  travail. L'interface ne contenant pas de logique métier, ce travail reste
  circonscrit à `apps/frontend`.
- Le rendu dépend de la WebView du système (WebView2, WebKitGTK, WebView
  Android) : chaque plateforme doit être vérifiée réellement, pas seulement
  compilée.

## 2. L'interface est toujours cliente du serveur

**Contexte.** Tauri propose un canal direct entre l'interface et le code Rust
natif (IPC). L'utiliser pour le mode local créerait deux chemins d'accès aux
données : IPC sur le bureau, HTTP dans le navigateur.

**Décision.** L'application native démarre le serveur JDR Tool sur `127.0.0.1`
et ouvre sa fenêtre sur cette adresse. L'interface n'utilise **aucun** canal
IPC : elle parle HTTP au serveur, comme dans un navigateur.

**Pourquoi.** Un seul chemin d'accès aux données, donc une seule mise en œuvre
des validations et des permissions, testée une fois. Le mode local n'est pas un
cas particulier : c'est le mode serveur avec un seul utilisateur. Passer de
« je prépare seul » à « j'héberge pour mes joueurs » ne change pas de code.

**Ce que ça coûte.** Un port local ouvert pendant que l'application tourne,
donc une surface à protéger (voir la décision 7). L'application utilise de
préférence le port fixe `17878` pour que l'adresse — et donc les réglages
enregistrés par l'interface — reste stable d'un lancement à l'autre ; si le
port est pris, le système en attribue un autre.

## 3. Serveur : Axum et Tokio

**Décision.** Axum 0.8 sur Tokio, comme proposé par le cahier des charges.

**Pourquoi.** Axum est maintenu par l'équipe de Tokio, s'appuie sur
l'écosystème Tower (intergiciels réutilisables), gère WebSocket nativement
(phase 7) et se teste sans réseau : les tests d'API appellent le vrai routeur
en mémoire.

## 4. Persistance : SQLx, SQLite d'abord, PostgreSQL ensuite

**Décision.**

- SQLx comme couche d'accès, SQLite comme premier moteur.
- Le schéma n'emploie que du SQL commun aux deux moteurs
  ([DATABASE.md](DATABASE.md)) ; PostgreSQL sera ajouté dans `jdr-db` quand le
  mode serveur distant existera.
- Requêtes vérifiées à l'exécution par des tests d'intégration, pas par les
  macros `query!` vérifiées à la compilation.

**Écarté.**

- *Le pilote générique `sqlx::Any`* : il réduit les types au plus petit
  dénominateur commun et masque les différences entre moteurs. Mieux vaut deux
  mises en œuvre explicites derrière la même interface Rust. **Revu en phase 7**
  (§28) : avec 425 requêtes écrites, deux mises en œuvre auraient doublé
  `jdr-db` ; le pilote commun a été retenu, ses défauts compensés.
- *Les macros `query!`* : elles exigent une base accessible (ou des métadonnées
  régénérées) à chaque compilation, ce qui alourdit la construction sur quatre
  plateformes. Chaque requête est en contrepartie couverte par un test sur une
  vraie base SQLite.
- *Un ORM* (Diesel, SeaORM) : le modèle de données sera largement configurable
  par le MJ ; des requêtes SQL explicites restent plus lisibles.

**Ce que ça coûte.** Une faute dans une requête n'est détectée qu'aux tests :
toute requête ajoutée doit l'être avec son test.

## 5. Identifiants UUID v7, dates en texte

**Décision.** Identifiants UUID v7 générés par le serveur, enveloppés dans des
types Rust distincts (`CampaignId`…) ; dates en RFC 3339 UTC.

**Pourquoi.** Les UUID v7 sont ordonnés dans le temps (bons index), uniques
entre serveurs (une campagne exportée s'importe ailleurs sans collision) et non
énumérables. Les types distincts empêchent à la compilation de confondre
l'identifiant d'une campagne et celui d'un personnage.

## 6. Validation partagée entre interface et serveur

**Décision.** Les règles de validation sont écrites une fois, dans `jdr-core`,
et compilées à la fois dans l'interface (WebAssembly) et dans le serveur.

**Pourquoi.** L'interface donne un retour immédiat ; le serveur fait foi. Avec
un seul code, les deux ne peuvent pas diverger, et l'interface n'est jamais la
seule barrière.

**Ce que ça impose.** `jdr-core` ne doit dépendre de rien qui ne compile pas en
WebAssembly. La génération d'identifiants, qui demande une source d'aléa, est
ainsi isolée derrière la fonctionnalité Cargo `generate`, activée côté serveur
seulement.

## 7. Identités et connexion

**Contexte.** Le serveur appartient au MJ. Ses joueurs le rejoignent depuis un
navigateur, un téléphone ou l'application de bureau, sans qu'on puisse leur
demander de créer un compte en ligne : il n'y a aucun service central.

**Décision.**

- **Le MJ** a un compte sur son serveur, créé au premier démarrage. Sur la
  machine qui exécute le serveur, il est connecté d'office (connexion
  « locale ») : c'est le cas normal de l'application de bureau. Depuis un autre
  appareil, il se connecte avec un mot de passe qu'il définit dans ses réglages
  ou par `jdr-server set-gm-password`.
- **Un joueur** est une identité créée la première fois qu'il rejoint une
  campagne : un nom affiché et un jeton conservé par son navigateur. Ni e-mail,
  ni mot de passe.
- **Rejoindre une campagne** : le code d'accès, ou le lien d'invitation qui le
  contient, désigne la campagne ; son effet dépend de la règle choisie par le
  MJ : demande soumise à son accord (par défaut), entrée directe, ou plus
  d'entrée du tout. Seule une campagne « En cours » accueille de nouveaux
  joueurs. Le MJ accepte, refuse, retire ou exclut ; un joueur refusé peut
  renouveler sa demande, un joueur exclu non, même s'il « quitte » la campagne.
  Changer le code ferme l'ancien sans toucher aux joueurs acceptés.
- **Code de reconnexion** : pour retrouver son identité sur un autre appareil,
  un joueur obtient un code (ou le MJ lui en remet un depuis la fiche de la
  campagne). Huit caractères, usage unique, valable 24 heures, un seul actif
  par personne, stocké sous forme d'empreinte. Saisi sur l'autre appareil, il y
  ouvre une session de joueur ; celles des autres appareils restent valables.
  Les échecs de saisie d'un code (d'accès ou de reconnexion) sont limités à 20
  par quart d'heure et par adresse.
- **Jetons de session** : 256 bits aléatoires, dans des cookies `HttpOnly`,
  `SameSite=Strict`, un par rôle (`jdr_mj`, `jdr_joueur`). La base n'en garde
  que l'empreinte SHA-256. L'expiration est repoussée à chaque utilisation
  (30 jours d'inactivité pour le MJ, 400 pour un joueur).
- **Contrôle des droits côté serveur, route par route** : une route du MJ
  demande l'extracteur `Gm`, une route de joueur l'extracteur `Player` ; l'un ne
  lit jamais le cookie de l'autre. Une campagne qui n'est pas celle du MJ
  connecté est signalée comme introuvable.
- **Connexion locale** acceptée seulement si l'appelant est la machine
  elle-même (adresse de bouclage), que la requête vise un nom local et qu'elle
  ne porte aucun en-tête de relais (`Forwarded`, `X-Forwarded-For`…). Ces
  indices ne suffisent pas face à un relais installé sur la même machine
  (nginx avec un simple `proxy_pass`, tunnel SSH, ngrok) : la requête arrive
  alors de 127.0.0.1, adressée à `127.0.0.1`, sans en-tête de relais. D'où,
  depuis l'audit de la phase 9 : une écoute ouverte au réseau (partage sur le
  réseau, tunnel des joueurs, serveur installé) ne l'accorde jamais, et le
  serveur en ligne de commande ne l'active que sur demande
  (`--local-gm-login true`). L'application de bureau l'active sur sa seule
  écoute locale.
- **Mot de passe du MJ** : Argon2id ; changer ou supprimer le mot de passe exige
  l'actuel et déconnecte les autres appareils ; 5 échecs de connexion par quart
  d'heure et par adresse, puis refus. Chaque tentative est comptée avant
  d'être jugée (des requêtes simultanées ne passent pas toutes), une adresse
  IPv6 compte pour son préfixe /64, et deux calculs Argon2 au plus tournent à
  la fois (une vingtaine de mégaoctets chacun).
- **Garde-fous réseau** conservés : en écoute locale, `Host` doit désigner la
  machine et `Origin`, s'il est présent, ce serveur même, port compris (une
  page d'un autre programme local recevrait sinon le cookie du MJ, que
  `SameSite` ne distingue pas par port ; en compilation de développement, tout
  port local, pour `trunk serve`) ; ouvert au réseau, une requête émise par une page doit
  venir d'une page de ce même serveur (`Origin` identique à `Host`). Toute
  écriture exige un corps JSON.

**Pourquoi.** Des cookies plutôt qu'un jeton lu par JavaScript : le jeton est
hors de portée d'un script injecté, et les images protégées (portraits,
cartes) se chargent par une simple balise `<img>`. Deux cookies plutôt qu'un :
le MJ peut vérifier ce que voit un joueur dans le même navigateur, sans que
les deux rôles se mélangent. Un relais inverse installé sur la même machine
ferait paraître locales toutes les requêtes d'Internet : d'où le refus des
requêtes relayées et la désactivation par défaut hors écoute locale.

**Limites, à connaître.**

- Sans réglage, le serveur parle HTTP : acceptable sur la machine locale ou
  un réseau de confiance. Par Internet, HTTPS est intégré depuis la phase 7
  (§29) ; un relais HTTPS devant le serveur reste possible.
- L'identité d'un joueur tient dans son navigateur : s'il efface ses données
  sans avoir noté de code de reconnexion, seul le MJ peut lui en remettre un.
- Derrière un relais inverse, toutes les requêtes semblent venir de la même
  adresse : la limite de tentatives devient globale.

## 8. Interface embarquée dans le binaire du serveur

**Décision.** Les fichiers produits par Trunk sont inclus dans l'exécutable du
serveur (`rust-embed`).

**Pourquoi.** Un seul fichier à copier pour installer un serveur, impossible
d'avoir un serveur et une interface de versions différentes. En développement
les fichiers sont lus sur le disque, pour ne pas recompiler le serveur à chaque
modification de l'interface.

**Mise en cache.** Seuls les fichiers dont Trunk a suffixé le nom d'une
empreinte de leur contenu (`jdr-frontend-…_bg.wasm`, `main-….css`) sont gardés
indéfiniment par le navigateur. Tous les autres — page d'entrée, scripts
annexes de `snippets/`, images de `assets/` — gardent leur nom d'une version à
l'autre : ils sont revalidés à chaque chargement grâce à un `ETag` (empreinte
du contenu), sans quoi un navigateur garderait après une mise à jour un script
dont l'intégrité ne correspond plus à la page, et l'interface ne démarrerait
pas.

**Ce que ça coûte.** L'interface doit être construite avant le serveur ; si elle
ne l'est pas, le serveur démarre quand même et l'explique sur sa page d'accueil
au lieu d'échouer à la compilation.

## 9. Signature numérique des versions publiées

**Contexte.** Les exécutables et installeurs publiés doivent être signés, pour
que chacun puisse vérifier qu'ils proviennent bien de l'auteur et n'ont pas été
modifiés.

**Décision.**

- Un certificat de signature de code **auto-signé**, au nom de l'auteur, conservé
  dans le magasin de certificats Windows du poste de publication. La clé privée
  ne quitte pas ce poste : elle n'est ni dans le dépôt, ni dans l'intégration
  continue.
- L'intégration continue construit et teste ; la signature se fait sur le poste
  de publication (`scripts/publish-release.ps1`) :
  - **Windows** : signature Authenticode de `jdr-tool.exe`, `jdr-server.exe` et
    des installeurs, avec horodatage ;
  - **Android** : signature de l'APK (schémas v1, v2 et v3) ;
  - **toutes plateformes** : un fichier `SHA256SUMS.txt` liste l'empreinte de
    chaque fichier publié, et sa signature détachée `SHA256SUMS.txt.p7s` couvre
    ainsi l'ensemble, paquets Linux compris.
- Le certificat public et son empreinte sont publiés dans `docs/signing/`.

**Limite, à connaître.** Un certificat auto-signé prouve l'intégrité et la
continuité (« même auteur que la version précédente »), pas l'identité auprès
d'un tiers : Windows continue d'afficher « éditeur inconnu » et SmartScreen
peut avertir au premier lancement. Supprimer ces avertissements demande un
certificat délivré par une autorité de certification (payant, avec vérification
d'identité). Sur Android, en revanche, l'auto-signature est la norme.

**Ce que ça impose.** La clé doit être **sauvegardée** : la perdre empêcherait de
publier des mises à jour reconnues comme telles, en particulier sur Android où
une application ne peut être mise à jour que par un APK signé avec la même clé.

## 10. Images stockées dans la base

**Décision.** Les images importées (illustrations, portraits) sont enregistrées
dans la base SQLite elle-même (`asset_blobs`), une seule fois par contenu
identique, et décrites par une ligne `assets` par usage. Elles sont envoyées
telles quelles dans le corps de la requête (`PUT`, `Content-Type: image/…`) et
servies par `GET /api/assets/{id}`.

**Pourquoi.**

- *Une sauvegarde complète en un seul fichier* : copier la base (ou la
  sauvegarde à chaud `VACUUM INTO`) emporte les images ; l'export d'une
  campagne les inclut sans parcourir un dossier à part.
- *Cohérence transactionnelle* : remplacer un portrait, supprimer un personnage
  ou une campagne efface l'image et, si plus rien ne s'en sert, son contenu,
  dans la même transaction. Aucun fichier orphelin ni lien mort possible.
- *Droits d'accès simples* : une image n'est servie qu'à qui la voit dans sa vue
  de la campagne ; un dossier servi tel quel aurait demandé une seconde règle.
- *Format vérifié* : le format est lu dans le contenu (`imagesize`, qui ne lit
  que l'en-tête, sans décoder l'image) ; SVG et HTML sont refusés, car ils
  peuvent porter du script.

**Écarté.**

- *Un dossier de fichiers à côté de la base* : sauvegardes en deux morceaux qui
  peuvent diverger, nettoyage des fichiers orphelins à écrire.
- *Un envoi `multipart/form-data`* : ce type est « simple » pour un navigateur,
  donc envoyable par un formulaire d'une autre page sans contrôle préalable ;
  exiger un type `image/…` garde la même protection que pour le JSON.
- *Redimensionner ou recompresser à l'import* : demanderait un décodeur
  d'images complet dans le serveur, avec la surface d'attaque qui va avec ; la
  limite de 10 Mo et de 8 192 pixels de côté suffit pour l'instant.

**Ce que ça coûte.** La base grossit avec les images (10 Mo au plus chacune) ;
au-delà de quelques centaines de Mo, l'ajout de vignettes réduites sera à
envisager. Les cartes de la phase 4, plus lourdes, réévalueront ce choix.

## 11. Historique noté à côté des modifications

**Décision.** Chaque modification importante ajoute une ligne à `change_log`
**juste après** sa propre transaction, par `AppState::record`. Un échec
d'écriture de l'historique est journalisé (`tracing::error`) mais ne fait pas
échouer la modification. Une ligne garde le nom de son auteur au moment des
faits et des textes courts (sujet, précision), jamais le contenu complet des
textes modifiés. Seule exception : l'import d'une campagne écrit son historique
dans sa propre transaction, puisque cet historique fait partie des données
importées.

**Pourquoi.**

- *Les fonctions de `jdr-db` restent simples* : elles n'ont pas à connaître
  l'auteur ni à composer un message ; l'API, qui sait qui agit et pourquoi,
  décide de ce qui est noté.
- *L'historique sert à comprendre, pas à prouver* : perdre une ligne sur une
  erreur d'écriture est préférable à refuser une modification valable.
- *Pas d'avant/après en JSON* (piste du modèle prévu, écartée) : cela aurait
  dupliqué les notes privées du MJ dans une table lue ailleurs, et fait grossir
  la base sans usage concret à ce stade.

**Écarté.**

- *Des déclencheurs SQL* : ils ne connaissent pas l'auteur, et SQLite et
  PostgreSQL ne les écrivent pas de la même façon.
- *Écrire dans la même transaction partout* : chaque fonction de `jdr-db`
  aurait pris un auteur et un texte, pour une garantie dont l'historique n'a pas
  besoin.

**Ce que ça coûte.** Un arrêt brutal entre une modification et sa ligne
d'historique perd la ligne. Les tests de `jdr-server` vérifient l'historique
des principales actions (campagne, joueurs, personnages, séances, sauvegardes,
export et import).

## 12. Sauvegarde à chaud, restauration sans arrêt

**Décision.** Une sauvegarde est un fichier SQLite complet écrit par
`VACUUM INTO` pendant que le serveur tourne. Une restauration vérifie le
fichier, fait une sauvegarde de l'état actuel, met une copie du fichier au
schéma actuel, puis remplace le contenu de chaque table par celui de la copie
attachée (`ATTACH`), **dans une seule transaction**. Détails : DATABASE.md,
« Sauvegardes ».

**Pourquoi.**

- *Rien à arrêter* : le MJ restaure depuis l'interface, le serveur continue de
  répondre ; les lectures continuent, les écritures attendent la fin de la
  transaction.
- *Rien à perdre* : un fichier refusé n'a rien modifié ; une restauration qui
  échoue est annulée par la base ; une restauration réussie peut être annulée
  par la sauvegarde faite juste avant.
- *Les sauvegardes anciennes restent utiles* : la copie est migrée avant d'être
  lue. Une sauvegarde d'une version **plus récente** est refusée.
- *Une sauvegarde déposée à la main* dans le dossier (venue d'une autre
  machine) apparaît dans la liste : c'est la manière documentée de changer
  d'ordinateur.

**Écarté.**

- *Remplacer le fichier de la base* : demande de fermer toutes les connexions,
  et les fichiers `-wal`/`-shm` peuvent survivre et corrompre la base remplacée.
- *L'API de sauvegarde en ligne de SQLite* (`sqlite3_backup`) : non exposée par
  SQLx ; `VACUUM INTO` donne en plus un fichier compact.
- *Envoyer un fichier de sauvegarde depuis le navigateur* : un fichier de
  centaines de Mo à recevoir et vérifier pour un usage rare ; le dépôt dans le
  dossier suffit.

**Ce que ça coûte.** Une sauvegarde occupe la taille de la base (images
comprises) ; 10 automatiques au plus sont gardées. Pendant `VACUUM INTO` ou une
restauration, les écritures attendent quelques instants.

## 13. Export de campagne en un fichier JSON

**Décision.** Une campagne s'exporte dans **un seul fichier JSON** lisible
(`format: "jdr-tool/campagne"`, `version: 1`), images encodées en base64 et
rangées une fois par contenu (clé : empreinte SHA-256). L'import crée toujours
une **nouvelle** campagne. Format : [EXPORT_FORMAT.md](EXPORT_FORMAT.md).

**Pourquoi.**

- *Un fichier lisible et indépendant du moteur* : il ne dépend ni de SQLite ni
  du schéma ; un utilisateur peut l'ouvrir, un autre outil peut le produire.
- *Pas de dépendance d'archive* : un ZIP aurait demandé une bibliothèque de
  plus, côté serveur et pour quiconque voudrait lire le fichier.
- *Le même contrôle qu'à la saisie* : chaque texte importé repasse par la
  validation de `jdr-core`, chaque image par la même vérification qu'un envoi
  d'image.
- *Pas de collision* : l'import ne remplace rien ; les identifiants, le code
  d'accès et les liens vers les joueurs sont neufs.

**Écarté.**

- *Une archive (manifeste + JSON + fichiers)*, piste du modèle prévu : plus
  compacte pour les images, mais moins simple à lire et à produire. Elle reste
  possible avec une `version` ultérieure si les cartes de la phase 4 rendent le
  base64 trop lourd.
- *Exporter les joueurs* : leurs comptes appartiennent au serveur d'origine ;
  la copie a son propre code et les joueurs la rejoignent.

**Règles, fiches et journal (fin de la phase 3).** Les règles de la campagne
(échelles, statistiques, compétences, emplacements, objets, dés) forment un
bloc `rules` facultatif ; les fiches et le journal désignent leurs éléments par
leur **place** dans leur liste plutôt que par un identifiant. Ainsi le fichier
ne contient aucun identifiant interne, un autre outil peut l'écrire sans en
inventer, et l'import vérifie chaque référence avec les règles de la saisie
(rang pris dans la bonne échelle, emplacement prévu pour l'objet, capacité
respectée), sur des identifiants provisoires, avant d'écrire quoi que ce soit.
Ces ajouts sont facultatifs : la version reste 1, et un fichier antérieur
(sans `rules`) donne les règles par défaut. Le journal exporté est celui que
lit le MJ : les notes privées des joueurs restent à leur auteur, et un fichier
qui en contient est refusé.

**Ce que ça coûte.** Le base64 grossit les images d'un tiers ; l'import est
limité à 200 Mo. Une référence par place se casse si quelqu'un réordonne une
liste à la main sans suivre les places : l'import le refuse alors, ou, si la
place désigne encore un élément valide, rattache au mauvais (c'est le prix d'un
fichier sans identifiants).

## 14. Partage sur le réseau par une seconde écoute

**Décision.** L'application de bureau garde son écoute locale
(`127.0.0.1:17878`) et, quand le MJ le demande, ouvre **à côté** une seconde
écoute sur toutes les cartes réseau (`0.0.0.0:17879` par défaut), servie par le
même routeur avec la politique d'un serveur exposé (`HostPolicy::Any`). Le choix
est enregistré dans `reseau.json`, hors de la base.

**Pourquoi.**

- *Rien ne change pour la fenêtre du MJ* : son adresse, ses cookies et sa
  connexion sans mot de passe restent ceux de l'écoute locale ; ouvrir ou
  fermer le partage ne recharge rien.
- *Les garde-fous sont ceux, déjà testés, d'un serveur exposé* : même origine
  obligatoire pour les pages, connexion du MJ sans mot de passe refusée à qui
  vient du réseau.
- *Ouvrir et fermer sans redémarrer* : le nouveau port est réservé avant de
  fermer l'ancien, un échec laisse le partage en cours intact.
- *Hors de la base* : restaurer une sauvegarde ne doit pas ouvrir ou fermer le
  réseau.
- *Les réseaux privés virtuels suffisent pour jouer à distance aujourd'hui* :
  Hamachi, ZeroTier ou Tailscale ajoutent une carte réseau ; son adresse est
  reconnue et proposée aux joueurs. La connexion sans rien installer reste
  l'objet de la phase 7.

**Écarté.**

- *Basculer l'écoute principale sur `0.0.0.0`* : il aurait fallu redémarrer le
  serveur, changer l'adresse de la fenêtre, et décider requête par requête si
  elle est locale.
- *Découvrir l'adresse principale par une socket UDP « connectée »* : simple,
  mais une socket de plus, que le pare-feu de Windows peut signaler ; le
  classement par nom et par plage d'adresses suffit.

**Ce que ça coûte.** Deux ports au lieu d'un, et une demande du pare-feu à la
première ouverture. Les tests n'écoutent jamais sur le réseau (`share_ip` sur
la machine locale), pour ne pas déclencher cette demande à chaque compilation.

## 15. Dés tirés par le serveur, moteur partagé

**Décision.** Les dés sont tirés **par le serveur**, avec le générateur
aléatoire du système (`rand`, graine du système d'exploitation). Un joueur
envoie une expression (`2d20kh1+5`), jamais un résultat. Le moteur
(`crates/jdr-dice`) est une crate pure : il lit l'expression, en calcule les
bornes et la lance avec une source de hasard **fournie par l'appelant**.
L'interface s'en sert pour vérifier la saisie et afficher « de 4 à 23 » pendant
qu'on tape ; le serveur pour tirer.

**Pourquoi.**

- *Personne ne choisit son résultat* : un tirage fait dans le navigateur
  pourrait être remplacé par n'importe quelle valeur avant l'envoi. Le MJ doit
  pouvoir faire confiance aux lancers des joueurs, comme autour d'une vraie
  table.
- *Un historique qui fait foi* : chaque lancer est enregistré avec son détail
  (dés gardés, écartés, explosions, réussites), son auteur et son personnage,
  noms recopiés au moment du lancer.
- *Un seul moteur* : la vérification de la saisie et le tirage ne peuvent pas
  diverger, comme la validation des formulaires (décision 6).
- *Testable* : la source de hasard est un paramètre ; les tests fournissent des
  valeurs choisies et vérifient chaque règle (garder, écarter, exploser,
  compter les réussites) sans hasard.

**Garde-fous.** Expression de 100 caractères, 20 termes, 200 dés, 1 000 faces
et 100 explosions au plus : un lancer ne peut pas occuper le serveur. Une valeur
hors des faces renvoyée par une source fautive est ramenée dans les bornes.

**Écarté.**

- *Tirer dans le navigateur et envoyer le résultat* : falsifiable.
- *Engagement cryptographique (le serveur publie une empreinte de sa graine
  avant le lancer)* : utile entre parties qui se méfient du serveur ; ici le
  serveur est celui du MJ, arbitre de la partie. À reconsidérer si un mode
  « serveur tiers » apparaît.
- *Une bibliothèque de dés existante* : notations incompatibles entre elles, et
  aucune ne donnait à la fois les bornes, le détail par dé et une source de
  hasard injectable.

**Ce que ça coûte.** Un aller-retour réseau par lancer, et l'animation attend la
réponse : imperceptible en réseau local. L'historique est limité aux 1 000
derniers lancers de chaque campagne.

## 16. Statistiques qualitatives en tables, valeurs internes cachées

**Décision.** Les échelles de rangs, les rangs, les statistiques et
l'évaluation de chaque personnage sont des **tables** (`rank_scales`, `ranks`,
`stat_definitions`, `character_stats`), pas un document JSON dans `campaigns`
comme les règles de dés. Chaque rang a un identifiant stable : modifier une
échelle (renommer, recolorer, réordonner, ajouter) ne touche pas aux
personnages. Le **système hybride** est un réglage de la campagne : une valeur
chiffrée accompagne alors chaque rang, et un personnage peut avoir la sienne.
Les joueurs ne reçoivent jamais ces valeurs.

**Pourquoi.**

- *Des références qui tiennent* : l'évaluation d'un personnage désigne un rang.
  Les clés étrangères garantissent qu'elle désigne un rang qui existe : un rang
  supprimé laisse la statistique « non évaluée » (`ON DELETE SET NULL`), une
  échelle encore lue par une statistique ne se supprime pas, la suppression d'un
  personnage ou d'une campagne emporte tout. Dans un JSON, ces règles seraient
  du code à écrire et à tester partout.
- *Prévenir avant de perdre* : compter les personnages évalués pour chaque rang
  et chaque statistique est une requête ; l'interface prévient « 3 évaluations
  redeviendront non évaluées » avant l'enregistrement.
- *Le qualitatif d'abord* : le cahier des charges veut que les joueurs pensent
  « Force : Expert », pas « Force : 75 ». La valeur interne sert au MJ et, plus
  tard, au moteur de règles (phase 6) ; la montrer au joueur ramènerait aux
  chiffres. La vue du joueur est donc construite à part (`StatLine`), sans
  valeur ni condition de progression.

**Écarté.**

- *JSON dans `campaigns`* (comme `dice_rules`) : simple pour des réglages, mais
  les rangs sont référencés par chaque personnage.
- *Un rang stocké par son nom* : renommer « Expert » en « Virtuose »
  effacerait toutes les évaluations.
- *Des chiffres visibles avec un libellé* : contraire à l'esprit demandé.

**Ce que ça coûte.** Quatre tables et une migration qui donne les valeurs par
défaut aux campagnes existantes (identifiants UUID v4, SQLite ne sachant pas
produire de v7). Le format d'export les transporte dans `rules` (voir §13).

## 17. Fiche du personnage en JSON, champs ouverts un à un

**Décision.** Le reste de la fiche (identité détaillée, progression, état :
24 champs) est rangé dans une colonne JSON `characters.sheet`, validée par
`jdr-core` (`CharacterSheet`). Le MJ choisit, champ par champ, ce que le joueur
peut modifier (`campaigns.player_fields`, une liste de codes stables). Le
serveur part de la fiche enregistrée et n'y recopie que les champs ouverts
(`CharacterProfile::restricted_to`) : ce que le client envoie pour les autres
est ignoré.

**Pourquoi.**

- *Rien n'y est référencé* : contrairement aux rangs (décision 16), aucun de ces
  champs n'est désigné par une autre table ni cherché par la base. Vingt-quatre
  colonnes de plus n'apporteraient aucune garantie, et chaque champ ajouté plus
  tard coûterait une migration.
- *La confiance au serveur* : l'interface cache les champs fermés, mais la règle
  est appliquée côté serveur, sur la valeur enregistrée. Un client modifié ne
  peut rien changer d'autre ; un test d'API le vérifie.
- *Des codes, pas des positions* : `player_fields` est une liste de codes
  (`health`, `titles`…) et non un masque de bits. Un code inconnu (fichier venu
  d'une version plus récente) est ignoré, et l'ajout d'un champ ne décale rien.
- *Un champ, une erreur* : chaque erreur de validation porte le nom
  `sheet.<champ>`, que l'interface affiche sous le bon champ.

**Écarté.**

- *Des colonnes* : voir plus haut ; à reconsidérer seulement si un champ doit
  être trié ou cherché (par exemple le niveau pour une recherche de
  personnages).
- *Une table clé-valeur* : souple, mais sans types : niveau et expérience sont
  des nombres bornés, les états des listes sans doublons.
- *Un simple interrupteur « le joueur modifie sa fiche »* : le cahier des
  charges demande que le MJ choisisse quels champs le joueur peut modifier.

**Ce que ça coûte.** Une migration (deux colonnes, avec valeurs par défaut qui
conservent le comportement antérieur : nom, concept, présentation et portrait
restent ouverts). Le format d'export gagne deux champs facultatifs, sans
changer de version.

## 18. Compétences : un catalogue, des maîtrises en tables

**Décision.** Le MJ décrit chaque compétence ou capacité une fois, dans un
catalogue de la campagne (`ability_definitions`) : nature (huit, celles du
cahier des charges), nom, description, échelle de maîtrise facultative,
ouverture aux joueurs. Un personnage possède des entrées de ce catalogue
(`character_abilities`), chacune avec un rang de l'échelle, une valeur interne
facultative et une note. Les joueurs à qui le MJ ouvre le champ `abilities`
envoient la liste de ce qu'ils veulent garder ; le serveur la fusionne avec
l'existant (`merge_player_abilities`) : il n'ajoute ni ne retire que des
capacités ouvertes, garde les autres et ne touche jamais à la maîtrise.

**Pourquoi.**

- *Les mêmes raisons que les statistiques* (décision 16) : la maîtrise désigne
  un rang, l'entrée désigne une capacité ; les clés étrangères gardent ces
  références justes (rang supprimé : maîtrise non évaluée ; capacité
  supprimée : retirée des personnages ; échelle utilisée : non supprimable).
- *Un catalogue plutôt que du texte libre par personnage* : « Vision
  nocturne » se décrit une fois pour tous les elfes, se renomme d'un coup, se
  compte (« 3 personnages ») avant suppression, et pourra porter plus tard des
  règles (phase 6) sans reprendre chaque fiche.
- *Fusion côté serveur* : comme pour la fiche (décision 17), la règle ne
  dépend pas de l'interface. Le joueur envoie une liste simple ; ce qu'il n'a
  pas le droit de changer est rétabli à partir de la base.

**Écarté.**

- *Des compétences dans la fiche JSON* : impossible de les compter, de les
  renommer partout ou de garantir que la maîtrise reste un rang de la bonne
  échelle.
- *Laisser le joueur fixer sa maîtrise* : la progression revient au MJ, comme
  pour les statistiques.
- *Un drapeau « catalogue visible »* : le joueur ne voit que ses capacités et
  celles qu'il peut prendre ; le reste du catalogue peut rester une surprise.

**Ce que ça coûte.** Deux tables, une migration sans données à convertir.
L'export transporte catalogue et maîtrises (voir §13).

## 19. Objets : un catalogue, des inventaires ordonnés, des effets calculés

**Décision.** Comme les compétences, les objets sont décrits une fois dans un
catalogue de la campagne (`item_definitions`), avec les emplacements où ils
s'équipent (`item_slots`), leurs effets sur les statistiques
(`item_modifiers`) et les capacités qu'ils confèrent (`item_grants`).
L'inventaire d'un personnage est une liste ordonnée d'entrées
(`inventory_entries`) : un objet, une quantité, une note et, si l'entrée est
équipée, un emplacement. Les emplacements sont des lignes de la campagne
(`equipment_slots`) que le MJ façonne. Les effets de l'équipement ne sont
jamais écrits : le serveur les calcule à chaque lecture de la fiche
(`equipment_effects`, puis `lines_with` et `granted_lines`). Poids et valeur
sont des entiers en centièmes (`Measure`).

**Pourquoi.**

- *Un catalogue* : pour les raisons de la décision 18. Une « Potion de soins »
  se décrit une fois, se renomme partout, se compte (« détenue par
  3 personnages ») avant d'être supprimée.
- *Des entrées plutôt qu'un compteur par objet* : deux épées identiques
  peuvent être l'une en main, l'autre au fond du sac, chacune avec sa note ;
  l'ordre est celui que le joueur choisit.
- *L'emplacement dans l'entrée* : une entrée n'est équipée qu'à un endroit ;
  une colonne facultative suffit, et supprimer un emplacement (mise à `NULL`)
  renvoie naturellement ses objets dans les possessions.
- *Des effets calculés* : un « rang effectif » stocké devrait être recalculé à
  chaque changement d'objet, d'échelle, d'emplacement ou d'inventaire, avec le
  risque d'oublier un cas. Le calcul est pur (`jdr-core`), testé, et ne touche
  pas au rang saisi par le MJ : retirer l'objet rend exactement le rang
  d'avant.
- *Des centièmes entiers* : en virgule flottante, 0,1 + 0,2 ne fait pas 0,3 ;
  des entiers donnent des totaux exacts, et deux décimales suffisent pour un
  poids ou un prix.
- *Le serveur rapproche ce qu'envoie le joueur de la base*, comme pour la
  fiche et les compétences (décisions 17 et 18) : il ne peut ni gagner un
  exemplaire, ni se défaire d'un objet de quête, ni équiper un objet où il ne
  va pas, quel que soit le client.

**Écarté.**

- *L'inventaire en JSON dans la fiche* : impossible de compter les détenteurs
  d'un objet, de garantir qu'un emplacement existe, ou de retirer un objet
  supprimé de tous les inventaires.
- *Des emplacements fixés dans le code* : le cahier des charges veut des
  emplacements personnalisables ; huit sont proposés, le MJ en fait ce qu'il
  veut.
- *Montrer aux joueurs la valeur interne d'un effet* : même règle que pour les
  statistiques (décision 16) ; ils lisent « Force +1 rang ».
- *Des effets conditionnels (« +2 la nuit »)* : ils relèvent du moteur de
  règles (phase 6) ; d'ici là, le champ « Effets » les décrit en texte.

**Ce que ça coûte.** Six tables, et une migration qui crée aussi les
emplacements par défaut des campagnes existantes. Le transfert d'un personnage
recopie les objets que la campagne d'arrivée ne connaît pas, illustration
comprise. L'export transporte catalogue, emplacements et inventaires (voir
§13).

## 20. Journal : qui lit quoi, décidé par la requête

**Décision.** Toutes les entrées de journal d'une campagne sont dans une seule
table (`journal_entries`) : celles du journal d'un personnage, et celles du
journal de toute la table (`character_id` nul). Une entrée est privée ou
publique. Ce qu'un lecteur a le droit de lire est filtré **dans la requête
SQL** (`JournalReader::GameMaster` ou `JournalReader::Player`), jamais après
coup par l'interface. Les droits de modification (le MJ ses publications, un
joueur ses notes) sont des règles pures de `jdr-core`. Le MJ ne lit pas les
notes privées des joueurs.

**Pourquoi.**

- *Une table, pas deux* : notes de joueurs et publications du MJ se lisent
  ensemble, dans l'ordre où elles ont été écrites, avec les mêmes catégories
  et les mêmes filtres. Une colonne `by_game_master` suffit à les distinguer.
- *Le filtre dans la requête* : une entrée qu'un lecteur ne doit pas lire ne
  sort jamais de la base pour lui ; il n'y a pas de liste complète à oublier
  de filtrer. Le journal est relu toutes les cinq secondes par chaque joueur :
  une requête indexée par campagne coûte peu.
- *La même règle écrite deux fois, et comparée* : `readable_by_game_master` et
  `readable_by_player` expriment la règle en Rust ; le serveur s'en sert pour
  répondre « introuvable » plutôt que « interdit » sur une entrée que le
  lecteur ne voit pas, et un test de `jdr-db` vérifie que la requête renvoie
  exactement ce que ces fonctions acceptent.
- *Le MJ ne lit pas les notes privées* : « privée » doit vouloir dire privée.
  Un joueur qui veut partager une piste avec le MJ la rend publique.
- *La note appartient à son auteur* : un personnage peut changer de joueur ;
  le nouveau ne doit pas lire ce que l'ancien écrivait pour lui seul.

**Écarté.**

- *Le journal dans la fiche JSON du personnage* : impossible d'y mêler les
  publications du MJ, de filtrer par lecteur, ou d'y écrire à plusieurs sans
  écraser les saisies des autres.
- *Une visibilité « le MJ seulement »* : le cahier des charges demande des
  notes privées et publiques ; une troisième valeur pourra s'ajouter si le
  besoin se confirme, sans migration de données.
- *Noter les notes des joueurs dans l'historique* : leur titre peut être
  privé ; l'historique est lu par le MJ.

**Ce que ça coûte.** Une table. Les publications ne sont pas encore poussées
en temps réel : chaque journal se relit toutes les cinq secondes, comme la
table de dés, en attendant la phase 7.

## 21. Son : une banque intégrée, des réglages par appareil

**Décision.** Les effets sonores (lancer de dés, entrée de journal, demande
d'un joueur, début de séance) et huit musiques d'ambiance d'environ une minute,
rangées par genre, sont des fichiers MP3 livrés avec l'interface
(`apps/frontend/assets/sounds/`). Ils ont été générés avec ElevenLabs, puis
normalisés (≈ −26 LUFS pour les effets, −20 LUFS pour les musiques) et bouclés
sans clic avec ffmpeg. Le MJ choisit la musique de sa table ; le serveur ne
garde que le code de la piste et l'heure où elle a été lancée
(`campaign_ambiance`). Les réglages (volume général, effets, musique, chaque
bruitage) sont **propres à chaque appareil**, dans le stockage local du
navigateur ; la page « Réglages » est accessible à tous, sans compte.

**Pourquoi.**

- *Une banque fournie* : un MJ n'a ni le temps ni les droits pour composer
  une ambiance ; huit pistes couvrent les genres du cahier des charges
  (médiéval fantastique, horreur, science-fiction, cyberpunk,
  post-apocalyptique). Fournies dans le dépôt, elles marchent hors ligne.
- *L'heure de départ plutôt qu'un flux* : chaque appareil calcule la position
  à partir de `started_at` ; personne ne diffuse d'audio, le serveur ne fait
  que répondre à la relecture habituelle (cinq secondes). Le calcul est fait en
  JavaScript (`Date.now()`), le WebAssembly n'ayant pas d'horloge.
- *Les réglages sur l'appareil* : un joueur écoute au casque, un autre sur
  l'enceinte du salon ; ce n'est ni l'affaire du MJ ni celle du serveur.
- *Les sons des autres, pas l'écho des siens* : le joueur entend les lancers
  de la table et les nouvelles entrées du journal quand la relecture les
  apporte ; rien ne sonne au premier chargement d'une page.
- *La lecture automatique refusée* : un navigateur peut bloquer le son tant
  qu'on n'a pas touché la page ; la bannière « Ambiance » propose alors
  « Écouter ». La musique coupée dans les réglages n'est même pas téléchargée.
- *Une nouvelle licence* : pour livrer ces fichiers dans un dépôt public sans
  permettre de les extraire, le programme passe, à partir de cette version,
  sous la « Licence de JDR Tool : consultation et utilisation » (lire,
  étudier, compiler pour soi, utiliser les versions officielles ; ni
  reproduction, ni modification, ni extraction des sons). Les révisions
  jusqu'à `bcdba17` restent sous licence MIT.

**Révisé en phase 9.** La banque de musiques est retirée : chaque MJ ajoute
ses propres fichiers à sa campagne (table `campaign_music`, dans la base
comme les images, donc dans les sauvegardes), lus par les joueurs par plages
(`Range`) et seulement tant qu'ils sont diffusés. Huit pistes d'une minute ne
couvraient pas les goûts de chaque table ; le MJ choisit sa musique et répond
du droit de la faire entendre. Les effets sonores restent fournis. Le reste
de la décision (heure de départ, réglages par appareil) ne change pas.

**Écarté.**

- *Des fichiers fournis par le MJ* : fait en phase 9 (ci-dessus).
- *Un flux audio diffusé par le serveur* : coûteux en bande passante sur le
  réseau du MJ, pour un gain de synchronisation inaudible en ambiance.
- *La Web Audio API* : un élément `<audio>` en boucle suffit pour une piste et
  quatre bruitages.

**Ce que ça coûte.** Environ 6,3 Mo de sons dans l'interface (et donc dans
chaque binaire, voir §8). Deux appareils dont l'horloge diffère entendent
la musique décalée d'autant ; en ambiance, c'est sans conséquence.

## 22. Univers et cartes : un arbre, des tuiles, un brouillard en cellules

**Décision.**

- *Lieux* : un arbre (`locations.parent_id`) de 30 niveaux au plus, dont les
  types sont libres et propres à chaque campagne (une hiérarchie d'exemple,
  de l'univers à la pièce, est créée avec elle). La fiche d'un lieu est un
  document JSON ; le voisinage est une relation symétrique, rangée une fois
  par paire. Un lieu est connu des joueurs ou non, et le MJ choisit les
  rubriques qu'ils en lisent.
- *Fond de carte* : l'image est découpée **par le navigateur du MJ** en tuiles
  de 512 pixels, à tous les niveaux de détail (pleine résolution, puis moitié,
  quart…), encodées en WebP et envoyées une à une. Le serveur ne décode
  aucune image : il vérifie le format de chaque tuile et sa taille exacte,
  déduite de sa place. Une carte va jusqu'à 16 384 pixels de côté.
- *Calques et éléments* : des calques ordonnés (géographie, frontières…, un
  seul de brouillard), et des éléments vectoriels (zones, tracés, symboles,
  textes) en pixels de la carte, liés au besoin à un lieu, à une carte plus
  détaillée ou à un personnage.
- *Brouillard* : la carte est découpée en cellules (256 au plus sur le grand
  côté). Le groupe a un masque de cellules révélées ; chaque joueur peut avoir
  en plus des cellules révélées ou masquées pour lui seul. Un joueur voit
  `groupe ∪ révélé − masqué`.
- *Le serveur trie* : un joueur ne reçoit que les cartes montrées, les calques
  montrés, les éléments non secrets qui touchent une cellule visible, les
  tuiles qui en touchent une, les lieux connus et leurs rubriques montrées.
  Une carte n'en ouvre une autre que si celle-ci est montrée.

**Pourquoi.**

- *Les tuiles faites par le navigateur* : le serveur n'a pas besoin de
  décodeur d'images (même raison qu'au §10) ni de puissance de calcul ; une
  très grande image ne transite jamais en un bloc ; l'affichage ne demande que
  les tuiles visibles, au niveau de détail utile.
- *Un brouillard en cellules* : 8 Ko au plus par masque, des unions et des
  différences bit à bit, un test « cet élément est-il visible ? » immédiat,
  et un export compact (suites de cellules). Une précision d'un 256ᵉ de la
  carte suffit à révéler une pièce ou une vallée.
- *Le tri au serveur* : ce que le joueur ne doit pas voir n'arrive pas sur
  son appareil ; masquer à l'écran ne suffirait pas.

**Écarté.**

- *Découper l'image au serveur* : décodeur d'images complet, surface
  d'attaque, temps de calcul sur la machine du MJ.
- *Un brouillard en formes vectorielles* : unions et différences de polygones
  coûteuses et fragiles, tests d'appartenance lents sur des milliers
  d'éléments.
- *Des éléments en SVG ou en HTML* : des milliers de nœuds dans la page,
  trop lents sur téléphone.

**Ce que ça coûte.**

- *Fuite bornée* : un élément ou une tuile qui touche une cellule visible est
  envoyé en entier. Le dessin le recouvre de brouillard au-delà de la zone
  révélée, mais un joueur qui inspecte les données reçues peut y lire, en
  bordure, jusqu'à une tuile ou un élément de plus.
- *Annulation* : l'annulation et le rétablissement de l'éditeur couvrent les
  éléments, pas les réglages de la carte, les calques ni le brouillard.
- *Fiche d'un lieu* : faction dominante, PNJ présents et événements restent
  aussi des champs de texte libre ; depuis la phase 5, la fiche montre en plus
  le vrai maître du lieu, les personnages qui s'y trouvent et les événements
  qui le concernent (§25).
- *Export* : le brouillard propre à chaque joueur ne suit pas la campagne
  exportée (les joueurs non plus) ; celui du groupe, si.
- *Pas encore de temps réel* : la carte d'un joueur se relit toutes les cinq
  secondes, en attendant la phase 7.
- *Poids* : une carte de 8 000 × 8 000 pixels compte 341 tuiles WebP
  (qualité 0,9). À 30 à 80 Ko par tuile pour une image détaillée
  (estimation, pas une mesure sur de vraies cartes), cela fait 10 à 30 Mo,
  rangés dans la base comme les autres images (§10) et portés en base64 par
  l'export (un tiers de plus). Une campagne riche en très grandes cartes peut
  dépasser la limite d'import de 200 Mo : l'archive envisagée au §13
  deviendrait alors nécessaire.

## 23. Rendu des cartes : Canvas 2D, mesuré

**Décision.** Les cartes sont dessinées sur un canvas 2D par un seul moteur
(`apps/frontend/src/map_canvas.rs`), le même pour l'éditeur du MJ et la carte
d'un joueur. Ce que coûte une image est borné par ce qui est **visible et
lisible** :

- seules les tuiles à l'écran, au niveau de détail utile, sont dessinées (le
  niveau le plus grossier, une seule tuile, sert d'attente) ;
- un élément hors de l'écran n'est pas dessiné ;
- un symbole de moins de 8 pixels à l'écran n'est qu'un point de sa couleur,
  et ces points sont tracés par lots ; un texte de moins de 5 pixels n'est
  pas dessiné ; des pointillés plus fins qu'un pixel et demi sont tracés
  pleins ;
- les textes sont dessinés en pixels d'écran **entiers**, hors de la mise à
  l'échelle de la carte : pendant un zoom, leur taille ne change que par
  pixel entier et leurs glyphes restent dans le cache du navigateur.

**Pourquoi : les mesures.** Le critère fixé en phase 0 était 60 images par
seconde sur une carte de 8 000 × 8 000 pixels avec 2 000 éléments, sur un
téléphone de milieu de gamme ; en dessous, il faudrait passer à WebGL. Le banc
de mesure (`/banc/cartes`, lien dans la page « Réglages ») fabrique cette carte
dans le navigateur (341 tuiles, 2 000 éléments de tous genres, un brouillard) et
enchaîne cinq scénarios de 240 images. Mesures dans Edge sans fenêtre, sur le
PC de développement, et en émulation de téléphone (412 × 915, densité 2,625,
processeur ralenti quatre fois, le réglage « milieu de gamme » des outils de
développement de Chrome) ; images par seconde obtenues :

| Scénario | PC, avant | PC, après | Téléphone émulé, avant | Téléphone émulé, après |
|---|---|---|---|---|
| Carte entière, 2 000 éléments à l'écran | 49 | 60 | 7 | 60 |
| Déplacement au zoom 0,25 | 60 | 60 | 55 | 58 |
| Déplacement au zoom 1 | 60 | 60 | 58 | 58 |
| Zoom continu, de la carte entière au zoom 2 | 39 | 60 | 8 | 59 |
| Vue d'un joueur, brouillard, zoom 0,5 | 60 | 60 | 58 | 58 |

« Avant » : chaque élément dessiné en entier, textes à l'échelle de la carte.
Sur le téléphone émulé, le dessin de la carte entière est passé de 104 à
11 ms par image. Une trace du navigateur a montré que le zoom continu restait
lent sans le fond de carte : le coût venait des glyphes redessinés à chaque
taille, d'où les textes en pixels entiers.

**Écarté.**

- *WebGL dès maintenant* : textes, pointillés, formes et brouillard seraient
  à réécrire, pour un gain que les mesures ne réclament pas.
- *Un cache du calque des éléments en image* : utile en déplacement, inutile
  en zoom, et compliqué à tenir à jour pendant l'édition.

**Ce que ça coûte.** Vue de loin, une carte montre des points plutôt que des
symboles nommés ; c'est aussi ce qui la garde lisible. Ces mesures ne valent
pas celles d'un **vrai téléphone** : l'émulation ralentit le processeur, pas la
carte graphique. Le banc s'ouvre sur n'importe quel appareil ; le critère de
bascule vers WebGL reste valable si un téléphone de milieu de gamme réel
descend sous 60 images par seconde.

## 24. Connexion à distance : iroh, HTTP sur QUIC, packs vérifiés

**Contexte.** Un MJ qui héberge depuis chez lui doit être joignable par ses
joueurs sans toucher à sa box : connexion directe quand les NAT et pare-feu le
permettent, relais sinon, et transfert fiable de packs de ressources de
plusieurs gigaoctets.

**Décision.**

- **Transport : iroh** (`crates/jdr-net`, bibliothèque Rust libre, MIT/Apache).
  Chaque nœud est désigné par une clé publique ; les connexions sont en QUIC,
  chiffrées de bout en bout (TLS 1.3 sur les clés des nœuds). iroh fait le
  travail difficile : relais de rattachement, échange d'adresses, percement de
  NAT, UPnP/NAT-PMP/PCP, bascule à chaud du relais vers le chemin direct,
  diagnostic du réseau (UDP disponible, NAT « symétrique »).
- **Relais** : par défaut, les relais publics et gratuits du projet iroh ; au
  choix du MJ, ses propres relais (programme libre `iroh-relay`, sur un petit
  serveur) ; ou aucun. L'adresse du relais du MJ voyage dans le code
  d'invitation : les joueurs n'ont rien à régler. Le relais ne voit que des
  paquets chiffrés.
- **Ce qui passe dans le tunnel : HTTP/1.1, une connexion par flux QUIC.**
  L'hébergeur sert chaque flux entrant avec le routeur complet du serveur
  (politique « serveur exposé ») ; le joueur ouvre une adresse de bouclage
  propre au tunnel (`127.77.0.x`) qui relaie chaque requête, montées de
  protocole (WebSocket) comprises. L'interface, l'API et ses contrôles
  d'accès sont donc exactement ceux d'un serveur sur le réseau : aucune API
  parallèle à sécuriser.
- **Adresse virtuelle par pair** (`fd4a:4452:…`, dérivée de sa clé) : jamais
  locale, si bien que la connexion du MJ sans mot de passe est impossible à
  travers le tunnel ; les limites par adresse s'appliquent à chaque joueur.
- **Adresse de bouclage distincte** de `127.0.0.1` : les cookies d'une partie
  distante ne se mêlent pas à ceux de l'application locale. Le tunnel refuse
  les requêtes adressées à un autre nom que le sien (« DNS rebinding »).
- **Packs** : des dossiers, pas des archives (rien à reconstruire, les
  fichiers se servent tels quels). Empreinte BLAKE3 par fichier dans un
  manifeste ; côté joueur, réception dans `.part`, reprise par `Range` après
  revérification du début, contrôle de taille et d'empreinte avant de
  renommer, six essais avec attente croissante, quatre fichiers en parallèle
  (un flux QUIC chacun), index local pour ne retransférer que ce qui a changé.
  Les chemins venus du serveur sont validés (pas de `..`, pas de noms
  interdits sous Windows) avant toute écriture. Le téléchargement utilise le
  cookie du joueur : le serveur du MJ applique ses droits habituels.

**Mesures** (cette machine, relais de test local, test `debit_gros_pack`) :
1 Gio en 9,8 s en direct (≈ 104 Mio/s), en 21 s par le relais seul
(≈ 49 Mio/s). Par Internet, le débit sera celui de la liaison montante du MJ,
et par un relais public, celui que ce relais accorde.

**Écarté.**

- *Réseau privé virtuel (WireGuard, interface TUN)* : demande des droits
  d'administration et un pilote sur chaque poste.
- *WebRTC* : utilisable par les navigateurs, mais demande signalisation,
  STUN/TURN et une pile lourde ; iroh couvre le cas des applications avec
  moins de pièces.
- *Archive unique par pack* : une coupure ou un fichier modifié obligerait à
  tout retransférer ou à gérer des décalages dans l'archive.
- *`iroh-blobs`* (transfert vérifié par arbre BAO) : plus fin, mais un format
  de stockage de plus ; l'empreinte par fichier et la reprise HTTP suffisent.

**Coût.**

- Les joueurs **par navigateur seul** n'en profitent pas : un navigateur ne
  fait ni UDP ni percement de NAT. Il leur faut le réseau local, un réseau
  privé virtuel, ou un serveur distant (une passerelle web par le relais reste
  possible plus tard).
- Avec les réglages par défaut, la clé publique et les adresses du nœud sont
  publiées sur le service de résolution d'iroh (`iroh.link`) et les relais
  publics voient passer les paquets chiffrés : c'est le prix du « sans
  réglage ». Le MJ peut choisir ses propres relais.
- Une dépendance importante de plus (iroh et sa pile QUIC) dans le binaire.
- Le diagnostic du réseau utilise une API marquée instable d'iroh
  (`unstable-net-report`) : version d'iroh fixée par `Cargo.lock`, à
  revérifier à chaque mise à jour.

## 25. Monde vivant : des personnages d'un autre genre, des effets réversibles, une simulation pure

**Contexte.** La phase 5 fait vivre le monde : PNJ, créatures et boss,
factions et leur politique, liens entre personnages, événements qui changent
le monde, et une simulation qui en propose. Le cahier des charges exige que le
MJ garde la main : rien ne change sans lui, tout se suspend, se valide et
s'annule.

**Décision.**

- **Un PNJ est un personnage** (colonne `characters.kind`), pas une table à
  part : il a la même fiche, les mêmes statistiques, compétences, inventaire
  et portrait que ceux des joueurs, et tous les écrans existants le servent.
  Son rôle (lieu, comportement, répliques, danger) s'ajoute en colonnes. Un
  **modèle** est un personnage marqué `template` dont on tire des copies ; il
  n'est jamais joué, ni membre d'une faction, ni lié à personne.
- **Une relation par paire de factions**, rangée `faction_a < faction_b`
  (contrainte de la base) : symétrique par construction, impossible à
  dédoubler. Elle porte la **vérité** (`standing`), une **façade** facultative
  (`official`) et qui la connaît (`secrecy`, `known_by`). Les liens entre
  personnages sont au contraire **orientés** : Brom peut aimer Mira sans
  retour.
- **Ce que voit un joueur est calculé dans `jdr-core`** (`player_society`,
  `player_chronicle`), à partir de tout le monde et de ses personnages : la
  façade d'une relation publique, la vérité s'il la connaît, les seuls
  membres, liens et éléments d'événement qu'il connaît. Le serveur n'envoie
  que ce résultat ; les emblèmes et portraits d'éléments inconnus lui sont
  refusés.
- **Des effets réversibles.** Un événement porte des effets typés (relation,
  maître d'un lieu, dirigeant, puissance, stabilité, lien). Les appliquer
  note, dans la même transaction, l'état que chacun remplace ; annuler
  rétablit ces états, **seulement si rien n'y a touché depuis** (sinon le
  refus nomme l'effet en cause). Un événement appliqué ne se modifie ni ne se
  supprime : on l'annule d'abord.
- **La simulation est une crate pure** (`crates/jdr-simulation`) : elle lit
  un instantané du monde (`WorldSnapshot`) et rend des propositions
  (`Proposal`), sans rien écrire ni tirer elle-même au sort (la source de
  hasard est fournie, comme pour les dés ; les tests en donnent une
  scriptée). Ses règles sont fixes et lisibles (guerre entre factions
  hostiles et puissantes, usure de la guerre, conquête, paix, crise, coup
  d'État…), chacune avec une chance réglable, plus des événements
  personnalisés du MJ. Une faction n'est concernée que par un événement par
  tour, et pas du tout si un événement la concernant attend déjà une
  décision.
- **Le MJ décide.** Par défaut, une proposition attend sa validation ; il peut
  permettre l'application automatique. Plus de tour automatique tant que trop
  d'événements attendent (`max_pending`). Le serveur regarde toutes les cinq
  minutes si un tour est dû ; un tour vérifie le numéro qu'il a lu, si bien
  qu'un tour à la main et un tour automatique simultanés n'en font qu'un.
- **Export** : tout voyage, chaque élément désigné par sa place ; les effets
  d'un événement appliqué ne sont **pas rejoués** à l'import (l'état exporté
  les contient) mais gardent leur état d'avant : on peut toujours les annuler
  dans la campagne importée.

**Écarté.**

- *Une table pour les PNJ* : il aurait fallu dupliquer fiche, statistiques,
  inventaire, et tous leurs écrans.
- *Une simulation qui écrit directement* : impossible à suspendre ou à
  valider proprement, et à tester sans base.
- *Annuler en rejouant l'inverse sans vérifier* : écraserait les changements
  faits depuis par le MJ.
- *Une intelligence artificielle* : la simulation par règles suffit au cahier
  des charges et reste explicable ; une autre source de propositions pourrait
  produire les mêmes `Proposal` plus tard.

**Ce que ça coûte.**

- Un événement dont une cible a été supprimée garde ses effets dans le JSON
  mais ne peut plus être annulé.
- Les règles de la simulation sont simples : elles font bouger le monde, pas
  le raconter finement ; le récit reste au MJ.
- Pas encore de temps réel : la vue « Le monde » d'un joueur se relit toutes
  les quinze secondes, en attendant la phase 7.

## 26. Moteur de règles : des conditions et des formules en données

**Contexte.** La phase 6 apporte la magie (écoles, sorts), les conditions de
progression des rangs et les états personnalisés. Le cahier des charges veut
un moteur de règles **déclaratif, versionné, validé, sans code arbitraire**,
et une interface simple pour un MJ qui n'est pas développeur.

**Décision.**

- **Une crate pure, `crates/jdr-rules`**, sans entrée/sortie ni hasard, qui
  connaît deux formes de règle, génériques en `R` (ce que la règle désigne) :
  - une **condition** : un arbre de tests (rang d'une statistique au moins
    tel rang, valeur interne, compétence ou école pratiquée et sa maîtrise,
    niveau, expérience, objet possédé ou équipé, état présent ou absent),
    combinés par « toutes », « au moins une » et « non » ; au plus 30 tests
    et 5 niveaux de groupes ;
  - une **formule** de jet : des dés et des valeurs du personnage
    (`2d6 + [Force] / 10 + 2 * [niveau]`, `[maîtrise]`, `[magie]` pour la
    statistique de l'école du sort), sans boucle, sans variable, sans appel :
    son évaluation est toujours finie. Elle se résout en un lancer ordinaire
    (`2d6+9`) que le moteur de dés tire, et dont l'historique garde le détail.
- **Pas de langage à apprendre.** Une condition n'est jamais tapée : l'éditeur
  la compose ligne par ligne avec des listes (quoi, laquelle, quel rang au
  moins, « inverser »), « toutes » ou « au moins une », et la redit en
  français (« Intelligence : Expert ou mieux et n'est pas Empoisonné »). Une
  condition plus élaborée (groupes imbriqués, venue d'un import) est montrée
  en français et se remplace. Seule la formule se tape, vérifiée à chaque
  frappe par le même code que le serveur, qui dit ce qu'il a compris.
- **Des identifiants, pas des noms.** Une règle désigne les choses par leur
  identifiant : renommer une statistique ne casse rien. Une chose supprimée
  depuis rend le test qui la désigne impossible à remplir, et la description
  le signale (« (supprimé) »). Le serveur vérifie à l'enregistrement que tout
  ce qu'une règle désigne existe, chaque rang dans la bonne échelle.
- **Versionné.** Une règle est gardée en JSON dans une enveloppe
  `{"version": 1, "rule": …}` ; une version plus récente que le programme est
  refusée avec un message clair au lieu d'être mal lue.
- **Qui peut quoi.** Un joueur ne lance que les sorts qu'il connaît, dont il
  remplit les conditions d'accès de l'école, la maîtrise demandée et les
  conditions du sort ; le serveur le vérifie (sinon 409 avec les raisons). Le
  MJ peut tout lancer. Avec le système hybride, le joueur ne voit pas le
  lancer résolu (il contient des valeurs internes) : ni sur sa fiche, ni dans
  les lancers de la table, où il ne lit que la formule écrite et le total
  (colonne `dice_rolls.shown_expression`).
- **Valeur interne et rangs.** Un effet qui ne donne que des rangs (« −2
  rangs ») déplace aussi la valeur interne, de l'écart entre la valeur du rang
  d'origine et celle du rang atteint ; un effet qui donne une valeur l'impose.
  Sans cela, un poison « −2 rangs » ne changerait rien aux formules du système
  hybride.
- **Les états** (empoisonné, béni…) ajoutent leurs effets aux statistiques,
  comme un objet équipé, et les conditions peuvent en tenir compte.
- **Export** : conditions et formules voyagent avec des places au lieu
  d'identifiants (§ « Références par place » du format) ; un test qui
  désigne une chose supprimée depuis est retiré à l'export.

**Écarté.**

- *Un langage de script (Lua, Rhai, WebAssembly)* : exécuter le code d'un
  fichier importé ou d'un MJ, c'est ouvrir le serveur ; et un MJ non
  développeur ne l'écrirait pas.
- *Des conditions en texte libre analysées* : fragiles au renommage, et une
  faute de frappe passerait pour une règle.
- *Évaluer les règles dans l'interface seule* : le serveur fait foi ; le même
  code, compilé des deux côtés, sert aux deux.

**Ce que ça coûte.**

- Le moteur ne fait que ce qu'il sait : pas d'effet calculé automatiquement
  (dégâts appliqués, durée décomptée) ; le MJ arbitre, le moteur dit qui peut
  et lance les dés.
- Retirer à l'export un test qui désigne une chose supprimée peut rendre la
  condition plus facile dans la campagne importée.

## 27. Temps réel : des avis, pas des données

**Décision.** Chaque campagne a un canal WebSocket
(`/api/campaigns/{id}/live` pour le MJ, `/api/player/campaigns/{id}/live` pour
un joueur accepté). Le serveur n'y envoie que des **avis** : « telle partie de
la campagne a changé » (`characters`, `maps`, `journal`, `rolls`…). Chaque
écran relit alors ce qu'il affiche par les routes habituelles de l'API.

- **Rien à oublier.** Les avis naissent d'un intergiciel placé devant toute
  l'API : toute écriture réussie (`POST`, `PUT`, `PATCH`, `DELETE`, réponse
  2xx) sur `/api/campaigns/{id}/…` ou `/api/player/campaigns/{id}/…` est
  annoncée, la partie étant le segment qui suit l'identifiant. Une route
  ajoutée plus tard est diffusée sans y penser. Seuls les changements faits
  hors d'une requête sur la campagne sont annoncés à la main : demande pour
  rejoindre (`members`), tour de simulation automatique (`simulation`).
  Lancer un sort annonce aussi `rolls`.
- **Rien de secret sur le canal.** Un avis ne porte aucune donnée ; ce que
  chacun relit passe par l'API, qui applique ses droits (brouillard, fiches
  cachées, lancers secrets, valeurs internes). Le canal ne peut donc pas faire
  fuiter ce que l'API cache, et il n'y a pas une seconde logique de droits à
  tenir à jour.
- **Les droits tiennent dans la durée.** Vérifiés à l'ouverture (session et
  appartenance, comme pour l'API), ils sont revérifiés toutes les 30 secondes
  et dès qu'un avis `members`, `campaign` ou `leave` passe : un joueur exclu
  reçoit `Closed` avec la raison et perd le canal aussitôt. Le canal passe par
  la même garde d'origine que l'API, ce qui protège du détournement de
  WebSocket par une page tierce.
- **Reprise sans journal.** À l'ouverture comme à la reconnexion, le serveur
  envoie `Hello` et l'interface relit tout : rien de ce qui a changé pendant
  la coupure n'est perdu, sans journal d'événements numéroté à tenir. Une
  interface trop lente qui a manqué des avis reçoit aussi `Hello`.
- **Côté interface.** La page de campagne ouvre le canal ; chaque écran
  déclare les parties qu'il affiche (`refresh_on`). Canal ouvert, il se relit
  sur avis, plus une relecture de sécurité par minute ; canal coupé, il revient
  à une relecture toutes les cinq secondes, et l'interface retente la
  connexion (1 s, puis le double à chaque échec, 30 s au plus).
- **Présence.** Le serveur compte les canaux ouverts par personne (plusieurs
  onglets comptent pour une) ; le MJ voit « En ligne » à côté des joueurs
  connectés.
- **Notifications.** Le MJ envoie un message court à toute la table ou à un
  joueur (table `notifications`) : il arrive tout de suite par le canal, chez
  le destinataire seulement, et reste lisible ensuite.

**Pourquoi pas des événements chargés de données**, avec un journal numéroté
où le client demande ce qu'il a manqué (piste d'origine, §34) ? Il aurait fallu,
pour chaque type de changement, une version des données par lecteur (MJ,
joueur propriétaire, autre joueur), c'est-à-dire réécrire les règles de
visibilité de toute l'API, et tenir un journal. Relire par l'API coûte une
requête par écran concerné, ce qui est négligeable à l'échelle d'une table de
jeu. *Mesuré* (navigateur, serveur local) : le lancer d'un joueur apparaît
chez le MJ environ 15 ms après le clic, au lieu de 5 s au pire ; un écran au
repos n'envoie plus aucune requête.

**Fiches modifiées à plusieurs.** Le MJ et le joueur peuvent ouvrir la même
fiche en même temps. Le formulaire envoie, avec la saisie, la version sur
laquelle il a commencé (`base`) ; le serveur fait une **fusion à trois** champ
par champ (`CharacterProfile::merged`, `CharacterDraft::merged` dans
`jdr-core`) :

- un champ que la saisie n'a pas touché garde la valeur enregistrée ;
- un champ changé d'un seul côté prend la nouvelle valeur ;
- un champ changé des deux côtés, différemment, est un **conflit** : rien
  n'est enregistré, la réponse 409 nomme les champs, et l'auteur choisit
  « Garder ma version » ou « Prendre la sienne ». Dans les deux cas, ses
  autres changements sont gardés (`resolved`).

Lecture, fusion et écriture se font dans une transaction `BEGIN IMMEDIATE` :
deux enregistrements simultanés ne peuvent pas partir de la même version.
Un formulaire auquel on n'a pas touché suit la version enregistrée ; une
saisie en cours est gardée, avec un avis « quelqu'un a modifié cette fiche ».
Sans `base` (anciens clients, scripts), la saisie remplace la fiche comme
avant. La comparaison porte sur les valeurs, pas sur une date de
modification : changer l'inventaire ou les compétences d'un personnage ne
crée pas de faux conflit sur sa fiche.

**Ce que ça coûte.**

- La fusion porte sur la fiche (identité, progression, état, notes du MJ).
  Statistiques, compétences, inventaire, magie et états s'enregistrent par
  leurs propres formulaires : le dernier qui enregistre l'emporte, l'autre
  voit le résultat aussitôt.
- Le canal passe par le tunnel iroh (vérifié par un test : joueur à distance
  par le relais, avis reçu dès la publication du MJ) et en HTTPS (`wss://`) ;
  pas encore essayé entre deux réseaux domestiques réels.

## 28. PostgreSQL : un seul code, deux moteurs

**Décision.**

- `jdr-db` parle aux deux moteurs par le pilote commun de sqlx (`Any`) : le
  même programme ouvre un fichier SQLite (usage local, par défaut) ou une base
  PostgreSQL (`jdr-server --database-url postgres://…`, ou la variable
  `JDR_DATABASE_URL`), sans recompilation.
- Les requêtes restent écrites avec les paramètres de SQLite (`?`, `?2`) ;
  avant l'envoi, `sql::numbered` les réécrit en `$1`, `$2`… — la seule forme
  que PostgreSQL connaisse, et que SQLite comprend aussi. Les deux moteurs
  reçoivent donc le même texte, et toute la suite de tests sous SQLite vérifie
  la réécriture. La réécriture laisse de côté chaînes, identifiants entre
  guillemets et commentaires ; le résultat est gardé en mémoire.
- Le SQL est écrit dans le dialecte commun : `IS [NOT] DISTINCT FROM` au lieu
  de `IS ?`, `TRUE`/`FALSE`, `CASE` au lieu du `MIN(a, b)` de SQLite,
  `ROW_NUMBER()` au lieu des colonnes libres d'un `GROUP BY`, liste des actions
  connues en `IN (…)` au lieu de `json_each`.
- Schéma PostgreSQL à part (`migrations-postgres/`), traduit du schéma SQLite :
  vrais `BOOLEAN`, `BIGINT`, `BYTEA`, clés étrangères `DEFERRABLE`. Le premier
  fichier porte le numéro 0018 et équivaut aux 18 migrations SQLite ; les
  suivantes iront par paires.
- Les booléens se lisent par `Flag`, qui accepte un entier 0/1 (SQLite) ou un
  booléen (PostgreSQL).
- Une **sauvegarde reste un fichier SQLite**, quel que soit le moteur. Sous
  PostgreSQL, elle recopie chaque table dans un fichier neuf, depuis un
  instantané cohérent (`REPEATABLE READ`) ; la restauration vide les tables
  (`TRUNCATE`) et recopie la sauvegarde dans une seule transaction, clés
  étrangères vérifiées à la fin. Conséquence voulue : une sauvegarde d'une
  installation locale se restaure sur un serveur PostgreSQL, et inversement.
- Les tests tournent sur PostgreSQL quand `JDR_TEST_POSTGRES_URL` désigne une
  base jetable : chaque base de test y devient un schéma neuf. Toute la suite
  de `jdr-db` et de `jdr-server` passe sur les deux moteurs.

**Pourquoi.**

- Le cahier des charges demande SQLite en local et PostgreSQL sur un serveur,
  pour le même logiciel. Un choix à l'exécution évite deux versions du
  serveur.
- Deux mises en œuvre (piste de la décision 4) auraient doublé les 12 000
  lignes de `jdr-db`, et chaque correction aurait dû être faite deux fois.
- Les défauts reprochés au pilote commun sont restés limités : les données de
  JDR Tool n'emploient que du texte, des entiers, des réels, des booléens et
  des octets, que les deux moteurs connaissent.

**Écarté.**

- *Réécrire les `?` dans le code source* : plusieurs conditions sont des
  fragments réutilisés dans des requêtes différentes (`approved_player!()`),
  où leur numéro change ; la réécriture au dernier moment voit la requête
  entière, comme SQLite.
- *Un programme compilé pour un seul moteur* (option de compilation) : deux
  binaires à publier, et les sauvegardes n'auraient pas pu passer de l'un à
  l'autre.
- *`pg_dump` pour les sauvegardes sous PostgreSQL* : outil externe à
  installer, format illisible par une installation locale.

**Ce que ça coûte.**

- Une requête qui n'existe que dans un moteur n'est détectée que par les tests
  sur ce moteur : les tests sous PostgreSQL demandent un serveur PostgreSQL,
  absent de l'intégration continue pour l'instant.
- Sous PostgreSQL, l'ordre alphabétique suit la collation de la base (en
  général la langue du système : les accents sont bien rangés) ; sous SQLite,
  l'ordre des octets. Les tests passent avec une base en français.
- Une lecture suivie d'une écriture n'est protégée que là où le code le
  demande (`begin_write`, `FOR UPDATE`) : la fusion des fiches l'est ;
  ailleurs, sous PostgreSQL, le dernier qui écrit l'emporte, comme sous SQLite.
- Les sauvegardes d'une grosse base PostgreSQL passent ligne par ligne : plus
  lentes qu'un `VACUUM INTO`, sans importance aux tailles d'une campagne.

## 29. HTTPS intégré au serveur

**Décision.**

- `jdr-server` sert lui-même en HTTPS (rustls, par `axum-server`), sans
  relais devant lui. Deux sources de certificat :
  - **automatique** (`--acme-domain`) : le serveur obtient un certificat
    Let's Encrypt par le protocole ACME (`rustls-acme`), le garde dans le
    dossier `acme` du dossier de données (lisible par son seul compte) et le
    renouvelle avant l'expiration ;
  - **fourni** (`--tls-cert`, `--tls-key`, fichiers PEM) : surveillé toutes
    les dix minutes, rechargé sans redémarrer quand le certificat **et** la
    clé ont été remplacés ; un couple qui ne va pas ensemble laisse l'ancien
    en service. Le journal avertit deux semaines avant l'expiration.
- Validation ACME `tls-alpn-01` : l'autorité se connecte au port 443 et la
  réponse passe dans la poignée de main TLS. Un seul port à ouvrir.
- En HTTPS, chaque cookie posé reçoit `Secure` et chaque réponse
  `Strict-Transport-Security: max-age=31536000`, par une couche ajoutée au
  seul serveur HTTPS : les écoutes en clair (partage sur le réseau local,
  tunnel iroh, déjà chiffré) ne changent pas.
- `--http-redirect` ouvre une écoute HTTP qui renvoie (308) vers la même
  adresse en HTTPS. Le nom de destination doit être un simple nom d'hôte ;
  avec un certificat automatique, un nom étranger au certificat est remplacé
  par le premier domaine.
- Seul HTTP/1.1 est annoncé (ALPN) : le canal temps réel (WebSocket) n'a pas à
  passer par HTTP/2.
- Fournisseur cryptographique *ring*, déjà employé par iroh.
- Le serveur s'arrête proprement sur `SIGTERM` (systemd, Docker) comme sur
  Ctrl+C : sauvegarde de fermeture comprise.

**Pourquoi.** Le cahier des charges prévoit l'installation sur un VPS ou un
serveur personnel, et la protection des données : par Internet, les cookies
de session et les notes du MJ ne doivent pas circuler en clair. Un relais
(nginx, Caddy) le fait aussi, mais c'est un logiciel de plus à installer, à
régler et à tenir à jour ; intégré, un serveur se monte avec un programme et
un fichier de réglages ([INSTALLATION_SERVEUR.md](INSTALLATION_SERVEUR.md)).

**Écarté.**

- *Validation `http-01`* (port 80) : un second port obligatoire.
  *`dns-01`* : demande l'accès à l'API du fournisseur DNS, propre à chacun.
- *Certificat auto-signé créé par le serveur* : chaque joueur verrait une
  alerte de sécurité, qu'on apprend vite à ignorer.
- *aws-lc-rs* : fournisseur par défaut de rustls, avec échange de clés
  post-quantique, mais il demande CMake et NASM pour compiler sur chaque
  plateforme, Android compris.
- *HTTP/2* : gain faible pour quelques joueurs ; le WebSocket sur HTTP/2
  demande un réglage particulier (`CONNECT` étendu) que les navigateurs ne
  trouvent pas toujours.

**Ce que ça coûte.**

- rustls 0.23.48 déclare *ring* déprécié, faute d'échange de clés
  post-quantique : TLS 1.3 avec X25519 reste sûr aujourd'hui ; à revoir
  quand un fournisseur en Rust pur le proposera.
- HSTS engage le navigateur pour un an : revenir à HTTP sur le même nom de
  domaine n'est plus possible pour les joueurs déjà venus.
- Écouter sur le port 443 demande, sous Linux, le droit
  `CAP_NET_BIND_SERVICE` (donné par le service systemd du guide).

## 30. Packs de contenu : fusion par nom

**Décision.**

- Un pack de contenu ([PACK_FORMAT.md](PACK_FORMAT.md)) reprend les
  structures de l'export d'une campagne (règles et personnages désignés par
  leur place), précédées d'un **manifeste** : identifiant stable, nom,
  version, auteur, licence. Le format a son propre nom (`jdr-tool/pack`) et
  sa propre version.
- La bibliothèque est dans la base (table `content_packs`), avec le fichier
  tel qu'il a été reçu : elle suit les sauvegardes et fonctionne de la même
  façon sous SQLite et PostgreSQL.
- Ajouter un pack à une campagne **fusionne par nom** : ce que la campagne a
  déjà est gardé tel quel, le reste est créé ; un nom pris par un élément de
  forme différente donne « Nom (Pack) ». Les éléments ajoutés copient le
  pack : aucun lien ne reste, retirer le pack ne retire rien.
- L'import d'une campagne entière passe par la même fusion, dans une
  campagne vide : un seul code pour recréer des règles à partir d'un fichier.
- Un pack fait depuis une campagne en reprend **toutes** les règles, et les
  personnages non joueurs choisis, sans leur lieu.

**Pourquoi.** Le cahier des charges demande des « bases techniques » pour
partager modules, bestiaires et systèmes de règles, et pour une future
boutique d'extensions, sans la développer. Le manifeste (identifiant stable,
version, licence) est ce qu'une boutique devra lister et mettre à jour. La
fusion par nom est ce qu'attend un MJ qui ajoute un bestiaire : ne pas
dupliquer sa « Force », ne rien casser de ce qu'il a réglé.

**Écarté.**

- *Lier la campagne au pack* (mises à jour propagées) : une modification du
  MJ dans sa campagne serait écrasée, ou bloquerait la mise à jour ; c'est un
  gestionnaire de versions, pas une base technique.
- *Choisir élément par élément ce qu'on ajoute* : utile plus tard ; le
  rapport (ajouté, gardé, renommé) le permettra sans changer le format.
- *Packs d'univers (lieux, cartes, factions)* : leurs références croisées
  (lieux parents, jetons de carte, membres de factions) demandent une fusion
  bien plus délicate ; l'export de campagne couvre déjà le partage d'un monde
  entier. Une version suivante du format pourra les ajouter.
- *Extensions de code* (scripts) : aucune exécution de code venu d'un
  fichier, par sécurité.

**Ce que ça coûte.**

- Deux éléments de même nom et de même forme sont considérés comme le même :
  une « Épée » du pack aux effets différents de celle de la campagne n'est
  pas ajoutée (elle figure dans « gardé » du rapport).
- Un pack fait d'une campagne reprend toutes ses règles, même celles que ses
  personnages n'utilisent pas.

## 31. Interface : plus légère, compressée, servie avec soin

**Décision.**

- Le serveur compresse les fichiers de l'interface (page, scripts,
  WebAssembly, styles) une seule fois, en arrière-plan dès le démarrage, et
  garde les versions compressées en mémoire : Brotli (qualité 9) pour les
  navigateurs qui l'annoncent, c'est-à-dire en HTTPS, gzip pour les autres
  (en HTTP sur le réseau local, les navigateurs n'annoncent pas Brotli).
  Tant qu'une version n'est pas prête, le fichier part tel quel.
- Chaque version a son propre `ETag` (suffixe `-br`, `-gz`) et la réponse
  porte `Vary: accept-encoding` : un cache ne les confond pas.
- Les fichiers de moins de 1 Kio, et une version compressée qui ne serait pas
  plus petite, ne sont pas compressés.
- Le WebAssembly reste compilé pour la vitesse (profil `release`, puis
  `wasm-opt -Oz`).

**Mesures** (décembre 2026). Le fichier WebAssembly pèse 12,3 Mo ; il part en
2,4 Mo avec Brotli et 3,5 Mo avec gzip. Compilé pour la taille
(`opt-level = "s"`, édition de liens complète), il tombait à 7,1 Mo, mais les
cartes passaient de 52–58 à 37–54 images par seconde sur le banc
`/banc/cartes` en émulation de téléphone (processeur ralenti quatre fois) :
la fluidité des cartes est une exigence du cahier des charges, le gain de
taille ne la vaut pas une fois le fichier compressé. L'édition de liens
complète seule ne retirait que 0,5 Mo, pour un effet sur la vitesse que le
banc ne permettait pas de trancher : écartée.

**Pourquoi.** Chaque joueur télécharge l'interface, parfois par le relais de
la connexion à distance ; c'est le plus gros transfert de l'application, et
il se compresse d'un facteur cinq. Compresser d'avance plutôt qu'à chaque
requête : compresser plusieurs mégaoctets au niveau de Brotli retenu coûte
cher en calcul, et le fichier ne change qu'avec une nouvelle version du
programme.

**Écarté.**

- *Compression à la volée par requête* (couche `tower-http`) : le calcul
  serait refait pour chaque joueur, ou à un niveau de compression bien
  moindre.
- *Fichiers compressés produits à la compilation* : il faudrait un outil de
  plus dans la chaîne de Trunk, pour quelques secondes gagnées au démarrage.

## 32. Raretés, qualités et charges : des exemplaires calculés

**Décision.** Les raretés sont des lignes de la campagne (`item_rarities`),
ordonnées, avec un multiplicateur des bonus et un autre de la valeur. Un objet
a une rareté de base et peut exister à d'autres (`item_variants`) : le nom, la
valeur et les effets d'une variante se calculent à partir de l'objet, sauf ce
que le MJ fixe. Une qualité (`item_qualities`) appartient à un exemplaire, pas
à un objet. Une entrée d'inventaire désigne donc un objet, une rareté
facultative, une qualité facultative et des charges dépensées ;
`ItemDefinition::at` en tire l'objet tel qu'il est. L'idée des variantes
déduites d'un objet et celle d'un prix séparé de la puissance viennent de
RemKiller.

**Pourquoi.**

- *Des variantes calculées, pas recopiées* : six fiches « Dague » seraient six
  fiches à corriger. Ici, changer la dague change toutes ses versions, et une
  version corrigée à la main ne garde que ce qui la distingue.
- *Deux multiplicateurs* : un objet légendaire vaut bien plus que trois fois
  son prix sans être trois fois trop puissant pour les rangs d'une fiche.
- *Un seul arrondi, à la fin* : rareté et qualité se multiplient en fractions
  exactes ; arrondir à chaque étape ferait dépendre le résultat de l'ordre.
- *Les malus ne grandissent pas* : une armure légendaire ne doit pas gêner
  trois fois plus. Un défaut propre à un exemplaire est une qualité.
- *Le compte des charges dépensées, pas celui du reste* : élever le maximum
  d'un objet profite à tous ses exemplaires, sans rien recalculer.
- *Scinder la pile* : trois baguettes neuves tiennent en une ligne ; la ligne
  de celle qui a servi garde son identifiant, donc son emplacement et sa note.

**Écarté.**

- *Un objet du catalogue par variante* : catalogue multiplié, corrections à
  répéter, exemplaires qu'il faudrait migrer d'une fiche à l'autre.
- *Des qualités rangées parmi les raretés* : « maudit » n'est ni plus ni moins
  rare, et une dague commune peut l'être.
- *Monter la version du format d'export* : la 1.0.0 refuserait les nouveaux
  fichiers. Elle ignore les champs qu'elle ne connaît pas, et `rarity`, qu'elle
  connaît, est toujours écrite avec celle de même rang.

**Ce que ça coûte.** Six tables. La colonne `rarity` de la 1.0.0 est remplacée
par la migration : une base ouverte par une version plus récente ne revient pas
en arrière, comme pour toute migration ; un test part d'une vraie base de la
1.0.0 et vérifie que rien ne change pour ses objets.

## 33. Monnaies et marchands : des sommes exactes, des affaires entières

**Décision.** Une monnaie est une ligne de la campagne, avec ce que vaut une
pièce dans l'unité de la valeur des objets. Une bourse compte des pièces, par
monnaie. Un PNJ peut tenir un étal : des réglages, un catalogue (ce qu'il peut
proposer) et un stock (ce qu'il a). Les prix ne sont écrits nulle part : les
mêmes fonctions de `jdr-core` (`trade.rs`) les calculent dans l'interface et
dans le serveur. Le réassort tire une rareté selon sa fréquence, puis un objet
de cette rareté ; l'idée, comme celles de l'acompte et de la bourse qui rend la
monnaie, vient de RemKiller.

**Pourquoi.**

- *Des pièces, pas un total* : une table joue avec ses pièces d'or et de
  cuivre. Payer prend ce qu'il faut dans la bourse et rend la monnaie ; un test
  vérifie que la bourse perd exactement le prix, quelles que soient les pièces.
- *La plus petite pièce divise les autres* : c'est la seule condition pour que
  toute somme se paie. Elle est vérifiée à la saisie des monnaies, pas
  découverte au comptoir.
- *Arrondir contre le client, des deux côtés* : le prix monte à la pièce
  supérieure, le rachat descend. Dans l'autre sens, acheter et revendre de
  petits lots fabriquerait de l'argent. Le MJ qui règle un rachat plus cher que
  la vente en est averti, pas empêché.
- *La rareté d'abord, l'objet ensuite* : tirer directement dans le catalogue
  rendrait une rareté d'autant plus fréquente qu'elle y compte d'objets.
  Ajouter dix épées communes ne doit pas rendre les légendaires introuvables.
- *Le prix vu voyage avec la demande* : si le MJ change un prix pendant que le
  joueur clique, le serveur refuse au lieu de faire payer autre chose que ce
  qui était affiché.
- *Tout dans une transaction, fiche et étal réservés d'abord* : deux joueurs
  qui veulent le dernier exemplaire passent l'un après l'autre. Un test lance
  dix achats à la fois d'un objet unique : un seul aboutit, un seul paie.
- *Une réservation est un lot à part* : le réassort n'a qu'à ne pas y toucher,
  et un lot réservé ne se mélange pas aux exemplaires en vente.
- *Les affaires du joueur ne demandent pas de permission* : elles ne portent
  que sur ses personnages et sur les étals que le MJ a ouverts. Un étal fermé
  ou un marchand inconnu répond « n'existe pas », comme partout ailleurs.

**Écarté.**

- *Une caisse par marchand* : un chiffre de plus à tenir pour le MJ, qui
  refuserait des ventes sans intérêt pour le jeu. Le marchand a de quoi payer.
- *Un objet « pièce d'or » dans l'inventaire* : il prendrait une ligne, et le
  change deviendrait une règle d'inventaire.
- *Un taux par paire de monnaies* : trois monnaies, trois taux à garder
  cohérents ; une valeur par pièce dit la même chose sans contradiction
  possible.

**Ce que ça coûte.** Cinq tables et une colonne. Un marchand importé dans la
1.0.0 perd son étal et les personnages leur bourse : elle lit le fichier en
ignorant ces champs.

## 34. Décisions ouvertes

Elles seront tranchées quand le module concerné sera développé, sur la base de
mesures et non d'intuitions.

### Rendu des cartes (phase 4)

Tranché : voir §23.

### Moteur de règles (phase 6)

Tranché : voir §26.

### Synchronisation temps réel (phase 7)

Tranché : voir §27. La piste d'origine (journal d'événements numéroté, le
client qui se reconnecte demande ceux qu'il a manqués) a été écartée.

### Connexion sans redirection de port (phase 7)

Tranché pour les applications : voir §24. Le texte d'origine suit.

**Besoin.** Un MJ qui héberge depuis chez lui ne doit pas avoir à configurer sa
box (redirection de port, pare-feu). Il faut l'équivalent d'un « Hamachi
simplifié », intégré à l'application.

**Contrainte déterminante.** Des joueurs rejoignent par simple navigateur : la
solution doit fonctionner sans rien installer côté joueur, ce qui exclut un
réseau privé virtuel classique (WireGuard, interface réseau virtuelle), qui
demanderait un client et des droits d'administration.

**Pistes.**

| Piste | Principe | Navigateur côté joueur | Remarques |
|---|---|---|---|
| **Relais (tunnel inverse)** | l'application du MJ ouvre une connexion sortante vers un relais ; les joueurs se connectent au relais | oui | simple et fiable ; demande un relais joignable, **auto-hébergeable** (un petit VPS suffit) pour ne dépendre d'aucun service propriétaire |
| **Pair-à-pair avec percée de NAT** (bibliothèque Rust `iroh`, QUIC) | connexion directe entre applications, relais en secours | non | idéal entre applications natives : pas de débit à payer sur le relais |
| **WebRTC** | canaux de données navigateur ↔ application du MJ | oui | pair-à-pair même pour les navigateurs, mais demande signalisation et serveurs STUN/TURN |

**Orientation.** Un relais auto-hébergeable (`jdr-relay`) comme mécanisme de
base, car il couvre tous les cas, joueurs par navigateur compris ; connexion
directe en amélioration quand les deux extrémités sont des applications
natives. Le relais ne voit passer que des flux chiffrés de bout en bout entre
le MJ et ses joueurs.

## 35. Risques techniques identifiés

| Risque | Gravité | Réponse prévue |
|---|---|---|
| Éditeur de cartes : performances sur de très grandes images, surtout sur mobile | moyenne | tuiles et niveaux de détail ; banc de mesure fait (§23) : 60 images par seconde sur PC et en émulation de téléphone ; reste à mesurer sur un vrai téléphone de milieu de gamme |
| Moteur de règles : trop limité, ou au contraire trop complexe pour un MJ non développeur | élevée | commencer par les cas du cahier des charges, éditeur visuel, exemples fournis |
| Synchronisation : conflits et pertes de connexion | élevée | serveur seul habilité, journal d'événements, reprise après reconnexion, tests d'intégration à plusieurs clients |
| Android : comportement de la WebView selon les appareils, cycle de vie de l'application | moyenne | essais sur émulateur en intégration continue, puis sur appareils réels |
| Évolution rapide de Leptos et de Tauri | moyenne | versions figées par `Cargo.lock`, logique hors de l'interface, montées de version dédiées |
| Pièges du moteur réactif de Leptos, invisibles à la compilation : signaux créés sous un `Effect` libérés à sa réexécution suivante ; `>` non entouré d'accolades dans un attribut de `view!`, lu comme la fin de la balise ; signal lu au retour d'une requête alors que l'écran a été quitté (panique, qui arrête toute l'interface en version publiée) | moyenne | signaux des formulaires créés au montage du composant (ou rattachés à lui) ; comparaisons entre accolades ; au retour d'une requête, lectures par `try_with_untracked` / `try_get_untracked` (les écritures sont sans effet sur un signal libéré) ; chaque écran essayé dans le navigateur, en version de débogage pour obtenir l'origine exacte d'une panne |
| Hébergement par le MJ : réseau domestique, pare-feu | moyenne | relais intégré (voir ci-dessus), diagnostics de connexion dans l'application |
| Migrations : perte de données utilisateur | élevée si elle survient | migrations additives, jamais modifiées après publication, toutes appliquées dans une seule transaction ; copie automatique de la base SQLite avant toute mise à jour de son schéma (pas encore sous PostgreSQL) |
| Taille du fichier WebAssembly | faible | `wasm-opt`, mesure à chaque version |
| Conditions d'utilisation des sons générés (ElevenLabs) : fichiers isolés, redistribution | moyenne | sons livrés seulement dans JDR Tool, extraction interdite par la licence (art. 2 et 4) ; à revérifier avant chaque version publiée |
| Lecture automatique du son bloquée par le navigateur | faible | bannière « Ambiance » avec un bouton « Écouter » ; les bruitages manqués sont sans conséquence |
