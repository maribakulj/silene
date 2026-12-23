// Plays people who publish their catalogue, from the first page to the public
// one: `node run.js [scenario…] [--all | --guide]`. See README.md.
"use strict";
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
const { chromium } = require("playwright");
const { changes } = require("./changes.js");
const { corners } = require("./corners.js");
const koha = require("./koha.js");
const { later } = require("./later.js");
const { NAME, online } = require("./online.js");
const silene = require("./silene.js");
const { Person } = require("./person.js");

const FIXTURES = path.join(__dirname, "fixtures");
const OUT = process.env.SILENE_E2E_OUT || path.join(__dirname, "out");
const WAIT = 60_000;

/** What each person has in hand, and what they expect to find online. */
const SCENARIOS = {
  csv: { file: "objets du musée.csv", trade: "museum", records: 24, search: "Vase", institution: "Musée de Saint-Aubert", link: "material", hide: true },
  xlsx: { file: "museum objects.xlsx", trade: "museum", records: 27, search: "Teapot", institution: "Fairlie Museum" },
  ead: { file: "fonds-12Fi.xml", trade: "archive", records: 16, search: "Écoles", institution: "Archives de Saint-Aubert" },
  photos: { folder: "Photographies", trade: "photo", records: 6, search: "phare", institution: "Agence Tanguy", tick: [/^(Photographies|Photographs)/], withdraw: /^(Photographies|Photographs)/, named: /^(Images|Photographies|Photographs|Pictures)$/ },
  koha: { address: true, trade: "library", records: 60, search: "Navigation", institution: "Médiathèque de Port-Aubert", withdraw: /^(Auteurs|Authors)/, named: /^(Auteurs|Authors)$/ },
};

/** The screens shown in the guide. */
const GUIDE = {
  csv: ["new", "columns", "reach", "dashboard"],
  photos: ["fields"],
  koha: ["preview"],
  corners: ["closed"],
};
const GUIDE_SIZE = { width: 960, height: 700 };
const guideFor = (name, lang) => ({
  folder: path.join(__dirname, "../../docs", lang === "fr" ? "guide" : "en/guide", "images"),
  names: GUIDE[name] || [],
});

const T = {
  fr: { records: "notices. Cela prendra", go: "Continuer", right: "C’est juste, continuer", publish: "Publier", language: "Français", see: "Voir le catalogue", find: "Chercher cette notice", hide: "Cacher maintenant", show: "Montrer cette notice" },
  en: { records: "records. It will take", go: "Continue", right: "That is right, continue", publish: "Publish", language: "English", see: "See the catalogue", find: "Find this record", hide: "Hide now", show: "Show this record" },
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
      for (const column of await page.locator("fieldset:has(input[type=radio])").all()) {
        for (const yes of [column.locator("input[type=radio][value=yes]"), column.locator("input[type=checkbox][value=yes]")]) {
          if (!(await yes.isChecked())) await person.click(yes);
        }
      }
      return person.click(person.button(t.right));
    }
    case "collections":
      return person.click(person.button(t.go));
    case "preview": {
      const text = await page.locator("main").innerText();
      assert(!text.includes("CANARI"), "what is withheld shows in the preview");
      if (scenario.address) assert(text.includes(`${scenario.records} ${t.records}`), "how much there is to read");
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

async function publish(browser, name, { lang, js, phone, guide }) {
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
    viewport: phone ? { width: 360, height: 740 } : guide ? GUIDE_SIZE : { width: 1280, height: 800 },
    isMobile: phone,
    hasTouch: phone,
  });
  try {
    const page = await context.newPage();
    const person = new Person(page, { folder, js, guide: guide ? guideFor(name, lang) : null });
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
    await dailyPage(person, new URL(page.url()).origin);
    if (name === "csv") await checkBackups(page, folder);
    if (name === "csv") await withoutFile(person, server);
    if (scenario.file) await sendAgain(person, new URL(page.url()).origin, scenario);
    if (scenario.hide) await hideOne(person, new URL(page.url()).origin, scenario, T[lang]);
    if (scenario.link) await linkTerms(person, new URL(page.url()).origin, scenario);
    if (scenario.withdraw) await withdraw(person, new URL(page.url()).origin, scenario, T[lang], server);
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
  await openSearchPage(page, folder);
  await page.locator("input[name=q]").first().fill(scenario.search);
  await page.locator("input[name=q]").first().press("Enter");
  await page.waitForLoadState("load");
  await page.locator(".item a").first().click();
  await page.waitForLoadState("load");
  await page.screenshot({ path: path.join(folder, "public-record.png"), fullPage: true });
  assert(!/\b(None|undefined|null)\b/.test(await page.locator("main").innerText()), "an empty value shows");
  assert((await page.locator("h1").innerText()).toLowerCase().includes(scenario.search.toLowerCase()));
}

/** Closed at first: the institution opens it if it wants one. */
async function openSearchPage(page, folder) {
  assert.equal(await page.locator("input[name=q]").count(), 0, "the search page is open without being asked for");
  assert((await page.locator("main code").first().innerText()).endsWith("/v1/search"));
  const front = page.url();
  await page.goto(new URL("/admin/maintenance", front).href);
  await page.locator("form[action='/admin/search-page'] button").click();
  await page.waitForLoadState("load");
  await page.goto(front);
  await page.screenshot({ path: path.join(folder, "public-search.png"), fullPage: true });
}

async function saveBackup(page, file, withFiles = false) {
  await page.goto(new URL("/admin/maintenance", page.url()).href);
  if (withFiles) await page.locator("input[name=files]").check();
  const [made] = await Promise.all([page.waitForEvent("download"), page.locator("form[action='/admin/backup'] button").click()]);
  await made.saveAs(file);
}

/** The file the person sent leaves this computer only if they ask for it. */
async function checkBackups(page, folder) {
  const saved = async (box) => {
    const file = path.join(folder, "backup.zip");
    await saveBackup(page, file, box);
    const held = execFileSync("unzip", ["-p", file], { maxBuffer: 1 << 28 });
    fs.rmSync(file);
    return held.includes("CANARI");
  };
  assert(!(await saved(false)), "a backup holds what is withheld");
  assert(await saved(true), "the file was asked for");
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
async function dailyPage(person, origin) {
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

/** Next month's export: one file, one button, and the catalogue follows. */
/** As after a move to a server: published, but the file stayed behind. */
async function withoutFile(person, server) {
  const { page } = person;
  fs.rmSync(path.join(server.data, "uploads"), { recursive: true });
  await page.goto(new URL("/admin", page.url()).href);
  await person.look("without-file");
  await person.click(page.locator("form[action$='/change'] button"));
  await person.look("file-again");
}

async function sendAgain(person, origin, scenario) {
  const { page } = person;
  await page.goto(`${origin}/admin`);
  await person.click(page.locator("a[href$='/replace']"));
  await person.look("replace");
  await page.locator("input[type=file]").setInputFiles(path.join(FIXTURES, scenario.file));
  await page.locator("main form button").first().click();
  await page.waitForURL((url) => !url.pathname.endsWith("/replace"));
  const end = Date.now() + WAIT;
  while (await page.locator("form[action$='/stop']").count()) {
    assert(Date.now() < end, "still reading");
    await page.waitForTimeout(500);
    await page.goto(`${origin}/admin`);
  }
  await person.look("replaced");
  const answer = await page.request.get(`${origin}/v1/search`);
  assert.equal((await answer.json()).total, scenario.records);
}

/** A family asks: gone at the click, still gone after the next file, and back
 * when a person says so. */
async function hideOne(person, origin, scenario, t) {
  const { page } = person;
  const ask = async (address) => {
    const answer = await page.request.get(origin + address);
    return [answer.status(), await answer.text()];
  };
  const list = "/v1/search?include=record&page_size=100";
  const { id, title } = JSON.parse((await ask(list))[1]).items[0];
  const record = `/records/${encodeURIComponent(id)}`;
  const isGone = async () => {
    for (const address of [record, `/v1${record}`, `/v1${record}.jsonld`]) {
      assert([404, 410].includes((await ask(address))[0]), `${address} still answers`);
    }
    for (const address of [list, "/v1/export/jsonl", "/v1/export/nt", "/oai?verb=ListRecords&metadataPrefix=lido"]) {
      const [, text] = await ask(address);
      // Harvesters are told that it was deleted, by its identifier.
      const told = text.replaceAll(/<header status="deleted">.*?<\/header>/gs, "");
      assert(!told.includes(id), `${address} still holds it`);
    }
    assert.equal(JSON.parse((await ask(list))[1]).total, scenario.records - 1);
  };

  await page.goto(`${origin}/admin`);
  await person.click(page.locator("a[href='/admin/hidden']"));
  await person.look("hidden");
  await person.type(/Adresse publique|Public address/, origin + record);
  await person.click(person.button(t.find));
  assert((await page.locator("main h2").first().innerText()).includes(title), "the person sees which one");
  await person.look("hide");
  await person.type(/Motif|Reason/, "Demande de la famille");
  await person.click(person.button(t.hide));
  await isGone();
  await person.look("hidden-list");

  await sendAgain(person, origin, { ...scenario, records: scenario.records - 1 });
  await isGone();

  await page.goto(`${origin}/admin/hidden`);
  await person.click(page.locator("main details summary"));
  await person.look("show-again");
  await person.click(person.button(t.show));
  const end = Date.now() + WAIT;
  while (JSON.parse((await ask(list))[1]).total !== scenario.records) {
    assert(Date.now() < end, "it never comes back");
    await page.waitForTimeout(200);
  }
  assert.equal((await ask(record))[0], 200);
}

/** Links one material to the thesaurus Silene carries: no one is asked. */
async function linkTerms(person, origin, scenario) {
  const { page } = person;
  await page.goto(`${origin}/admin`);
  await person.click(page.locator("a[href='/admin/links']"));
  await person.look("links");
  await person.click(page.locator(`a[href$='/links/${scenario.link}']`));
  await person.look("links-list");
  await person.click(page.locator(".terms li:has(form) a").first());
  await person.look("links-term");
  const yes = page.locator("main button[name=say]").first();
  const iri = await yes.getAttribute("value");
  await person.click(yes);
  // The next one to decide, or the list when it was the last.
  if (await page.locator("form[action$='/decide'] button[value=later]").count()) await person.click(page.locator(".where a"));
  await person.click(page.locator("form[action$='/links/publish'] button"));
  const end = Date.now() + WAIT;
  while (!(await (await page.request.get(`${origin}/v1/search?include=record&page_size=100`)).text()).includes(iri)) {
    assert(Date.now() < end, "the link never shows");
    await page.waitForTimeout(200);
  }
}

/** Withdraws a field: what it held must be gone at the first click, before the
 * catalogue has been made again. */
async function withdraw(person, origin, scenario, t, server) {
  const { page } = person;
  const backup = path.join(server.home, "backup.zip");
  await saveBackup(page, backup);
  const ask = async (address) => {
    const answer = await page.request.get(origin + address);
    return [answer.status(), await answer.text()];
  };
  const [, before] = await ask("/v1/search?include=record&page_size=100");
  const items = JSON.parse(before).items;
  const pictures = [...before.matchAll(/\/media\/[^"]+\.jpg/g)].map((m) => m[0]);
  for (const address of pictures) assert.equal((await ask(address))[0], 200, address);
  const makers = /Tanguy|Ferrand|Aubert, Marie|Costa/;
  assert(pictures.length || makers.test(before), "nothing to withdraw");

  await page.goto(`${origin}/admin`);
  const untick = async () => {
    await person.click(page.locator("form[action$='/change'] button"));
    await person.look("review");
    await person.click(page.locator("a[href$='/fields']"));
    await person.click(page.getByRole("checkbox", { name: scenario.withdraw }).first());
    await person.click(person.button(t.go));
    await person.look("changes");
  };
  await untick();
  // Until then, the public sees what it saw.
  assert.equal((await ask("/v1/search?include=record&page_size=100"))[1], before);
  await person.click(page.locator("form[action$='/publish'] button"));
  const addresses = [...pictures, "/v1/search?include=record&page_size=100", ...items.map((i) => `/records/${encodeURIComponent(i.id)}`)];
  const check = async () => {
    for (const address of addresses) {
      const [status, text] = await ask(address);
      if (address.startsWith("/media/")) assert.notEqual(status, 200, `${address} is still served`);
      else if (!pictures.length) assert(!makers.test(text), `${address} still names them`);
      else assert(!text.includes("/media/"), `${address} still cites a picture`);
    }
  };
  await check();
  const end = Date.now() + WAIT;
  while (JSON.parse((await ask("/v1/search"))[1]).total !== scenario.records) {
    assert(Date.now() < end, "the catalogue did not come back");
    await page.waitForTimeout(200);
  }
  await check();

  // The backup of before puts it back only with a yes.
  await page.goto(`${origin}/admin/maintenance`);
  await page.locator("form[action='/admin/restore']").evaluate((e) => (e.parentElement.open = true));
  await page.locator("#backup-file").setInputFiles(backup);
  await person.click(page.locator("form[action='/admin/restore'] button"));
  await silene.broughtBack(page, server);
  // It was away for a moment.
  person.errors = person.errors.filter((e) => !e.includes("ERR_CONNECTION_REFUSED"));
  origin = new URL(page.url()).origin;
  await person.look("restored");
  const more = page.locator("main dl div", { hasText: /Informations en plus|More information/ }).locator("dd");
  assert.match(await more.innerText(), scenario.named, "what was withdrawn, and only that");
  assert.equal((await ask("/v1/search"))[0], 503, "closed until then");
  await check();
  await untick();
  await person.click(page.locator("form[action$='/publish'] button"));
  await page.waitForURL((url) => url.pathname === "/admin/restored", { timeout: WAIT });
  assert.equal(await more.count(), 0, "withdrawn again");
  await person.look("restored-again");
  await person.click(page.locator("form[action='/admin/restored'] button"));
  await page.waitForURL((url) => url.pathname === "/admin");
  assert.equal(JSON.parse((await ask("/v1/search"))[1]).total, scenario.records);
  await check();
}

/** The other screens, once on a small dark telephone, once on a desktop. */
async function visit(browser, what, play, lang, small, guide) {
  const label = `${what}-${lang}`;
  const folder = path.join(OUT, label);
  fs.rmSync(folder, { recursive: true, force: true });
  const context = () =>
    browser.newContext({
      locale: lang === "fr" ? "fr-FR" : "en-GB",
      viewport: small ? { width: 320, height: 640 } : guide ? GUIDE_SIZE : { width: 1280, height: 800 },
      colorScheme: small ? "dark" : "light",
      // The certificate of the tests is signed by nobody.
      ignoreHTTPSErrors: true,
      acceptDownloads: true,
    });
  const screens = [];
  const person = (page) => Object.assign(new Person(page, { folder, guide: guide ? guideFor(what, lang) : null }), { screens });
  try {
    await play({ context, language: lang, person });
    console.log(`ok ${label}: ${screens.length} screens`);
  } catch (error) {
    error.message = `${label}: ${error.message}`;
    throw error;
  }
}

async function main() {
  const words = process.argv.slice(2);
  const names = words.filter((w) => !w.startsWith("--"));
  const all = words.includes("--all");
  const guide = words.includes("--guide");
  // Without a UTF-8 locale, Chromium cannot open a file whose name has accents.
  // The name of the tests is this computer: a proxy could not find it.
  const direct = [process.env.no_proxy, "127.0.0.1", NAME].filter(Boolean).join(",");
  const env = { ...process.env, LC_ALL: "C.UTF-8", no_proxy: direct, NO_PROXY: direct };
  // In the pictures the browser's own buttons speak the language of the page;
  // only the whole Chromium has these words.
  const speaking = (lang) => chromium.launch({ channel: "chromium", env: { ...env, LANGUAGE: lang } });
  const browser = guide
    ? { fr: await speaking("fr"), en: await speaking("en") }
    : await chromium.launch({ env }).then((one) => ({ fr: one, en: one }));
  const figures = [];
  const failures = [];
  for (const [turn, name] of Object.keys(SCENARIOS).entries()) {
    if ((names.length && !names.includes(name)) || (guide && !GUIDE[name])) continue;
    for (const lang of ["fr", "en"]) {
      for (const js of [true, false]) {
        for (const phone of [false, true]) {
          // By default each scenario is played twice; together they see both
          // languages, both sizes, with and without script.
          const one = guide ? js && !phone : js === (lang === "fr") && phone === (js === (turn % 2 === 1));
          if (!all && !one) continue;
          try {
            const played = await publish(browser[lang], name, { lang, js, phone, guide });
            figures.push(played);
            const { label, clicks, typed, screens, words, seconds } = played;
            console.log(`ok ${label}: ${clicks} clicks, ${typed} typed, ${screens} screens, ${words} words, ${seconds.toFixed(1)} s`);
          } catch (error) {
            failures.push(error);
            console.error(`FAILED ${error.stack}`);
          }
        }
      }
    }
  }
  for (const [what, play] of Object.entries({ changes, corners, later, online })) {
    if ((names.length && !names.includes(what)) || (guide && !GUIDE[what])) continue;
    for (const lang of ["fr", "en"]) {
      try {
        await visit(browser[lang], what, play, lang, lang === "fr" && !guide, guide);
      } catch (error) {
        failures.push(error);
        console.error(`FAILED ${error.stack}`);
      }
    }
  }
  for (const one of new Set(Object.values(browser))) await one.close();
  fs.writeFileSync(path.join(OUT, "figures.json"), JSON.stringify(figures, null, 1));
  if (failures.length) process.exit(1);
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
