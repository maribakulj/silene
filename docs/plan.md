# Silene : plan de réécriture en Rust, jusqu'à la V1

État au 22 décembre 2026. **Silene** désigne ici le nouveau produit, écrit en Rust. L'**ancien Silene** est le code Python (`maribakulj/silene`, commit `31886a8`) ; il deviendra `silene-deprecated` quand la V1 sera livrée. Le dépôt garde le nom `silene-r` jusque-là.

Décidé : Silene se suffit à lui-même ([ADR 0001](adr/0001-silene-autosuffisant.md)). Essayé : les cinq preuves techniques du lot R0 ([résultats](essais/r0-2026-12-22.md)). Le code du produit n'est pas commencé.

## 1. La V1

### 1.1 Promesse

> J'installe Silene sur mon ordinateur, je lui indique où est ma collection, je vérifie ce qui sera public, et j'obtiens une API documentée.

La personne qui fait cela travaille dans une bibliothèque, un service d'archives, un musée, une galerie ou une photothèque. Elle ne connaît ni terminal, ni fichier de configuration, ni moteur de recherche, ni aucune des normes citées dans ce plan.

### 1.2 La V1 est le produit fini

Elle est livrée quand les neuf conditions sont prouvées, pas avant.

1. **Installation.** Sur un Windows, un macOS et un Linux neufs, le parcours va du téléchargement à l'API locale sans terminal, sans droits d'administrateur et sans logiciel à ajouter.
2. **Configuration minimale.** Le parcours standard demande cinq choses : la langue, l'adresse ou le fichier, les collections, les champs à publier, l'accès (privé, partenaires, public). Tout le reste a une valeur par défaut sûre.
3. **Options avancées.** Tout réglage est accessible dans un mode expert, et par fichier pour un service informatique.
4. **Connexion.** Chaque logiciel de la liste du §3.3 est reconnu et lu, sur une version réelle installée en CI. Toute autre collection peut entrer par un protocole ou un fichier (§3).
5. **Cinq métiers.** Une collection réelle de chaque métier est publiée de bout en bout.
6. **Mise en ligne.** Une institution qui dispose d'un serveur Linux et d'un nom de domaine obtient une adresse publique en HTTPS depuis l'assistant.
7. **Usage réel.** Au moins 90 % des parcours réussissent sans aide, sur un panel d'au moins dix personnes non développeuses.
8. **Sûreté.** Un audit indépendant ne laisse aucune faille critique ou élevée, et aucune donnée retenue ne sort par aucune surface.
9. **Durée.** Mise à jour, retour arrière, sauvegarde, restauration et désinstallation sont exécutés sur les trois systèmes.

### 1.3 Ce qu'aucune version ne peut promettre

**Se connecter automatiquement à toute base existante est impossible**, et l'annoncer tromperait les institutions. La seule offre française pour bibliothèques compte 74 solutions distinctes en 2026 selon l'enquête Tosca. Beaucoup de logiciels de musée et de photothèque ne s'ouvrent qu'avec un compte : la documentation de MuseumPlus RIA décrit un accès par identifiant et mot de passe, celle de ResourceSpace des requêtes signées par une clé personnelle. Certains n'ont aucune interface.

La V1 promet autre chose, qui se vérifie : **aucune collection exportable n'est laissée sans chemin**, et Silene dit lequel. Quand la connexion directe est impossible, il explique pourquoi et produit la demande à transmettre à l'éditeur ou à l'informatique.

**Une API sur un ordinateur portable n'est pas en ligne.** Elle s'arrête quand on le ferme. Publier vers l'extérieur demande une machine allumée en permanence et une adresse, que Silene ne peut pas créer à la place de l'institution. L'assistant le dit avant de commencer.

## 2. Cinq métiers, un modèle

| | Bibliothèque | Archives | Musée | Galerie, lieu d'exposition | Photothèque, iconothèque |
|---|---|---|---|---|---|
| Unité décrite | édition, exemplaire | unité dans une hiérarchie | objet unique | œuvre présentée, exposition | image, reportage, lot |
| Structure propre | auteurs, éditeur, ISBN | fonds, séries, cotes | production, acquisition, découverte, restauration | commissariat, dates, lieu, œuvres prêtées | photographe, sujet, personnes montrées, œuvre reproduite, tirages et négatifs |
| Difficultés | exemplaires masqués | délais de communicabilité | attributions douteuses, dates avant notre ère, mesures par partie | artistes vivants, multiples, dimensions variables | photo et objet photographié confondus, droits multiples, métadonnées dans le fichier |
| Retenu par défaut | données d'usagers | documents non communicables | assurance, prix, réserve, donateur, lieu de fouille | prix, acheteur, prêteur, conditions de prêt | position GPS, personnes identifiables, contact, licence expirée, usage interdit |
| Entrées propres | MARC21, UNIMARC | EAD 2002, EAD3 | LIDO, export vers Joconde | LIDO, CSV, Excel | IPTC, XMP, EXIF, dossier d'images |
| Sorties propres | Dublin Core, schema.org | EAD 2002, Dublin Core | LIDO, LIDO-MC, Linked Art, CIDOC CRM | Linked Art, LIDO | Dublin Core, Linked Art, manifeste IIIF |

Une institution peut cumuler les métiers : un musée a souvent une bibliothèque, des archives et une photothèque. Une instance accepte plusieurs sources de métiers différents, pour une seule institution.

**Le modèle** décrit dix entités : objet physique, œuvre visuelle, texte ou édition, image numérique, unité archivistique, agent, lieu, événement, ensemble, concept. Ce sont des types Rust fermés. Le RDF est une sortie calculée, jamais stockée. La photographie d'un tableau, le tableau et le fichier numérique sont trois entités : c'est ce qui permet de ne pas attribuer le tableau au photographe.

Chaque valeur est un énoncé, avec sa langue, son emplacement dans la source et son degré : affirmé, incertain, abandonné ou déduit. « Attribué à », « suiveur de », « d'après » et « anciennement attribué à » sont quatre cas distincts, et aucun ne fait de la personne l'auteur.

Une date garde son texte et des bornes en années signées, donc avant notre ère. Quand la source ne donne pas les bornes, une grammaire fermée les calcule en français et en anglais (« vers », « avant », siècles, quarts de siècle) et les marque comme déduites. Ce qu'elle ne reconnaît pas reste du texte.

## 3. Se connecter à une collection

### 3.1 Quatre chemins, essayés dans l'ordre

| Chemin | Ce que fait la personne | Ce que fait Silene |
|---|---|---|
| **1. Logiciel reconnu** | colle l'adresse de son catalogue | reconnaît le logiciel et sa version, trouve l'interface, applique le profil |
| **2. Logiciel reconnu, accès protégé** | colle l'adresse, puis saisit un compte en lecture seule | explique quel compte demander, avec quels droits, et rédige la demande |
| **3. Protocole ou API inconnue** | colle l'adresse | essaie OAI-PMH et SRU ; pour une API JSON ou XML, lit un exemple et propose une correspondance que la personne confirme |
| **4. Fichier** | dépose un export, ou désigne un dossier que Silene surveille | lit CSV, Excel, OpenDocument, XML, JSON, MARC, EAD, LIDO, Dublin Core, l'export vers Joconde, images avec métadonnées |

Le quatrième chemin rend la promesse tenable. FileMaker, Access et les logiciels fermés ne se connectent pas, mais exportent. Le dossier surveillé évite de recommencer à la main : un export planifié suffit à tenir l'API à jour.

La reconnaissance ne sonde que l'adresse donnée, avec un nombre de requêtes borné, sans identifiant et sans balayer le réseau. Elle distingue toujours « reconnu », « accessible » et « publiable ».

### 3.2 Correspondance des champs

Pour un logiciel certifié, le profil fait tout. Ailleurs, Silene lit un échantillon et propose une correspondance d'après les noms des champs en plusieurs langues, leur structure et leurs valeurs : une cote, un ISBN, une date, une mesure se reconnaissent. La personne voit ses propres notices avant et après, et ne tranche que les cas douteux. Un champ inconnu n'est jamais publié sans accord. Tout fonctionne sans IA et sans service distant.

### 3.3 Logiciels certifiés en V1

Règle : **certifié veut dire installé en CI, dans une version nommée, et lu de bout en bout.** Ceux du tableau sont choisis parce qu'ils passent pour librement installables, donc vérifiables sans accord commercial. Leur licence et leur installation en CI se confirment au début de chaque lot.

| Métier | Certifiés en V1 | État dans l'ancien Silene |
|---|---|---|
| Bibliothèques | Koha, PMB | Koha acquis, PMB sans profil |
| Archives | AtoM, ArchivesSpace | AtoM acquis |
| Musées, galeries | CollectiveAccess, CollectionSpace, museum-digital | CollectiveAccess expérimental |
| Photothèques | Piwigo, ResourceSpace, Phraseanet | aucun |
| Bibliothèques numériques, dépôts | Omeka S, Omeka Classic, DSpace | Omeka S acquis |
| Moteurs de recherche | Elasticsearch, OpenSearch, Solr | acquis |

museum-digital est un service et non un logiciel à installer : sa certification porte sur son interface publique.

**Logiciels commerciaux** (TMS et eMuseum, MuseumPlus, Axiell, EMu, Micromusée, Flora musées, S-Museum, Webmuseo, Actimuseo, Supremia, Modus Museum, GColl, Armadillo muse, Syracuse, Decalog, Orphée, Ligeo, Mnesys, Ajaris, Keepeek…) : ils entrent par les chemins 2, 3 ou 4 dès la V1, sans étiquette « certifié ». Un profil certifié demande un accès de test accordé par l'éditeur ou par une institution cliente. Chaque accès obtenu ajoute un profil, sans changer le produit.

**Mesure.** Avant la V1, la reconnaissance est essayée sur au moins cent adresses publiques réelles, réparties entre les métiers. On publie le taux de chaque chemin et la liste des échecs.

## 4. Ce que Silene publie

| Sortie | Pour qui | Contenu |
|---|---|---|
| API JSON `/v1` | développeurs, site web | recherche, notice, facettes, suggestions, collections, documentation OpenAPI |
| Page d'une notice | portails, liens | la notice lisible dans le navigateur, à son adresse permanente |
| Page de recherche, **en option** | visiteurs d'un établissement sans site | recherche dans le navigateur, sur la même API ; fermée tant que l'établissement ne l'ouvre pas |
| OAI-PMH | portails | `oai_dc` pour tous, `lido` pour les objets, `ead` pour les archives |
| Linked Art 1.0 | musées, chercheurs | points d'accès par entité, liens HAL, recherches nommées |
| CIDOC CRM 7.1.3 | chercheurs | Turtle et N-Triples par notice et en lot |
| LIDO 1.1, LIDO-MC | Joconde, agrégateurs | par notice et en lot |
| EAD 2002 | FranceArchives, portails d'archives | un fichier par instrument de recherche |
| Manifeste IIIF Presentation 3 | visionneuses | construit sur les images que la source publie |

FranceArchives accepte l'EAD et le Dublin Core, et moissonne en OAI-PMH. POP moissonne des gisements externes depuis décembre 2025. Ces deux débouchés restent à confirmer avec chaque équipe.

Tout ce qui sort est calculé depuis la version approuvée de la notice. Un fichier source n'est jamais recopié : le LIDO d'origine peut contenir un prix d'achat, et une image une position GPS.

**Images.** Quand la source publie ses images, Silene donne le lien. Quand elle n'est qu'un dossier de fichiers, il fabrique une vignette et un aperçu, sans métadonnées cachées, et ne sert jamais l'original. Droits sur l'image, droits sur l'œuvre montrée et droits sur la notice sont trois champs distincts.

**Vocabulaires.** Silene livre une table d'alignement des types, matières et techniques les plus courants vers l'AAT, utilisable hors ligne. Il propose, sur demande, des correspondances avec IdRef, VIAF, ULAN, GND, Wikidata et GeoNames. La personne accepte ou refuse, et sa décision est conservée d'une synchronisation à l'autre.

## 5. Architecture

### 5.1 Trajet d'une notice

```text
source ──lecture──▶ SourceRecord ──politique──▶ PublicRecord ──▶ magasin (SQLite, FTS5) ──▶ sorties
                        │                            │
                 valeurs non reprises          champs retenus
```

La politique s'applique avant l'écriture sur disque. En Rust, une sortie n'accepte que `PublicRecord`, que seule la politique sait construire : publier un champ retenu par oubli ne compile pas.

Une page d'agent, de lieu ou de personne photographiée ne doit pas révéler qu'une notice retenue existe. Une entité n'est donc publique que si une notice visible la cite dans un champ approuvé, et ses compteurs ne portent que sur ces notices.

Chaque lecture rend la liste de ce qu'elle n'a pas repris. L'assistant l'affiche avant publication.

### 5.2 Un binaire, sept crates

| Crate | Contenu |
|---|---|
| `silene-model` | entités, énoncés, dates, identifiants |
| `silene-policy` | visibilité, usages par champ, signaux de risque, `PublicRecord` |
| `silene-formats` | lecture et écriture des formats, vocabulaires, correspondance des champs |
| `silene-store` | magasin, générations, recherche, état |
| `silene-sources` | client HTTP gardé, protocoles, profils, reconnaissance, synchronisation, dossiers surveillés |
| `silene-server` | API, sorties, administration, assistant, page de consultation |
| `silene` | binaire, installation, service, mise à jour, sauvegarde |

Les trois premiers n'ont ni réseau, ni disque, ni horloge. `unsafe` est interdit dans nos crates.

### 5.3 Bibliothèques retenues

| Besoin | Choix | Preuve |
|---|---|---|
| HTTP, TLS | `axum` 0.8, `tokio`, `reqwest` 0.13 avec rustls | binaire R0 |
| Magasin | `rusqlite` 0.44, SQLite embarqué | 194 requêtes sur 194 identiques |
| Pages | `minijinja` 3.1 | 651 pages sur 651 identiques |
| XML, XSD | `quick-xml` 0.43, `uppsala` 0.12 | 600 verdicts sur 600 identiques à libxml2 |
| RDF | `oxrdf`, `oxttl` | à prouver en R3 |
| Tableurs | `calamine` | à prouver en R6 |
| Images | `image`, `kamadak-exif`, lecteur XMP sur `quick-xml` | à prouver en R9 |
| Certificats HTTPS | `rustls-acme` ou `instant-acme` | à prouver en R12 |

`uppsala` est jeune. La référence libxml2 reste donc dans les tests, et une notice invalide est signalée, jamais refusée pour ce seul motif : les cinq notices du Yale Center essayées sont elles-mêmes invalides.

### 5.4 Pourquoi Rust

Deux raisons tiennent : un fichier unique à installer, et une politique de publication garantie par les types. La vitesse n'en est pas une. L'ancien Silene tient déjà ses cibles (recherche en 88 ms et facettes en 201 ms au 95e centile, sur 250 000 notices), et R0 confirme que le temps est dans SQLite.

## 6. Installer, régler, mettre en ligne

### 6.1 Installation

| Système | Forme | Premier lancement |
|---|---|---|
| Windows 10 et 11 | installateur par utilisateur | menu Démarrer, icône de notification, navigateur |
| macOS, Apple et Intel | application dans une image disque | Applications, icône de barre des menus, navigateur |
| Linux de bureau | `.deb`, `.rpm`, AppImage | menu des applications, navigateur |
| Serveur Linux | paquet avec service, image OCI | adresse affichée avec un code à usage unique |

L'icône sert à ouvrir, arrêter et connaître l'état. La mise à jour est proposée, jamais imposée, précédée d'une sauvegarde et réversible. La désinstallation demande si les données sont gardées. Tout s'installe hors ligne.

**Signature.** Sans elle, Windows et macOS affichent un avertissement qui arrête une personne non informaticienne. Elle demande des comptes que seul le mainteneur peut ouvrir.

- **Apple** : programme développeur à 99 USD par an, avec une exonération possible pour les organismes à but non lucratif et publics.
- **Microsoft** : son service de signature est ouvert aux organisations de l'Union européenne, pas aux développeurs individuels, d'après sa documentation. Deux autres voies existent. Un certificat d'organisation coûte 150 à 300 USD par an, et un logiciel nouveau déclenche quand même l'avertissement SmartScreen tant qu'il n'a pas acquis de réputation. Le Microsoft Store signe lui-même les paquets MSIX, sans certificat à acheter. **R1 essaie d'abord le Store** : il faut vérifier que Silene fonctionne dans ce format, avec son icône et son service local. L'installateur classique reste nécessaire aux postes sans Store.

### 6.2 Réglages

**Mode simple** : les cinq questions du §1.2, un tableau de bord, des alertes en langage courant.

**Mode expert** : correspondance champ par champ, règles de visibilité, plusieurs sources, fréquence de synchronisation, clés et quotas par partenaire, recherche directe sur Elasticsearch, OpenSearch ou Solr au lieu du magasin local, formats de sortie, vocabulaires, réseau et proxy, journaux et métriques, fichier de configuration, ligne de commande.

Passer en mode expert ne change rien à ce qui est publié. Tout l'écran existe en français et en anglais, et vise WCAG 2.2 AA.

### 6.3 Mise en ligne

L'assistant propose trois portées : cet ordinateur, le réseau de l'établissement, Internet. Pour Internet, il vérifie le nom de domaine, obtient le certificat HTTPS avec accord, teste l'adresse depuis l'extérieur quand c'est possible, et sinon rédige la demande au service informatique. Il n'ouvre jamais un port, un tunnel ou un pare-feu de lui-même. Une configuration préparée sur un poste se transfère vers un serveur par un fichier de sauvegarde.

## 7. Lots

Chaque lot se termine par ses preuves en CI. Tailles relatives : S, M, L, XL.

| Lot | Contenu | Sortie | Taille |
|---|---|---|---|
| **R0. Preuves** | cinq essais jetables | fait, sauf l'exécution sous Windows et macOS | S |
| **R1. Produit vide installable** | CI sur les trois systèmes, binaire, premier lancement, icône, mise à jour, désinstallation | un installateur non signé fonctionne sur trois machines neuves de CI | L |
| **R2. Modèle, dates, politique** | dix entités, énoncés, grammaire de dates, signaux de risque des cinq métiers | rien hors de la politique ne construit `PublicRecord` ; taux d'erreur et d'abstention des dates publiés sur un échantillon annoté | L |
| **R3. LIDO, CRM, Linked Art, vocabulaires** | lecture 1.0 et 1.1, écriture 1.1 et LIDO-MC, table AAT | critères du §7.1 | XL |
| **R4. Magasin, recherche, API** | générations, recherche, facettes, `/v1`, OAI-PMH, page de consultation | **M1** : un entrepôt LIDO réel, moissonné et publié | L |
| **R5. Assistant, mode simple** | installation, connexion, aperçu, publication, tableau de bord | une personne extérieure publie un fichier sans aide | XL |
| **R6. Connexion générique** | OAI-PMH, SRU, API inconnue, tableurs, XML, JSON, dossier surveillé, correspondance des champs | les quatre chemins du §3.1 marchent sur des données réelles. **M2** : version d'essai publique | XL |
| **R7. Bibliothèques, archives, dépôts** | MARC, EAD en entrée et en sortie, Koha, PMB, AtoM, ArchivesSpace, Omeka S et Classic, DSpace | chaque profil lu en CI sur le vrai logiciel | XL |
| **R8. Musées, galeries, expositions** | CollectiveAccess, CollectionSpace, museum-digital, expositions, prêts retenus (EODEM) | idem, et une exposition réelle | L |
| **R9. Photothèques** | IPTC, XMP, EXIF, dossiers d'images, aperçus, manifestes IIIF, Piwigo, ResourceSpace, Phraseanet | idem ; aucune position GPS ni métadonnée cachée dans un aperçu | L |
| **R10. Moteurs de recherche** | Elasticsearch, OpenSearch, Solr en direct | qualification de l'ancien Silene rejouée | L |
| **R11. Mode expert, rapprochements** | réglages du §6.2, référentiels, propositions et décisions conservées | parité avec l'administration de l'ancien Silene, écarts inscrits | L |
| **R12. Mise en ligne** | serveur, HTTPS, transfert poste vers serveur, sauvegarde, restauration | adresse publique obtenue depuis l'assistant sur un serveur neuf | M |
| **R13. Recette** | signature, guides, mesure sur cent adresses, performance, panel, audit, pilotes | les neuf conditions du §1.2 : **V1** | L |

```text
R0 → R1 ──────────────────────────────┐
  └→ R2 → R3 → R4 (M1) → R5 → R6 (M2) ─┼→ R7, R8, R9, R10 en parallèle → R11 → R12 → R13 (V1)
```

L'installateur vient en premier parce qu'il porte la promesse, et qu'un produit empaqueté à la fin révèle ses défauts trop tard. M1 et M2 sont des points de contrôle, pas des produits finis.

### 7.1 Critères de R3

L'importeur de l'ancien Silene a été passé sur 23 notices LIDO réelles. Le nouveau doit atteindre :

| Information | Ancien Silene | Exigé |
|---|---|---|
| Matières et techniques | 0 notice sur 16 | 16 |
| Bornes de dates données par la source | 0 sur 20 | 20 |
| Images | 5 sur 23 | 23 |
| Sujets | 0 sur 678 | 678 |
| Attributions que la source ne fait pas | 2 (Rodin, John Varley) | 0 |
| Valeurs perdues sans être signalées | non mesuré | 0 |

S'y ajoutent la validité contre les schémas officiels LIDO et Linked Art, le respect des domaines et codomaines du CRM, et une comparaison sur 500 objets avec le Linked Art que publie le Yale Center for British Art. Seuils : au moins 480 auteurs sur 499 et 1 004 matières sur 1 027.

## 8. Comment prouver

1. **L'ancien Silene comme témoin.** Les deux serveurs lisent les mêmes sources ; on compare réponses, ordres, totaux et pages OAI. Ses scénarios de sécurité sont réécrits pour fonctionner par HTTP, car 129 de ses 146 fichiers de tests importent le code Python.
2. **Les vrais logiciels**, lancés en CI dans la version annoncée.
3. **Les schémas officiels** de LIDO, EAD, OAI-PMH, Linked Art, IIIF, et les classes du CRM.
4. **Des canaris** : des valeurs secrètes placées dans chaque champ retenu, puis cherchées dans chaque sortie, compteurs et aperçus d'images compris.
5. **Des personnes.** Une suite de tests verte ne prouve pas qu'une bibliothécaire réussit.

Palomar sert de référence de comparaison pendant R3. Silene n'en dépend ni pour se construire, ni pour fonctionner.

## 9. Hors de la V1

Chaque exclusion a sa raison propre, et peut être contestée.

| Exclu | Raison |
|---|---|
| Écrire dans le logiciel source | Silene publie. Une erreur ne doit jamais abîmer un catalogue |
| Gestion des collections, des prêts, des ventes | c'est le métier des logiciels auxquels Silene se connecte |
| Lecture directe d'une base SQL | elle contourne les règles de visibilité du logiciel, et ses tables internes changent sans prévenir. L'export suffit |
| Regrouper les éditions en œuvres | c'est une interprétation que le catalogue ne porte pas, et qu'une erreur rendrait publique |
| Serveur d'images à haute résolution | besoin de stockage sans rapport avec une installation simple. Les images déjà en IIIF sont reprises |
| SPARQL | expose à des requêtes sans borne. Les exports RDF permettent de charger un moteur dédié |
| Plusieurs institutions par instance | un cloisonnement raté mêlerait leurs données. Une instance chacune |
| Service hébergé par le projet | engage des coûts et une responsabilité que le mainteneur n'a pas décidés |
| EDM, RiC-O | aucun débouché identifié n'exige que l'institution les produise elle-même. À revoir avec un partenaire |

## 10. Risques

| Risque | Réponse |
|---|---|
| Périmètre très large pour un premier produit | M2 mis entre les mains d'utilisateurs avant les profils R7 à R10 ; l'ordre de ces lots suit leurs demandes |
| Avertissements Windows et macOS | Microsoft Store essayé dès R1, comptes de signature ouverts tôt, réputation acquise pendant M2 |
| « Automatique » compris comme « universel » | liste publique des logiciels certifiés, taux de reconnaissance publiés, raison donnée à chaque échec |
| Photo de personne identifiable publiée | personnes retenues par défaut, approbation séparée, alerte propre aux photothèques |
| Logiciels commerciaux inaccessibles | chemin par fichier dès la V1 ; demandes d'accès pendant R6 |
| Durcissements de l'ancien Silene perdus | comparaison automatique, preuve par exigence, revue à chaque lot |
| Pas d'institution pilote | recherche dès M1 ; sans pilote d'un métier, la condition 5 n'est pas remplie et la V1 n'est pas annoncée |

## 11. Décisions

**Prises.** Silene se suffit à lui-même. Le produit s'appelle Silene, l'ancien deviendra `silene-deprecated`. Le but est la V1 complète. « Galeries » inclut les photothèques.

**Retenues par défaut**, à contredire si elles ne conviennent pas : l'API `/v1` peut rompre avec l'ancienne, jamais déployée ; l'ancien Silene ne reçoit plus que des correctifs de sécurité ; le CRM reste en 7.1.3, seule version officielle récente, les 7.3 et 7.4 étant des brouillons ; les galeries marchandes peuvent décrire œuvres et expositions, sans fonction de vente.

**Que seul le mainteneur peut prendre.**

1. Au nom de qui distribuer : une personne ou une organisation. La réponse décide de l'accès au service de signature de Microsoft et à l'exonération d'Apple. À trancher pendant R1.
2. Trouver une institution pilote par métier. À commencer dès M1.
3. Qui réalise l'audit indépendant. À décider avant R13.

## 12. Sources

- Ancien Silene : [état de livraison](https://github.com/maribakulj/silene/blob/main/docs/livraison-v1.md), [spécification V1](https://github.com/maribakulj/silene/blob/main/docs/specs/silene-v1.md), [compatibilité](https://github.com/maribakulj/silene/blob/main/docs/compatibility.md), [performance](https://github.com/maribakulj/silene/blob/main/docs/perf/mirror-250k-2026-12.md)
- Référence de comparaison : [Palomar sur les objets du Yale Center](https://github.com/maribakulj/Palomar/blob/main/docs/eval/ycba.md)
- Normes : [versions du CIDOC CRM](https://cidoc-crm.org/versions-of-the-cidoc-crm), [API Linked Art 1.0](https://linked.art/api/1.0/), [LIDO-MC](https://www.culture.gouv.fr/Media/medias-creation-rapide/profil-d-application-lido-mc.pdf), [IPTC Photo Metadata](https://iptc.org/standards/photo-metadata/iptc-standard/), [EODEM](https://icom-documentation.mini.icom.museum/working-groups/documentation-standards/eodem-home/)
- Débouchés : [FranceArchives](https://francearchives.gouv.fr/fr/about), [POP](https://www.culture.gouv.fr/Media/medias-creation-rapide/edition-speciale-consacree-a-la-nouvelle-version-de-pop-plateforme-ouverte-du-patrimoine-19-12-20252)
- Interfaces : [Piwigo](https://github.com/Piwigo/Piwigo/wiki/Piwigo-Web-API), [ResourceSpace](https://www.resourcespace.com/knowledge-base/api/), [Phraseanet](https://docs.phraseanet.com/4.2/fr/Devel/index.html), [MuseumPlus RIA](https://docs.zetcom.com/framework-public/ws/ws-api-module.html), [DSpace](https://github.com/DSpace/RestContract)
- Marché : [enquête Tosca 2026, Livres Hebdo](https://www.livreshebdo.fr/article/etude-tosca-consultants-2026-sur-les-logiciels-pour-bibliotheques-lia-simpose-dans-les)
- Signature : [Apple](https://developer.apple.com/programs/whats-included/), [exonération Apple](https://developer.apple.com/support/fee-waiver/), [options de signature Windows](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options)
