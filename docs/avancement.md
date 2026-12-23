# Avancement vers la V1

Ce que chaque lot de [plan.md](plan.md) a prouvé, ce qui reste, et les arbitrages pris en route. Mis à jour à chaque intégration.

## Lots

| Lot | État |
|---|---|
| R0 Preuves | fait ([rapport](essais/r0-2026-12-22.md)) |
| R1 Produit vide installable | installation, retour en arrière et effacement réussis sur GitHub ([rapport](essais/r1-2026-12-22.md)) : six distributions Linux serveur, le bureau Ubuntu (.deb et AppImage), Windows Server 2022 et 2025, Windows 11 ARM, macOS 15 et 26 sur Intel et sur puce Apple, tous verts dans un même passage |
| R2 Modèle, dates, politique | fait : sur des dates jamais vues, 155 justes, 1 fausse, 12,4 % d'abstentions ([rapport](essais/r2-dates-2026-12-22.md)) |
| R3 LIDO, CRM, Linked Art, vocabulaires | fait : aucune perte non signalée, aucune fausse attribution, 489 auteurs sur 499 et toutes les matières face à Yale ([rapport](essais/r3-2026-12-22.md)). LIDO-MC n'a été relu par aucune équipe du ministère |
| R4 Magasin, recherche, API | fait ([rapport](essais/r4-2026-12-22.md)) : tous les formats servis ; à 250 000 notices, recherche simple en moins de 304 ms et avec filtres en moins de 486 ms (95 % des cas) |
| R5 Assistant | écrit ; un navigateur piloté publie dans cinq situations en 5 à 11 clics, 40 parcours sur 40 ([rapport](essais/r5-2026-12-22.md)) ; aucune personne ne l'a encore essayé |
| R6 Connexion générique | fait ; sur 189 catalogues réels, 18 lus sans démarche et 32 avec une marche à suivre ([rapport](essais/r6-reconnaissance-2026-12-22.md)) |
| R7 à R9 Profils par métier | quinze logiciels certifiés en vingt et une versions ([liste](certification.md)). Notices changées, cachées et supprimées dans le vrai logiciel, et aucune demande capable d'y écrire : les vingt et une versions et un serveur SRU sont verts sur GitHub dans un même passage (51156701778) ; museum-digital non essayé sur un logiciel installé |
| R10 Moteurs de recherche | lecture des index et recherche directe certifiées sur six versions d'Elasticsearch, OpenSearch et Solr |
| R11 Mode expert, rapprochements | fait, mesuré sur 1 824 notices réelles ([rapport](essais/r11-rapprochements-2026-12-22.md)) ; IdRef mesuré depuis GitHub sur 385 notices françaises ; data.bnf.fr non éprouvé |
| R12 Mise en ligne | écrans joués dans un navigateur ; sous le vrai service Linux, ports 80 et 443, certificat d'une autorité d'essai (Pebble), HTTPS, renouvellement et charge prouvés jusqu'au bout sur Ubuntu 22.04 et 24.04 ([rapport](essais/r12-2026-12-22.md)). Jamais essayé avec un vrai nom et Let's Encrypt |
| R13 Recette | mesure d'adresses faite ; relecture de sécurité faite, défauts corrigés et essayés ([rapport](essais/r13-securite-2026-12-22.md)) ; comparaison avec l'ancien Silene faite, 87 exigences tenues sur 114, 14 autrement, 8 en partie, 2 non, 3 qui demandent des personnes ([rapport](essais/r13-exigences-2026-12-22.md)). Ce qui reste demande des personnes |

## Arbitrages

| Date | Décision | Raison |
|---|---|---|
| 2026-12-22 | Les blocs indépendants avancent en parallèle, une branche locale par bloc, intégrés sur une seule branche | Le modèle, la politique et les interfaces sont fixés ; les blocs ne partagent plus que ces signatures |
| 2026-12-22 | Une notice (`Record`) porte ses agents, lieux et événements en entier, au lieu de renvoyer à des tables d'entités | La politique s'applique alors à un seul objet. Les entités publiques se calculent depuis les notices publiées : rien d'autre ne peut les citer |
| 2026-12-22 | Les bornes de dates calculées portent la marque « dérivé », jamais mêlées à celles de la source | Un moissonneur doit pouvoir distinguer ce que le musée affirme |
| 2026-12-22 | Une lecture interrompue reprend au dernier point enregistré, au plus tard un jour après | Une notice masquée entre-temps ne doit pas ressortir d'une lecture ancienne |
| 2026-12-22 | Les vignettes d'un dossier de photos sont fabriquées à la lecture, après la politique, et servies seulement tant qu'une notice publiée les cite | Retirer une photo doit la fermer aussitôt ; l'original n'est jamais servi |
| 2026-12-22 | Les suppressions ne sont annoncées aux moissonneurs que pour des notices réellement servies | Annoncer les autres révélerait qu'elles existent |
| 2026-12-22 | L'API refuse un paramètre inconnu, la page publique l'ignore | Un développeur doit voir son erreur ; un visiteur n'a pas à la subir |
| 2026-12-22 | Un retrait s'applique aussitôt aux notices gardées, sans relire la source. Si elles ne permettent pas de vérifier la nouvelle règle, le catalogue ferme jusqu'à la relecture | Ce qui est retiré ne doit pas rester servi, même quand la source ne répond pas |
| 2026-12-22 | Seule une affirmation simple de la source fait un auteur ; « attribué à » devient une attribution au sens du CRM, « atelier de », « suiveur de » une influence | Dix auteurs que Yale publie dans son Linked Art sont qualifiés dans son propre LIDO : Silene suit le LIDO |
| 2026-12-22 | « Anonyme » et « inconnu » ne sont jamais une personne partagée entre notices | Ils réuniraient des œuvres sans rapport |
| 2026-12-22 | Toute colonne d'un tableau est montrée avec de vraies valeurs avant d'être publiée, même quand Silene se dit sûr | Sur 39 tableaux jamais lus, 83 % des 729 colonnes sont bien proposées et 15 le sont à tort avec assurance ([mesure](essais/r3-colonnes-2026-12-22.md)) |
| 2026-12-22 | La vérification des schémas LIDO passe par un dossier temporaire privé, exception à la règle « formats sans disque » | La bibliothèque XSD ne lit ses imports que sur disque |
| 2026-12-22 | Pour chaque logiciel reconnu, l'assistant donne les étapes pour ouvrir son interface ou exporter un fichier, tirées de sa documentation ; à défaut, seulement une lettre | Neuf catalogues sur dix ne se lisent pas par leur seule adresse |
| 2026-12-22 | Silene s'arrête devant une protection contre les robots et ne la contourne pas | L'institution doit ouvrir elle-même son catalogue |
| 2026-12-22 | Interroger un moteur de recherche sans le copier est une option d'expert, éteinte par défaut, refusée si les règles de publication ne tiennent pas dans la question ([ADR 0002](adr/0002-recherche-directe.md)) | Filtrer après coup laisserait les décomptes parler des notices cachées |
| 2026-12-22 | Les mots de passe et clés des sources sont dans un fichier lisible du seul compte de la personne, hors de la base, des sauvegardes et de la configuration exportée | Un trousseau de clés n'existe pas sur tous les systèmes, et une sauvegarde circule |
| 2026-12-22 | Une colonne inconnue qui ne contient que des oui et des non fait l'objet d'une question, sans réponse d'avance | Une colonne « Web » non reconnue publiait des objets réservés |
| 2026-12-22 | Le titre du tableau de bord dit qui voit le catalogue ; « en ligne » est réservé à Internet | Sinon on croit publié sur Internet ce que seul cet ordinateur montre |
| 2026-12-22 | Un lien vers un référentiel n'est jamais posé sans qu'une personne l'ait accepté, un par un, et les mots envoyés sont montrés avant de partir | Un mauvais lien se propage chez les moissonneurs |
| 2026-12-22 | Le fichier donné par une personne reste entier dans le dossier privé de son ordinateur ; ni sauvegarde ni transfert ne l'emportent sans son accord | Il peut contenir des valeurs d'assurance et des emplacements ; il faut le renvoyer pour changer ce qui est publié ailleurs |
| 2026-12-22 | Un lien vers une notice non publiée de la même source perd son adresse et son intitulé | L'intitulé est souvent le titre de la notice cachée |
| 2026-12-22 | La recherche rapproche singulier et pluriel par règle, en français et en anglais, les formes exactes d'abord | Pas de dictionnaire à tenir ; 68 groupes faux sur 93 496 mots français |
| 2026-12-22 | Sans contact donné, OAI-PMH annonce une adresse volontairement invalide et l'administration le signale | La norme exige une adresse ; en inventer une plausible tromperait |
| 2026-12-22 | Une sauvegarde, un transfert ou une configuration importée n'apporte jamais les réglages de la machine (navigateur, mises à jour, réseau) | Un fichier forgé pouvait faire lancer un programme |
| 2026-12-22 | Après une restauration ou un transfert, le catalogue reste fermé jusqu'à ce qu'une personne confirme ce qui redeviendrait public | Une ancienne sauvegarde republierait ce qui a été retiré depuis |
| 2026-12-22 | Les mesures du serveur ne se lisent qu'avec leur propre clé ; la porte publique ne répond qu'aux noms connus de la machine | Un mandataire mal réglé les aurait exposées ; un site visité par le personnel aurait pu lire un catalogue interne |
| 2026-12-22 | Une proposition dont l'année de mort est exacte et l'année de naissance à 15 ans près est « à vérifier », et non écartée | La règle stricte écartait la bonne personne (Fra Angelico, Claude Lorrain) |
| 2026-12-22 | Un type, une matière ou une technique ne reçoit un identifiant de l'AAT que de la source ou d'une personne | Quelques mots proches y désignent un procédé et non un objet |
| 2026-12-22 | Une source sans lecture réussie est signalée au bout de 48 heures, et n'est plus publique au bout de 30 jours ; réglable par source (1, 7, 30 jours, jamais). Elle revient seule à la première lecture réussie. Les fichiers envoyés et les sources relues seulement à la demande ne sont pas concernés | L'ancien Silene fermait après 24 heures : un petit établissement qui éteint son ordinateur le week-end ou en été perdrait son catalogue |
| 2026-12-22 | Un catalogue ainsi fermé n'annonce pas ses notices comme supprimées | OAI-PMH n'a qu'un mot, « supprimé », et les portails effaceraient leurs copies |
| 2026-12-22 | Le code qui ouvre l'administration ne sert qu'au compte qui a lancé Silene | Un autre compte du même ordinateur peut le lire sur la ligne de commande du navigateur |
| 2026-12-22 | Une personne dont le rôle est un mot propre à l'établissement est cachée, comptée et signalée ; l'administrateur dit ce qu'elle est | Une donatrice prise pour une autrice serait publiée ; un silence priverait de tout auteur |
| 2026-12-22 | Les licences des bibliothèques sont dans le programme ; leur liste, leurs failles connues et leur origine sont contrôlées à chaque changement, et chaque nuit une fois le travail dans `main` (GitHub ne lance les tâches planifiées que de là) | Elles doivent accompagner chaque copie distribuée |
| 2026-12-22 | Un acheteur qui n'est pas l'établissement compte comme ancien propriétaire, même dans une acquisition | C'est souvent une personne privée : « mode d'acquisition » ne doit pas suffire à le nommer |
| 2026-12-22 | Silene ne propose pas de liens vers les autorités de la BnF elles-mêmes ; il garde les numéros BnF qu'une source donne | IdRef et VIAF couvrent les mêmes personnes, et VIAF mène à la BnF. Une huitième source demanderait sa propre mesure |
| 2026-12-22 | Les images ne sont cochées d'avance dans aucun métier | Les montrer est une question de droits, que seul l'établissement peut trancher ; le guide le promettait déjà |
| 2026-12-22 | Quand il ne reste rien à montrer faute de lecture, la porte publique se ferme au lieu d'afficher un catalogue vide | « 0 notice » serait faux, et un moissonneur viderait sa copie |
| 2026-12-22 | Les vingt derniers réglages sont gardés, sans mot de passe, sans clé ni réseau. Revenir à l'un d'eux montre d'abord ce qui redeviendrait public, et garde les catalogues ajoutés depuis | Une clé retirée ne doit pas revivre ; retirer un catalogue effacerait le fichier envoyé |
| 2026-12-22 | Rien n'est lu quand il reste moins de 300 Mo ; l'accueil prévient sous 1 Go | Un disque plein arrête tout l'ordinateur, pas seulement Silene |
| 2026-12-22 | Une notice cachée une à une le reste après un retour à d'anciens réglages, une sauvegarde remise sur cet ordinateur ou une nouvelle configuration ; seule une personne la montre à nouveau, une par une | Une famille, un ayant droit ou un juge l'a demandé : aucun automatisme ne doit défaire ce geste |
| 2026-12-22 | Une colonne qui peut dire qui voit une fiche (« Web », « Statut », « Confidentiel ») est proposée comme telle d'après ses valeurs, et ne s'écarte que par une réponse claire | Écartée par défaut, ses lignes « non » étaient publiées |
| 2026-12-22 | Sur un serveur, un navigateur peut garder son accès 90 jours après chaque visite ; il est listé et se retire. Jamais sur un ordinateur personnel | Celui qui tient le catalogue n'est pas celui qui peut faire un code sur le serveur ; sur un ordinateur, l'icône suffit |
| 2026-12-22 | Sans clé de signature dans le programme, Silene ne propose pas de chercher les nouvelles versions et donne la page où les prendre | Il ne pourrait croire aucune d'elles, et n'a donc aucune raison de contacter qui que ce soit |
| 2026-12-22 | Une sauvegarde ne remplace jamais une base que Silene tient encore ouverte | Il en tire la liste des notices cachées une à une ; la croire vide les rendrait publiques |
| 2026-12-22 | Une lecture s'arrête avant de publier quand une colonne nouvelle, disparue ou une notice cachée qui a changé de numéro peut rendre public ce qui ne l'était pas | Le public garde l'ancienne version, et une personne répond. Une réponse inconnue dans une colonne connue n'arrête rien : elle cache |
| 2026-12-22 | Le CSV de l'ancien Silene revient, pour toute recherche jusqu'à 10 000 notices et pour le catalogue entier | Un tableau est la forme que tout le monde ouvre. Il en dit moins que les autres : JSON, LIDO et CIDOC CRM restent les formes complètes. Les tableurs français attendent des points-virgules, la page les demande pour eux |
| 2026-12-22 | Quand la liste des notices cachées une à une est perdue avec une base abîmée, le catalogue reste fermé tant qu'une personne n'a pas dit les avoir cachées de nouveau, même si elle avait accepté d'avance | On ne consent pas à ce que personne ne sait |
| 2026-12-22 | Un catalogue qui change de logiciel ou d'adresse garde ses choix et sa clé ; l'aperçu dit si les adresses publiques des notices suivent. Un nouveau mot de passe est essayé à côté de celui qui sert | Retirer puis remettre un catalogue perdait ses choix et les liens déjà donnés |
| 2026-12-22 | Sur un serveur, Silene ne lit que les fichiers envoyés et les dossiers nommés dans `config.toml`, quoi qu'on tape dans la page | Celui qui tient l'administration du catalogue n'a pas à lire la machine. Avant, taper un chemin suffisait |
| 2026-12-22 | Le bouton **Publier** porte ce que sa page montrait. Si les réponses ont changé entre-temps, l'aperçu est refait et rien n'est publié | Deux onglets, ou deux personnes, pouvaient publier ce que personne n'avait vu |
| 2026-12-22 | Accepter qu'une notice cachée ne soit plus retrouvée ne vaut que pour celles que la page nommait | Le même oui couvrait des notices disparues plus tard |
| 2026-12-22 | Une session ordinaire n'est pas listée : elle dure douze heures au plus et se ferme avec toutes les autres | Elle n'a pas de nom qu'une personne reconnaîtrait |
| 2026-12-22 | La preuve d'origine des paquets est celle que GitHub fait en publiant une version figée, pas une étape à nous | Elle couvre les fichiers mêmes que l'on télécharge, et n'écrit rien dans un registre public avant qu'une personne publie |
| 2026-12-22 | Le but de 95 % de colonnes bien proposées (MAP-03) n'est pas atteint et ne retient pas la V1 : 83 % sur des tableaux jamais lus, et 15 erreurs dites sûres sur 729 | Les noms et les valeurs seuls ne suffisent pas sur un tableau quelconque. La personne voit chaque colonne avec ses exemples, une colonne sensible n'est jamais proposée comme publique, et rien ne sort avant l'aperçu |
| 2026-12-23 | La page de recherche pour les visiteurs est fermée au départ et s'ouvre dans **Entretien**. L'adresse du catalogue dit où prendre les données, avec trois exemples. Chaque notice garde sa page | Le produit est l'API sous les sites et les portails, pas une interface de découverte de plus. Les portails renvoient vers la page des notices, qui est aussi leur identifiant |
| 2026-12-23 | L'export des musées de France vers Joconde est lu comme un format, avec ses champs fixes, sans question sur les colonnes. Dans un dossier, une mise à jour complète la notice déjà exportée | Le ministère a validé cet export dans sept logiciels de musées, dont la plupart n'ont pas d'interface ouverte connue. Une mise à jour ne contient que les champs changés : lue seule, elle viderait la notice |
| 2026-12-23 | Tous les logiciels des listes validées par le ministère de la Culture sont connus de l'assistant, avec leurs étapes. Aucun n'est dit certifié | On n'a essayé aucun d'eux de bout en bout. Quatre des nouveaux se reconnaissent à des marques relevées sur des catalogues en ligne réels ; les autres surtout à leur nom |

## Ce qui dépend d'une personne

- Comptes de signature Apple et Microsoft, et au nom de qui distribuer.
- La clé qui signe les mises à jour, à créer et à garder hors de GitHub ([publier](dev/publier.md)). Sans elle, on met à jour à la main.
- Une institution pilote par métier.
- Un panel d'au moins dix personnes non informaticiennes.
- Un audit de sécurité indépendant.
- Les publications de versions et le changement de nom des dépôts. Les contrôles planifiés partent de `main` depuis le 23 décembre 2026.
- Le signalement privé des failles et les versions figées, à activer dans les réglages du dépôt.
- La relecture des correspondances et des libellés par un documentaliste, et l'essai avec un lecteur d'écran.
