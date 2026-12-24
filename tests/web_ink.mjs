// Run the browser example in isolation. No display server,
// pressure sensor, touch device, network or application debug API required.
import { openExample, resetGraphics } from "./browser-example.mjs";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { setTimeout as delay } from "node:timers/promises";

const stock = process.argv.includes("--stock");
const [source, output] = process.argv.slice(2).filter(arg => arg !== "--stock");
if (!source) throw new Error("Usage: node tests/web_ink.mjs DIRECTORY_OR_HTML [capture.png] [--stock]");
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
  await openExample(page, source, "rustv_ink", errors);
  const canvas = page.locator("#canvas");
  const paper = [249, 246, 235], teal = [0, 132, 120], orange = [227, 85, 53], navy = [23, 35, 53];

  // WebGL may discard the drawing buffer after presenting it. Sample the
  // composited screenshot in the same logical coordinates as the example.
  async function check(samples) {
    let colors;
    const end = Date.now() + 30_000;
    do {
      assert.deepEqual(errors, []);
      const image = (await canvas.screenshot()).toString("base64");
      colors = await page.evaluate(async ({ image, samples }) => {
        const png = Uint8Array.from(atob(image), c => c.charCodeAt(0));
        const bmp = await createImageBitmap(new Blob([png], { type: "image/png" }));
        const ctx = document.createElement("canvas").getContext("2d");
        const colors = samples.map(([x, y]) => {
          ctx.drawImage(bmp, Math.floor(x * bmp.width / 640), Math.floor(y * bmp.height / 360),
            1, 1, 0, 0, 1, 1);
          return [...ctx.getImageData(0, 0, 1, 1).data].slice(0, 3);
        });
        bmp.close();
        return colors;
      }, { image, samples });
      if (colors.every((rgb, i) => rgb.every((v, j) => Math.abs(v - samples[i][2][j]) <= 2))) return;
      await delay(100);
    } while (Date.now() < end);
    assert.deepEqual(colors, samples.map(sample => sample[2]));
  }

  await check([[8, 8, navy], [128, 128, paper]]);
  const gesture = (type, x) => canvas.evaluate((surface, [type, x]) => {
    const rect = surface.getBoundingClientRect();
    for (const [pointerId, y, pressure] of [[11, 128, 0.125], [29, 212, 0.875]]) {
      const up = type === "pointerup";
      surface.dispatchEvent(new PointerEvent(type, {
        pointerId, pointerType: "touch", bubbles: true, cancelable: true,
        button: type === "pointermove" ? -1 : 0, buttons: up ? 0 : 1, pressure: up ? 0 : pressure,
        clientX: rect.left + x * rect.width / 640, clientY: rect.top + y * rect.height / 360,
      }));
    }
  }, [type, x]);
  await gesture("pointerdown", 76);
  await check([[76, 128, teal], [76, 212, orange]]);
  await gesture("pointermove", 210);
  // Stock SDL 3.4.14 reports maximum pressure for both fingers.
  const strokes = [[128, 128, teal], [128, 134, stock ? teal : paper],
    [128, 212, orange], [128, 218, orange]];
  await check(strokes);
  await gesture("pointerup", 210);
  // Resize an idle picture. Reapplying its logical resolution clears the
  // canvas even when the before and after dimensions are the same.
  await check(strokes);
  for (const [width, height] of [[390, 844], [780, 360], [1000, 740]]) {
    await page.setViewportSize({ width, height });
    await check([[128, 128, teal], [128, 212, orange], [231, 161, paper]]);
  }
  console.log("Both strokes survived portrait and landscape without new input.");
  if (!stock) {
    // No input or replay requests a new frame here. The renderer reset
    // alone should bring back the paper and both pressure-sensitive lines.
    await resetGraphics(page);
    await check(strokes);
    console.log("The idle canvas recovered both lines after WebGL restoration.");
  }
  await page.keyboard.press("r");
  await check(strokes);
  if (output) await page.screenshot({ path: output });
  const box = await canvas.boundingBox();
  await page.touchscreen.tap(box.x + 570 * box.width / 640, box.y + 26 * box.height / 360);
  await check([[128, 128, paper], [128, 212, paper]]);
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
  await check([[320, 180, navy]]);
  await page.keyboard.press("c");
  await check([[320, 180, paper]]);
  const dropColor = async value => {
    assert.equal(await canvas.evaluate((target, color) => {
      const dataTransfer = new DataTransfer();
      dataTransfer.setData("text/plain", color);
      const event = new Event("drop", { cancelable: true });
      Object.defineProperty(event, "dataTransfer", { value: dataTransfer });
      return target.dispatchEvent(event);
    }, value), false);
  };
  const blue = [24, 183, 242], coral = [255, 111, 56];
  await dropColor("  #18b7F2\n");
  await check([[346, 26, blue]]);
  await page.mouse.click(box.x + box.width / 4, box.y + box.height / 2);
  await check([[160, 180, blue]]);
  await dropColor("#ff6f38");
  await check([[346, 26, coral]]);
  await dropColor("unrelated text");
  await page.mouse.click(box.x + box.width * 3 / 4, box.y + box.height / 2);
  const colors = [[160, 180, blue], [480, 180, coral]];
  await check(colors);
  await page.keyboard.press("r");
  await check(colors);
  await page.keyboard.press("c");
  await check([[160, 180, paper], [480, 180, paper], [320, 27, teal]]);
  console.log("Dropped text changed two brush colors and replay preserved both.");
  if (!stock) {
    // Reject the replacement shaders after a second reset. Verify the
    // engine reports permanent loss rather than retrying every frame.
    await page.evaluate(() => {
      const element = document.getElementById("canvas");
      const gl = element.getContext("webgl2") || element.getContext("webgl");
      const get = gl.getShaderParameter;
      gl.getShaderParameter = function (shader, parameter) {
        if (parameter === gl.COMPILE_STATUS) return false;
        return get.call(this, shader, parameter);
      };
    });
    const failed = page.waitForEvent("console", message =>
      message.text().includes("Lantern browser loop failed: SDL lost the software presentation device"));
    await Promise.all([resetGraphics(page), failed]);
    assert.ok(await canvas.evaluate(element =>
      element.dispatchEvent(new Event("webglcontextlost", { cancelable: true }))),
    "device loss did not release the SDL renderer");
    console.log("Permanent device loss stopped the loop and released the renderer.");
  }
  assert.deepEqual(errors, []);
  console.log("Lantern Ink rendered", stock ? "constant pressure" : "two pressure widths",
    "and accepted touch, mouse and keyboard controls.");
} finally {
  await browser.close();
}
