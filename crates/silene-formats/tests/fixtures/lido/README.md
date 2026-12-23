# LIDO fixtures

Real records, as their servers gave them. The metadata of each is CC0 1.0
(its own `recordRights`).

- `staedel-oai-lido-sample.xml`, `staedel-oai-lido-graphics.xml`: Städel
  Museum, Frankfurt am Main, from `https://sammlung.staedelmuseum.de/api/oai`
  (`metadataPrefix=lido`, sets `scope:major` and `scope:graphics`), harvested
  on 2026-10-28 and cut to five and six records.
- `museum-digital-hessen-lido.xml`, `museum-digital-westfalen-lido.xml`:
  records served by museum-digital, from `https://hessen.museum-digital.de/oai`
  and `https://westfalen.museum-digital.de/oai` (`metadataPrefix=lido`),
  harvested on 2026-10-29.

Five records of the Yale Center for British Art complete them in an ignored
test: its terms of use keep them out of this repository. `SILENE_YCBA_LIDO`
gives the path of a copy.

LIDO examples written inside the tests are made up.
