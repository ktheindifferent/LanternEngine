// Verify the animated model through the WebGL 2 canvas and API. The demo
// exposes no test hooks. Playwright supplies ordinary keyboard and touch input.
import assert from "node:assert/strict";
import { writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { join } from "node:path";
import { openExample, resetGraphics } from "./browser-example.mjs";

const [source, captures] = process.argv.slice(2);
if (!source) throw new Error("Usage: node tests/web_model.mjs DIRECTORY_OR_HTML [CAPTURES]");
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
  page.on("pageerror", error => { errors.push(error.message); console.error(error.message); });
  page.on("console", m => {
    if (m.type() === "error") errors.push(m.text());
    if (m.type() === "error" || /WebGL|INVALID_/.test(m.text())) console.log(m.text());
  });
  await page.addInitScript(() => {
    const api = WebGL2RenderingContext.prototype;
    const counts = window.modelLog = {
      color: "", depth: "", poses: 0, textures: 0, deleted: 0,
      buffers: 0, retired: 0, failures: [], uv: [],
    };
    const report = console.error;
    console.error = (...args) => {
      counts.failures.push(args.join(" "));
      report.apply(console, args);
    };
    const observe = (name, callback) => {
      const original = api[name];
      api[name] = function (...args) {
        callback(...args);
        return original.apply(this, args);
      };
    };
    const channels = new WeakSet();
    const location = api.getUniformLocation;
    api.getUniformLocation = function (program, name) {
      const loc = location.call(this, program, name);
      if (loc && name === "u_model_uv") channels.add(loc);
      return loc;
    };
    observe("uniform4i", (loc, ...values) => {
      if (channels.has(loc)) counts.uv = values;
    });
    let pass = "color";
    const draw = letter => { counts[pass] = counts[pass].slice(-14) + letter; };
    observe("bindFramebuffer", (_, target) => { pass = target ? "depth" : "color"; });
    observe("drawElementsInstanced", () => draw("s"));
    observe("drawElements", () => draw("i"));
    observe("drawArrays", (_mode, _first, count) => { if (count === 6) draw("a"); });
    observe("texSubImage2D", (_t, _level, _x, _y, _w, _h, _fmt, type) => {
      if (type === api.FLOAT) counts.poses++;
    });
    observe("createTexture", () => counts.textures++);
    observe("deleteTexture", () => counts.deleted++);
    observe("createBuffer", () => counts.buffers++);
    observe("deleteBuffer", () => counts.retired++);
  });
  const canvas = page.locator("#canvas");
  const state = () => page.evaluate(() => {
    const gl = document.getElementById("canvas").getContext("webgl2");
    return { ...window.modelLog, error: gl.getError() };
  });
  async function advance() {
    const before = await state();
    assert.equal(before.error, 0);
    assert.deepEqual(before.failures, []);
    await page.waitForFunction(n => window.modelLog.poses > n || window.modelLog.failures.length,
      before.poses + 1, { timeout: 90_000 });
  }
  async function press(key) {
    await page.keyboard.down(key);
    try { await advance(); }
    finally { await page.keyboard.up(key); }
    await advance();
  }
  async function sample(name) {
    const shot = await canvas.screenshot({ timeout: 90_000 });
    if (captures) await writeFile(join(captures, (low ? "low-" : "full-") + name + ".png"), shot);
    const colors = await page.evaluate(async encoded => {
      const blob = Uint8Array.from(atob(encoded), c => c.charCodeAt(0));
      const bitmap = await createImageBitmap(new Blob([blob], { type: "image/png" }));
      const canvas = document.createElement("canvas");
      canvas.width = 640;
      canvas.height = 360;
      const context = canvas.getContext("2d");
      context.drawImage(bitmap, 0, 0, 640, 360);
      bitmap.close();
      const data = context.getImageData(0, 0, 640, 360).data;
      const pixel = (x, y) => {
        const offset = 4 * (640 * y + x);
        return Array.from(data.subarray(offset, offset + 3));
      };
      let left = 640, right = 0, top = 360, bottom = 0, area = 0, gold = 0;
      for (let y = 44; y < 316; y++) for (let x = 170; x < 470; x++) {
        const [r, g, b] = pixel(x, y);
        if (r > b + 45 && g > b + 30 && r > 130) gold++;
        if (r < g + 45 || r < b + 55) continue;
        left = Math.min(left, x);
        right = Math.max(right, x);
        top = Math.min(top, y);
        bottom = Math.max(bottom, y);
        area++;
      }
      const knob = [];
      for (let x = 165; x <= 500; x++) {
        const [r, g, b] = pixel(x, 21);
        if (r > 190 && g > 180 && r > b + 18) knob.push(x);
      }
      const cursor = (knob[0] + knob.at(-1)) / 2;
      return { left, right, top, bottom, area, gold, cursor, star: pixel(320, 177),
        cloth: pixel(358, 210), cut: pixel(320, 111) };
    }, shot.toString("base64"));
    assert.deepEqual(errors, []);
    return colors;
  }
  try {
    await openExample(page, source, "native_model", errors, "?low=" + Number(low));
    await page.waitForFunction(() => window.modelLog.poses > 1 || window.modelLog.failures.length,
      null, { timeout: 90_000 });
    const initial = await state();
    assert.equal(initial.error, 0);
    assert.deepEqual(initial.failures, []);
    await sample("motion");
    // Measure the actual player on the timeline. Exercise the same rendering
    // and input path with a finger, a mouse drag and the keyboard.
    const bounds = await canvas.boundingBox();
    const point = (x, y) => [bounds.x + x * bounds.width / 640, bounds.y + y * bounds.height / 360];
    async function tap(x, y) {
      await page.touchscreen.tap(...point(x, y));
      await advance();
    }
    await press("p");
    const paused = await sample("paused");
    await advance();
    assert.deepEqual(await sample("held"), paused, "pause must hold the pose");
    await tap(178, 21);
    const start = await sample("start");
    assert.ok(Math.abs(start.cursor - 178) <= 2, JSON.stringify(start));
    await press("ArrowRight");
    const step = await sample("stepped");
    assert.notDeepEqual([step.area, step.gold], [start.area, start.gold]);
    await advance();
    assert.deepEqual(await sample("stepped-held"), step);
    await press("ArrowLeft");
    await page.mouse.move(...point(234, 21));
    await page.mouse.down();
    await advance();
    await page.mouse.move(...point(415, 186), { steps: 4 });
    await advance();
    await page.mouse.up();
    await advance();
    const scrubbed = await sample("scrubbed");
    assert.ok(Math.abs(scrubbed.cursor - 415) <= 3, JSON.stringify(scrubbed));
    await advance();
    assert.deepEqual(await sample("scrubbed-held"), scrubbed, "release must hold the seek");
    await tap(319, 340); // Reverse.
    let rewound;
    for (let i = 0; i < 15; i++) {
      await advance();
      rewound = await sample("rewind");
      if (rewound.cursor < scrubbed.cursor - 1) break;
    }
    assert.ok(rewound.cursor < scrubbed.cursor - 1, JSON.stringify(rewound));
    await tap(190, 340); // Pause.
    const stopped = await sample("stopped");
    await advance();
    assert.deepEqual(await sample("still"), stopped);
    await press("r");
    await tap(62, 340); // Cycle to rest.
    const rest = await sample("rest");
    await press("Space");
    const joint = await sample("joint");
    await tap(445, 340);
    const mirror = await sample("mirror");
    await press("f");
    await canvas.tap();
    await advance();
    const morph = await sample("morph");
    const before = await state();
    await tap(580, 340);
    const blue = await sample("cutout");
    const changed = await state();
    await press("t");
    const back = await sample("restored");
    const end = await state();
    function order(snapshot, expected) {
      assert.ok(snapshot.color.endsWith(expected), JSON.stringify(snapshot));
      if (low) assert.equal(snapshot.depth, "");
      else assert.ok(snapshot.depth.endsWith(expected), JSON.stringify(snapshot));
      assert.equal(snapshot.error, 0);
      assert.deepEqual(snapshot.failures, []);
    }
    order(initial, "sis");
    order(before, "sis");
    order(changed, "sas");
    order(end, "sis");
    assert.deepEqual(before.uv, [1, 0, 0, 1]);
    assert.deepEqual(changed.uv, [1, 0, 0, 0]);
    assert.deepEqual(end.uv, before.uv);

    // A UV1 print over opaque cloth, with a fixed lower hem and a hinged top.
    const gold = ([r, g, b]) => r > b + 45 && g > b + 30 && r > 130;
    assert.ok(gold(rest.star) && rest.gold > 2100, "UV1 print must be visible");
    assert.ok(rest.cloth[0] > rest.cloth[1] + 70 && rest.area > 12000);
    assert.ok(joint.top < rest.top - 8 && joint.left < rest.left - 15);
    assert.ok(Math.abs(joint.bottom - rest.bottom) <= 2);
    assert.ok(Math.abs(joint.left + mirror.right - 639) <= 3);
    assert.ok(Math.abs(joint.right + mirror.left - 639) <= 3);
    assert.ok(Math.abs(mirror.area - joint.area) < joint.area * 0.04);
    assert.ok(morph.area > rest.area * 1.17 && morph.right > rest.right + 15);
    assert.ok(morph.left < rest.left - 15 && gold(morph.star));
    assert.ok(blue.cloth[2] > blue.cloth[0] + 70 && blue.area < 100);
    assert.ok(blue.cut[1] + 55 < blue.cloth[1] && blue.cut[2] + 50 < blue.cloth[2]);
    assert.ok(gold(blue.star) && blue.gold > 1400, "retain print after geometry replacement");
    assert.deepEqual(back, morph, "restoring handles must restore the same banner");

    // Pose updates reuse the same objects. T replaces the model and print
    // under the original handles and must retire the old GPU allocations.
    assert.ok(before.poses > initial.poses + 6);
    for (const field of ["textures", "buffers", "deleted", "retired"]) {
      assert.equal(before[field], initial[field], field);
    }
    assert.ok(changed.deleted >= before.deleted + 2);
    assert.ok(changed.retired >= before.retired + 2);
    assert.ok(end.deleted >= changed.deleted + 2);
    assert.ok(end.retired > changed.retired);
    assert.equal(end.textures - end.deleted, initial.textures - initial.deleted);
    assert.equal(end.buffers - end.retired, initial.buffers - initial.retired);
    // Do not reload. First restore the frozen pose, then change the print
    // while GL is unavailable. Both paths must rebuild all resources.
    for (const [key, expected, orderAfter] of [[null, back, "sis"], ["t", blue, "sas"]]) {
      const poses = (await state()).poses;
      await resetGraphics(page, key);
      await page.waitForFunction(n => window.modelLog.poses > n + 2 || window.modelLog.failures.length,
        poses, { timeout: 60_000 });
      const resumed = await state();
      order(resumed, orderAfter);
      assert.deepEqual(await sample(key ? "reset-input" : "reset"), expected);
      // The second print uses non-indexed geometry and one fewer buffer.
      const baseline = key ? changed : end;
      assert.equal(resumed.textures - resumed.deleted, baseline.textures - baseline.deleted);
      assert.equal(resumed.buffers - resumed.retired, baseline.buffers - baseline.retired);
    }
    console.log("Wind Study", low ? "low" : "full", end.poses, "pose updates");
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
  await verify(true);
  await verify(false);
} finally {
  await browser.close();
}
