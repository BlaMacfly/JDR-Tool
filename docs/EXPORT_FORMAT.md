# Format d'export d'une campagne

Une campagne exportée depuis JDR Tool (fiche de la campagne, onglet
« Campagne », panneau « Exporter ») tient dans **un seul fichier JSON**, images
comprises. Il s'importe sur n'importe quel serveur JDR Tool (espace MJ, bouton
« Importer »), où il crée une **nouvelle** campagne : rien n'est remplacé.

Le format est défini par `crates/jdr-core/src/export.rs` ; ce document le
décrit pour qui voudrait lire ou produire ces fichiers avec un autre outil.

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
| règles du jeu : échelles de rangs, statistiques, système hybride, compétences et capacités, emplacements d'équipement, objets (illustrations comprises), lancers prédéfinis | à qui les personnages sont confiés (seul le nom du joueur est indiqué, à titre d'information) |
| personnages (fiche complète), notes du MJ comprises, et portraits | les identifiants internes (de nouveaux sont créés) |
| fiche de jeu de chaque personnage : rangs et valeurs, capacités et maîtrise, inventaire et équipement | les **notes privées des joueurs** dans le journal : elles restent à leur auteur |
| journal : publications du MJ (pour toute la table ou pour un personnage) et notes publiques des joueurs | les auteurs du journal en tant que comptes (seul leur nom reste) |
| séances (numéro, titre, état, dates), illustration | les lancers de dés effectués (un fil du moment, pas une donnée de la campagne) |
| historique de la campagne | la musique d'ambiance en cours (un état du moment) |
| univers : types de lieux, arbre des lieux (fiches, images, voisins, ce qui est montré aux joueurs) | le **brouillard propre à chaque joueur** (les joueurs ne voyagent pas avec la campagne) ; seul celui du groupe est exporté |
| cartes : réglages, fond en tuiles, calques, éléments, brouillard du groupe | un fond de carte dont l'envoi n'était pas terminé (la carte est exportée vierge) |

Le fichier contient les **notes privées du MJ** : il se garde et se transmet
comme elles.

## Structure

```json
{
  "format": "jdr-tool/campagne",
  "version": 1,
  "exported_at": "2026-12-09T14:30:00Z",
  "generator": "JDR Tool 0.1.0",
  "campaign": { … },
  "rules": { … },
  "characters": [ … ],
  "sessions": [ … ],
  "journal": [ … ],
  "history": [ … ],
  "world": { … },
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
| `items` | liste, facultative | catalogue d'objets (1 000 au plus) |
| `dice` | objet, facultatif | règles de lancer |

Sans `rules` (fichier écrit avant que le format ne les porte), la campagne
importée reçoit les règles par défaut : l'échelle « Rangs » (13 rangs, de
« Déficient » à « Divin »), les 13 statistiques usuelles et 8 emplacements
d'équipement, sans compétences ni objets. Les fiches de jeu (`stats`, `abilities`, `inventory` des personnages)
ne peuvent alors rien désigner : elles doivent être vides.

`scales[]` : `name` (texte, 60 caractères max.) et `ranks`, du plus bas au plus
haut (1 à 30 rangs), chacun :

| Champ | Type | Description |
|---|---|---|
| `name` | texte | nom (40 caractères max.), unique dans l'échelle (sans tenir compte des majuscules) |
| `description`, `progression` | texte, facultatif | description et progression (500 caractères max.) |
| `color` | texte, facultatif | couleur `#rrggbb` |
| `icon` | texte, facultatif | icône (4 caractères max.) |
| `value` | entier ou `null`, facultatif | valeur interne (système hybride), de −1 000 000 à 1 000 000 |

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

`items[]` :

| Champ | Type | Description |
|---|---|---|
| `category` | code | `weapon`, `armor`, `accessory`, `consumable`, `resource`, `quest`, `magic`, `material` ou `misc` |
| `name` | texte | nom (80 caractères max.) |
| `description` | texte, facultatif | description (4 000 caractères max.) |
| `image` | empreinte ou `null`, facultatif | illustration, parmi `images` |
| `rarity` | code, facultatif (`common`) | `common`, `uncommon`, `rare`, `epic`, `legendary` ou `unique` |
| `weight`, `value` | nombre ou `null`, facultatifs | poids et valeur, de 0 à 1 000 000 000, au centième |
| `properties` | liste de textes, facultative | propriétés (20 au plus, 40 caractères chacune) |
| `effects`, `conditions` | texte, facultatif | effets et conditions d'utilisation (2 000 caractères max.) |
| `slots` | liste de places, facultative | emplacements où il s'équipe, dans `slots` ; vide : il ne s'équipe pas |
| `modifiers` | liste, facultative | effets sur les statistiques quand il est équipé (20 au plus) : `stat` (place dans `stats`), `ranks` (rangs gagnés ou perdus, de −10 à 10) et `value` (valeur interne ajoutée) |
| `grants` | liste de places, facultative | capacités conférées quand il est équipé, dans `abilities` (20 au plus) |

`dice` :

| Champ | Type | Description |
|---|---|---|
| `presets` | liste, facultative | lancers prédéfinis (30 au plus) : `name` (40 caractères max.), `expression` (notation de dés, `2d6+3`…) et `for_players` (booléen, facultatif, `true` : proposé aussi aux joueurs) |
| `players_roll_privately` | booléen, facultatif (`true`) | les joueurs peuvent lancer en privé |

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
| `created_at` | date | création |

`sheet` : tous les champs sont facultatifs (vides par défaut) et soumis aux
limites décrites dans `DATABASE.md` (table `characters`).

| Champ | Type |
|---|---|
| `first_name`, `nickname`, `race`, `species`, `class`, `profession`, `origin`, `age`, `sex`, `general_rank`, `health`, `fatigue` | texte d'une ligne |
| `appearance`, `backstory`, `reputation`, `wounds` | texte |
| `level`, `experience` | entier ≥ 0 ou `null` |
| `titles`, `physical_states`, `mental_states`, `temporary_effects`, `curses`, `blessings` | liste de textes |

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
| `quantity` | entier, facultatif (`1`) | de 1 à 1 000 000 |
| `note` | texte, facultatif | précision (500 caractères max.) |
| `slot` | place ou `null`, facultatif | emplacement où il est équipé, dans `rules.slots` ; `null` : dans le sac. L'objet doit pouvoir s'y équiper, et l'emplacement ne pas dépasser sa capacité |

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
   et sans dépasser sa capacité, pas de note privée de joueur dans le journal ;
   pour l'univers : un lieu après celui qui le contient, profondeur et nombre
   de voisins bornés, fond de carte complet ou absent, brouillard aux
   dimensions de la carte, pas d'élément sur le calque du brouillard, pas de
   carte qui mène à elle-même.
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
