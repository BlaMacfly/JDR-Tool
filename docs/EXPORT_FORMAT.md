# Format d'export d'une campagne

Une campagne exportée depuis JDR Tool (fiche de la campagne, onglet
« Campagne », panneau « Exporter ») tient dans **un seul fichier JSON**, images
comprises. Il s'importe sur n'importe quel serveur JDR Tool (espace MJ, bouton
« Importer »), où il crée une **nouvelle** campagne : rien n'est remplacé.

Le format est défini par `crates/jdr-core/src/export.rs` ; ce document le
décrit pour qui voudrait lire ou produire ces fichiers avec un autre outil.
Les [packs de contenu](PACK_FORMAT.md) (règles et personnages à partager
d'une campagne à l'autre) en reprennent les structures.

## En bref

- Encodage UTF-8, JSON standard ; extension proposée : `.jdrtool.json`.
- Dates : RFC 3339 (`2026-12-09T14:30:00Z`).
- Énumérations : codes en minuscules (`active`, `closed`…), listés plus bas.
- Images : base64 (alphabet standard, avec remplissage), rangées une seule fois
  par contenu et désignées par leur empreinte SHA-256 en hexadécimal minuscule.
- Les champs marqués « facultatif » peuvent manquer : ils prennent la valeur
  indiquée.

## Ce qui est exporté, et ce qui ne l'est pas

| Exporté | Pas exporté |
|---|---|
| informations de la campagne, notes privées du MJ comprises | les joueurs et leurs comptes |
| règles d'accès (adhésion, permissions des joueurs) | le code d'accès (un nouveau est tiré à l'import) |
| règles du jeu : échelles de rangs, statistiques, système hybride, compétences et capacités, emplacements d'équipement, objets (illustrations comprises), monnaies, lancers prédéfinis | à qui les personnages sont confiés (seul le nom du joueur est indiqué, à titre d'information) |
| personnages (fiche complète), notes du MJ comprises, et portraits | les identifiants internes (de nouveaux sont créés) |
| fiche de jeu de chaque personnage : rangs et valeurs, capacités et maîtrise, inventaire et équipement, bourse ; étal des PNJ (catalogue, stock, réservations) | les **notes privées des joueurs** dans le journal : elles restent à leur auteur |
| journal : publications du MJ (pour toute la table ou pour un personnage) et notes publiques des joueurs | les auteurs du journal en tant que comptes (seul leur nom reste) |
| séances (numéro, titre, état, dates), illustration | les lancers de dés effectués (un fil du moment, pas une donnée de la campagne) |
| historique de la campagne | les **musiques d'ambiance** du MJ (trop lourdes : gardez vos fichiers ; elles restent dans les sauvegardes) et celle qui est diffusée |
| univers : types de lieux, arbre des lieux (fiches, images, voisins, ce qui est montré aux joueurs) | le **brouillard propre à chaque joueur** (les joueurs ne voyagent pas avec la campagne) ; seul celui du groupe est exporté |
| cartes : réglages, fond en tuiles, calques, éléments, brouillard du groupe | un fond de carte dont l'envoi n'était pas terminé (la carte est exportée vierge) |
| rôle des personnages (PNJ, créatures, modèles, lieu où ils se trouvent), factions et emblèmes, relations, liens entre personnages | la date du prochain tour automatique (les tours reprennent à partir de l'import) |
| chronique du monde (effets compris, avec de quoi les annuler) et réglages de la simulation | |

Le fichier contient les **notes privées du MJ** : il se garde et se transmet
comme elles.

## Structure

```json
{
  "format": "jdr-tool/campagne",
  "version": 1,
  "exported_at": "2026-12-09T14:30:00Z",
  "generator": "JDR Tool 1.0.0",
  "campaign": { … },
  "rules": { … },
  "characters": [ … ],
  "sessions": [ … ],
  "journal": [ … ],
  "history": [ … ],
  "world": { … },
  "society": { … },
  "images": [ … ]
}
```

| Champ | Type | Description |
|---|---|---|
| `format` | texte | toujours `"jdr-tool/campagne"` |
| `version` | entier | version du format ; **1** aujourd'hui |
| `exported_at` | date | date de l'export |
| `generator` | texte, facultatif (`""`) | programme qui a écrit le fichier, à titre indicatif |
| `campaign` | objet | la campagne |
| `rules` | objet ou `null`, facultatif | ses règles du jeu ; absent : la campagne importée reçoit les règles par défaut |
| `characters` | liste, facultative (`[]`) | ses personnages |
| `sessions` | liste, facultative (`[]`) | ses séances |
| `journal` | liste, facultative (`[]`) | son journal, du plus ancien au plus récent |
| `history` | liste, facultative (`[]`) | son historique, du plus ancien au plus récent |
| `world` | objet ou `null`, facultatif | son univers et ses cartes ; absent : la campagne importée reçoit les types de lieux par défaut, sans lieu ni carte |
| `society` | objet ou `null`, facultatif | factions, relations, liens, chronique et simulation ; absent : rien de tout cela |
| `images` | liste, facultative (`[]`) | les images utilisées, chacune une fois |

### `campaign`

| Champ | Type | Description |
|---|---|---|
| `name` | texte | nom (1 à 120 caractères) |
| `description` | texte, facultatif | description et notes du MJ, privées (5 000 caractères max.) |
| `public_description` | texte, facultatif | présentation pour les joueurs (2 000 caractères max.) |
| `universe` | texte, facultatif | univers ou genre (120 caractères max.) |
| `status` | code | `preparation`, `active` ou `archived` |
| `access` | objet, facultatif | règles d'accès, voir ci-dessous |
| `illustration` | empreinte ou `null`, facultatif | illustration, parmi `images` |
| `created_at` | date | création de la campagne d'origine |

`access` :

| Champ | Type | Description |
|---|---|---|
| `join_policy` | code | `approval` (le MJ accepte chaque demande), `open` (entrée libre) ou `closed` |
| `players_see_party` | booléen | les joueurs voient le groupe |
| `players_choose_characters` | booléen, facultatif (`false`) | un joueur sans personnage peut en choisir un libre |
| `players_edit_characters` | booléen, facultatif (`false`) | un joueur peut modifier son personnage |
| `player_fields` | liste de codes, facultative | champs qu'il peut alors modifier (`name`, `race`, `health`… : voir `crates/jdr-core/src/sheet.rs`) ; absente : nom, concept, présentation et portrait ; un code inconnu est ignoré |

Sans `access`, les règles par défaut s'appliquent (demande acceptée par le MJ,
groupe visible, pas de choix ni de modification par les joueurs).

### Références par place

Les éléments des règles, les personnages, les lieux et les cartes se désignent
les uns les autres par leur **place** dans leur liste, en partant de 0 :
`"scale": 1` désigne la deuxième échelle de `rules.scales`, `"item": 0` le
premier objet de `rules.items`, `"character": 2` le troisième personnage de
`characters`, `"parent": 0` le premier lieu de `world.locations`. Une place qui
ne désigne rien fait refuser le fichier.

### `rules`

| Champ | Type | Description |
|---|---|---|
| `internal_values` | booléen, facultatif (`false`) | système hybride : les rangs ont des valeurs internes, cachées aux joueurs |
| `scales` | liste, facultative | échelles de rangs (10 au plus) |
| `stats` | liste, facultative | statistiques, dans l'ordre de la fiche (60 au plus) |
| `abilities` | liste, facultative | compétences et capacités (300 au plus) |
| `slots` | liste, facultative | emplacements d'équipement, dans l'ordre d'affichage (30 au plus) |
| `rarities` | liste ou `null`, facultative | raretés des objets, de la plus courante à la plus rare (1 à 12) ; absente ou `null` (fichier de la 1.0.0) : les six raretés de départ |
| `qualities` | liste, facultative | qualités d'exemplaire (20 au plus) |
| `currencies` | liste ou `null`, facultative | monnaies (10 au plus) ; absente ou `null` (fichier de la 1.0.0) : or, argent et cuivre |
| `items` | liste, facultative | catalogue d'objets (1 000 au plus) |
| `dice` | objet, facultatif | règles de lancer |
| `schools` | liste ou `null`, facultative | écoles de magie (100 au plus) ; absente ou `null` : la campagne importée reçoit les 17 écoles de départ |
| `spells` | liste, facultative | sorts (2 000 au plus) |
| `states` | liste ou `null`, facultative | états (200 au plus) ; absente ou `null` : la campagne importée reçoit les 6 états de départ |

Sans `rules` (fichier écrit avant que le format ne les porte), la campagne
importée reçoit les règles par défaut : l'échelle « Rangs » (13 rangs, de
« Déficient » à « Divin »), les 13 statistiques usuelles et 8 emplacements
d'équipement, sans compétences ni objets, et les écoles et états de départ.
Les fiches de jeu (`stats`, `abilities`, `inventory`, `schools`, `spells`,
`states` des personnages) ne peuvent alors rien désigner : elles doivent être
vides.

`scales[]` : `name` (texte, 60 caractères max.) et `ranks`, du plus bas au plus
haut (1 à 30 rangs), chacun :

| Champ | Type | Description |
|---|---|---|
| `name` | texte | nom (40 caractères max.), unique dans l'échelle (sans tenir compte des majuscules) |
| `description`, `progression` | texte, facultatif | description et progression (500 caractères max.) |
| `color` | texte, facultatif | couleur `#rrggbb` |
| `icon` | texte, facultatif | icône (4 caractères max.) |
| `value` | entier ou `null`, facultatif | valeur interne (système hybride), de −1 000 000 à 1 000 000 |
| `condition` | condition ou `null`, facultative | condition vérifiée pour atteindre ce rang (voir « Conditions et formules ») |

`stats[]` :

| Champ | Type | Description |
|---|---|---|
| `name` | texte | nom (40 caractères max.), unique |
| `description` | texte, facultatif | description (500 caractères max.) |
| `scale` | place | son échelle, dans `scales` |

`abilities[]` :

| Champ | Type | Description |
|---|---|---|
| `kind` | code | `skill`, `passive`, `active`, `talent`, `technique`, `power`, `racial` ou `class` |
| `name` | texte | nom (60 caractères max.) |
| `description` | texte, facultatif | description (2 000 caractères max.) |
| `scale` | place ou `null`, facultatif | échelle de maîtrise, dans `scales` ; `null` : sans maîtrise |
| `open_to_players` | booléen, facultatif (`false`) | les joueurs peuvent l'ajouter à leur personnage |

`slots[]` : `name` (texte, 40 caractères max., unique) et `capacity` (entier de
1 à 10, facultatif, `1` par défaut : nombre d'objets équipés à la fois).

`rarities[]` :

| Champ | Type | Description |
|---|---|---|
| `name` | texte | nom (40 caractères max.), unique |
| `color` | texte, facultatif | couleur `#rrggbb` |
| `effects`, `price` | nombre, facultatif (`1`) | multiplicateurs des bonus et de la valeur, de 0,01 à 1 000 |
| `frequency` | entier, facultatif | poids dans le réassort des marchands, de 0 à 10 000 |

`currencies[]` : `name` (40 caractères max.) et `symbol` (6 max.), uniques, et
`value` (nombre ou `null`, facultatif) : ce que vaut une pièce dans l'unité de
la valeur des objets, multiple de la plus petite ; `null` : hors du change.

`qualities[]` : les mêmes champs que les raretés, sauf `frequency`, avec `description` (texte, 500 caractères max.) et
`modifiers` (comme ceux d'un objet), facultatifs.

`items[]` :

| Champ | Type | Description |
|---|---|---|
| `category` | code | `weapon`, `armor`, `accessory`, `consumable`, `resource`, `quest`, `magic`, `material` ou `misc` |
| `name` | texte | nom (80 caractères max.) |
| `description` | texte, facultatif | description (4 000 caractères max.) |
| `image` | empreinte ou `null`, facultatif | illustration, parmi `images` |
| `rarity` | code, facultatif (`common`) | `common`, `uncommon`, `rare`, `epic`, `legendary` ou `unique` : sa rareté pour la 1.0.0, qui n'en connaît pas d'autres ; toujours écrite |
| `rarity_at` | place ou `null`, facultatif | sa rareté, dans `rarities` ; elle prime sur `rarity` |
| `variants` | liste, facultative | les autres raretés où il existe (voir plus bas) |
| `charges` | entier ou `null`, facultatif | charges d'un exemplaire neuf, de 1 à 1 000 ; `null` : il ne s'use pas |
| `weight`, `value` | nombre ou `null`, facultatifs | poids et valeur, de 0 à 1 000 000 000, au centième |
| `properties` | liste de textes, facultative | propriétés (20 au plus, 40 caractères chacune) |
| `effects`, `conditions` | texte, facultatif | effets et conditions d'utilisation (2 000 caractères max.) |
| `slots` | liste de places, facultative | emplacements où il s'équipe, dans `slots` ; vide : il ne s'équipe pas |
| `modifiers` | liste, facultative | effets sur les statistiques quand il est équipé (20 au plus) : `stat` (place dans `stats`), `ranks` (rangs gagnés ou perdus, de −10 à 10) et `value` (valeur interne ajoutée) |
| `grants` | liste de places, facultative | capacités conférées quand il est équipé, dans `abilities` (20 au plus) |

`variants[]` d'un objet — ce qui est absent se calcule à partir de lui :

| Champ | Type | Description |
|---|---|---|
| `rarity` | place | la rareté, dans `rarities` ; jamais celle de l'objet |
| `name`, `effects` | texte, facultatif | nom ; effets en plus |
| `value` | nombre ou `null`, facultatif | valeur fixée |
| `modifiers` | liste ou `null`, facultative | effets sur les statistiques, à la place des calculés |
| `grants` | liste de places, facultative | capacités conférées en plus |

`dice` :

| Champ | Type | Description |
|---|---|---|
| `presets` | liste, facultative | lancers prédéfinis (30 au plus) : `name` (40 caractères max.), `expression` (notation de dés, `2d6+3`…) et `for_players` (booléen, facultatif, `true` : proposé aussi aux joueurs) |
| `players_roll_privately` | booléen, facultatif (`true`) | les joueurs peuvent lancer en privé |

`schools[]` :

| Champ | Type | Description |
|---|---|---|
| `name` | texte | nom (60 caractères max.) |
| `family` | texte, facultatif | famille (« Magie élémentaire », 60 caractères max.) |
| `description`, `origin`, `rules` | texte, facultatif | description, origine, règles propres (5 000 caractères max.) |
| `image` | empreinte ou `null`, facultatif | illustration, parmi `images` |
| `scale` | place ou `null`, facultatif | échelle de maîtrise, dans `scales` ; `null` : sans maîtrise |
| `stat` | place ou `null`, facultatif | statistique dont dépend sa magie, dans `stats` ; `null` : aucune |
| `access` | condition ou `null`, facultative | conditions d'accès vérifiées |
| `access_note` | texte, facultatif | autres conditions d'accès, laissées au MJ (1 000 caractères max.) |

`spells[]` :

| Champ | Type | Description |
|---|---|---|
| `school` | place | son école, dans `schools` |
| `name` | texte | nom (80 caractères max.) |
| `icon` | texte, facultatif | icône (4 caractères max.) |
| `description`, `effect`, `restrictions` | texte, facultatif | description, effet, restrictions |
| `rank` | place ou `null`, facultatif | maîtrise requise, dans l'échelle **de son école** |
| `cost`, `range`, `duration`, `casting_time` | texte, facultatif | coût, portée, durée, temps d'incantation (120 caractères max.) |
| `roll` | formule ou `null`, facultative | jet de l'effet |
| `conditions` | condition ou `null`, facultative | conditions pour le lancer, en plus de la maîtrise |

`states[]` :

| Champ | Type | Description |
|---|---|---|
| `kind` | code, facultatif (`ailment`) | `ailment` (altération), `blessing` (bénédiction), `curse` (malédiction) ou `other` |
| `name` | texte | nom (60 caractères max.) |
| `icon` | texte, facultatif | icône (4 caractères max.) |
| `color` | texte, facultatif | couleur `#rrggbb` |
| `description` | texte, facultatif | description (2 000 caractères max.) |
| `duration` | texte, facultatif | durée habituelle (120 caractères max.) |
| `modifiers` | liste, facultative | effets sur les statistiques, comme pour un objet : `stat` (place dans `stats`), `ranks`, `value` |

#### Conditions et formules

Une **condition** est un objet JSON dont `type` dit le test ; les choses y
sont désignées par leur place, et chaque rang par sa place **dans l'échelle de
ce qu'il mesure** :

| `type` | Autres champs | Rempli si le personnage… |
|---|---|---|
| `stat` | `stat`, `rank` | a au moins ce rang dans la statistique |
| `stat_value` | `stat`, `value` | a au moins cette valeur interne |
| `ability` | `ability`, `rank` (ou `null`) | possède la capacité (et au moins cette maîtrise) |
| `school` | `school`, `rank` (ou `null`) | pratique l'école (et au moins cette maîtrise) |
| `level` | `level` (0 à 10 000) | a au moins ce niveau |
| `experience` | `experience` | a au moins cette expérience |
| `item` | `item`, `equipped` (booléen, `false`) | a l'objet (équipé, si demandé) |
| `state` | `state`, `present` (booléen, `true`) | est sous l'effet de l'état (ou ne l'est pas) |
| `all`, `any` | `conditions` (liste non vide) | remplit toutes ces conditions, ou au moins une |
| `not` | `condition` | ne remplit pas cette condition |

Au plus 30 tests et 5 niveaux de groupes. Exemple : « Intelligence (2ᵉ
statistique) au 4ᵉ rang ou mieux, et pas Empoisonné (1ᵉʳ état) » :

```json
{"type": "all", "conditions": [
  {"type": "stat", "stat": 1, "rank": 3},
  {"type": "state", "state": 0, "present": false}
]}
```

Une **formule** est `{"terms": [...]}`, chaque terme ayant un `sign` (`plus`
ou `minus`) et un `type` : `dice` (`dice` : un groupe de dés, `2d6`), `number`
(`value` : un entier) ou `value` (`of` : `{"type": "stat", "stat": place}`,
`{"type": "level"}`, `{"type": "mastery"}` ou `{"type": "magic"}` ; `times`
et `per` : multiplier puis diviser, arrondi vers le bas). Au moins un dé,
20 termes au plus.

À l'export, un test qui désigne une chose supprimée depuis de la campagne est
retiré de la condition ; une formule qui désigne une statistique supprimée
n'est pas exportée.

### `characters[]`

| Champ | Type | Description |
|---|---|---|
| `name` | texte | nom (1 à 120 caractères) |
| `concept` | texte, facultatif | concept en une ligne (160 caractères max.) |
| `description` | texte, facultatif | présentation (5 000 caractères max.) |
| `gm_notes` | texte, facultatif | notes du MJ (5 000 caractères max.) |
| `portrait` | empreinte ou `null`, facultatif | portrait, parmi `images` |
| `sheet` | objet, facultatif | reste de la fiche, voir ci-dessous |
| `player` | texte ou `null`, facultatif | nom du joueur à qui il était confié, **indicatif** : à l'import le personnage est libre |
| `stats` | liste, facultative | ses rangs, voir ci-dessous |
| `abilities` | liste, facultative | ses compétences et capacités |
| `inventory` | liste, facultative | son inventaire, dans l'ordre |
| `purse` | liste, facultative | ses pièces : `currency` (place dans `rules.currencies`) et `coins` (entier), une fois par monnaie |
| `stall` | objet ou `null`, facultatif | son étal, pour un PNJ (voir plus bas) |
| `schools` | liste, facultative | écoles pratiquées (50 au plus) : `school` (place dans `rules.schools`), `rank` (place dans l'échelle de l'école, ou `null`), `value` (valeur interne, ou `null`) |
| `spells` | liste, facultative | sorts connus, dans l'ordre (300 au plus) : `spell` (place dans `rules.spells`), `note` (300 caractères max.) |
| `states` | liste, facultative | états posés (30 au plus) : `state` (place dans `rules.states`), `note` (120 caractères max.) |
| `role` | objet ou `null`, facultatif | son rôle dans le monde, voir ci-dessous ; absent : personnage joueur |
| `created_at` | date | création |

`sheet` : tous les champs sont facultatifs (vides par défaut) et soumis aux
limites décrites dans `DATABASE.md` (table `characters`).

| Champ | Type |
|---|---|
| `first_name`, `nickname`, `race`, `species`, `class`, `profession`, `origin`, `age`, `sex`, `general_rank`, `health`, `fatigue` | texte d'une ligne |
| `appearance`, `backstory`, `reputation`, `wounds` | texte |
| `level`, `experience` | entier ≥ 0 ou `null` |
| `titles`, `physical_states`, `mental_states`, `temporary_effects`, `curses`, `blessings` | liste de textes |

`role` : genre du personnage et ce qui va avec. Tous les champs sont
facultatifs.

| Champ | Type | Description |
|---|---|---|
| `kind` | code (`player`) | `player`, `npc`, `merchant`, `inhabitant`, `guard`, `noble`, `ruler`, `monster`, `creature`, `enemy` ou `boss` |
| `template` | booléen (`false`) | modèle dont on tire des copies, jamais joué lui-même |
| `revealed` | booléen (`false`) | PNJ ou créature connu des joueurs (sans effet pour un personnage joueur) |
| `location` | place ou `null` | lieu où il se trouve, dans `world.locations` |
| `details` | objet | `behavior` (2 000 caractères max.), `dialogues` (50 répliques de 500 caractères au plus), `danger` (comme pour un lieu, ou `null`) |

`stats[]` : une entrée au plus par statistique ; une statistique absente n'est
pas évaluée.

| Champ | Type | Description |
|---|---|---|
| `stat` | place | la statistique, dans `rules.stats` |
| `rank` | place ou `null`, facultatif | le rang, dans l'échelle **de cette statistique** |
| `value` | entier ou `null`, facultatif | valeur interne (système hybride) |

`abilities[]` (100 au plus, une entrée par capacité) :

| Champ | Type | Description |
|---|---|---|
| `ability` | place | la capacité, dans `rules.abilities` |
| `rank` | place ou `null`, facultatif | rang de maîtrise, dans l'échelle de cette capacité ; `null` pour une capacité sans maîtrise |
| `value` | entier ou `null`, facultatif | valeur interne |
| `note` | texte, facultatif | précision (500 caractères max.) |

`inventory[]` (200 entrées au plus) :

| Champ | Type | Description |
|---|---|---|
| `item` | place | l'objet, dans `rules.items` |
| `rarity` | place ou `null`, facultatif | rareté de l'exemplaire, dans `rules.rarities` ; `null` : celle de l'objet |
| `quality` | place ou `null`, facultatif | sa qualité, dans `rules.qualities` ; `null` : ordinaire |
| `used` | entier, facultatif (`0`) | charges dépensées |
| `quantity` | entier, facultatif (`1`) | de 1 à 1 000 000 |
| `note` | texte, facultatif | précision (500 caractères max.) |
| `slot` | place ou `null`, facultatif | emplacement où il est équipé, dans `rules.slots` ; `null` : dans le sac. L'objet doit pouvoir s'y équiper, et l'emplacement ne pas dépasser sa capacité |

`stall` :

| Champ | Type | Description |
|---|---|---|
| `open` | booléen | les joueurs y font affaire |
| `slots` | entier | objets tirés à chaque réassort, de 1 à 50 |
| `adjustment` | entier | ajustement des prix, en pour cent, de −90 à 1 000 |
| `max_rarity` | place ou `null` | rareté maximale, dans `rules.rarities` |
| `buys`, `resells`, `reserves` | booléens | il rachète ; il revend ce qu'il rachète ; les joueurs peuvent réserver |
| `buy_percent` | entier | part de la valeur donnée au rachat, de 1 à 200 |
| `buy_categories` | liste de codes | catégories rachetées ; vide : toutes |
| `deposit_percent` | entier | acompte, en pour cent du prix, de 0 à 100 |
| `offers` | liste | son catalogue : `item` (place) et `max_quantity` (1 à 1 000) |
| `stock` | liste | ses lots (100 au plus) : `item`, `rarity`, `quality`, `quantity` comme dans un inventaire, `reserved_for` (place du personnage ou `null`) et `deposit` (nombre) |
| `restocked_at` | date ou `null` | dernier réassort |

Tous ces champs sont facultatifs ; l'étal d'un personnage joueur est ignoré.

### `sessions[]`

| Champ | Type | Description |
|---|---|---|
| `number` | entier ≥ 1 | numéro, unique dans la campagne |
| `title` | texte, facultatif | titre (120 caractères max.) ; vide : « Séance *n* » |
| `status` | code | `planned`, `open`, `paused` ou `closed` |
| `scheduled_for` | date ou `null`, facultatif | date prévue |
| `opened_at`, `closed_at` | date ou `null`, facultatifs | début et fin |
| `created_at` | date | création |

Une seule séance au plus peut être `open` ou `paused`.

### `journal[]`

Le journal tel que le MJ le lit : ses publications et les notes **publiques**
des joueurs. Les notes privées des joueurs ne sont jamais exportées, et un
fichier qui en contient est refusé.

| Champ | Type | Description |
|---|---|---|
| `character` | place ou `null`, facultatif | journal du personnage, dans `characters` ; `null` : journal de toute la table (publications du MJ seulement) |
| `author` | texte, facultatif | nom de l'auteur quand il l'a écrite (coupé à 60 caractères) |
| `by_game_master` | booléen, facultatif (`false`) | publication du MJ |
| `category` | code | `discovery`, `encounter`, `objective`, `quest`, `information`, `relation` ou `note` |
| `title` | texte | titre (120 caractères max.) |
| `body` | texte, facultatif | texte (10 000 caractères max.) |
| `visibility` | code, facultatif (`private`) | `private` ou `public` ; une publication du MJ `private` n'est lue que par le joueur du personnage |
| `status` | code, facultatif (`open`) | pour les objectifs et les quêtes : `open`, `succeeded` ou `failed` |
| `created_at`, `updated_at` | date | écriture et dernière modification |

500 entrées au plus par journal de personnage et 500 dans celui de la table.
À l'import, les entrées gardent leur ordre et le nom de leur auteur ; le MJ
qui importe garde la main sur les publications du MJ.

### `history[]`

| Champ | Type | Description |
|---|---|---|
| `actor` | texte ou `null`, facultatif | auteur, tel qu'il s'appelait alors ; `null` pour le serveur |
| `action` | code | ce qui s'est passé (`character_created`, `session_closed`…) |
| `subject` | texte, facultatif | ce qui est touché |
| `detail` | texte, facultatif | précision |
| `created_at` | date | date de l'action |

Les codes d'action et leurs libellés sont définis dans
`crates/jdr-core/src/history.rs`. Une entrée dont le code est **inconnu** du
programme qui lit le fichier (ajoutée par une version plus récente) est ignorée,
sans faire échouer l'import. Les textes sont coupés à 300 caractères.

### `world`

| Champ | Type | Description |
|---|---|---|
| `location_types` | liste, facultative (`[]`) | types de lieux (50 au plus) : `name` (40 caractères max.) et `icon` (facultatif, 4 caractères max.) |
| `locations` | liste, facultative (`[]`) | lieux, **dans l'ordre de l'arbre** : un lieu après celui qui le contient, les lieux d'un même parent dans leur ordre (5 000 au plus) |
| `maps` | liste, facultative (`[]`) | cartes (500 au plus) |

`locations[]` :

| Champ | Type | Description |
|---|---|---|
| `parent` | place ou `null`, facultatif | lieu qui le contient, **plus haut** dans la liste ; `null` : à la racine ; 30 niveaux au plus |
| `kind` | place ou `null`, facultatif | son type, dans `location_types` |
| `name` | texte | nom (1 à 120 caractères) |
| `image` | empreinte ou `null`, facultatif | son image, parmi `images` |
| `details` | objet, facultatif | fiche : `description`, `history`, `geography`, `population`, `government`, `npcs`, `events` (10 000 caractères max. chacun), `faction`, `resources` (2 000 max.), `danger` (`safe`, `low`, `moderate`, `high`, `extreme`, `deadly` ou `null`) |
| `revealed` | booléen, facultatif (`false`) | connu des joueurs |
| `player_fields` | liste de codes, facultative | rubriques montrées aux joueurs (`image`, `description`, `history`, `geography`, `population`, `government`, `faction`, `resources`, `danger`, `npcs`, `events`, `neighbors`) ; absente : image et description ; un code inconnu est ignoré |
| `neighbors` | liste, facultative (`[]`) | lieux voisins : `location` (place) et `note` (facultative, 200 caractères max.) ; le voisinage est **symétrique**, un lien peut n'être écrit que d'un côté ; 50 voisins au plus par lieu |

`maps[]` :

| Champ | Type | Description |
|---|---|---|
| `name` | texte | nom (1 à 120 caractères) |
| `location` | place ou `null`, facultatif | lieu dont c'est la carte |
| `width`, `height` | entiers | dimensions en pixels (64 à 16 384) |
| `background_color` | texte, facultatif | couleur `#rrggbb` sous le fond ; vide : parchemin |
| `grid` | objet, facultatif | grille : `kind` (`none`, `square`, `hex`), `size` (8 à 1 024 pixels), `color` (`#rrggbb`), `opacity` (0 à 100) |
| `scale` | objet, facultatif | échelle : `distance` (nombre ou `null`, ce que vaut une case) et `unit` (20 caractères max.) |
| `shown_to_players` | booléen, facultatif (`false`) | les joueurs y ont accès (dans les limites du brouillard) |
| `fog` | booléen, facultatif (`true`) | brouillard de guerre actif |
| `fog_group` | objet ou `null`, facultatif | cellules révélées à tout le groupe, voir ci-dessous ; absent : rien de révélé |
| `tiles` | liste, facultative (`[]`) | tuiles du fond : **toutes**, ou aucune (carte vierge) |
| `layers` | liste | calques, du dessous au-dessus (30 au plus, exactement un de brouillard) |
| `elements` | liste, facultative (`[]`) | éléments, dans l'ordre d'affichage (5 000 au plus) |

**Tuiles.** Le fond est découpé en tuiles de 512 pixels, à plusieurs niveaux
de détail : le niveau 0 est l'image entière, chaque niveau suivant la divise
par deux, jusqu'à tenir dans une tuile. Chaque tuile (`level`, `x`, `y` : sa
colonne et sa ligne) désigne son image dans `images` ; elle doit avoir
exactement la taille que lui donne sa place (512 × 512, moins sur les bords
droit et bas).

**Brouillard.** La carte est découpée en cellules carrées (256 au plus sur le
grand côté, 8 pixels au moins), lues ligne par ligne. `fog_group` vaut
`{ "cells": n, "runs": [ … ] }` : `n` est le nombre de cellules, `runs` les
longueurs des suites alternées, en commençant par des cellules **cachées**
(`[10, 5, 85]` : 10 cachées, 5 révélées, 85 cachées). Le nombre de cellules
doit correspondre aux dimensions de la carte.

`layers[]` :

| Champ | Type | Description |
|---|---|---|
| `kind` | code | `geography`, `borders`, `politics`, `territories`, `factions`, `places`, `npcs`, `characters`, `events`, `fog` ou `custom` |
| `name` | texte | nom (40 caractères max.) |
| `visible` | booléen, facultatif (`true`) | affiché dans l'éditeur |
| `locked` | booléen, facultatif (`false`) | protégé des modifications |
| `shown_to_players` | booléen, facultatif (`true`) | montré aux joueurs |

`elements[]` :

| Champ | Type | Description |
|---|---|---|
| `layer` | place | son calque, dans `layers` (pas celui du brouillard) |
| `kind` | code | zones : `zone`, `territory`, `forest`, `mountain` ; tracés : `border`, `road`, `river` ; symboles : `city`, `village`, `dungeon`, `marker`, `character`, `label` |
| `points` | liste de `[x, y]` | en pixels de la carte, dans la carte : un point pour un symbole, deux au moins pour un tracé, trois au moins pour une zone (2 000 au plus) |
| `label` | texte, facultatif | nom affiché (80 caractères max.) |
| `description` | texte, facultatif | 2 000 caractères max. |
| `color` | texte, facultatif | `#rrggbb` ; vide : couleur de son genre |
| `size` | nombre ou `null`, facultatif | taille du symbole, épaisseur du trait ou corps du texte (500 au plus) ; `null` : taille de son genre |
| `rotation` | nombre, facultatif (`0`) | en degrés |
| `opacity` | entier, facultatif (`100`) | de 0 à 100 |
| `location` | place ou `null`, facultatif | lieu qu'il représente |
| `target` | place ou `null`, facultatif | carte plus détaillée qu'il ouvre (une autre carte) |
| `character` | place ou `null`, facultatif | personnage qu'il représente (pion, genre `character` seulement) |
| `secret` | booléen, facultatif (`false`) | caché aux joueurs, quel que soit son calque |

### `society`

Les habitants du monde et ce qui leur arrive : factions, relations entre
elles, liens entre personnages, chronique et réglages de la simulation. Les
personnages eux-mêmes sont dans `characters` (avec leur `role`) ; les lieux,
dans `world.locations`.

| Champ | Type | Description |
|---|---|---|
| `factions` | liste, facultative (`[]`) | factions (300 au plus) |
| `relations` | liste, facultative (`[]`) | relations entre deux factions, une par paire |
| `bonds` | liste, facultative (`[]`) | liens entre deux personnages (5 000 au plus) |
| `events` | liste, facultative (`[]`) | chronique, **du plus ancien au plus récent** (10 000 au plus) |
| `simulation` | objet ou `null`, facultatif | réglages et avancement de la simulation ; absent : simulation hors service |

Un modèle de personnage (`role.template`) n'appartient à aucune faction, n'a
pas de lien et ne figure dans aucun événement.

`factions[]` :

| Champ | Type | Description |
|---|---|---|
| `name` | texte | nom (1 à 120 caractères) |
| `kind` | code | `kingdom`, `empire`, `guild`, `organization`, `army`, `religion`, `noble_house`, `people`, `civilization`, `corporation`, `criminal` ou `other` |
| `emblem` | empreinte ou `null`, facultatif | son emblème, parmi `images` |
| `details` | objet, facultatif | `description`, `history`, `gm_notes` (10 000 caractères max. chacun), `resources`, `objectives` (2 000 max.) |
| `leader` | place ou `null`, facultatif | son dirigeant, dans `characters` |
| `power`, `stability` | entiers | jauges de 0 à 100 |
| `revealed` | booléen, facultatif (`false`) | connue des joueurs |
| `members` | liste, facultative (`[]`) | membres (500 au plus) : `character` (place) et `role` (80 caractères max.) |
| `territory` | liste de places, facultative (`[]`) | lieux qu'elle contrôle, dans `world.locations` ; **un lieu n'a qu'un maître** |

`relations[]` :

| Champ | Type | Description |
|---|---|---|
| `a`, `b` | places | les deux factions (distinctes), dans `factions` |
| `standing` | code | la vérité : `allied`, `very_friendly`, `friendly`, `neutral`, `wary`, `rival`, `hostile` ou `at_war` |
| `official` | code ou `null`, facultatif | la façade qu'en voit le public ; `null` : pas de façade |
| `value` | entier ou `null`, facultatif | valeur interne, de −100 à 100 |
| `secrecy` | code, facultatif (`public`) | `public`, `secret` ou `gm_only` |
| `known_by` | liste de places, facultative (`[]`) | personnages qui connaissent la vérité (100 au plus) |
| `note` | texte, facultatif | 500 caractères max. |

`bonds[]` : un lien de chaque genre au plus entre deux personnages, dans un
sens donné.

| Champ | Type | Description |
|---|---|---|
| `from`, `to` | places | les deux personnages (distincts), dans `characters` |
| `kind` | code | `friendship`, `love`, `rivalry`, `trust`, `distrust`, `respect`, `hatred`, `loyalty`, `debt`, `betrayal` ou `kinship` |
| `intensity` | entier | de 1 à 5 |
| `secrecy` | code, facultatif (`public`) | `public`, `private` (connu des intéressés) ou `gm_only` |
| `note` | texte, facultatif | 500 caractères max. |

`events[]` :

| Champ | Type | Description |
|---|---|---|
| `kind` | code | genre : `war_preparation`, `war_declared`, `conquest`, `territory_lost`, `treaty`, `alliance`, `rapprochement`, `diplomatic_break`, `rebellion`, `coup`, `leader_change`, `assassination`, `crisis`, `shortage`, `influence`, `recovery` ou `other` |
| `title` | texte | 1 à 160 caractères |
| `description` | texte, facultatif | récit (10 000 caractères max.) |
| `date` | texte, facultatif | date dans le monde, libre (80 caractères max.) |
| `public` | booléen, facultatif (`false`) | connu des joueurs |
| `factions`, `locations`, `characters` | listes de places, facultatives | ce qu'il concerne (50 au plus en tout) ; les cibles de ses effets s'y ajoutent |
| `effects` | liste, facultative (`[]`) | ce qu'il change dans le monde (30 au plus), voir ci-dessous |
| `status` | code | `proposed` (attend le MJ), `applied`, `narrative` (pour le récit, sans effets), `cancelled` ou `rejected` |
| `origin` | code | `gm` ou `simulation` |
| `rule` | code ou `null`, facultatif | règle de la simulation qui l'a produit (seulement pour `simulation`) |
| `turn` | entier ou `null`, facultatif | tour de simulation |
| `created_at` | date | création |

Chaque entrée de `effects` vaut `{ "effect": …, "before": … }`. `effect` a un
champ `type` :

| `type` | Champs | Effet |
|---|---|---|
| `standing` | `a`, `b` (factions), `standing` (code ou `null`) | relation entre deux factions ; `null` : plus de relation |
| `territory` | `location`, `faction` (ou `null`) | maître d'un lieu |
| `leader` | `faction`, `leader` (personnage ou `null`) | dirigeant d'une faction |
| `power`, `stability` | `faction`, `value` (0 à 100) | jauge d'une faction |
| `bond` | `from`, `to` (personnages), `kind`, `intensity` (1 à 5 ou `null`) | lien entre deux personnages ; `null` : plus de lien |

`before` est l'état que l'effet a remplacé, de même `type` et sur la même
chose. Il est **exigé** pour un événement `applied` et ignoré sinon. Les
effets d'un événement appliqué ne sont **pas rejoués** à l'import (l'état
exporté les contient déjà) : `before` permet de les annuler ensuite.

`simulation` :

| Champ | Type | Description |
|---|---|---|
| `settings` | objet | réglages, voir ci-dessous |
| `turn` | entier, facultatif (`0`) | tours déjà joués |
| `last_tick` | date ou `null`, facultatif | dernier tour joué |

`settings` : `enabled`, `paused`, `auto_apply` (booléens), `interval_hours`
(0 à 720 ; 0 : à la demande seulement), `per_tick` (1 à 20), `max_pending`
(1 à 100), `rules` (une entrée par règle : `rule`, `enabled`, `chance` de 0 à
100) et `custom` (événements personnalisés, 30 au plus : `title`, `kind`,
`description`, `target` — code de genre de faction ou `null` —, `chance`,
`power` et `stability` de −50 à 50, `enabled`). Les tours automatiques
reprennent à partir de l'import.

### `images[]`

| Champ | Type | Description |
|---|---|---|
| `sha256` | texte | empreinte SHA-256 du contenu, 64 caractères hexadécimaux minuscules |
| `format` | code | `png`, `jpeg`, `webp` ou `gif` |
| `data` | texte | contenu du fichier image, en base64 |

Une image servant à plusieurs endroits (illustration et portrait, par exemple)
n'est présente qu'une fois.

## Ce que l'import vérifie

L'import passe par les mêmes contrôles que la saisie dans l'application ; un
fichier refusé ne crée rien, et le refus est expliqué.

1. **Taille** : 200 Mo au plus ; 5 000 personnages, 5 000 séances et 100 000
   entrées d'historique au plus ; pour les règles, les fiches, le journal,
   l'univers et les cartes, les limites de l'application (indiquées plus
   haut).
2. **En-tête** : `format` doit valoir `jdr-tool/campagne` et `version` être
   comprise entre 1 et la version que le programme sait lire. Un fichier d'une
   version plus récente est refusé avec un message demandant de mettre
   l'application à jour.
3. **Textes** : normalisés (espaces superflus retirés) et validés comme à la
   saisie (nom obligatoire, longueurs maximales).
4. **Cohérence** : empreintes bien formées et sans doublon, toute image
   désignée présente dans `images`, numéros de séance uniques et non nuls, une
   seule séance commencée, toute place désignant un élément du fichier, rangs
   pris dans la bonne échelle, objets équipés à un emplacement prévu pour eux
   et sans dépasser sa capacité, monnaies dont la plus petite divise les
   autres, un exemplaire par réservation, pas de note privée de joueur dans le
   journal,
   conditions et formules bien formées dont chaque place désigne un élément
   du fichier et chaque rang un rang de la bonne échelle ;
   pour l'univers : un lieu après celui qui le contient, profondeur et nombre
   de voisins bornés, fond de carte complet ou absent, brouillard aux
   dimensions de la carte, pas d'élément sur le calque du brouillard, pas de
   carte qui mène à elle-même ; pour les habitants du monde : un lieu sans
   second maître, une relation par paire de factions, un lien de chaque genre
   par paire de personnages, pas de modèle dans une faction, un lien ou un
   événement, l'état remplacé d'un effet appliqué présent et portant sur la
   même chose.
5. **Images** : chaque image utilisée est décodée du base64, contrôlée comme un
   envoi d'image (format réel lu dans le contenu, PNG, JPEG, WebP ou GIF,
   10 Mo et 8 192 pixels de côté au plus) et son empreinte recalculée doit
   correspondre ; une tuile de fond doit avoir la taille exacte de sa place.
   Les images listées mais inutilisées sont ignorées.

Un refus nomme l'élément fautif (« Objet 3 (« Épée ») — nom : … »,
« Personnage 1 (« Elara ») — inventaire — n° 2 : … », « Carte 2 (« Ithar »),
élément 5 : calque introuvable. »).

L'ensemble est ensuite écrit **dans une seule transaction**. La campagne créée
reçoit de nouveaux identifiants et un nouveau code d'accès ; celui qui importe
en devient le maître du jeu ; tous les personnages sont libres ; l'historique
d'origine est conservé et une entrée « campagne importée » s'y ajoute.

## Évolution du format

- Ajouter un champ **facultatif** ou un nouveau code d'action ne change pas la
  version : les versions antérieures ignorent ce qu'elles ne connaissent pas
  (champs inconnus, actions inconnues).
- Tout changement qu'une version antérieure lirait mal (champ obligatoire
  ajouté, sens d'un champ modifié, nouveau code d'état ou de format d'image)
  **augmente `version`**. Un programme lit toutes les versions jusqu'à la
  sienne.
