// Starts Silene the way a person does, or as a server does, on a folder of its own.
"use strict";
const { execFileSync, spawn } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

const ROOT = path.join(__dirname, "../..");
const PROGRAM = process.env.SILENE_PROGRAM || path.join(ROOT, "target/debug/silene");

/** Silene starts again with a catalogue it was given, and asks before it opens. */
exports.broughtBack = async (page, server) => {
  for (let i = 0; ; i++) {
    try {
      await page.goto(server.link());
      if (new URL(page.url()).pathname === "/admin/restored") return;
    } catch {
      // Not ready yet.
    }
    if (i > 100) throw new Error(`the catalogue never came: ${page.url()}`);
    await page.waitForTimeout(200);
  }
};

exports.start = async ({ server = false, settings = {} } = {}) => {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), "silene-e2e-"));
  const data = path.join(home, ".silene");
  fs.cpSync(path.join(__dirname, "fixtures/photographies"), path.join(home, "Photographies"), { recursive: true });
  const env = {
    ...process.env,
    HOME: home,
    XDG_CONFIG_HOME: home,
    XDG_DATA_HOME: home,
    SILENE_DATA: data,
    ...settings,
    // Not the real browser of whoever runs this.
    SILENE_BROWSER: process.platform === "win32" ? PROGRAM : "/bin/true",
  };
  const run = (...words) => execFileSync(PROGRAM, words, { env, encoding: "utf8" }).trim();
  let child;
  const launch = async () => {
    child = spawn(PROGRAM, [server ? "serve" : "--background", "--port", "0"], { env, stdio: "ignore" });
    for (let i = 0; ; i++) {
      try {
        run("status");
        break;
      } catch (error) {
        if (i > 100) throw error;
        await new Promise((done) => setTimeout(done, 100));
      }
    }
  };
  const quit = async () => {
    const gone = () => child.exitCode !== null || child.signalCode !== null;
    const ended = gone() ? null : new Promise((done) => child.once("exit", done));
    // On a desktop, another one may have taken its place after a backup.
    if (server) child.kill();
    else run("quit");
    await ended;
  };
  await launch();
  return {
    home,
    data,
    /** The address that opens the private pages, once. */
    link: () => run("open", "--print"),
    /** What Silene wrote, except the files people sent, which stay private. */
    written: () => {
      const all = [];
      const walk = (folder) => {
        for (const entry of fs.readdirSync(folder, { withFileTypes: true })) {
          const at = path.join(folder, entry.name);
          if (entry.isDirectory()) {
            if (entry.name !== "uploads") walk(at);
          } else all.push([path.relative(data, at), fs.readFileSync(at)]);
        }
      };
      walk(data);
      return all;
    },
    /** Stops, lets `change` at the data, and starts again. */
    again: async (change) => {
      await quit();
      change();
      await launch();
    },
    stop: async () => {
      await quit();
      fs.rmSync(home, { recursive: true, force: true });
    },
  };
};
