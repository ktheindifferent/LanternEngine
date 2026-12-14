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
