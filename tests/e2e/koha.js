// A Koha as a small library has one, seen from outside: its public page and
// its OAI-PMH server. The records are invented.
"use strict";
const http = require("node:http");

const VERSION = "25.1105000";
const AUTHORS = ["Tanguy, Lise", "Ferrand, Hugo", "Aubert, Marie", "Costa, Inès"];
const SUBJECTS = ["Jardins", "Navigation", "Cuisine", "Histoire locale"];

const field = (tag, codes, one = " ", two = " ") =>
  `<marc:datafield tag="${tag}" ind1="${one}" ind2="${two}">${Object.entries(codes)
    .map(([code, text]) => `<marc:subfield code="${code}">${text}</marc:subfield>`)
    .join("")}</marc:datafield>`;

function record(n) {
  const year = 1950 + n;
  return `<marc:record xmlns:marc="http://www.loc.gov/MARC21/slim">
<marc:leader>00500nam a2200145 a 4500</marc:leader>
<marc:controlfield tag="001">${n}</marc:controlfield>
<marc:controlfield tag="008">950101s${year}    fr            000 0 fre d</marc:controlfield>
${field("100", { a: AUTHORS[n % 4] }, "1")}
${field("245", { a: `${SUBJECTS[n % 4]} du littoral, volume ${n}` }, "1", "0")}
${field("260", { a: "Brest :", b: "Éditions du Phare,", c: `${year}.` })}
${field("300", { a: `${100 + n} p.` })}
${field("650", { a: SUBJECTS[n % 4] }, " ", "4")}
${field("952", { a: "MAIN", o: `${n} TAN`, x: `CANARI note interne ${n}`, g: `${n}99.00 CANARI`, p: `CANARI-CB-${n}` })}
</marc:record>`;
}

const COUNT = 60;
const PAGE = 25;
const STAMP = "2026-11-02T10:00:00Z";

function answer(query, address) {
  const wrap = (body) => `<?xml version="1.0" encoding="UTF-8"?>
<OAI-PMH xmlns="http://www.openarchives.org/OAI/2.0/"><responseDate>2026-12-22T08:00:00Z</responseDate>
<request>${address}</request>${body}</OAI-PMH>`;
  const error = (code) => wrap(`<error code="${code}">${code}</error>`);
  const item = (n) => `<record><header><identifier>KOHA:${n}</identifier><datestamp>${STAMP}</datestamp></header><metadata>${record(n)}</metadata></record>`;
  switch (query.get("verb")) {
    case "Identify":
      return wrap(`<Identify><repositoryName>Médiathèque de Port-Aubert</repositoryName><baseURL>${address}</baseURL>
<protocolVersion>2.0</protocolVersion><adminEmail>oai@example.org</adminEmail><earliestDatestamp>2020-01-01T00:00:00Z</earliestDatestamp>
<deletedRecord>persistent</deletedRecord><granularity>YYYY-MM-DDThh:mm:ssZ</granularity></Identify>`);
    case "ListMetadataFormats":
      return wrap(`<ListMetadataFormats>${[
        ["marcxml", "http://www.loc.gov/standards/marcxml/schema/MARC21slim.xsd", "http://www.loc.gov/MARC21/slim"],
        ["marc21", "http://www.loc.gov/standards/marcxml/schema/MARC21slim.xsd", "http://www.loc.gov/MARC21/slim"],
      ].map(([prefix, schema, space]) => `<metadataFormat><metadataPrefix>${prefix}</metadataPrefix><schema>${schema}</schema><metadataNamespace>${space}</metadataNamespace></metadataFormat>`).join("")}</ListMetadataFormats>`);
    case "ListSets":
      return error("noSetHierarchy");
    case "ListRecords": {
      if (query.get("from") > STAMP) return error("noRecordsMatch");
      const from = Number((query.get("resumptionToken") || "/0").split("/").pop());
      const items = [];
      for (let n = from + 1; n <= Math.min(from + PAGE, COUNT); n++) items.push(item(n));
      const more = from + PAGE < COUNT ? `marcxml/${from + PAGE}` : "";
      return wrap(`<ListRecords>${items.join("")}<resumptionToken completeListSize="${COUNT}" cursor="${from}">${more}</resumptionToken></ListRecords>`);
    }
    default:
      return error("badVerb");
  }
}

const home = `<!DOCTYPE html><html lang="fr"><head><title>Catalogue › Médiathèque de Port-Aubert</title>
<meta name="generator" content="Koha 25.11.05.000">
<link rel="stylesheet" href="/opac-tmpl/bootstrap/css/opac_${VERSION}.css"><script src="/opac-tmpl/bootstrap/js/global_${VERSION}.js"></script></head>
<body><form action="/cgi-bin/koha/opac-search.pl"></form></body></html>`;

/** Resolves to the address of the catalogue; `closed` when its librarians have
 * not switched on what Silene reads. */
exports.start = ({ closed = false } = {}) =>
  new Promise((resolve) => {
    const server = http.createServer((request, response) => {
      const url = new URL(request.url, `http://${request.headers.host}`);
      if (url.pathname === "/cgi-bin/koha/oai.pl" && !closed) {
        response.setHeader("content-type", "text/xml; charset=UTF-8");
        return response.end(answer(url.searchParams, url.origin + url.pathname));
      }
      const known = ["/", "/cgi-bin/koha/opac-main.pl", "/cgi-bin/koha/opac-detail.pl"];
      response.statusCode = known.includes(url.pathname) ? 200 : 404;
      response.setHeader("content-type", "text/html; charset=UTF-8");
      response.end(response.statusCode === 200 ? home : "");
    });
    server.listen(0, "127.0.0.1", () =>
      resolve({ address: `http://127.0.0.1:${server.address().port}/`, stop: () => server.close() }),
    );
  });
