# Lantern Engine

Lantern is a RustV game engine with a Cargo-compatible API, used by Mr Wane.

It includes SDL-backed window/audio/input plumbing, a software framebuffer,
2D helpers, and a growing 3D renderer with meshes, materials, culling,
depth clipping, fog, directional lights, point/spot lights, collision helpers,
first-person controller utilities, and render capture/contact-sheet helpers
for headless QA.
It also includes small reusable diagnostics primitives such as fixed-size visit
counters for route pressure and repeated-area telemetry.

Lantern uses SDL3 for native window, audio, and input plumbing.
[Save game progress](docs/rustv.md#save-and-reopen-a-game) in memory,
on disk, in browser storage or in [an SDL container](docs/rustv.md#use-sdl-storage).
[Queue local images and sounds](docs/rustv.md#load-images-and-sounds-during-a-game)
and collect them during later updates.
You can [synthesize a clip](docs/rustv.md#make-a-sound-without-an-audio-device)
and [load or save WAVE bytes](docs/rustv.md#load-and-save-a-wav-file) in RustV
without a window or speaker.

With a [Lantern-enabled RustV SDK](docs/rustv.md#build-a-scene-with-the-lantern-sdk),
run `scripts/rustv-example.sh rustv_ink` and open `target/rustv/rustv_ink`.
The SDK links its own engine and SDL. You can also pass a single native
RustV scene to the same command. Use [`--logic`](docs/rustv.md#share-portable-logic-with-a-native-scene)
to call portable RustV functions from a native scene and its tests.

The RustV SDK pins this repository under `stdlib/lantern`. Its native
profile modules live in [src/native](src/native), with portable calculations
in [src/rustv](src/rustv). The `rustv-worker` feature gives the browser
worker a block mixer and keeps window-only storage out of the worker.
Emscripten applications still use the browser storage bridge.

Building the engine uses the [RustV 0.1.0-dev tools](docs/rustv.md) alongside Rust
and Cargo. Set `RUSTV_COMPILER` to the absolute path of `rustv1` with
`rustv-import` next to it, or put both on `PATH`. Run `cargo test --locked`
to build the engine and `scripts/check-rustv.sh` to compare the portable
implementations against the reference calculations.

Try [Lantern Ink](docs/rustv.md#draw-and-replay-with-lantern-ink) with
`cargo run --locked --example rustv_ink`. The same RustV example draws
and replays pressure-sensitive strokes on the desktop and in a browser.

Play [Lantern Chimes](docs/rustv.md#play-lantern-chimes) with
`cargo run --locked --example rustv_chimes`. Try a chord with two fingers
or either [gamepad](docs/rustv.md#read-a-gamepad) trigger. Export the demo
to a stereo WAV file with `-- --wav chimes.wav`.

An optional [direct SDL build](docs/rustv.md#build-with-a-local-rustv-sdl-checkout)
uses a local RustV-SDL checkout to build the platform library from RustV.

The [Android guide](docs/rustv.md#android-from-linux) covers RustV application
entry points, arm64 and x86-64 SDLActivity builds and renderer diagnostics. See the
[external SDL guide](docs/rustv.md#cross-compiling-with-an-external-sdl) for
Windows cross-compilation.

[Fallback fonts](docs/rustv.md#use-a-fallback-font) let a label draw characters
from up to eight faces while keeping the primary baseline and line spacing.
Use `TrueTypeFont::from_faces` through Cargo or `lantern.font_stack` in a
Lantern SDK built with this engine.

[Input replay](docs/rustv.md#replay-a-touch-session) preserves multi-touch
gestures, focus changes and pen strokes across fixed updates. Use
`InputReplay::record_input` and `play_next` to reproduce a session in memory.

Desktop tools can set a minimum resize extent and an RGBA platform icon through
`Engine::set_minimum_window_extent` and `Engine::set_window_icon_rgba`.
Set `EngineConfig::window_decorations` to `false` when the application draws
its own title bar and window controls; native window-manager decorations remain
enabled by default.
`Engine::set_window_drag_region` registers a logical title-bar region and
invisible edge/corner resize border for custom, undecorated desktop windows;
unsupported compositors return a normal recoverable SDL error.
Application-owned title bars use `EngineControl::minimize_window`,
`set_maximized`, or `toggle_maximized`; `EngineControl::window_state` reports
fullscreen, maximized, and minimized state for the next frame. These requests
are normal SDL window operations and complement the existing fullscreen API.

On x86_64 and aarch64 GNU/Linux, Lantern builds and statically links the SDL
3.4.14 source release matched to its Rust bindings. Standalone builds require
CMake, pkg-config, Wayland and X11 development headers, and a Vulkan-capable
GPU driver. On Debian and Ubuntu, install `libxss-dev` for the XScreenSaver
headers. See the [Linux CI setup](.github/workflows/ci.yml) for the full list.
The executable does not load a system `libSDL3.so` at runtime.
The checked-in Cargo configuration disables SDL's unused XTest input-injection
extension without disabling its normal X11 input backend. macOS and Windows
retain the system-SDL link path and require SDL3 development files. For a
cross-build or a local SDL build, point `LANTERN_SDL3_LIB_DIR` at the
absolute path to the target's [link libraries](docs/rustv.md#cross-compiling-with-an-external-sdl).

## Graphics backends and scene packets

`EngineConfig::graphics_backend` accepts `GraphicsBackendKind::Auto`,
`SdlGpu`, `WebGl`, or `Software`. `Auto` is the normal desktop application setting: it allows
Lantern to prefer the SDL GPU renderer while retaining the software path for
unsupported machines and deterministic headless tests.

Use [`Engine::play`](docs/rustv.md#start-a-game-on-desktop-and-in-a-browser)
to start an owned game. The same entry point runs the native loop or hands
the game to the browser. `GraphicsBackendKind::gpu()` explicitly requests
SDL GPU on native platforms or WebGL 2 on Emscripten.

Emscripten games can explicitly select `WebGl`. Lantern creates a WebGL 2 /
OpenGL ES 3 context and consumes the same validated `ScenePacket`, revisioned
meshes, materials, lights, fog, and post-process values used by SDL GPU. Static
draws are grouped into instanced indexed calls; mesh and mipmapped texture
objects are cached by handle plus revision. The CPU graphics overlay is uploaded
at its configured refresh interval and composited after depth-tested 3D. The application
still owns asset LOD selection and can keep the software backend as a separate
fallback. `texture_anisotropy` is clamped to the browser extension limit, and
`native_multisampling` controls the WebGL default framebuffer request as well as
the SDL GPU scene target. On [low-power WebGL](docs/rustv.md#keep-webgl-input-responsive),
Lantern polls the last draw without blocking input or simulation.
If the browser restores a lost context, Lantern [rebuilds the scene](docs/rustv.md#recover-after-a-graphics-reset)
on the next frame. The game keeps its state and receives input during the interruption.

Browser swaps retain Emscripten's display-synchronized animation-frame scheduler.
On this SDL backend, a zero swap interval selects a zero-delay timer instead;
it is not a way to avoid a second GPU wait. The absolute-deadline frame pacer
tolerates bounded callback scheduling jitter while retaining the configured
cap on high-refresh displays and avoiding catch-up bursts after tab suspension.

WebGL depth shadows apply the same base-color alpha cutoff, vertex alpha,
opacity and material/instance UV scale as the color pass, so leaf cards and
fences do not cast solid rectangular shadows. Material texture uploads resolve
before sampler binding, including the first frame a material becomes visible.
Run `node scripts/webgl-cutout-shadow-smoke.mjs` to compile the actual shadow
shaders and verify their opaque/cutout/tiled/faded depth output in Chromium.
The lightweight WebGL water approximation keeps Fresnel-reflected environment
light separate from diffuse albedo so sunlight does not bleach the reflection
a second time. Animated normals, material tint and near-normal diffuse lighting
remain active. `node scripts/webgl-water-smoke.mjs` checks grazing reflection and
ordinary diffuse response against the actual compiled fragment shader.
Scene packets retain submission order: applications should submit transparent
water after opaque world geometry and before camera-local view models.
Lantern's WebGL renderer uses GPU vertex/index buffers and `bufferSubData`, not
client-side arrays or mapped buffers. Downstream builds should leave Emscripten
`FULL_ES2`/`FULL_ES3` emulation disabled while retaining WebGL 2 support; that
compatibility layer adds otherwise unnecessary state queries to VAO binding.
Instance attribute enables and divisors are initialized once per cached mesh
VAO. The renderer tracks each VAO's instance-ring offset so the color pass can
reuse shadow-pass bindings when the run is unchanged. This avoids redundant
browser validation without changing geometry, materials, or draw order; see
Mozilla's [VAO guidance](https://developer.mozilla.org/en-US/docs/Web/API/WebGL_API/WebGL_best_practices#avoid_changing_vao_attachments_vertexattribpointer_disableenablevertexattribarray).
Consecutive mesh runs also retain matching material handle/revision bindings
within each color or shadow pass. A pass boundary always invalidates this
local state, so sky/overlay samplers and first-use texture uploads cannot leak
into later geometry. This reduces uniform, sampler and blend-state calls for
pose atlases and modular scenery without reordering transparent draws.
Normal/ORM/emissive texture units also retain matching shared textures within
the color pass. Unit zero is always repaired after resolving uploads, preserving
cold-frame correctness. Material application no longer repeats identical
blend/depth state changes before and after its texture bindings.

Software-authored frames preserve their configured aspect ratio by default. Choose
`SoftwarePresentation::Stretch` to scale the configured logical framebuffer
across the complete window, accepting resampling when its extent differs from
the drawable. Choose `SoftwarePresentation::MatchDrawable` for a resizable
workspace or tool that needs one framebuffer pixel per output pixel, including
a CPU-authored 2D surface presented through the GPU backend. In that mode
Lantern resizes the `Frame` to the live drawable before update and render.
High-density applications can call `Frame::set_logical_extent` with
`EngineControl::window_extent` so layout and pointer input stay in window
coordinates while every shape and glyph is rasterized at physical density.
Tool and HUD surfaces can nest `Frame::push_clip_rect` / `restore_clip` around
logical panes; filled shapes, blended pixels, blits, and TrueType glyphs all
honor the same intersected physical bounds. `vertical_gradient_rect`,
`rounded_rect`, `blend_rounded_rect`, `rounded_rect_outline`, and
`rounded_rect_shadow` provide backend-neutral density-aware chrome without
forcing desktop applications to maintain a parallel rasterizer.
Blended fills and shadows use the explicit `FrameBlend` and `RoundedShadow`
style values so opacity, color, radius, and spread stay readable at call sites.

Native GPU games can set `EngineConfig::high_pixel_density = true` to request
the display's full physical pixel density while keeping `width`, `height`, and
`scale` as logical window dimensions. For example, a logical 640x360 window can
acquire a 1280x720 drawable on a 2x Retina display. The option defaults to
`false`, and an explicit `Software` backend ignores the density request;
software framebuffer sizing is controlled by `software_presentation` instead.
`Diagnostics::drawable_extent` reports the current physical pixel dimensions to
each update, while `Engine::drawable_extent()` provides the same backend-neutral
query outside the game callback. `DrawableExtent::aspect_ratio()` returns the
physical drawable aspect safely, including zero-sized/minimized windows.
The transparent CPU overlay remains at the configured logical resolution by
default and is scaled over the native scene, preserving existing HUD layouts.
Set `EngineConfig::graphics_overlay_resolution` to
`GraphicsOverlayResolution::Drawable` to author it at the current physical
drawable extent instead. This produces crisp CPU-rendered text and line art on
HiDPI displays; HUD layout code should use the `Frame` dimensions it receives
rather than assuming the configured logical size. A minimized or zero-sized
drawable temporarily falls back to the logical extent. CPU-authored frame
sizing follows `software_presentation` independently.
`EngineConfig::graphics_overlay_frame_interval` defaults to `1`; a value of
`2`, for example, keeps the 3D scene at presentation cadence while redrawing
and uploading a CPU-authored HUD every other presented frame. Resizes and frame
captures always force a current overlay, regardless of the interval.

Native scene anti-aliasing is configured with
`EngineConfig::native_multisampling` and `NativeMultisampling::{Off, X2, X4}`.
The conservative default requests `X2`; use `X4` for cleaner mesh silhouettes,
or `Off` for the lowest color/depth bandwidth and memory cost. Lantern checks
the active swapchain color and scene depth formats together and falls back from
4x to 2x to off when an adapter cannot provide the requested count.
`Engine::gpu_adapter_info().multisampling` reports the effective level.

The handwritten native 3D pass uses matching multisampled color and depth
attachments for static meshes, animated models, opaque/cutout materials,
translucent materials, and shadow-aware lighting pipelines. It resolves once
into the single-sample swapchain or capture target before the CPU overlay.
Shadow maps deliberately remain single-sampled because they are sampled depth
textures and their edge quality is controlled independently by shadow-map
resolution and PCF. Software rendering and deterministic headless frames ignore
the native multisampling setting.

The native backend is deliberately low-level. SDL_GPU supplies the device,
swapchain, and command submission API, while Lantern owns its shader assets,
binding layouts, pipelines, uploads, and render passes. It does not depend on
wgpu or runtime WGSL translation. Lantern selects handwritten MSL source on
macOS and checked-in SPIR-V binaries on Linux, Windows and Android. SDL_GPU uses
Metal for MSL and Vulkan for SPIR-V. Both packs cover software-frame presentation, static
and animated PBR scenes, shadow depth, and HDR post-processing. On platforms
for which Lantern does not yet ship a matching native shader pack, `Auto` falls
back to the software presenter and an explicit `SdlGpu` request fails with a
diagnostic.

Native shader sources live under `assets/shaders/`. Vulkan GLSL and its checked-in
SPIR-V binaries live in `assets/shaders/spirv/`; regenerate and validate the
binaries with `scripts/compile_spirv.sh` after editing GLSL (the script requires
`glslc` and `spirv-val`). Keep entry-point names and SDL resource sets/slots
synchronized with the RustV ABI declarations. Linux, Windows and Android load
the precompiled SPIR-V directly.

The native static-mesh path combines compatible consecutive opaque/cutout
draws into indexed GPU instances without reordering the scene packet.
Immutable mesh uploads share paired 16 MiB vertex and 4 MiB index pages instead
of allocating one GPU-buffer pair per mesh. Cached draws retain exact first-
index and vertex offsets, while the renderer reuses page and instance-buffer
bindings across adjacent commands. Replacing any mesh revision retires the
shared pages atomically so a stale suballocation can never survive a resource
generation change.

`SceneEncoder::draw_batch_with_world_bounds` and its tiled counterpart let a
game resolve one homogeneous mesh/material identity while retaining each
instance's exact precomputed world AABB and submission order. For packets
without render-texture substitutions, the native renderer also retains exact
prepared static GPU state across frames; transforms and submission indices are
refreshed per draw, resource-stamp changes invalidate the cache before GPU
objects are pruned, and a 4,096-key ceiling bounds retained memory. Auxiliary
or main packets that apply render-texture substitutions keep preparation local
because the same material handle can resolve to a different target texture.
An auxiliary exterior packet with no such substitution can safely reuse the
same exact static state.

Set
`LANTERN_GPU_INSTANCE_DIAGNOSTICS=1` to print each packet's source draw count,
encoded command count, and instanced-run totals while profiling a capture.
Set `LANTERN_GPU_TEXTURE_DIAGNOSTICS=1` to report texture uploads and
`LANTERN_GPU_PREPARE_CACHE_DIAGNOSTICS=1` to report static prepare runs,
distinct visual keys, cache hits, whether the cache was retained across
frames, cached mesh count, and static mesh page count.
Set `LANTERN_FRAME_DIAGNOSTICS=1` to print a periodic average frame rate, frame
duration, drawable extent, and active backend. These switches are intended for
profiling and remain silent by default.

When `EngineConfig::fixed_timestep` is set, Lantern accumulates real elapsed
time and may run several simulation updates before one render. The default
`max_fixed_updates_per_frame` of 8 bounds catch-up after stalls. Held input is
available to every update, while presses, clicks, mouse deltas, and wheel
motion are consumed after the first catch-up update so one physical action
cannot trigger several gameplay interactions.

`Input` exposes the first connected SDL standard gamepad through normalized
stick/trigger axes plus held, pressed, and released button state. Games keep
ownership of dead zones and response curves. Disconnected-device discovery is
throttled while connected controls are sampled every presentation frame.
`PresentationInput::frame_seconds` lets held camera controls remain independent
of presentation rate alongside relative mouse motion.

`Input::text_input()` exposes frame-scoped UTF-8 text from the active keyboard
layout and input method, while `Input::dropped_files()` exposes owned copies of
paths dropped on the native window. Editors that need spatial routing can use
`Input::dropped_file_events()` for each path and its logical window position.
Like presses and wheel motion, these values are cleared after the consuming
update; held physical key state remains separate.
Text fields should call `EngineControl::set_text_input(true)` when focused and
disable it when focus leaves. `Input::text_input_fallback()` bridges the single
focus-transition frame with best-effort ASCII while committed UTF-8 remains the
authority for composition, paste, and non-US layouts.

Desktop or headless tools that do not need sound can set
`EngineConfig::audio_enabled` to `false`, avoiding audio-device initialization.
Games can update master gain through `EngineControl::set_audio_volume`; the
gain is clamped and applied before that frame's samples are queued.

Relative mouse input preserves SDL's floating-point motion units. Applications
targeting touchpads can opt into the desktop acceleration curve with
`EngineConfig::relative_mouse_system_scale`; raw relative motion remains the
engine default. The `SDL_MOUSE_RELATIVE_SYSTEM_SCALE` environment variable has
priority, so users can override the application choice for device-specific
testing.

`Camera3D::screen_ray` converts a logical position inside a viewport into a
world-space ray for cursor picking and editor placement. It rejects non-finite
coordinates and zero-sized viewports instead of manufacturing an invalid ray.

Backend-neutral 3D submission is split into two reusable pieces:

- `GraphicsResources` owns immutable meshes, animated `ModelAsset`s, textures,
  and `GraphicsMaterial` values. Typed handles include a registry domain, arena generation, and a
  separately queryable revision, so GPU upload caches cannot mistake a removed,
  replaced, or foreign resource for the original.
- `SceneEncoder` captures camera/environment state, static mesh draws, and
  packet-owned animated-model deformation state in exact
  submission order. `finish` validates finite transforms and lighting, every
  resource dependency, and the resource revisions captured by each draw. The
  resulting owned `ScenePacket` can be validated again immediately before a
  backend submits it.

Animated models use the same revision contract. Register a validated
`ModelAsset` with `GraphicsResources::insert_model`, resolve its authored PBR
texture IDs once with `ModelGraphicsBindings::resolve`, sample an animation
into `ModelPose`, then call `SceneEncoder::draw_model`. The packet owns the
sampled morph weights and skin palette; the native backend retains immutable
primitive/morph buffers by `ModelHandle` and revision, applies every authored
morph target, then performs four-influence skinning in the selected native
shader pack.
Base-color, normal, metallic-roughness, occlusion, and emissive model textures
feed the PBR lighting path. On SDL GPU and WebGL 2, each slot can use
UV0 or UV1. Set `PbrTextureRef::with_tex_coord(1)` to use a vertex's
second set. Alpha cutout shadows use the base color's coordinates.
See [material slots and the pixel comparison](docs/rustv.md#choose-texture-coordinates-per-material-slot).

Animated-model materials honor `PbrMaterialAsset::double_sided` in both the
native color and shadow passes. Single-sided materials cull back faces, while
double-sided materials disable culling and shade back faces with reversed
normals. Mirrored model instances select a clockwise-front pipeline so their
authored outward faces remain visible. Static `SceneDraw` culling behavior is
unchanged.

Run the native animated-model example with:

```sh
cargo run --release --example native_model
```

The example explicitly requests 4x native multisampling, exercising the same
resolved color/depth path for its skinned, morphed, shadowed model.
Run [Wind Study](docs/rustv.md#animate-a-model-in-webgl-2) in a browser
to inspect the same banner, switch its fabric and step through its poses.

Games opt into direct indexed drawing by implementing
`Game::graphics_submission` and returning a `GraphicsSubmission` that pairs a
packet with its resource registry. The default returns `None`, so existing
games stay source-compatible. Software/headless runs continue through
`Game::render`.

SDL GPU and WebGL 2 can render auxiliary camera views into materials
without GPU readback. Try [Lookout](docs/rustv.md#show-a-live-camera-on-a-surface)
to see the two kinds of panel side by side. Register a normal `TextureAsset` as the deterministic
fallback, reference its `TextureHandle` from a base-color or emissive material,
then construct the frame with `GraphicsSubmission::with_render_textures` and a
`GraphicsRenderTexture` for each active camera. Lantern renders those packets
first and substitutes their GPU outputs anywhere the main packet references the
same handles. Auxiliary views are capped at 32, cannot sample any active target
(which prevents feedback/cycles), and intentionally skip presentation
post-processing so the final scene tone-maps them once. Deactivate cameras that
are not visible; their materials immediately return to the registered fallback
texture, including on the software path. Shadowed auxiliary/main packets in one
submission share one shadow-map resolution so the GPU can safely reuse the
depth target between ordered passes.

Games with transient camera feeds can implement `Game::graphics_maintenance`
to retire them before Lantern attempts swapchain acquisition.
Return `GraphicsMaintenance::auxiliary_targets_inactive` when the native main
scene remains active, or `GraphicsMaintenance::native_scene_inactive` when the
game has switched entirely to software/title presentation. Both states prune
removed or replaced GPU resources against the supplied `GraphicsResources`;
the first retains one reusable main-scene instance stream, while the second
releases every native scene stream. This hook still runs while a window is
minimized or the compositor has no image available.

Native games can keep their existing CPU text, sprite, and HUD code by moving
it into `Game::render_graphics_overlay`. Lantern clears that frame to
transparent black, uploads its straight-alpha ARGB pixels, and blends it after
the indexed 3D pass on the same swapchain image. Empty overlays skip the upload
and pass entirely. Its dimensions follow
`EngineConfig::graphics_overlay_resolution`: the backward-compatible
`Logical` default uses `width` by `height`, while `Drawable` follows physical
swapchain pixels and reallocates after window/display changes. Its refresh can
be decimated with `graphics_overlay_frame_interval` when a large HUD texture
does not need the same cadence as camera motion. The hook defaults
to a no-op and is not used by the software path, where `Game::render` remains
the complete logical-resolution frame renderer.

Frame capture is explicit and one-shot. `EngineControl::capture_frame(path)`
writes the frame that is actually presented: native scene games are rendered
with their final CPU overlay into a temporary sampleable target and read back,
while software games retain their existing `Frame` capture path. Games and
tests that need pixels instead call `EngineControl::capture_frame_pixels` and
receive an owned `FrameCapture` through `Game::frame_captured`. Its bytes are
tightly packed RGBA8, starting at the top left. Use
[`FrameCapture::encode_png`](docs/rustv.md#save-a-frame-as-png) to get
the bytes of a PNG in memory. Use `write_png` or `write_ppm` to save a file.
Native readback resources, texture copies, fences, and CPU waits are
created only after a capture is requested.

Automation that needs the first presented frame can set
`EngineConfig::startup_capture_path` before constructing the engine. Lantern
writes that frame and exits the run loop. Both startup captures and
`capture_frame` save RGBA to `.png` paths and binary PPM to all other paths.
Applications choose their own command-line option or environment variable.

```rust
let mut config = EngineConfig::new("My Game", 640, 360);
config.startup_capture_path = std::env::var("MY_GAME_CAPTURE_FRAME").ok();
```

Lantern does not reserve application-specific environment-variable names.
The bundled SDL demo maps `LANTERN_CAPTURE_FRAME` into this field for its
smoke-test script; that variable is demo compatibility, not engine policy.

Native scene packets may request one shadow map with `SceneShadow`, selecting
the environment's directional light or a spotlight by stable array index.
Games provide the light view-projection matrix and tune resolution, constant
bias, normal bias, and strength with `ShadowMapSettings`; this keeps the
backend-neutral API useful for both outdoor sun volumes and flashlight-sized
spotlight cones. Lantern's native depth pass preserves alpha-tested
silhouettes, and the matching scene fragment shader applies a 3x3 PCF filter
only to the selected light. All shadow-only GPU formats, pipelines, samplers,
and textures are created lazily, so packets without shadows retain the baseline
native adapter requirements and command path.

Native scene packets can also opt into an HDR presentation pass with
`SceneEncoder::set_post_process(Some(ScenePostProcess { .. }))`. Lantern then
keeps lighting and translucent blending linear in a reusable RGBA16F target,
resolves native MSAA there, and runs the native fullscreen post shader.
The pass provides exposure in photographic stops, ACES-style or Reinhard tone
mapping, thresholded highlight bloom, vignette, and deterministic film grain.
`None` is the compatibility default: it retains direct SDR swapchain rendering
and creates no HDR textures, pipeline, sampler, or additional pass.

The CPU graphics overlay is composited after tone mapping so HUD colors and
text stay crisp. Native capture likewise reads the final tone-mapped image with
the overlay included. The initial bloom is deliberately lightweight: eight
nearby thresholded taps in the presentation pass, rather than a multi-level
blur pyramid. This makes it useful for restrained practical-light glow, not
large cinematic halation. At 1920x1080, the single-sample RGBA16F target costs
about 16 MiB; 4x MSAA adds about 63 MiB while enabled. The target is retained
and reused across frames and reallocated only when the drawable size changes.

### Native PBR materials

`GraphicsMaterial::texture` remains the optional base-color map for existing
callers. Native scene rendering also accepts `normal_texture`, `orm_texture`,
and `emissive_texture`. The ORM channels are occlusion (red), roughness (green),
and metallic (blue). `roughness` and `metallic` multiply the matching ORM
channels, `occlusion_strength` blends ambient occlusion from neutral to the red
channel, and `normal_scale` scales the normal map's tangent-space X/Y values.
Normal maps use the conventional +Y/green-up orientation.

Base-color and emissive textures are uploaded as sRGB GPU textures so filtering
happens in linear space. Normal and ORM maps stay linear. Authored `Color`
factors, vertex colors, lights, hemisphere fill, and fog are decoded before
lighting, and the result is encoded for the current SDR swapchain. Direct light
uses GGX distribution, Smith visibility, Schlick Fresnel, and an
energy-conserving diffuse split. The legacy `specular` scalar controls the
dielectric 0–4% reflectance range; set it to `1.0` for a conventional dielectric
surface. The physically normalized diffuse term is dimmer than the legacy
unscaled Lambert/Blinn-Phong path, so existing direct-light intensities may need
retuning. Omitting the new maps keeps the one-texture material path valid.

Visual material manifests can feed the same PBR path without game-specific
material assembly. Their compact record grammar is:

```text
id base_color r g b ambient emit_r emit_g emit_b emit_strength alpha_cutoff [specular roughness [opacity [normal [orm [emissive [metallic [normal_scale [occlusion_strength]]]]]]]]
```

Use `-` for an omitted texture. Legacy 11-field records remain valid; extended
records contain 13 through 20 fields so `specular` and `roughness` are always
introduced together. `build_visual_graphics_material` resolves the authored
texture names to stable `TextureHandle`s and rejects missing, stale, or
foreign-registry handles before producing a `GraphicsMaterial`. Catalog and
world-level dependency diagnostics cover all four texture slots and validate
finite PBR scalar ranges. Callers choose the texture filter explicitly when
building the graphics material. The existing `build_visual_material` software
path keeps its behavior and ignores the native-only normal, ORM, emissive-map,
and metallic controls.

Native `GraphicsMaterial` values also expose a positive `uv_scale`, and
`SceneEncoder::draw_tiled` composes a per-instance multiplier with it. This
keeps texel density consistent on large floors and walls that share normalized
primitive UVs, without duplicating meshes or baking game-specific dimensions
into Lantern.

Meshes do not need a tangent attribute. The native fragment shader derives a
mirrored-UV-aware tangent frame from world-position and UV derivatives and
falls back to the geometric normal for degenerate UV charts. Alpha cutouts and
shadow casting continue to depend only on the base-color texture. Packets that
enable `ScenePostProcess` blend translucent draws in the linear RGBA16F scene
target; compatibility packets retain the earlier encoded SDR blend path.

Resources are read-only after registration. Hot reload uses `replace_mesh`,
`replace_model`, `replace_texture`, or `replace_material`; these preserve the handle and advance
its revision. Removing and reinserting an asset advances the handle generation.
This explicit mutation model keeps both software rendering and SDL GPU resource
caches coherent without exposing backend objects to game code.

Run the desktop demo with:

```sh
cargo run --example sdl3_demo
```

The demo is a small playable 3D loop: first-person movement, world collision,
center-screen picking, and an authored switch interaction driven by Lantern's
world runtime APIs. Its sample assets live under `examples/assets/`:
`world_demo.txt`, `world_entities.txt`, `prefabs.txt`, `environment.txt`,
`level.txt`, `visuals.txt`, `materials.txt`, `textures.txt`, and small PPM
textures. `F` toggles the world debug overlay, `R` reloads the asset bundle,
`K` saves the `quick` world save slot, `L` loads it, and `Tab` toggles the
developer console. The demo stores slots under Lantern's platform app data
directory and reloads the bundle automatically when the world, included world
files, prefab/environment/level manifests, visual/material manifests, texture
manifest, or texture files change.

Run the one-frame SDL3 smoke test with:

```sh
scripts/sdl3_smoke.sh
```

Texture manifests can reference `.ppm` or `.png` files. For a single
executable or browser page, [embed a PNG](docs/rustv.md#embed-a-png-in-a-game)
and pass its bytes to `TextureAsset::from_embedded_png`.

Lantern includes reusable renderer-neutral model and animation assets.
`ModelAsset` owns indexed PBR primitives, node hierarchies, morph targets,
four-influence vertex weights, skins, and `AnimationClip`s. Register a model
with `GraphicsResources::insert_model`, resolve its fixed PBR texture slots
once with `ModelGraphicsBindings`, sample a `ModelPose`, and submit it through
`SceneEncoder::draw_model`. The native GPU path applies morph deltas before
normalized four-weight skinning and includes deformed models in color and
shadow passes. Model `Opaque`, `Mask`, and `Blend` alpha modes compose base
factor, vertex, and base-color texture alpha consistently in both passes;
`Opaque` deliberately ignores those alpha channels, as the PBR contract
requires.
Geometry, palettes, material bindings, and revisions remain backend-neutral.

Offline authoring tools can persist that full renderer-neutral graph with
`write_model_asset_pack`, then games can call `load_model_asset_pack` instead
of procedurally rebuilding skinned/morphed geometry during startup. The
versioned `.lmodel` format preserves indexed UV seams, complete PBR bindings,
skins, all morph-delta channels, and animation interpolation. Loading is
checksummed, allocation-bounded by `ModelAssetPackLimits`, and followed by full
finite/topology/cross-reference validation. See
[`docs/model_asset_packs.md`](docs/model_asset_packs.md) for the format policy
and migration example.

Run the focused native model example with:

```sh
cargo run --example native_model --release
```

Its MSL is handwritten in `assets/shaders/model.metal`, with the corresponding
Linux GLSL compiled to SPIR-V; this path does not use WGSL or a runtime shader
translator.

For [rigid-part animation](docs/rustv.md#animate-a-hinged-lamp), `TransformRig`
validates a named, parent-first joint hierarchy, `TransformPose` stores its
local transforms, and pose composition produces model matrices beneath an
arbitrary character or prop root. Portable RustV handles timers, pulses,
pose blending and smoothing. Pose blending takes the shortest path around
Euler rotation axes, while exponential pose smoothing remains stable across
different frame rates. These APIs support procedural articulated characters
and compatibility fallbacks beside the skinned model path.

Lantern also includes a small manifest-driven 3D world layer. It supports
`entity`, `use_prefab`, `spawn`, `light`, and `collider` records, plus helpers
for scatter placement, generated colliders, world-to-scene rendering, runtime
entity visibility/enabled state, first-person controller collision, raycast
picking, interactables, trigger volumes, reusable world commands/events,
authored camera/controller/transition profiles, reusable world flow state,
timed world sequences, state variables, conditional commands, builder-based
authoring, debug overlay drawing, and simple bob/spin and light flicker
animation.

`WorldClock` adds a deterministic 24-hour timeline for those worlds.
`WorldClockConfig` controls real-time day length, initial hour, sunrise,
sunset, and twilight duration. Each `DayCycleSample` reports the calendar day,
hour, phase, and smooth daylight, night, and twilight factors so games can
drive atmosphere, lighting, schedules, and AI without putting game-specific
rules in the engine.

Runtime snapshots can persist alpha-stage game progress in a small text format:

```txt
snapshot_version 1
flag switch_used true
counter switches 1
hidden crate
disabled door
fired_trigger entry
entity_transform crate 1 2 3 0 0 0 1 1 1
spawn player 0 1.65 5 0
light warm 2.0
```

`WorldSaveStore` wraps snapshots in named slots with metadata:

```txt
lantern_save_slot 1
id quick
label Quick Save
created_at 1786400000
updated_at 1786400000
snapshot
snapshot_version 1
flag switch_used true
```

Strict snapshot restore fails on missing world records. Tolerant restore skips
records that no longer match the loaded world and returns a
`WorldSnapshotRestoreReport`; `WorldRuntime::reload_world_preserving_snapshot`
uses that path for hot reload.

Lantern also exposes reusable app storage helpers. `StoragePaths::for_app`
resolves platform-appropriate user data, config, cache, and shared data roots;
`FileStorage` stores safe relative keys under those roots. Storage keys should
use conventional namespaces such as `saves/`, `notes/`, `app_state/`, and
`settings/`; `StorageNamespace` builds those keys safely. `StorageBackend` lets
games swap in non-filesystem stores such as browser `LocalStorageBackend` on
wasm targets or an HTTP-backed `LanternApiStorage`; `StorageProvider::for_app`
selects the default platform backend. Run `cargo run --example storage_demo`
for a tiny save/note storage example. `StorageDocument` provides reusable
`key=value` parsing and typed reads/writes for small save, settings, and
app-state documents stored through any backend.

Snapshot text without a `snapshot_version` header parses as legacy version `0`.
Games can run `WorldSnapshotMigrator` before restore to rename world ids, rewrite
state keys, clamp state/light values, or sanitize non-finite numeric records.

Lantern's developer tooling includes a timestamp `FileWatcher`, validated world
reload helpers, prefab catalogs, environment manifests, data-driven level
terrain/static geometry, `WorldAssetBundle` for all-or-nothing scene asset
reloads, `WorldAssetDependencyReport` for categorized texture, visual, material,
prefab, level, world, and environment diagnostics, a bounded `DeveloperConsole`,
and an overlay renderer for frame time, camera state, picked targets, validation
errors, and recent events.

World files support flat interaction records:

```txt
include world_entities.txt
camera player_cam player -0.16 70 0.05 500
controller player 0.6 1.65 0.6 0 0.05 4 6.5 5 14 0.003 1.65
transition spawn_to_play fade 0.35
sequence entry_reset 0.00 start_transition spawn_to_play
sequence entry_reset 0.00 set_flag entry_reset_used true
sequence entry_reset 0.17 move_player_to_spawn player
sequence entry_reset 0.17 set_camera_profile player_cam
sequence entry_reset 0.17 set_controller_profile player
use_prefab switch_panel switch 1.35 0.35 -1.2 0 0.65 0 1 1 1
trigger entry -1 0 3 1 2 5 once set_light_intensity warm 2.0
trigger entry -1 0 3 1 2 5 repeat if_flag switch_used true if_flag entry_reset_used false run_sequence entry_reset
```

Prefab files support reusable authoring records:

```txt
prefab switch_panel switch 1 1 1
prefab_tags switch_panel interactable debug
prefab_collider switch_panel visual
prefab_interactable switch_panel toggles_crate 3.0 toggle_visible crate
prefab_interactable switch_panel toggles_crate 3.0 set_flag switch_used true
prefab_interactable switch_panel toggles_crate 3.0 add_counter switches 1
```

Environment files can tune render settings without recompiling:

```txt
sky_top 60 85 135
fog 125 145 150 5 18
light -0.4 -1.0 -0.2 255 255 255 0.9
terrain_albedo 125 150 105
```

Material manifests use the following columns. The final `specular` and
`roughness` values are optional so existing 11-column manifests remain valid:

```txt
# id texture r g b ambient er eg eb emissive_intensity alpha_cutoff [specular roughness [opacity]]
wet_stone stone 130 135 140 0.38 0 0 0 0 0 0.45 0.28 1.0
```

Call `Renderer3D::begin_view` with the camera position to enable view-dependent
surface highlights. `HemisphereLight` provides reusable sky/ground ambient fill,
and mesh normals are transformed correctly under non-uniform instance scale.
`PointLight::attenuation_at` and `PointLight::influence_at` expose the renderer's
smooth radial falloff for gameplay, effects, and authoring previews; point lights
ease to zero at their radius instead of producing a hard illumination boundary.
`SpotLight` adds a soft inner/outer cone on top of that bounded radial falloff.
Configure camera-mounted flashlights and other scene-wide cones with
`Renderer3D::set_spot_lights`; spotlights persist across render passes until
replaced or cleared, and do not need to be copied into each material.
Visual manifests can use the built-in `beveled_cube`/`beveled_box` primitive for
box-shaped assets that need readable edge highlights without a custom mesh.
After submitting 3D geometry, `Renderer3D::apply_ambient_occlusion` can add
depth/normal-aware contact shading before HUD rendering. `AmbientOcclusion`
controls its screen radius, view-space range, bias, strength, and distance fade.
Surface capture is enabled by default; CPU-only games that never call a
screen-space pass can set `RenderOptions::capture_surface` to `false` to skip
its buffer clears and per-pixel depth/normal writes.
`Frame::apply_bloom` provides configurable soft-knee Gaussian bloom, while
`Frame::color_grade` combines exposure, contrast, saturation, lift, and tint in
a single post-processing traversal. The older `Frame::bloom` helper remains as
a compact compatibility wrapper.
`Frame::apply_fxaa` provides a bounded edge-aware anti-aliasing pass for the
software framebuffer. Apply it after scene post-processing but before HUD/text
so 3D silhouettes are smoothed without softening interface elements. It cannot
recover detail discarded by a low native render resolution; realistic projects
should render near the presentation resolution rather than integer-upscaling a
small pixel-art framebuffer.
`Frame::blit_argb_scaled_linear` provides a center-aligned bilinear composite
for adaptive 3D scene buffers that are already close to the presentation size.
It writes directly at the destination frame's physical density and reuses its
horizontal and row scratch storage across frames; draw the HUD afterward at the
native logical extent. `Frame::blit_argb_scaled` remains the cheaper choice for
deliberately crisp pixel art.
`Renderer3D::set_software_lighting` selects `Unlit`, per-triangle `Flat`, or
complete per-fragment lighting. Flat mode preserves hemisphere and directional
shape while omitting fragment normal/world interpolation and view-dependent,
point, and spot-light work. Opaque nearest-filtered flat/unlit faces use a
bounded incremental-UV path, making this mode suitable for dense CPU-rendered
browser scenes without changing their depth, texture, emissive, or opacity
contracts. The older `set_lighting_enabled` call remains a compatibility
shortcut between unlit and fragment modes.
Use `TextureFilter::Trilinear` for detailed terrain, roads, walls, and other
surfaces that recede through depth. The rasterizer computes a perspective-aware
texture footprint per triangle, bilinearly samples the two surrounding mip levels,
and blends between them. This keeps high-resolution textures crisp nearby while
greatly reducing distant shimmer. Mip chains are generated on first use and
cached by `Renderer3D`; derived levels use roughly one-third of the base
texture's memory. Immutable loaded assets require no maintenance, while
games that edit texture pixels in place should call
`Renderer3D::clear_texture_mip_cache` afterward. Trilinear straight-alpha
textures use ordinary area-averaged alpha with alpha-weighted RGB, while
alpha-tested materials retain cutoff coverage independently at each mip level;
the corrected output is never fed back into the next box reduction. Mip cache
identity includes the exact policy and cutoff, so the same texture can safely
serve blended and differently masked materials. The native backend uses the
same policy for `GraphicsMaterial::alpha_cutoff` and `PbrAlphaMode::Mask`, keeps
`PbrAlphaMode::Blend` on ordinary straight-alpha mips, and uses
`EngineConfig::texture_anisotropy` (8x by default, clamped to 1x..=16x) for
steeply angled surfaces. Native mip transfers retain aligned level offsets but
tightly packed rows, matching SDL's cross-backend transfer contract and its
Metal upload implementation. Nearest and bilinear materials remain base-level
uploads, avoiding unused mip memory.
Materials with opacity below one use source-over blending without writing to
the depth buffer. `Mesh::disc` provides reusable horizontal geometry for
decals, selection markers, and layered soft planar shadows.
PNG grayscale-alpha and RGBA channels remain available through `TextureAsset`.
The 3D renderer uses texture alpha for cutouts and combines partial texel alpha
with material opacity; RGB-only textures retain the legacy luminance-cutout
fallback for compatibility.

Level files can define terrain plus static geometry. Use `static_visual` for
catalog-backed level meshes and `solid_box` for quick inline-color debug shapes:

```txt
terrain -8 -8 16 16 0.5 0.08 wave 0.12 0.45 0.35
terrain_color 80 110 72
static_visual floor floor_tile 0 -0.1 0.75 0 0 0 8 0.2 9.5 true
static_visual back_wall wall_panel 0 1.2 -4.1 0 0 0 8 2.4 0.2 true
solid_box debug_block 2 0.5 0 1 1 1 200 80 60 false
```

`LevelCatalog` and `LevelSession` provide the engine-side foundation for
enterable buildings and other separately loaded worlds. Levels use stable
`LevelId` values and opaque loader keys; portals name a destination spawn.
The session emits ticketed `Load` then `Swap` commands while exposing fade and
loading progress, leaving filesystem, procedural, or network loading to the
host game.

`ParticleSystem3D` is a deterministic, renderer-independent simulation for
leaves, rain, ash, sparks, and similar effects. `ParticleEmitter3D` controls
the bounded spawn volume and physics, while `WindField3D` supplies steady and
gusting acceleration. Games can render the resulting `Particle3D` slice with
their own mesh batching or effect renderer.


## Roadmap

The prioritized engine, Studio, hosted API, marketplace, and consumer migration
backlog lives in [`LANTERN-TODO.md`](LANTERN-TODO.md).

## License

Lantern Engine is licensed under the [GNU General Public License, version 3 only](LICENSE)
(`GPL-3.0-only`). Third-party components retain their own licenses.
