# Des personnes qui publient leur catalogue

Dans un vrai navigateur (Chromium), cinq personnes sans connaissance
informatique partent de la première page et vont jusqu'à la page publique :

| Scénario | Ce que la personne a en main |
|---|---|
| `csv` | un tableau d'objets de musée, enregistré par un vieux tableur (Windows-1252, points-virgules) |
| `xlsx` | un classeur Excel anglais, avec une colonne « Web » qui dit ce qui est public |
| `ead` | l'inventaire d'un fonds d'archives |
| `photos` | un dossier de photographies légendées |
| `koha` | l'adresse du catalogue d'une bibliothèque (faux Koha, `koha.js`) |

`corners` parcourt les écrans que l'on voit rarement : un logiciel fermé, une clé
refusée puis acceptée, le navigateur fermé en cours de route, le retrait d'un
catalogue, les réglages avancés ; en sombre à 320 px, puis sur un ordinateur.

`later` joue les mois qui suivent, sur un faux CollectiveAccess
(`collective.js`) : un mot de l'établissement que personne n'a expliqué, une source
qui ne répond plus depuis 3 puis 40 jours (la date de la dernière lecture est
reculée dans la base, avec `python3`), le retour à d'anciens réglages.

`changes` donne des fichiers qui ne ressemblent plus au premier : une colonne
nouvelle qui dit peut-être qui peut voir une notice, une réponse nouvelle dans une
telle colonne, sa disparition, des numéros changés sous des notices cachées, un
catalogue qui déménage.

`online` choisit d'abord un dossier du serveur, puis transporte un catalogue vers un serveur, puis le met en ligne avec un
certificat donné. Cette seconde moitié demande que le nom `catalogue.example.org`
mène à cet ordinateur (`127.0.0.1 catalogue.example.org` dans `/etc/hosts`) ;
sinon elle est sautée, et le dit.

    cargo build -p silene
    npm ci && npx playwright install chromium
    node run.js                 # chaque scénario deux fois
    node run.js --all           # en français et en anglais, avec et sans script, au téléphone et à l'écran
    node run.js csv corners     # au choix
    node run.js --guide         # refait les images de docs/guide et docs/en/guide

À chaque écran : capture dans `out/`, aucun débordement en largeur, aucun mot de
métier d'informaticien, accessibilité (axe-core, WCAG 2.2 AA). À la fin : la page
publique montre les notices ; ce qui est retenu (`CANARI`) n'est ni dans les
adresses publiques, ni dans le journal, ni dans la base ; la fermeture et le
retrait d'un champ prennent effet au premier clic ; le fichier du mois suivant se
remplace en un geste ; une notice cachée à la main (`csv`) quitte le public au clic,
n'y revient pas avec ce fichier, et y revient quand la personne le demande. `out/figures.json` compte les clics, les mots et les secondes
(le temps des captures et des contrôles est retranché).

`make-fixtures.py` refait les fichiers de `fixtures/` ; tout y est inventé.
`SILENE_PROGRAM` désigne un autre programme que `target/debug/silene`,
`SILENE_E2E_OUT` un autre dossier de captures.

Avec l'écran de l'ordinateur en face, sans navigateur piloté, l'essai des paquets
est dans `packaging/test/`.
