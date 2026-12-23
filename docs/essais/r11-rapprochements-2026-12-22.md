# Essais R11, rapprochements, 22 décembre 2026

Liens proposés entre les personnes, lieux et termes d'un catalogue et sept référentiels : AAT, ULAN, IdRef, VIAF, GND, Wikidata, GeoNames. Le code est dans `crates/silene-sources/src/reconcile/`. Aucun lien n'est posé sans la décision d'une personne.

## Mesures

1 824 notices LIDO réelles qui portent déjà la réponse : 1 400 de six instances de museum-digital, 174 du Städel, 250 du Yale Center for British Art (YCBA). Le test cache les identifiants, interroge les vrais services et compare. Il est dans `crates/silene-sources/tests/labelled.rs`, marqué `#[ignore]`. Les notices ne sont pas dans le dépôt : les conditions du YCBA l'interdisent.

| | Interrogés | Sûrs et justes | Sûrs et faux | Sûrs, invérifiables | Première proposition juste | Aucune proposition |
|---|---|---|---|---|---|---|
| Personnes, GND | 524 | 293 | 1 | 0 | 403 sur 464, 87 % | 10 % |
| Personnes, VIAF | 524 | 220 | 2 | 1 | 428 sur 472, 91 % | 8 % |
| Personnes, ULAN | 524 | 250 | 0 | 11 | 372 sur 393, 95 % | 19 % |
| Personnes, Wikidata | 250 | 155 | 0 | 0 | 207 sur 220, 94 % | 10 % |
| Lieux, Wikidata | 250 | 5 | 0 | 1 | 113 sur 154, 73 % | 28 % |
| Sujets, GND | 600 | 0 | 0 | 0 | 449 sur 570, 79 % | 5 % |

« Première proposition juste » se compte sur les propositions, sûres ou non, que l'on peut juger : la source et la réponse partagent un référentiel, au besoin par les équivalences que publient VIAF, la GND et Wikidata.

**Sûrs et faux : 3 sur 921 propositions jugées, et ce sont très probablement des doublons du référentiel.** Pour Robert Dighton (1752-1814) et James Thornhill (1675-1734), VIAF a deux fiches aux mêmes dates ; pour James Holland (1799-1870), la GND en a deux, dont l'une le fait naître en 1800. Silene a désigné l'autre fiche. Aucun référentiel ne dit que les deux fiches sont la même personne : on le déduit du nom et des dates. Le compte reste donc à trois faux.

Pour les lieux, la prudence coûte cher : six propositions sûres sur 250. Une première règle en donnait deux fausses sur sept (la région de Kassel pour la ville, l'arrondissement de Weissensee pour le quartier). Elle a été resserrée.

Pour les personnes, une partie des silences vient de noms qui n'en sont pas dans un référentiel de personnes : « C-Maler (Vasenmaler) », un musée, une manufacture.

**Réserve.** Les règles ont été réglées sur ces mêmes notices : d'abord sur les 150 premiers cas de chaque référentiel, puis, pour les lieux et les entreprises, après lecture d'un passage plus large. Il n'y a pas de jeu de contrôle mis à part ; ces chiffres sont donc plutôt favorables. Les données viennent de musées allemands et d'un musée américain ; un fonds français, plein d'éditeurs et d'auteurs, donnera d'autres chiffres.

### IdRef, sur des notices françaises

Mesuré depuis GitHub par `.github/workflows/authorities.yml` ([exécution 51077114484](https://github.com/maribakulj/silene-r/actions/runs/51077114484)), car IdRef coupe souvent les connexions de la machine d'essai. Le travail télécharge 300 notices du Sudoc et 300 de la BnF, trouvées par cinq mots de titre fixés d'avance, et cache leurs identifiants. 264 notices du Sudoc et 121 de la BnF portent un identifiant utilisable. **Ces notices n'avaient servi à aucun réglage** : les chiffres sont ceux du premier passage.

| | Interrogés | Sûrs et justes | Sûrs et faux | Première proposition juste | Aucune proposition |
|---|---|---|---|---|---|
| Personnes et collectivités, Sudoc | 150 | 96 | 0 | 147 sur 148, 99 % | 1 % |
| Personnes et collectivités, BnF | 112 | 45 | 0 | 102 sur 109, 94 % | 2 % |
| Sujets, Sudoc | 50 | 0 | 0 | 37 sur 45, 82 % | 10 % |
| Sujets, BnF | 15 | 0 | 0 | 13 sur 15 | 0 |

Aucune des 141 propositions sûres n'est fausse. Sur un tel nombre, cela permet d'affirmer moins de 2 ou 3 % d'erreurs, pas zéro.

**Un petit musée doit attendre moins.** Le Sudoc et IdRef sont tenus par la même agence et écrivent les noms de la même façon, dates comprises : la notice y est presque la copie de la réponse. Les notices de la BnF sont plus indépendantes, mais 181 seulement des 333 fiches qu'elles citent ont une correspondance dans IdRef, et les autres n'ont pas pu être jugées. Les 87 à 91 % obtenus plus haut par des musées avec la GND et VIAF sont un meilleur repère. Sans dates de vie, aucun nom n'est donné pour sûr : c'était le cas de 58 des 249 personnes bien trouvées.

**Une demande sur 327 a échoué, par notre faute.** Silene coupait un nom à son premier chiffre, pour en ôter les dates : « 20th century-Fox » devenait « 2 », et la question n'était pas posée. Ce n'était pas une panne passagère ; la reposer n'aurait rien changé. Seule une année coupe désormais un nom. Les pannes passagères, elles, étaient déjà retentées après une attente ; le travail échoue si plus d'une demande sur cent, arrondi au-dessus, reste sans réponse.

**Des sujets introuvables.** « Épopées », « Dessin d'anatomie » et « Chansons de croisade » ne donnaient rien : IdRef range les genres dans un autre index, que Silene interroge maintenant aussi. Ces deux corrections viennent de ces notices ; les passages suivants du travail diront si rien ne se dégrade, mais ne seront plus une mesure indépendante.

IdRef et les deux catalogues étaient lents ce jour-là : environ six secondes par question.

### Types, matières, techniques, sans réseau

La table de Silene (AAT, trois langues) comparée à ce que les sources disent :

| | Termes | Table, même concept | Table, autre concept | Table, source sans AAT |
|---|---|---|---|---|
| Types | 136 | 34 | 5 | 8 |
| Matières | 46 | 18 | 0 | 13 |
| Techniques | 23 | 4 | 0 | 2 |

Les cinq écarts sont des choix différents plus que des erreurs. Pour « Lithografie », « Radierung », « Kupferstich » et « Mezzotinto » comme types d'objets, museum-digital donne le procédé et Silene propose l'estampe. Pour « Kleidung », il donne l'intitulé d'une branche de l'AAT. Une personne tranche de toute façon.

Le premier passage en montrait dix. Cinq mots allemands de la table étaient mal rangés : « Broschüre » et « Ansichtskarte » ont reçu leur propre concept ; « Urkunde », « Kanne » et « Modell », qui en ont plusieurs, ont été retirés.

Une matière composée est découpée si la table connaît chacune de ses parties : « Huile sur toile » donne peinture à l'huile et toile, à vérifier d'un clic. « Huile sur contreplaqué marin » ne donne rien.

### Temps

30 000 notices construites, en version de développement non optimisée : liste à décider en 16 ms, progression en 0,9 s, publication d'une décision qui touche 10 000 notices en 15 s.

## Les services, essayés le 22 décembre 2026

| Référentiel | Interface employée | Constat | Conditions |
|---|---|---|---|
| ULAN, AAT | `services.getty.edu/vocab/reconcile/`, protocole de rapprochement du W3C | répond, en moins de 2 s | ODC-By 1.0 |
| VIAF | `viaf.org/viaf/AutoSuggest`, avec `Accept: application/json` | répond ; la recherche SRU pèse 400 Ko par personne, écartée | ODC-By 1.0 |
| GND | `services.dnb.de/sru/authorities`, RDF | répond, sans inscription | CC0 1.0 |
| Wikidata | `wikidata-reconciliation.wmcloud.org` | répond ; 0,5 à 22 s | CC0 1.0 |
| IdRef | `www.idref.fr/Sru/Solr` | répond depuis GitHub ; coupe souvent les connexions de la machine d'essai | Licence Ouverte ; une requête par seconde |
| GeoNames | `secure.geonames.org/searchJSON` | compte gratuit obligatoire, le compte `demo` est épuisé | CC BY 4.0 |

Trois écarts avec ce qui était prévu :

- **lobid.org n'est pas utilisé pour la GND.** Le service place un contrôle anti-robot devant ses réponses. Silene ne contourne pas ce genre de barrière et interroge la Deutsche Nationalbibliothek, qui tient le fichier.
- **L'API de Wikidata refuse un programme qui ne se nomme pas** (réponse 429). Le service de rapprochement que la communauté héberge répond, avec le même contenu.
- **Le Getty rejette en bloc une question dont une seule réponse est mal formée chez lui** (réponse 422, quatre fois sur 150). Silene redemande alors les entrées une à une.

## Ce qui sort de l'ordinateur

Le nom, et rien d'autre. Ni date, ni titre, ni identifiant de notice : les dates servent à juger les réponses, sur place. Le nom vient toujours des notices publiées, donc d'après la politique de publication. Un référentiel n'est interrogé que si l'exploitant l'a autorisé ; aucun ne l'est au départ. `Detail::question` donne les mots exacts et le service, pour que l'écran les montre avant l'envoi.

Un test pose une question à chaque référentiel depuis un catalogue qui contient une valeur retenue et un identifiant marqué, puis cherche ces marques, les dates et le titre dans tout ce qui est parti et dans tout ce qui est gardé.

Une question par seconde au plus à chaque service. Une réponse est gardée trente jours.

## Comment une proposition est jugée

Chaque candidat porte ses raisons, et l'écran peut les dire en toutes lettres. Il n'y a pas de note chiffrée.

- **Sûr** : même personne d'après les deux années de naissance et de mort, sans autre candidat qui les ait aussi ; ou même nom et une année exacte, sans autre candidat du même nom ; ou un identifiant déjà donné par la source. Pour un lieu, le même nom et le pays ou la région que dit le catalogue, sans autre lieu du même nom dans ce pays : la ville de Kassel et son district restent ambigus. Pour un terme, le mot exact dans la table de Silene.
- **Ambigu** : plusieurs candidats tiennent. Aucun n'est donné pour sûr.
- **À vérifier** : un seul candidat, sans preuve suffisante. Un nom sans dates n'est jamais sûr.
- **Écarté** : des dates qui se contredisent, un groupe au lieu d'une personne, une œuvre antérieure aux dix ans de son auteur (pour une entreprise, c'est un simple doute), un terme d'une autre branche de l'AAT. Le candidat reste visible, avec ce qui l'écarte.

**Une nuance sur les dates.** Quand l'année de mort est exactement la même et que les naissances diffèrent de quinze ans au plus, le candidat est à vérifier et non écarté. Les essais ont montré que les référentiels ne s'accordent pas sur la naissance de Fra Angelico, de Claude Lorrain ou de Paul Sandby : la règle stricte écartait la bonne personne.

## Décisions

- Une décision porte sur un terme et un référentiel. Elle vaut pour toutes les notices qui citent ce terme, sauf celles dont les dates de la personne contredisent le lien accepté.
- Elle est gardée à part des notices. Un test relit une source en entier, en retire un terme, l'y remet, et retrouve le lien ; un autre annule une décision pendant une lecture, et la lecture ne la rétablit pas.
- `publish()` corrige les notices publiées sur place, en une seule transaction. Une annulation retire le lien aussitôt.
- L'export existe en CSV et en JSON. L'import vérifie que chaque adresse est bien du référentiel annoncé.

**Où le lien est écrit.** Dans un champ à part, `matches`, à côté des `ids` que donne la source. Il est ajouté après la politique de publication et ne peut accompagner qu'une valeur déjà publique. L'adresse d'une page de personne, de lieu ou de terme ne dépend que des mots et des identifiants de la source : accepter un lien ne la déplace pas, et il n'y a rien à rediriger. La page publique et `/v1/entities` montrent les deux séparément. LIDO, EAD, CIDOC CRM et Linked Art écrivent les deux.

**Conséquence pour les exports.** Le type, la matière et la technique ne sont plus alignés d'office sur l'AAT en CIDOC CRM et en Linked Art : il faut que la source donne l'identifiant ou que quelqu'un valide la proposition. Les unités, les sortes de dimensions et les langues le restent, car ce sont des codes.

## Limites

- **data.bnf.fr n'est pas éprouvé.** Le travail lit le catalogue général (`catalogue.bnf.fr`) et ne contacte jamais data.bnf.fr. Ce n'est pas un des sept référentiels : Silene ne propose pas de lien vers lui, et garde seulement les numéros de la BnF que donne la source.
- La réponse d'IdRef dans les fixtures a été recopiée au moyen d'un outil de lecture de pages web. La mesure ci-dessus, elle, emploie ses vraies réponses.
- **GeoNames n'est pas essayé avec un compte.** Le test emploie une réponse construite d'après sa documentation.
- Deux noms validés vers la même personne restent deux pages.
- Si une source commence à donner un identifiant à une personne, celle-ci change de page et ses décisions pour les autres référentiels ne s'appliquent plus. Elles restent dans l'export.
- Les sources interrogées en direct, sans copie, ne reçoivent pas de liens : Silene n'en connaît pas les termes.
- Pour un terme, la première proposition en ligne n'est jamais donnée pour sûre.
