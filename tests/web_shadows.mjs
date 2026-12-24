// Check WebGL's real depth comparisons at subpixel positions, including
// the clamp-to-edge footprint. The reference does nine bilinear lookups.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";

const source = await readFile(new URL("../src/native/webgl.rv", import.meta.url), "utf8");
const filter = source.match(/float shadow_visibility\(vec3 sample_position\) \{[\s\S]*?\n\}/)?.[0];
assert.ok(filter, "Missing the WebGL shadow filter");
const { chromium, firefox } = createRequire(import.meta.url)("playwright");
const headless = process.env.LANTERN_HEADFUL !== "1";
const browser = process.env.LANTERN_BROWSER === "firefox"
  ? await firefox.launch({ headless })
  : await chromium.launch({ headless, executablePath: process.env.CHROMIUM || undefined,
    args: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--disable-dev-shm-usage"] });
try {
  const page = await browser.newPage();
  const total = await page.evaluate(filter => {
    const canvas = document.createElement("canvas");
    const width = canvas.width = 173, height = canvas.height = 137;
    const gl = canvas.getContext("webgl2", { antialias: false });
    if (!gl) throw new Error("WebGL 2 required");
    gl.disable(gl.DITHER);
    const program = gl.createProgram();
    function compile(type, text) {
      const shader = gl.createShader(type);
      gl.shaderSource(shader, text);
      gl.compileShader(shader);
      if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(shader));
      gl.attachShader(program, shader);
    }
    compile(gl.VERTEX_SHADER, `#version 300 es
      void main() {
        vec2 p = gl_VertexID == 0 ? vec2(-1.0) :
          (gl_VertexID == 1 ? vec2(3.0, -1.0) : vec2(-1.0, 3.0));
        gl_Position = vec4(p, 0, 1);
      }`);
    compile(gl.FRAGMENT_SHADER, `#version 300 es
      precision highp float;
      precision highp sampler2DShadow;
      uniform sampler2DShadow u_shadow_map;
      uniform vec4 u_shadow_parameters;
      out vec4 pixel;
      ${filter}
      void main() {
        vec2 uv = gl_FragCoord.xy / vec2(${width}.0, ${height}.0);
        pixel = vec4(shadow_visibility(vec3(uv, 0.5)), 0, 0, 1);
      }`);
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program));
    gl.useProgram(program);
    const texture = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, texture);
    for (const wrap of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T]) gl.texParameteri(gl.TEXTURE_2D, wrap, gl.CLAMP_TO_EDGE);
    for (const param of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) gl.texParameteri(gl.TEXTURE_2D, param, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_COMPARE_MODE, gl.COMPARE_REF_TO_TEXTURE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_COMPARE_FUNC, gl.LEQUAL);
    let checked = 0;
    for (const size of [1, 2, 7, 16, 31, 257, 512, 1024, 2048]) {
      const depth = Uint32Array.from({ length: size * size }, (_, i) =>
        ((i * 97 + Math.floor(i / size) * 29) % 23) < 12 ? 0xffffffff : 0);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.DEPTH_COMPONENT24, size, size, 0, gl.DEPTH_COMPONENT,
        gl.UNSIGNED_INT, depth);
      gl.uniform4f(gl.getUniformLocation(program, "u_shadow_parameters"), 1 / size, 0, 0, 0);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      const pixels = new Uint8Array(width * height * 4);
      gl.readPixels(0, 0, width, height, gl.RGBA, gl.UNSIGNED_BYTE, pixels);
      if (gl.getError() !== gl.NO_ERROR) throw new Error("Shadow map draw failed");

      const clamp = a => Math.min(size - 1, Math.max(0, a));
      const lit = (x, y) => depth[clamp(y) * size + clamp(x)] ? 1 : 0;
      const mix = (a, b, t) => a * (1 - t) + b * t;
      function bilinear(x, y) {
        const i = Math.floor(x), j = Math.floor(y);
        return mix(mix(lit(i, j), lit(i + 1, j), x - i),
          mix(lit(i, j + 1), lit(i + 1, j + 1), x - i), y - j);
      }
      for (let y = 0; y < height; y++) for (let x = 0; x < width; x++) {
        const u = (x + 0.5) * size / width - 0.5;
        const v = (y + 0.5) * size / height - 0.5;
        let sum = 0;
        for (let j = -1; j <= 1; j++) for (let i = -1; i <= 1; i++) sum += bilinear(u + i, v + j);
        const expected = Math.round(sum * 255 / 9);
        const actual = pixels[(y * width + x) * 4];
        if (Math.abs(expected - actual) > 1) {
          throw new Error(`${size} texels at (${x},${y}) expected ${expected}, got ${actual}`);
        }
        checked++;
      }
    }
    return checked;
  }, filter);
  assert.equal(total, 9 * 173 * 137);
  console.log("WebGL and reference shadow visibility matched within one byte at", total, "positions");
} finally {
  await browser.close();
}
