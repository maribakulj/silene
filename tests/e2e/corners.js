// The screens most people never see: a door that is closed, a key, a browser
// closed too soon, what comes after publication, and the expert mode.
"use strict";
const assert = require("node:assert/strict");
const path = require("node:path");
const koha = require("./koha.js");
const phraseanet = require("./phraseanet.js");

const EXPERT = ["/access", "/network", "/configuration", "/log"];

/** `context()` opens a browser that knows nothing of the one before. */
exports.corners = async ({ server, context, language, person: sit }) => {
  const doors = [await koha.start({ closed: true }), await phraseanet.start(), await koha.start()];
  const [closed, guarded, library] = doors.map((d) => d.address);
  try {
    let browser = await context();
    let page = await browser.newPage();
    let person = sit(page);
    await page.goto(server.link());
    const submit = () => person.click(page.locator("main form button").first());
    const go = async (address) => {
      await page.goto(new URL("/admin/new", page.url()).href);
      await person.type(/adresse web|web address/, address);
      await person.click(person.button(/^(Continuer|Continue)$/));
      await page.waitForURL((url) => !url.pathname.endsWith("/new"));
      await settled();
    };
    /** Until Silene has looked: the page follows by itself. */
    const settled = async () => {
      while (await page.locator("[data-refresh]").count()) await page.waitForTimeout(200);
    };
    await person.click(page.locator(`main button[value=${language}]`));

    await go(closed);
    await person.look("closed");
    for (const fold of await page.locator("main summary").all()) await fold.click();
    await person.look("closed-unfolded");
    await person.click(page.locator("form[action$='/drop'] button"));

    await go("http://192.168.250.250/");
    await person.look("internal");
    await person.click(page.locator("form[action$='/drop'] button"));

    await go(guarded);
    await person.look("key");
    await page.locator("#secret").fill("CANARI-faux");
    await submit();
    await settled();
    await person.look("key-refused");
    assert(!(await page.content()).includes("CANARI"), "a key is never shown again");
    await page.locator("#secret").fill(phraseanet.KEY);
    await submit();
    await settled();
    await person.look("key-accepted");
    assert(!(await page.content()).includes("CANARI"), "a key is never shown again");
    const question = new URL(page.url()).pathname;

    // The browser is closed; another day, Silene is opened again.
    await browser.close();
    browser = await context();
    page = await browser.newPage();
    person = sit(page);
    await page.goto(server.link());
    await settled();
    assert.equal(new URL(page.url()).pathname, question, "the same question waits");
    await page.goto(new URL("/admin", page.url()).href);

    // What comes after publication.
    await go(library);
    for (let i = 0; !page.url().endsWith("/done"); i++) {
      assert(i < 60, page.url());
      if (page.url().endsWith("/preview")) await person.click(page.locator("form[action$='/publish'] button"));
      else if (page.url().endsWith("/progress")) await page.waitForTimeout(200);
      else await person.click(page.locator("main form button:not(.second):not(.plain)").last());
    }
    await page.goto(new URL("/admin", page.url()).href);
    await person.click(page.locator("a[href$='/remove']").first());
    await person.look("remove");

    await page.goto(new URL("/admin", page.url()).href);
    await person.click(page.locator("form[action='/admin/expert'] button"));
    person.simple = false;
    await person.look("expert-home");
    const source = await page.locator("a[href^='/admin/expert/s/']").first().getAttribute("href");
    for (const at of [...EXPERT.map((e) => `/admin/expert${e}`), source]) {
      const answer = await page.goto(new URL(at, page.url()).href);
      assert.equal(answer.status(), 200, at);
      await person.look(at === source ? "expert-source" : `expert${at.slice(13).replace("/", "-")}`);
      assert(!(await page.content()).includes("CANARI"), `${at} shows what is secret`);
    }
    const saved = await page.request.get(new URL("/admin/expert/configuration.toml", page.url()).href);
    assert(!(await saved.text()).includes("CANARI"), "a configuration holds no key");
    for (const [file, bytes] of server.written()) {
      assert(path.basename(file) === "secrets.json" || !bytes.includes("CANARI"), `${file} holds a key`);
    }
    await browser.close();
    assert.deepEqual(person.errors, []);
  } finally {
    for (const door of doors) door.stop();
  }
};
