# Feuille de route

État au **13 décembre 2026** — toutes les phases sont réalisées et vérifiées ;
la version 1.0.0, l'application complète, est [publiée](https://github.com/BlaMacfly/JDR-Tool/releases/tag/v1.0.0).

Légende : ✅ fait et vérifié · 🚧 en cours · ⬜ à faire.
Une case n'est cochée que lorsque la fonctionnalité a été **vérifiée en
conditions réelles**, pas seulement compilée.

## Où en est le projet

La phase 1 a posé les fondations : architecture, base de données, serveur,
interface, application native, chaîne de publication. La phase 2 permet de
**gérer des campagnes et leurs joueurs** : invitation par code, accord du MJ,
séances, personnages et portraits, historique, sauvegardes, export et import,
partage sur le réseau local. La phase 3 donne aux personnages leur **fiche de
jeu** : statistiques qualitatives à rangs personnalisables, compétences avec
maîtrise, inventaire et équipement, journal, dés, et ajoute le son. La phase 4
bâtit l'**univers et ses cartes** : arbre des lieux, éditeur de cartes à
calques, cartes imbriquées, brouillard de guerre, carte vue des joueurs. La
phase 5 fait **vivre le monde** : PNJ et créatures, factions et leur
politique, liens entre personnages, chronique d'événements annulables et
simulation sous le contrôle du MJ. La phase 6 ajoute la **magie et un moteur de
règles** sans code. La phase 7 fait **jouer ensemble en temps réel**, en local,
sur un serveur (PostgreSQL, HTTPS) ou à distance sans redirection de port. La
phase 8 porte l'application sur **Windows, Linux et Android**, avec un éditeur
de cartes utilisable au doigt. La phase 9 **finalise** : packs de contenu,
guides du MJ et du joueur, parcours de bout en bout, audit de sécurité et
interface compressée.

## Phase 0 — Analyse et conception ✅

- ✅ Examen de l'environnement, choix des technologies
  ([TECHNICAL_DECISIONS.md](TECHNICAL_DECISIONS.md))
- ✅ Comparaison Dioxus / Leptos / Tauri
- ✅ Architecture ([ARCHITECTURE.md](ARCHITECTURE.md))
- ✅ Modèle de données et conventions ([DATABASE.md](DATABASE.md))
- ✅ Risques techniques identifiés
- ✅ Plan de développement (ce document)

## Phase 1 — Fondations ✅

- ✅ Workspace Cargo modulaire (`jdr-core`, `jdr-shared`, `jdr-db`,
  `jdr-server`, `apps/frontend`, `apps/native`)
- ✅ Base SQLite avec migrations automatiques
- ✅ Modèle « campagne » : validation partagée interface/serveur
- ✅ API HTTP : campagnes (créer, lister, lire, modifier, supprimer), recherche
  par code d'accès, état du serveur
- ✅ Garde-fous du serveur local (écoute locale, contrôles `Host` et `Origin`)
- ✅ Interface : accueil, espace MJ, fiche de campagne, espace joueur
- ✅ Thème graphique « grimoire nocturne », logo intégré, affichage adapté au
  téléphone
- ✅ Application de bureau (Tauri) avec serveur local embarqué
- ✅ Binaire `jdr-server` autonome (serveur + interface web)
- ✅ Chaîne de publication : intégration continue, installeurs, signature

### Ce qui fonctionne, et comment c'est vérifié

| Fonctionnalité | Vérification |
|---|---|
| Créer, modifier, archiver, supprimer une campagne | tests automatisés (API et base) ; parcours complet rejoué à la main dans le navigateur et dans la fenêtre de l'application Windows |
| Les données survivent à la fermeture | test automatisé : arrêt du serveur, redémarrage sur le même dossier |
| Premier lancement sur une base neuve, y compris deux lancements au même instant | tests automatisés : 300 bases neuves ouvertes à la suite, puis ouvertures simultanées d'une même base neuve |
| Refus des saisies invalides, message par champ | tests automatisés ; constaté dans l'interface |
| Code d'accès : génération, unicité, saisie tolérante (casse, tirets, espaces) | tests automatisés ; constaté dans l'interface |
| Un joueur ne voit que le résumé public d'une campagne | test automatisé : la description du MJ n'apparaît pas dans la réponse |
| Le serveur local refuse les requêtes venues d'ailleurs | tests automatisés (`Host` étranger, `Origin` étranger, texte brut) |
| Affichage sur petit écran | constaté en largeur 375 px : pas de défilement horizontal |
| Application de bureau Windows : démarrage, fenêtre, fermeture propre | fenêtre réelle pilotée par script : accueil, création d'une campagne, retour à la liste ; arrêt avec code 0 et base refermée |
| Installeurs Windows (`.exe`, `.msi`) | chaque version : installation sur une machine vierge, parcours dans la fenêtre, relance, désinstallation (workflow « Vérification d'une version ») |
| Paquets Linux (`.deb`, `.rpm`, AppImage) | chaque version : installation par le gestionnaire de paquets dans six distributions, application lancée dans un affichage virtuel (workflow « Livrables ») |
| APK Android | chaque version : installation sur émulateurs Android 14 et 16, navigation au doigt, saisie au clavier à l'écran, création d'une campagne |
| Serveur autonome `jdr-server` | chaque version, sous Windows et Linux : interface et API servies, données retrouvées après redémarrage |
| Fichiers publiés identiques aux fichiers essayés | chaque version passe par un brouillon : sommes de contrôle et signatures revérifiées sur les fichiers déposés avant de les rendre publics |

44 tests automatisés (`cargo test`).

### Limites connues à la fin de la phase 1

- **Pas de comptes ni de permissions.** L'utilisateur local est le MJ. C'est
  pourquoi le serveur n'écoute que sur la machine locale : **le jeu à plusieurs
  n'est pas encore possible**.
- **L'espace joueur ne fait que vérifier un code d'accès.** Entrer dans une
  partie, choisir un personnage, consulter une fiche : phases 2 et 3.
- **Pas encore de sauvegarde ni d'export depuis l'interface.** La base est un
  fichier unique que l'on peut copier (voir [DATABASE.md](DATABASE.md)).
- **Illustration de campagne** : prévue avec la gestion des fichiers (phase 2).
- **Une seule instance à la fois** est le cas prévu ; lancer deux fois
  l'application ouvre deux fenêtres sur la même base, sans risque pour les
  données mais sans intérêt.
- **PostgreSQL** n'est pas encore pris en charge (fait en phase 7).
- **Interface en français uniquement.**
- **Plateformes** : voir le tableau ci-dessous.

### État par plateforme

| Plateforme | État à la fin de la phase 1 |
|---|---|
| Windows (application) | vérifiée : installeurs essayés sur une machine vierge et sous Windows 11 ; Windows 10 non essayé |
| Navigateur (via `jdr-server`) | vérifié à la main dans un navigateur Chromium ; Firefox et Safari non essayés |
| Linux (application, `jdr-server`) | paquets installés et essayés sous Debian 12 et 13, Ubuntu 24.04 et 26.04, Fedora 45 et Arch Linux, dans des conteneurs avec affichage virtuel ; pas encore sur un vrai bureau |
| Android | préversion, pour un usage seul sur l'appareil : essayée sur émulateurs Android 14 et 16, pas encore sur un appareil réel |

Le détail de ce qui a été essayé à la fin de la phase 1, et de ce qui ne l'a
pas été, est dans [releases/v0.1.0.md](releases/v0.1.0.md) (version préparée et
vérifiée, mais retirée de la publication : la première version publiée sera
l'application complète).

## Phase 2 — Campagnes et utilisateurs ✅

- ✅ Identités : compte MJ (connexion locale ou par mot de passe), identités de
  joueurs, jetons de session
- ✅ Séparation MJ/joueur appliquée par le serveur, avec tests de permissions
- ✅ Ouverture du serveur au réseau une fois l'authentification en place :
  `jdr-server --bind`, et partage sur le réseau local depuis les réglages du MJ
  (seconde écoute, port réglable, choix retenu, adresses du réseau local et des
  réseaux privés virtuels — Hamachi, ZeroTier, Tailscale — proposées aux
  joueurs et utilisées par les liens d'invitation)
- ✅ Rejoindre une campagne par code ou lien d'invitation : demande, accord ou
  refus du MJ, règles d'accès (sur accord, ouverte, fermée), code renouvelable
- ✅ Gestion des joueurs : accepter, refuser, retirer, exclure et lever
  l'exclusion ; visibilité du groupe ; code de reconnexion pour changer
  d'appareil
- ✅ Séances de jeu : prévoir (titre, date), ouvrir, mettre en pause, reprendre,
  terminer ; une seule séance commencée à la fois ; séance en cours et
  prochaine séance affichées aux joueurs
- ✅ Personnages rattachés à une campagne : fiche (nom, concept, présentation,
  notes privées du MJ), portrait, attribution à un joueur accepté, choix libre
  ou modification par les joueurs si le MJ le permet, transfert entre
  campagnes
- ✅ Illustrations : import d'images (PNG, JPEG, WebP, GIF) pour la campagne et
  les portraits, stockées dans la base, servies selon les droits de chacun
- ✅ Historique des modifications importantes : qui a fait quoi et quand, par
  campagne (onglet « Historique ») et pour le serveur (journal des
  sauvegardes et suppressions)
- ✅ Sauvegardes automatiques (au démarrage s'il n'y en a aucune, toutes les
  6 heures en cas de changement, à la fermeture ; 10 gardées) et manuelles ;
  téléchargement ; restauration sans arrêt du serveur, annulable par la
  sauvegarde faite juste avant
- ✅ Export et import d'une campagne : un fichier JSON avec images, format
  documenté et versionné ([EXPORT_FORMAT.md](EXPORT_FORMAT.md))
- ✅ Instance unique de l'application de bureau : un second lancement ramène
  la fenêtre ouverte

## Phase 3 — Personnages ✅

- ✅ Fiche de personnage : identité (prénom, surnom, race, espèce, classe,
  profession, origine, âge, sexe, description physique, histoire),
  progression (niveau, rang général, expérience, titres, réputation), état
  (santé, fatigue, blessures, états physiques et mentaux, effets temporaires,
  malédictions, bénédictions)
- ✅ Statistiques qualitatives : échelles de rangs définies par le MJ (renommer,
  ajouter, supprimer, réordonner, couleurs, icônes, conditions de progression) ;
  13 rangs et 13 statistiques proposés par défaut
- ✅ Statistiques personnalisables, valeur interne facultative (système hybride,
  jamais montrée aux joueurs)
- ✅ Champs modifiables par le joueur, au choix du MJ, champ par champ ; le
  serveur ignore tout le reste
- ✅ Inventaire et équipement : catalogue d'objets de la campagne (neuf
  catégories, rareté, illustration, poids, valeur, propriétés, effets,
  conditions), dons aux personnages ; emplacements personnalisables (huit par
  défaut, capacité de chacun) ; tableau d'inventaire avec glisser-déposer
  (et boutons au clavier ou au doigt), totaux de poids et de valeur ; effets
  de l'équipement sur les rangs des statistiques et capacités conférées,
  calculés sans toucher aux rangs saisis ; le joueur range son inventaire si
  le MJ le permet (jamais d'exemplaire en plus, jamais un objet de quête en
  moins)
- ✅ Compétences et capacités : catalogue de la campagne (compétences, passifs,
  capacités actives, talents, techniques, pouvoirs, aptitudes raciales et de
  classe), maîtrise lue dans une échelle de rangs, valeur interne facultative ;
  les joueurs choisissent celles que le MJ leur ouvre
- ✅ Journal personnel : découvertes, rencontres, objectifs et quêtes (en
  cours, réussite, échec), informations, relations, notes ; notes privées
  (lues par leur seul auteur, pas par le MJ) ou publiques (lues par toute la
  table) ; publications du MJ dans le journal d'un personnage ou de toute la
  table ; filtres par catégorie et par journal, recherche ; le journal suit
  le personnage transféré
- ✅ Lanceur de dés : D2 à D100, combinaisons, modificateurs, conservation du
  meilleur ou du pire, dés explosifs, réussites, avantage et désavantage,
  lancers prédéfinis du MJ, lancers privés ou publics (privés des joueurs au
  choix du MJ), historique de la table, animation (sobre si le système demande
  moins d'animations) ; dés tirés par le serveur
- ✅ Son (ajout au cahier des charges) : effets sonores pour les lancers de
  dés, les nouvelles entrées du journal, les demandes des joueurs (MJ) et le
  début d'une séance (joueurs) ; musique d'ambiance choisie par le MJ, en
  boucle, entendue en même temps par les joueurs acceptés ; page « Réglages »
  propre à chaque appareil (volume général, effets et musique, chaque
  bruitage). Effets générés avec ElevenLabs, fournis dans le dépôt sous la
  licence du programme. *Phase 9* : la banque de huit musiques fournies est
  retirée ; le MJ ajoute ses propres fichiers (MP3, OGG, Opus, WAV, FLAC,
  M4A, WebM ; 50 Mo chacun, 100 musiques et 300 Mo par campagne), les
  renomme, les retire ; les joueurs ne reçoivent que celle qui est diffusée,
  lue par plages (`Range`). Vérifié dans le navigateur côté MJ et côté joueur ; la reprise
  après un blocage de la lecture automatique n'a pas pu être provoquée dans
  le navigateur d'essai
- ✅ Export et import des ajouts de la phase 3 : règles (échelles,
  statistiques, système hybride, compétences, emplacements, objets illustrés,
  lancers prédéfinis), fiche de jeu de chaque personnage (rangs, maîtrises,
  inventaire équipé) et journal (publications du MJ, notes publiques) ; les
  notes privées des joueurs ne quittent jamais le serveur ; un fichier
  antérieur s'importe toujours, avec les règles par défaut

## Phase 4 — Univers et cartes ✅

- ✅ Arbre des lieux à types libres (univers → dimension → … → pièce) :
  types propres à chaque campagne, hiérarchie d'exemple fournie, lieux et
  types réordonnés, lieu déplacé sous un autre, 30 niveaux au plus
- ✅ Fiche de lieu (description, histoire, géographie, population,
  gouvernement, faction dominante, ressources, niveau de danger, PNJ présents,
  événements, image, lieux voisins) ; le MJ choisit si les joueurs connaissent
  le lieu et quelles rubriques ils en lisent. Faction, PNJ et événements y
  sont du texte libre ; la phase 5 y ajoute les vrais liens
- ✅ Éditeur de cartes : import d'image (découpée en tuiles par le
  navigateur, jusqu'à 16 384 pixels), couleur de fond, grille carrée ou
  hexagonale, échelle, règle de mesure ; zones, territoires, forêts,
  montagnes, frontières, routes, rivières, villes, villages, donjons,
  marqueurs, pions de personnages, textes ; sélection, déplacement,
  agrandissement, rotation, aimantation à la grille, annulation et
  rétablissement (des éléments) ; souris, clavier et doigts
- ✅ Calques (afficher, masquer, verrouiller, montrer aux joueurs, renommer,
  réordonner, ajouter)
- ✅ Cartes imbriquées et fil d'Ariane : un élément ouvre la carte d'un lieu
  plus détaillé, chez le MJ comme chez le joueur (seulement vers une carte
  montrée)
- ✅ Brouillard de guerre, par groupe et par joueur : révéler ou masquer par
  rectangle, ellipse, polygone ou tout ; le serveur n'envoie au joueur que ce
  qu'il voit (une tuile ou un élément en bordure peut dépasser, voir
  TECHNICAL_DECISIONS.md §22)
- ✅ Carte vue du joueur : cartes montrées, lieux connus, déplacement, zoom à
  deux doigts, règle, fiche d'un élément, part de la carte découverte
- ✅ Banc de mesure des performances sur de grandes cartes (`/banc/cartes`) :
  8 000 × 8 000 pixels, 2 000 éléments, 60 images par seconde sur PC et en
  émulation de téléphone de milieu de gamme après optimisation
  (TECHNICAL_DECISIONS.md §23). **Pas encore mesuré sur un vrai téléphone**
- ✅ Export et import de l'univers et des cartes (fond, calques, éléments,
  brouillard du groupe ; pas le brouillard propre à chaque joueur)

## Phase 5 — Monde vivant ✅

- ✅ PNJ, marchands, habitants, gardes, nobles, dirigeants, monstres,
  créatures, ennemis et boss : des personnages d'un autre genre (même fiche,
  statistiques, compétences, inventaire, portrait), avec lieu, comportement,
  répliques et niveau de danger ; le MJ choisit lesquels les joueurs
  connaissent. **Modèles** : un personnage dont on tire jusqu'à 20 copies
- ✅ Factions (royaume, empire, guilde, religion, armée, famille noble…) :
  emblème, description, histoire, ressources, objectifs, notes du MJ,
  dirigeant, membres et leur rôle, territoire (un lieu n'a qu'un maître),
  puissance, stabilité
- ✅ Relations entre factions, d'« alliée » à « en guerre » : publiques,
  secrètes (connues de certains personnages) ou connues du MJ seul ; façade
  officielle facultative (« officiellement neutre, secrètement hostile ») ;
  valeur interne facultative
- ✅ Liens entre personnages (amitié, amour, rivalité, dette, loyauté,
  trahison, parenté…), orientés, d'intensité 1 à 5, publics, connus des
  intéressés ou du MJ seul
- ✅ Graphe interactif des relations, entre factions ou entre personnages ;
  un clic ouvre la relation ou le lien
- ✅ Chronique : événements (guerre, conquête, traité, coup d'État,
  assassinat, crise…) avec date dans le monde, récit, éléments concernés et
  **effets** sur le monde (relation, maître d'un lieu, dirigeant, puissance,
  stabilité, lien) ; appliquer, garder pour le récit, rejeter, **annuler**
  (rétablit l'état d'avant si rien n'y a touché depuis)
- ✅ Simulation du monde par règles (crate pure `jdr-simulation`) : en
  service ou non, suspendue, intervalle entre deux tours, nombre
  d'événements par tour, plafond des événements en attente, chance de chaque
  règle, événements personnalisés ; propositions validées par le MJ ou
  appliquées d'elles-mêmes, à son choix ; tour joué à la demande
- ✅ Vue « Le monde » des joueurs : factions, personnages connus et
  chronique publique, limités à ce qu'ils savent (calculé par le serveur) ;
  la fiche d'un lieu montre au MJ son maître, les personnages présents et les
  événements liés
- ✅ Export et import du monde vivant (rôles, factions et emblèmes,
  relations, liens, chronique avec de quoi annuler, réglages de la
  simulation)

*Vérifié* : tests automatisés (cœur, moteur de simulation, base, API de bout
en bout dont ce que voit un joueur, images comprises, et l'aller-retour par
l'export) ; dans le navigateur : création d'un événement à deux effets, son
application, son annulation et sa réapplication, mise en service de la
simulation et tour joué, vue « Le monde » d'une joueuse, liens sur la fiche
d'un lieu. *Pas encore* : des parties longues avec la simulation automatique
en marche sur plusieurs jours.

## Phase 6 — Magie et règles ✅

- ✅ Moteur de règles déclaratif (crate pure `jdr-rules`) : conditions
  (rang d'une statistique, valeur interne, compétence ou école et sa
  maîtrise, niveau, expérience, objet possédé ou équipé, état présent ou
  absent ; « toutes », « au moins une », « non ») et formules de jet
  (`2d6 + [Intelligence] / 10 + 2 * [niveau]`, `[maîtrise]`, `[magie]`),
  versionnées, vérifiées, sans exécution de code (voir
  [TECHNICAL_DECISIONS.md](TECHNICAL_DECISIONS.md#26-moteur-de-règles--des-conditions-et-des-formules-en-données))
- ✅ Éditeur de règles sans langage à apprendre : une condition se compose
  ligne par ligne avec des listes et se relit en français ; la formule se
  vérifie à chaque frappe
- ✅ Écoles de magie : nom, famille, illustration, description, origine,
  règles, conditions d'accès (vérifiées ou laissées au MJ), échelle de
  maîtrise, statistique dont dépend la magie (ou aucune) ; les 17 écoles du
  cahier des charges proposées à la création d'une campagne
- ✅ Sorts : icône, description, école, rang requis, coût, portée, durée,
  temps d'incantation, effet, jet, conditions, restrictions
- ✅ Le joueur ne lance que les sorts auxquels il a accès (connu, accès à
  l'école, maîtrise, conditions), vérifié par le serveur ; il voit pourquoi
  un sort lui est fermé ; le lancer s'inscrit dans l'historique des dés
- ✅ Conditions de progression des rangs : la fiche dit au MJ qui « peut
  progresser » et ce qui manque
- ✅ États personnalisés (altération, bénédiction, malédiction…) : icône,
  couleur, durée, effets sur les statistiques ; posés sur les personnages,
  montrés aux joueurs
- ✅ Export et import de la magie, des états et des conditions

*Vérifié* : tests automatisés (moteur de règles, base, export et import, API
de bout en bout, dont le lancer masqué du système hybride) et essai dans le
navigateur sur la campagne de démonstration : écoles de départ, accès à
l'école Feu (« Intelligence : Confirmé ou mieux ou niveau 3 ou plus »),
sort avec formule vérifiée à la frappe, état « Empoisonné » (−2 rangs
d'Intelligence), magie et états d'une fiche, lancer côté MJ (2d6+31 puis
2d6+21 une fois empoisonnée) et côté joueur, condition d'un rang. L'essai a
corrigé quatre défauts : un plantage à l'enregistrement quand le menu d'ajout
disparaissait, l'enregistrement de la magie qui effaçait des états pas encore
enregistrés, un effet en rangs sans effet sur la valeur interne, et le lancer
d'un sort qui montrait au joueur le lancer résolu (donc ses valeurs
internes).

## Phase 7 — Multijoueur ✅

- ✅ **Synchronisation temps réel par WebSocket** : toute écriture réussie
  sur une campagne est annoncée à la table ; chaque écran relit ce qui le
  concerne par l'API, avec les droits de chacun ; droits revérifiés en continu
  (un joueur exclu perd le canal aussitôt) ; présence « En ligne » côté MJ
  (voir [TECHNICAL_DECISIONS.md](TECHNICAL_DECISIONS.md#27-temps-réel--des-avis-pas-des-données)).
- ✅ **Reconnexion automatique et reprise** : nouvel essai après 1 s, puis le
  double à chaque échec (30 s au plus) ; tout est relu à la reconnexion ; canal
  coupé, les écrans se relisent toutes les cinq secondes.
- ✅ **Notifications** : message du MJ à toute la table ou à un joueur, en
  bulle chez les joueurs connectés (avec un son), puis dans « Messages du MJ ».
  *Vérifié* : tests automatisés avec un vrai client WebSocket (avis reçus par
  toute la table, écritures refusées et lectures non annoncées, autre campagne
  silencieuse, notification privée invisible des autres, refus sans session,
  avant acceptation ou sur la route du MJ, exclusion en direct, présence) ;
  navigateur, MJ et joueur ouverts ensemble : message reçu en moins d'une
  seconde, lancer du joueur affiché chez le MJ environ 15 ms après le clic,
  aucune requête d'un écran au repos, reprise après arrêt et redémarrage du
  serveur. *Pas encore* : à travers le tunnel iroh entre deux réseaux.
- ✅ **Fiche modifiée à plusieurs** : fusion champ par champ de ce que le MJ
  et le joueur changent en même temps ; un même champ changé des deux côtés
  est signalé, rien n'est écrasé, l'auteur choisit sa version ou l'autre.
  *Vérifié* : tests (fusion, conflit nommé, notes du MJ, choix de chaque
  côté, API MJ et joueur) ; navigateur, MJ et joueur sur la fiche d'Elara :
  niveau changé par le MJ et santé par le joueur gardés tous deux, conflit
  sur la santé signalé des deux côtés puis tranché, formulaire non modifié
  mis à jour tout seul.
- ✅ **PostgreSQL** : le même serveur ouvre un fichier SQLite (par défaut) ou
  une base PostgreSQL (`--database-url`, `JDR_DATABASE_URL`), schéma créé et
  mis à jour au démarrage ; sauvegardes en fichiers SQLite quel que soit le
  moteur, restaurables de l'un à l'autre (une installation locale passe ainsi
  sur un serveur). *Vérifié* : toute la suite de `jdr-db` et de `jdr-server`
  passe sur SQLite et sur PostgreSQL 18.4 (base en français) ; serveur lancé
  sur PostgreSQL et essayé dans le navigateur : campagne, personnage, lancer,
  journal, carte, historique, sauvegarde lue depuis l'extérieur, restauration
  après suppression de la campagne (0,6 s, MJ resté connecté). *Pas encore* :
  sur un vrai serveur distant ; tests PostgreSQL dans l'intégration continue.
- ✅ **Sauvegarde avant mise à jour** (promise en phase 2, faite ici) : quand
  une nouvelle version va mettre à jour le schéma d'une base SQLite, la base
  est d'abord copiée parmi les sauvegardes (« Avant mise à jour »), inscrite à
  l'historique ; si la copie échoue, rien n'est modifié. *Vérifié* : tests
  (base laissée par la version précédente copiée avec son contenu et son
  schéma d'origine, copie acceptée comme sauvegarde, plus de copie une fois à
  jour, fichier étranger ignoré ; démarrage réel du serveur : sauvegarde
  listée, historique). *Pas encore* : sous PostgreSQL.
- ✅ **HTTPS intégré** pour un serveur distant : certificat Let's Encrypt
  obtenu et renouvelé automatiquement (`--acme-domain`), ou certificat fourni
  rechargé quand il change (`--tls-cert`) ; cookies `Secure`, HSTS,
  redirection depuis HTTP ; arrêt propre sur `SIGTERM` ; guide d'installation
  sur un VPS ([INSTALLATION_SERVEUR.md](INSTALLATION_SERVEUR.md) : service
  systemd, PostgreSQL au choix, reprise d'une installation locale).
  *Vérifié* : vraies connexions TLS (page, API, cookies, canal temps réel en
  `wss://`, refus d'un certificat d'une autre autorité, refus du HTTP en clair
  sur le port HTTPS), redirection et nom d'hôte piégé, certificats refusés au
  démarrage (clé d'un autre certificat, fichier absent ou inversé), rechargement
  d'un certificat renouvelé ; certificat automatique essayé avec Pebble
  (serveur ACME d'essai de Let's Encrypt) : compte créé, domaine validé par
  `tls-alpn-01`, certificat obtenu en 2 s et servi (chaîne vérifiée, TLS 1.3),
  repris du dossier `acme` au redémarrage sans nouvelle demande, échec de
  validation signalé puis réessayé sans arrêter le serveur ; essai du binaire
  Linux en intégration continue (HTTPS par `curl`, arrêt par `SIGTERM` avec
  sauvegarde de fermeture). *Pas encore* : avec Let's Encrypt sur un vrai
  domaine ; service systemd du guide sur une vraie machine.
- ✅ **Connexion sans redirection de port** (crate `jdr-net`, iroh) : code
  d'invitation, percement de NAT avec UPnP/NAT-PMP/PCP, relais public ou
  auto-hébergé quand la connexion directe échoue, reconnexion automatique,
  diagnostic du réseau dans les réglages du MJ ; **packs de ressources**
  (dossiers d'images, sons, musiques…) choisis par campagne et téléchargés
  automatiquement par les joueurs, avec reprise et vérification BLAKE3
  (voir [TECHNICAL_DECISIONS.md](TECHNICAL_DECISIONS.md#24-connexion-à-distance--iroh-http-sur-quic-packs-vérifiés)).
  *Vérifié* : tests automatisés (relais seul, direct, reprise d'un fichier
  coupé, fichier corrompu, reconnexion, chemins piégés, droits d'accès) ; essai
  réel entre deux serveurs sur ce poste par le relais public européen d'iroh,
  pack de 318 Mo reçu intact. *Pas encore* : essai entre deux box différentes
  par Internet, Android, débit réel d'un relais public. Les joueurs par
  navigateur seul ne peuvent pas l'utiliser.
- ✅ **Chiffrement du transport** : HTTPS intégré au serveur (ci-dessus) ;
  la connexion à distance (iroh, QUIC) est chiffrée de bout en bout entre les
  applications. *Vérifié* : canal temps réel d'un joueur à distance à travers
  le tunnel, par le relais (test : avis reçu dès la publication du MJ).

## Phase 8 — Multiplateforme ✅

- ✅ Android : application joueur connectée à un serveur distant.
  - ✅ **Rejoindre une partie depuis l'espace joueur** de l'application (et
    plus seulement depuis l'espace MJ) : code d'invitation (`jdr1-…`) ou
    adresse d'un serveur. L'adresse est vérifiée par le serveur local de
    l'application avant l'ouverture (serveur JDR Tool, joignable, certificat
    reconnu ; HTTP redirigé vers HTTPS suivi) ; les serveurs ouverts sont
    gardés pour être rouverts d'un geste. Sous Android, les adresses
    `http://` sont refusées avec la marche à suivre (code d'invitation).
  - ✅ **Bouton « Mon application »** sur les pages d'un serveur distant
    affichées dans la fenêtre de l'application, pour y revenir.
  - *Vérifié* : tests du serveur (HTTP, HTTPS avec autorité reconnue ou non,
    redirection, serveur éteint, serveur qui n'est pas JDR Tool, adresses
    invalides, réservé à l'appareil) ; parcours complet dans l'application
    Windows (WebView2 pilotée) ; sur émulateur Android en intégration
    continue, panneau de l'espace joueur et refus du HTTP.
- ✅ **Ergonomie tactile de l'éditeur de cartes**
  - Mode **plein écran** : la carte occupe la fenêtre, les outils restent
    au-dessus (la sortie en tête de la barre, ou Échap) ; sur un écran
    étroit, la fiche de l'élément choisi s'ouvre sous la carte.
  - Toucher la carte ne fait plus sauter la page ; boutons d'outils de
    44 px au doigt ; tolérance de sélection élargie ; rotation aimantée
    tous les 15° (au lieu de Maj) ; bouton « Retirer le dernier point »
    pendant un tracé ; consignes écrites pour le doigt, avec le nom de
    l'outil choisi (les infobulles n'existent pas au doigt).
  - Pincer à deux doigts ne laisse plus de trace : un élément ponctuel se
    pose au relâcher d'un toucher immobile, et le point ajouté par le
    premier doigt d'un tracé est retiré quand le second arrive.
  - *Vérifié* sur un Galaxy Z Fold8 (Android 17, WebView 158) dans la
    fenêtre de l'application : plein écran, tracé, fiche, rotation
    aimantée (28° à la main → 30° exactement) ; pincement, pose au toucher
    et à la souris, Échap, par événements simulés dans Chromium.
- ✅ **Curseur animé** des applications Windows et Linux : dessin original
  (`scripts/make-cursor.py`), pointe en or sertie d'une gemme arcanique que
  parcourt un reflet irisé, en 32 et 64 px. Liens, boutons, champs de saisie
  et carte gardent leurs curseurs. L'animation ne tourne que souris en
  mouvement, sur les pages de moins de 2 500 éléments, et pas quand le
  système demande de réduire les animations. *Vérifié* dans WebView2 :
  animation, champs de saisie, coût (0 au repos, 18 ms de styles en 5 s
  souris en mouvement).

Hors du périmètre, par décision du porteur du projet : Windows 10 (Windows 11
seulement), et tout ce qui est Apple (macOS, iOS, Safari).

Essais abandonnés, par décision du porteur du projet (2026-12-12) : sur un
vrai téléphone Android, sur un vrai bureau Linux (Wayland, accélération
matérielle, openSUSE, curseur sous WebKitGTK), dans Firefox. Restent les
vérifications automatiques : émulateurs Android 14 et 16, paquets Linux dans
des conteneurs avec affichage virtuel, Chromium et WebView2.

## Phase 9 — Finalisation ✅

- ✅ Campagne de tests complète, optimisation, audit de sécurité
  - audit des droits de l'API, cinq défauts corrigés : connexion du MJ sans
    mot de passe jamais accordée par une écoute ouverte au réseau (un relais ou
    un tunnel sur la même machine la rendait accessible à tous) et désactivée
    par défaut en ligne de commande ; tentatives de connexion comptées avant
    d'être jugées, IPv6 par préfixe /64, deux calculs Argon2 au plus à la fois ;
    origine locale vérifiée port compris ; pion de carte sans identifiant de
    personnage chez le joueur ; messages temps réel limités à 4 Kio ;
  - un test lit toutes les routes du code et vérifie que les 138 routes du MJ
    refusent un joueur membre de la campagne et un visiteur ;
  - intégration continue : la suite complète sur PostgreSQL, `cargo audit`
    à chaque envoi et chaque semaine, la compression dans l'essai du serveur ;
  - interface compressée par le serveur (12,3 Mo → 2,4 Mo en Brotli, 3,5 Mo
    en gzip) ; compilation pour la taille essayée et écartée, trop lente pour
    les cartes sur téléphone (décision 31).
- ✅ Documentation utilisateur
  - [guide du maître du jeu](GUIDE_MJ.md) et [guide du joueur](GUIDE_JOUEUR.md),
    de la création d'une campagne à la séance, avec les libellés exacts de
    l'interface (chacun vérifié dans le code avant le commit) et une foire
    aux questions
  - les mêmes guides dans l'application : page « Aide » (lien dans l'en-tête),
    intégrée à la compilation, donc lisible hors ligne et toujours à jour ;
    sommaire, affichage sur une colonne au téléphone ; le Markdown est lu par
    `jdr_shared::guides` (testé) et affiché sans HTML injecté
- ✅ Bases techniques des extensions et packs de contenu
  - format de pack (`jdr-tool/pack`, [PACK_FORMAT.md](PACK_FORMAT.md)) :
    manifeste (identifiant stable, version, auteur, licence), règles et
    personnages non joueurs, images ; refus expliqués (export de campagne,
    version plus récente, personnage joueur)
  - bibliothèque du serveur (page « Packs de contenu » de l'espace MJ) :
    ajouter un fichier, télécharger, retirer, créer une campagne à partir
    d'un pack
  - dans une campagne : ajouter un pack (fusion par nom, rapport de ce qui
    est ajouté, gardé, renommé ; un second ajout ne duplique rien) et faire
    un pack de ses règles et des PNJ, créatures et modèles choisis
  - l'import d'une campagne passe par la même fusion (décision 30)
  - pas encore : packs d'univers et de cartes, choix élément par élément,
    boutique ; aucune extension de code
- ✅ Musiques d'ambiance apportées par le MJ, à la place de la banque
  fournie (voir phase 3) ; la migration 0020 corrige aussi une clé étrangère
  de la migration 0019 sous PostgreSQL (restauration d'une sauvegarde),
  désormais vérifiée par un test
- ✅ Vérification de l'expérience utilisateur de bout en bout
  - parcours complet sur un serveur vierge, MJ et joueur dans deux contextes
    de navigateur : première campagne, invitation par lien, demande et
    accord, personnage confié, dés, carte montrée sous brouillard, message
    du MJ ; chaque étape se met à jour en direct chez l'autre
  - corrigé en chemin : bouton « Passer la campagne « En cours » » là où
    l'avertissement le demande ; le code d'accès en tête de l'onglet
    « Joueurs » ; le panneau « Rejoindre une partie à distance » retiré de
    l'espace MJ (il s'adresse aux joueurs) et masqué quand le joueur arrive
    par un lien d'invitation ; « Maître du jeu : Maître du jeu » n'est plus
    affiché tant que le MJ n'a pas choisi son nom ; « Pour » des dés choisit
    d'office le personnage d'un joueur qui n'en a qu'un ; le serveur répond
    204 à l'état du tunnel au lieu d'un 404 dans la console du joueur

## Après la 1.0.0 — idées retenues

Ces idées viennent d'un échange avec **RemKiller**, maître du jeu lui aussi,
qui a décrit les règles de son propre outil ; elles sont adaptées à JDR Tool.
Chacune reste indépendante de l'univers joué, et tout réglage chiffré
appartient au MJ. L'ordre est celui de réalisation proposé.

### 0. Captures d'écran du README ⬜

Celles en place datent de la phase 1 et ne montrent ni fiche, ni carte, ni
monde vivant, ni magie.

### 1. Raretés et objets ✅

*En 1.0.0* : six raretés fixes, simple étiquette ; un objet à créer par
variante ; des charges à noter en texte.

- ✅ Raretés de la campagne, ordonnées et modifiables (douze au plus) : nom,
  couleur, multiplicateur des bonus, multiplicateur de la valeur (séparé, le
  prix monte plus vite que la puissance). Les six d'avant servent de départ ;
  les objets existants gardent la leur, leurs effets et leur valeur.
- ✅ Un objet, une rareté de base et des raretés cochées : les variantes en
  découlent et suivent l'objet de base. Nom, valeur et effets d'une variante
  peuvent être fixés à la main, capacités et texte ajoutés.
- ✅ Charges : maximum sur l'objet, reste sur chaque exemplaire. Des
  exemplaires neufs s'empilent ; user une charge sort l'exemplaire de la pile.
- ✅ Qualités d'exemplaire facultatives (maudit, béni, antique…), en liste
  libre et distinctes de la rareté : une dague commune peut être maudite.
- ✅ Export, packs et transfert de personnage compris ; un fichier écrit par la
  1.0.0 se relit, et la 1.0.0 relit les nouveaux (décision 32).
- La fréquence des raretés dans les tirages est venue avec les marchands
  (chantier 2).

### 2. Monnaie et marchands ✅

*En 1.0.0* : le genre de PNJ « Marchand » et la valeur d'un objet existent,
sans bourse ni étal.

- ✅ Monnaies de la campagne avec leurs taux (dix au plus ; or, argent et
  cuivre au départ), bourse de chaque personnage. Payer rend la monnaie et ne
  crée ni ne détruit rien ; sans les fonds, rien ne bouge.
- ✅ Étal d'un PNJ : catalogue, stock, prix ajusté, rareté maximale, rachat à un
  pourcentage choisi, catégories rachetées. Prix, fonds et stock sont vérifiés
  par le serveur, dans une seule transaction.
- ✅ Réassort tiré au sort en deux temps, la rareté puis l'objet : les fréquences
  (une par rareté, réglable) sont respectées quel que soit le contenu du
  catalogue.
- ✅ Réserver un objet contre un acompte ; il survit au réassort.
- ✅ Export, packs, modèles et transfert de personnage compris (décision 33).
- Plus tard : objets non identifiés, dont le serveur ne dit rien au joueur ;
  horaires des marchands, avec l'heure du monde (chantier 4).

### 3. Sorts proposés par les joueurs ⬜

*Aujourd'hui* : seul le MJ crée les sorts ; les conditions d'accès sont déjà
vérifiées par le moteur de règles.

- Le joueur compose un sort dans une école et le soumet ; le MJ l'accepte, le
  corrige ou le refuse. Nom unique ; en cas de conflit, la demande reste en
  attente. Nombre de demandes en attente limité.
- Accepté, le sort entre dans le grimoire de la campagne, accessible à tout
  personnage qui en remplit les conditions.

### 4. Heure du monde ⬜

*Aujourd'hui* : aucune heure du monde.

- Jour et minute, calendrier nommé par le MJ. Le MJ fait avancer le temps, y
  compris par sauts ; l'écoulement automatique est facultatif.
- Horaires des marchands, y compris au-delà de minuit ; un marchand fermé
  n'existe pas pour les joueurs. Réassort à l'ouverture, une seule fois même
  après un saut de plusieurs jours.

### 5. Rondes des pions ⬜

*Aujourd'hui* : un pion de carte ne bouge que si le MJ le déplace.

- Trajet en points, heure de départ, intervalle ; aller simple, boucle ou
  aller-retour. La position se calcule à partir de l'heure seule : un
  redémarrage, une pause ou un saut de temps ne dérèglent rien.
- Le brouillard de guerre et les pions secrets s'appliquent à chaque étape.

### Écarté

- *Sorts calculés à partir de briques élémentaires* (éléments, mana,
  recharge) : c'est un système de magie précis, alors que les écoles et les
  coûts sont libres ici. À revoir comme option d'une campagne.
- *Puissance tirée au hasard, à deux décimales, pour chaque exemplaire* : les
  effets d'un objet se comptent ici en rangs entiers, la nuance s'y perdrait.
- *Vue des gardes, combat qui fige les rondes* : sans objet tant qu'il n'y a ni
  combat ni gestion des murs dans JDR Tool.
