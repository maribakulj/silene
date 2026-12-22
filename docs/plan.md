# Silene en Rust : plan de réécriture et d'ouverture aux musées et galeries

État au 22 décembre 2026. La décision DR-1 est prise ([ADR 0001](adr/0001-conversion-documentaire-dans-silene-r.md)) ; DR-2 à DR-8 (§9) attendent le mainteneur, et le reste du plan est une proposition. Aucune ligne de Rust n'est écrite. « Silene » désigne le dépôt Python (`maribakulj/silene`, commit `31886a8`), « Silene-R » la réécriture.

## 1. Ce que le plan propose

Silene-R est un serveur livré en un seul binaire, qui lit les catalogues d'une institution, en garde un miroir local, et n'en publie que ce qu'elle a approuvé. Cette promesse est celle de Silene. Deux choses changent. Le modèle public cesse d'être une notice plate pensée pour le livre et devient une description d'objets, d'événements, d'agents, de lieux et de concepts, alignée sur le CIDOC CRM. Les formats des musées (LIDO en entrée et en sortie, Linked Art et CIDOC CRM en sortie) deviennent des formats de premier rang, au même titre que MARC, EAD et Dublin Core.

L'ordre importe plus que la liste. Porter les 56 000 lignes de Python puis ajouter les musées obligerait à refaire le modèle, la politique de publication, le magasin et l'API une seconde fois. Le plan commence donc par le modèle et par une tranche verticale musée complète (jalon M1), puis reporte sur ce socle ce que Silene fait déjà pour les bibliothèques et les archives.

## 2. Point de départ mesuré

### 2.1 Ce que Silene sait faire

Le code compte 56 393 lignes dans `app/` et 2 577 tests. Omeka S 4.1 et 4.2, Koha 25.11, AtoM 2.10.2, OAI-PMH, SRU, Elasticsearch, OpenSearch et Solr sont qualifiés en CI sur de vrais logiciels. La politique de publication (refus par défaut, usages champ par champ, canaris sur toutes les surfaces), les générations atomiques du miroir, les jetons OAI signés et la garde des sorties réseau sont des acquis à reprendre tels quels dans leur comportement.

La V1 n'est pas terminée pour autant. Selon `docs/livraison-v1.md`, ce qui manque tient surtout à des humains : panel d'utilisateurs, corpus réels d'institutions, audit externe, signature des installateurs, validation de la spécification. **La réécriture ne débloque aucun de ces points et les repousse tous**, puisqu'ils devront porter sur le nouveau produit.

### 2.2 Ce que l'importeur LIDO actuel perd

L'importeur LIDO (`app/importers/lido.py`) a été passé sur 23 notices réelles de quatre sources : Städel (11), museum-digital Hessen et Westfalen (7), Yale Center for British Art (5). Ce sont les fixtures publiques de Palomar.

| Information | Présente dans | Conservée dans | Cause |
|---|---|---|---|
| Matières et techniques | 16 notices | 0 | cherchées sur l'objet, alors qu'elles sont dans l'événement de production |
| Bornes de datation (`earliestDate`) | 20 notices | 0 | seul `displayDate` est lu ; quatre dates réduites à une année retrouvent ensuite des bornes à l'analyse du texte |
| Images | 23 notices | 5 | les types d'image sont des URI de la terminologie LIDO, l'importeur attend des mots anglais |
| Identifiants de concepts (AAT, GND, Iconclass) | 1 689 `conceptID` | 0 | non lus |
| Sujets | 678 `subjectConcept` | 0 | non lus |
| Production chez museum-digital | 5 notices | 0 | « Hergestellt » n'est pas reconnu |

Il y a plus grave que la perte : deux notices sur 23 reçoivent une attribution que la source ne fait pas. Un dessin que le Städel dit « fraglich » (douteux) est donné à Rodin, et une aquarelle d'un « follower of » John Varley est donnée à Varley. Le modèle actuel n'a aucun endroit où écrire le doute.

Les dates posent le même problème en amont : `vers 1880`, `1871 - 1874`, `4e quart 19e siècle` et `-0500` restent du texte sans bornes. Aucune œuvre antique ne peut être trouvée par période.

### 2.3 Ce que Palomar a déjà résolu

L'ADR-002 de Silene réserve LIDO riche, Linked Art et CIDOC CRM à un compilateur documentaire en Clojure. Palomar (`maribakulj/Palomar`) répond à cette description et a fait ce travail. Il lit LIDO 1.0 et 1.1, valide contre les XSD officiels, projette vers le CRM 7.1.3 et Linked Art, et rend compte de chaque valeur perdue. Sur 500 objets du Yale Center for British Art comparés au Linked Art que ce musée publie lui-même, il retrouve 480 des 499 auteurs, les 31 influences et 1 004 des 1 027 matières (`docs/eval/ycba.md`).

Ses tables de vocabulaire (types d'événements, rôles, qualificatifs d'attribution, sources d'autorité) sont des données EDN, réutilisables sans porter le code. Le dépôt est sous Apache-2.0, mais plusieurs tables reprennent la terminologie LIDO, sous CC BY 4.0 : il faut garder leurs attributions. C'est l'actif le plus précieux du projet, et l'ADR 0001 fixe la façon de s'en servir.

## 3. Pourquoi Rust, et ce que Rust n'apportera pas

Deux raisons tiennent. La première est la **distribution** : une petite institution installe un fichier, sans Python embarqué, ni roues hors ligne, ni environnement virtuel à mettre à jour. Silene consacre environ 7 000 lignes à compenser cette absence (`app/update/`, `app/desktop.py`, `scripts/desktop/`, `scripts/server-archive/`) ; la mise à jour restera à écrire, mais pour un seul fichier. La seconde est la **frontière de publication** : en Rust, un exporteur peut n'accepter que le type `PublicRecord`, que seule la politique de publication sait construire. Une fuite par oubli devient une erreur de compilation. Avec un graphe d'entités à la place d'une notice plate, cette garantie prend beaucoup de valeur.

Trois raisons souvent invoquées ne tiennent pas ici. Les cibles de performance sont déjà atteintes : sur 250 000 notices à chaud, p95 de 88 ms en recherche simple et de 201 ms avec facettes, pour des cibles de 500 ms et 1 s. Les facettes à froid, lentes (environ 3 s), dépendent de SQLite, que Silene-R garde. Enfin Python est déjà sûr en mémoire.

Le coût est réel : des mois de comportements durcis par des revues successives sont à reprendre, et 129 des 146 fichiers de tests importent directement le code Python, donc ne se rejouent pas sur un autre serveur. Le §7 traite ce risque.

## 4. Périmètre

### 4.1 Quatre métiers, un modèle

| | Bibliothèque | Archives | Musée | Galerie, lieu d'exposition |
|---|---|---|---|---|
| Unité décrite | édition, exemplaire | unité de description dans une hiérarchie | objet unique, naturel ou fabriqué | œuvre présentée, exposition |
| Structure propre | auteurs, éditeur, ISBN | fonds, séries, communicabilité | événements : production, acquisition, découverte, restauration | commissariat, dates, lieu, œuvres prêtées |
| Difficultés | exemplaires masqués | délais de communicabilité | attributions douteuses, dates avant notre ère, mesures par partie, provenance | pas de collection propre, artistes vivants, éditions et multiples, œuvres temporelles ou à dimensions variables |
| Ne doit jamais sortir par défaut | données d'usagers | documents non communicables | valeur d'assurance, prix, localisation en réserve, donateur ou vendeur, lieu exact de fouille ou d'espèce protégée | prix, disponibilité, acheteur, prêteur, conditions de prêt |
| Entrées | MARC21, UNIMARC, DC | EAD 2002, EAD3, DC | LIDO, CSV | CSV, LIDO |
| Sorties propres | DC, schema.org | DC, schema.org | LIDO, LIDO-MC, Linked Art, CRM, DC | Linked Art, schema.org |

Une même institution peut relever de plusieurs colonnes : une médiathèque avec un fonds d'estampes, un musée avec une bibliothèque et des archives. Silene-R accepte donc plusieurs sources de métiers différents dans une instance. Une instance reste celle d'une seule institution.

### 4.2 Normes visées

| Norme | Version fixée | Usage |
|---|---|---|
| CIDOC CRM | **7.1.3**, version officielle qui correspond à l'ISO 21127:2023 | référence du modèle, sortie RDF. Les 7.3.2 (mars 2026) et 7.4 (août 2026) sont des brouillons : on ne les suit pas |
| Linked Art | modèle et API **1.0** | JSON-LD public, points d'accès par entité, liens HAL |
| LIDO | lecture **1.0 et 1.1**, écriture **1.1** | import, moissonnage, OAI-PMH sortant |
| LIDO-MC | spécifications du 24 mars 2025 | profil de sortie pour le ministère de la Culture |
| EODEM | 1.0, profil de LIDO pour les prêts | reconnu en entrée, conditions du prêteur écartées avant stockage |
| OAI-PMH | 2.0 | entrée et sortie |
| MARC21, UNIMARC, EAD 2002, EAD3, Dublin Core | ceux de Silene | parité |

LIDO-MC a un débouché concret. POP moissonne des gisements externes depuis décembre 2025, et Joconde a reçu ainsi 258 152 notices de Paris Musées. Un musée qui installe Silene-R pourrait proposer le même canal, sous réserve de l'accord du ministère, à demander.

### 4.3 Hors périmètre

Silene-R ne rapproche pas les autorités, ne déduit pas d'œuvre abstraite à partir des éditions, n'invente aucun lien entre deux événements et ne propose rien à un curateur : ce travail reste à Palomar. Il n'offre ni SPARQL, ni gestion de collections, ni gestion des prêts ou des ventes, ni génération de manifestes IIIF, ni hébergement multi-institution. EDM, RiC-O, LRMoo et Schematron attendent un partenaire qui les demande.

## 5. Architecture

### 5.1 Modèle

Le noyau décrit neuf entités : objet physique, œuvre visuelle, texte ou édition, unité archivistique, agent, lieu, événement, ensemble (collection, fonds, exposition vue comme groupe d'œuvres), concept. Une notice a une entité principale et porte celles qu'elle mentionne. Ce sont des types Rust fermés, pas un graphe RDF interne : le RDF est une sortie, calculée, jamais stockée.

Chaque valeur est un énoncé, avec sa langue, son emplacement dans la source et son degré : affirmé, incertain ou abandonné. Un auteur porte un rôle et un qualificatif d'attribution. « Attribué à », « suiveur de », « d'après » et « anciennement attribué à » sont quatre cas distincts, et aucun ne fait de la personne l'auteur.

Une date garde son texte d'origine et des bornes en années signées, donc avant notre ère. Les bornes viennent de la source quand elle les donne. Sinon une grammaire fermée, en français et en anglais, les calcule pour les formes courantes (« vers », « avant », « entre », siècles, quarts et moitiés de siècle) et les marque comme déduites. Ce qu'elle ne reconnaît pas reste du texte.

### 5.2 Trajet d'une notice

```text
source ──lecture──▶ SourceRecord ──politique──▶ PublicRecord ──▶ magasin (SQLite, FTS5)
                        │                            │                  │
                   pertes de lecture            champs écartés          ▼
                                                              API /v1 · Linked Art · CRM
                                                              LIDO · Dublin Core · OAI-PMH
```

La politique s'applique **avant l'écriture sur disque**, comme aujourd'hui. Tout ce qui sort est calculé depuis `PublicRecord`. En particulier, le LIDO publié est régénéré et jamais recopié depuis la source, dont le XML d'origine peut contenir un prix d'achat ou un nom de vendeur.

Le passage au graphe ouvre une fuite que la notice plate n'avait pas : une page d'agent ou de lieu pourrait révéler qu'une notice non publiée existe. La règle est qu'une entité secondaire n'existe publiquement que si une notice visible la mentionne dans un champ approuvé, et que ses compteurs ne portent que sur ces notices.

Chaque lecture et chaque écriture rend la liste de ce qu'elle n'a pas su traiter. L'assistant l'affiche avant publication (« 14 champs de votre export ne sont pas repris »). C'est le principe de Palomar, ramené à ce qu'un opérateur peut lire.

### 5.3 Espace de travail

| Crate | Contenu | Reprend |
|---|---|---|
| `silene-model` | entités, énoncés, dates, identifiants, `SourceRecord` | `schemas/` |
| `silene-policy` | portée, usages par champ, signaux de risque, `PublicRecord` | `publication/`, `query_policy/` |
| `silene-formats` | lecture et écriture LIDO, MARC, EAD, DC, CSV ; écriture CRM, Linked Art, schema.org ; tables de vocabulaire | `importers/`, `mapping/`, `mappers/` |
| `silene-store` | magasin SQLite, générations, recherche, tombstones, état | `store/`, `storage/`, `adapters/mirror/` |
| `silene-sources` | client HTTP gardé, OAI-PMH, SRU, REST, profils, détection, synchronisation | `connectors/`, `sync/`, `network/`, `jobs/` |
| `silene-server` | API publique, OAI-PMH, administration, assistant | `public_api/`, `oai_provider.py`, `admin_*`, `dashboard/`, `auth/`, `rate_limit/` |
| `silene` | binaire : `serve`, `import`, `check`, `convert`, `backup`, `update` | `cli.py`, `update/`, `maintenance/` |

`silene-model`, `silene-policy` et `silene-formats` n'ont ni réseau, ni disque, ni horloge, ce qui permet de les tester et de les fuzzer seuls. `unsafe` est interdit dans tous nos crates.

### 5.4 Bibliothèques

Versions relevées sur crates.io le 22 décembre 2026 ; la chaîne disponible est Rust 1.97.

| Besoin | Choix | Remarque |
|---|---|---|
| HTTP | `axum` 0.8, `tokio` 1.55, `reqwest` 0.13 avec rustls | la garde des destinations se place dans le résolveur et le connecteur |
| Magasin | `rusqlite` 0.44, SQLite compilé dans le binaire | mêmes requêtes FTS5 que Silene ; écritures sur un fil dédié |
| XML | `quick-xml` 0.43, en flux | DTD refusées, profondeur et taille bornées |
| RDF | `oxrdf` 0.3, `oxttl` 0.2 | Linked Art est écrit en types `serde`, pas par conversion RDF |
| Pages | `minijinja` 3 | vise la reprise des 39 gabarits Jinja ; ils utilisent `.format()` et `.items()`, à vérifier en R0 |
| Configuration | TOML | `serde_yaml` est abandonné par son auteur, et aucune installation n'est à migrer |
| Validation XSD | **ouvert** (R0) | voir le risque 1 |
| Tests | `insta`, `proptest`, `cargo-fuzz`, `testcontainers`, `jsonschema` | |

Ne sont pas portés : le limiteur Redis, la fenêtre native `pywebview` (le navigateur du système suffit), l'empaquetage Python.

### 5.5 API publique

Silene n'ayant jamais été déployé, `/v1` peut changer de forme. Les routes et leurs règles restent (recherche, notice, facettes, suggestions, collections, schéma, OAI). La notice change : `creators`, aujourd'hui une liste de chaînes, devient une liste d'agents avec rôle, qualificatif et identifiant. `SPECS.md` §9.1 demandait déjà des objets avec nom, rôle et identifiant. Les blocs `museum` et `archive` disparaissent au profit des entités.

S'y ajoutent des points d'accès Linked Art par type (objets, œuvres visuelles, personnes, groupes, lieux, événements, ensembles, concepts), avec les liens HAL et le format de réponse de recherche de l'API 1.0. Les recherches nommées se limitent d'abord à sept : `objectProducedByAgent`, `objectClassifiedAsConcept`, `objectMadeOfMaterial`, `objectCurrentPlace`, `objectMemberOfSet`, `workRepresentsConcept`, `activityCarriedOutByAgent`. OAI-PMH sert `oai_dc` partout, et `lido` là où la notice est un objet ; ailleurs il répond `cannotDisseminateFormat`.

## 6. Lots

Chaque lot est une pull request ou une courte série. Il se termine par ses preuves en CI et par un rapport d'écarts. Les tailles sont relatives.

### R0. Preuves techniques et décisions (S)

Aucun essai Rust n'a été exécuté pour préparer ce plan : la faisabilité repose ici sur la documentation des bibliothèques. R0 la vérifie par cinq essais jetables, chacun avec un résultat écrit : valider les 23 notices et des variantes fautives contre les XSD LIDO 1.0 et 1.1 ; rendre les 39 gabarits ; ouvrir un magasin Silene existant et obtenir les mêmes résultats de recherche ; compiler un binaire pour Linux, Windows et macOS ; lire en flux un LIDO de 200 Mo sous 256 Mo de mémoire. Le mainteneur tranche DR-3, DR-4 et DR-5.

**Sortie :** cinq résultats écrits. Si la validation XSD échoue par toutes les voies, elle passe en CI seulement et le serveur s'en tient à des contrôles de structure.

### R1. Modèle, dates et politique (L)

`silene-model` et `silene-policy`, avec les signaux de risque des quatre métiers.

**Sortie :** aucun code hors de `silene-policy` ne peut construire un `PublicRecord` (test de compilation) ; un champ inconnu n'est jamais publié ; la grammaire de dates est évaluée sur un échantillon annoté de datations de Joconde, avec un taux d'erreur et un taux d'abstention publiés séparément.

### R2. LIDO, lecture et écriture (L)

Lecture 1.0 et 1.1, tables de vocabulaire issues de Palomar, compte rendu des pertes, écriture 1.1 puis LIDO-MC, règles de qualité du chapitre 7 des spécifications LIDO-MC.

**Sortie, sur les 23 notices :** matières 16 sur 16, bornes 20 sur 20, images 23 sur 23, aucune attribution que la source ne fait pas, aucune valeur textuelle ni lue ni signalée. Le LIDO écrit est valide contre le XSD 1.1, et le relire redonne le même `PublicRecord`.

### R3. CIDOC CRM et Linked Art (L)

**Sortie :** tout Linked Art est valide contre les schémas JSON 1.0 ; tout triplet respecte domaines et codomaines du CRM 7.1.3 ; sur les 500 paires du Yale Center, Silene-R fait au moins aussi bien que Palomar, et chaque écart avec lui est expliqué dans un fichier versionné.

### R4. Magasin, recherche et API publique (L)

Générations, synchronisation OAI-PMH, recherche, facettes, `/v1`, Linked Art, OAI-PMH sortant, clés et quotas. La configuration se fait par fichier, sans console.

**Jalon M1, tranche verticale musée :** `silene serve` moissonne un entrepôt LIDO réel, applique la politique et sert recherche, Linked Art et LIDO. Les canaris de Silene ne fuient sur aucune surface. **M1 est utile seul et constitue un vrai point d'arrêt** : on y décide de continuer, ou d'en rester à un outil musée à côté du Silene Python.

### R5. Bibliothèques, archives et sources (XL)

Dans l'ordre : fichiers (CSV, MARC, EAD, DC), SRU, Omeka S, Koha, AtoM, CollectiveAccess, puis le mode direct Elasticsearch, OpenSearch et Solr (DR-6).

**Sortie :** les jobs de qualification de Silene passent sur Silene-R avec les mêmes versions de logiciels et le même jeu synthétique. Un profil qui ne passe pas garde le niveau C.

### R6. Administration et assistant (XL)

C'est le plus gros morceau de Silene : 12 107 lignes, dont 3 971 de messages FR et EN. Les gabarits et les messages sont repris, la logique est réécrite. L'assistant gagne le choix du métier, l'aperçu des attributions et des dates, et les alertes propres aux musées et galeries.

**Sortie :** les parcours navigateur et les contrôles d'accessibilité de Silene passent. **Jalon M2 :** parité fonctionnelle, hors éléments écartés au §5.4.

### R7. Galeries et expositions (M)

Exposition comme entité publique (dates, lieu, commissaires, œuvres), prêteur masqué par défaut, éditions et multiples, dimensions variables, droits d'image distincts des droits sur les métadonnées, profil CSV pour lieux sans logiciel métier, reconnaissance d'EODEM.

**Sortie :** une exposition réelle publiée de bout en bout avec un partenaire. Sans partenaire, le lot reste expérimental et l'annonce le dit.

### R8. Distribution (M)

Archives signées et image OCI, service systemd, installateurs Windows et macOS, mise à jour par remplacement du binaire avec retour arrière, SBOM et provenance.

**Sortie :** installation hors ligne sur machine vierge, mise à jour puis retour arrière exécutés en CI. La signature dépend de certificats que seul le mainteneur peut obtenir.

### R9. Recette et bascule (L)

Performance au même banc que Silene, fuzzing prolongé, guides FR et EN. Puis les étapes humaines : panel, audit externe, pilotes dans au moins un musée, une bibliothèque et un service d'archives.

**Jalon M3 :** Silene Python est archivé, après accord explicite du mainteneur.

### Dépendances

```text
R0 → R1 → R2 → R3 ─┐
      └──────────→ R4 (M1) → R5 → R6 (M2) → R9 (M3)
                    └→ R7      R8 en parallèle dès M1
```

## 7. Comment prouver la parité

Quatre références indépendantes remplacent les tests qui ne se rejouent pas.

1. **Silene comme témoin.** Un harnais HTTP lance les deux serveurs sur les mêmes sources et compare statuts, en-têtes, totaux, ordres et pages OAI. Chaque écart voulu est inscrit dans une liste relue. Les scénarios viennent des tests de sécurité existants, réécrits en boîte noire et classés par exigence de la spécification V1 (SEC, SYN, API, TST).
2. **Palomar comme oracle.** Ses sorties CRM et Linked Art sur un corpus figé sont versionnées et comparées à isomorphisme de graphe près. Palomar ne tourne pas dans la CI de Silene-R : un script documenté régénère les références.
3. **Les schémas officiels** : XSD LIDO et OAI-PMH, schémas JSON Linked Art, RDFS du CRM 7.1.3, OpenAPI.
4. **Une mesure externe** : les 500 objets du Yale Center for British Art, téléchargés à la demande et jamais versionnés, selon les conditions du Centre.

Les corpus d'entrée sont ceux de Palomar (CC0, et cinq notices du Yale Center avec attribution) et les données ouvertes de Joconde. Un corpus réel de galerie manque, et rien ici ne le remplace.

## 8. Risques

| # | Risque | Réponse |
|---|---|---|
| 1 | Aucun validateur XSD en Rust pur n'est éprouvé sur LIDO, qui importe GML | essai en premier dans R0 ; repli sur libxml2 lié statiquement et isolé, puis sur une validation en CI seulement |
| 2 | Réécriture jamais finie, deux produits à moitié | M1 utile seul ; Silene ne reçoit que des correctifs de sécurité pendant la réécriture (DR-4) |
| 3 | Perte de durcissements acquis | harnais comparatif, liste des exigences avec preuve par exigence, revue indépendante à chaque lot |
| 4 | Deux lectures de LIDO qui divergent | ADR 0001 : tables à origine unique, écarts versionnés, une correction de vocabulaire se fait dans Palomar |
| 5 | Affirmer plus que la source | incertitude dans le type, interdiction des déductions entre événements, cas Rodin et Varley en tests permanents |
| 6 | Fuite par une entité secondaire | règle du §5.2, canaris sur agents, lieux, événements et compteurs |
| 7 | Pas de pilote musée ou galerie | en chercher un dès M1 ; sans pilote, le support reste « expérimental » |

## 9. Décisions attendues

| # | Question | Recommandation | Si l'on choisit l'inverse |
|---|---|---|---|
| **DR-1** | Où vit la conversion LIDO, CRM et Linked Art, que l'ADR-002 confie au compilateur externe ? | **Décidé le 22 décembre 2026 ([ADR 0001](adr/0001-conversion-documentaire-dans-silene-r.md)) : dans Silene-R, limitée à ce que la source affirme**, avec les tables de Palomar et Palomar comme oracle. L'ADR-002 est remplacé pour Silene-R. La spécification exige que Silene marche sans compilateur (PRD-07), et exiger une JVM annule l'intérêt d'un binaire unique | Silene-R appelle Palomar : R2 et R3 fondent, mais tout musée installe Java 21 |
| **DR-2** | Réécrire tout, ou s'arrêter à M1 ? | décider à M1, pas maintenant | s'engager sur M3 dès aujourd'hui, sans preuve sur un vrai musée |
| **DR-3** | Rompre le contrat `/v1` ? | oui, rien n'est déployé | deux modèles publics à maintenir |
| **DR-4** | Que devient Silene pendant ce temps ? | gelé sur `main`, correctifs de sécurité seulement | chaque ajout est à écrire deux fois |
| **DR-5** | « Galeries » : lieux d'exposition, galeries marchandes, ou les deux ? | les deux pour décrire œuvres et expositions, rien sur la vente | un module commercial, hors de la mission actuelle |
| **DR-6** | Reprendre le mode direct (Elasticsearch, OpenSearch, Solr) ? | oui, en dernier dans R5 : aucun parcours musée n'en dépend | l'abandonner allège R5, mais renonce à l'usage d'origine de Silene |
| **DR-7** | Version du CRM ? | 7.1.3 | suivre les brouillons 7.3 et 7.4 oblige à requalifier souvent, et Linked Art 1.0 s'appuie sur 7.1.3 |
| **DR-8** | Fenêtre de bureau native ? | non, navigateur du système | une dépendance graphique par système d'exploitation |

DR-1 est tranchée. Les essais de R0 peuvent démarrer ; R1 attend les réponses à DR-3, DR-4 et DR-5.

## 10. Sources

- Silene : [`docs/livraison-v1.md`](https://github.com/maribakulj/silene/blob/main/docs/livraison-v1.md), [`docs/specs/silene-v1.md`](https://github.com/maribakulj/silene/blob/main/docs/specs/silene-v1.md), [`docs/adr-002-compiler-separation.md`](https://github.com/maribakulj/silene/blob/main/docs/adr-002-compiler-separation.md), [`docs/perf/mirror-250k-2026-12.md`](https://github.com/maribakulj/silene/blob/main/docs/perf/mirror-250k-2026-12.md)
- Palomar : [ADR 0052](https://github.com/maribakulj/Palomar/blob/main/docs/adr/0052-museum-objects-from-lido.md), [ADR 0054](https://github.com/maribakulj/Palomar/blob/main/docs/adr/0054-who-created-a-museum-object.md), [`docs/eval/ycba.md`](https://github.com/maribakulj/Palomar/blob/main/docs/eval/ycba.md), [`docs/guarantees.md`](https://github.com/maribakulj/Palomar/blob/main/docs/guarantees.md)
- [Versions du CIDOC CRM et leur statut](https://cidoc-crm.org/versions-of-the-cidoc-crm)
- [Linked Art API 1.0](https://linked.art/api/1.0/)
- [Spécifications LIDO-MC, ministère de la Culture, 24 mars 2025](https://www.culture.gouv.fr/Media/medias-creation-rapide/profil-d-application-lido-mc.pdf)
- [Nouvelle version de POP, 19 décembre 2025](https://www.culture.gouv.fr/Media/medias-creation-rapide/edition-speciale-consacree-a-la-nouvelle-version-de-pop-plateforme-ouverte-du-patrimoine-19-12-20252)
- [EODEM, présentation par l'ICOM](https://icom-documentation.mini.icom.museum/working-groups/documentation-standards/eodem-home/)
