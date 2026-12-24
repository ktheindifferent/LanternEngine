#!/usr/bin/env node
// Compile the shipped fragment shader: reflected light must not be sun-lit
// twice. This is a pixel contract, not a physical water/FPS benchmark.
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
const { chromium } = createRequire(import.meta.url)("playwright");
const source = readFileSync(process.env.LANTERN_WATER_SHADER_SOURCE || new URL("../src/native/webgl.rv", import.meta.url), "utf8");
// The model and static paths now share texture sampling. Expand the same
// include as the engine and still accept a single-string comparison shader.
const split = source.match(/const SCENE_FRAGMENT_SHADER: &str = concat!\(\s*r#"([\s\S]*?)"#,\s*include_str!\([^\n]+\),\s*r#"([\s\S]*?)"#/);
const fragment = split
    ? split[1] + readFileSync(new URL("../assets/shaders/material_sample.glsl", import.meta.url), "utf8") + split[2]
    : source.match(/const SCENE_FRAGMENT_SHADER: &str = r#"([\s\S]*?)"#;/)?.[1];
if (!fragment) throw Error("Scene fragment shader missing");
let passed = false, cleaning = false;
process.on("uncaughtException", error => {
    if (cleaning && error.message === "rimraf: callback function required") process.exit(passed ? 0 : 1);
    console.error(error); process.exit(1);
});
const browser = await chromium.launch({ executablePath: "/usr/bin/chromium", headless: true,
    args: ["--no-sandbox", "--disable-dev-shm-usage"] });
try {
    const page = await browser.newPage();
    const result = await page.evaluate(fragment => {
        const canvas = document.createElement("canvas"); canvas.width = canvas.height = 16;
        const gl = canvas.getContext("webgl2", { alpha: false, antialias: false });
        if (!gl) throw Error("WebGL 2 unavailable");
        const program = gl.createProgram();
        const vertex = `#version 300 es
            out vec3 v_world_position; out vec3 v_normal; out vec2 v_uv;
            out vec4 v_color; out vec4 v_shadow_position;
            void main() {
                vec2 p=vec2((gl_VertexID<<1)&2,gl_VertexID&2);
                gl_Position=vec4(p*2.-1.,0.,1.);
                v_world_position=vec3(0.);v_normal=vec3(0.,1.,0.);
                v_uv=vec2(.5);v_color=vec4(1.);v_shadow_position=vec4(0.);
            }`;
        for (const [type, text] of [[gl.VERTEX_SHADER,vertex],[gl.FRAGMENT_SHADER,fragment]]) {
            const shader=gl.createShader(type);gl.shaderSource(shader,text);gl.compileShader(shader);
            if(!gl.getShaderParameter(shader,gl.COMPILE_STATUS))throw Error(gl.getShaderInfoLog(shader));
            gl.attachShader(program,shader);
        }
        gl.linkProgram(program);
        if(!gl.getProgramParameter(program,gl.LINK_STATUS))throw Error(gl.getProgramInfoLog(program));
        gl.useProgram(program);
        const uniform=name=>gl.getUniformLocation(program,name);
        const white=gl.createTexture();gl.bindTexture(gl.TEXTURE_2D,white);
        gl.texImage2D(gl.TEXTURE_2D,0,gl.RGBA,1,1,0,gl.RGBA,gl.UNSIGNED_BYTE,new Uint8Array([255,255,255,255]));
        gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MIN_FILTER,gl.NEAREST);
        gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MAG_FILTER,gl.NEAREST);
        const depth=gl.createTexture();gl.activeTexture(gl.TEXTURE4);gl.bindTexture(gl.TEXTURE_2D,depth);
        gl.texImage2D(gl.TEXTURE_2D,0,gl.DEPTH_COMPONENT24,1,1,0,gl.DEPTH_COMPONENT,gl.UNSIGNED_INT,null);
        gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MIN_FILTER,gl.NEAREST);
        gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MAG_FILTER,gl.NEAREST);
        gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_COMPARE_MODE,gl.COMPARE_REF_TO_TEXTURE);
        gl.uniform1i(uniform("u_shadow_map"),4);
        for(const name of ["u_albedo_texture","u_normal_texture","u_orm_texture","u_emissive_texture"]) gl.uniform1i(uniform(name),0);
        gl.uniform2f(uniform("u_material_uv_scale"),1,1);
        gl.uniform4f(uniform("u_albedo_factor"),48/255,133/255,148/255,.82);
        gl.uniform4f(uniform("u_material_params"),.24,.08,.88,0);
        gl.uniform3f(uniform("u_directional_direction"),-.2,-1,-.1);
        gl.uniform3f(uniform("u_ambient_sky"),178/255,215/255,239/255);
        gl.uniform3f(uniform("u_ambient_ground"),77/255,86/255,72/255);
        gl.uniform1f(uniform("u_ambient_intensity"),.58);
        gl.uniform2f(uniform("u_fog_range"),1000,2000);
        gl.uniform1f(uniform("u_exposure"),1);
        gl.uniform2f(uniform("u_viewport"),16,16);
        const sample=(sun,eyeY,opacity=.82)=>{
            gl.uniform4f(uniform("u_directional_color"),1,242/255,218/255,sun);
            gl.uniform3f(uniform("u_view_position"),0,eyeY,30);
            gl.uniform4f(uniform("u_albedo_factor"),48/255,133/255,148/255,opacity);
            gl.drawArrays(gl.TRIANGLES,0,3);
            const pixel=new Uint8Array(4);gl.readPixels(8,8,1,1,gl.RGBA,gl.UNSIGNED_BYTE,pixel);
            return Array.from(pixel).slice(0,3);
        };
        const grazingDark=sample(0,.3),grazingSun=sample(1.52,.3);
        const overheadDark=sample(0,300),overheadSun=sample(1.52,300);
        const opaqueDark=sample(0,.3,1),opaqueSun=sample(1.52,.3,1);
        const change=(a,b)=>Math.max(...b.map((v,i)=>Math.abs(v-a[i])));
        const result={grazingDark,grazingSun,overheadDark,overheadSun,opaqueDark,opaqueSun,
            grazingSunChange:change(grazingDark,grazingSun),overheadSunChange:change(overheadDark,overheadSun),
            opaqueSunChange:change(opaqueDark,opaqueSun),glError:gl.getError()};
        if(result.glError)throw Error("GL error "+result.glError);
        if(result.grazingSunChange>10)throw Error("Reflected sky was lit twice: "+JSON.stringify(result));
        if(result.overheadSunChange<15||result.opaqueSunChange<15)throw Error("Diffuse sun lighting was removed: "+JSON.stringify(result));
        if(grazingSun[0]>=grazingSun[1]||grazingSun[1]>=grazingSun[2])throw Error("Water lost reflected sky tint");
        return result;
    },fragment);
    console.log(JSON.stringify(result)); passed=true;
} catch (error) {
    // Preserve the real assertion before the distribution's cleanup-only
    // rimraf failure can replace it.
    console.error(error); process.exitCode=1;
} finally { cleaning=true; await browser.close(); }
