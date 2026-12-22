# Fixtures

`recorded/` holds answers of real servers, asked on 2026-12-22 by Silene
itself:

- `dnb-oai-identify.xml`, `dnb-oai-formats.xml`, `dnb-oai-marc21.xml`:
  Deutsche Nationalbibliothek, `https://services.dnb.de/oai/repository`.
  Metadata CC0 1.0. The list is cut to two records of fifty, and its
  resumption token replaced.
- `bnf-sru-unimarc.xml`: Bibliothèque nationale de France,
  `https://catalogue.bnf.fr/api/SRU`, two records. Licence Ouverte / Open
  Licence 2.0 (Etalab).
- `nubis-omeka-s-items.json`: NuBIS, Bibliothèque interuniversitaire de la
  Sorbonne, `https://nubis.univ-paris1.fr/api/items`, two items, indented.
  Licence Ouverte / Open Licence 2.0 (Etalab).
- `pmb-8.1.1.8-notice.xml`: what PMB 8.1.1.8 itself answers for a record of
  ours, installed by `tools/qualification/pmb.sh`.

`authorities/` has its own README.md.

The tests also replay the LIDO of museum-digital kept by `silene-formats`.

`zeros.gz` is made up: 95 MiB of zeros, compressed.

Every other answer in the tests is constructed: its shape is that of the
software, its values are ours.
