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

876 columns of 38 real tables and 12 constructed ones, with the meaning a
person gives each (several when more than one is right, `none` when no target
fits) and a few of its values. The labels are ours, by one person; those of B, C
and D were written before the program was run on them.

| Set | Columns | What it is | First reading | Now |
| --- | --- | --- | --- | --- |
| A | 140 real | The tables the dictionary was written from | not held out | 95 % right, none wrong as sure |
| B | 362 real | Held out | 82 % right, 2 wrong as sure | 95 %, none |
| C | 179 constructed | Column names after the usual exports of TMS, MuseumPlus, Micromusée, PMB, Koha, Piwigo, Darwin Core, Domus, SIRBeC, Adlib, FileMaker and an archive, with the sensitive columns no public export shows; values invented | 92 %, 3 wrong as sure | all |
| D | 195 real | Held out from the dictionary as corrected with B and C | 79 %, 8 wrong as sure | 92 %, 1 wrong as sure |

"Right" counts proposals to confirm and columns rightly left alone. Expect the
first reading of D on a table never seen. The first readings had the values of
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

Nothing else is real: records written inside the tests are invented.
