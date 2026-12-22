# Avancement vers la V1

Ce que chaque lot de [plan.md](plan.md) a prouvé, ce qui reste, et les arbitrages pris en route. Mis à jour à chaque intégration.

## Lots

| Lot | État |
|---|---|
| R0 Preuves | fait ([rapport](essais/r0-2026-12-22.md)) |
| R1 Produit vide installable | serveurs Linux verts sur six distributions ; installation réussie sur macOS 15 (Apple et Intel) et Windows Server 2022 et 2025 ; encore rouges : bureau Ubuntu, Windows 11 ARM, MSIX sur Windows Server 2022, installateur Windows depuis un autre compte ; macOS 26 sans réponse |
| R2 Modèle, dates, politique | fait : sur des dates jamais vues, 155 justes, 1 fausse, 12,4 % d'abstentions ([rapport](essais/r2-dates-2026-12-22.md)) |
| R3 LIDO, CRM, Linked Art, vocabulaires | fait : aucune perte non signalée, aucune fausse attribution, 489 auteurs sur 499 et toutes les matières face à Yale ([rapport](essais/r3-2026-12-22.md)). LIDO-MC n'a été relu par aucune équipe du ministère |
| R4 Magasin, recherche, API | fait ([rapport](essais/r4-2026-12-22.md)) : tous les formats sont servis ; mesures à 250 000 notices à refaire avec eux |
| R5 Assistant | écrit et joué par un navigateur piloté dans cinq situations, en français et en anglais ; aucune personne ne l'a encore essayé |
| R6 Connexion générique | fait ; sur 189 catalogues réels, 18 lus sans démarche et 32 avec une marche à suivre ([rapport](essais/r6-reconnaissance-2026-12-22.md)) |
| R7 à R9 Profils par métier | écrits ; plusieurs essayés localement sur le vrai logiciel ; aucun certifié tant que ces essais ne sont pas verts en CI (`qualification.yml`) |
| R10 Moteurs de recherche | lecture des index et recherche directe écrites, essayées localement sur six versions d'Elasticsearch, OpenSearch et Solr ; l'écran qui active la recherche directe manque ; à qualifier en CI |
| R11 Mode expert, rapprochements | en cours |
| R12, R13 | à faire |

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
| 2026-12-22 | Un retrait de champ ferme la publication de la source jusqu'à la fin de la relecture | Sinon l'ancienne version resterait servie pendant ce temps |
| 2026-12-22 | Seule une affirmation simple de la source fait un auteur ; « attribué à » devient une attribution au sens du CRM, « atelier de », « suiveur de » une influence | Dix auteurs que Yale publie dans son Linked Art sont qualifiés dans son propre LIDO : Silene suit le LIDO |
| 2026-12-22 | « Anonyme » et « inconnu » ne sont jamais une personne partagée entre notices | Ils réuniraient des œuvres sans rapport |
| 2026-12-22 | Toute colonne d'un tableau est montrée avec de vraies valeurs avant d'être publiée, même quand Silene se dit sûr | Sur des tableaux jamais vus, 79 % des colonnes sont bien proposées et 8 sur 195 l'étaient à tort avec assurance |
| 2026-12-22 | La vérification des schémas LIDO passe par un dossier temporaire privé, exception à la règle « formats sans disque » | La bibliothèque XSD ne lit ses imports que sur disque |
| 2026-12-22 | Pour chaque logiciel reconnu, l'assistant donne les étapes pour ouvrir son interface ou exporter un fichier, tirées de sa documentation ; à défaut, seulement une lettre | Neuf catalogues sur dix ne se lisent pas par leur seule adresse |
| 2026-12-22 | Silene s'arrête devant une protection contre les robots et ne la contourne pas | L'institution doit ouvrir elle-même son catalogue |
| 2026-12-22 | Interroger un moteur de recherche sans le copier est une option d'expert, éteinte par défaut, refusée si les règles de publication ne tiennent pas dans la question ([ADR 0002](adr/0002-recherche-directe.md)) | Filtrer après coup laisserait les décomptes parler des notices cachées |

## Ce qui dépend d'une personne

- Comptes de signature Apple et Microsoft, et au nom de qui distribuer.
- Une institution pilote par métier.
- Un panel d'au moins dix personnes non informaticiennes.
- Un audit de sécurité indépendant.
- La fusion vers `main`, les publications de versions et le changement de nom des dépôts.
