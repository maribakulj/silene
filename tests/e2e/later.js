// The months that follow: a word nobody explained, a source that no longer
// answers, settings to go back to.
"use strict";
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const path = require("node:path");
const collective = require("./collective.js");
const silene = require("./silene.js");

/** The last reading that succeeded was so many days ago. */
const age = (data, days) => {
  const code = `import sqlite3, sys
store = sqlite3.connect(sys.argv[1])
back = 86400 * int(sys.argv[2])
store.execute("""UPDATE state SET value = json_set(value,
  '$.succeeded', json_extract(value, '$.succeeded') - ?) WHERE space = 'reading'""", [back])
store.commit()`;
  execFileSync("python3", ["-c", code, path.join(data, "silene.sqlite"), String(days)]);
};

exports.later = async ({ context, language, person: sit }) => {
  const museum = await collective.start();
  const server = await silene.start();
  try {
    const browser = await context();
    const page = await browser.newPage();
    const person = sit(page);
    const at = (address) => page.goto(new URL(address, page.url()).href);
    const settled = async () => {
      while (await page.locator("[data-refresh]").count()) await page.waitForTimeout(200);
    };
    const found = async () => {
      const answer = await page.request.get(new URL("/v1/search?include=record", page.url()).href);
      return [answer.status(), await answer.text()];
    };
    await page.goto(server.link());
    await person.click(page.locator(`main button[value=${language}]`));
    await at("/admin/expert/configuration");
    await page.locator("#text").fill(collective.configuration(museum.address));
    await person.click(page.locator("main form button").first());
    person.simple = false;
    await person.look("imported");
    person.simple = true;
    await at("/admin/s/ceramiques");
    await person.look("internal");
    await person.click(page.locator("form[action$='/internal'] button"));
    await settled();
    await person.look("account");
    await page.locator("#user").fill("silene");
    await page.locator("#secret").fill("CANARI-compte");
    await person.click(page.locator("main form button").first());
    await settled();
    await at("/admin/s/ceramiques/preview");
    await person.look("people");
    await page.locator(".column-row", { hasText: "potier" }).locator("select").selectOption("author");
    await person.click(page.locator("main form button").first());
    await settled();
    await person.look("people-preview");
    await person.click(page.locator("form[action$='/publish'] button"));
    await page.waitForURL((url) => url.pathname.endsWith("/done"));
    let [status, text] = await found();
    assert(status === 200 && text.includes("Costa") && !text.includes("Weber"), text);

    const read = async () => {
      await at("/admin");
      await person.click(page.locator("form[action$='/read'] button"));
      await settled();
    };
    museum.newWord = true;
    await read();
    await person.look("new-word");
    [, text] = await found();
    assert(!text.includes("Weber"), "someone nobody explained is published");

    museum.stopped = true;
    await read();
    for (const [days, name] of [[3, "silent"], [40, "silent-closed"]]) {
      await server.again(() => age(server.data, days));
      await page.goto(server.link());
      await settled();
      await person.look(name);
      const gone = days > 30;
      [status, text] = await found();
      assert(gone ? status === 503 : text.includes("Costa"), `${name}: ${text}`);
      if (gone) {
        await at("/");
        await person.look("silent-public");
      }
    }
    museum.stopped = false;
    await read();
    [status, text] = await found();
    assert(status === 200 && text.includes("Costa"), text);

    // The password changed over there.
    await person.click(page.locator("a[href$='/origin']"));
    await person.look("origin");
    await person.click(page.locator("a[href$='/account']"));
    await person.look("account-again");
    await page.locator("#user").fill("silene");
    await page.locator("#secret").fill("CANARI-nouveau");
    await person.click(page.locator("main form button").first());
    await settled();
    await at("/admin");
    assert.equal(await page.locator("form[action$='/publish']").count(), 0);
    assert((await found())[1].includes("Costa"));

    // One information less, then back to what it was.
    await person.click(page.locator("form[action$='/change'] button.second"));
    await person.click(page.locator("a[href$='/fields']"));
    await person.click(page.locator("input[value=makers]"));
    await person.click(page.locator("main form button").first());
    if (page.url().endsWith("/people")) await person.click(page.locator("main form button").first());
    await settled();
    await person.click(page.locator("form[action$='/publish'] button"));
    await page.waitForURL((url) => url.pathname.endsWith("/done"));
    assert(!(await found())[1].includes("Costa"));
    await at("/admin/maintenance");
    await person.look("health");
    await person.click(page.locator("a[href='/admin/history']"));
    await person.look("history");
    await person.click(page.locator("main section a").last());
    await person.look("former");
    assert(!(await found())[1].includes("Costa"), "nothing changes before the yes");
    await person.click(page.locator("main form button"));
    await settled();
    assert((await found())[1].includes("Costa"));
    await browser.close();
    const gone = /ERR_CONNECTION_REFUSED/;
    assert.deepEqual(person.errors.filter((e) => !gone.test(e)), []);
  } finally {
    museum.stop();
    await server.stop();
  }
};
