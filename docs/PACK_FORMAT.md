# Format des packs de contenu

Un **pack de contenu** réunit des règles (échelles de rangs, statistiques,
compétences et capacités, emplacements d'équipement, objets, monnaies, écoles de magie
et sorts, états, lancers prédéfinis) et des personnages non joueurs (PNJ,
créatures, adversaires, modèles), pour les partager d'une campagne à l'autre
et d'un MJ à l'autre : un bestiaire, un système de règles, une liste d'objets.

Il ne faut pas le confondre avec les **packs de ressources** (dossier `packs/`
du serveur : images, sons et musiques que les joueurs à distance
téléchargent).

Le format est défini par `crates/jdr-core/src/pack.rs` ; ce document le
décrit pour qui voudrait lire ou produire ces fichiers avec un autre outil.

## En bref

- Un seul fichier JSON, images comprises ; extension proposée :
  `.jdrpack.json`.
- Mêmes conventions que l'[export d'une campagne](EXPORT_FORMAT.md) :
  UTF-8, dates RFC 3339, codes en minuscules, images en base64 désignées par
  leur empreinte SHA-256, éléments désignés **par leur place** dans leur
  liste.
- Ni joueurs, ni journal, ni séances, ni univers, ni cartes : ce qui
  appartient à une partie en cours reste dans l'export de campagne.

## Structure

```json
{
  "format": "jdr-tool/pack",
  "version": 1,
  "exported_at": "2026-12-13T10:41:00Z",
  "generator": "JDR Tool 1.0.0",
  "pack": {
    "id": "01a26efe-460c-76ed-af66-86c991395a1d",
    "name": "Bestiaire des marais",
    "version": "1.0",
    "author": "BlaMacfly",
    "description": "Goules, passeurs et leurs règles.",
    "license": "CC BY 4.0"
  },
  "rules": { "…": "comme `rules` dans l'export d'une campagne" },
  "characters": [ { "…": "comme `characters[]`, avec un `role` obligatoire" } ],
  "images": [ { "sha256": "…", "format": "png", "data": "…" } ]
}
```

| Champ | Contenu |
|---|---|
| `format` | toujours `jdr-tool/pack` |
| `version` | version du format : `1` |
| `pack.id` | identifiant stable (UUID) : les versions successives d'un même pack le gardent ; ranger un pack de même identifiant dans une bibliothèque remplace l'ancien |
| `pack.name` | 1 à 80 caractères |
| `pack.version` | 1 à 20 caractères, libre (« 1.0 », « 2026-12 ») |
| `pack.author` | facultatif, 80 caractères au plus |
| `pack.description` | facultatif, 2 000 caractères au plus |
| `pack.license` | facultatif, 200 caractères au plus : conditions de réutilisation |
| `rules` | obligatoire ; [mêmes champs](EXPORT_FORMAT.md#rules) que dans l'export d'une campagne |
| `characters` | facultatif ; 500 au plus. [Mêmes champs](EXPORT_FORMAT.md#characters) que dans l'export, mais chaque personnage a un `role` qui n'est pas celui d'un personnage joueur (sauf modèle), et sans lieu (`location` nul) |
| `images` | images utilisées par les objets, les écoles et les portraits |

## Ce que la lecture vérifie

Tout ce que vérifie l'import d'une campagne (références par place, limites,
images), plus :

- un fichier dont `format` est `jdr-tool/campagne` est refusé avec un message
  qui renvoie vers l'import de campagne ;
- une `version` plus récente que celle du programme est refusée : il faut le
  mettre à jour ;
- un manifeste sans nom ou sans version, ou trop long, est refusé ;
- un personnage joueur, ou un personnage placé dans un lieu, est refusé.

## Ajouter un pack à une campagne

L'ajout **fusionne**, dans une seule transaction (un échec ne laisse rien) :

| Élément | Gardé (déjà dans la campagne) si… | Sinon |
|---|---|---|
| échelle de rangs | même nom et mêmes rangs, dans le même ordre | ajoutée |
| statistique | même nom et même échelle | ajoutée |
| compétence ou capacité | même genre, même nom, même échelle | ajoutée |
| école de magie | même nom, même échelle de maîtrise | ajoutée |
| emplacement, objet, état | même nom | ajouté |
| rareté | même nom | ajoutée, si un objet du pack en a besoin ; au-delà de douze, ses objets prennent une rareté de la campagne |
| qualité d'objet | même nom | ajoutée |
| monnaie | la campagne en a déjà | ajoutée ; sinon, les bourses du pack sont changées dans les monnaies de la campagne |
| sort | même école, même nom | ajouté |
| lancer prédéfini | même nom | ajouté |
| personnage | même nom et même genre | ajouté, avec sa fiche, sa bourse et son étal (sans réservation) |

Les noms se comparent sans tenir compte de la casse ni des espaces autour.
Quand un nom est déjà pris par un élément **de forme différente** (une
échelle aux rangs différents, une statistique sur une autre échelle…),
l'élément du pack est ajouté sous un autre nom : « Force (Bestiaire) »,
puis « Force (Bestiaire) 2 ». Ajouter le même pack une seconde fois
reconnaît ces noms et n'ajoute rien.

Ce que la campagne garde n'est jamais modifié. Les règles des éléments
ajoutés (conditions de rang, conditions d'accès aux écoles, conditions et jets
des sorts) sont rapportées aux éléments retenus. Les réglages généraux de la
campagne (valeurs internes, lancers privés) ne changent pas.

Une limite de la campagne qui serait dépassée (60 statistiques, 1 000 objets…)
refuse l'ajout entier, avec un message.

## Nouvelle campagne à partir d'un pack

Le pack est lu comme l'export d'une campagne qui n'aurait que des règles et
des personnages : la campagne créée porte le nom du pack et n'a que son
contenu (pas les règles de départ).

## Évolution du format

Mêmes règles que l'export : un champ facultatif ajouté ne change pas la
version ; tout changement qu'une version antérieure lirait mal l'augmente.
Les packs d'univers (lieux, cartes, factions) et les extensions de code
viendront, le cas échéant, dans une version suivante du format.
