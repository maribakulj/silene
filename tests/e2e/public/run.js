// Opens every kind of public page and looks for faults. See README.md.
"use strict";
const assert = require("node:assert/strict");
const { spawn } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
const { chromium } = require("playwright");

const AXE = require("axe-core").source;
const ROOT = path.join(__dirname, "../../..");
const DEMO = process.env.SILENE_DEMO || path.join(ROOT, "target/debug/examples/demo");
const OUT = path.join(__dirname, "out");
const PICTURES = "images.example.org";
const RULES = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"];

const SCREENS = {
  computer: { viewport: { width: 1280, height: 860 } },
  dark: { viewport: { width: 1280, height: 860 }, colorScheme: "dark" },
  phone: { viewport: { width: 360, height: 740 }, isMobile: true, deviceScaleFactor: 2 },
};

/** Starts the demonstration on a free port; gives its address. */
function start(more = {}) {
  const program = spawn(DEMO, ["0"], { stdio: ["ignore", "pipe", "inherit"], env: { ...process.env, ...more } });
  const address = new Promise((resolve, reject) => {
    program.once("error", reject);
    program.once("exit", (code) => reject(new Error(`the demonstration stopped: ${code}`)));
    program.stdout.once("data", (text) => resolve(String(text).trim()));
  });
  return { program, address };
}

async function pages(base) {
  const search = async (query) => {
    const answer = await fetch(`${base}/v1/search?page_size=1&${query}`);
    const [first] = (await answer.json()).items;
    assert.ok(first, query);
    return first.id;
  };
  const record = async (query) => `/records/${await search(query)}`;
  const painting = await record("q=kervenec au matin");
  const document = await fetch(base + painting, { headers: { accept: "application/ld+json" } });
  const entity = (kind) => text.match(new RegExp(`/entities/${kind}-[a-z0-9]+`))[0];
  const text = await document.text();
  return {
    home: "/",
    results: "/?q=port",
    english: "/?q=port&lang=en",
    filtered: "/?q=navires&source=archives&sort=oldest",
    second: "/?source=archives&page=2",
    nothing: "/?q=zzz",
    painting,
    drawing: await record("q=etude barques"),
    book: await record("q=ports cote nord"),
    photograph: await record("q=pecheuses"),
    exhibition: await record("q=regards port"),
    series: await record("q=registres d’entree des navires"),
    file: await record("q=1833&source=archives"),
    arabic: await record("language=ar"),
    person: entity("agent"),
    place: entity("place"),
    concept: entity("concept"),
    docs: "/v1/docs?lang=fr",
    "docs-english": "/v1/docs?lang=en",
    absent: "/nope",
  };
}

const picture = (small) => {
  const [w, h] = small ? [300, 220] : [1000, 740];
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}"><rect width="100%" height="100%" fill="#8a9a96"/></svg>`;
};

/** Everything wrong on the page now open. */
async function faults(page) {
  const found = [];
  const wide = await page.evaluate(() => {
    const { scrollWidth, clientWidth } = document.documentElement;
    return scrollWidth - clientWidth;
  });
  if (wide > 0) found.push(`${wide} px too wide`);
  await page.evaluate(AXE);
  const { violations } = await page.evaluate((runOnly) => window.axe.run(document, { runOnly }), RULES);
  for (const { id, nodes } of violations) found.push(`${id}: ${nodes.map((n) => n.target).join(", ")}`);
  return found;
}

async function look(browser, base, screen, options, list) {
  // The page's own policy would refuse axe-core.
  const context = await browser.newContext({ locale: "fr-FR", bypassCSP: true, ...options });
  const page = await context.newPage();
  const found = [];
  let name;
  const say = (text) => found.push(`${screen}, ${name}: ${text}`);
  page.on("pageerror", (error) => say(error.message));
  page.on("console", (m) => {
    // Chromium reports the missing page asked for on purpose.
    if (m.type() === "error" && name !== "absent") say(m.text());
  });
  await context.route(
    (url) => url.origin !== base,
    (route) => {
      const url = new URL(route.request().url());
      if (url.host !== PICTURES) {
        say(`asks ${url.host}`);
        return route.abort();
      }
      return route.fulfill({ contentType: "image/svg+xml", body: picture(url.pathname.includes("300")) });
    },
  );
  for (const [each, address] of Object.entries(list)) {
    name = each;
    const answer = await page.goto(base + address, { waitUntil: "networkidle" });
    assert.equal(answer.status(), name === "absent" ? 404 : 200, address);
    await page.screenshot({ path: path.join(OUT, `${screen}-${name}.png`), fullPage: true });
    (await faults(page)).forEach(say);
  }
  await context.close();
  return found;
}

/** From the home page to a record, with the keyboard and without any script. */
async function keyboard(browser, base) {
  const context = await browser.newContext({ locale: "fr-FR", javaScriptEnabled: false });
  const page = await context.newPage();
  const focus = async (wanted) => {
    for (let n = 0; n < 60; n++) {
      await page.keyboard.press("Tab");
      if (await wanted.evaluate((e) => e === e.ownerDocument.activeElement)) return;
    }
    assert.fail(`the keyboard does not reach ${wanted}`);
  };
  await page.goto(base);
  await focus(page.locator("input[name=q]"));
  await page.keyboard.type("etudes de barque");
  await page.keyboard.press("Enter");
  await page.waitForURL(/q=etudes/);
  const first = page.locator("main a[href*='/records/']").first();
  await focus(first);
  await page.keyboard.press("Enter");
  await page.waitForURL(/\/records\//);
  assert.match(await page.locator("h1").innerText(), /barques/i);
  await context.close();
}

async function main() {
  fs.rmSync(OUT, { recursive: true, force: true });
  fs.mkdirSync(OUT);
  const demo = start();
  // As an installation at first, without a search page.
  const plain = start({ SILENE_FRONT: "1" });
  let browser;
  try {
    const base = await demo.address;
    browser = await chromium.launch();
    const list = await pages(base);
    const closed = { front: "/", "front-english": "/?lang=en", "front-record": list.painting };
    const found = [];
    for (const [screen, options] of Object.entries(SCREENS)) {
      found.push(...(await look(browser, base, screen, options, list)));
      found.push(...(await look(browser, await plain.address, screen, options, closed)));
    }
    await keyboard(browser, base);
    found.forEach((f) => console.error(f));
    console.log(`${Object.keys({ ...list, ...closed }).length} pages on ${Object.keys(SCREENS).length} screens, ${found.length} faults`);
    if (found.length > 0) process.exitCode = 1;
  } finally {
    await browser?.close();
    demo.program.kill();
    plain.program.kill();
  }
}

main().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
