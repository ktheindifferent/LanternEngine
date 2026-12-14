// Compare WebGL readbacks in the RustV chart using the same data and
// assertions as the desktop test. Only the two generated files are served.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { join } from "node:path";

const [source] = process.argv.slice(2);
if (!source) throw new Error("Usage: node tests/web_materials.mjs EXAMPLES_DIRECTORY");
const entry = join(source, "rustv_materials");
const files = new Map([
  ["/", { contentType: "text/html", body: `<!doctype html>
    <link rel="icon" href="data:,">
    <canvas id="canvas"></canvas>
    <script>
      window.result = "";
      window.Module = {
        canvas: document.getElementById("canvas"),
        print(text) {
          if (text.startsWith("Matched ")) window.result = text;
        },
        onRuntimeInitialized() {
          if (window.Module._lantern_browser_configure?.(0) !== 1) {
            window.result = "Cannot enable all five PBR texture slots";
          }
        },
        onAbort() { window.result = "Runtime aborted"; }
      };
    </script>
    <script src="rustv_materials.js"></script>` }],
  ["/rustv_materials.js", { contentType: "text/javascript", body: await readFile(entry + ".js") }],
  ["/rustv_materials.wasm", { contentType: "application/wasm", body: await readFile(entry + ".wasm") }],
]);
const { chromium, firefox } = createRequire(import.meta.url)("playwright");
const headless = process.env.LANTERN_HEADFUL !== "1";
const browser = process.env.LANTERN_BROWSER === "firefox"
  ? await firefox.launch({ headless })
  : await chromium.launch({ headless, executablePath: process.env.CHROMIUM || undefined,
    args: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--disable-dev-shm-usage"] });
try {
  const page = await browser.newPage({ viewport: { width: 512, height: 256 }, serviceWorkers: "block" });
  const errors = [];
  page.on("pageerror", error => { console.error(error.message); errors.push(error.message); });
  page.on("console", message => {
    if (message.type() === "error") {
      console.error(message.text());
      errors.push(message.text());
    }
  });
  await page.route("**/*", route => {
    const url = new URL(route.request().url());
    const file = files.get(url.pathname);
    if (url.origin === "https://lantern.test" && file) return route.fulfill(file);
    errors.push(url.href);
    return route.abort();
  });
  await page.goto("https://lantern.test/");
  await page.waitForFunction(() => window.result, undefined, { timeout: 120_000 });
  const result = await page.evaluate(() => window.result);
  assert.deepEqual(errors, []);
  assert.equal(result, "Matched 32 PBR texture selections with and without shadows");
  console.log(result);
} finally {
  await browser.close();
}
