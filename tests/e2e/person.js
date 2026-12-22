// Someone in front of the screen: they read, they click on what has a name,
// and every page they see is checked.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

let axe;
try {
  axe = fs.readFileSync(require.resolve("axe-core/axe.min.js"), "utf8");
} catch {
  console.warn("axe-core is not installed: accessibility is not checked (npm install)");
}

// The words of tests.rs, once the pages are drawn with real catalogues.
const JARGON = /\b(API|OAI|OAI-PMH|SRU|JSON|XML|mapping|sch[ée]ma|token|jeton|port \d|https?|URL|HTML|TOML|SQLite|proxy|endpoint|m[ée]tadonn[ée]es|metadata|localhost)\b/i;

class Person {
  constructor(page, { folder, js = true, simple = true, guide = null }) {
    Object.assign(this, { page, folder, js, simple, guide, clicks: 0, typed: 0, words: 0, screens: [], errors: [] });
    page.on("pageerror", (error) => this.errors.push(`script: ${error.message}`));
    page.on("console", (message) => {
      if (message.type() === "error" && !/status of (4|5)/.test(message.text())) this.errors.push(message.text());
    });
    fs.mkdirSync(folder, { recursive: true });
  }

  heading() {
    return this.page.locator("h1").first().innerText();
  }

  /** Looks at the page: a picture is kept, and the page is checked. */
  async look(name) {
    const { page } = this;
    await page.waitForLoadState("load");
    const title = await this.heading();
    const count = String(this.screens.length + 1).padStart(2, "0");
    await page.screenshot({ path: path.join(this.folder, `${count}-${name}.png`), fullPage: true });
    if (this.guide?.names.includes(name)) await page.screenshot({ path: path.join(this.guide.folder, `${name}.png`) });
    // Without what is folded: a person reads what they see.
    const text = await page.locator("main").innerText();
    this.words += text.split(/\s+/).length;
    this.screens.push(title);
    assert(!text.includes("⟦"), `a text is missing: ${text}`);
    // The browser runs nothing on a page whose scripts are off.
    if (!this.js) return title;
    const wide = await page.evaluate(() => document.documentElement.scrollWidth) - page.viewportSize().width;
    assert(wide <= 0, `${name}: ${wide} pixels too wide`);
    if (this.simple) {
      // Neither addresses, nor the names of their own files, nor what is
      // written on the buttons of their own software.
      let seen = text.replace(/https?:\/\/\S+|\S+\.(xml|xlsx|csv)/g, "");
      for (const step of await page.locator(".todo li").allInnerTexts()) seen = seen.replace(step, "");
      const found = seen.match(JARGON);
      assert(!found, `${name}: "${found && found[0]}" is not a word of this person`);
    }
    await this.accessible(name);
    return title;
  }

  async accessible(name) {
    if (!axe) return;
    await this.page.evaluate(axe);
    const { violations } = await this.page.evaluate(() =>
      window.axe.run(document, { runOnly: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"] }),
    );
    const found = violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.html.slice(0, 160)).join(" | ")}`);
    assert.deepEqual(found, [], name);
  }

  async click(what) {
    this.clicks++;
    await what.click();
    await this.page.waitForLoadState("load");
  }

  button(name) {
    return this.page.getByRole("button", { name }).first();
  }

  async type(label, text) {
    this.typed++;
    await this.page.getByLabel(label).fill(text);
  }
}

exports.Person = Person;
