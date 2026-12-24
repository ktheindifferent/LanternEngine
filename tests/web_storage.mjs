// Run the same storage_demo as on desktop, on an intercepted origin.
// No JavaScript eval or live server is needed.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { join } from "node:path";

const directory = process.argv[2];
if (!directory) throw new Error("Usage: node tests/web_storage.mjs EXAMPLES_DIRECTORY [--queue]");
const { chromium, firefox } = createRequire(import.meta.url)("playwright");
const origin = "https://lantern.test";
const app = "lantern:LanternStorageDemo:";
const file = app + "settings/demo.cfg";
const hex = value => Buffer.from(value).toString("hex");
const files = new Map([
  ["/", ["text/html", '<!doctype html><meta charset="utf-8"><link rel="icon" href="data:,"><script src="/storage_demo.js"></script>']],
  ["/storage_demo.js", ["text/javascript", await readFile(join(directory, "storage_demo.js"))]],
  ["/storage_demo.wasm", ["application/wasm", await readFile(join(directory, "storage_demo.wasm"))]],
]);
if (process.argv[3] === "--queue") {
  files.set("/queue", ["text/html", '<!doctype html><meta charset="utf-8"><link rel="icon" href="data:,"><script src="/asset_queue.js"></script>']);
  files.set("/asset_queue.js", ["text/javascript", await readFile(join(directory, "asset_queue.js"))]);
  files.set("/asset_queue.wasm", ["application/wasm", await readFile(join(directory, "asset_queue.wasm"))]);
}
const browser = process.env.LANTERN_BROWSER === "firefox"
  ? await firefox.launch()
  : await chromium.launch({ executablePath: process.env.CHROMIUM || undefined,
    args: ["--disable-dev-shm-usage"] });

try {
  const page = await browser.newPage({ serviceWorkers: "block" });
  page.setDefaultTimeout(90000);
  const errors = [];
  page.on("pageerror", e => errors.push(e.message));
  await page.route("**/*", route => {
    const url = new URL(route.request().url());
    if (url.origin !== origin || !files.has(url.pathname)) {
      errors.push(url.href);
      return route.abort();
    }
    const [contentType, body] = files.get(url.pathname);
    return route.fulfill({ contentType, body, headers: {
      "Content-Security-Policy": "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self'; img-src data:",
    } });
  });
  await page.addInitScript(({ app, file }) => {
    window.output = [];
    window.violations = [];
    window.addEventListener("securitypolicyviolation", e => window.violations.push([e.violatedDirective, e.blockedURI]));
    window.Module = {
      arguments: location.search === "?sdl" ? ["--sdl"] : [],
      print: text => window.output.push(text),
      printErr: text => window.output.push(text),
    };
    // A different application's saves must not appear in this game's list.
    localStorage.setItem("lantern:Other:saves/another", "ffff");
    localStorage.setItem(app + 'saves/完了,"é"', "00");
    if (location.search === "?invalid") localStorage.setItem(file, "0z");
    if (location.search === "?denied") {
      Object.defineProperty(window, "localStorage", {
        get() { throw new DOMException("Blocked", "SecurityError"); },
      });
    }
    if (location.search === "?quota") {
      Storage.prototype.setItem = () => { throw new DOMException("Full", "QuotaExceededError"); };
    }
  }, { app, file });
  for (const n of [1, 2]) {
    if (n === 1) await page.goto(origin);
    else await page.reload();
    await page.waitForFunction(() => window.output.some(line => line.includes("notes/journal.txt")));
    const report = await page.evaluate(() => ({
      lines: window.output, bytes: Object.fromEntries(Object.entries(localStorage)),
      violations: window.violations,
    }));
    assert.deepEqual(report.violations, []);
    assert.deepEqual(report.lines, [
      "Visit " + n + ", 4 bytes in saves/夜/slot-1", "saves:", "  saves/quick.txt",
      "  saves/夜/slot-1", '  saves/完了,"é"', "notes:", "  notes/journal.txt",
    ]);
    assert.equal(report.bytes[app + "app_state/saving"], undefined);
    assert.equal(report.bytes[file], hex("fullscreen=true\nscale=4\nvisits=" + n + "\n"));
    assert.equal(report.bytes[app + "saves/夜/slot-1"], "000180ff");
    assert.equal(report.bytes[app + "saves/quick.txt"], hex("snapshot_version 1\n"));
    assert.equal(report.bytes["lantern:Other:saves/another"], "ffff");
    assert.deepEqual(errors, []);
  }
  // SDL's generic browser provider lives in Emscripten's virtual
  // filesystem. Reloading the page creates a fresh one. The default
  // localStorage save should still contain exactly two visits.
  for (const first of [true, false]) {
    if (first) await page.goto(origin + "/?sdl");
    else await page.reload();
    await page.waitForFunction(() => window.output.some(line => line.includes("notes/journal.txt")));
    const report = await page.evaluate(() => ({
      lines: window.output, bytes: Object.fromEntries(Object.entries(localStorage)),
      violations: window.violations,
    }));
    assert.deepEqual(report.violations, []);
    assert.deepEqual(report.lines, [
      "Visit 1, 4 bytes in saves/夜/slot-1", "saves:", "  saves/quick.txt",
      "  saves/夜/slot-1", "notes:", "  notes/journal.txt",
    ]);
    assert.equal(report.bytes[file], hex("fullscreen=true\nscale=4\nvisits=2\n"));
    assert.deepEqual(errors, []);
  }
  console.log("Temporary SDL storage and persistent browser saves stayed separate");
  if (files.has("/queue")) {
    await page.goto(origin + "/queue");
    await page.waitForFunction(() => window.output.length > 0);
    const ready = await page.evaluate(() => ({ lines: window.output, violations: window.violations }));
    assert.deepEqual(ready.violations, []);
    assert.deepEqual(ready.lines, ["Scene ready with 2x1 pixels and 12000 audio frames at 48000 Hz"]);
    assert.deepEqual(errors, []);
    console.log("Queued PNG and WAVE assets decoded from the virtual filesystem");
  }
  for (const [mode, message] of [
    ["denied", "browser localStorage is unavailable"],
    ["quota", "browser storage quota exceeded"],
    ["invalid", "storage hex payload contains invalid digits"],
  ]) {
    await page.goto(origin + "/?" + mode);
    await page.waitForFunction(msg => window.output.some(line => line.includes(msg)), message);
    assert.deepEqual(await page.evaluate(() => window.violations), []);
    assert.deepEqual(errors, []);
  }
  console.log("Binary saves, Unicode keys, application isolation, reload and storage errors passed");
} finally {
  await browser.close();
}
