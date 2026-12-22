# Test data

| File | What it is | Source and licence |
| --- | --- | --- |
| `marc/loc-books.mrc` | Five MARC 21 records in ISO 2709, UTF-8, byte for byte | Library of Congress, MDSConnect "Books All 2016", part 1, <https://www.loc.gov/cds/products/MDSConnect.php>; work of the United States government, public domain |
| `marc/loc-collection.xml` | Two MARCXML records | Library of Congress, <https://www.loc.gov/standards/marcxml/xml/collection.xml>; public domain |
| `marc/bnf-unimarc.xml` | Nine UNIMARC records, put in one collection | Bibliothèque nationale de France, general catalogue, SRU, fetched 2026-12-22, <https://catalogue.bnf.fr/api/SRU>; Licence Ouverte / Open Licence (Etalab) |
| `marc/koha-*.xml` | Answers of a real Koha 25.11.11 that holds an invented data set (`silene-synthetic-v1`, CC0) | Silene's earlier version, `tests/fixtures/koha-25.11.11`; Apache-2.0 |
| `dc/atom-list.xml`, `ead/atom.xml` | Answers of a real AtoM 2.10.2 that holds the same invented data set | Silene's earlier version, `tests/fixtures/atom-2.10.2`; Apache-2.0 |
| `dc/loc-mods.xml` | One MODS 3 record | Library of Congress, <https://www.loc.gov/standards/mods/v3/mods99042030_linkedDataAdded.xml>; public domain |
| `ead/rac-FA030.xml` | A whole finding aid, EAD 2002, exported by ArchivesSpace | Rockefeller Archive Center, <https://github.com/RockefellerArchiveCenter/data>; CC0 1.0 |
| `ead/ead3-C1571.xml`, `ead/ead3-mc00022.xml` | Two finding aids in EAD3 (the second from North Carolina State University) | Samples of the EAD3 schema, Society of American Archivists, <https://github.com/SAA-SDT/EAD3>; CC0 1.0 |
| `table/inventaire.{ods,xls,xlsx,csv}` | Twelve objects of the musée des Augustins, laid out as a workbook with a title and a first sheet of notes, and saved by LibreOffice | Inventory of the musée des Augustins, <https://data.toulouse-metropole.fr>; Licence Ouverte 2.0 |

## `table/columns.tsv`

2415 columns of 118 real tables and 12 constructed ones, with the meaning a
person gives each (several when more than one is right, `none` when no target
fits) and a few of its values. The labels are ours, by one person; those of B to F
were written before the program was run on them.

| Set | Columns | What it is | First reading | Now |
| --- | --- | --- | --- | --- |
| A | 140 real | The tables the dictionary was written from | not held out | 95 % right, none wrong as sure |
| B | 362 real | Held out | 82 % right, 2 wrong as sure | 96 %, none |
| C | 179 constructed | Column names after the usual exports of TMS, MuseumPlus, Micromusée, PMB, Koha, Piwigo, Darwin Core, Domus, SIRBeC, Adlib, FileMaker and an archive, with the sensitive columns no public export shows; values invented | 92 %, 3 wrong as sure | all |
| D | 195 real | Held out from the dictionary as corrected with B and C | 79 %, 8 wrong as sure | 94 %, none |

| E | 810 real, 41 tables | To learn from | 74 %, 38 wrong as sure | 88 %, 8 |
| F | 729 real, 39 tables | Kept aside until the program was corrected with E | 83 %, 15 wrong as sure | 83 %, 17 |

The first reading of F is the figure to quote. Three rules were corrected after
it; on the whole tables F then gave 84 %. "Now" is what these extracts give, and
what the test holds.

"Right" counts proposals to confirm and columns rightly left alone. Expect the
first reading of F on a table never seen. The first readings had the values of
every table; here those under a licence that asks for attribution or more keep
their column names only. At the first reading one sensitive column of B and two
of D (the names of those who wrote the notices) were proposed, to be confirmed,
as something publishable; now none is.

Real tables, fetched on 2026-12-22:

- CC0 1.0: Tate, Metropolitan Museum of Art, Museum of Modern Art, National
  Gallery of Art, Cleveland Museum of Art, Cooper Hewitt, ACMI (on GitHub);
  Museum Rietberg, Kamerun (data.stadt-zuerich.ch).
- Licence Ouverte (Etalab), through data.opendatasoft.com and the portals of
  the cities: musées des Augustins and Saint-Raymond, basilica Saint-Sernin
  (Toulouse), CAPC, musée Goupil, musée d'Aquitaine (Bordeaux), musée
  Albert-Kahn and posters (Hauts-de-Seine), musée d'Arts de Nantes,
  bibliothèque du Patrimoine (Clermont), archives of Orléans, Dunkerque,
  Sèvres, Noisy-le-Grand and Grand Paris Sud, inventories of Brittany and
  Occitanie.
- Column names only: UNESCO, Saint-Maur, Castellón, Castilla y León, Seattle
  Public Library, Mons, Bologna, Lombardy, Williams College Museum of Art,
  Museum Rietberg (Himmelheber, Patolu), Baugeschichtliches Archiv Zürich,
  Uster.

Sets E and F were gathered together, and split at random before the program was
run on any of them (tables of one family kept together, French, English and
others shared out alike). The labels follow this rule, written first:

1. A label is what a careful person of the institution would choose in the list,
   having read the name and the values. The first is the best.
2. Another stands beside it only if a cataloguer could defend it: the place of a
   photograph is the place shown, of capture or of creation.
3. `none` when nothing in the list fits: technical columns, codes, counts,
   regions, the life of the maker, dates of the record, of a loan or of a survey.
4. An empty column is labelled by its name.
5. Where the name and the values disagree, the values decide.
6. A meaning that must be withheld comes first.

Claude labelled them, knowing the program and its dictionary; no cataloguer has
checked the labels. Left out
before the split: tables of the same family as another, two of more than ninety
columns, one without names of columns, one under a licence that is not open.

Values are kept where the licence allows it, cut at 60 characters, and never
under a name that may tell of a person (makers, donors, owners, writers of the
notices). Fetched on 2026-12-22:

- Licence Ouverte: Médiathèque du patrimoine and other databases of the French
  Ministry of Culture (`mh-photos`, `map-architecture`, `arcade`,
  `corsica-joconde`), C2RMF, Archives nationales (`theatre-manuscripts`,
  `an-presidents`), museums of Saint-Brieuc, Orléans and the Finistère
  (`musee-breton`), archives of Marseille, Hérault, Mayenne, Drôme,
  Hauts-de-Seine, Haute-Garonne (`sacs-proces`), Côtes-d'Armor and Suresnes,
  Clermont, Givors, Académie de Nîmes, Alpes-de-Haute-Provence (`ahp-library`);
  through data.gouv.fr, data.opendatasoft.com, datasud.fr and their portals.
- CC BY 4.0: Musée national des beaux-arts du Québec, Musée d'art contemporain
  de Montréal, Musée des beaux-arts de Montréal, Québec's Ministère des
  Ressources naturelles et des Forêts, Archives de Montréal
  (donneesquebec.ca); Ville de Namur; City of Melbourne; State Library of
  Queensland; State Library of South Australia; Staatsarchiv and Museum der
  Kulturen, Basel (`basel-europe`); Junta de Castilla y León; Comune di Milano
  (`arpesani`); Regione Lazio; Istituto italiano per la storia antica
  (`rome-history-archive`, on GitHub); Gemeente Nijmegen; and on Zenodo the
  records 18310876 (`roman-wood`), 19010221 (`berenike-coins`), 1482719
  (`stone-vessels`), 17855833 (`ueken-coins`, Inventar der Fundmünzen der
  Schweiz), 4434601 (`sordelli-herbarium`), 14996172 (`dauzet-hoverflies`),
  3585758 (`ptolemy`), 10833194 (`graeff-auction`), 17247112 (`o-riada`).
- Open Government Licence: Archives of Ontario, Ontario's Ministry of Municipal
  Affairs and Housing, Nova Scotia Legislative Library, UK Ministry of Defence
  (`mod-library`).
- CC0, dl-de/zero or public domain: Walters Art Museum, New York Public Library,
  Zenodo 5007136 (`aframomum`), Staatsarchiv Basel-Stadt, Dormagen,
  Grevenbroich, Krefeld, Regione Puglia, New York City Municipal Archives, Santa
  Clara County (`scc-photos`).
- Column names only (another licence, or one not checked): Rennes, the
  specialised libraries of Paris, Archives nationales (`an-great-documents`),
  Dunkerque, Évry, Pas-de-Calais, Leeds, Newcastle, Uruguay, Colombia, Ghent,
  Amstelveen, Kiel, Schleswig-Holstein, and the National Library of Medicine
  (living persons).

Nothing else is real: records written inside the tests are invented.
