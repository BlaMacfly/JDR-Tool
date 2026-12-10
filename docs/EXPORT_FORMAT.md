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
| personnages (fiche complète), notes du MJ comprises, et portraits | à qui les personnages sont confiés (seul le nom du joueur est indiqué, à titre d'information) |
| séances (numéro, titre, état, dates) | les identifiants internes (de nouveaux sont créés) |
| illustration | la musique d'ambiance en cours (un état du moment, pas une donnée de la campagne) |
| historique de la campagne | statistiques, règles de dés, compétences et capacités, objets, emplacements et inventaires, journal : pas encore (prévu à la fin de la phase 3) ; une campagne importée reçoit les valeurs par défaut (dont les emplacements d'équipement) |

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
  "characters": [ … ],
  "sessions": [ … ],
  "history": [ … ],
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
| `characters` | liste, facultative (`[]`) | ses personnages |
| `sessions` | liste, facultative (`[]`) | ses séances |
| `history` | liste, facultative (`[]`) | son historique, du plus ancien au plus récent |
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
| `created_at` | date | création |

`sheet` : tous les champs sont facultatifs (vides par défaut) et soumis aux
limites décrites dans `DATABASE.md` (table `characters`).

| Champ | Type |
|---|---|
| `first_name`, `nickname`, `race`, `species`, `class`, `profession`, `origin`, `age`, `sex`, `general_rank`, `health`, `fatigue` | texte d'une ligne |
| `appearance`, `backstory`, `reputation`, `wounds` | texte |
| `level`, `experience` | entier ≥ 0 ou `null` |
| `titles`, `physical_states`, `mental_states`, `temporary_effects`, `curses`, `blessings` | liste de textes |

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
   entrées d'historique au plus.
2. **En-tête** : `format` doit valoir `jdr-tool/campagne` et `version` être
   comprise entre 1 et la version que le programme sait lire. Un fichier d'une
   version plus récente est refusé avec un message demandant de mettre
   l'application à jour.
3. **Textes** : normalisés (espaces superflus retirés) et validés comme à la
   saisie (nom obligatoire, longueurs maximales).
4. **Cohérence** : empreintes bien formées et sans doublon, toute image
   désignée présente dans `images`, numéros de séance uniques et non nuls, une
   seule séance commencée.
5. **Images** : chaque image utilisée est décodée du base64, contrôlée comme un
   envoi d'image (format réel lu dans le contenu, PNG, JPEG, WebP ou GIF,
   10 Mo et 8 192 pixels de côté au plus) et son empreinte recalculée doit
   correspondre. Les images listées mais inutilisées sont ignorées.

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
