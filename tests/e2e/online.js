// A catalogue prepared on a personal computer goes to a server, then online.
"use strict";
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const dns = require("node:dns/promises");
const fs = require("node:fs");
const net = require("node:net");
const os = require("node:os");
const path = require("node:path");
const koha = require("./koha.js");
const silene = require("./silene.js");

const NAME = "catalogue.example.org";

const freePort = () =>
  new Promise((done) => {
    const server = net.createServer().listen(0, () => {
      const { port } = server.address();
      server.close(() => done(port));
    });
  });

function certificate(folder) {
  const [chain, key] = ["chain.pem", "key.pem"].map((n) => path.join(folder, n));
  execFileSync("openssl", ["req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-days", "90",
    "-subj", `/CN=${NAME}`, "-addext", `subjectAltName=DNS:${NAME}`, "-keyout", key, "-out", chain], { stdio: "ignore" });
  return [chain, key].map((file) => fs.readFileSync(file, "utf8"));
}

exports.NAME = NAME;
exports.online = async ({ context, language, person: sit }) => {
  const [plain, secure] = [await freePort(), await freePort()];
  const settings = {
    SILENE_ONLINE_HTTP_PORT: String(plain),
    SILENE_ONLINE_HTTPS_PORT: String(secure),
    // No certificate is asked of the real one by a test.
    SILENE_ONLINE_AUTHORITY: "https://127.0.0.1:1/directory",
  };
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), "silene-transfer-"));
  const library = await koha.start();
  const desk = await silene.start();
  const machine = await silene.start({ server: true, settings });
  try {
    const browser = await context();
    const page = await browser.newPage();
    const person = sit(page);
    const at = (address) => page.goto(new URL(address, page.url()).href);

    await page.goto(desk.link());
    await person.click(page.locator(`main button[value=${language}]`));
    await person.type(/adresse web|web address/, library.address);
    await person.click(person.button(/^(Continuer|Continue)$/));
    for (let i = 0; !page.url().endsWith("/done"); i++) {
      assert(i < 60, page.url());
      if (await page.locator("[data-refresh]").count()) await page.waitForTimeout(200);
      else if (page.url().endsWith("/preview")) await person.click(page.locator("form[action$='/publish'] button"));
      else await person.click(page.locator("main form button:not(.second):not(.plain)").last());
    }
    await at("/admin/online");
    await person.look("computer");
    const [file] = await Promise.all([page.waitForEvent("download"), person.click(page.locator("form[action='/admin/backup'] button"))]);
    const transfer = path.join(folder, "transfer.zip");
    await file.saveAs(transfer);

    // The server speaks of ports to whoever looks after it.
    person.simple = false;
    await page.goto(machine.link());
    await person.click(page.locator(`main button[value=${language}]`));
    await person.look("server-new");
    await person.click(page.locator("a[href$='#take']"));
    await page.locator("#take").evaluate((e) => (e.open = true));
    await person.look("server");
    await page.setInputFiles("#transfer", transfer);
    await person.click(page.locator("form[action$='/take'] button"));
    await person.look("taken");
    // It starts again with what it was given.
    const found = async () => {
      try {
        await page.goto(machine.link());
        return await page.locator("a[href='/admin/links']").count();
      } catch {
        return 0;
      }
    };
    for (let i = 0; !(await found()); i++) {
      assert(i < 100, "the catalogue never came");
      await page.waitForTimeout(200);
    }
    await person.look("server-home");
    // What the server held before may hold files that people sent.
    const forget = page.locator("form[action='/admin/replaced/erase'] button");
    await person.click(forget);
    await page.waitForURL((url) => url.pathname === "/admin");
    assert.equal(await forget.count(), 0, "the copy is erased");

    await at("/admin/online");
    const check = async (name) => {
      await page.locator("#domain").fill(name);
      await person.click(page.locator("form[action$='/check'] button"));
    };
    await check("catalogue.intranet");
    await person.look("name-refused");
    assert.equal(await page.locator("textarea.letter").count(), 0, "no request for a name that cannot be");
    await check("nowhere.example.org");
    await person.look("name-unknown");
    assert((await page.locator("textarea.letter").inputValue()).length > 200, "a letter to send");

    const leads = await dns.lookup(NAME).then((r) => r.address === "127.0.0.1", () => false);
    if (!leads) console.log(`   ${NAME} does not lead to this computer: the rest is not played`);
    else {
      await check(NAME);
      await person.look("name-ready");
      const [chain, key] = certificate(folder);
      await page.locator("form[action$='/certificate']").evaluate((e) => (e.parentElement.open = true));
      await page.locator("#chain").fill(chain);
      await page.locator("#key").fill(key);
      await person.click(page.locator("form[action$='/certificate'] button"));
      await person.look("on");
      const answer = await page.request.get(`https://${NAME}:${secure}/v1/search`);
      assert.equal((await answer.json()).total, 60);
      await person.click(page.locator("form[action$='/enter'] button"));
      await page.waitForURL((url) => url.protocol === "https:" && url.pathname.startsWith("/admin"));
      assert(await page.locator("a[href='/admin/links']").count(), "the session is open at the new address");
      await person.look("home-online");
      await at("/admin/online");
      await page.locator("form[action$='/off']").evaluate((e) => (e.parentElement.open = true));
      await person.click(page.locator("form[action$='/off'] button"));
      await page.waitForURL((url) => url.pathname.endsWith("/off"));
      assert((await person.heading()).length > 10, "it says that the address is gone");
      // Its style and its script were served there too.
      person.errors = person.errors.filter((e) => !e.includes("ERR_CONNECTION_REFUSED"));
      await page.goto(machine.link());
      await at("/admin/online");
      assert(await page.locator("#domain").count(), "no longer online");
    }
    await browser.close();
    assert.deepEqual(person.errors, []);
  } finally {
    library.stop();
    await desk.stop();
    await machine.stop();
    fs.rmSync(folder, { recursive: true, force: true });
  }
};
