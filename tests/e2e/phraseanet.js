// A photo library that asks for a key, seen from outside. Invented.
"use strict";
const http = require("node:http");

const KEY = "CANARI-cle";
const captions = [
  ["Le tisserand", "Lise Tanguy"],
  ["La criée au matin", "Hugo Ferrand"],
];

const results = () =>
  captions.map(([title, author], n) => ({
    databox_id: 1,
    record_id: n + 1,
    caption: [
      { name: "Title", value: title },
      { name: "Author", value: author },
    ],
  }));

exports.KEY = KEY;
exports.start = () =>
  new Promise((resolve) => {
    const server = http.createServer((request, response) => {
      const url = new URL(request.url, "http://here");
      if (!url.pathname.startsWith("/api/")) {
        response.setHeader("content-type", "text/html");
        return response.end("<!DOCTYPE html><title>Phraseanet</title><body class='phraseanet'></body>");
      }
      response.setHeader("content-type", "application/json");
      if (request.headers.authorization !== `OAuth ${KEY}`) response.statusCode = 401;
      const from = Number(url.searchParams.get("offset_start") || 0);
      const rows = from ? [] : results();
      const body = { offset_start: from, per_page: 100, total_results: captions.length, results: rows };
      response.end(JSON.stringify(response.statusCode === 401 ? {} : { meta: { http_code: 200 }, response: body }));
    });
    server.listen(0, "127.0.0.1", () =>
      resolve({ address: `http://127.0.0.1:${server.address().port}/`, stop: () => server.close() }),
    );
  });
