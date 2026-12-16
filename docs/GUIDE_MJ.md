# Guide du maître du jeu

Ce guide accompagne le maître du jeu (MJ) de la création d'une campagne
jusqu'à la séance de jeu. Il suit l'ordre dans lequel on découvre JDR Tool ;
chaque partie peut aussi se lire seule. Les mots entre « guillemets » sont
ceux des boutons, onglets et champs de l'application.

## Premiers pas

**Lancer JDR Tool.** L'application (Windows, Linux, Android) s'ouvre sur
l'accueil, qui propose deux portes : « Maître du jeu » et « Joueur ». Sur
l'ordinateur qui héberge JDR Tool, l'espace du maître du jeu s'ouvre sans mot
de passe. Depuis un autre appareil, il demande le « Mot de passe du MJ » : il
se définit dans les « Réglages » de l'espace MJ, sur l'ordinateur hôte.

**Créer une campagne.** Dans l'espace MJ, « Nouvelle campagne » :

- « Nom de la campagne » ;
- « Univers ou genre » : du texte libre, aucun système de jeu n'est imposé ;
- « Description ».

« Créer la campagne » l'ouvre aussitôt. Une campagne neuve reçoit des règles
de départ (des rangs de « Débutant » à « Maître », treize statistiques, huit
emplacements d'équipement, des types de lieux d'exemple) : gardez-les,
modifiez-les ou remplacez-les.

**La fiche d'une campagne** se parcourt par ses onglets : « Campagne »,
« Joueurs », « Personnages », « Factions », « Relations », « Événements »,
« Statistiques », « Compétences », « Magie », « États », « Objets »,
« Lieux », « Cartes », « Journal », « Séances », « Dés », « Ambiance » et
« Historique ». Le badge « En direct », en haut, indique que les changements
de la table s'affichent dès qu'ils sont faits : inutile de recharger la page.

**Votre nom.** Dans « Réglages », panneau « Votre nom » : le nom sous lequel
vos joueurs vous voient.

## Inviter les joueurs

### Ouvrir la campagne

Les joueurs ne peuvent rejoindre qu'une campagne « En cours ». Dans l'onglet
« Joueurs », « Passer la campagne « En cours » » ; ou, dans l'onglet
« Campagne », panneau « Informations », changez l'« État », puis
« Enregistrer ». Une campagne
« Archivée » est terminée : elle reste consultable.

Dans le même panneau :

- « Présentation pour les joueurs » : visible par quiconque a le code
  d'accès ;
- « Description et notes du MJ » : privée, jamais montrée aux joueurs.

### Le code d'accès et le lien d'invitation

Onglet « Joueurs », panneau « Inviter des joueurs » : chaque campagne a un
**code d'accès** de huit caractères, et un lien qui le contient. « Copier le
code » ou « Copier le lien », puis transmettez-le à vos joueurs.
« Changer de code… » rend l'ancien code et l'ancien lien inutilisables ; les
joueurs déjà acceptés gardent leur place.

### Qui peut entrer

Panneau « Accès des joueurs », rubrique « Avec le code d'accès » :

- « Sur approbation du MJ » : chaque joueur qui saisit le code attend votre
  accord ;
- « Ouverte : le code suffit » ;
- « Fermée aux nouveaux joueurs ».

Rubrique « Permissions » :

- « Les joueurs voient le groupe » : les autres joueurs et leurs
  personnages ;
- « Les joueurs choisissent leur personnage » : un joueur sans personnage en
  prend un parmi ceux que vous n'avez confiés à personne ;
- « Les joueurs modifient leur personnage » : seulement les champs que vous
  cochez dessous (« Tout ouvrir », « Présentation seulement », ou champ par
  champ). Ouvrez « Compétences et capacités » pour qu'ils choisissent leurs
  compétences, « Inventaire et équipement » pour qu'ils rangent leur
  inventaire.

« Enregistrer » pour appliquer.

### Accepter les demandes

Les demandes apparaissent dans le panneau « Joueurs » de l'onglet du même
nom (un badge sur l'onglet les compte, et un son les annonce). Pour chaque
joueur :

- en attente : « Accepter », « Refuser », « Exclure » ;
- accepté : « Code de reconnexion », « Retirer », « Exclure » ;
- exclu : « Lever l'exclusion ».

Un joueur exclu ne peut plus revenir, même avec le code. Le badge « En
ligne » montre qui a la campagne ouverte.

**Un joueur change d'appareil ou a effacé son navigateur ?** « Code de
reconnexion » donne un code à usage unique qu'il saisit dans son espace
joueur, rubrique « J'ai un code de reconnexion ».

### Jouer à plusieurs : trois façons

**Sur le même réseau** (même box, même Wi-Fi). Dans « Réglages », « Partage
sur le réseau », puis « Partager sur le réseau ». Le lien d'invitation de
chaque campagne utilise alors l'adresse de votre ordinateur : vos joueurs
l'ouvrent dans leur navigateur, sans rien installer. À la première
ouverture, le pare-feu de Windows demande l'autorisation : acceptez au moins
pour les réseaux privés. Les échanges ne sont pas chiffrés : ne partagez que
sur un réseau de confiance. Un réseau privé virtuel (Hamachi, ZeroTier,
Tailscale) compte comme le même réseau : son adresse apparaît dans la liste.

**À distance, sans régler votre box.** « Réglages », « Connexion à
distance », « Accepter des joueurs à distance » : JDR Tool affiche un
**code d'invitation** (il commence par `jdr1-`). Chaque joueur le colle dans
son application JDR Tool, rubrique « Rejoindre une partie à distance ». La
connexion est chiffrée, directe quand les box le permettent, par un relais
sinon. Ce code désigne votre ordinateur : vos joueurs ont encore besoin du
code d'accès de la campagne. Cette connexion demande l'application : un
simple navigateur ne peut pas l'utiliser.

**Sur un serveur.** JDR Tool s'installe aussi sur un serveur (un VPS, une
machine allumée en permanence), avec un certificat HTTPS : les joueurs
l'ouvrent dans leur navigateur à son adresse. L'installation est décrite
dans `docs/INSTALLATION_SERVEUR.md`, dans le dépôt du projet.

## Les personnages

### Créer et confier

Onglet « Personnages », « Nouveau personnage » : « Nom », « Concept »,
« Genre ». Un « Personnage joueur » peut être confié à un joueur ; les
autres genres (PNJ, marchand, garde, noble, monstre, créature, boss…) sont
joués par vous.

Sur la fiche, « Joué par » confie le personnage à un joueur accepté, ou le
laisse libre (« Personne : personnage libre »). Le filtre « Montrer » trie
la liste : « Personnages joueurs », « PNJ », « Adversaires », « Modèles ».

### La fiche

La fiche se lit de haut en bas :

- le portrait (« Ajouter un portrait ») ;
- « Rôle dans le monde » (pour les PNJ et créatures) ;
- « Fiche » : identité, progression, état (santé, fatigue, blessures…) et
  « Notes du MJ », privées ;
- « Statistiques » : un rang par statistique, et la valeur interne si la
  campagne en a ;
- « Compétences et capacités » : choisies dans le catalogue, avec leur
  maîtrise ;
- « Magie, états et progression » : écoles pratiquées, « Sorts connus »,
  « États » posés, et ce qui manque pour progresser ;
- « Inventaire et équipement » ;
- « Déplacer ou supprimer » : « Transférer vers une autre campagne… » (le
  personnage part avec sa fiche et son portrait) ou « Supprimer… ».

Chaque bloc a son bouton d'enregistrement. **Si le joueur modifie la même
fiche en même temps que vous**, vos changements s'ajoutent aux siens ; un
champ modifié des deux côtés vous est signalé : « Garder ma version » ou
« Prendre la sienne ».

### PNJ, créatures et modèles

Bloc « Rôle dans le monde » :

- « Lieu où il se trouve » ;
- « Connu des joueurs » : ils voient son nom, son portrait, son concept, sa
  présentation et son lieu (s'ils connaissent ce lieu), jamais ses notes ;
- « Niveau de danger », « Comportement », « Répliques » (une par ligne,
  prêtes à être dites à la table).

Un **modèle** ne joue pas : il sert à créer d'un coup des personnages
semblables. Cochez « Modèle », puis, dans « Créer à partir de ce modèle »,
indiquez « Combien » : dix gobelins numérotés reçoivent chacun une copie de
la fiche, des statistiques, de l'inventaire, de la bourse, de l'étal et du rôle.

## Les règles du jeu

JDR Tool n'impose aucun système : les règles se décrivent dans les onglets
« Statistiques », « Compétences », « Objets », « Magie » et « États ».

### Statistiques et rangs

Une statistique se lit dans une **échelle de rangs** : « Force : Expert »
plutôt que « Force : 17 ». Onglet « Statistiques » :

- « Nouvelle échelle de rangs » : les rangs, du plus bas au plus haut, avec
  leur icône, leur « Couleur » et leurs « Détails » (description et
  conditions de progression) ;
- les statistiques de la campagne, dans l'ordre de la fiche : « Ajouter une
  statistique », puis « Enregistrer les statistiques ».

**Système hybride.** « Valeurs internes (système hybride) » donne à chaque
rang une valeur chiffrée (Expert : 75), pour vous et les règles. Les joueurs
ne voient jamais que le rang.

### Conditions et formules

Partout où une règle dépend du personnage (progression d'un rang, accès à
une école de magie, lancer d'un sort), JDR Tool propose un éditeur de
conditions, sans langage à apprendre :

- « Il faut remplir » : « toutes ces conditions » ou « au moins une de ces
  conditions » ;
- « Ajouter une condition » : rang ou valeur interne d'une statistique,
  compétence, école de magie, niveau, expérience, objet possédé ou équipé,
  état ;
- « inverser (« pas ») » pour la condition contraire.

La ligne « En clair : » relit la condition en français. Une condition
« Incomplète » n'est pas prise en compte.

Les **jets** s'écrivent comme un lancer de dés où entrent des valeurs entre
crochets : `2d6 + [Intelligence] / 10 + 2 * [niveau]`, `[maîtrise]`,
`[magie]`. La formule est vérifiée à chaque frappe.

### Compétences et capacités

Onglet « Compétences », « Nouvelle compétence ou capacité » : « Nature »
(compétence, passif, capacité active, talent, technique, pouvoir, aptitude
raciale ou de classe), « Nom », « Maîtrise » (l'échelle où elle se lit),
« Description ». « Ouverte aux joueurs » : un joueur peut la prendre lui-même,
si vous lui ouvrez ses compétences (onglet « Joueurs ») ; la maîtrise reste
à vous.

### Objets et équipement

Onglet « Objets » : « Nouvel objet » (« Catégorie », « Nom », « Rareté »,
« Poids », « Valeur », « Charges », illustration, « Propriétés », « Effets »,
« Conditions d'utilisation »). Rubrique « Emplacements » : où il s'équipe.
Rubrique « Quand il est équipé » : un objet peut monter ou baisser le rang
d'une statistique, ou conférer une capacité, tant qu'il est porté.

**Autres raretés.** Un objet décrit une fois peut exister à plusieurs
raretés : cochez-les, l'application calcule leurs bonus et leur valeur et vous
les montre. « Corriger… » change le nom d'une version, sa valeur ou ses
effets, et lui ajoute un texte ou une capacité ; ce qui reste vide suit
l'objet de base.

**Raretés.** Le panneau « Raretés » règle leur nom, leur couleur, leur ordre,
et de combien elles multiplient les bonus et la valeur. Les malus ne changent
pas. « Fréquence » dit combien de fois chacune sort quand un marchand se
réassortit : deux fois plus grande, elle sort deux fois plus souvent ; 0,
jamais. Supprimer une rareté fait passer ses objets à la plus courante ; un
message vous le dit avant d'enregistrer.

**Qualités.** Le panneau « Qualités » décrit ce qui distingue un exemplaire
d'un autre : « Maudit », « Béni », antique… Une qualité peut multiplier les
bonus et la valeur, et porter ses propres effets (« Chance −1 rang »). Le
joueur voit la qualité de son objet et sa description : donnez-la quand son
personnage la découvre.

**Charges.** Un objet à charges s'use : chaque exemplaire a son compte. Vous
le rechargez depuis la fiche du personnage, en changeant ses « Charges ».

« Donner… » remet un objet à un personnage, à la rareté et avec la qualité
choisies ; les deux se changent ensuite sur la fiche. Le panneau « Emplacements
d'équipement » règle les emplacements (tête, mains…) et leur capacité.

Sur la fiche, l'inventaire se range au glisser-déposer, ou avec les menus et
les flèches au clavier et au doigt. Un « Objet de quête » ne peut pas être
jeté par le joueur.

### Monnaies et marchands

Onglet « Marchands ».

**Monnaies.** Une campagne commence avec l'or, l'argent et le cuivre ; changez
leurs noms, leurs abréviations et ce qu'elles valent. « Vaut » est dans la même
unité que la « Valeur » des objets : avec une pièce d'or à 1, un objet de
valeur 12 coûte 12 pièces d'or. Une monnaie sans valeur reste hors du change :
jetons de guilde, faveurs… on la donne, on ne paie pas avec.

**Bourses.** « Modifier » fixe ce que contient une bourse ; « Donner de
l'argent… » remet la même somme à chacun des personnages cochés. Personne
d'autre que vous n'ajoute d'argent à une bourse, sauf un marchand.

**Ouvrir un étal.** Choisissez le PNJ dans « Nouvel étal ». Ses réglages
disent combien d'objets il propose, s'il vend plus cher ou moins cher que leur
valeur, s'il s'interdit les raretés au-delà d'une limite, ce qu'il rachète et à
quel prix, et s'il accepte les réservations. « Ajouter au catalogue » prend un
objet, ou toute une catégorie d'un coup. L'étal reste fermé tant que vous ne
l'ouvrez pas aux joueurs, et invisible tant qu'ils ne connaissent pas le PNJ
(« Connu des joueurs », sur sa fiche).

**Réassortir.** L'application tire une rareté selon les fréquences, puis un
objet de cette rareté dans le catalogue, et recommence. Le nouveau stock
remplace l'ancien, sauf les objets réservés. « Réassortir tous les étals… » le
fait pour tous ceux qui ont un catalogue : un nouveau jour se lève. Un objet
sans valeur n'est jamais proposé. « Mettre un objet en vente… » ajoute vous-même
un lot, à la rareté et avec la qualité voulues.

**Faire affaire.** Les joueurs achètent, vendent et réservent depuis leur page.
Vous pouvez le faire pour eux, ou pour un PNJ : choisissez le personnage dans
« Faire affaire pour ». Le marchand a toujours de quoi payer et rendre la
monnaie. Une réservation coûte un acompte, déduit à l'achat : le joueur qui
renonce le perd, il lui est rendu si c'est vous qui annulez. « Mettre de côté »
réserve sans acompte.

Tout est noté dans l'« Historique » : qui a acheté quoi, à qui et pour combien.

### Magie

Onglet « Magie » : « Ajouter les écoles de départ (Feu, Eau, Nécromancie…) »
propose dix-sept écoles, à garder ou modifier. Une école a sa « Famille »,
la statistique dont elle dépend (« Dépend de »), son échelle de
« Maîtrise » et ses « Conditions d'accès ».

« Nouveau sort » : « Nom du sort », « Icône », « École », « Rang requis »,
« Coût », « Portée », « Durée », « Temps d'incantation », « Effet », « Jet de
l'effet (facultatif) », « Conditions pour le lancer », « Restrictions ».

Un personnage ne lance un sort que s'il le connaît, a accès à son école, en
a la maîtrise demandée et remplit les conditions du sort. Le joueur voit
pourquoi un sort lui est fermé.

### États

Onglet « États » : « Ajouter les états de départ (Empoisonné, Béni…) » ou
« Nouvel état » (« Genre », « Nom », « Icône », « Couleur », « Durée
habituelle », « Effets sur les statistiques »). Posez-les sur la fiche d'un
personnage, bloc « Magie, états et progression » : les joueurs les voient.

## L'univers et les cartes

### Les lieux

Onglet « Lieux » : un arbre, du plus vaste au plus précis (monde,
continent, région, ville, quartier, bâtiment, pièce…). « Nouveau lieu »,
puis « + » pour un sous-lieu. Les « Types de lieux… » sont libres :
nommez-les comme votre univers l'exige.

La fiche d'un lieu a ses rubriques (description, histoire, géographie,
population, gouvernement, ressources, niveau de danger, lieux voisins…).
Rubrique « Ce que voient les joueurs » : « Les joueurs connaissent ce lieu »,
puis cochez les rubriques qu'ils lisent. Un lieu reste caché tant que vous
ne le révélez pas.

### Les cartes

Onglet « Cartes », « Nouvelle carte » : « Carte vierge » ou « Importer une
image » (jusqu'à 16 384 pixels de côté : elle est découpée en tuiles).

**Les outils**, dans la barre au-dessus de la carte :

- ➚ « Sélectionner et déplacer » : choisir un élément, le déplacer ; poignée
  carrée pour la taille, ronde pour la rotation ;
- ✋ « Se déplacer sur la carte », 📏 « Mesurer une distance » ;
- un outil par élément : zone, territoire, forêt, montagnes, frontière,
  route, rivière, ville, village, donjon, marqueur, personnage, texte ;
- ↶ et ↷ : annuler et rétablir ;
- ⛶ « Plein écran » : la carte occupe tout l'écran, les outils restent
  dessus (Échap pour sortir) ;
- « Aimanter » : les points se posent sur la grille.

Pour un tracé (route, rivière, frontière, zone…), posez les points un à un,
ou glissez pour tracer à main levée, puis « Terminer ». Pendant le tracé :
« Retirer le dernier point », « Annuler le tracé ».

**Au doigt** (téléphone, tablette) : deux doigts pour zoomer et se déplacer ;
la rotation s'aimante tous les 15°. À la souris, Maj fait de même ; Ctrl+Z
et Ctrl+Y annulent et rétablissent.

**La fiche d'un élément** : « Nom affiché », « Description », « Couleur »,
« Taille », « Rotation (°) », « Opacité », « Calque », « Lieu représenté »,
« Ouvre la carte » (une carte plus détaillée : les cartes s'imbriquent, et un
fil d'Ariane permet de remonter), et « Secret » : jamais montré aux joueurs.

**Réglages de la carte** : nom, dimensions, fond, grille (« Sans grille »,
« Carrés », « Hexagones »), échelle (« une case représente »), et surtout :

- « Montrée aux joueurs » : ils la voient dans leur espace ;
- « Brouillard de guerre » : ils n'en voient que les parties révélées.

**Les calques** : 👁 afficher ou masquer dans l'éditeur, 🔒 verrouiller,
♟ montrer ou cacher aux joueurs, « Monter » et « Descendre ».

**Le brouillard de guerre** : choisissez « Brouillard de » (« Tout le
groupe » ou un joueur), « Révéler » ou « Masquer », puis une forme
(« ▭ Rectangle », « ◯ Ellipse », « ⬠ Polygone ») ; ou « Tout révéler »,
« Tout masquer ». « Voir comme les joueurs » montre la carte telle qu'ils la
voient. Le serveur n'envoie à chaque joueur que ce qu'il voit.

## Le monde vivant

### Factions

Onglet « Factions », « Nouvelle faction » : royaume, empire, guilde,
religion, armée, famille noble… avec son emblème, ses jauges « Puissance »
et « Stabilité », son « Dirigeant », ses « Membres » (et leur rôle), son
« Territoire » (un lieu n'a qu'un maître), sa description et son histoire.
« Ressources », « Objectifs » et « Notes du MJ » restent privés.
« Connue des joueurs » la fait apparaître dans leur vue « Le monde ».

### Relations et liens

Onglet « Relations » :

- « Nouvelle relation » entre deux factions, d'« Alliée » à « En guerre ».
  Une « Façade officielle » permet le double jeu (« officiellement neutres,
  secrètement en guerre »). « Qui la connaît » : « Publique », « Secrète »
  (seuls les personnages listés la connaissent) ou « Connue du MJ seul ».
- « Nouveau lien » entre deux personnages : amitié, amour, rivalité, dette,
  loyauté, trahison, parenté…, d'une « Intensité » de 1 à 5. Un lien va d'un
  personnage vers un autre ; la réciproque est un second lien.

Le « Graphe » montre le tout, entre « Factions » ou entre « Personnages » ;
cliquez un trait pour ouvrir la relation.

### Chronique et simulation

Onglet « Événements », « Nouvel événement » : guerre, traité, coup d'État,
assassinat, crise… avec sa « Date dans le monde », son « Récit », ce qu'il
« Concerne » et ses « Effets sur le monde » (relation entre factions, maître
d'un lieu, dirigeant, puissance, stabilité, lien entre personnages).

« À l'enregistrement » :

- « Il arrive : appliquer ses effets » ;
- « Le garder en projet : effets à valider plus tard » ;
- « Seulement pour le récit : sans effets ».

« Annuler ses effets » rétablit l'état d'avant, si rien n'y a touché depuis.
« Connu des joueurs » le fait figurer dans leur chronique (sans ses effets).

**La simulation** (« Simulation du monde… ») fait vivre le monde entre les
séances : à chaque tour, elle propose des événements selon l'état des
factions. Vous les validez (« Valider et appliquer », « Rejeter »), ou vous
la laissez « Appliquer les événements sans attendre ma validation ». Réglez
les « Heures entre deux tours », le nombre d'événements par tour, la chance
de chaque règle, vos « Événements personnalisés », ou « Jouer un tour
maintenant ». Elle n'invente ni faction ni lieu : elle fait vivre ceux que
vous avez créés.

## En séance

### Les séances

Onglet « Séances », « Prévoir une séance » (titre et date facultatifs : vos
joueurs voient la date). « Commencer » l'ouvre (un son l'annonce aux
joueurs), « Mettre en pause », « Reprendre », « Terminer la séance… ». Une
seule séance est commencée à la fois.

### Les dés

Onglet « Dés », panneau « Lancer les dés » : cliquez les dés (d2 à d100),
« +1 », « −1 », « Avantage », « Désavantage », ou écrivez le lancer :
`3d8+5`, `2d20kh1` (le meilleur de deux), `4d6dl1` (sans le plus faible),
`3d6!` (explosifs), `5d10>=8` (nombre de réussites). « Raison (facultatif) »
et « Pour » (un personnage) l'accompagnent. « Lancer secret » : vous seul
voyez le résultat. Les dés sont tirés par le serveur.

Panneau « Règles de lancer » :

- les « Lancers prédéfinis » s'affichent en boutons ; décochez « Joueurs »
  pour en garder un pour vous ;
- « Lancers privés des joueurs » : un joueur peut lancer pour vous seul.

Les « Lancers de la table » s'affichent chez tous, en direct.

### Messages aux joueurs

Onglet « Joueurs », panneau « Messages aux joueurs » : un message court
(« Vous entendez des pas dans le couloir… ») à « Toute la table » ou à un
seul joueur. Il s'affiche aussitôt chez les joueurs connectés, avec un son,
et reste lisible dans leurs « Messages du MJ ».

### La musique d'ambiance

JDR Tool ne fournit pas de musique : vous apportez la vôtre. Onglet
« Ambiance », « Ajouter des musiques » : choisissez un ou plusieurs fichiers
de votre appareil (MP3, OGG, Opus, WAV, FLAC, M4A ou WebM ; 50 Mo par
fichier, 100 musiques et 300 Mo par campagne). Puis :

- « Diffuser » : la musique joue en boucle, pour vous et pour les joueurs
  acceptés qui ont la page de la campagne ouverte ; « Reprendre au début »
  la relance ;
- « Arrêter la musique » ;
- « Renommer », « Retirer… ».

Chacun règle son volume sur son appareil. Les joueurs ne reçoivent que la
musique diffusée. Ne diffusez que des musiques que vous avez le droit de
faire entendre. Les musiques sont gardées avec la campagne et dans les
sauvegardes, mais pas dans son export : gardez vos fichiers.

### Le journal

Onglet « Journal », « Publier… » : une découverte, une rencontre, un
objectif, une quête (« En cours », « Réussite », « Échec »)… dans le journal
d'un personnage (« Privée » : seul son joueur la lit ; « Publique » : toute la
table) ou dans celui de toute la table. Vous lisez les notes publiques des
joueurs, jamais leurs notes privées.

## Partager, sauvegarder, retrouver

### Exporter et importer une campagne

Onglet « Campagne », panneau « Exporter », « Exporter la campagne » : un
fichier avec toute la campagne (règles, personnages et leur fiche, vos
notes, journal, séances, univers, cartes, monde, historique, images). Il
s'importe sur n'importe quel serveur JDR Tool : espace MJ, « Importer ».
L'import crée une **nouvelle** campagne, avec un nouveau code d'accès ; les
joueurs n'y figurent pas, ni leurs notes privées, ni vos musiques. Le
fichier contient vos notes : ne le confiez qu'à qui peut les lire.

### Les packs de contenu

Un pack de contenu réunit des règles (statistiques, compétences, objets,
magie, états, dés) et des personnages non joueurs (PNJ, créatures,
modèles), pour les partager entre vos campagnes ou avec d'autres MJ : un
bestiaire, un système de règles, une liste d'objets.

- **Faire un pack** : onglet « Campagne », panneau « Packs de contenu »,
  « Faire un pack de cette campagne… ». Il reprend toutes les règles de la
  campagne et les personnages cochés, sans leur lieu. Précisez la
  « Licence » : les conditions de réutilisation pour ceux qui le recevront.
- **La bibliothèque** : espace MJ, « Packs de contenu ». « Ajouter un pack »
  y range un fichier reçu ; « Télécharger » le fichier pour le partager ;
  « Nouvelle campagne » en crée une avec le contenu du pack seul.
- **Ajouter un pack à une campagne** : panneau « Packs de contenu »,
  « Ajouter à la campagne ». Ce que la campagne a déjà sous le même nom est
  gardé tel quel ; le reste est ajouté. Un élément du pack dont le nom est
  pris par un élément différent arrive sous un autre nom (« Force
  (Bestiaire) »). Ajouter deux fois le même pack ne crée pas de doublon.

Ne partagez que ce que vous avez le droit de diffuser.

### Les packs de ressources

À ne pas confondre avec les packs de contenu : un pack de ressources est un
**dossier** d'images, de sons ou de musiques, que vos joueurs **à distance**
téléchargent une fois pour toutes. « Réglages », « Packs de ressources »
indique le dossier : créez-y un sous-dossier par pack, puis « Relire le
dossier ». Dans chaque campagne, onglet « Campagne », panneau « Ressources de
la campagne », cochez ceux qu'elle utilise.

### Les sauvegardes

Espace MJ, « Sauvegardes ». Une sauvegarde contient tout le serveur :
campagnes, joueurs, personnages, images, musiques et historique. JDR Tool en
fait une à sa fermeture et toutes les six heures quand quelque chose a
changé, et garde les dix dernières ; « Sauvegarder maintenant » en fait une
qui reste jusqu'à ce que vous la supprimiez.

« Restaurer… » ramène tout le serveur à l'état de la sauvegarde ; une
sauvegarde de l'état actuel est faite juste avant, pour pouvoir revenir en
arrière. Pour changer d'ordinateur : « Télécharger » une sauvegarde,
déposez-la dans le dossier indiqué sur la nouvelle installation, puis
restaurez-la.

### L'historique

Onglet « Historique » : les changements importants de la campagne, qui les a
faits et quand. Seul le MJ le voit. Le « Journal du serveur », page
« Sauvegardes », note les sauvegardes, restaurations et suppressions de
campagnes.

### Supprimer une campagne

Onglet « Campagne », panneau « Supprimer la campagne » : la suppression est
définitive ; seule la restauration d'une sauvegarde antérieure peut la
rattraper. Exportez-la d'abord si vous voulez en garder une copie.

## Le son sur cet appareil

« Réglages » (en haut de chaque page) règle le son de l'appareil sur lequel
vous êtes, et de lui seul : « Volume général », « Jouer les effets
sonores » (lancers de dés, journal, demandes des joueurs, début de séance,
chacun avec « Écouter »), « Jouer la musique d'ambiance » et son volume. Si
le navigateur a bloqué la musique, le bandeau « Ambiance » propose
« Écouter ».

## Questions fréquentes

**Mes joueurs ne trouvent pas la campagne avec le code.** Vérifiez qu'elle
est « En cours », et que l'accès n'est pas « Fermée aux nouveaux joueurs ».

**Mes joueurs ne peuvent pas ouvrir le lien d'invitation.** Sans partage,
le lien ne fonctionne que sur votre ordinateur : « Réglages », « Partage sur
le réseau ». Pour des joueurs hors de votre réseau : « Connexion à
distance », ou un serveur.

**Un joueur ne voit pas un lieu, une carte ou un PNJ.** Rien n'est montré
aux joueurs sans votre accord : « Les joueurs connaissent ce lieu »,
« Montrée aux joueurs » (carte), un calque ♟ montré, « Connu des joueurs »
(PNJ, faction, événement). Sur une carte avec brouillard, révélez la zone.

**Un joueur ne peut pas modifier sa fiche, ses compétences ou son
inventaire.** Onglet « Joueurs », « Accès des joueurs » : « Les joueurs
modifient leur personnage », et les champs ouverts.

**La musique ne joue pas.** Elle joue tant que la page de la campagne est
ouverte, si « Jouer la musique d'ambiance » est coché dans les « Réglages »
de l'appareil. Si le navigateur l'a bloquée, cliquez « Écouter » dans le
bandeau « Ambiance ».

**J'ai fait une erreur.** Sur une carte, ↶ annule. Un événement appliqué
s'annule (« Annuler ses effets »). Pour le reste, une sauvegarde se
restaure.
