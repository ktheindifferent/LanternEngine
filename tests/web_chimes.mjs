// Play the built example. Capture SDL's output after it fills Web Audio,
// without opening a microphone or relying on an instrument debug API.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { openExample } from "./browser-example.mjs";

const [source, screenshot] = process.argv.slice(2);
if (!source) throw new Error("Usage: node tests/web_chimes.mjs DIRECTORY_OR_HTML [capture.png]");
const { chromium, firefox } = createRequire(import.meta.url)("playwright");
const headless = process.env.LANTERN_HEADFUL !== "1";
const browser = process.env.LANTERN_BROWSER === "firefox"
  ? await firefox.launch({ headless })
  : await chromium.launch({ headless, executablePath: process.env.CHROMIUM || undefined,
    args: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--disable-dev-shm-usage"] });

try {
  const page = await browser.newPage({
    viewport: { width: 1080, height: 750 }, hasTouch: true, serviceWorkers: "block",
  });
  const errors = [];
  page.on("pageerror", e => errors.push(e.message));
  page.on("console", m => { if (m.type() === "error") console.error(m.text()); });
  await openExample(page, source, "rustv_chimes", errors);
  const wait = (fn, value) => page.waitForFunction(fn, value, { timeout: 60_000 });
  await wait(() => window.Module?.SDL3?.audio_playback?.scriptProcessorNode);
  const rate = await page.evaluate(() => {
    const { audioContext, audio_playback } = window.Module.SDL3;
    const meter = window.meter = { invalid: 0, frames: 0, last: 0, left: [], right: [] };
    audio_playback.scriptProcessorNode.addEventListener("audioprocess", ({ outputBuffer }) => {
      if (outputBuffer.numberOfChannels !== 2) { meter.invalid++; return; }
      const left = outputBuffer.getChannelData(0);
      const right = outputBuffer.getChannelData(1);
      for (let i = 0; i < left.length; i++) {
        meter.frames++;
        const level = Math.max(Math.abs(left[i]), Math.abs(right[i]));
        if (!Number.isFinite(level) || level > 1) meter.invalid++;
        if (level <= 0.0001) continue;
        meter.last = meter.frames;
        if (meter.left.length < outputBuffer.sampleRate / 20) {
          meter.left.push(left[i]);
          meter.right.push(right[i]);
        }
      }
    });
    return audioContext.sampleRate;
  });
  const canvas = page.locator("#canvas");
  const box = await canvas.boundingBox();
  const x = n => box.x + n * box.width / 768;
  const y = n => box.y + n * box.height / 432;
  await page.mouse.click(x(55), y(49)); // user activation outside the bars
  await wait(rate => window.meter.frames > rate / 10, rate);
  if (screenshot) await page.screenshot({ path: screenshot });

  function amplitude(samples, hz) {
    let a = 0, b = 0;
    samples.forEach((v, i) => {
      const phase = i * 2 * Math.PI * hz / rate;
      a += v * Math.cos(phase);
      b += v * Math.sin(phase);
    });
    return Math.hypot(a, b) / samples.length;
  }

  async function strike(input, expected, louder) {
    await page.evaluate(() => {
      window.meter.left = [];
      window.meter.right = [];
    });
    await input();
    await wait(rate => window.meter.left.length >= rate / 20, rate);
    const { left, right } = await page.evaluate(() => window.meter);
    const a = amplitude(left, expected), b = amplitude(right, expected);
    console.log(expected, "Hz", Math.round(a * 1000), Math.round(b * 1000));
    assert.ok(a > 0.015 && b > 0.015, "missing fundamental");
    assert.ok(louder === "left" ? a > b * 1.25 : b > a * 1.25, "pan");
    // Detect the end of the note on the playback clock, even on a slow host.
    await wait(rate => window.meter.frames - window.meter.last > rate / 4, rate);
  }
  await strike(() => page.mouse.click(x(83), y(180)), 261.626, "left");
  await strike(() => page.keyboard.press("k"), 659.255, "right");
  await strike(() => page.touchscreen.tap(x(169), y(180)), 293.665, "left");
  await strike(async () => {
    await page.mouse.click(x(633), y(54));
    await wait(rate => window.meter.left.length >= rate / 20, rate);
    await page.keyboard.press("Space");
  }, 261.626, "left");
  assert.equal(await page.evaluate(() => window.meter.invalid), 0);
  assert.deepEqual(errors, []);
  console.log(rate, "Hz stereo playback passed for mouse, keyboard, touch and demo");
} finally {
  await browser.close();
}
