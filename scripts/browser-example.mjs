// Wrap a trusted Lantern browser example and its WebAssembly in a local page.
// This tool accepts the Emscripten JS entry point produced by Cargo.
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { basename, dirname, extname } from "node:path";

const [entry, output] = process.argv.slice(2);
if (!entry || !output || extname(output).toLowerCase() !== ".html" ||
    !/^(?:rustv_[a-z0-9_]+|native_model)\.js$/.test(basename(entry))) {
  throw new Error("Usage: node scripts/browser-example.mjs path/to/example.js new-page.html");
}
const name = basename(entry, ".js");
const [shell, js, wasm] = await Promise.all([
  readFile(new URL("../examples/" + name + ".html", import.meta.url), "utf8"),
  readFile(entry, "utf8"),
  readFile(entry.slice(0, -3) + ".wasm"),
]);
const marker = '<script src="' + name + '.js" onerror="failed()"></script>';
if (shell.split(marker).length !== 2 || shell.split("<head>").length !== 2) {
  throw new Error("Expected one head and one Emscripten script in " + name + ".html");
}
if (!wasm.subarray(0, 8).equals(Buffer.from([0, 97, 115, 109, 1, 0, 0, 0])) ||
    !js.includes("wasmBinary") || /<\/script/i.test(js)) {
  throw new Error("Expected an inline-compatible Emscripten build with a WebAssembly module");
}
const csp = `default-src 'none'; script-src 'unsafe-inline' 'wasm-unsafe-eval'; style-src 'unsafe-inline'; img-src data:; form-action 'none'; base-uri 'none'`;
const launcher = `<script>
    window.Module.wasmBinary = Uint8Array.from(atob("${wasm.toString("base64")}"), c => c.charCodeAt(0));
  </script>
  <script>
${js}
  </script>`;
// Use a callback so dollar sequences in the generated JavaScript are literal.
const page = shell.replace("<head>", `<head>\n  <meta http-equiv="Content-Security-Policy" content="${csp}">`)
  .replace(marker, () => launcher);
await mkdir(dirname(output), { recursive: true });
await writeFile(output, page, { flag: "wx" });
console.log("Wrote", output, "(" + Buffer.byteLength(page) + " bytes)");
