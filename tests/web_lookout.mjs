// Exercise GraphicsSubmission through WebGL 2 with and without detail maps.
import { openExample, resetGraphics } from "./browser-example.mjs";
import assert from "node:assert/strict";
import { writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";

const [source, captures] = process.argv.slice(2);
if (!source) throw new Error("Usage: node tests/web_lookout.mjs DIRECTORY_OR_HTML [CAPTURES]");
const { chromium, firefox } = createRequire(import.meta.url)("playwright");
const headless = process.env.LANTERN_HEADFUL !== "1";
const browser = process.env.LANTERN_BROWSER === "firefox"
  ? await firefox.launch({ headless })
  : await chromium.launch({ headless, executablePath: process.env.CHROMIUM || undefined,
    args: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--disable-dev-shm-usage"] });

async function verify(low) {
  const page = await browser.newPage({
    hasTouch: true, viewport: { width: 980, height: 704 }, serviceWorkers: "block",
  });
  const errors = [];
  page.on("pageerror", e => { errors.push(e.message); console.error(e.message); });
  page.on("console", m => {
    if (m.type() === "error" || /WebGL|INVALID_/.test(m.text())) console.log(m.text());
  });
  await page.addInitScript(disableFloat => {
    const open = HTMLCanvasElement.prototype.getContext;
    HTMLCanvasElement.prototype.getContext = function(type, attributes, ...args) {
      const gl = open.call(this, type, attributes, ...args);
      if (gl && this.id === "canvas" && type === "webgl2" && attributes && !window.lookoutContext) {
        window.lookoutContext = {
          requested: attributes.powerPreference,
          retain: attributes.preserveDrawingBuffer,
          retained: gl.getContextAttributes().preserveDrawingBuffer,
        };
      }
      return gl;
    };
    const api = WebGL2RenderingContext.prototype;
    const counts = { allocated: 0, freed: 0, surfaces: [], draws: 0, errors: [] };
    const report = console.error;
    console.error = (...args) => {
      counts.errors.push(args.join(" "));
      report.apply(console, args);
    };
    if (disableFloat) {
      const extensions = api.getSupportedExtensions;
      api.getSupportedExtensions = function () {
        return extensions.call(this).filter(name => !/EXT_color_buffer_float$/i.test(name));
      };
    }
    const observe = (name, count) => {
      const original = api[name];
      api[name] = function (...args) {
        count(...args);
        return original.apply(this, args);
      };
    };
    observe("createFramebuffer", () => counts.allocated++);
    observe("deleteFramebuffer", () => counts.freed++);
    observe("texStorage2D", (_target, _levels, format, w, h) => counts.surfaces.push([w, h, format]));
    observe("drawElementsInstanced", () => counts.draws++);
    window.cameraCounts = counts;
  }, low);
  const canvas = page.locator("#canvas");
  const capture = async name => {
    const image = await canvas.screenshot({ timeout: 90_000 });
    if (captures) await writeFile(join(captures, (low ? "low-" : "full-") + name + ".png"), image);
    return image;
  };
  const state = () => page.evaluate(() => {
    const gl = document.getElementById("canvas").getContext("webgl2");
    return { ...window.cameraCounts, error: gl.getError() };
  });
  const until = (test, value = null) => page.waitForFunction(test, value, { timeout: 60_000 });
  try {
    await openExample(page, source, "rustv_lookout", errors, "?low=" + Number(low));
    await until(() => window.cameraCounts.draws > 12 || window.cameraCounts.errors.length > 0);
    assert.deepEqual(errors, []);
    console.log(low ? "Low" : "Full", await state());
    const options = await page.evaluate(() => window.lookoutContext);
    if (process.env.LANTERN_WEBGL_OPTIONS === "1") {
      assert.deepEqual(options, {
        requested: low ? "low-power" : "high-performance",
        retain: !low, retained: !low,
      });
    }
    console.log("WebGL window", options);
    assert.deepEqual(await page.evaluate(() => window.cameraCounts.errors), []);
    const sample = async (name, expected) => {
      const end = Date.now() + 45_000;
      let values;
      do {
        const shot = await capture(name);
        values = await page.evaluate(async encoded => {
          const png = Uint8Array.from(atob(encoded), ch => ch.charCodeAt(0));
          const bitmap = await createImageBitmap(new Blob([png], { type: "image/png" }));
          const image = document.createElement("canvas");
          image.width = 640;
          image.height = 360;
          const ctx = image.getContext("2d");
          ctx.drawImage(bitmap, 0, 0, 640, 360);
          bitmap.close();
          const read = (x, y) => Array.from(ctx.getImageData(x, y, 1, 1).data).slice(0, 3);
          // The sky and water are on opposite edges and never covered by
          // the sails. A flipped feed or an expired override fails here.
          return [read(58, 94), read(578, 94), read(61, 268), read(575, 268)];
        }, shot.toString("base64"));
        const label = ([r, g, b]) => r > b + 50 && r > g + 15 ? "sunrise"
          : b > r + 60 && b > g + 20 ? "evening"
          : g > r + 35 && b > r + 35 ? "water" : "neutral";
        if (values.map(label).join() === expected.join()) {
          console.log(name, JSON.stringify(values));
          return values;
        }
        await delay(80);
      } while (Date.now() < end);
      assert.fail(name + " expected " + expected + ", got " + JSON.stringify(values));
    };
    const draw = async () => {
      const initial = await state();
      assert.equal(initial.error, 0);
      await until(before => window.cameraCounts.draws > before + 16, initial.draws);
    };
    const key = async code => {
      await page.keyboard.down(code);
      try { await draw(); }
      finally { await page.keyboard.up(code); }
      await draw();
    };
    async function checkTargets(allocated, freed) {
      const counts = await state();
      assert.equal(counts.error, 0);
      assert.equal(counts.allocated, allocated);
      assert.equal(counts.freed, freed);
      assert.deepEqual(counts.errors, []);
    }
    const forward = ["sunrise", "evening", "water", "water"];
    const reverse = ["evening", "sunrise", "water", "water"];
    await sample("start", forward);
    await checkTargets(2, 0);
    await key("Space");
    await sample("swap", reverse);
    await checkTargets(2, 0);
    await key("r");
    await sample("resize", reverse);
    await checkTargets(4, 2);
    assert.deepEqual((await state()).surfaces.map(s => s.slice(0, 2)), [
      [384, 288], [384, 288], [96, 72], [96, 72],
    ]);
    if (low) {
      const formats = (await state()).surfaces.map(s => s[2]);
      assert.deepEqual(formats, Array(4).fill(0x8058)); // RGBA8
    }
    await key("f");
    const fallback = await sample("fallback", Array(4).fill("neutral"));
    // The two off-center samples on each panel lie on different squares.
    // Missing the emissive map would leave a blank white panel here.
    assert.ok(fallback[0][1] > fallback[2][1] + 35, "missing albedo checkerboard");
    assert.ok(fallback[3][1] > fallback[1][1] + 35, "missing emissive checkerboard");
    await checkTargets(4, 4);
    await key("f");
    await sample("resume", reverse);
    await checkTargets(6, 4);
    await canvas.tap();
    await sample("tap", forward);
    await checkTargets(6, 4);
    await resetGraphics(page, "Space");
    await draw();
    await sample("reset", reverse);
    await checkTargets(8, 6);
    const surfaces = (await state()).surfaces;
    assert.deepEqual(surfaces.slice(-2), surfaces.slice(-4, -2), "sampling format changed on restore");
    console.log((low ? "Low" : "Full") + " detail camera sampling, replacement and recovery passed");
    assert.deepEqual(errors, []);
  } catch (error) {
    console.error(await state(), errors);
    if (captures) await page.screenshot({ path: join(captures, "failure.png") });
    throw error;
  } finally {
    await page.close();
  }
}

try {
  await verify(false);
  await verify(true);
} finally {
  await browser.close();
}
