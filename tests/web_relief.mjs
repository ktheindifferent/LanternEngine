// Read the presented canvas. No hooks into the height function or its state.
import { openExample } from "./browser-example.mjs";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { setTimeout as delay } from "node:timers/promises";

const [source, capture] = process.argv.slice(2);
if (!source) throw new Error("Usage: node tests/web_relief.mjs DIRECTORY_OR_HTML [capture.png]");
const { chromium, firefox } = createRequire(import.meta.url)("playwright");
const headless = process.env.LANTERN_HEADFUL !== "1";
const browser = process.env.LANTERN_BROWSER === "firefox"
  ? await firefox.launch({ headless })
  : await chromium.launch({ headless, executablePath: process.env.CHROMIUM || undefined,
    args: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--disable-dev-shm-usage"] });

try {
  const page = await browser.newPage({
    hasTouch: true, viewport: { width: 1000, height: 740 }, serviceWorkers: "block",
  });
  const errors = [];
  page.on("pageerror", e => errors.push(e.message));
  page.on("console", m => { if (m.type() === "error") console.error(m.text()); });
  await openExample(page, source, "rustv_relief", errors);
  const canvas = page.locator("#canvas");
  async function read() {
    assert.deepEqual(errors, []);
    const png = (await canvas.screenshot()).toString("base64");
    return page.evaluate(async data => {
      const bytes = Uint8Array.from(atob(data), c => c.charCodeAt(0));
      const image = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
      const layer = document.createElement("canvas");
      layer.width = 800;
      layer.height = 450;
      const ctx = layer.getContext("2d", { willReadFrequently: true });
      ctx.drawImage(image, 0, 0, 800, 450);
      image.close();
      const pixels = ctx.getImageData(0, 0, 800, 450).data;
      const at = (x, y) => (y * 800 + x) * 4;
      let lit = 0, land = 0, hash = 0;
      for (let n = 0; n <= 10; n++) {
        if (pixels[at(382 + n * 14, 408) + 1] > 160) lit++;
      }
      for (let y = 80; y < 371; y += 4) {
        for (let x = 130; x < 670; x += 4) {
          const i = at(x, y);
          if (pixels[i + 1] > 116) land++;
          hash = (Math.imul(hash, 31) + pixels[i] * 256 + pixels[i + 1]) >>> 0;
        }
      }
      return { lit, land, hash };
    }, png);
  }

  async function waitFor(label, predicate) {
    const end = Date.now() + 45000;
    let sample;
    do {
      sample = await read();
      if (predicate(sample)) return sample;
      await delay(90);
    } while (Date.now() < end);
    throw new Error(label + " failed at " + JSON.stringify(sample));
  }

  const start = await waitFor("first scene", s => s.lit === 4 && s.land > 700);
  if (capture) await canvas.screenshot({ path: capture });
  const bounds = await canvas.boundingBox();
  const point = (x, y) => [bounds.x + bounds.width * x / 800, bounds.y + bounds.height * y / 450];
  await page.mouse.move(...point(350, 230));
  await page.mouse.down();
  await page.mouse.move(...point(500, 245), { steps: 5 });
  await waitFor("orbit", s => s.hash !== start.hash && s.land > 700 && s.lit === 4);
  await page.mouse.up();
  await page.keyboard.press("r");
  await waitFor("camera reset", s => s.hash === start.hash);
  await page.mouse.click(...point(556, 408));
  await waitFor("raise water", s => s.lit === 5 && s.hash !== start.hash);
  await page.keyboard.press("ArrowDown");
  await waitFor("restore shore", s => s.lit === 4 && s.hash === start.hash);
  await page.touchscreen.tap(...point(688, 407));
  const next = await waitFor("next island", s => s.lit === 4 && s.hash !== start.hash && s.land > 700);
  await page.keyboard.press("Space");
  await waitFor("keyboard island", s => s.hash !== next.hash && s.hash !== start.hash && s.land > 700);
  for (const [width, height] of [[390, 844], [760, 360]]) {
    await page.setViewportSize({ width, height });
    await waitFor("resize", s => s.lit === 4 && s.land > 700);
  }
  assert.deepEqual(errors, []);
  console.log("Relief orbit, reset, tide, touch, keyboard and resizing passed");
} finally {
  await browser.close();
}
