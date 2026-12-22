// Plays people who publish their catalogue, from the first page to the public
// one: `node run.js [scenario…] [--all]`. See README.md.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { chromium } = require("playwright");
const koha = require("./koha.js");
const silene = require("./silene.js");
const { Person } = require("./person.js");

const FIXTURES = path.join(__dirname, "fixtures");
const OUT = process.env.SILENE_E2E_OUT || path.join(__dirname, "out");
const WAIT = 60_000;

/** What each person has in hand, and what they expect to find online. */
const SCENARIOS = {
  csv: { file: "objets du musée.csv", trade: "museum", records: 24, search: "Vase", institution: "Musée de Saint-Aubert" },
  xlsx: { file: "museum objects.xlsx", trade: "museum", records: 27, search: "Teapot", institution: "Fairlie Museum" },
  ead: { file: "fonds-12Fi.xml", trade: "archive", records: 16, search: "Écoles", institution: "Archives de Saint-Aubert" },
  photos: { folder: "Photographies", trade: "photo", records: 6, search: "phare", institution: "Agence Tanguy", tick: [/^(Photographies|Photographs)/] },
  koha: { address: true, trade: "library", records: 60, search: "Navigation", institution: "Médiathèque de Port-Aubert" },
};

const T = {
  fr: { go: "Continuer", right: "C’est juste, continuer", publish: "Publier", language: "Français", see: "Voir le catalogue" },
  en: { go: "Continue", right: "That is right, continue", publish: "Publish", language: "English", see: "See the catalogue" },
};

/** Answers the question on the screen as this person would. */
async function answer(person, scenario, t) {
  const { page } = person;
  const step = new URL(page.url()).pathname.split("/").pop();
  switch (step) {
    case "language":
      return person.click(page.locator("main").getByRole("button", { name: t.language }));
    case "new":
      if (scenario.folder) return person.click(page.locator("a[href='/admin/folder']"));
      if (scenario.address) await person.type(/adresse web|web address/, scenario.at);
      else {
        person.clicks += 2; // the button of the browser, then the file
        await page.locator("#file").setInputFiles(path.join(FIXTURES, scenario.file));
      }
      await person.click(person.button(t.go));
      // The file goes first, then the page follows.
      return page.waitForURL((url) => !url.pathname.endsWith("/new"));
    case "folder":
      if (!page.url().includes("?")) return person.click(page.getByRole("link", { name: scenario.folder }));
      return person.click(page.locator("main button").first());
    case "trade":
      return person.click(page.locator(`button[value=${scenario.trade}]`));
    case "fields":
      for (const name of scenario.tick || []) await person.click(page.getByRole("checkbox", { name }).first());
      return person.click(person.button(t.go));
    case "sensitive":
    case "allowed":
      for (const box of await page.getByRole("checkbox").all()) {
        assert(!(await box.isChecked()), "nobody confirms for the person");
        await person.click(box);
      }
      return person.click(person.button(t.go));
    case "reach":
      await person.type(/nom de votre|name of your/, scenario.institution);
      return person.click(person.button(t.go));
    case "columns": {
      for (const select of await page.locator("select[required]").all()) {
        person.clicks += 2;
        await select.selectOption("visibility");
      }
      const yes = page.locator("input[name=public_value][value=yes]");
      if ((await yes.count()) && !(await yes.isChecked())) await person.click(yes);
      return person.click(person.button(t.right));
    }
    case "collections":
      return person.click(person.button(t.go));
    case "preview": {
      const text = await page.locator("main").innerText();
      assert(!text.includes("CANARI"), "what is withheld shows in the preview");
      return person.click(page.getByRole("button", { name: t.publish, exact: true }));
    }
    default: {
      const yes = page.locator("form[action$='/internal'] button");
      if (await yes.count()) return person.click(yes);
      // Waiting: the page follows by itself.
      const before = page.url() + (await person.heading());
      const end = Date.now() + WAIT;
      while (page.url() + (await person.heading()) === before) {
        assert(Date.now() < end, `stuck on ${before}: ${await page.locator("main").innerText()}`);
        await page.waitForTimeout(200);
      }
    }
  }
}

async function publish(browser, name, { lang, js, phone }) {
  const scenario = { ...SCENARIOS[name] };
  const label = [name, lang, js ? "js" : "nojs", phone ? "phone" : "desktop"].join("-");
  const folder = path.join(OUT, label);
  fs.rmSync(folder, { recursive: true, force: true });
  const library = scenario.address ? await koha.start() : null;
  if (library) scenario.at = library.address;
  const server = await silene.start();
  const context = await browser.newContext({
    javaScriptEnabled: js,
    locale: lang === "fr" ? "fr-FR" : "en-GB",
    viewport: phone ? { width: 360, height: 740 } : { width: 1280, height: 800 },
    isMobile: phone,
    hasTouch: phone,
  });
  try {
    const page = await context.newPage();
    const person = new Person(page, { folder, js });
    await page.goto(server.link());
    const started = Date.now();
    let looking = 0;
    for (let i = 0; !page.url().endsWith("/done"); i++) {
      assert(i < 30, `lost at ${page.url()}`);
      const before = Date.now();
      await person.look(new URL(page.url()).pathname.split("/").pop());
      looking += Date.now() - before;
      await answer(person, scenario, T[lang]);
    }
    const seconds = (Date.now() - started - looking) / 1000;
    await person.look("done");
    const figures = { label, clicks: person.clicks, typed: person.typed, screens: person.screens.length, words: person.words, seconds };

    await person.click(page.getByRole("link", { name: T[lang].see }));
    await checkPublic(page, scenario, folder);
    await checkNothingLeaks(server, new URL(page.url()).origin, context.request);
    await dailyPage(person, new URL(page.url()).origin, scenario);
    assert.deepEqual(person.errors, []);
    return figures;
  } catch (error) {
    error.message = `${label}: ${error.message}`;
    throw error;
  } finally {
    await context.close();
    await server.stop();
    library?.stop();
  }
}

async function checkPublic(page, scenario, folder) {
  await page.screenshot({ path: path.join(folder, "public.png"), fullPage: true });
  const main = await page.locator("main").innerText();
  assert(main.replace(/\s/g, " ").includes(`${scenario.records} `), `${scenario.records} records expected: ${main.slice(0, 200)}`);
  assert((await page.locator(".site").innerText()).includes(scenario.institution));
  await page.locator("input[name=q]").first().fill(scenario.search);
  await page.locator("input[name=q]").first().press("Enter");
  await page.waitForLoadState("load");
  await page.locator(".item a").first().click();
  await page.waitForLoadState("load");
  await page.screenshot({ path: path.join(folder, "public-record.png"), fullPage: true });
  assert((await page.locator("h1").innerText()).toLowerCase().includes(scenario.search.toLowerCase()));
}

/** No canary in any public answer, in the log, nor in the store. */
async function checkNothingLeaks(server, origin, request) {
  const read = async (address) => {
    const answer = await request.get(origin + address, { headers: { cookie: "" } });
    return [answer.status(), await answer.text()];
  };
  const [status, list] = await read("/v1/search?page_size=100");
  assert.equal(status, 200, list);
  const ids = JSON.parse(list).items.map((r) => r.id);
  assert(ids.length > 0);
  const addresses = ["/", "/?q=CANARI", "/v1/search?q=CANARI", "/v1/facets", "/v1/collections", "/v1/suggest?q=CANA"];
  const [, formats] = await read("/oai?verb=ListMetadataFormats");
  for (const [, prefix] of formats.matchAll(/<metadataPrefix>([^<]+)/g)) {
    addresses.push(`/oai?verb=ListRecords&metadataPrefix=${prefix}`);
  }
  for (const id of ids) addresses.push(`/records/${encodeURIComponent(id)}`, `/v1/records/${encodeURIComponent(id)}`);
  for (const address of addresses) {
    const [, text] = await read(address);
    // The search itself is repeated on its page.
    assert(!text.replaceAll(/q=CANARI|value="CANARI"|CANARI”|“CANARI|«[^»]*»|<title>[^<]*|"CANARI"/g, "").includes("CANARI"), `${address} leaks`);
  }
  for (const [file, bytes] of server.written()) {
    for (const encoding of ["utf8", "utf16le"]) {
      assert(!bytes.includes(Buffer.from("CANARI", encoding)), `${file} holds what is withheld`);
    }
  }
}

/** Closes the catalogue to the public, and reopens it. */
async function dailyPage(person, origin, scenario) {
  const { page } = person;
  const status = async () => (await page.request.get(`${origin}/v1/search`)).status();
  await page.goto(`${origin}/admin`);
  await person.look("dashboard");
  await person.click(page.locator("form[action='/admin/pause'] button"));
  assert.equal(await status(), 503);
  await person.look("paused");
  await person.click(page.locator("form[action='/admin/open'] button"));
  assert.equal(await status(), 200);
  await page.goto(`${origin}/admin/maintenance`);
  await person.look("maintenance");
}

async function main() {
  const words = process.argv.slice(2);
  const names = words.filter((w) => !w.startsWith("--"));
  const all = words.includes("--all");
  // Without a UTF-8 locale, Chromium cannot open a file whose name has accents.
  const browser = await chromium.launch({ env: { ...process.env, LC_ALL: "C.UTF-8" } });
  const figures = [];
  const failures = [];
  let turn = 0;
  for (const name of names.length ? names : Object.keys(SCENARIOS)) {
    for (const lang of ["fr", "en"]) {
      for (const js of [true, false]) {
        for (const phone of [false, true]) {
          // By default each scenario runs twice, and all of them together see
          // every language, size, and both with and without script.
          turn++;
          const chosen = all || js === (lang === "fr") ? all || phone === (turn % 16 > 7) : false;
          if (!chosen) continue;
          try {
            const one = await publish(browser, name, { lang, js, phone });
            figures.push(one);
            console.log(`ok ${one.label}: ${one.clicks} clicks, ${one.typed} typed, ${one.screens} screens, ${one.words} words, ${one.seconds.toFixed(1)} s`);
          } catch (error) {
            failures.push(error);
            console.error(`FAILED ${error.stack}`);
          }
        }
      }
    }
  }
  await browser.close();
  fs.writeFileSync(path.join(OUT, "figures.json"), JSON.stringify(figures, null, 1));
  if (failures.length) process.exit(1);
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
