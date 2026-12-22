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

Nothing else is real: records written inside the tests are invented.
