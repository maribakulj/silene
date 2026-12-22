// A museum on CollectiveAccess, with its own words for people. Invented.
"use strict";
const http = require("node:http");

const objects = [
  ["Vase aux iris", "Costa, Ana"],
  ["Pichet à anse", "Lemoine, Paul"],
  ["Plat au poisson", "Costa, Ana"],
];

const bundle = (code, ...values) => ({ code, values: values.map((value) => ({ value })) });

const row = ([name, potter], n, newWord) => ({
  id: n + 1,
  bundles: [
    bundle("ca_objects.object_id", `${n + 1}`),
    bundle("ca_objects.idno", `2026.${n + 1}`),
    bundle("ca_objects.preferred_labels.name", name),
    bundle("ca_objects.access%convertCodesToIdno=0&delimiter=|", "1"),
    bundle("ca_entities.entity_id", "5", "6"),
    bundle("ca_entities.preferred_labels.displayname", potter, "Weber, Lise"),
    bundle("ca_entities.access", "1", "1"),
    bundle("ca_objects_x_entities.entity_id", "5", "6"),
    bundle("ca_objects_x_entities.type_id", "potier", newWord && n === 0 ? "restaurateur" : "donateur"),
  ],
});

exports.start = () =>
  new Promise((resolve) => {
    const museum = { stopped: false, newWord: false };
    const server = http.createServer((request, response) => {
      response.setHeader("content-type", "application/json");
      if (museum.stopped) response.statusCode = 404;
      const rows = objects.map((o, n) => row(o, n, museum.newWord));
      const data = request.url.endsWith("/Auth") ? { login: { jwt: "jeton" } } : { search: { count: rows.length, result: rows } };
      response.end(museum.stopped ? "{}" : JSON.stringify({ ok: true, data }));
    });
    server.listen(0, "127.0.0.1", () => {
      Object.assign(museum, { address: `http://127.0.0.1:${server.address().port}/`, stop: () => server.close() });
      resolve(museum);
    });
  });

/** As the person who helps them prepared it. */
exports.configuration = (address) => `format = 1

[[source]]
[source.source]
key = "ceramiques"
name = "Céramiques"
domain = "museum"

[source.source.connection]
kind = "collectiveaccess"
address = "${address}"
credential = "ceramiques"

[source.source.policy]
revision = 1
fields = ["titles", "identifiers", "makers"]
exclusions = []
unknown_visibility_is_public = false
`;
