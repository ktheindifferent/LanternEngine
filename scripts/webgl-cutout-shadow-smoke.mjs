#!/usr/bin/env node
// Compile the actual WebGL shadow shaders and inspect their depth output.
// This is a renderer contract test, not a game screenshot or FPS benchmark.
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
const { chromium } = createRequire(import.meta.url)("playwright");
const source = readFileSync(new URL("../src/native/webgl.rv", import.meta.url), "utf8");
const shader = name => source.match(new RegExp(`const ${name}: &str = r#"([\\s\\S]*?)"#;`))?.[1];
const vertex = shader("SHADOW_VERTEX_SHADER"), fragment = shader("SHADOW_FRAGMENT_SHADER");
if (!vertex || !fragment) throw Error("Shadow shader source not found");
let completed = false, cleaning = false;
process.on("uncaughtException", error => {
    if (cleaning && completed && error.message === "rimraf: callback function required") process.exit(0);
    console.error(error); process.exit(1);
});
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || "/usr/bin/chromium",
    headless: true, args: ["--no-sandbox", "--disable-dev-shm-usage"] });
try {
    const page = await browser.newPage();
    const results = await page.evaluate(({ vertex, fragment }) => {
        const canvas = document.createElement("canvas"); canvas.width = canvas.height = 64;
        const gl = canvas.getContext("webgl2");
        if (!gl) throw Error("WebGL 2 unavailable");
        const program = (v, f) => {
            const p = gl.createProgram();
            for (const [type, source] of [[gl.VERTEX_SHADER,v],[gl.FRAGMENT_SHADER,f]]) {
                const s = gl.createShader(type); gl.shaderSource(s,source); gl.compileShader(s);
                if (!gl.getShaderParameter(s,gl.COMPILE_STATUS)) throw Error(gl.getShaderInfoLog(s));
                gl.attachShader(p,s);
            }
            gl.linkProgram(p);
            if (!gl.getProgramParameter(p,gl.LINK_STATUS)) throw Error(gl.getProgramInfoLog(p));
            return p;
        };
        const depthProgram = program(vertex,fragment);
        const resolveProgram = program(`#version 300 es
            void main(){vec2 p=vec2((gl_VertexID<<1)&2,gl_VertexID&2);gl_Position=vec4(p*2.-1.,0.,1.);}`,
            `#version 300 es\nprecision highp float;uniform sampler2D depths;out vec4 color;
            void main(){color=vec4(vec3(texture(depths,gl_FragCoord.xy/64.).r<.75?1.:0.),1.);}`);
        const texture = gl.createTexture(); gl.bindTexture(gl.TEXTURE_2D,texture);
        gl.texImage2D(gl.TEXTURE_2D,0,gl.RGBA,2,1,0,gl.RGBA,gl.UNSIGNED_BYTE,new Uint8Array([255,255,255,0,255,255,255,255]));
        gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MIN_FILTER,gl.NEAREST);
        gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MAG_FILTER,gl.NEAREST);
        const depth = gl.createTexture(); gl.bindTexture(gl.TEXTURE_2D,depth);
        gl.texImage2D(gl.TEXTURE_2D,0,gl.DEPTH_COMPONENT24,64,64,0,gl.DEPTH_COMPONENT,gl.UNSIGNED_INT,null);
        gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MIN_FILTER,gl.NEAREST);
        gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MAG_FILTER,gl.NEAREST);
        const fbo=gl.createFramebuffer(); gl.bindFramebuffer(gl.FRAMEBUFFER,fbo);
        gl.framebufferTexture2D(gl.FRAMEBUFFER,gl.DEPTH_ATTACHMENT,gl.TEXTURE_2D,depth,0);
        gl.drawBuffers([gl.NONE]); gl.readBuffer(gl.NONE);
        if(gl.checkFramebufferStatus(gl.FRAMEBUFFER)!==gl.FRAMEBUFFER_COMPLETE) throw Error("Depth framebuffer incomplete");
        const vao=gl.createVertexArray();gl.bindVertexArray(vao);
        const buffer=gl.createBuffer();gl.bindBuffer(gl.ARRAY_BUFFER,buffer);
        gl.bufferData(gl.ARRAY_BUFFER,new Float32Array([-1,-1,0,0,0, 1,-1,0,1,0, 1,1,0,1,1, -1,-1,0,0,0, 1,1,0,1,1, -1,1,0,0,1]),gl.STATIC_DRAW);
        gl.enableVertexAttribArray(0);gl.vertexAttribPointer(0,3,gl.FLOAT,false,20,0);
        gl.enableVertexAttribArray(2);gl.vertexAttribPointer(2,2,gl.FLOAT,false,20,12);
        const identity=[1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1];
        for(let i=0;i<4;i++)gl.vertexAttrib4fv(4+i,identity.slice(i*4,i*4+4));
        gl.vertexAttrib4f(3,1,1,1,1);gl.vertexAttrib2f(8,1,1);
        const sample=(cutoff,scale=1,opacity=1)=>{
            gl.bindFramebuffer(gl.FRAMEBUFFER,fbo);gl.viewport(0,0,64,64);gl.enable(gl.DEPTH_TEST);
            gl.clearDepth(1);gl.clear(gl.DEPTH_BUFFER_BIT);gl.useProgram(depthProgram);gl.bindVertexArray(vao);
            const uniform=name=>gl.getUniformLocation(depthProgram,name);
            gl.uniformMatrix4fv(uniform("u_light_view_projection"),false,identity);
            gl.uniform2f(uniform("u_material_uv_scale"),scale,1);
            gl.uniform1f(uniform("u_alpha_cutoff"),cutoff);gl.uniform1f(uniform("u_opacity"),opacity);
            gl.uniform1i(uniform("u_has_albedo"),1);gl.uniform1i(uniform("u_albedo"),0);
            gl.activeTexture(gl.TEXTURE0);gl.bindTexture(gl.TEXTURE_2D,texture);gl.drawArrays(gl.TRIANGLES,0,6);
            gl.bindFramebuffer(gl.FRAMEBUFFER,null);gl.disable(gl.DEPTH_TEST);gl.useProgram(resolveProgram);
            gl.bindVertexArray(null);gl.bindTexture(gl.TEXTURE_2D,depth);
            gl.uniform1i(gl.getUniformLocation(resolveProgram,"depths"),0);gl.drawArrays(gl.TRIANGLES,0,3);
            return [8,24,40,56].map(x=>{const pixel=new Uint8Array(4);gl.readPixels(x,32,1,1,gl.RGBA,gl.UNSIGNED_BYTE,pixel);return pixel[0];});
        };
        const results={cutout:sample(.4),opaque:sample(0),tiled:sample(.4,2),faded:sample(.4,1,.2),glError:gl.getError()};
        const equal=(name,expected)=>{if(String(results[name])!==String(expected))throw Error(`${name}: ${results[name]}, expected ${expected}`);};
        equal("cutout",[0,0,255,255]);equal("opaque",[255,255,255,255]);
        equal("tiled",[0,255,0,255]);equal("faded",[0,0,0,0]);
        if(results.glError)throw Error(`GL error ${results.glError}`);
        return results;
    },{vertex,fragment});
    console.log(JSON.stringify(results)); completed=true;
} finally {cleaning=true;await browser.close();}
