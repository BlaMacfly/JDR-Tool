# Base de données de JDR Tool

## Moteurs

| Moteur | Usage | État |
|---|---|---|
| **SQLite** | mode local, hébergement par le MJ, petites campagnes | pris en charge, par défaut |
| **PostgreSQL** | serveur distant, campagnes à nombreux joueurs | pris en charge (`--database-url`) |

Toute la persistance passe par la crate `jdr-db` ; le reste du logiciel ne voit
que des types de `jdr-core`. Le même programme parle aux deux moteurs, par le
pilote commun de sqlx (voir TECHNICAL_DECISIONS.md, décision 28).

### Choisir PostgreSQL

```
jdr-server --database-url postgres://jdr:mot-de-passe@localhost:5432/jdr
```

ou la variable d'environnement `JDR_DATABASE_URL` (préférable : une adresse sur
la ligne de commande est visible des autres utilisateurs de la machine). La base
doit exister et l'utilisateur pouvoir y créer des tables : le schéma est créé ou
mis à jour au démarrage, sous un verrou, si bien que plusieurs serveurs qui
démarrent ensemble ne se gênent pas. Le dossier de données (`--data-dir`) garde
les sauvegardes et les réglages ; il ne contient plus de base. La commande
`set-gm-password` accepte la même option.

Pour passer d'une installation locale à un serveur PostgreSQL : faire une
sauvegarde sur l'installation locale, copier le fichier dans le dossier
`sauvegardes` du serveur, puis le restaurer depuis la page « Sauvegardes ».

### Réglages PostgreSQL

- 16 connexions au plus par serveur.
- Clés étrangères `DEFERRABLE` (vérifiées immédiatement en temps normal) : une
  restauration recopie les tables dans n'importe quel ordre et ne les vérifie
  qu'à la fin.
- L'ordre alphabétique suit la collation de la base.

### Réglages SQLite

- `journal_mode = WAL` et `synchronous = NORMAL` : lectures concurrentes,
  écritures durables, pas de corruption en cas de coupure de courant.
- `foreign_keys = ON` : l'intégrité référentielle est appliquée par la base.
- `busy_timeout = 5 s` : une écriture concurrente attend au lieu d'échouer.

### Ouverture

À chaque démarrage, **une connexion seule** crée le fichier s'il manque, le
passe en mode WAL et applique les migrations ; les connexions de travail (huit
au plus) ne s'ouvrent qu'ensuite.

Ce n'est pas une précaution de principe. Passer une base neuve en mode WAL
demande un verrou exclusif que SQLite n'attend pas, `busy_timeout` ou non : deux
connexions ouvertes au même instant sur une base neuve se gênent, et l'une
échoue avec « database is locked ». C'est ce qui a fait échouer une fois, pendant
les essais de la version 0.1.0, le tout premier lancement du serveur. Une fois le
mode WAL inscrit dans le fichier, les connexions peuvent s'ouvrir ensemble.

Les migrations sont appliquées dans une transaction qui prend le verrou
d'écriture d'emblée : si deux programmes ouvrent la même base neuve au même
instant, le second attend, puis trouve le schéma déjà en place.

## Conventions du schéma

Elles n'emploient que du SQL commun à SQLite et PostgreSQL : seuls les types
de colonnes diffèrent d'un moteur à l'autre. Les requêtes, elles, sont les
mêmes pour les deux.

| Sujet | Convention | Pourquoi |
|---|---|---|
| Identifiants | UUID v7, colonne `TEXT`, générés par le serveur | triables dans le temps, uniques entre serveurs (import/export, fusion), jamais devinables par incrément |
| Dates | `TEXT`, RFC 3339 en UTC, précision fixe à la milliseconde | lisibles, portables, l'ordre alphabétique est l'ordre chronologique |
| Énumérations | codes `TEXT` stables (`'active'`), contraints par `CHECK` | lisibles en base ; les libellés affichés vivent dans le code |
| Booléens | SQLite : `INTEGER` 0/1 avec `CHECK` ; PostgreSQL : `BOOLEAN`. Dans les requêtes, `TRUE` / `FALSE` | chaque moteur a son type ; les mots `TRUE` et `FALSE` valent pour les deux |
| Données configurables par le MJ | réglages en colonnes `TEXT` contenant du JSON validé par `jdr-core` (règles de dés) ; ce que les personnages référencent (rangs, statistiques) en tables | pas de migration pour un nouveau réglage ; des références garanties par la base (TECHNICAL_DECISIONS.md, décision 16) |
| Suppression | `ON DELETE CASCADE` depuis `campaigns` | supprimer une campagne supprime tout ce qui lui appartient |
| Nommage | tables au pluriel, `snake_case`, clé `id`, clés étrangères `<table>_id` | cohérence |

Les données sont **validées avant d'atteindre la base** (`jdr-core`) ; les
contraintes SQL sont un second filet, pas le mécanisme principal.

## Migrations

- SQLite : `crates/jdr-db/migrations/` ; PostgreSQL :
  `crates/jdr-db/migrations-postgres/`, dont le premier fichier (`0018_schema.sql`)
  équivaut aux 18 premières migrations SQLite. **À partir de 0019, chaque
  migration existe dans les deux dossiers**, sous le même numéro, chacune dans
  le dialecte de son moteur.
- Fichiers numérotés, appliqués
  automatiquement et dans l'ordre à l'ouverture de la base (`sqlx::migrate!`),
  tous dans une même transaction : une mise à jour qui échoue laisse la base
  dans l'état où elle était.
- **Une migration appliquée n'est jamais modifiée** : SQLx en vérifie
  l'empreinte et refuse de démarrer si elle a changé. Toute évolution passe par
  un nouveau fichier.
- Une migration ne détruit pas de données utilisateur : on ajoute, on convertit,
  puis on retire dans une version ultérieure.
- Chaque migration est accompagnée d'un test qui ouvre une base, la ferme et la
  rouvre (`data_survives_closing_and_reopening_the_file`).

## Schéma actuel

### `campaigns`

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | UUID v7 |
| `name` | TEXT | non vide | nom de la campagne (120 caractères max.) |
| `description` | TEXT | défaut `''` | description et notes du MJ, jamais montrées aux joueurs (5 000 caractères max.) |
| `public_description` | TEXT | défaut `''` | présentation lisible par quiconque a le code d'accès (2 000 caractères max.) |
| `universe` | TEXT | défaut `''` | univers ou genre, texte libre (120 caractères max.) |
| `access_code` | TEXT | unique | code d'accès des joueurs, forme canonique (8 caractères) |
| `status` | TEXT | `preparation` \| `active` \| `archived` | état de la campagne ; seule une campagne `active` accueille de nouveaux joueurs |
| `join_policy` | TEXT | `approval` \| `open` \| `closed`, défaut `approval` | effet du code d'accès : demande soumise au MJ, entrée directe, ou plus d'entrée |
| `players_see_party` | INTEGER | 0 ou 1, défaut 1 | les joueurs acceptés voient le groupe et ses personnages |
| `players_choose_characters` | INTEGER | 0 ou 1, défaut 0 | un joueur sans personnage peut en choisir un libre |
| `players_edit_characters` | INTEGER | 0 ou 1, défaut 0 | un joueur peut modifier son personnage, dans la limite de `player_fields` (jamais les notes du MJ ni les statistiques) |
| `player_fields` | TEXT | JSON, défaut `["name","concept","description","portrait"]` | champs de la fiche que le joueur peut modifier (codes de `SheetField`, dont `abilities` pour choisir ses compétences) ; un code inconnu est ignoré |
| `illustration_id` | TEXT | → `assets`, mise à `NULL` si l'image disparaît | illustration de la campagne |
| `dice_rules` | TEXT | JSON, défaut `'{}'` | règles de lancer (`DiceRules`) : lancers prédéfinis, lancers privés des joueurs permis ou non ; `{}` donne les valeurs par défaut |
| `internal_values` | INTEGER | 0 ou 1, défaut 0 | système hybride : une valeur chiffrée accompagne les rangs (voir `ranks`, `character_stats`) |
| `created_at` | TEXT | | date de création |
| `updated_at` | TEXT | indexée | date de dernière modification |

Les limites de longueur sont appliquées par `jdr-core`
(`CampaignDraft::normalized`).

**Code d'accès** : 8 caractères tirés d'un alphabet de 31 symboles sans
ambiguïté de lecture (ni `0`/`O`, ni `1`/`I`/`L`), soit environ 8,5 × 10¹¹
combinaisons. L'unicité est garantie par la base ; en cas de collision le serveur
retire un code. Le MJ peut le remplacer à tout moment : l'ancien cesse aussitôt
de fonctionner, les joueurs déjà acceptés gardent leur place.

### `users`

Personnes connues du serveur.

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | UUID v7 |
| `display_name` | TEXT | non vide | nom affiché (60 caractères max., sans caractère de contrôle) |
| `role` | TEXT | `gm` \| `player` | maître du jeu ou joueur |
| `password_hash` | TEXT | facultatif | empreinte Argon2id (format PHC) ; seul le MJ en a une, s'il a défini un mot de passe |
| `created_at` | TEXT | | date de création |

Le compte du MJ est créé au premier démarrage du serveur ; les campagnes qui
n'avaient pas de MJ (bases de la phase 1) lui sont alors rattachées.

### `auth_sessions`

Sessions de connexion. Le jeton remis au navigateur n'est **jamais** stocké.

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | UUID v7 |
| `user_id` | TEXT | → `users`, cascade | titulaire |
| `token_hash` | TEXT | unique | empreinte SHA-256 du jeton, en hexadécimal |
| `lifetime_secs` | INTEGER | > 0 | durée de vie sans activité |
| `created_at`, `last_seen_at` | TEXT | | ouverture, dernière utilisation (rafraîchie au plus toutes les 5 minutes) |
| `expires_at` | TEXT | indexée | expiration, repoussée à chaque utilisation |

### `campaign_members`

Appartenance d'une personne à une campagne.

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `campaign_id` | TEXT | → `campaigns`, cascade | campagne |
| `user_id` | TEXT | → `users`, cascade | personne |
| `role` | TEXT | `gm` \| `player` | rôle dans cette campagne |
| `status` | TEXT | `pending` \| `approved` \| `refused` \| `banned` | état de la demande |
| `requested_at` | TEXT | | date de la demande |
| `decided_at` | TEXT | facultatif | date de la décision du MJ |
| `last_seen_at` | TEXT | facultatif | dernière visite du joueur |

Clé primaire : (`campaign_id`, `user_id`).

Transitions permises (`MembershipStatus::can_become`, vérifiées par le serveur) :
une demande en attente peut être acceptée, refusée ou exclue ; un refus peut
être accepté ou exclu, et le joueur peut renouveler sa demande ; un joueur
accepté peut être exclu ; une exclusion ne se lève que par le MJ (accord ou
effacement). Retirer un joueur, ou le joueur qui part, efface la ligne.

### `login_codes`

Codes de reconnexion à usage unique : un joueur (ou le MJ pour lui) en obtient
un pour retrouver son identité sur un autre appareil.

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `code_hash` | TEXT | clé primaire | empreinte SHA-256 du code ; le code lui-même n'est jamais stocké |
| `user_id` | TEXT | → `users`, cascade, indexée | personne à reconnecter |
| `created_at` | TEXT | | date d'émission |
| `expires_at` | TEXT | indexée | 24 heures après l'émission |

Un seul code actif par personne : en émettre un nouveau efface le précédent.
Le code est effacé dès qu'il sert ; les codes expirés sont purgés avec les
sessions expirées.

### `asset_blobs` et `assets`

Images importées (illustrations, portraits). Elles sont stockées **dans la
base** : une copie de la base est une sauvegarde complète, images comprises.

`asset_blobs` contient les octets, une seule fois par contenu identique :

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `sha256` | TEXT | clé primaire | empreinte SHA-256 du contenu, en hexadécimal |
| `data` | BLOB | | contenu du fichier |

`assets` décrit chaque image, rattachée à une campagne et à un seul usage :

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | UUID v7 ; c'est l'adresse de l'image (`/api/assets/{id}`) |
| `campaign_id` | TEXT | → `campaigns`, cascade, indexée | campagne propriétaire |
| `sha256` | TEXT | → `asset_blobs`, indexée | contenu |
| `format` | TEXT | `png` \| `jpeg` \| `webp` \| `gif` | format reconnu dans le contenu (pas celui déclaré à l'envoi) |
| `byte_size` | INTEGER | > 0 | poids (10 Mo au plus) |
| `width`, `height` | INTEGER | > 0 | dimensions (8 192 pixels de côté au plus) |
| `created_at` | TEXT | | date d'import |

Une image n'est jamais modifiée : la remplacer en crée une nouvelle, sous un
autre identifiant, et supprime l'ancienne. Un contenu (`asset_blobs`) dont plus
aucune image ne se sert est effacé dans la même transaction.

### `game_sessions`

Séances de jeu d'une campagne.

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | UUID v7 |
| `campaign_id` | TEXT | → `campaigns`, cascade | campagne |
| `number` | INTEGER | > 0, unique dans la campagne | numéro d'ordre (le suivant du plus grand existant) |
| `title` | TEXT | non vide | titre (120 caractères max.) ; « Séance n » à défaut |
| `status` | TEXT | `planned` \| `open` \| `paused` \| `closed` | prévue, en cours, en pause, terminée |
| `scheduled_for` | TEXT | facultatif | date prévue |
| `opened_at` | TEXT | facultatif | première ouverture (inchangée par une reprise après pause) |
| `closed_at` | TEXT | facultatif | fin |
| `created_at` | TEXT | | date de création |

Transitions (`GameSessionStatus::can_become`) : une séance prévue ou en pause
s'ouvre ; une séance en cours se met en pause ; une séance en cours ou en pause
se termine. Une campagne n'a **qu'une séance commencée à la fois** : un index
unique partiel (`WHERE status IN ('open', 'paused')`) le garantit, même face à
deux demandes simultanées. Une séance commencée ne se supprime pas ; seule une
campagne « En cours » peut en ouvrir une.

### `characters`

Personnages d'une campagne.

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | UUID v7 |
| `campaign_id` | TEXT | → `campaigns`, cascade | campagne (change lors d'un transfert) |
| `name` | TEXT | non vide | nom (120 caractères max.) |
| `concept` | TEXT | défaut `''` | concept en une ligne (160 caractères max.) |
| `description` | TEXT | défaut `''` | présentation, visible par le joueur du personnage (5 000 caractères max.) |
| `gm_notes` | TEXT | défaut `''` | notes du MJ, jamais montrées aux joueurs (5 000 caractères max.) |
| `portrait_id` | TEXT | → `assets`, mise à `NULL` si l'image disparaît | portrait |
| `sheet` | TEXT | JSON, défaut `'{}'` | reste de la fiche (`CharacterSheet`) : identité détaillée, progression, état ; `{}` donne une fiche vide |
| `owner_id` | TEXT | → `users`, mise à `NULL`, indexée | joueur à qui le personnage est confié |
| `kind` | TEXT | `player` \| `npc` \| `merchant` \| `inhabitant` \| `guard` \| `noble` \| `ruler` \| `monster` \| `creature` \| `enemy` \| `boss`, défaut `player` | genre ; seul un personnage joueur se confie à un joueur |
| `template` | INTEGER | 0 ou 1 | modèle : sert à créer des personnages semblables, jamais joué ni membre de rien |
| `revealed` | INTEGER | 0 ou 1 | PNJ ou créature connu des joueurs |
| `location_id` | TEXT | → `locations`, mise à `NULL`, indexée | lieu où il se trouve |
| `npc` | TEXT | JSON, défaut `'{}'` | comportement, répliques, niveau de danger (`NpcDetails`) |
| `created_at`, `updated_at` | TEXT | | création, dernière modification |

Un personnage n'est confié qu'à un **joueur accepté** de sa campagne : la
condition est vérifiée dans la requête même qui l'attribue. Quand un joueur
quitte la campagne, en est retiré, refusé ou exclu, ses personnages redeviennent
libres dans la même transaction. Un joueur qui choisit lui-même (si le MJ le
permet) ne prend qu'un personnage libre, et seulement s'il n'en a pas déjà un.
Un transfert vers une autre campagne du même MJ emporte le portrait ; le
personnage reste confié à son joueur si celui-ci est accepté dans la campagne
d'arrivée, sinon il y devient libre.

**Fiche** (`sheet`) : 24 champs répartis en trois parties.

| Partie | Champs |
|---|---|
| Identité | prénom, surnom, race, espèce, classe, profession, origine, âge, sexe (une ligne, 120 caractères max.) ; description physique et histoire personnelle (5 000 caractères max.) |
| Progression | niveau (0 à 10 000), rang général, expérience (0 à 10¹²), titres (liste), réputation (500 caractères max.) |
| État | santé, fatigue (une ligne) ; blessures (2 000 caractères max.) ; états physiques, états mentaux, effets temporaires, malédictions, bénédictions (listes) |

Une liste compte au plus 30 éléments de 80 caractères ; les doublons (sans
tenir compte de la casse) et les éléments vides sont retirés. Tout est validé
par `jdr-core` (`CharacterSheet::normalized`), les erreurs étant nommées
`sheet.<champ>`. Le tout est rangé en JSON : aucun de ces champs n'est
référencé ni cherché par la base, et la fiche s'enrichira sans migration
(TECHNICAL_DECISIONS.md, décision 17).

Quand le joueur modifie son personnage, le serveur ne retient que les champs
que le MJ lui ouvre (`player_fields`, et seulement si
`players_edit_characters`) : les autres gardent leur valeur, quoi qu'envoie le
client. Changer le portrait exige que `portrait` soit ouvert.

### `dice_rolls`

Lancers de dés d'une campagne. Les dés sont **toujours tirés par le serveur**
(générateur aléatoire du système) : un joueur demande un lancer, il ne fournit
jamais de résultat.

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | UUID v7 : l'ordre des identifiants est l'ordre chronologique |
| `campaign_id` | TEXT | → `campaigns`, cascade | campagne |
| `roller_id` | TEXT | → `users`, mise à `NULL`, indexée | qui a lancé, s'il existe encore |
| `roller_name` | TEXT | | son nom **au moment du lancer** |
| `by_gm` | INTEGER | 0 ou 1 | lancé par le MJ |
| `character_id` | TEXT | → `characters`, mise à `NULL`, indexée | personnage pour qui l'on a lancé, facultatif |
| `character_name` | TEXT | facultatif | son nom au moment du lancer |
| `label` | TEXT | défaut `''` | raison du lancer (60 caractères max.) |
| `visibility` | TEXT | `public` \| `private` | public : toute la table ; privé : qui a lancé et le MJ |
| `expression` | TEXT | non vide | lancer sous forme canonique (`2d20kh1+5`) |
| `total` | INTEGER | | résultat |
| `detail` | TEXT | JSON | résultat complet (`jdr_dice::Roll`) : chaque dé, gardé ou écarté, ajouté par une explosion, réussite ou échec |
| `shown_expression` | TEXT | facultatif, non vide | ce que voient les joueurs à la place du lancer résolu et de ses dés, avec le total ; migration `0017` |
| `created_at` | TEXT | | date du lancer |

Index : `(campaign_id, id)` pour lire les lancers page par page (30 par page, du
plus récent au plus ancien).

- **Qui voit quoi** : le MJ voit tous les lancers ; un joueur voit les lancers
  publics et les siens. Le filtre est appliqué par la requête SQL elle-même.
- **Lancers masqués** : avec le système hybride, le jet d'un sort résolu pour
  un personnage (`2d6+57`) trahirait des valeurs internes. `shown_expression`
  garde alors la formule écrite (`2d6 + [Intelligence]`) : les joueurs ne
  voient qu'elle et le total, jamais les dés ; le MJ voit tout.
- **Lancers privés** : le MJ peut toujours lancer en secret ; un joueur ne le
  peut que si les règles de la campagne le permettent (oui par défaut).
- **Personnage** : le MJ lance pour n'importe quel personnage de la campagne,
  un joueur pour les siens seulement.
- **Rétention** : les 1 000 derniers lancers de chaque campagne sont gardés ;
  les plus anciens sont effacés dans la transaction qui en ajoute un.
- Les lancers ne figurent pas dans `change_log` : ils sont eux-mêmes un
  historique. Les changements de règles de lancer, eux, y sont notés.

### Statistiques qualitatives : `rank_scales`, `ranks`, `stat_definitions`, `character_stats`

Une statistique se lit dans une **échelle de rangs** définie par le MJ
(« Force : Expert ») plutôt qu'en chiffres. Une campagne compte jusqu'à 10
échelles de 30 rangs et 60 statistiques (limites de `jdr-core::stats`).

`rank_scales` — échelles d'une campagne :

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | UUID |
| `campaign_id` | TEXT | → `campaigns`, cascade | campagne |
| `position` | INTEGER | | ordre d'affichage |
| `name` | TEXT | non vide | nom (« Rangs », « Maîtrise »… ; 60 caractères max.) |
| `created_at`, `updated_at` | TEXT | | dates |

`ranks` — rangs d'une échelle, du plus bas (position 0) au plus haut :

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | UUID |
| `scale_id` | TEXT | → `rank_scales`, cascade | échelle |
| `position` | INTEGER | | place dans l'échelle |
| `name` | TEXT | non vide, unique dans l'échelle (sans tenir compte de la casse) | nom (40 caractères max.) |
| `description` | TEXT | défaut `''` | description (500 caractères max.) |
| `color` | TEXT | `''` ou `#rrggbb` | couleur |
| `icon` | TEXT | défaut `''` | symbole affiché devant le nom (4 caractères max.) |
| `progression` | TEXT | défaut `''` | conditions pour atteindre ce rang, en texte (500 caractères max.) |
| `value` | INTEGER | facultatif, ±1 000 000 | valeur interne du rang (système hybride) |
| `condition` | TEXT | facultatif | condition vérifiée pour l'atteindre (règle JSON, voir « Magie et états ») ; migration `0016` |

`stat_definitions` — statistiques d'une campagne :

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | UUID |
| `campaign_id` | TEXT | → `campaigns`, cascade | campagne |
| `scale_id` | TEXT | → `rank_scales`, **sans cascade**, indexée | échelle dans laquelle elle se lit |
| `position` | INTEGER | | ordre sur la fiche |
| `name` | TEXT | non vide, unique dans la campagne (sans tenir compte de la casse) | nom (40 caractères max.) |
| `description` | TEXT | défaut `''` | description (500 caractères max.) |

`character_stats` — évaluation d'un personnage :

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `character_id` | TEXT | → `characters`, cascade ; clé primaire avec `stat_id` | personnage |
| `stat_id` | TEXT | → `stat_definitions`, cascade, indexée | statistique |
| `rank_id` | TEXT | → `ranks`, mise à `NULL`, indexée | rang atteint ; `NULL` : non évalué |
| `value` | INTEGER | facultatif, ±1 000 000 | valeur interne propre au personnage (sinon celle du rang) |
| `updated_at` | TEXT | | date de l'évaluation |

- **Valeurs par défaut** : toute campagne reçoit à sa création une échelle
  « Rangs » de 13 rangs (Déficient → Divin, avec couleurs, icônes et valeurs) et
  13 statistiques (Force → Endurance), modifiables. La migration `0007` les a
  données aux campagnes existantes, avec des identifiants UUID v4 (SQLite ne
  sait pas produire d'UUID v7) : sans conséquence, l'ordre suit `position`.
- **Modifier une échelle** garde les identifiants des rangs conservés : les
  personnages gardent leur rang. Un rang retiré rend « non évaluées » les
  statistiques qui l'utilisaient. Une échelle lue par une statistique ne se
  supprime pas (la base le refuse aussi).
- **Changer l'échelle d'une statistique** efface les rangs des personnages pour
  cette statistique (ils n'ont plus de sens) mais garde leurs valeurs internes.
- **Ce que voit le joueur** : le nom, la description, la couleur, l'icône et la
  place du rang dans l'échelle, pour ses propres personnages. Jamais les valeurs
  internes ni les conditions de progression.
- **Transfert** vers une autre campagne : statistiques et rangs sont retrouvés
  par leur nom (sans tenir compte de la casse) ; ce qui n'a pas d'équivalent est
  laissé de côté.
- **Export** : échelles, rangs, statistiques et système hybride sont exportés
  (`rules`), ainsi que les rangs et valeurs de chaque personnage ; les éléments
  s'y désignent par leur place dans leur liste. Un fichier sans `rules`
  (antérieur) donne les valeurs par défaut à la campagne importée.

### Compétences et capacités : `ability_definitions`, `character_abilities`

`ability_definitions` — catalogue de la campagne :

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | UUID v7 |
| `campaign_id` | TEXT | → `campaigns`, cascade, indexée | campagne |
| `kind` | TEXT | `skill` \| `passive` \| `active` \| `talent` \| `technique` \| `power` \| `racial` \| `class` | nature : compétence, passif, capacité active, talent, technique, pouvoir, aptitude raciale, aptitude de classe |
| `name` | TEXT | non vide | nom (60 caractères max.) |
| `description` | TEXT | défaut `''` | description (2 000 caractères max.) |
| `scale_id` | TEXT | → `rank_scales`, indexée, facultatif | échelle de la maîtrise ; `NULL` : sans maîtrise |
| `open_to_players` | INTEGER | 0 ou 1, défaut 0 | un joueur peut la prendre ou la retirer lui-même |
| `created_at`, `updated_at` | TEXT | | création, dernière modification |

`character_abilities` — ce que possède un personnage :

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `character_id` | TEXT | → `characters`, cascade ; clé primaire avec `ability_id` | personnage |
| `ability_id` | TEXT | → `ability_definitions`, cascade, indexée | compétence ou capacité |
| `rank_id` | TEXT | → `ranks`, mise à `NULL`, indexée | maîtrise ; `NULL` : sans maîtrise ou non évaluée |
| `value` | INTEGER | facultatif, ±1 000 000 | valeur interne propre au personnage (système hybride) |
| `note` | TEXT | défaut `''` | note visible par le joueur (500 caractères max.) |
| `updated_at` | TEXT | | dernière modification |

- **Limites** : 300 compétences et capacités par campagne, 100 par
  personnage (`jdr-core`, `abilities.rs`).
- **Maîtrise** : le rang est lu dans l'échelle de la capacité ; un rang d'une
  autre échelle est refusé. Changer l'échelle d'une capacité efface la
  maîtrise des personnages pour elle (pas leur valeur interne ni leur note) ;
  un rang retiré de l'échelle la rend « non évaluée ». Une échelle qui sert à
  une maîtrise ne se supprime pas, comme pour les statistiques ; l'interface
  compte ces usages d'avance (`ability_scale_usage`).
- **Joueurs** : si le MJ leur ouvre le champ `abilities` (`player_fields`), ils
  prennent ou retirent les capacités `open_to_players` et annotent les leurs ;
  celles que le MJ a attribuées restent, quoi qu'envoie le client. La maîtrise
  et la valeur interne restent au MJ ; le joueur voit le rang, jamais la valeur.
- **Transfert** : une capacité est retrouvée dans la campagne d'arrivée par sa
  nature et son nom (sans tenir compte de la casse), sa maîtrise par le nom du
  rang ; le reste est laissé de côté.
- **Export** : catalogue (`rules.abilities`) et capacités de chaque personnage,
  maîtrise comprise (place du rang dans l'échelle de la capacité).

### Inventaire et équipement : `equipment_slots`, `item_rarities`, `item_qualities`, `item_definitions`, `item_variants`, `inventory_entries` et leurs liens

`equipment_slots` — emplacements d'équipement de la campagne, dans l'ordre
d'affichage :

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | UUID v7 (v4 pour ceux que la migration a créés) |
| `campaign_id` | TEXT | → `campaigns`, cascade, indexée avec `position` | campagne |
| `position` | INTEGER | | rang d'affichage |
| `name` | TEXT | non vide | nom (40 caractères max., unique dans la campagne sans tenir compte de la casse) |
| `capacity` | INTEGER | 1 à 10, défaut 1 | objets équipés à la fois |
| `created_at`, `updated_at` | TEXT | | création, dernière modification |

`item_rarities` — raretés de la campagne, de la plus courante à la plus rare
(migration `0021_rarities.sql`) :

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | UUID v7 (v4 pour celles que la migration a créées) |
| `campaign_id` | TEXT | → `campaigns`, cascade, indexée avec `position` | campagne |
| `position` | INTEGER | | ordre, 0 pour la plus courante |
| `name` | TEXT | non vide | nom (40 caractères max., unique dans la campagne sans tenir compte de la casse) |
| `color` | TEXT | défaut `''` | couleur `#rrggbb` |
| `effects_factor`, `price_factor` | INTEGER | 1 à 100 000 | multiplicateurs des bonus et de la valeur, **en centièmes** (1,5 → 150) |
| `frequency` | INTEGER | 0 à 10 000, défaut 1 | poids de la rareté dans le réassort des marchands ; 0 : jamais tirée (migration `0022_trade.sql`) |

`item_qualities` — qualités d'exemplaire (maudit, béni…), aucune au départ :
mêmes colonnes, `frequency` exceptée, et `description` (500 caractères max.). Leurs effets propres
sont dans `quality_modifiers` (`quality_id`, `stat_id`, `position`, `ranks`,
`value`).

`item_definitions` — catalogue d'objets de la campagne :

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | UUID v7 |
| `campaign_id` | TEXT | → `campaigns`, cascade, indexée | campagne |
| `category` | TEXT | `weapon` \| `armor` \| `accessory` \| `consumable` \| `resource` \| `quest` \| `magic` \| `material` \| `misc` | arme, armure, accessoire, consommable, ressource, objet de quête, objet magique, matériau, divers |
| `name` | TEXT | non vide | nom (80 caractères max.) |
| `description` | TEXT | défaut `''` | description (4 000 caractères max.) |
| `image_id` | TEXT | → `assets`, mise à `NULL`, indexée, facultatif | illustration |
| `rarity_id` | TEXT | → `item_rarities`, mise à `NULL` (aussitôt remplacée par la plus courante), indexée | rareté de base |
| `charges` | INTEGER | facultatif, 1 à 1 000 | charges d'un exemplaire neuf ; `NULL` : il ne s'use pas |
| `weight`, `value` | INTEGER | facultatifs, 0 à 100 000 000 000 | poids et valeur d'un exemplaire, **en centièmes** (1,5 → 150) |
| `properties` | TEXT | tableau JSON, défaut `[]` | propriétés courtes (« Tranchant », 20 au plus, 40 caractères chacune) |
| `effects`, `conditions` | TEXT | défaut `''` | effets et conditions d'utilisation, en texte (2 000 caractères max.) |
| `created_at`, `updated_at` | TEXT | | création, dernière modification |

Liens d'un objet, supprimés avec lui :

| Table | Colonnes | Description |
|---|---|---|
| `item_slots` | `item_id`, `slot_id` (→ `equipment_slots`, cascade, indexée) | emplacements où il s'équipe ; aucun : il ne s'équipe pas |
| `item_modifiers` | `item_id`, `stat_id` (→ `stat_definitions`, cascade, indexée), `position`, `ranks` (±10), `value` (±1 000 000) | effet sur une statistique tant qu'il est équipé : rangs gagnés ou perdus, valeur interne ajoutée |
| `item_grants` | `item_id`, `ability_id` (→ `ability_definitions`, cascade, indexée), `position` | capacités conférées tant qu'il est équipé |
| `item_variants` | `item_id`, `rarity_id` (→ `item_rarities`, cascade, indexée), `name`, `value`, `effects`, `fixed_modifiers` | une autre rareté où il existe ; ce qui est vide, `NULL` ou non fixé se calcule |
| `variant_modifiers` | `item_id`, `rarity_id`, `stat_id`, `position`, `ranks`, `value` | effets d'une variante fixés à la main (`fixed_modifiers` vrai) |
| `variant_grants` | `item_id`, `rarity_id`, `ability_id`, `position` | capacités conférées en plus par une variante |

`inventory_entries` — inventaire de chaque personnage, dans l'ordre choisi :

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | UUID v7 |
| `character_id` | TEXT | → `characters`, cascade, indexée avec `position` | personnage |
| `item_id` | TEXT | → `item_definitions`, cascade, indexée | objet |
| `rarity_id` | TEXT | → `item_rarities`, mise à `NULL`, indexée, facultatif | rareté de l'exemplaire ; `NULL` : celle de l'objet |
| `quality_id` | TEXT | → `item_qualities`, mise à `NULL`, indexée, facultatif | sa qualité ; `NULL` : ordinaire |
| `used` | INTEGER | 0 à 1 000, défaut 0 | charges dépensées |
| `position` | INTEGER | | rang dans l'inventaire |
| `quantity` | INTEGER | 1 à 1 000 000 | exemplaires |
| `note` | TEXT | défaut `''` | note (500 caractères max.) |
| `slot_id` | TEXT | → `equipment_slots`, mise à `NULL`, indexée, facultatif | emplacement où l'entrée est équipée ; `NULL` : dans les possessions |
| `updated_at` | TEXT | | dernière modification |

- **Limites** : 1 000 objets par campagne, 200 entrées par inventaire,
  30 emplacements, 12 raretés, 20 qualités, 20 effets sur les statistiques et
  20 capacités conférées par objet (`jdr-core`, `inventory.rs`, `rarity.rs`).
- **Emplacements par défaut** : Tête, Torse, Jambes, Pieds, Mains, Main
  principale, Main secondaire (un objet chacun) et Accessoires (quatre), créés
  avec chaque campagne, et par la migration pour les campagnes existantes. Le
  MJ les renomme, les réordonne, en ajoute ou en retire.
- **Équipement** : une entrée ne s'équipe qu'à un emplacement que son objet
  accepte, dans la limite de sa capacité. Quand le MJ retire un emplacement,
  réduit sa capacité ou change les emplacements d'un objet, les entrées qui
  n'y ont plus leur place retournent dans les possessions, les premières de
  l'inventaire gardant la leur.
- **Effets** : tant qu'il est équipé, un objet déplace le rang d'une
  statistique dans son échelle (sans en dépasser les extrémités ; une
  statistique non évaluée le reste), ajoute sa valeur interne et confère ses
  capacités au personnage qui ne les a pas déjà. Une entrée compte une fois,
  quelle que soit sa quantité. Rien de tout cela n'est écrit : les effets sont
  recalculés à chaque lecture (`equipment_effects`), et le rang saisi par le
  MJ ne change pas.
- **Raretés et qualités** : un exemplaire est un objet, une rareté, une qualité
  et des charges dépensées ; ses bonus, sa valeur et son nom sont calculés à la
  lecture (`ItemDefinition::at`). Un bonus est multiplié par le rapport entre
  la rareté de l'exemplaire et celle de l'objet, puis par la qualité, et
  arrondi une seule fois ; un malus ne change pas. Après chaque changement de
  raretés ou d'objet, `settle_rarities` remet la base d'accord : un objet sans
  rareté prend la plus courante, un exemplaire d'une rareté où l'objet
  n'existe plus revient à celle de l'objet.
- **Charges** : en user une sur une entrée de plusieurs exemplaires la scinde :
  elle garde celui qui a servi, les autres passent dans une entrée à part.
- **Joueurs** : ils voient leur inventaire (illustrations comprises), les
  emplacements et l'effet de leur équipement sur les rangs, jamais les valeurs
  internes ni la valeur interne d'un effet. Si le MJ leur ouvre le champ
  `inventory`, ils réordonnent, équipent, annotent, utilisent ou jettent ; le
  serveur rapproche leur liste de la base (`merge_player_inventory`) : jamais
  plus d'exemplaires qu'avant, jamais un objet de quête en moins.
- **Don** : donner un objet ajoute les exemplaires à une entrée du même objet,
  de même rareté et de même qualité, neuve, non équipée et sans note, sinon
  crée une entrée en fin d'inventaire.
- **Transfert** : chaque objet est retrouvé dans la campagne d'arrivée par sa
  catégorie et son nom (sans tenir compte de la casse), ou y est recopié avec
  son illustration, ses emplacements, effets et capacités retrouvés par leur
  nom ; l'entrée reste équipée si l'emplacement du même nom l'accepte. Sa
  rareté est celle du même nom, sinon du même rang, si l'objet y existe. Les
  objets qui ne trouvent pas de place dans un catalogue plein sont laissés.
- **Export** : emplacements, catalogue (illustrations comprises, dans
  `images`) et inventaire de chaque personnage, dans son ordre et avec ses
  emplacements d'équipement.

### Commerce : `currencies`, `character_purses`, `stalls`, `stall_offers`, `stall_stock`

Migration `0022_trade.sql`. Valeurs et acomptes sont **en centièmes**, dans
l'unité de la valeur des objets.

`currencies` — monnaies de la campagne :

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | UUID v7 (v4 pour celles que la migration a créées) |
| `campaign_id` | TEXT | → `campaigns`, cascade, indexée avec `position` | campagne |
| `position` | INTEGER | | ordre d'affichage |
| `name`, `symbol` | TEXT | non vides | nom (40 caractères max.) et abréviation (6 max.), uniques dans la campagne sans tenir compte de la casse |
| `value` | INTEGER | facultatif, 1 à 100 000 000 | ce que vaut une pièce ; `NULL` : hors du change, aucun marchand ne l'accepte |

`character_purses` — `character_id` (→ `characters`, cascade), `currency_id`
(→ `currencies`, cascade, indexée), `coins` (1 à 1 000 000 000) ; clé primaire
sur les deux premières. Pas de ligne : pas de pièces.

`stalls` — étal d'un PNJ, un au plus par personnage :

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `character_id` | TEXT | clé primaire → `characters`, cascade | le marchand |
| `open` | INTEGER | 0 ou 1 | les joueurs y font affaire |
| `slots` | INTEGER | 1 à 50 | objets tirés à chaque réassort |
| `adjustment` | INTEGER | −90 à 1 000 | ajustement des prix de vente, en pour cent |
| `max_rarity_id` | TEXT | → `item_rarities`, mise à `NULL` (aussitôt remplacée par la rareté voisine, plus courante), indexée, facultatif | rien de plus rare au réassort |
| `buys`, `resells` | INTEGER | 0 ou 1 | il rachète ; ce qu'il rachète rejoint l'étal |
| `buy_percent` | INTEGER | 1 à 200 | part de la valeur qu'il donne |
| `buy_categories` | TEXT | JSON, défaut `[]` | catégories rachetées ; vide : toutes |
| `reserves` | INTEGER | 0 ou 1 | les joueurs peuvent réserver |
| `deposit_percent` | INTEGER | 0 à 100 | acompte, en part du prix |
| `restocked_at` | TEXT | facultatif | dernier réassort |
| `updated_at` | TEXT | | dernière modification des réglages |

`stall_offers` — son catalogue : `character_id` (→ `stalls`, cascade), `item_id`
(→ `item_definitions`, cascade, indexée), `position`, `max_quantity` (1 à
1 000) ; clé primaire sur les deux premières.

`stall_stock` — ce qu'il vend maintenant :

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | UUID v7 |
| `character_id` | TEXT | → `stalls`, cascade, indexée avec `position` | l'étal |
| `item_id` | TEXT | → `item_definitions`, cascade, indexée | l'objet |
| `rarity_id`, `quality_id` | TEXT | → `item_rarities`, `item_qualities`, mises à `NULL`, indexées, facultatifs | comme pour une entrée d'inventaire |
| `position` | INTEGER | | rang sur l'étal |
| `quantity` | INTEGER | 1 à 1 000 000 | exemplaires |
| `reserved_for` | TEXT | → `characters`, mise à `NULL`, indexée, facultatif | pour qui l'exemplaire est mis de côté |
| `deposit` | INTEGER | défaut 0 | acompte versé, déduit du prix à l'achat |

- **Limites** : 10 monnaies par campagne, 100 lots par étal (`jdr-core`,
  `trade.rs`). La plus petite pièce divise toutes les autres : un marchand peut
  toujours rendre la monnaie.
- **Prix** : jamais écrits. Celui d'un lot est la valeur de l'exemplaire
  (rareté et qualité comprises), ajustée puis arrondie à la pièce supérieure ;
  un rachat est une part de cette valeur, sans l'ajustement, arrondie à
  l'inférieure. Un objet entamé vaut la part des charges qui lui reste.
- **Affaires** : fiche et étal sont réservés dès le début de la transaction,
  puis tout est relu et vérifié (prix vu par le client compris) avant d'écrire.
  Pièces et objets bougent ensemble ou pas du tout.
- **Payer** : d'abord les plus grosses pièces qui tiennent dans le prix, puis
  une pièce plus grosse dont la monnaie est rendue. La bourse perd exactement
  le prix.
- **Réserver** détache un exemplaire dans un lot à part, que le réassort laisse
  en place. Le joueur qui renonce perd son acompte ; si c'est le MJ qui annule,
  retire l'objet, l'étal, ou transfère le client, l'acompte est rendu.
- **Joueurs** : ils voient les étals ouverts des PNJ révélés, les lots qui ont
  un prix, et « réservé » sans savoir pour qui ; ni catalogue, ni réglages.
- **Transfert** : la bourse suit le personnage. Chaque monnaie est retrouvée
  par son nom ; les autres sont changées selon leur valeur, et ce qui ne peut
  pas l'être est laissé. Étal et réservations restent en arrière.
- **Modèles** : une copie reçoit la bourse et l'étal du modèle, sans ses
  réservations.

### Journal : `journal_entries`

Journal de chaque personnage, et celui de toute la table :

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | UUID v7 : l'ordre des identifiants est l'ordre d'écriture |
| `campaign_id` | TEXT | → `campaigns`, cascade, indexée avec `id` | campagne |
| `character_id` | TEXT | → `characters`, cascade, indexée avec `id`, facultatif | journal où figure l'entrée ; `NULL` : celui de toute la table |
| `author_id` | TEXT | → `users`, mise à `NULL`, indexée | auteur, s'il existe encore |
| `author_name` | TEXT | | nom de l'auteur **au moment où il l'a écrite** |
| `by_game_master` | INTEGER | 0 ou 1 | publication du MJ |
| `category` | TEXT | `discovery` \| `encounter` \| `objective` \| `quest` \| `information` \| `relation` \| `note` | découverte, rencontre, objectif, quête, information, relation, note |
| `title` | TEXT | non vide | titre (120 caractères max.) |
| `body` | TEXT | défaut `''` | texte (10 000 caractères max.) |
| `visibility` | TEXT | `private` \| `public`, défaut `private` | qui la lit (voir ci-dessous) |
| `status` | TEXT | `open` \| `succeeded` \| `failed`, défaut `open` | état d'un objectif ou d'une quête : en cours, réussite, échec ; `open` pour les autres |
| `created_at`, `updated_at` | TEXT | | écriture, dernière modification |

Une entrée sans personnage est forcément une publication publique du MJ
(contrainte `CHECK`).

- **Lecture** : une entrée **publique** est lue par le MJ et par tous les
  joueurs acceptés ; une entrée **privée** n'est lue que par son auteur et,
  pour une publication du MJ, par le joueur à qui le personnage est confié.
  Le MJ ne lit donc pas les notes privées des joueurs. Le filtre est dans la
  requête (`JournalReader`) ; les règles du cœur (`readable_by_game_master`,
  `readable_by_player`) disent la même chose, et un test vérifie qu'elles
  s'accordent.
- **Notes et personnages** : une note appartient à celui qui l'écrit. Quand
  un personnage change de joueur, le nouveau lit les publications que le MJ
  lui a adressées et les notes publiques, pas les notes privées de l'ancien ;
  l'ancien ne lit plus que ce qui est public.
- **Écriture** : le MJ publie dans le journal d'un personnage ou dans celui de
  la table, modifie et retire ses publications, et retire les notes publiques
  des joueurs (sans pouvoir les modifier). Un joueur écrit dans le journal des
  personnages qui lui sont confiés, et modifie ou supprime ses propres notes.
- **Limites** : 500 entrées par journal de personnage, 500 publications dans
  celui de la table (`jdr-core`, `journal.rs`).
- **Transfert** : le journal suit le personnage dans la campagne d'arrivée
  (les deux sont au même MJ).
- **Historique** : les publications du MJ et ses retraits y sont notés ; les
  notes des joueurs, jamais.
- **Export** : ce que lit le MJ (ses publications et les notes publiques des
  joueurs), du plus ancien au plus récent ; jamais les notes privées des
  joueurs. À l'import, `author_id` reste vide (les comptes ne suivent pas) et
  `author_name` garde le nom ; `by_game_master` laisse au MJ qui importe la
  main sur les publications du MJ.

### Musique d'ambiance : `campaign_music`, `campaign_ambiance`

Les musiques que le MJ apporte à sa campagne (migration `0020_music.sql`,
qui remplace la banque de pistes autrefois livrée avec l'interface) :

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | UUID v7 |
| `campaign_id` | TEXT | → `campaigns`, cascade ; indexée avec `created_at` | campagne |
| `title` | TEXT | non vide, 80 caractères au plus (validé par `jdr-core`) | titre affiché |
| `format` | TEXT | `mp3`, `ogg`, `wav`, `flac`, `m4a`, `webm` | format reconnu au contenu, pas à l'extension |
| `byte_size` | INTEGER (BIGINT) | > 0, 50 Mo au plus | poids |
| `sha256` | TEXT | | empreinte (en-tête `ETag`) |
| `data` | BLOB (BYTEA) | | le fichier |
| `created_at` | TEXT | | date d'ajout (ordre d'affichage) |

- Au plus 100 musiques et 300 Mo par campagne : elles sont dans chaque
  sauvegarde.
- Le fichier se lit par plages (`substr`), pour les requêtes `Range` des
  navigateurs.

La musique que le MJ fait entendre à sa table, une à la fois
(`campaign_ambiance`) :

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `campaign_id` | TEXT | clé primaire, → `campaigns`, cascade | campagne |
| `music_id` | TEXT | → `campaign_music`, cascade ; indexée | musique diffusée |
| `started_at` | TEXT | | moment où le MJ l'a lancée |

- **Pas de ligne** : aucune musique. Le MJ en choisit une autre : la ligne est
  remplacée ; il relance la même : elle repart du début (`started_at` change).
  Retirer la musique diffusée la coupe.
- **Accès au fichier** : le MJ de la campagne, toutes ; un joueur accepté,
  seulement celle qui est diffusée.
- **Synchronisation** : chaque appareil joue la piste en boucle à la position
  `(maintenant − started_at) modulo durée` ; tous entendent à peu près le même
  passage sans échanger de flux audio.
- **Lecture** : le MJ, et les joueurs acceptés avec la vue de la campagne.
- **Historique** : l'ajout et le retrait d'une musique y sont notés, pas le
  choix de la musique diffusée (un état du moment).
- **Export** : ni les musiques (trop lourdes pour le fichier d'export ; elles
  restent dans les sauvegardes) ni la musique diffusée.

### Univers et cartes : `location_types`, `locations`, `location_neighbors`, `maps`, `map_tiles`, `map_layers`, `map_elements`, `map_fog_players`

**Types de lieux** (`location_types`), propres à chaque campagne, dans l'ordre
choisi par le MJ (50 au plus). Une campagne neuve reçoit une hiérarchie
d'exemple, de « Univers » à « Pièce » ; la migration l'a donnée aux campagnes
existantes.

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | identifiant |
| `campaign_id` | TEXT | → `campaigns`, cascade, indexée avec `position` | campagne |
| `position` | INTEGER | | rang dans la liste |
| `name` | TEXT | non vide | nom (40 caractères max.) |
| `icon` | TEXT | défaut `''` | icône (4 caractères max.) |
| `created_at`, `updated_at` | TEXT | | création, modification |

**Lieux** (`locations`) : un arbre de 30 niveaux au plus, 5 000 lieux par
campagne.

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | identifiant |
| `campaign_id` | TEXT | → `campaigns`, cascade, indexée avec `position` | campagne |
| `parent_id` | TEXT | → `locations`, cascade, indexée, facultatif | lieu qui le contient ; `NULL` : à la racine |
| `position` | INTEGER | | rang parmi les lieux du même parent |
| `type_id` | TEXT | → `location_types`, mise à `NULL`, indexée, facultatif | type |
| `name` | TEXT | non vide | nom (120 caractères max.) |
| `image_id` | TEXT | → `assets`, mise à `NULL`, indexée, facultatif | image |
| `details` | TEXT | JSON, défaut `'{}'` | fiche : description, histoire, géographie, population, gouvernement, faction dominante, ressources, niveau de danger, PNJ présents, événements |
| `revealed` | INTEGER | 0 ou 1, défaut 0 | connu des joueurs |
| `player_fields` | TEXT | JSON, défaut `["image","description"]` | rubriques que les joueurs lisent quand le lieu est connu |
| `created_at`, `updated_at` | TEXT | | création, modification |

**Voisins** (`location_neighbors`) : relation symétrique, chaque paire rangée
une fois (`location_a < location_b`, contrainte `CHECK`), avec une précision
commune (`note`, 200 caractères max.) ; 50 voisins au plus par lieu. Les deux
colonnes renvoient à `locations`, en cascade.

**Cartes** (`maps`), 500 au plus par campagne :

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | identifiant |
| `campaign_id` | TEXT | → `campaigns`, cascade, indexée | campagne |
| `location_id` | TEXT | → `locations`, cascade, indexée, facultatif | lieu dont c'est la carte |
| `name` | TEXT | non vide | nom (120 caractères max.) |
| `width`, `height` | INTEGER | 64 à 16 384 | dimensions en pixels ; celles de l'image de fond quand il y en a une |
| `background` | TEXT | `none` \| `uploading` \| `ready`, défaut `none` | fond : aucun, en cours d'envoi, prêt |
| `background_color` | TEXT | défaut `#e8dcc0` | couleur sous le fond |
| `grid`, `scale` | TEXT | JSON | grille (genre, taille, couleur, opacité) et échelle (ce que vaut une case) |
| `shown_to_players` | INTEGER | 0 ou 1, défaut 0 | les joueurs y ont accès |
| `fog` | INTEGER | 0 ou 1, défaut 1 | brouillard de guerre actif |
| `fog_group` | BLOB | défaut vide | cellules révélées à tout le groupe, un bit par cellule |
| `created_at`, `updated_at` | TEXT | | création, modification |

**Tuiles du fond** (`map_tiles`) : clé `(map_id, level, x, y)` ; `level` est
le niveau de détail (0 : pleine résolution, chaque niveau divise par deux),
`x` et `y` la colonne et la ligne ; `asset_id` renvoie à l'image (`assets`, en
cascade, indexée). Une tuile mesure 512 pixels, moins sur les bords droit et
bas. Un fond est envoyé tuile par tuile (`background = 'uploading'`), puis
déclaré prêt quand toutes sont là ; le retirer, le remplacer ou supprimer la
carte supprime ses images.

**Calques** (`map_layers`), du dessous au-dessus (`position`, indexée avec
`map_id`), 30 au plus par carte, exactement un de brouillard :

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | identifiant |
| `map_id` | TEXT | → `maps`, cascade | carte |
| `position` | INTEGER | | rang, du dessous au-dessus |
| `kind` | TEXT | `geography` \| `borders` \| `politics` \| `territories` \| `factions` \| `places` \| `npcs` \| `characters` \| `events` \| `fog` \| `custom` | genre |
| `name` | TEXT | non vide | nom (40 caractères max.) |
| `visible` | INTEGER | 0 ou 1, défaut 1 | affiché dans l'éditeur |
| `locked` | INTEGER | 0 ou 1, défaut 0 | protégé des modifications |
| `shown_to_players` | INTEGER | 0 ou 1, défaut 1 | montré aux joueurs |

**Éléments** (`map_elements`), 5 000 au plus par carte :

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | identifiant |
| `map_id` | TEXT | → `maps`, cascade, indexée avec `position` | carte |
| `layer_id` | TEXT | → `map_layers`, cascade, indexée | calque (pas celui du brouillard) |
| `position` | INTEGER | | ordre d'affichage dans la carte |
| `kind` | TEXT | `zone` \| `territory` \| `forest` \| `mountain` \| `border` \| `road` \| `river` \| `city` \| `village` \| `dungeon` \| `marker` \| `character` \| `label` | genre : zone, tracé ou symbole |
| `points` | TEXT | JSON `[[x, y], …]` | géométrie, en pixels de la carte (2 000 points au plus) |
| `label`, `description` | TEXT | défaut `''` | nom affiché (80 caractères max.), description (2 000 max.) |
| `color` | TEXT | | couleur `#rrggbb` |
| `size` | REAL | | taille du symbole, épaisseur du trait ou corps du texte |
| `rotation` | REAL | défaut 0 | en degrés |
| `opacity` | INTEGER | 0 à 100, défaut 100 | opacité |
| `location_id` | TEXT | → `locations`, mise à `NULL`, indexée, facultatif | lieu représenté |
| `target_map_id` | TEXT | → `maps`, mise à `NULL`, indexée, facultatif | carte plus détaillée qu'il ouvre |
| `character_id` | TEXT | → `characters`, mise à `NULL`, indexée, facultatif | personnage représenté (pion) |
| `secret` | INTEGER | 0 ou 1, défaut 0 | caché aux joueurs, quel que soit son calque |
| `created_at`, `updated_at` | TEXT | | création, modification |

**Brouillard propre à un joueur** (`map_fog_players`) : clé `(map_id,
user_id)`, deux masques de bits, `revealed` (révélé à lui seul) et `hidden`
(masqué pour lui seul). Un joueur voit `fog_group ∪ revealed − hidden`.

- **Cellules** : la carte est découpée en cellules carrées, 256 au plus sur le
  grand côté et de 8 pixels au moins, lues ligne par ligne (`jdr-core`,
  `fog.rs`). Changer les dimensions d'une carte efface son brouillard.
- **Supprimer** un lieu supprime ses sous-lieux, leurs cartes et leurs
  images ; les éléments qui le représentaient perdent ce lien. Supprimer une
  carte supprime ses tuiles, calques, éléments et brouillards ; les éléments
  qui l'ouvraient perdent ce lien.
- **Lecture par un joueur** : le serveur ne lui envoie que les lieux connus
  (et leurs rubriques montrées), les cartes montrées, et sur une carte les
  calques montrés, les éléments non secrets et les tuiles qui touchent une
  cellule qu'il voit.
- **Historique** : types de lieux, lieux (création, modification,
  déplacement, suppression), cartes (création, réglages, fond, calques,
  suppression). Les éléments et le brouillard n'y sont pas notés : ils
  changent sans cesse en cours de partie.
- **Export** : tout, sauf le brouillard propre à chaque joueur (voir
  [EXPORT_FORMAT.md](EXPORT_FORMAT.md)).

### Monde vivant : `factions`, `faction_members`, `faction_territories`, `faction_relations`, `faction_relation_witnesses`, `character_bonds`, `world_events`, `world_event_links`, `world_simulations`

Habitants du monde, politique et chronique (migration `0014_society.sql`). Les
PNJ, créatures et adversaires sont des personnages (table `characters`,
colonnes de rôle ci-dessus) : ils ont la même fiche que ceux des joueurs.

**`factions`** : royaumes, guildes, religions…

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | UUID v7 |
| `campaign_id` | TEXT | → `campaigns`, cascade | campagne |
| `name` | TEXT | non vide | nom (120 caractères max.) |
| `kind` | TEXT | `kingdom` \| `empire` \| `guild` \| `organization` \| `army` \| `religion` \| `noble_house` \| `people` \| `civilization` \| `corporation` \| `criminal` \| `other` | genre |
| `emblem_id` | TEXT | → `assets`, mise à `NULL` | emblème |
| `details` | TEXT | JSON, défaut `'{}'` | description, histoire, ressources, objectifs, notes du MJ (`FactionDetails`) |
| `leader_id` | TEXT | → `characters`, mise à `NULL` | dirigeant |
| `power`, `stability` | INTEGER | 0 à 100, défaut 50 | jauges, lues et changées par les événements |
| `revealed` | INTEGER | 0 ou 1 | connue des joueurs |
| `created_at`, `updated_at` | TEXT | | |

- **`faction_members`** (`faction_id`, `character_id`, `position`, `role`) :
  membres dans l'ordre choisi, un rôle libre de 80 caractères. Un modèle de
  personnage n'est membre de rien.
- **`faction_territories`** (`location_id` clé primaire, `faction_id`) : les
  lieux d'une faction ; **un lieu n'a qu'un maître**, la clé primaire le
  garantit.
- **`faction_relations`** : une ligne par paire, `faction_a < faction_b`
  (contrainte `CHECK`) ; `standing` est la vérité, `official` la façade
  facultative, `value` une valeur interne facultative (−100 à 100), `secrecy`
  `public`, `secret` ou `gm_only`. **`faction_relation_witnesses`** : les
  personnages qui connaissent la vérité d'une relation secrète.
- **`character_bonds`** : liens **orientés** entre deux personnages
  distincts (`from_id` éprouve `kind` envers `to_id`), intensité de 1 à 5,
  `secrecy` `public`, `private` (connu des intéressés) ou `gm_only` ; un lien
  de chaque genre au plus par paire orientée (`UNIQUE`).

**`world_events`** : la chronique.

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | UUID v7 |
| `campaign_id` | TEXT | → `campaigns`, cascade ; indexée avec `created_at` | campagne |
| `kind` | TEXT | non vide | genre (`war_declared`, `coup`, `crisis`…) ; un code inconnu se lit `other` |
| `title`, `description`, `date` | TEXT | titre non vide | titre (160), récit (10 000), date libre dans le monde (80) |
| `public` | INTEGER | 0 ou 1 | dans la chronique des joueurs |
| `effects` | TEXT | JSON, défaut `'[]'` | liste d'`AppliedEffect` : l'effet, et l'état qu'il a remplacé s'il est appliqué |
| `status` | TEXT | `proposed` \| `applied` \| `narrative` \| `cancelled` \| `rejected` | état |
| `origin` | TEXT | `gm` \| `simulation` | auteur |
| `rule`, `turn` | TEXT, INTEGER | facultatifs | règle et tour de la simulation qui l'a proposé |
| `created_at`, `updated_at` | TEXT | | |

- **`world_event_links`** (`event_id`, `position`, et exactement un de
  `faction_id`, `location_id`, `character_id`) : ce que concerne
  l'événement ; les cibles de ses effets y figurent toujours. Supprimer une
  faction, un lieu ou un personnage retire le lien ; les effets qui le
  nommaient restent dans le JSON et ne peuvent plus être annulés.
- **Appliquer** un événement change le monde et note, pour chaque effet,
  l'état trouvé ; **annuler** le rétablit, dans la même transaction, et refuse
  si quelque chose a changé depuis (le message nomme l'effet en cause). Un
  événement appliqué ne se supprime pas et ses effets ne se modifient pas.

**`world_simulations`** : une ligne par campagne dont la simulation a été
réglée ; sans ligne, les réglages par défaut (hors service).

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `campaign_id` | TEXT | clé primaire, → `campaigns`, cascade | campagne |
| `settings` | TEXT | JSON | `SimulationSettings` : en service, suspendue, intervalle, application automatique, événements par tour, plafond des événements en attente, chance de chaque règle, événements personnalisés |
| `turn` | INTEGER | ≥ 0 | tours joués |
| `scheduled_since` | TEXT | facultatif | depuis quand les tours automatiques courent (mise en service, reprise, nouvel intervalle, import) ; `NULL` s'ils ne courent pas |
| `last_tick_at` | TEXT | facultatif | dernier tour joué |
| `updated_at` | TEXT | | |

- Le serveur regarde **toutes les 5 minutes** (et à son démarrage) quelles campagnes ont un tour dû
  (dernier tour ou `scheduled_since`, plus l'intervalle) et le joue. Un tour
  vérifie le numéro lu avant de simuler : deux tours concurrents n'en font
  qu'un. Plus de tour automatique tant que `max_pending` événements attendent
  une décision.
- **Ce que voit un joueur** est calculé par `jdr-core` (`player_society`,
  `player_chronicle`) : factions révélées, PNJ et créatures révélés,
  relations publiques (leur façade) et celles que ses personnages
  connaissent (la vérité), liens publics et ceux de ses personnages,
  événements publics, avec seulement les éléments qu'il connaît.
- **Historique** : factions, relations, liens, événements (création,
  modification, décision, suppression), réglages de la simulation et chaque
  tour joué (avec le nombre d'événements proposés).
- **Export** : tout (voir [EXPORT_FORMAT.md](EXPORT_FORMAT.md#society)).

### Magie et états : `magic_schools`, `spells`, `character_schools`, `character_spells`, `state_definitions`, `state_modifiers`, `character_states`

Écoles de magie, sorts, états personnalisés (migration `0016_magic.sql`, qui
ajoute aussi `ranks.condition`).

**Règles en JSON.** Les conditions (accès à une école, conditions d'un sort,
d'un rang) et les formules de jet sont gardées en texte JSON dans l'enveloppe
versionnée du moteur `jdr-rules` : `{"version": 1, "rule": {…}}`. Elles
désignent statistiques, rangs, compétences, écoles, objets et états par leur
identifiant ; une chose supprimée depuis rend le test qui la désigne
impossible à remplir. Une règle d'une version plus récente que le programme
fait refuser la lecture (message clair) plutôt que d'être mal comprise.

| Table | Colonnes | Description |
|---|---|---|
| `magic_schools` | `id`, `campaign_id` (cascade), `name` (non vide), `family`, `description`, `origin`, `rules`, `image_id` (→ `assets`, mise à `NULL`), `scale_id` (→ `rank_scales`, indexée), `stat_id` (→ `stat_definitions`, mise à `NULL`), `access` (condition JSON ou `NULL`), `access_note`, dates | école ; `scale_id` : échelle de maîtrise (`NULL` : sans maîtrise) ; `stat_id` : statistique dont dépend la magie (`NULL` : aucune) |
| `spells` | `id`, `campaign_id` (cascade), `school_id` (→ `magic_schools`, cascade), `name` (non vide), `icon`, `description`, `rank_id` (→ `ranks`, mise à `NULL`), `cost`, `range_text`, `duration`, `casting_time`, `effect`, `roll` (formule JSON ou `NULL`), `conditions` (condition JSON ou `NULL`), `restrictions`, dates | sort ; `rank_id` : maîtrise requise dans l'échelle de l'école |
| `character_schools` | `character_id`, `school_id` (cascade, clé primaire), `rank_id` (mise à `NULL`), `value`, `updated_at` | école pratiquée et maîtrise |
| `character_spells` | `character_id`, `spell_id` (cascade, clé primaire), `position`, `note`, `updated_at` | sort connu |
| `state_definitions` | `id`, `campaign_id` (cascade), `kind` (`ailment`, `blessing`, `curse`, `other`), `name` (non vide), `icon`, `color`, `description`, `duration`, dates | état |
| `state_modifiers` | `state_id`, `stat_id` (cascade, clé primaire), `position`, `ranks` (±10), `value` (±1 000 000) | effet d'un état sur une statistique |
| `character_states` | `character_id`, `state_id` (cascade, clé primaire), `position`, `note`, `updated_at` | état posé sur un personnage |

- **Limites** (vérifiées par `jdr-core`) : 100 écoles et 2 000 sorts par
  campagne, 200 états ; 50 écoles, 300 sorts et 30 états par personnage.
- **Départ** : une campagne créée reçoit les 17 écoles du cahier des charges
  (Feu, Eau, Glace, Foudre, Terre, Vent, Lumière, Ténèbres, Magie sacrée,
  Nécromancie, Magie temporelle, Magie spatiale, Magie spirituelle,
  Invocation, Illusion, Transmutation, Alchimie), chacune liée à la
  statistique proposée pour elle (l'Intelligence pour le Feu…) si la campagne
  en a une de ce nom, avec la première échelle de rangs pour maîtrise, et 6
  états (Empoisonné, Épuisé, Effrayé, Blessé, Béni, Invisible), sans effet
  chiffré.
- **Échelle** : une échelle utilisée par une école ne se supprime pas ;
  changer l'échelle d'une école efface la maîtrise des personnages et le rang
  requis de ses sorts.
- **Transfert** d'un personnage vers une autre campagne : écoles, sorts et
  états sont reportés vers ceux **de même nom** de la campagne d'arrivée
  (sans tenir compte de la casse pour les lettres non accentuées : `lower()`
  de SQLite ignore les accents), le reste est abandonné.
- **Historique** : écoles, sorts et états (création, modification,
  suppression, ajout de ceux de départ), magie et états d'un personnage.
- **Export** : tout (voir [EXPORT_FORMAT.md](EXPORT_FORMAT.md#rules)).

### `change_log`

Historique des modifications importantes : qui a fait quoi, et quand.

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | UUID v7 : l'ordre des identifiants est l'ordre chronologique |
| `campaign_id` | TEXT | → `campaigns`, cascade ; `NULL` permis | campagne concernée ; `NULL` pour le journal du serveur |
| `actor_id` | TEXT | → `users`, mise à `NULL` | auteur, s'il existe encore ; `NULL` pour le serveur lui-même |
| `actor_name` | TEXT | | nom de l'auteur **au moment des faits** |
| `action` | TEXT | non vide | code stable de l'action (`character_created`, `backup_restored`…) |
| `subject` | TEXT | défaut `''` | ce qui est touché : nom du personnage, de la séance, du joueur… |
| `detail` | TEXT | défaut `''` | précision : nouvel état, nom du joueur, campagne d'arrivée… |
| `created_at` | TEXT | indexée | date de l'action |

Index : `(campaign_id, id)` pour lire l'historique d'une campagne page par page
(du plus récent au plus ancien, `id <` dernier identifiant vu), `created_at`
pour la règle des sauvegardes automatiques.

- **Ce qui est noté** : création, modification et suppression d'une campagne,
  de ses personnages et de ses séances ; changements d'état ; arrivées, départs,
  refus et exclusions de joueurs ; attribution, choix et transfert de
  personnages ; images ; code d'accès ; règles de lancer ; échelles de rangs
  et statistiques, rangs des personnages ; compétences et capacités ; objets,
  emplacements, dons et inventaires ; publications du journal et leurs
  retraits ; types de lieux, lieux et cartes (pas les éléments dessinés ni le
  brouillard) ; export et import ;
  sauvegardes et restaurations. Les codes d'action et leurs libellés sont dans
  `jdr-core::history`.
- **Ce qui ne l'est pas** : le contenu des textes (une description modifiée est
  notée « informations modifiées », sans l'avant ni l'après), les connexions,
  les lectures. Les textes notés sont coupés à 300 caractères.
- **Écriture** : juste après la modification, hors de sa transaction, sans
  jamais la faire échouer (voir TECHNICAL_DECISIONS.md, « Historique noté à
  côté des modifications »).
- **Journal du serveur** : les entrées sans campagne (sauvegardes,
  restaurations, suppressions de campagnes). Supprimer une campagne efface son
  historique et laisse une entrée dans ce journal.
- **Lecture** : réservée au MJ du serveur, par pages de 50.

### `campaign_packs`

Packs de ressources demandés par une campagne (migration `0015_packs.sql`).
Le contenu des packs n'est pas dans la base : ce sont les sous-dossiers de
`packs/`, dans le dossier de données ; le serveur en calcule les empreintes
BLAKE3 et les garde dans `packs/.index-jdr.json` (taille et date de chaque
fichier, pour ne relire que ce qui change).

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `campaign_id` | TEXT | → `campaigns`, cascade ; clé primaire avec `pack` | campagne |
| `pack` | TEXT | 1 à 200 caractères, indexée | nom du pack (nom de son dossier) |
| `position` | INTEGER | | ordre de téléchargement |

- Un joueur peut télécharger un fichier de pack s'il est **accepté** dans une
  campagne qui demande ce pack ; le MJ, tous. Seuls les chemins listés dans le
  manifeste du pack sont servis.
- Au plus 50 packs par campagne. Un pack retiré du dossier reste nommé ici,
  mais n'est plus proposé aux joueurs tant qu'il n'est pas revenu.
- Les packs ne font pas partie de l'export d'une campagne (ni leurs noms) : ce
  sont des fichiers, à copier avec le dossier `packs`.

### `notifications`

Messages courts du MJ à la table ou à un joueur (migration
`0018_notifications.sql`).

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | UUID v7 (l'ordre des identifiants est l'ordre d'envoi) |
| `campaign_id` | TEXT | → `campaigns`, cascade ; indexée avec `id` | campagne |
| `recipient_id` | TEXT | → `users`, cascade ; NULL : toute la table | joueur destinataire |
| `recipient_name` | TEXT | | son nom au moment de l'envoi |
| `text` | TEXT | non vide ; 280 caractères au plus, une ligne (validé par `jdr-core`) | message |
| `created_at` | TEXT | | date d'envoi |

- Le destinataire doit être un joueur **accepté** dans la campagne.
- Un joueur lit les messages adressés à toute la table et ceux qui lui sont
  adressés ; le MJ, tous.
- Au-delà de 200 par campagne, les plus anciens s'effacent.
- Les notifications ne font pas partie de l'export d'une campagne.

### `content_packs` et `campaign_content_packs`

Packs de contenu (règles et personnages à partager, voir
[PACK_FORMAT.md](PACK_FORMAT.md)), migration `0019_content_packs.sql`.

`content_packs` est la bibliothèque du serveur : le fichier tel qu'il a été
reçu, et de quoi le présenter sans le relire.

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `id` | TEXT | clé primaire | identifiant du pack (`pack.id` du fichier) |
| `name`, `version`, `author`, `description`, `license` | TEXT | nom non vide | manifeste |
| `contents` | TEXT | | ce que contient le pack, en JSON (nombre d'objets, de créatures…) |
| `byte_size` | INTEGER | > 0 | taille du fichier |
| `data` | BLOB (BYTEA) | | le fichier |
| `installed_at` | TEXT | | date d'ajout |

- Au plus 200 packs. Ranger un pack de même identifiant remplace l'ancien
  (nouvelle version).
- Un pack rangé est revérifié à chaque usage : une version antérieure du
  programme a pu le ranger.

`campaign_content_packs` note les packs ajoutés à une campagne (ou dont elle
est issue).

| Colonne | Type | Contraintes | Description |
|---|---|---|---|
| `campaign_id` | TEXT | → `campaigns`, cascade ; clé primaire avec `pack_id` | campagne |
| `pack_id` | TEXT | sans lien vers `content_packs` | pack |
| `name`, `version` | TEXT | | nom et version au moment de l'ajout |
| `applied_at` | TEXT | | date du dernier ajout |

- Un pack retiré de la bibliothèque reste noté ici, et ce qu'il a apporté
  reste dans la campagne : l'ajout copie, il ne lie pas.
- Ni la bibliothèque ni cette liste ne font partie de l'export d'une
  campagne ; les sauvegardes contiennent les deux.

## Sauvegardes

La base contient tout, images comprises. Les sauvegardes sont des **fichiers
SQLite complets**, quel que soit le moteur, rangés dans le dossier
`sauvegardes` du dossier de données ; la page « Sauvegardes » de l'espace MJ les
liste, les crée, les télécharge, les restaure et les supprime. Une sauvegarde
faite sur un moteur se restaure sur l'autre.

### Création

- **À chaud**, par `VACUUM INTO` sous SQLite : une copie cohérente et
  compacte, faite pendant que le serveur tourne. Les écritures attendent la fin
  de la copie, les lectures continuent. Le fichier n'est annoncé qu'après avoir
  vérifié qu'il existe et n'est pas vide.
- Sous PostgreSQL : un fichier SQLite neuf, au schéma actuel, reçoit chaque
  table, lue dans un même instantané (`REPEATABLE READ`) ; les écritures
  continuent pendant la copie. En cas d'échec, le fichier commencé est effacé.
- **Nom** : `jdr-tool-AAAAMMJJ-HHMMSS-mmm-<origine>.db` (date UTC), origine
  `auto`, `manuelle`, `avant-restauration` ou `avant-mise-a-jour`. Seuls les noms de cette forme
  exacte sont listés et acceptés par l'API : un nom ne peut pas désigner un
  autre fichier ni sortir du dossier.
- **Automatiques** : le serveur se demande toutes les 15 minutes (et dès son
  démarrage) si une sauvegarde est due, et en fait toujours une à sa fermeture
  s'il y a eu des changements. Elle est due s'il n'en existe aucune et qu'une
  campagne existe, ou si l'historique contient une modification plus récente
  que la dernière sauvegarde et que celle-ci a au moins 6 heures (sans délai à
  la fermeture). Les 10 plus récentes sont gardées.
- **Avant mise à jour** : quand une nouvelle version du programme va mettre à
  jour le schéma d'une base SQLite, une copie de la base telle qu'elle était
  est faite d'abord (`VACUUM INTO`), inscrite à l'historique du serveur. Si
  elle échoue, la base n'est pas touchée et le serveur ne démarre pas. Elle
  permet de revenir à la version précédente du programme, qui ne sait pas
  ouvrir une base mise à jour. Pas encore faite sous PostgreSQL : faire une
  sauvegarde avant de mettre le serveur à jour.
- **Manuelles**, **avant restauration** et **avant mise à jour** : gardées
  jusqu'à ce que le MJ les supprime.

### Restauration

1. Le fichier est vérifié **avant toute écriture**, ouvert en lecture seule :
   base SQLite lisible, intègre (`PRAGMA quick_check`), créée par JDR Tool
   (table `_sqlx_migrations`), dont chaque migration est connue de cette
   version avec la même empreinte. Sinon : refus expliqué (409).
2. Une sauvegarde « avant restauration » de l'état actuel est créée : la
   restauration peut être annulée en la restaurant à son tour.
3. Le fichier est recopié à part (`.restauration-en-cours.db`) et mis au schéma
   actuel : une sauvegarde d'une version plus ancienne se restaure.
4. Son contenu remplace celui de la base, table par table, dans **une seule
   transaction** : en cas d'échec, rien ne change. Le serveur n'a pas à
   s'arrêter. Sous SQLite, la copie est attachée (`ATTACH`), clés étrangères
   vérifiées à la fin (`defer_foreign_keys`) ; sous PostgreSQL, les tables sont
   vidées (`TRUNCATE`) puis remplies ligne par ligne, chaque valeur convertie au
   type de sa colonne, clés étrangères vérifiées à la fin (`SET CONSTRAINTS ALL
   DEFERRED`).
5. Les connexions en cours (`auth_sessions`, `login_codes`) sont gardées pour
   les personnes présentes dans la sauvegarde : le MJ qui restaure reste
   connecté.

La sauvegarde restaurée ne contient pas sa propre création : l'entrée « sauvegarde
créée » correspondante disparaît du journal, remplacée par « sauvegarde
restaurée ».

### Export et import d'une campagne

Une campagne seule s'exporte dans un fichier JSON documenté et versionné,
indépendant du moteur de base de données, qui s'importe sur n'importe quel
serveur : voir [EXPORT_FORMAT.md](EXPORT_FORMAT.md).
