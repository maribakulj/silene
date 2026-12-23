// The next export is not like the last one: a new column, other numbers,
// another place. The public must see nothing that was held back.
"use strict";
const assert = require("node:assert/strict");
const silene = require("./silene.js");

/** An export with one more column, made by `more`, and numbers in `series`. */
const list = (more = () => [], series = "1990", web = true) => {
  const line = (n) => {
    const own = n ? [`${series}.${n}`, `Teapot ${n}`, "Ada Fairlie"] : ["Inventory number", "Title", "Artist"];
    if (web) own.push(n ? (n % 10 ? "yes" : "no") : "Published");
    return [...own, ...more(n)].join(";");
  };
  const text = Array.from({ length: 21 }, (_, n) => line(n)).join("\n");
  return { name: "objects.csv", mimeType: "text/csv", buffer: Buffer.from(text) };
};

exports.changes = async ({ context, language, person: sit }) => {
  const server = await silene.start();
  try {
    const browser = await context();
    const page = await browser.newPage();
    const person = sit(page);
    const at = (address) => page.goto(new URL(address, page.url()).href);
    const next = () => person.click(page.locator("main form:not([action$='/drop']) button").first());
    const settled = async () => {
      while (await page.locator("[data-refresh]").count()) await page.waitForTimeout(200);
    };
    const send = async (file, address) => {
      if (address) await at(address);
      await page.locator("input[type=file]").setInputFiles(file);
      const button = page.locator("form[data-upload] button");
      // The page may send it by itself.
      if (await button.isVisible()) await person.click(button).catch(() => {});
      await page.waitForURL((url) => !/\/(new|replace)$/.test(url.pathname));
      await settled();
    };
    const decide = async (column, value, tick) => {
      const block = page.locator("fieldset", { has: page.locator(`input[name="who:${column}"]`) });
      await person.click(block.locator(`input[type=radio][value=${value}]`));
      for (const v of tick || []) await block.locator(`input[type=checkbox][value="${v}"]`).check();
    };
    const publish = async () => {
      for (let left = 12; ; left--) {
        await settled();
        if (page.url().endsWith("/preview")) break;
        assert(left, `stuck on ${page.url()}: ${await page.locator("main").innerText()}`);
        if (page.url().endsWith("/reach")) await page.locator("input[name=site]").fill("Fairlie Museum");
        if (page.url().endsWith("/trade")) await person.click(page.locator("button[value=museum]"));
        else await next();
      }
    };
    const apply = async () => {
      await person.click(page.locator("form[action$='/publish'] button"));
      await page.waitForURL((url) => url.pathname.endsWith("/done"));
    };
    const total = async () => {
      const answer = await page.request.get(new URL("/v1/search?include=record&page_size=100", page.url()).href);
      const text = await answer.text();
      return [JSON.parse(text).total, text];
    };
    const hide = async (number) => {
      await at("/admin/hidden");
      await page.locator("#record").fill(number);
      await person.click(page.locator("form[action$='/find'] button"));
      await person.click(page.locator("form[action$='/add'] button"));
    };
    const key = "objects";

    await page.goto(server.link());
    await person.click(page.locator(`main button[value=${language}]`));
    await person.look("first");
    await send(list());
    await publish();
    await apply();
    assert.equal((await total())[0], 18);

    // The next export says more.
    const embargo = (n) => [n ? (n % 2 ? "yes" : "no") : "Confidential"];
    await send(list(embargo), `/admin/s/${key}/replace`);
    await person.look("new-column");
    assert.equal((await total())[0], 18);
    await person.click(page.locator("form[action$='/change'] button").first());
    await settled();
    await person.look("new-column-asked");
    await decide("Confidential", "yes", ["no"]);
    await next();
    await publish();
    await apply();
    assert.equal((await total())[0], 8);
    await send(list((n) => [n ? (n === 2 ? "until 2030" : "no") : "Confidential"]), `/admin/s/${key}/replace`);
    await person.look("new-answer");
    assert.equal((await total())[0], 17);
    await person.click(page.locator("input[value=columns] + button"));
    await settled();
    await person.look("new-answer-asked");
    await send(list(() => [], "1990", false), `/admin/s/${key}/replace`);
    await person.look("column-gone");
    await person.click(page.locator("input[value=columns] + button"));
    await settled();
    await person.look("column-gone-asked");
    await at("/admin");
    await person.click(page.locator("form[action$='/keep'] button"));

    // A family asked, then the numbers change.
    await hide("1990.4");
    const calm = (n) => [n ? "no" : "Confidential"];
    await send(list(calm, "A"), `/admin/s/${key}/replace`);
    await person.look("hidden-lost");
    let [count, text] = await total();
    assert(count === 16 && !text.includes("A.4"), text);
    await hide("A.4");
    await at("/admin");
    await page.locator("input[name=looked]").check();
    await person.click(page.locator("form[action$='/accept'] button"));
    await settled();
    [count, text] = await total();
    assert(count === 17 && text.includes("A.5") && !text.includes('"Teapot 4"'), `${count}`);

    // Other software.
    await at("/admin");
    await person.click(page.locator("a[href$='/origin']"));
    await person.look("origin");
    await person.click(page.locator("a[href*='instead']"));
    await person.look("where-now");
    await send(list(calm, "B"));
    if (page.url().endsWith("/columns")) {
      await decide("Published", "yes", ["yes"]);
      await decide("Confidential", "yes", ["no"]);
    }
    await publish();
    await person.look("moved");
    await hide("B.4");
    await at(`/admin/s/${key}/preview`);
    await page.locator("input[name=looked]").check();
    await apply();
    [count, text] = await total();
    assert(count === 17 && text.includes("B.5") && !text.includes('"Teapot 4"'), `${count}`);
    await browser.close();
    assert.deepEqual(person.errors, []);
  } finally {
    await server.stop();
  }
};
