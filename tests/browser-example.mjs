// Serve only the three example files, or exercise a standalone page from disk.
import { readFile, stat } from "node:fs/promises";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

export async function openExample(page, source, name, errors, query = "") {
  if ((await stat(source)).isFile()) {
    const url = pathToFileURL(source).href + query;
    page.on("request", request => {
      if (request.url() !== url && !request.url().startsWith("data:")) errors.push(request.url());
    });
    await page.addInitScript(() => {
      window.addEventListener("securitypolicyviolation", event => {
        throw new Error("Offline policy violation " + event.violatedDirective);
      });
    });
    return page.goto(url);
  }
  const origin = "https://lantern.test";
  const files = new Map();
  for (const [ext, contentType] of [
    ["html", "text/html"], ["js", "text/javascript"], ["wasm", "application/wasm"],
  ]) {
    const file = name + "." + ext;
    files.set("/" + file, { contentType, body: await readFile(join(source, file)) });
  }
  await page.route("**/*", route => {
    const url = new URL(route.request().url());
    if (url.origin === origin && files.has(url.pathname)) return route.fulfill(files.get(url.pathname));
    errors.push(url.href);
    return route.abort();
  });
  return page.goto(origin + "/" + name + ".html" + query);
}

// Simulate a compositor reset on the running page. The engine must accept
// recovery itself. A handler in the harness would hide a missing callback.
export async function resetGraphics(page, key) {
  await page.evaluate(async () => {
    const canvas = document.getElementById("canvas");
    const gl = canvas.getContext("webgl2") || canvas.getContext("webgl");
    const reset = gl.getExtension("WEBGL_lose_context");
    if (!reset) throw new Error("WEBGL_lose_context unavailable");
    const event = name => new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error("Timed out waiting for " + name)), 20000);
      canvas.addEventListener(name, e => {
        clearTimeout(timer);
        resolve(e);
      }, { once: true });
    });
    const lost = event("webglcontextlost");
    reset.loseContext();
    if (!(await lost).defaultPrevented || !gl.isContextLost()) {
      throw new Error("Engine did not request WebGL recovery");
    }
    window.restoreGraphics = async () => {
      const restored = event("webglcontextrestored");
      reset.restoreContext();
      await restored;
      if (gl.isContextLost()) throw new Error("Context still lost after restore");
    };
  });
  // Keep the page running through several input and update callbacks.
  const advance = () => page.evaluate(() => new Promise(resolve => {
    let count = 0;
    const tick = () => ++count === 6 ? resolve() : requestAnimationFrame(tick);
    requestAnimationFrame(tick);
  }));
  if (key) await page.keyboard.down(key);
  try { await advance(); }
  finally { if (key) await page.keyboard.up(key); }
  await advance();
  await page.evaluate(() => window.restoreGraphics());
}
