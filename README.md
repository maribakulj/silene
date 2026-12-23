# Silene

*[En français plus bas](#silene-en-français)*

**A safe public API for the collections of small heritage institutions: libraries, archives, museums and photo libraries.**

Small institutions have data: a catalogue, a collections database, a spreadsheet, folders of pictures. They rarely have a software team. Silene lets them publish these data in a clean, stable and protected form, without hiring a developer and without changing the software they already run.

It stands between that software and the outside world. It reads your catalogue, shows you what the public would see, and publishes only what you approve: an API for websites and applications, and the formats that portals harvest. It never writes to your software.

It is one program, with nothing else to install: no database, no web server, no account to open. It runs on Windows, macOS and Linux, on an ordinary computer to prepare the catalogue, and on a Linux server to open it to everyone.

![Silene shows a record as it is in the catalogue, and next to it what the public will see, with a Publish button](docs/en/guide/images/preview.png)

> **Where things stand.** Silene is complete but not released yet: there is no version to download, the installers are not signed by Apple or Microsoft, and no institution has used it so far. See [what is not proven](#what-silene-does-not-do) and [how to try it today](#try-it-today).

**On this page:** [Who it is for](#who-it-is-for) · [How it works](#how-it-works) · [What it reads](#what-it-reads) · [What it publishes](#what-it-publishes) · [What never leaves](#what-never-leaves) · [Try it today](#try-it-today) · [On a server](#on-a-server) · [The API](#the-api) · [Limits](#what-silene-does-not-do) · [Developing](#developing)

## Who it is for

- **Small libraries, archives, museums and photo libraries** that hold their own data and have no IT staff at hand.
- **Librarians, archivists, documentalists and curators** who must give their holdings to a portal, a partner or a website, and want to do it safely.
- **Networks and portals** that want the same dependable output from every member, whatever software each one runs.

If you can fill in a form, you can run Silene. There is no code to write and no query language to learn.

**It replaces nothing.** Your library system, your collections software and your website stay as they are: Silene is the layer of data beneath them. It is not one more discovery portal. If you have no website to show your collections, it can open a simple search page, which is off until you ask for it.

**"But I don't have anything yet."** Silene publishes a catalogue, it does not help you write one. If yours is still on paper, start with a spreadsheet, or with free software such as [Omeka S](https://omeka.org/s/), then point Silene at it.

## How it works

Everything happens in your browser, one question per screen, in English or French. Your answers are kept: you can stop and come back another day.

1. **Where is your catalogue?** Give a web address, a file or a folder. Silene recognises the software and finds how to read it. When the institution has to open something first, Silene says what to click, software by software, or writes the request to send.
2. **Which information to publish?** Each piece is shown with examples from your own records. What is not ticked stays with you.
3. **May everything be seen?** If nothing says which records are reserved for your staff, Silene asks. It never answers for you.
4. **Who can see it?** This computer only, or your institution's network. A server is needed for the Internet.
5. **The preview.** Your records, before and after. Nothing is public until you click **Publish**.

Silene then reads the catalogue again by itself, every six hours unless you choose otherwise. A record that was changed, hidden or deleted in your software changes or disappears here too. You can also hide a record at once from Silene, close the catalogue with one button, and put a backup back.

The [guide](docs/en/guide/README.md) takes each trade step by step: [library](docs/en/guide/library.md), [archives](docs/en/guide/archives.md), [museum](docs/en/guide/museum.md), [photographs](docs/en/guide/photographs.md).

## What it reads

| Source | What Silene knows |
|---|---|
| **Library software** | Koha, PMB |
| **Archives** | AtoM, ArchivesSpace |
| **Museums and collections** | CollectiveAccess, CollectionSpace, Omeka S, Omeka Classic; many others through their exports, [see below](#museum-software) |
| **Photo libraries** | ResourceSpace, Phraseanet, Piwigo |
| **Repositories** | DSpace |
| **Search engines** | Elasticsearch, OpenSearch, Solr |
| **Protocols** | OAI-PMH, SRU |
| **Files** | LIDO, the French museums' export to Joconde, MARC and MARCXML, EAD, Dublin Core, MODS, CSV, Excel, OpenDocument, JSON, XML |
| **Photographs** | a folder of pictures, with the captions, credits and dates written inside them |

The software named in this table is **certified**: a program installs the real thing on GitHub's machines, fills it, and checks that Silene reads what is public and nothing else. The exact versions, and what each test proves, are in the [certified list](docs/certification.md) (in French). For other software, the [software guide](docs/en/guide/software.md) says how to open an interface or export a file. When a program drops its exports in a folder, Silene reads them again by itself.

Several sources can feed one catalogue: a museum's objects, its library and its photographs then answer the same request.

### Museum software

Most commercial museum software opens no interface to the public by itself. Silene reads it through the files it exports, or through an access that the vendor opens; the assistant gives the steps and writes the letter. None of the software below is certified: Silene has not been tried on it from end to end.

| How it gets in | Software |
|---|---|
| **The export to Joconde**, validated by the French ministry of culture | Actimuseo, Flora musées, Micromusée, Modus Museum, S-Museum (SKINsoft), Supremia, Webmuseo |
| **An export in LIDO, or OAI-PMH** opened by the vendor | Armadillo muse, Axiell Collections, EMu, GColl and Navigart (Videomuseum), MuseumPlus, TMS and eMuseum |
| **Its public interface** | museum-digital |

Silene knows the fields of the export to Joconde, so there is no column to explain. Exports that only hold what has changed complete the earlier ones left in the same folder.

## What it publishes

- **A JSON API**, described in OpenAPI: search, filters, records, suggestions.
- **OAI-PMH** for portals, in Dublin Core, LIDO and EAD.
- **LIDO** for museum objects and pictures, **EAD** for archives.
- **CIDOC CRM** as linked data (JSON-LD, Turtle, N-Triples), and **Linked Art**.
- **IIIF** manifests for pictures.
- **CSV**, for any search or for the whole catalogue.
- **A page for each record**, person, place and term, at a lasting address that portals can link to.
- **A search page** for visitors, if you turn it on.

Names, places and terms can be linked to shared authorities: Getty AAT and ULAN, IdRef, VIAF, GND, Wikidata, GeoNames. Silene suggests, a person decides each link, and the words sent to a site are shown before they leave.

## What never leaves

One rule holds for the page, the API and every export: a record goes through your choices before it is stored, and what they hold back is not kept in the catalogue.

- Insurance values, prices, storage locations, loan conditions, personal contact details and information about readers are never published, whatever is ticked.
- Photographs, exact places and names of former owners are published only if you ask for them, each separately.
- When a source starts saying something new about who may see a record, Silene stops reading it and asks.
- Silene sends no statistics. It contacts the catalogue you gave it, and other sites only with your agreement.

If you gave a file, that file stays whole in Silene's private folder, on your own machine. Before publishing pictures, or records that name people, read [Do you have the right to publish?](docs/en/guide/rights.md) Security is described in [SECURITY.md](SECURITY.md), which also says how to report a flaw.

## Try it today

As long as no version is released, Silene has to be built. You need [Rust](https://rustup.rs) and a C compiler; `rustup` picks the right version by itself.

```bash
git clone https://github.com/maribakulj/silene-r.git
```

```bash
cd silene-r
```

```bash
cargo run --release -p silene
```

The first build takes several minutes. Silene then opens in your browser, on this computer only.

To look at a finished catalogue without giving your own, start the demonstration and open <http://127.0.0.1:7453>:

```bash
cargo run -p silene-server --example demo
```

Once versions are released, installing will be a matter of opening a file: `.exe` on Windows, `.dmg` on a Mac, `.deb`, `.rpm` or AppImage on Linux. [Installing Silene](docs/en/install.md) explains each one, the warning the system shows, updating, backing up and removing.

## On a server

On a Linux machine that is always on, with the package installed, a name that leads to it and ports 80 and 443 open, one command puts the catalogue online:

```bash
sudo silene online catalogue.your-museum.org
```

Silene checks the name and the ports, gets the HTTPS certificate, renews it, and prints an address to continue in the browser. A catalogue prepared on an ordinary computer can be taken up there from one file. If something is missing, Silene says what, and writes the letter to the IT department. [Putting a server online](docs/en/going-online.md) covers the rest: an existing web server, your institution's own certificate, backups.

Nothing has to be configured. For those who want to, every setting is in the [commented settings file](packaging/config.example.toml), and also exists as an environment variable. `silene --help` lists the commands. There is a [container file](packaging/Containerfile) and a separate address for monitoring (`/metrics`).

## The API

It answers at the address of the catalogue, without a key unless you ask for one. The interactive description is at `/v1/docs`, the OpenAPI document at `/v1/openapi.json`. With the demonstration running:

```bash
curl "http://127.0.0.1:7453/v1/search?q=phare&has_image=true"
```

```bash
curl "http://127.0.0.1:7453/v1/export/csv?q=phare"
```

```bash
curl "http://127.0.0.1:7453/oai?verb=ListRecords&metadataPrefix=lido"
```

| Address | What it gives |
|---|---|
| `/v1/search`, `/v1/facets`, `/v1/suggest` | search, count values, complete what is being typed |
| `/v1/records/{id}` | a record; add `.lido.xml`, `.ead.xml`, `.dc.xml`, `.jsonld`, `.ttl` or `.nt` for another form, when the record has it (EAD is for a whole fonds) |
| `/v1/entities/{id}` | a person, a place or a term, and the records that cite it |
| `/records/{id}` | the public page, or Linked Art when `application/ld+json` is asked |
| `/records/{id}/manifest` | the IIIF manifest of its pictures |
| `/v1/export/{format}` | everything in one file: `jsonl`, `csv`, `lido.xml` or `nt` |
| `/oai` | OAI-PMH |

## What Silene does not do

- **It does not read just any catalogue from its address.** Out of 189 real ones, 18 could be read without doing anything. Most of the time, the institution first opens an interface or exports a file.
- **It does not get around protections against robots.** The institution has to let it in.
- **It has no reader accounts, loans or reservations**, and corrects nothing: a mistake is corrected in your software.
- **The columns of a spreadsheet it has never seen are matched correctly 83 % of the time.** That is why each one is shown with its values before publishing.
- **Not proven yet:** no use by a real institution, no independent security audit, no test with a screen reader, nothing beyond 250,000 records, no certificate from the real Let's Encrypt.

The full list is in [limites.md](docs/limites.md), and the measurements are in the [test reports](docs/essais/) (both in French).

## Developing

```bash
cargo test --workspace
```

The tests run offline. The code is split so that nothing reaches the public without going through the publishing rules:

| Part | Role |
|---|---|
| [`silene-model`](crates/silene-model) | what is known about a described thing |
| [`silene-formats`](crates/silene-formats) | reads and writes the formats; no network, no disk |
| [`silene-sources`](crates/silene-sources) | finds, reads and follows the software and the authorities |
| [`silene-policy`](crates/silene-policy) | the only door between a source and the public |
| [`silene-store`](crates/silene-store) | the copy of what is published, and the search (SQLite) |
| [`silene-server`](crates/silene-server) | the API, the outputs, the public pages and the assistant |
| [`silene`](crates/silene) | the program: installation, icon, service, updates, HTTPS |

The project's documents are in French: [conventions](docs/dev/conventions.md), [plan](docs/plan.md), [progress and decisions](docs/avancement.md), [releasing](docs/dev/publier.md). Changes are listed in [CHANGELOG.md](CHANGELOG.md).

## Licence

[Apache 2.0](LICENSE). Data and tables from others are listed in [NOTICE](NOTICE), the libraries and their licences in [licences.txt](crates/silene/licences.txt).

---

# Silene en français

*[In English above](#silene)*

**Une API publique et sûre pour les collections des petits établissements patrimoniaux : bibliothèques, archives, musées et photothèques.**

Les petits établissements ont des données : un catalogue, une base de collections, un tableur, des dossiers d'images. Ils ont rarement une équipe informatique. Silene leur permet de publier ces données sous une forme propre, stable et protégée, sans embaucher de développeur et sans changer le logiciel qu'ils utilisent déjà.

Il se place entre ce logiciel et l'extérieur. Il lit votre catalogue, vous montre ce que le public verrait, et ne publie que ce que vous approuvez : une API pour les sites et les applications, et les formats que les portails moissonnent. Il n'écrit jamais dans votre logiciel.

C'est un seul programme, sans rien d'autre à installer : ni base de données, ni serveur web, ni compte à ouvrir. Il fonctionne sous Windows, macOS et Linux, sur un ordinateur ordinaire pour préparer le catalogue, et sur un serveur Linux pour l'ouvrir à tous.

![Silene montre une notice telle qu'elle est dans le catalogue et, à côté, ce que le public verra, avec un bouton Publier](docs/guide/images/preview.png)

> **Où en est le projet.** Silene est complet mais pas encore publié : il n'y a pas de version à télécharger, les installateurs ne sont signés ni par Apple ni par Microsoft, et aucun établissement ne s'en est encore servi. Voir [ce qui n'est pas prouvé](#ce-que-silene-ne-fait-pas) et [comment l'essayer aujourd'hui](#lessayer-aujourdhui).

**Dans cette partie :** [À qui il s'adresse](#à-qui-il-sadresse) · [Comment ça marche](#comment-ça-marche) · [Ce qu'il lit](#ce-quil-lit) · [Ce qu'il publie](#ce-quil-publie) · [Ce qui ne sort jamais](#ce-qui-ne-sort-jamais) · [L'essayer aujourd'hui](#lessayer-aujourdhui) · [Sur un serveur](#sur-un-serveur) · [L'API](#lapi) · [Limites](#ce-que-silene-ne-fait-pas) · [Développer](#développer)

## À qui il s'adresse

- **Les petites bibliothèques, archives, musées et photothèques** qui tiennent leurs propres données et n'ont pas d'informaticien sous la main.
- **Les bibliothécaires, archivistes, documentalistes et conservateurs** qui doivent donner leurs fonds à un portail, à un partenaire ou à un site, et veulent le faire sans risque.
- **Les réseaux et les portails** qui attendent de chaque membre la même sortie fiable, quel que soit son logiciel.

Si vous savez remplir un formulaire, vous savez utiliser Silene. Il n'y a pas de code à écrire ni de langage de requête à apprendre.

**Il ne remplace rien.** Votre SIGB, votre logiciel de collections et votre site restent ce qu'ils sont : Silene est la couche de données placée en dessous. Ce n'est pas un portail de découverte de plus. Si vous n'avez pas de site où montrer vos collections, il peut ouvrir une page de recherche simple, éteinte tant que vous ne la demandez pas.

**« Mais je n'ai encore rien. »** Silene publie un catalogue, il n'aide pas à l'écrire. Si le vôtre est encore sur papier, commencez par un tableur, ou par un logiciel gratuit comme [Omeka S](https://omeka.org/s/), puis montrez-le à Silene.

## Comment ça marche

Tout se passe dans votre navigateur, une question par écran, en français ou en anglais. Vos réponses sont gardées : vous pouvez vous arrêter et reprendre un autre jour.

1. **Où est votre catalogue ?** Donnez une adresse web, un fichier ou un dossier. Silene reconnaît le logiciel et trouve comment le lire. Quand l'établissement doit d'abord ouvrir quelque chose, Silene dit où cliquer, logiciel par logiciel, ou écrit la demande à envoyer.
2. **Quelles informations publier ?** Chacune est montrée avec des exemples pris dans vos propres notices. Ce qui n'est pas coché reste chez vous.
3. **Tout peut-il être vu ?** Si rien ne dit quelles notices sont réservées à votre équipe, Silene le demande. Il ne répond jamais à votre place.
4. **Qui peut le voir ?** Cet ordinateur seulement, ou le réseau de votre établissement. Pour Internet, il faut un serveur.
5. **L'aperçu.** Vos notices, avant et après. Rien n'est public tant que vous n'avez pas cliqué sur **Publier**.

Ensuite, Silene relit le catalogue de lui-même, toutes les six heures sauf autre choix. Une notice modifiée, cachée ou supprimée dans votre logiciel change ou disparaît ici aussi. Vous pouvez aussi cacher une notice tout de suite dans Silene, fermer le catalogue d'un bouton et remettre une sauvegarde.

Le [guide](docs/guide/README.md) accompagne chaque métier pas à pas : [bibliothèque](docs/guide/bibliotheque.md), [archives](docs/guide/archives.md), [musée](docs/guide/musee.md), [photographies](docs/guide/photographies.md).

## Ce qu'il lit

| Source | Ce que Silene connaît |
|---|---|
| **Logiciels de bibliothèque** | Koha, PMB |
| **Archives** | AtoM, ArchivesSpace |
| **Musées et collections** | CollectiveAccess, CollectionSpace, Omeka S, Omeka Classic ; beaucoup d'autres par leurs exports, [voir plus bas](#logiciels-de-musées) |
| **Photothèques** | ResourceSpace, Phraseanet, Piwigo |
| **Entrepôts de documents** | DSpace |
| **Moteurs de recherche** | Elasticsearch, OpenSearch, Solr |
| **Protocoles** | OAI-PMH, SRU |
| **Fichiers** | LIDO, export des musées de France vers Joconde, MARC et MARCXML, EAD, Dublin Core, MODS, CSV, Excel, OpenDocument, JSON, XML |
| **Photographies** | un dossier d'images, avec les légendes, crédits et dates écrits dedans |

Les logiciels nommés dans ce tableau sont **certifiés** : un programme installe le vrai logiciel sur les machines de GitHub, le remplit, et vérifie que Silene lit ce qui est public et rien d'autre. Les versions exactes, et ce que chaque essai prouve, sont dans la [liste des logiciels certifiés](docs/certification.md). Pour les autres, le [guide des logiciels](docs/guide/logiciels.md) dit comment ouvrir une interface ou exporter un fichier. Quand un logiciel dépose ses exports dans un dossier, Silene les relit de lui-même.

Plusieurs sources peuvent nourrir un même catalogue : les objets d'un musée, sa bibliothèque et ses photographies répondent alors à la même demande.

### Logiciels de musées

La plupart des logiciels commerciaux de musées n'ouvrent pas d'interface au public d'eux-mêmes. Silene les lit par les fichiers qu'ils exportent, ou par un accès que l'éditeur ouvre ; l'assistant donne les étapes et écrit la lettre. Aucun des logiciels ci-dessous n'est certifié : Silene n'a été essayé sur aucun d'eux de bout en bout.

| Par où il entre | Logiciels |
|---|---|
| **L'export vers Joconde**, validé par le ministère de la Culture | Actimuseo, Flora musées, Micromusée, Modus Museum, S-Museum (SKINsoft), Supremia, Webmuseo |
| **Un export LIDO, ou OAI-PMH** ouvert par l'éditeur | Armadillo muse, Axiell Collections, EMu, GColl et Navigart (Videomuseum), MuseumPlus, TMS et eMuseum |
| **Son interface publique** | museum-digital |

Silene connaît les champs de l'export vers Joconde : il n'y a aucune colonne à expliquer. Les exports qui ne contiennent que les changements complètent les précédents, laissés dans le même dossier.

## Ce qu'il publie

- **Une API JSON**, décrite en OpenAPI : recherche, filtres, notices, suggestions.
- **OAI-PMH** pour les portails, en Dublin Core, LIDO et EAD.
- **LIDO** pour les objets de musée et les images, **EAD** pour les archives.
- **CIDOC CRM** en données liées (JSON-LD, Turtle, N-Triples), et **Linked Art**.
- Des manifestes **IIIF** pour les images.
- **CSV**, pour toute recherche ou pour le catalogue entier.
- **Une page pour chaque notice**, personne, lieu et terme, à une adresse durable où les portails peuvent renvoyer.
- **Une page de recherche** pour les visiteurs, si vous l'ouvrez.

Les noms, les lieux et les termes peuvent être reliés à des référentiels communs : AAT et ULAN du Getty, IdRef, VIAF, GND, Wikidata, GeoNames. Silene propose, une personne décide de chaque lien, et les mots envoyés à un site sont montrés avant de partir.

## Ce qui ne sort jamais

Une même règle vaut pour la page, l'API et tous les exports : une notice passe par vos choix avant d'être enregistrée, et ce qu'ils retiennent n'est pas gardé dans le catalogue.

- Les valeurs d'assurance, les prix, les emplacements en réserve, les conditions de prêt, les coordonnées de personnes et les informations sur les lecteurs ne sont jamais publiés, quoi que l'on coche.
- Les photographies, les lieux exacts et les noms des anciens propriétaires ne sont publiés que si vous le demandez, chacun à part.
- Quand une source se met à dire quelque chose de nouveau sur qui peut voir une notice, Silene arrête de la lire et vous le demande.
- Silene n'envoie aucune statistique. Il contacte le catalogue que vous lui avez donné, et d'autres sites seulement avec votre accord.

Si vous avez donné un fichier, il reste entier dans le dossier privé de Silene, sur votre propre machine. Avant de publier des images, ou des notices qui nomment des personnes, lisez [Avez-vous le droit de publier ?](docs/guide/droits.md) La sécurité est décrite dans [SECURITY.md](SECURITY.md), qui dit aussi comment signaler une faille.

## L'essayer aujourd'hui

Tant qu'aucune version n'est publiée, il faut construire Silene. Il faut [Rust](https://rustup.rs) et un compilateur C ; `rustup` prend de lui-même la bonne version.

```bash
git clone https://github.com/maribakulj/silene-r.git
```

```bash
cd silene-r
```

```bash
cargo run --release -p silene
```

La première construction prend plusieurs minutes. Silene s'ouvre ensuite dans votre navigateur, pour cet ordinateur seulement.

Pour voir un catalogue terminé sans donner le vôtre, lancez la démonstration et ouvrez <http://127.0.0.1:7453> :

```bash
cargo run -p silene-server --example demo
```

Quand des versions seront publiées, il suffira d'ouvrir un fichier : `.exe` sous Windows, `.dmg` sur Mac, `.deb`, `.rpm` ou AppImage sous Linux. [Installer Silene](docs/installer.md) explique chacun d'eux, l'avertissement que le système affiche, la mise à jour, la sauvegarde et le retrait.

## Sur un serveur

Sur une machine Linux toujours allumée, avec le paquet installé, un nom qui mène à elle et les ports 80 et 443 ouverts, une commande met le catalogue en ligne :

```bash
sudo silene online catalogue.votre-musee.fr
```

Silene vérifie le nom et les ports, obtient le certificat HTTPS, le renouvelle, et donne une adresse pour continuer dans le navigateur. Un catalogue préparé sur un ordinateur ordinaire s'y reprend à partir d'un seul fichier. S'il manque quelque chose, Silene dit quoi, et écrit la lettre au service informatique. [Mettre un serveur en ligne](docs/mettre-en-ligne.md) dit le reste : serveur web existant, certificat de l'établissement, sauvegardes.

Rien n'est à configurer. Pour qui le veut, chaque réglage est dans le [fichier de réglages commenté](packaging/config.example.toml), et existe aussi comme variable d'environnement. `silene --help` donne les commandes. Il y a un [fichier de conteneur](packaging/Containerfile) et une adresse à part pour la surveillance (`/metrics`).

## L'API

Elle répond à l'adresse du catalogue, sans clé sauf si vous en demandez une. Sa description interactive est à `/v1/docs`, le document OpenAPI à `/v1/openapi.json`. Pendant que la démonstration tourne :

```bash
curl "http://127.0.0.1:7453/v1/search?q=phare&has_image=true"
```

```bash
curl "http://127.0.0.1:7453/v1/export/csv?q=phare"
```

```bash
curl "http://127.0.0.1:7453/oai?verb=ListRecords&metadataPrefix=lido"
```

| Adresse | Ce qu'elle donne |
|---|---|
| `/v1/search`, `/v1/facets`, `/v1/suggest` | chercher, compter les valeurs, compléter ce que l'on tape |
| `/v1/records/{id}` | une notice ; ajoutez `.lido.xml`, `.ead.xml`, `.dc.xml`, `.jsonld`, `.ttl` ou `.nt` pour une autre forme, quand la notice l'a (l'EAD vaut pour un fonds entier) |
| `/v1/entities/{id}` | une personne, un lieu ou un terme, et les notices qui le citent |
| `/records/{id}` | la page publique, ou Linked Art si l'on demande `application/ld+json` |
| `/records/{id}/manifest` | le manifeste IIIF de ses images |
| `/v1/export/{format}` | tout dans un fichier : `jsonl`, `csv`, `lido.xml` ou `nt` |
| `/oai` | OAI-PMH |

## Ce que Silene ne fait pas

- **Il ne lit pas n'importe quel catalogue par sa seule adresse.** Sur 189 catalogues réels, 18 se lisaient sans rien faire. Le plus souvent, l'établissement ouvre d'abord une interface ou exporte un fichier.
- **Il ne contourne aucune protection contre les robots.** L'établissement doit le laisser entrer.
- **Il n'a ni comptes de lecteurs, ni prêts, ni réservations**, et ne corrige rien : une erreur se corrige dans votre logiciel.
- **Les colonnes d'un tableau qu'il n'a jamais vu sont bien reconnues dans 83 % des cas.** C'est pourquoi chacune est montrée avec ses valeurs avant la publication.
- **Pas encore prouvé :** aucun usage par un vrai établissement, aucun audit de sécurité indépendant, aucun essai avec un lecteur d'écran, rien au-delà de 250 000 notices, aucun certificat du vrai Let's Encrypt.

La liste complète est dans [limites.md](docs/limites.md), et les mesures dans les [rapports d'essai](docs/essais/).

## Développer

```bash
cargo test --workspace
```

Les tests marchent hors ligne. Le code est découpé pour que rien n'arrive au public sans passer par les règles de publication :

| Partie | Rôle |
|---|---|
| [`silene-model`](crates/silene-model) | ce que l'on sait d'une chose décrite |
| [`silene-formats`](crates/silene-formats) | lit et écrit les formats ; ni réseau, ni disque |
| [`silene-sources`](crates/silene-sources) | trouve, lit et suit les logiciels et les référentiels |
| [`silene-policy`](crates/silene-policy) | la seule porte entre une source et le public |
| [`silene-store`](crates/silene-store) | la copie de ce qui est publié, et la recherche (SQLite) |
| [`silene-server`](crates/silene-server) | l'API, les sorties, les pages publiques et l'assistant |
| [`silene`](crates/silene) | le programme : installation, icône, service, mises à jour, HTTPS |

Les documents du projet : [conventions](docs/dev/conventions.md), [plan](docs/plan.md), [avancement et décisions](docs/avancement.md), [publier une version](docs/dev/publier.md). Les changements sont dans [CHANGELOG.md](CHANGELOG.md).

## Licence

[Apache 2.0](LICENSE). Les données et tables de tiers sont listées dans [NOTICE](NOTICE), les bibliothèques et leurs licences dans [licences.txt](crates/silene/licences.txt).
