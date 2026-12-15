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
  // Expose the browser gamepad API alone. SDL must discover the pad, map
  // its buttons and analog triggers, and deliver events through Lantern.
  await page.addInitScript(() => {
    const pad = {
      id: "Standard Gamepad (XInput STANDARD GAMEPAD)", index: 0, connected: true,
      timestamp: 1, mapping: "standard", axes: [0, 0, 0, 0],
      buttons: Array.from({ length: 17 }, () => ({ pressed: false, touched: false, value: 0 })),
    };
    window.feedback = [];
    pad.vibrationActuator = {
      type: "dual-rumble",
      effects: ["dual-rumble", "trigger-rumble"],
      async playEffect(type, params) {
        // SDL implementations can carry all four values in one request.
        const { strongMagnitude, weakMagnitude, leftTrigger, rightTrigger } = params;
        window.feedback.push({
          type, levels: [strongMagnitude, weakMagnitude, leftTrigger, rightTrigger]
            .map(level => Math.round((level ?? 0) * 65535)),
        });
        return "complete";
      },
    };
    window.padPolls = 0;
    Object.defineProperty(navigator, "getGamepads", {
      value: () => {
        window.padPolls++;
        return [pad.connected ? pad : null];
      },
    });
    window.padButton = (index, value) => {
      pad.buttons[index] = { value, pressed: value >= 0.5, touched: value > 0 };
      pad.timestamp++;
    };
    window.connectPad = connected => {
      pad.connected = connected;
      pad.timestamp++;
      const event = new Event(connected ? "gamepadconnected" : "gamepaddisconnected");
      Object.defineProperty(event, "gamepad", { value: pad });
      window.dispatchEvent(event);
    };
  });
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
        if (level > 0.0001) meter.last = meter.frames;
        // Discard leading silence only. Dropping samples at zero crossings
        // or during a quiet attack changes the phase of the measured tone.
        if (!meter.left.length && level <= 0.0001) continue;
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

  async function strike(input, expected, louder, chord = []) {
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
    for (const hz of chord) {
      const level = Math.max(amplitude(left, hz), amplitude(right, hz));
      assert.ok(level > 0.015, `missing ${hz} Hz in chord (${level})`);
    }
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
  assert.deepEqual(await page.evaluate(() => window.feedback), [], "non-pad notes should be silent on the controller");
  async function button(index, hz, side, chord) {
    await strike(() => page.evaluate(i => window.padButton(i, 1), index), hz, side, chord);
    await page.evaluate(i => window.padButton(i, 0), index);
    const received = await page.evaluate(() => window.feedback.splice(0));
    const expected = [0, 0, 0, 0];
    expected[(chord ? 2 : 0) + (side === "left" ? 0 : 1)] = chord ? 32768 : 16384;
    assert.deepEqual(received.map(sample => sample.levels), [expected, [0, 0, 0, 0]]);
    for (const sample of received) {
      assert.ok(sample.type === "dual-rumble" || (chord && sample.type === "trigger-rumble"));
    }
  }
  await button(14, 261.626, "left"); // D-pad left
  await button(1, 659.255, "right"); // east face button
  if (screenshot) await page.screenshot({ path: screenshot + ".pad.png" });
  // A device can be reconnected at the same browser index. Present a
  // neutral sample to SDL before moving the new pad's analog triggers.
  await page.evaluate(() => window.connectPad(false));
  const reconnected = await page.evaluate(() => {
    window.connectPad(true);
    return window.padPolls;
  });
  await wait(previous => window.padPolls > previous, reconnected);
  await button(6, 261.626, "left", [329.628, 391.995]); // low chord, left trigger
  await button(7, 659.255, "right", [391.995, 523.251]); // high chord, right trigger
  await page.evaluate(() => window.connectPad(false));
  await strike(() => page.keyboard.press("a"), 261.626, "left");
  // Keep the mixer ticking while the device is paused. A live queue that
  // drops new data once full loses this note even after the device resumes.
  await page.evaluate(async () => {
    const { audioContext } = window.Module.SDL3;
    await audioContext.suspend();
    // Count at most a quarter second per frame, as in the mixer. A slow
    // browser can spend more than one fixed update on a single draw.
    async function mixFor(milliseconds) {
      let previous = performance.now();
      let elapsed = 0;
      while (elapsed < milliseconds) {
        await new Promise(resolve => requestAnimationFrame(resolve));
        const now = performance.now();
        elapsed += Math.min(250, now - previous);
        previous = now;
      }
    }
    await mixFor(1200);
    // Start the second interval on keydown. Waiting for a driver round
    // trip after keyup can evict the attack from the one-second queue.
    window.chimeResumed = new Promise(resolve => {
      window.addEventListener("keydown", resolve, { once: true, capture: true });
    }).then(async event => {
      if (event.code !== "KeyK") throw new Error("unexpected resume key");
      // The highest note lasts just under 300 ms. Queue all of it so a
      // surviving tail cannot satisfy the pitch check.
      await mixFor(360);
      if (audioContext.state !== "suspended") throw new Error("output resumed too soon");
      await audioContext.resume();
    });
  });
  await strike(async () => {
    await page.keyboard.press("k");
    await page.evaluate(() => window.chimeResumed);
  }, 659.255, "right");
  assert.equal(await page.evaluate(() => window.meter.invalid), 0);
  assert.deepEqual(errors, []);
  console.log(rate, "Hz stereo playback passed for mouse, keyboard, touch, gamepad vibration, demo and resume");
} finally {
  await browser.close();
}
