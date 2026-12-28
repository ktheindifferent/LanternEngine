# Run Lantern with RustV

Lantern’s default build combines the [native RustV engine](../src/native/lib.rv) with [portable RustV modules](../src/rustv). Applications keep the public Cargo API, including `Frame`, `Vec3`, `Mat4`, `Camera3D`, `Aabb` and `Color`.

- [Build the engine](#build-and-test) or [run an SDK scene](#build-a-scene-with-the-lantern-sdk)
- [Start a game](#start-a-game-on-desktop-and-in-a-browser) and [choose a scene budget](#choose-a-scene-budget-at-startup)
- [SDL builds](#build-with-a-local-rustv-sdl-checkout), [WebGL](#keep-webgl-input-responsive) and [Android APKs](#build-a-local-android-apk-with-rustv)
- [Source map](#where-to-change-the-engine), [engine reference](engine.md) and [change review](#check-a-change)

## Build and test

Install the [native prerequisites](../README.md#native-prerequisites) and a matching `rustv1` and `rustv-import` pair from [RustV 0.1.0-dev](https://github.com/ktheindifferent/RustV/tree/3537d2eef3aec698d76869e405850b3b4375ac2a). Use the SDK for your **build machine** even when targeting another platform. Keep both executables together. Build the pair in the RustV checkout with `make build/rustv1 build/rustv-import build/sdk.version`. Put them on `PATH`, point `RUSTV_SDK` at the SDK directory, or select the compiler directly with `RUSTV_COMPILER`.

```sh
export RUSTV_COMPILER=/absolute/path/to/rustv1
"$RUSTV_COMPILER" --version
"$RUSTV_COMPILER" project verify src/native
cargo test --locked
cargo run --locked --example native_scene
```

For a headless comparison, run

```sh
cargo test --locked --no-default-features
cargo test --locked --lib --features gltf-import
scripts/check-rustv.sh
```

Both configurations require RustV. The `rustv` feature is enabled by default. Disabling it selects the reference calculations in the native modules. The same native engine still manages scene resources, drivers, window lifetime, input, audio, model loading, graphics submissions and platform callbacks.

## Compile the engine directly on Linux

Use [the RustV build driver](../src/sdk_build.rv) for the two-library Linux
SDK. It translates the engine and binds a local RustV-SDL library. The
Cargo compatibility build is independent of this path.

Set `RUSTV_COMPILER` to the absolute path of a RustV compiler with its
matching importer. Set `RUSTV_SDL_DIR` to a checkout of
[RustV-SDL](https://github.com/ktheindifferent/RustV-SDL). From the
LanternEngine root, create a new output directory for each build.

```sh
mkdir -p target
out=$(mktemp -d "$PWD/target/lantern.XXXXXXXX")
backend=$(command -v rustc)
cmake -S "$RUSTV_SDL_DIR/port/cmake" -B "$out/sdl" -G Ninja \
    -DRUSTV_SDL_PROFILE=full -DRUSTV_SDL_BINDINGS=ON \
    -DRUSTV_COMPILER="$RUSTV_COMPILER" -DRUSTV_NATIVE_RUSTC="$backend"
cmake --build "$out/sdl" --target SDL3-rustv
"$RUSTV_COMPILER" project lower src/sdk_build.rv > "$out/build_engine.rs"
"$backend" --edition=2024 "$out/build_engine.rs" -o "$out/build-engine"
"$out/build-engine" "$RUSTV_COMPILER" "$backend" "$out/sdl/libsdl3_sys.rlib" "$out/engine"
```

Keep `engine/liblantern_engine.rlib` and `sdl/libsdl3_sys.rlib` together.
The second library contains the RustV client declarations and SDL objects.
The driver uses the installed Rust backend and ordinary system libraries.
It never resolves packages. For a smaller player that consumes prepared
packs, append `--player` to omit the [authoring modules](model_asset_packs.md#import-a-scene).
Use `--test` with a fresh output directory to build a test binary. Check
the builder's own option handling on the host with the first two commands.

```sh
"$backend" --edition=2024 --test "$out/build_engine.rs" -o "$out/options"
"$out/options"
"$out/build-engine" "$RUSTV_COMPILER" "$backend" "$out/sdl/libsdl3_sys.rlib" "$out/checks" --test
SDL_VIDEO_DRIVER=dummy SDL_AUDIO_DRIVER=dummy "$out/checks/lantern-tests" model_gltf::
```

## Cross-compile for ARM64 Linux

Use an x86-64 Linux development host with the GNU ARM64 linker
`aarch64-linux-gnu-gcc`, a backend with the `aarch64-unknown-linux-gnu`
target and a matching ARM64 glibc sysroot. Follow
[the ARM64 setup](https://github.com/ktheindifferent/RustV-SDL/blob/main/docs/linux-arm64.md)
for the target libraries. Use the compiler, backend, output directory and
host `build-engine` tool from [the Linux build](#compile-the-engine-directly-on-linux).
You can skip both x86-64 library builds.

```sh
cmake -S "$RUSTV_SDL_DIR/port/cmake" -B "$out/sdl-arm64" -G Ninja \
    -DRUSTV_SDL_TARGET=linux-arm64 -DRUSTV_SDL_PROFILE=full \
    -DRUSTV_SDL_BINDINGS=ON -DRUSTV_COMPILER="$RUSTV_COMPILER" \
    -DRUSTV_NATIVE_RUSTC="$backend"
cmake --build "$out/sdl-arm64" --target SDL3-rustv
api="$out/sdl-arm64/libsdl3_sys.rlib"
"$out/build-engine" "$RUSTV_COMPILER" "$backend" "$api" "$out/arm64" --linux-arm64
"$RUSTV_COMPILER" project lower src/native/examples/rustv_ink.rv > "$out/ink.rs"
"$backend" --edition=2024 -O --target=aarch64-unknown-linux-gnu \
    -Clinker=aarch64-linux-gnu-gcc -L "$out/sdl-arm64" \
    --extern "lantern_engine=$out/arm64/liblantern_engine.rlib" \
    --extern "sdl3_sys=$api" "$out/ink.rs" -o "$out/ink"
```

Run `ink` on the target for an interactive window. For a headless smoke
test, set `QEMU_LD_PREFIX` to the ARM64 userland with its loader and
device libraries. In a private dummy session, run the controller tests
serially so each can own the SDL event queue.

```sh
"$out/build-engine" "$RUSTV_COMPILER" "$backend" "$api" "$out/arm-tests" --linux-arm64 --test
(
    export SDL_VIDEO_DRIVER=dummy SDL_AUDIO_DRIVER=dummy SDL_RENDER_DRIVER=software
    LANTERN_CAPTURE_FRAME="$out/arm.ppm" qemu-aarch64 "$out/ink"
    qemu-aarch64 "$out/arm-tests/lantern-tests" --test-threads=2
    qemu-aarch64 "$out/arm-tests/lantern-tests" --ignored --test-threads=1
)
```

The native game, engine and SDL bindings must target the same architecture.
Use `--player` for a runtime without authoring support. When comparing
captures of `sdl3_demo` across machines, set the same fresh `XDG_DATA_HOME`
path on both. The console draws the save directory in the frame.

## Cross-compile for Win64

Build a Windows game on x86-64 Linux with the `x86_64-pc-windows-gnu`
backend target, MinGW-w64 GCC and `x86_64-w64-mingw32-windres`.
Use the compiler, backend, fresh output directory and host `build-engine`
from [the Linux instructions](#compile-the-engine-directly-on-linux).
You can skip the Linux SDL and engine builds.

```sh
cmake -S "$RUSTV_SDL_DIR/port/cmake" -B "$out/sdl-win64" -G Ninja \
    -DRUSTV_SDL_TARGET=windows -DRUSTV_SDL_PROFILE=engine \
    -DRUSTV_SDL_BINDINGS=ON -DRUSTV_COMPILER="$RUSTV_COMPILER" \
    -DRUSTV_NATIVE_RUSTC="$backend"
cmake --build "$out/sdl-win64" --target SDL3-rustv
api="$out/sdl-win64/libsdl3_sys.rlib"
"$out/build-engine" "$RUSTV_COMPILER" "$backend" "$api" "$out/win64" --win64
"$RUSTV_COMPILER" project lower src/native/examples/rustv_ink.rv > "$out/ink.rs"
"$backend" --edition=2024 -O --target=x86_64-pc-windows-gnu \
    -Clinker=x86_64-w64-mingw32-gcc -L "$out/sdl-win64" \
    --extern "lantern_engine=$out/win64/liblantern_engine.rlib" \
    --extern "sdl3_sys=$api" "$out/ink.rs" -o "$out/ink.exe"
cp "$out/sdl-win64/SDL3.dll" "$out/"
```

Run `ink.exe` on Windows with the matching [RustV-SDL
DLL](https://github.com/ktheindifferent/RustV-SDL/blob/main/docs/direct.md#win64-clients)
beside it. Keep `libSDL3.dll.a` next to the binding during linking. Use
`--player` for a runtime without asset authoring. To build the engine tests
in a separate directory, run the following commands on the development host.

```sh
"$out/build-engine" "$RUSTV_COMPILER" "$backend" "$api" "$out/win-tests" --win64 --test
cp "$out/sdl-win64/SDL3.dll" "$out/win-tests/"
```

For a headless test with a 64-bit Wine installation, point `WINEPREFIX`
at a disposable directory. The Windows build omits the Linux virtual
device tests. Use a Windows display to check presentation and physical input.

```sh
(
    export SDL_VIDEO_DRIVER=dummy SDL_AUDIO_DRIVER=dummy SDL_RENDER_DRIVER=software
    cd "$out"
    LANTERN_CAPTURE_FRAME=ink.ppm wine ink.exe
    wine win-tests/lantern-tests.exe --test-threads=2
)
```

## Compile the browser worker directly

For a windowless game, build the driver above with `project lower` and
the backend. You can skip the CMake steps. The `--worker` form targets
`wasm32-unknown-unknown` and selects the player profile. Pass the RustV-SDL
declarations and the sysroot for your matching backend.

```sh
sysroot=$("$backend" --print sysroot)
"$out/build-engine" "$RUSTV_COMPILER" "$backend" --worker \
    "$RUSTV_SDL_DIR/bindings/native" "$sysroot" "$out/worker"
```

If you use RustV’s staged target, set `sysroot` to its `build/wasm-sysroot`
directory instead. Keep both `worker/liblantern_engine.rlib` and
`worker/libsdl3_sys.rlib` in the worker target’s library path. The latter
provides type declarations only. The worker host drives frame presentation,
input, audio buffers and storage. A desktop window loop needs a native build.
For SDL in a browser canvas, use the Emscripten build.

The optional `worker-builder = 1` metadata identifies this argument
order for the SDK. The driver requires a fresh output directory and a
sysroot containing `lib/rustlib/wasm32-unknown-unknown/lib`.

## Compile an Emscripten player directly

Use this path for an SDL application with a browser canvas and DOM storage.
It builds the eight-object RustV-SDL browser profile and a portable engine
library. No Cargo project or SDL source download is needed. Use a matched
RustV driver and importer, an edition 2024 backend with
`wasm32-unknown-emscripten` installed, CMake, Ninja and the Emscripten
tools on your path.

```sh
out="$PWD/target/web-client"
backend=$(rustup which rustc)
mkdir -p "$out"
cmake -S "$RUSTV_SDL_DIR/port/cmake" -B "$out/sdl" -G Ninja \
    -DRUSTV_COMPILER="$RUSTV_COMPILER" -DRUSTV_NATIVE_RUSTC="$backend" \
    -DRUSTV_SDL_TARGET=wasm -DRUSTV_SDL_PROFILE=engine -DRUSTV_SDL_BINDINGS=ON
cmake --build "$out/sdl" --target SDL3-rustv
"$RUSTV_COMPILER" project lower src/sdk_build.rv > "$out/driver.rs"
"$backend" --edition=2024 "$out/driver.rs" -o "$out/build-engine"
"$out/build-engine" "$RUSTV_COMPILER" "$backend" "$out/sdl/libsdl3_sys.rlib" \
    "$out/engine" --emscripten --player
```

Use a fresh `engine` directory for each invocation. The driver embeds the
localStorage callback as an Emscripten data segment and links the selected
RustV-SDL binding. Supply that same binding when linking your player.
Omit `--player` to include the offline scene importer.

For a small browser test, build [the storage demo](../src/native/examples/storage_demo.rv).
Serve the output directory locally and open the test page. Refresh it and
look for a second visit in the browser console. The demo saves four bytes
under a Unicode key and removes its in-progress marker.

```sh
"$RUSTV_COMPILER" project lower src/native/examples/storage_demo.rv > "$out/visits.rs"
"$backend" --edition=2024 --target=wasm32-unknown-emscripten \
    -Ctarget-feature=+simd128 -Copt-level=2 \
    --extern "lantern_engine=$out/engine/liblantern_engine.rlib" \
    -L "$out/engine" -L "$out/sdl" "$out/visits.rs" -o "$out/visits.js"
printf '%s\n' '<!doctype html><meta charset="utf-8"><script src="visits.js"></script>' > "$out/index.html"
python3 -m http.server --bind 127.0.0.1 --directory "$out" 8080
```

A WebGL player also needs its own canvas, input bindings, stack budget
and Emscripten exports. Keep these with the application. The standalone
builder does not set a game's entry points.

## Build a scene with the Lantern SDK

If you have a Linux Lantern SDK with this LanternEngine revision
built in, use the [scene builder](../scripts/rustv-example.sh). It uses
the engine, SDL and dependencies installed in the SDK. You can build a
scene offline without invoking Cargo. This path runs the installed engine.
When editing engine code, use the Cargo build above to exercise your changes.

```sh
export RUSTV_SDK=/absolute/path/to/lantern-sdk
"$RUSTV_SDK/rustv1" --lantern
"$RUSTV_SDK/rustv1" --sdl
scripts/rustv-example.sh rustv_ink
target/rustv/rustv_ink
```

Check the reported LanternEngine commit against `git rev-parse HEAD`.
A driver that prints `Lantern core` needs the Cargo build above or a
[Lantern-enabled SDK](https://github.com/ktheindifferent/RustV/blob/main/docs/lantern.md).
The script tries `RUSTV_SDK/rustv1` first, then `RUSTV_COMPILER` and finally
`rustv1` on your path.

For a windowless example, export the Chimes demo or compile its tests.

```sh
scripts/rustv-example.sh rustv_chimes -o target/chimes
target/chimes --wav target/chimes.wav
scripts/rustv-example.sh --test rustv_chimes
target/rustv/rustv_chimes-tests
```

You can also pass a single file that starts with `use rust native;`.
For example, save this as `swatch.rv`.

```rustv
use rust native;
use lantern_engine::Color;

fn main() {
    let ink = Color::rgb(19, 41, 83);
    println!("{} {} {}", ink.r(), ink.g(), ink.b());
}
```

The 0.1.0 development SDK accepts this file directly. For a native project,
pass the directory containing `main.rv` instead.

```sh
mkdir -p target/rustv
"$RUSTV_SDK/rustv1" build --lantern-host swatch.rv -o target/rustv/swatch
target/rustv/swatch
```

The scene helper also accepts names of bundled examples, `--logic` and `--test`.
Run `scripts/rustv-example.sh swatch.rv` followed by
`target/rustv/swatch`. It prints `19 41 83`. The scene can return unit
or a `result<(), E>` with a displayable error. The [startup module](../scripts/sdk/start.rv)
calls the [native host](../scripts/sdk/host.rv), which starts the scene.

### Keep a scene in several files

Pass a folder containing `main.rv` to the same command. Each native file
starts with `use rust native;`. Save the following as `study/main.rv`.

```rustv
use rust native;
mod paper;

fn main() {
    let color = paper::swatch();
    println!("{} {} {}", color.r(), color.g(), color.b());
}
```

Define the color and its test in `study/paper.rv`.

```rustv
use rust native;
use lantern_engine::Color;

pub fn swatch() -> Color {
    Color::rgb(19, 41, 83)
}

#[test]
fn reads_blue() {
    assert_eq!(swatch().b(), 83);
}
```

```sh
scripts/rustv-example.sh study
target/rustv/study
scripts/rustv-example.sh --test study
target/rustv/study-tests
```

This prints `19 41 83` and runs the test from `paper.rv`. For a nested
module, put `mod ink;` in `paper.rv` and define it in `paper/ink.rv`.
Use `super::` and `self::` within the scene. The SDK owns the crate root.
The directory form sets `CARGO_MANIFEST_DIR` to the scene folder. For
assets, use `include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tile.png"))`.
The compiler writes generated modules to a temporary directory.

Use the Cargo build for additional dependencies. [The SDK smoke test](../tests/rustv_example.sh)
checks both forms and verifies that a failed rebuild keeps the last working program.

### Share portable logic with a native scene

Here is a little beacon that brightens for ten ticks and fades for ten.
Save the timing rule as `glow.rv`. This is ordinary portable RustV.
You can use the same rule in a second renderer or a simulation.

```rustv
fn glow(int tick) -> int {
    let phase = tick % 20;
    if phase < 10 { return 40 + 20 * phase; }
    return 40 + 20 * (20 - phase);
}
```

Save the native scene as `beacon.rv`. The driver puts the rule in
`crate::rustv` with an `rv_` prefix. A portable `int` crosses this boundary as a native `u64`.
The scene owns the colors and the test can call both sides.

```rustv
use rust native;
use crate::rustv;
use lantern_engine::Color;

fn light(u64 tick) -> Color {
    Color::rgb(43, rustv::rv_glow(tick) as u8, 157)
}

fn main() {
    for tick in [0, 5, 10, 15, 20] {
        println!("{} {}", tick, light(tick).g());
    }
}

#[test]
fn repeats() {
    for tick in 0..20 {
        assert_eq!(light(tick), light(tick + 20));
    }
}
```

```sh
scripts/rustv-example.sh --logic glow.rv beacon.rv
target/rustv/beacon
scripts/rustv-example.sh --test --logic glow.rv beacon.rv
target/rustv/beacon-tests
```

The green channel goes from 40 to 140 to 240 and back to 40. Try
changing the multiplier in `glow.rv` to 12 and rebuilding.

For several rules, pass `--logic rules` to compile the `*.rv` files
directly inside `rules/` together. Keep the native scene in its own
file or directory. The builder supplies the portable entry point, so
define `main` only in the native scene.

## Start a game on desktop and in a browser

Give [`Engine::play`](../src/native/engine.rv) the game by value.
This RustV function starts any game that supplies a graphics submission.

```rustv
use rust native;

use lantern_engine::prelude::*;

pub fn launch<G: Game + 'static>(G game) -> result<(), text> {
    let mut config = EngineConfig::new("My game", 640, 360);
    config.graphics_backend = GraphicsBackendKind::gpu();
    Engine::from_config(config)?.play(game)
}
```

The engine owns the game. On desktop and Android, `play` returns when
the game quits. On Emscripten, it registers an animation callback and
returns immediately so the browser can paint and dispatch events.
Use `Engine::run(&mut game)` to borrow a game on native platforms.
Calling that blocking loop in a browser returns an error.

- `GraphicsBackendKind::gpu()` requests SDL GPU on native platforms
  and WebGL 2 on Emscripten. Initialization failures reach the caller.
- Use `GraphicsBackendKind::Software` for a software-only game such as
  [Ink](#draw-and-replay-with-lantern-ink).
- Keep `Auto` on desktop for a game that can fall back to `Game::render`.
  Inspect `engine.graphics_backend()` before loading expensive assets.

## Run a behavior graph

Save this as `sunrise.rv`. The three nodes start a clock, wait half a
second and turn on the courtyard lights. Each `edge` line names a source
node, its output, a destination and its input. The two numbers after a
node ID place it in the editor.

```rustv
use rust native;
use lantern_engine::prelude::*;

fn main() {
    let source = "lantern_behavior 2
id sunrise
node start 0 0 game_start
node dawn 180 0 wait 0.5
node light 360 0 world set_flag courtyard_lit true
edge tick start out dawn in
edge shine dawn out light in
";
    let graph = BehaviorAsset::parse(source).unwrap().asset;
    let mut runtime = BehaviorRuntime::new(graph.compile().unwrap());
    let mut world = WorldRuntime::new(WorldBuilder::new().build());
    let mut host = NoopBehaviorHost;
    runtime.dispatch(&BehaviorEvent::GameStart);
    let first = runtime.advance(0.0, &mut world, &mut host);
    assert_eq!(first.executed_nodes, ["start", "dawn"]);
    assert!(!world.state().flag("courtyard_lit"));

    runtime.set_breakpoint("light", true);
    assert!(runtime.advance(0.5, &mut world, &mut host).paused);
    runtime.step_once();
    let step = runtime.advance(0.0, &mut world, &mut host);
    assert_eq!(step.executed_nodes, ["light"]);
    assert!(world.state().flag("courtyard_lit"));
    println!("Courtyard lights on");
}
```

Build with `scripts/rustv-example.sh sunrise.rv` and run
`target/rustv/sunrise`. In a game, pass elapsed seconds to `advance`
each frame. Read `world.state().flag("courtyard_lit")` to choose the
lighting for that frame. Remove the breakpoint for uninterrupted play.

Use `graph.diagnostics()` to inspect a graph while editing. `BHV030`
identifies the edge that closes a flow cycle. `BHV041` warns about nodes
that no event can reach. The [portable traversal](../src/rustv/flow.rv)
checks both properties without a recursive call for each node. It walks
outputs in declaration order, then follows each output's edges by ID.

### Schedule a repeating behavior

Replace `game_start` with `timer 2` in the graph above to start the
sequence every two seconds. Timer nodes activate during `advance`.
For this version, omit `dispatch` and the breakpoint. A `wait` node adds
a delay each time it receives an input. A `timer` node keeps its own
schedule from time zero.

If a frame takes five seconds, a two-second timer fires once on that
frame. Its next deadline is six seconds after the start. A zero-length
update cannot replay the missed activations. Even when a very short
interval no longer changes the clock's floating-point value, the next
deadline advances to a later representable time.

Use `runtime.set_step_budget(n)` to limit work per update. When more
timers are ready than the budget allows, older deadlines run first, then
node IDs break ties. Check `report.budget_exhausted` to see whether work
remains for a later update.

### Pause a busy graph

The runtime picks the earliest ready node. A single output connected to
several nodes schedules its edges by edge ID. Nodes queued for the same
instant keep their insertion order across frames. A breakpoint leaves
the stopped node at the front. Call `runtime.step_once()` and then
`advance` to execute that node, or `runtime.continue_execution()` to
resume until the next breakpoint. `pending_count()` includes future
waits. It can be positive while `budget_exhausted` is false.

After `advance`, inspect `report.trace` for every event in the frame.
For a debugger that spans frames, call `runtime.set_trace_limit(32)` and
read `runtime.recent_trace()`. The history keeps the newest 32 events in
execution order, even if one frame alone produces more. Reducing the
limit trims the history immediately. Setting it to zero stops copying
events into history and leaves the frame report intact.

Use `runtime.reset()` to discard pending work and restart the graph clock.

## Choose a scene budget at startup

Once `Engine::from_config` succeeds, `engine.graphics_backend()` tells you
which path Lantern selected. For SDL GPU, `engine.gpu_adapter_info()`
reports the effective presentation mode, shader formats and multisampling.
Use `engine.gpu_device_info()` to check the native device before loading
large meshes and shadow maps.

```rustv
use rust native;
use lantern_engine::Engine;

fn smaller_scene(&Engine engine) -> bool {
    engine.gpu_device_info()
        .is_some_and(|device| device.is_software_renderer())
}
```

The [device information](../src/native/gpu/device.rv) includes optional
device and driver names and a driver version. Lantern copies them at startup.
The software hint recognizes SwiftShader, LLVMpipe, Lavapipe, Softpipe
and the Microsoft Basic Render Driver. A missing or unfamiliar driver
returns false. Keep a manual quality setting and check feature support
separately. For the CPU canvas and WebGL the method returns `none()`.
[Browser games](#keep-webgl-input-responsive) can use
`browser_low_power_adapter()` after the WebGL context opens.

## How the build works

* Files in [src/native](../src/native) start with `use rust native;`. This profile preserves ownership, traits, macros, platform bindings and target-specific configuration. It uses the Rust backend and Cargo dependencies. Edit these files for the engine, examples and tests. For example, `"$RUSTV_COMPILER" project lower src/native/engine.rv` displays the generated code for one module.
* The [build script](../build.rs) uses `project emit --modules-only` to generate the native module tree in Cargo’s `OUT_DIR`. The small Cargo entry points include that output. [The SDK-facing declarations](../src/native/sdk) are RustV too. Older binding builders read four specific `src/*.rs` files directly from the Git archive. After editing a declaration under `src/native/sdk`, run `scripts/rustv-api.sh --write` to refresh those generated copies. `scripts/check-rustv.sh` checks that the copies match. Cargo executes the code lowered from the RustV modules.
* Every build compiles [the PNG kernels](../src/rustv/png.rv) with `emit-sync --slices`. The `gltf-import` feature adds [scene import](model_asset_packs.md#import-a-scene), [matrix decomposition](../src/rustv/gltf_transform.rv) and [JPEG and WebP import](../src/rustv/image_import.rv). The `rustv` feature compiles the rest of the portable group. The adapter modules in [src/native/rustv](../src/native/rustv) translate records, borrow scratch storage and supply callbacks. The public API stays usable from Cargo games without a second graphics loop or runtime interpreter.
* The normal Cargo build uses the platform’s configured SDL dependency. A Lantern-enabled RustV SDK can select its own SDL implementation when it builds the binding. Check that choice with `rustv1 --sdl`.

## Build with a local RustV-SDL checkout

The Cargo build works with the SDL version in `Cargo.lock`. If you have
a matching RustV-SDL checkout, you can also build the SDL implementation
directly from its RustV modules. Use the regular RustV 0.1.0-dev driver on a
Linux x86-64, ARM64 or RV64GC host with glibc, Ninja, CMake 3.20 or later
and a matching Rust backend. For the same SDL declarations and device set
as the native RustV SDK, select the full profile and enable bindings.

```sh
export RUSTV_COMPILER=/absolute/path/to/rustv1
export RUSTV_SDL_DIR=/absolute/path/to/RustV-SDL
export RUSTV_SDL_DIRECT=1 RUSTV_SDL_BINDINGS=1 RUSTV_SDL_PROFILE=full
"$RUSTV_SDL_DIR/tools/cargo.sh" test --locked --lib --features gltf-import
```

Lantern uses `sdl3_sys` for the window, renderer, textures, audio stream
and input event union. Both build paths use the same typed calls. In a
game, use `Input::text_input()` for committed text, `Input::dropped_files()`
for paths and `Input::dropped_file_events()` for paths with positions.
Read them during the frame in which they arrive. A file is available
even when the desktop never sends the end of a drop batch.

### Preview a name

For a field that appends to a name, call `prepare_editor` before creating
the first engine. Call `edit_name` in each focused update and draw its
return value. Pass the measured horizontal caret offset in logical pixels.
If the player cancels a conversion, the saved name stays unchanged.

```rust
use rust native;
use lantern_engine::{Engine, EngineControl, Input};

fn prepare_editor() {
    let _ = Engine::request_text_editing();
}

fn edit_name(&Input input, &mut EngineControl control, &mut text name, i32 caret) -> text {
    control.set_text_input(true);
    control.set_text_input_area((18, 24, 230, 28), caret);
    name.push_str(input.text_input());
    let mut display = name.clone();
    if let some(edit) = input.text_editing() {
        display.push_str(&edit.text);
    }
    display
}
```

When the field loses focus, call `control.set_text_input(false)`. Keep
provisional text out of saved games and replays. For a selection inside a
document, replace the selected range only when committed text arrives.
Use `edit.start` and `edit.length` to highlight a selection inside the
preview. Both count Unicode scalars.

### Accept a drop

Use `Input::dropped_text_events()` for text dragged into the window. This
text stays separate from typed or pasted text. Files and text carry their
own coordinates, so use those when choosing a target. To handle a mixture
of files and text, iterate `drop_events()` once in arrival order.

```rust
use rust native;
use lantern_engine::{DropEvent, Input};

fn show_drop(&Input input) {
    for event in input.drop_events() {
        match event {
            DropEvent::Begin => println!("Drag started"),
            DropEvent::Position(x, y) => println!("Over {x}, {y}"),
            DropEvent::File(file) => println!("File at {}, {}", file.x, file.y),
            DropEvent::Text(item) => println!("{} bytes of text", item.value.len()),
            DropEvent::Complete => println!("Drag finished"),
        }
    }
}
```

The iterator borrows the current frame. Copy a path or text if you need
it later. A browser can provide a temporary file in its virtual file system.
Read its contents before closing the window. Process each payload when it
arrives since a drag may cross several frames. `InputReplay` leaves out
paths and text. Record only the actions that the game should reproduce.

On Linux, run the event test in its own process with dummy drivers.
It pastes UTF-8 text, checks that the matching text event is counted
once, then receives an independent text commit, a wheel movement and
a file drop. A second test sends provisional text, checks the position of
candidates, changes window focus and confirms that only the final commit
reaches the field. Both tests use the same filter below.

```sh
SDL_VIDEO_DRIVER=dummy SDL_AUDIO_DRIVER=dummy SDL_RENDER_DRIVER=software \
  cargo test --locked --lib typed_events_reach -- --ignored --test-threads=1
```

The wrapper builds the smaller engine driver set in `target/rustv-sdl`.
It passes Cargo a target-specific library path and content digest.
Use `RUSTV_SDL_TARGET_DIR` for a separate cache or `RUSTV_SDL_PROFILE=full`
for additional SDL devices. A regular `cargo test` uses the original
Cargo build independently of this wrapper.

To compile the SDL declarations from RustV too, use a matching checkout
that contains `bindings/Direct.cmake` and enable the bindings with

```sh
RUSTV_SDL_BINDINGS=1 "$RUSTV_SDL_DIR/tools/cargo.sh" test --locked --lib
```

This option uses the RustV port of `sdl3-sys 0.6.8+SDL-3.4.14`.
Cargo selects the locally lowered package for that invocation. Its features
and dependencies match the locked package. Other Cargo dependencies are
unchanged. Set `RUSTV_SDL_BINDINGS=0` to use the registry declarations
with the same direct library. The option also works with the Win64 and
Android commands below.

For ARM64 Linux with glibc, use a RustV-SDL checkout supporting the
`linux-arm64` target. With the ARM64 GNU toolchain installed and the
`aarch64-unknown-linux-gnu` Rust backend target available, add

```sh
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc
export CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc
export CXX_aarch64_unknown_linux_gnu=aarch64-linux-gnu-g++
"$RUSTV_SDL_DIR/tools/cargo.sh" test --locked --lib --target aarch64-unknown-linux-gnu --no-run
```

Run the resulting test executable on the target, or set Cargo's target runner
to an ARM64 emulator with a suitable glibc sysroot and remove `--no-run`.

## Cross-compiling with an external SDL

For Windows, install the target toolchain and build or obtain SDL 3.4.14
for the same architecture. Use the directory containing `libSDL3.dll.a`
for MinGW or `SDL3.lib` for MSVC. For example, from a Linux host with
MinGW-w64 and the GNU Windows Rust target installed, run

```sh
export LANTERN_SDL3_LIB_DIR=/absolute/path/to/windows/lib
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
cargo test --locked --target x86_64-pc-windows-gnu --lib --no-run
```

Place the matching `SDL3.dll` alongside the resulting executable before
running it on Windows. During cross-compilation the build script skips
`sdl3-config` and `pkg-config` on the host. Without an explicit directory,
the target linker searches its normal library paths. The build still uses
the host RustV compiler to lower the engine. Linux, Android and Emscripten
use `sdl3-sys` and ignore this setting. Their default build compiles SDL
from source. The direct build supplies the corresponding library to the binding.

A RustV-SDL checkout with Win64 Cargo support can supply the library
and select it for this invocation. Set `RUSTV_SDL_DIR` to that checkout
and keep the Windows application linker configured as above. The Windows
binding selects `assert-level-release` explicitly because the Cargo
override bypasses the default selection in the SDL build script.

```sh
export RUSTV_SDL_DIRECT=1
export RUSTV_SDL_DIRECT_DIR="$PWD/target/sdl-win64"
"$RUSTV_SDL_DIR/tools/cargo.sh" test --locked --lib --no-run --target x86_64-pc-windows-gnu
```

Run the test executable with `$RUSTV_SDL_DIRECT_DIR/SDL3.dll` beside it.
For an MSVC application use `--target x86_64-pc-windows-msvc` with the
matching SDK and linker. The SDL build needs MinGW-w64 for the DLL and
`llvm-dlltool` for the MSVC import library.

To exercise the Windows presentation backends, use the same environment and build

```sh
cargo build --locked --target x86_64-pc-windows-gnu --example sdl3_demo --example native_scene
```

Copy `SDL3.dll` and the [demo assets](../examples/assets) folder beside
the two executables in `target/x86_64-pc-windows-gnu/debug/examples`.
Keep the folder name `assets`. The demo watches these files for live reload.
In a source checkout it can also read `examples/assets` directly. Set
`LANTERN_CAPTURE_FRAME=frame.ppm` before running either example for a
single frame. The native scene needs a Vulkan-capable driver on Windows.

## Save and reopen a game

Run [storage_demo](../src/native/examples/storage_demo.rv) twice. The
visit counter increases each time. The example also saves four binary
bytes under `saves/夜/slot-1`, reads them back and lists both namespaces.
It deletes a temporary marker after a successful save.

```sh
cargo run --locked --example storage_demo
# Or use the engine already installed in your Lantern SDK.
scripts/rustv-example.sh storage_demo
target/rustv/storage_demo
```

Use [`StorageBackend`](../src/native/storage.rv) to share save and load code
between a game and its tests. A missing key returns `ok(none())`. Use
`read_bytes` and `write_bytes` for binary data. For a few named settings,
`StorageDocument` stores one `key=value` pair per line.

```rust
use rust native;
use lantern_engine::{MemoryStorage, StorageBackend, StorageDocument, StorageNamespace};

fn visit(&impl StorageBackend store) -> result<u32, text> {
    let key = StorageNamespace::settings().key("progress.cfg")?;
    let mut progress = StorageDocument::load(store, &key)?.unwrap_or_default();
    let count = progress.parse_value("visits", 0u32).saturating_add(1);
    progress.set("visits", count);
    progress.save(store, &key)?;
    ok(count)
}

fn main() -> result<(), text> {
    let store = MemoryStorage::new();
    assert_eq!(visit(&store)?, 1);
    assert_eq!(visit(&store)?, 2);
    ok(())
}
```

In the game, import `StorageProvider` and `StorageScope` and use
`StorageProvider::for_app("MyGame", StorageScope::UserData)?`.
Keep the app ID stable across updates. It accepts ASCII letters, digits,
periods, underscores and hyphens. The single names `.` and `..` are reserved.

The [portable storage module](../src/rustv/storage.rv) checks logical names.
Use relative UTF-8 paths. It accepts both slash styles, combines repeated
separators and rejects roots, drive prefixes, NULs and `.` or `..` components.
Choose filenames your target filesystem accepts. A key must end with a
name. For `list_keys`, pass `"saves/"` to find entries in that namespace,
`"saves/slot"` for a name prefix or `""` for the whole store.
The lower-level `FileStorage` methods that take a native `Path` still use
the host filesystem's spelling.

Desktop builds save to the user's data directory. On the web, the browser
owns the data. Local storage is scoped to the page's origin and Lantern
prefixes keys with `lantern:MyGame:`. The browser can deny access or run
out of space, so handle errors when saving. Clearing site data removes
the saves. Keep secrets out of browser storage.

With the [Emscripten toolchain](#animate-a-model-in-webgl-2) active, build
the same example and run the [Playwright check](../tests/web_storage.mjs)
on an isolated test origin. It verifies reloads, Unicode names, malformed
data, quota errors and the separate SDL container with dynamic JavaScript evaluation disabled.

```sh
cargo build --locked --release --target wasm32-unknown-emscripten --example storage_demo
examples=target/wasm32-unknown-emscripten/release/examples
node tests/web_storage.mjs "$examples"
LANTERN_BROWSER=firefox node tests/web_storage.mjs "$examples"
```

### Store a private file

For a small per-user record, create `FileStorage` with a trusted application
data directory. Use `write_private(key, bytes)` to stage a new sibling,
sync its contents and replace the old record. An unsuccessful write
leaves the prior version in place. Concurrent writers replace entire
files. There is no transaction across files or guarantee of directory
durability after power loss.

`read_private(key, limit)` checks the byte limit before and during reading.
Missing records return `ok(none())`. The method rejects invalid files and
over-limit records. `delete_private(key)` returns whether a file was removed.
Use relative logical names. The prefix `.lantern-private-` is reserved in
each component. A crash can leave a temporary file with this prefix.

On Unix, newly created directories and files request modes 0700 and 0600
respectively. Read checks reject files with group or other permissions.
The methods reject links along the key and check the link count of regular
files on Unix. Windows rejects reparse points and inherits the directory's
access controls. Use an application-owned root with trusted ancestors.
Path checks cannot isolate a hostile process that can replace directories
during an operation. The contents are plaintext. Use an OS credential
store when encryption at rest is required.

See [the implementation and tests](../src/native/storage/private.rv).

### Use SDL storage

Use [`SdlStorage`](../src/native/storage/sdl.rv) when your game already
uses SDL containers. Pass the open container to the same `visit` function
above. Pick a stable organization and app name for user saves.

```rust
use rust native;
use lantern_engine::{SdlStorage, StorageBackend, StorageDocument, StorageNamespace};

fn main() -> result<(), text> {
    let store = SdlStorage::user("Lantern", "LanternStorageDemo")?
        .with_read_limit(1024 * 1024);
    if store.is_ready() {
        let visits = visit(&store)?;
        println!("Visit {visits}");
    }
    store.close()
}
```

A provider can finish opening on a later frame. In a game, keep the
container and check `is_ready()` on subsequent updates. The read limit
above rejects files larger than one MiB before allocating the buffer.
Call `close()` to check for errors when finishing a session. Dropping
the container also closes it.

* `SdlStorage::directory(&root)?` opens a writable directory. Create it
  first and use a directory your game controls.
  On Windows, opening a path such as `/Game/Saves` selects the current
  drive at that point. A drive-qualified path selects a specific drive.
  Use relative keys such as `profiles/one/state` inside the container.
* `SdlStorage::title(none())?` opens the default read-only assets.
  Use `SdlStorage::title(some(root.as_path()))?` to supply an asset root.
* `SdlStorage::user("Studio", "MyGame")?` asks SDL for user storage.
  Its location depends on the provider and can differ from the default
  `StorageProvider` path. Switching providers does not move old saves.

Try `cargo run --locked --example storage_demo -- --sdl` twice to see
the count change on desktop. In the browser this example's generic SDL
files live only until the page reloads. Use `StorageProvider::for_app`
for browser saves that survive a reload.

## Load images and sounds during a game

[`AssetQueue`](../src/native/assets/queue.rv) lets the game label each
request. The tag comes back with the bytes or the error, even when a
later request finishes first. A tag can be an enum, a name or a handle
into your scene. SDL only sees a slot number.

Try [the loading example](../src/native/examples/asset_queue.rv).
It creates a two-pixel PNG and a short chime in a temporary directory,
then loads and decodes both. It needs no window, sound device or network.

```sh
cargo run --locked --example asset_queue
```

To load a backdrop while playing, store an `AssetQueue` in your game.
Call `load` once when entering a scene. Then call `poll` in `update`.
This example decodes at most one image per update.

```rust
use rust native;
use lantern_engine::{AssetQueue, TextureAsset};

fn begin() -> result<AssetQueue<&'static str>, text> {
    let mut queue = AssetQueue::new(2)?;
    queue.load("assets/sky.png", "sky")?;
    ok(queue)
}

fn update(&mut AssetQueue<&'static str> queue) -> result<option<TextureAsset>, text> {
    if let some(read) = queue.poll() {
        let bytes = read.bytes.map_err(|reason| format!("{} failed: {reason}", read.tag))?;
        return ok(some(bytes.decode_png()?));
    }
    ok(none())
}
```

Use `decode_wav()` for sound or `as_bytes()` for another format.
Completed buffers can outlive their queue. Dropping one returns its
allocation to SDL. Dropping the queue waits for outstanding reads and
reclaims uncollected buffers. Keep it through the loading screen and
drop it before shutting down SDL.

* `is_full()` tells you when to hold back the next request. `pending()`
  counts requests until you collect them, including completed reads.
* `poll()` returning `none()` means there is no result available now.
  Keep polling on later updates until `is_empty()`. A command-line
  tool can also use `wait(Duration::from_millis(50))`.
* Use trusted local files. Opening the file and allocating a buffer for
  the entire file happen during submission. Capacity limits the number
  of files. For a byte limit before allocation, use
  [`SdlStorage::with_read_limit`](#use-sdl-storage).
* File transfers run on workers on desktop and Android. Decoding runs
  on the caller. In the browser, package files in the virtual filesystem.
  A transfer can finish immediately. A URL requires a separate download.

To exercise the virtual filesystem alongside the browser save tests,
build both examples and pass `--queue` to the same test runner.

```sh
cargo build --locked --release --target wasm32-unknown-emscripten --example storage_demo --example asset_queue
examples=target/wasm32-unknown-emscripten/release/examples
node tests/web_storage.mjs "$examples" --queue
LANTERN_BROWSER=firefox node tests/web_storage.mjs "$examples" --queue
```

## Make a small texture preview

`TextureAsset::downsample_box` returns a new texture. The source stays
available for the full-size view. Choose nonzero output dimensions no
larger than the original. This example halves each edge and keeps
single-pixel rows or columns.

```rustv
use rust native;
use lantern_engine::TextureAsset;

fn preview(&TextureAsset source) -> result<TextureAsset, text> {
    source.downsample_box((source.width / 2).max(1), (source.height / 2).max(1))
}
```

The [filter](../src/rustv/texture.rv) reads each source texel once.
A five-column image reduced to two columns groups the first two and
the last three. Each group averages the stored red, green, blue and
optional alpha bytes separately, rounding down. A fully transparent
pixel still contributes its RGB bytes. An opaque image with no alpha
plane stays compact. This works well for previews and packed data.
For lit materials with cutouts, let the renderer generate mip levels
with its color-space and alpha coverage rules.

## Embed a PNG in a game

Use `TextureAsset::from_embedded_png(include_bytes!("tile.png"))` to
ship a trusted texture beside your code. It works before the first window
opens and needs no file at runtime. To apply a smaller budget, pass the
source byte length, longest edge and total pixel limits together.

```rustv
use rust native;
use lantern_engine::{TextureAsset, TextureLoadLimits};

fn decode_tile(&[u8] bytes) -> result<TextureAsset, text> {
    TextureAsset::from_embedded_png_with_limits(bytes, TextureLoadLimits {
        max_source_bytes: 4 * 1024 * 1024,
        max_edge: 2048,
        max_pixels: 2048 * 2048,
    })
}
```

The [packaged image loader](../src/native/assets/embedded.rv) passes a
read-only memory stream to SDL 3.4.14. With the direct build, RustV-SDL
decodes the image. Lantern reads RGB rows at their actual stride, expands
palettes and keeps an alpha plane only for textures that need one. The
temporary surface and stream are released before the function returns.
The reference build and WebAssembly targets without SDL use the file
decoder on an in-memory buffer. It runs the same RustV PNG checks as a desktop file load.

Use `TextureAsset::load_png_with_limits(path, limits)` for user-supplied
files. Lantern bounds the file read, checks dimensions and allocates separate pixel and scratch buffers for `native.png_decode`. The codec accepts up to 67,108,864 pixels. A smaller `TextureLoadLimits` budget takes precedence. Run
`cargo test --locked --lib packaged_png` to check color channels, alpha,
indexed and 16-bit images, truncated inputs and the size limits.

## Save a frame as PNG

On a desktop with a working GPU, try
`LANTERN_CAPTURE_FRAME=lookout.png cargo run --locked --example rustv_lookout`.
Lookout saves its first presented frame, including the overlay, then exits.
In your own game set `EngineConfig::startup_capture_path` before startup or
call `EngineControl::capture_frame("view.png")` once during an update.
A `.png` suffix in any letter case keeps alpha. Other paths save RGB as
binary PPM. Neither path adds a readback to ordinary frames.

To keep the image in memory, call `capture_frame_pixels()` and pass the
`FrameCapture` received by `Game::frame_captured` to this helper. You can
also start with `FrameCapture::from_frame(&frame)` on a software canvas.

```rustv
use rust native;
use lantern_engine::FrameCapture;

fn screenshot(&FrameCapture frame) -> result<list<u8>, text> {
    frame.encode_png().map_err(|error| error.to_string())
}
```

The [SDL encoder](../src/native/capture/png_output.rv) reads the owned
RGBA pixels without opening a window. The reference build, targets
without SDL and images outside SDL 3.4.14's size limits use the
[RustV PNG writer](../src/rustv/png.rv) with caller-owned buffers.
Both `Frame` and `FrameCapture` also have a `write_png(path)` method.

For a sequence, save frames with zero-padded numbers such as `001.png`
and `002.ppm`. Call `write_contact_sheet("frames", "sheet.png",
ContactSheetConfig::default())` to assemble them in filename order.
A PNG sheet preserves the sampled alpha values.

## Animate a hinged lamp

A `TransformRig` describes a hierarchy of rigid parts. Make the base
the first joint and put the shade one unit above it. Turn the base
from 170° to −170°. A halfway blend travels ten degrees toward 180°.

Save this as `lamp.rv`. The program runs without a window.

```rustv
use rust native;
use lantern_engine::{Mat4, RigJoint, Timer, Transform3D, TransformRig, Vec3, pulse};

fn main() -> result<(), lantern_engine::RigError> {
    let base = Transform3D {
        rotation: Vec3::new(0.0, 170.0_f32.to_radians(), 0.0),
        ..Transform3D::default()
    };
    let shade = Transform3D {
        position: Vec3::new(0.0, 1.0, 0.0),
        ..Transform3D::default()
    };
    let rig = TransformRig::new(list![
        RigJoint::root("base", base),
        RigJoint::child("shade", 0, shade),
    ])?;
    let start = rig.bind_pose();
    let mut end = start.clone();
    end.local_mut(0).unwrap().rotation.y = -170.0_f32.to_radians();

    let mut timer = Timer::new(1.0);
    timer.tick(0.5);
    let pose = start.blended(&end, 1.0 - timer.fraction(1.0))?;
    let world = rig.model_matrices(&pose, Mat4::IDENTITY)?;
    let degrees = pose.local(0).unwrap().rotation.y.to_degrees();
    let brightness = pulse(0.5, 0.5, 0.25, 1.0);
    println!("{degrees:.0} degrees, {} parts, {brightness:.2} light", world.len());
    ok(())
}
```

```sh
scripts/rustv-example.sh lamp.rv
target/rustv/lamp
```

The output is `180 degrees, 2 parts, 1.00 light`. Use `world[0]` for
the base mesh and `world[1]` for the shade mesh. The shade inherits the
base’s rotation. For a moving target, call `pose.smooth_towards(&end, 6.0, dt)?`
on a mutable pose each frame, with `dt` in seconds.

[Portable RustV](../src/rustv/animation.rv) computes the timer,
brightness, blend fraction and shortest rotation on each axis. The
[native rig](../src/native/animation.rv) keeps the joint names and
local transforms. Joint indices must be in parent-first order.

Clock pulses and synthesized tones share `phase_sine`. The Win64 C
runtime rounds some phases differently. The [waveform tests](../src/native/math.rv)
check the same Linux reference bit streams on every target, then use double
precision to check each sample to 0.56 units in the last place. The Windows
test mixer uses the verified scalar while testing every channel bit, gain,
envelope and mix independently. Run `lantern-tests.exe math::waveform`
from [the Win64 build](#cross-compile-for-win64) to check both phase sets.

### Play a clip forward and backward

An `AnimationPlayer` keeps the playback position for one instance. Many
players can share a clip, each with a different speed and pose. This
example uses a two-second loop with three translation keys.

```rustv
use rust native;
use lantern_engine::{AnimationPlayer, PlaybackMode, Vec3, Vec3AnimationTrack};

fn main() {
    let track = Vec3AnimationTrack::linear(
        list![0.0, 1.0, 2.0],
        list![Vec3::ZERO, Vec3::X, Vec3::ZERO],
    );
    let mut player = AnimationPlayer::new(PlaybackMode::Loop);
    player.set_speed(-1.0);
    player.advance(0.25, 2.0);
    let position = track.sample(player.time()).unwrap();
    println!("{:.2} seconds, x = {:.2}", player.time(), position.x);
}
```

Save this as `loop.rv` and run `scripts/rustv-example.sh loop.rv`.
The program at `target/rustv/loop` prints `1.75 seconds, x = 0.25`.
Use `PlaybackMode::Once` to stop at either end. `seek` clamps the time
even for a loop. It leaves the play or pause state unchanged.

The [keyframe search](../src/rustv/animation.rv) borrows the original
time slice and finds the first key after the requested time by binary
search. Vector, quaternion and morph tracks use the same interval.
Step interpolation switches at the key itself. An empty track returns
`None`. Validate imported clips with `AnimationClip::validate_for_model`
before sampling.

### Sample shape weights without allocating each frame

`AnimationClip::sample` updates the rows already owned by a `ModelPose`.
For an individual `MorphWeightAnimationTrack`, pass a mutable slice to
`sample_into`. Each column describes the influence of one shape. Here
the first shape relaxes as the second takes over.

```rustv
use rust native;
use lantern_engine::prelude::*;

fn main() {
    let start = list![1.0, 0.0];
    let end = list![0.0, 1.0];
    let track = MorphWeightAnimationTrack::linear(list![0.0, 2.0], list![start, end]);
    let mut weights = [0.0; 2];
    for frame in 0..=4 {
        let t = frame as f32 * 0.5;
        if track.sample_into(t, &mut weights) {
            println!("{:.2} {:.2}", weights[0], weights[1]);
        }
    }
}
```

Save the program as `weights.rv` and run `scripts/rustv-example.sh weights.rv`.
The middle line prints `0.50 0.50`. To update a model directly, pass
the slice returned by `pose.morph_weights_mut(node)`. If a required key is missing or the
row widths disagree, `sample_into` returns `false` and leaves the slice
unchanged. Use `sample` when you want an owned copy.

### Build several skin palettes from one pose

Each skin selects its own joints and inverse bind matrices. When a model
has several skins, compute the global transforms once after sampling its
animation. Keep their original node order. The instance's world transform
belongs on the draw, after skinning.

```rustv
use rust native;
use lantern_engine::prelude::*;

fn palettes(&ModelAsset model, &ModelPose pose) -> result<list<SkinPalette>, ModelAnimationError> {
    let nodes = pose.global_matrices(model)?;
    let mut palettes = Vec::with_capacity(len(model.skins));
    for index in 0..len(model.skins) {
        let palette = SkinPalette::from_global_matrices(model, index, &nodes)?;
        push(palettes, palette);
    }
    ok(palettes)
}
```

For a single skin, `pose.skin_palette(model, index)` performs both steps.
`prepare_model_draws` already shares the global transforms across skins
and the palette across primitives that use the same skin. Nodes may appear
before their parents. The engine walks each branch iteratively and reports
the node involved if it finds a cycle or an out-of-range parent.

## Animate a model in WebGL 2

[Wind Study](../src/native/examples/native_model.rv) uses a two-joint banner
to show what changes when a game animates a model. Run it with SDL GPU.

```sh
cargo run --locked --release --example native_model
```

Try dragging the timeline to freeze a wave. Use **←** and **→** to
step a quarter second in either direction. **P** pauses or resumes the
wave. **R** reverses playback, including from a paused pose. Each action
in the bottom bar works with a click or tap.

For a fixed overlay stretched to the window, use
`control.window_extent().map_to_canvas(point, 640, 360)` for presses,
motion and releases. The returned pair uses overlay pixels, even on a
high-density screen. Empty windows return `None`. Positions outside the
window remain outside, so a slider can clamp a drag to its own limits.

Tap the banner or press **Space** to cycle through the four poses.

| Pose | What to look for |
| --- | --- |
| Wave | The free edge bends and widens over time. |
| Rest | The cloth returns to its original rectangle. |
| Joint | A joint turns the top of the cloth while the bottom stays anchored. |
| Morph | Vertex offsets widen the top and bring it towards the viewer. |

The demo uses one looping `AnimationPlayer` to drive both the joint and
the morph. Their waves finish ten and seventeen cycles respectively in
the same loop. Static poses leave that clock alone, so you can compare
a change in shape with a change in rotation and return to the same instant.

Press **F** to mirror the model. **T** swaps the red cloth for a blue
one with a cutout. This replaces the model and its texture under the
same handles, refreshes the material bindings and switches from indexed
to non-indexed triangles. The blue cloth reads the printed star from UV1
and a plain swatch for the glow from UV0.

For a browser build, activate the [Emscripten tools](#run-ink-in-a-browser)
and use Node.js to make one file you can open from disk.

```sh
export EMCC_CFLAGS="-O2 -sALLOW_MEMORY_GROWTH=1 -sMIN_WEBGL_VERSION=2 -sMAX_WEBGL_VERSION=2 -sFULL_ES3=1 -sGL_ENABLE_GET_PROC_ADDRESS=1"
export CARGO_TARGET_DIR="$PWD/target/wind"
cargo build --locked --release --target wasm32-unknown-emscripten --example native_model
programs="$CARGO_TARGET_DIR/wasm32-unknown-emscripten/release/examples"
node scripts/browser-example.mjs "$programs/native_model.js" "$CARGO_TARGET_DIR/wind.html"
```

Open `wind.html` or append `?low=1` to its file URL for low-power mode.
With Playwright installed, run
`node tests/web_model.mjs "$CARGO_TARGET_DIR/wind.html"`.
The test measures the silhouette and print in each pose, checks the
shadow and color draw order and verifies that both swaps retire the old
WebGL buffers and textures. Set `LANTERN_BROWSER=firefox` to repeat it
in Firefox. Test the packet and asset revisions without a display with
`cargo test --locked --example native_model`.

### Submit an animated model

1. Insert a `ModelAsset` in `GraphicsResources`. Resolve the texture names
   with `ModelGraphicsBindings::resolve`. Rebuild these bindings whenever
   a referenced texture changes.
2. Start with `ModelPose::from_bind_pose`. Set joint rotations through
   `pose.local_mut(node)` and shape weights through `pose.morph_weights_mut(node)`.
3. Call `SceneEncoder::draw_model` with the handle, bindings, pose and
   world transform. Finish the scene and return its `GraphicsSubmission`.
   The packet owns the joint matrices and morph weights for that frame.

Both GPU backends apply morph deltas before skinning. WebGL 2 stores
immutable geometry and target deltas by revision. It uploads the current
poses once per packet and reuses them for the shadow and color passes.
Adjacent primitives sharing one pose use the same records. Static draws
on opposite sides of a model retain their order.

The WebGL vertex shader reads matrix columns, groups of four weights
and three records per target vertex from RGBA32F data textures. It uses
exact texel reads. These textures need no floating-point color attachment
extension. The device texture-size limit and signed upload byte limit
bound each data texture. Low-power mode skips shadows, normal maps,
metallic-roughness and occlusion textures. Both modes use albedo and
emission.

### Filter soft shadows in WebGL 2

At full detail, the browser renderer combines four hardware depth
comparisons for each shadowed pixel. It keeps the footprint of a three
by three grid of bilinear comparisons. Along one axis, a position with
fractional offset `f` gives the four neighboring texels weights of
`1 - f`, `1`, `1` and `f`. One linear lookup covers each pair. Combining
both axes takes four lookups. The low-power tier skips this pass.

The [filter test](../tests/web_shadows.mjs) extracts the function from
the scene shader. It checks 213,309 subpixel positions on nine depth
maps from 1 to 2,048 texels per side, including the clamped edges.
The reference computes all nine bilinear comparisons on the CPU. The
test allows a difference of one step on an 8-bit channel. The browser
and graphics driver choose the precision of linear depth filtering.

```sh
node tests/web_shadows.mjs
LANTERN_BROWSER=firefox node tests/web_shadows.mjs
```

### Choose texture coordinates per material slot

A mesh can carry two sets of texture coordinates. Use the first for a
repeating surface and the second for a unique print or baked occlusion.
On both SDL GPU and WebGL 2 each slot chooses its own set. UV0 is the
default. UV1 uses `ModelVertex::tex_coord_1`.

```rust
let cloth = PbrMaterialAsset {
    base_color_texture: Some(PbrTextureRef::new("print").with_tex_coord(1)),
    normal_texture: Some(PbrTextureRef::new("weave")),
    occlusion_texture: Some(PbrTextureRef::new("folds").with_tex_coord(1)),
    ..PbrMaterialAsset::default()
};
```

Give the resolver a texture handle for each name. Alpha cutouts in the
shadow pass follow the base color. For this example both the pattern and
the holes use UV1. Normal maps should have tangents authored for the UVs
they sample. If every vertex samples one swatch, the Vulkan and WebGL
shaders use the highest resolution mip for that constant coordinate.

The [material chart](../src/native/examples/model_materials.rv) draws all
32 combinations of base color, metallic-roughness, normal, occlusion and
emission. It captures four frames and compares the mixed coordinates to
the same swatches baked into solid textures with shadows off and on.

```sh
# Validate packets without opening a display.
cargo test --locked --example rustv_materials
# Render and compare pixels on a desktop with SDL GPU.
cargo run --locked --release --example rustv_materials
```

With the Emscripten environment from [Wind Study](#animate-a-model-in-webgl-2)
and Playwright installed, run the same comparison at full detail in a
browser. The test intercepts the example files locally.

```sh
cargo build --locked --release --target wasm32-unknown-emscripten --example rustv_materials
programs="${CARGO_TARGET_DIR:-target}/wasm32-unknown-emscripten/release/examples"
node tests/web_materials.mjs "$programs"
LANTERN_BROWSER=firefox node tests/web_materials.mjs "$programs"
```

## Show a live camera on a surface

[Lookout](../src/native/examples/rustv_lookout.rv) sends two camera views
to the same scene. The left panel uses its feed as a base color and the
right panel uses it for emission. Run the example on a desktop with SDL GPU.

```sh
cargo run --locked --example rustv_lookout
```

Click the view or press **Space** to swap the feeds. **R** switches between
384 × 288 and 96 × 72 per camera. **F** disables the feeds and restores
the original checkerboards. Press **F** again to bring the cameras back.

1. Register a fallback `TextureAsset` for each panel. Keep the handles
   when creating the materials. Set `texture` for a surface affected by
   lighting, or `emissive_texture` and an emissive color and intensity
   for a glowing panel.
2. Use a `SceneEncoder` for each viewpoint. Finish the main packet against
   the same `GraphicsResources` as its camera packets.
3. Return the complete submission from `Game::graphics_submission`. To
   turn a camera off, omit its view from the next submission.

```rustv
use rust native;

use lantern_engine::prelude::*;

pub fn screen<'a>(
    &'a GraphicsResources assets,
    ScenePacket main_scene,
    TextureHandle screen,
    ScenePacket viewpoint,
) -> result<GraphicsSubmission<'a>, text> {
    let view = GraphicsRenderTexture::new(screen, 384, 288, viewpoint);
    GraphicsSubmission::with_render_textures(assets, main_scene, [view])
        .map_err(|error| error.to_string())
}
```

A camera cannot sample its own output or the output of another active
camera. Lantern checks all the handles before drawing. Use active textures
only for base color and emission. The main camera applies exposure and
tone mapping once. The graphics overlay is drawn after the main scene.

WebGL 2 keeps the color and depth attachments on the GPU and reuses them
while their handles and sizes stay the same. It stores camera output in
linear RGBA16F when the browser exposes floating-point color attachments.
The RGBA8 fallback clamps channels to the 0–1 range. Inactive and resized
cameras release their old attachments. A pending GPU frame delays the
next camera draw while the engine continues processing input.

### Run Lookout in a browser

With the [Emscripten setup](#run-ink-in-a-browser) active, build the same
RustV example and serve the three files from one directory.

```sh
export EMCC_CFLAGS="-O2 -sALLOW_MEMORY_GROWTH=1 -sMIN_WEBGL_VERSION=2 -sMAX_WEBGL_VERSION=2 -sFULL_ES3=1 -sGL_ENABLE_GET_PROC_ADDRESS=1"
export CARGO_TARGET_DIR="$PWD/target/lookout"
cargo build --locked --release --target wasm32-unknown-emscripten --example rustv_lookout
out="$CARGO_TARGET_DIR/page"
mkdir -p "$out"
cp examples/rustv_lookout.html "$out/"
for ext in js wasm; do
  cp "$CARGO_TARGET_DIR/wasm32-unknown-emscripten/release/examples/rustv_lookout.$ext" "$out/"
done
python3 -m http.server 8080 --bind 127.0.0.1 --directory "$out"
```

Open [Lookout](http://127.0.0.1:8080/rustv_lookout.html) or its
[low-power mode](http://127.0.0.1:8080/rustv_lookout.html?low=1).
For a local test without an HTTP server, install Playwright and run
`node tests/web_lookout.mjs "$out"`. Set `LANTERN_BROWSER=firefox`
to select Firefox. The test checks both tiers, samples the rendered
colors and verifies framebuffer reuse and cleanup. You can also
[open Lookout directly from disk](#open-an-example-offline).

## Recover after a graphics reset

With `GraphicsBackendKind::WebGl`, keep the SDL canvas at `#canvas` and
use the usual `engine.play(game)` loop. If the browser takes away the
graphics context, [Lantern requests restoration](../src/native/webgl/recovery.rv).
Update and audio callbacks continue on ticks the browser delivers. A
background tab can still stop receiving ticks.

The first tick after restoration rebuilds the programs and buffers,
uploads the latest pose and textures from your resources, and draws a
fresh overlay even when `redraw_requested()` is false. Pending captures
wait for that frame. Camera targets start empty and render again from the
next submission. Keep the current scene and assets in game memory. A
browser can also decline to restore the context.

For a software game, an SDL renderer that reports `SDL_EVENT_RENDER_DEVICE_RESET`
causes Lantern to replace the affected window's streaming texture and
repaint the canvas. A permanent `SDL_EVENT_RENDER_DEVICE_LOST` stops
the loop and reports the error on the browser console or returns it
from the native call. To test that path with RustV-SDL, run the
[Ink check](../tests/web_ink.mjs) without `--stock`. The stock SDL 3.4.14
browser renderer does not request recovery.

The [Wind Study](../tests/web_model.mjs) and [Lookout](../tests/web_lookout.mjs)
checks use `WEBGL_lose_context` in a real browser. Wind Study switches the
cloth during a reset and compares it to the same pose before the reset.
Lookout swaps the two views while the canvas is unavailable and verifies
their restored pixels, size and format.

## Keep WebGL input responsive

The Emscripten renderer calls OpenGL ES 3 directly through the
[engine's RustV bindings](../src/native/webgl/gles.rv). SDL owns the
canvas and selects the current context. Keep WebGL 2 enabled during
linking. No procedure loader or separate GL crate is needed. The SDK
worker uses its own software renderer.

The bindings use the [Emscripten WebGL 2 subset](https://emscripten.org/docs/porting/multimedia_and_graphics/OpenGL-support.html)
and the [WebGL 2 API](https://registry.khronos.org/webgl/specs/latest/2.0/).
Keep buffer offsets, transfer lengths and string lifetimes explicit when
adding a call. The host tests cover packed pixel slices, uniform counts
and driver diagnostics. Run `node scripts/webgl-water-smoke.mjs` and
`node scripts/webgl-cutout-shadow-smoke.mjs` with Chromium and Playwright
for shader coverage, then load a game in a browser and exercise context
loss, resizing and restoration.

For Emscripten builds use `GraphicsBackendKind::WebGl` and export
`_lantern_browser_configure` along with your other entry points. In the
page's existing `Module.onRuntimeInitialized` callback, select a tier
before the application constructs its engine.

```js
// Use 1 for software WebGL or a low-power adapter, 0 for full detail.
if (Module._lantern_browser_configure(1) !== 1) {
  throw new Error("Lantern rejected the browser graphics tier");
}
```

Read `lantern_engine::browser_low_power_adapter()` while choosing your
scene assets. The low-power tier skips the shadow pass and limits detail
textures. After submitting a frame, Lantern reads the WebGL fence
status on later animation ticks without waiting. While the GPU is busy, input,
simulation and audio continue. Lantern keeps a redraw request until it
can draw the latest state. A resize or capture can force an immediate
draw. Full-detail WebGL retains the normal frame cadence.

### Choose WebGL context options

Use `Engine::from_config_with_webgl` when creating a WebGL game with
RustV-SDL. Pass the same config on desktop. The options apply only to the
WebGL window, before the first frame. The usual `Engine::from_config`
keeps the browser defaults.

```rustv
use rust native;
use lantern_engine::prelude::*;

pub fn capture_view(mut EngineConfig config) -> result<Engine, text> {
    config.graphics_backend = GraphicsBackendKind::gpu();
    config.native_multisampling = NativeMultisampling::Off;
    Engine::from_config_with_webgl(config, WebGlOptions {
        preserve_drawing_buffer: true,
        power_preference: WebGlPowerPreference::HighPerformance,
    })
}
```

Retaining the drawing buffer lets the host read it after the browser
composites a frame. This can increase memory use and reduce frame rate.
Leave it off for continuous animation unless you need that readback.
`WebGlPowerPreference` accepts `Default`, `LowPower` and `HighPerformance`.
The browser can ignore a preference. It does not select Lantern's scene
detail level.

The RustV-SDL browser driver reads two SDL window properties,
`rustv.webgl.preserve_drawing_buffer` and `rustv.webgl.power_preference`.
Stock SDL ignores these extension properties. Both paths request
antialiasing through `native_multisampling`.

[Lookout](#run-lookout-in-a-browser) requests a retained buffer and high
performance in its full view, and low power in its compact view.
When testing the RustV-SDL build, set `LANTERN_WEBGL_OPTIONS=1` for
`tests/web_lookout.mjs` to verify the requested options and the actual
retained-buffer setting on both paths.

### Size a responsive canvas

Measure the parent that sets the canvas's CSS size. Measuring the canvas
itself can feed changes in the drawing buffer back into layout. Pass the
CSS width, CSS height and device pixel ratio to
[`CanvasLimits::fit`](../src/native/canvas.rv).

```rust
use rust native;
use lantern_engine::{CanvasLimits, DrawableExtent};

pub fn game_buffer(f64 width, f64 height, f64 density) -> option<DrawableExtent> {
    let limits = CanvasLimits {
        minimum: DrawableExtent::new(320, 180),
        maximum: DrawableExtent::new(1600, 900),
        max_pixel_ratio: 2.0,
    };
    limits.fit(width, height, density)
}
```

An 800 × 450 CSS box at device pixel ratio 2 returns 1600 × 900 pixels.
At 1.5 it returns 1200 × 676. Both axes use the same scale, then round
to the nearest even size. The lower bound can widen a narrow portrait
view. Match the camera to the returned dimensions. If the parent is hidden
or the bounds contain no valid size, keep the previous drawing buffer.

Call the helper on startup and when the host reports a resize or a
density change. Write `canvas.width` and `canvas.height` only when the
size changes. The host still owns CSS, the browser event listeners and
the WebGL context.

Keep game state changes in `update` or `update_frame`. A render callback
can run less often than either update hook.

## Build a local Android APK with RustV

[Lantern Ink](../src/native/examples/rustv_ink.rv) runs the same drawing
pad on desktop and Android. The application supplies its runner to
`lantern_engine::android_main!`. On Android the macro exports `SDL_main`
and asks SDL for the current thread's environment. Pass `recreate` when
your runner can construct a new game on a later launch in the same
process. Ink starts with a blank sheet on such a launch.

Use a Linux x86-64 host with the RustV compiler and matching importer,
an Android-capable [RustV-SDL](https://github.com/ktheindifferent/RustV-SDL)
checkout containing `bindings/android/package.rv`, CMake, Ninja, a JDK,
Android SDK platform 35, build tools 35 and NDK 27. Set `ANDROID_HOME`,
`ANDROID_NDK_HOME`, `RUSTV_COMPILER` and `RUSTV_SDL_DIR` to absolute paths.
Select a backend with the standard library for the chosen target.

| Device | SDL target | Backend target | Engine library flag |
| --- | --- | --- | --- |
| 64-bit Arm | `android` | `aarch64-linux-android` | `--android-arm64` |
| x86-64 emulator | `android-x86_64` | `x86_64-linux-android` | `--android-x86_64` |

From the LanternEngine source root, choose either SDL target. This example
builds the emulator app. Use separate SDL directories for different ABIs.

```sh
mkdir -p target
out=$(mktemp -d "$PWD/target/phone.XXXXXXXX")
backend=$(command -v rustc)
sdl="$out/sdl"
cmake -S "$RUSTV_SDL_DIR/port/cmake" -B "$sdl" -G Ninja \
    -DRUSTV_SDL_TARGET=android-x86_64 -DRUSTV_SDL_PROFILE=engine \
    -DRUSTV_SDL_BINDINGS=ON -DRUSTV_SDL_CARGO_BUILD=OFF \
    -DRUSTV_COMPILER="$RUSTV_COMPILER" -DRUSTV_NATIVE_RUSTC="$backend"
cmake --build "$sdl" --target SDL3-rustv SDL3-static SDL3-cargo
"$RUSTV_COMPILER" project lower src/sdk_build.rv > "$out/builder.rs"
"$backend" --edition=2024 "$out/builder.rs" -o "$out/build-engine"
"$out/build-engine" "$RUSTV_COMPILER" "$backend" --apk "$RUSTV_SDL_DIR" \
    "$sdl" "$out/ink" src/native/examples/rustv_ink.rv local.lantern.ink \
    "Lantern Ink" sensorLandscape 1.0 1
adb -s SERIAL install -r "$out/ink/game.apk"
adb -s SERIAL shell am start -n local.lantern.ink/org.libsdl.app.SDLActivity
```

Replace `SERIAL` with a device from `adb devices`. Draw a few strokes.
**Replay** redraws them in order. **Clear** returns to an empty pad.
For your own game pass a native `.rv` file or a native module directory
with `lib.rv`. Follow it with a dotted application ID. The optional last
four arguments give the label, orientation, version name and positive
version code. Append `--internet` after those four only when your game
needs network access. Pick a new output directory on each run.

The driver builds the engine, links `libmain.so` and invokes the
[RustV-SDL packager](https://github.com/ktheindifferent/RustV-SDL/blob/main/bindings/android/README.md).
The SDL3-cargo target emits native link information. This workflow uses
neither Cargo nor Gradle. Android still needs the SDK tools and a Java
SDLActivity loader. The APK has a local debug signature for device testing.

### Build only the Android library or tests

Use the same compiler and SDL build. The engine library and the game
must link the same `libsdl3_sys.rlib`. Use the corresponding `libSDL3.so`
at runtime. Replace both flags below for an Arm device.

```sh
api="$sdl/libsdl3_sys.rlib"
"$out/build-engine" "$RUSTV_COMPILER" "$backend" "$api" "$out/engine" --android-x86_64
"$out/build-engine" "$RUSTV_COMPILER" "$backend" "$api" "$out/check" --android-x86_64 --test
device=$(adb -s SERIAL shell 'mktemp -d /data/local/tmp/lantern.XXXXXXXX')
adb -s SERIAL push "$sdl/libSDL3.so" "$out/check/lantern-tests" "$device/"
adb -s SERIAL shell "cd $device && mkdir cache && chmod 700 lantern-tests && \
  export LD_LIBRARY_PATH=$device HOME=$device/cache TMPDIR=$device/cache \
    XDG_CACHE_HOME=$device/cache XDG_DATA_HOME=$device/cache \
    SDL_AUDIO_DRIVER=dummy SDL_VIDEO_DRIVER=dummy SDL_RENDER_DRIVER=software && \
  ./lantern-tests --test-threads=1"
```

Run the APK as well as the shell tests to exercise the Android activity,
real touch input and presentation. The shell tests use dummy devices.

## Android from Linux

Put `lantern_engine::android_main!(run, "My app");` in the application's
native RustV **library** module, beside `run() -> result<(), text>`. SDLActivity
looks up `SDL_main` in the shared library. A desktop binary can still call the
same `run` function.

If your runner can start more than once in a process, opt into Android
activity recreation by using this form instead.

```rustv
lantern_engine::android_main!(run, "My app", recreate);
```

A display density change can replace the activity. Each invocation of
`run` needs a fresh engine, window and graphics resources. Save the state
your next invocation should load. Ordinary backgrounding and resuming
with the same activity keep the current engine. See [activity lifetime](../tools/android/README.md#activity-lifetime)
for the packaging and Android context details.

The [Android builder](../tools/android/README.md) resolves SDL from the
application's locked Cargo build. If you have an Android-capable RustV-SDL
checkout, set `RUSTV_SDL_DIR` to its absolute path. The builder then requires
all six RustV objects for the selected ABI and checks the shared library in the local debug
APK. Add `RUSTV_SDL_DIRECT=1` with a checkout supporting direct Android
builds to link the standalone RustV library. Leave `RUSTV_SDL_DIR` unset to
use the regular SDL build. The automatic
renderer tries Vulkan with SPIR-V shaders and can fall back to software.
Use `adb logcat -s LanternEngine SDL` to see the selected renderer, audio
status and startup errors on a connected emulator.

```sh
export RUSTV_COMPILER=/absolute/path/to/rustv1
export RUSTV_SDL_DIR=/absolute/path/to/RustV-SDL
export ANDROID_NDK_HOME="$ANDROID_SDK_ROOT/ndk/27.3.13750724"
lantern_engine/tools/android/build-apk.sh . demo local.lantern.demo \
  "Demo" 0.1.0 1 sensorLandscape target/demo-debug.apk
```

The default Android target is `arm64-v8a`. For an x86-64 emulator,
install the Rust target `x86_64-linux-android`, choose a separate APK name
and set `LANTERN_ANDROID_ABI=x86_64`. The direct build keeps its intermediate
SDL libraries in a separate directory for each architecture.

## Where to change the engine

Start with [lib.rv](../src/native/lib.rv) for public exports. Put reusable
imports in the [prelude](../src/native/prelude.rv). The files in
[src/native/sdk](../src/native/sdk) are the source for the four generated
Rust declarations kept for older SDKs. After changing those declarations,
refresh the compatibility files with `scripts/rustv-api.sh --write`.

| Engine behavior | RustV implementation |
| --- | --- |
| Flow cycles and event reachability | [flow.rv](../src/rustv/flow.rv) |
| Save paths, local storage encoding and URL components | [storage.rv](../src/rustv/storage.rv) |
| Vector arithmetic and normalization thresholds | [vector.rv](../src/rustv/vector.rv) |
| Quaternion rotation and shortest-arc interpolation | [rotation.rv](../src/rustv/rotation.rv) |
| Matrices, perspective, scene transforms and inverse-transpose normals | [matrix.rv](../src/rustv/matrix.rv) |
| 2D projection and grid traversal, 3D screen rays and mouse look | [camera.rv](../src/rustv/camera.rv) |
| Orthographic 2D scene projection, picking and tile visibility | [viewport.rv](../src/rustv/viewport.rv) |
| Software triangle drawing, depth and surface capture | [render3d.rv](../src/native/render3d.rv) |
| Integer line drawing and clipping | [raster.rv](../src/rustv/raster.rv) |
| Height fields, discs, rings, tapered cylinders and triangle order | [mesh.rv](../src/rustv/mesh.rv) and [grid example](#shape-a-colored-landscape) |
| Gradients, rounded panels, outlines and shadows | [panels.rv](../src/rustv/panels.rv) and [clipping](../src/native/frame/panels.rv) |
| Antialiased circles, strokes, curves and triangles | [shapes.rv](../src/rustv/shapes.rv) and the [Frame methods](../src/native/frame/shapes.rv) |
| Ray intersections and axis-aligned boxes | [bounds.rv](../src/rustv/bounds.rv) |
| View planes, culling and transformed bounds | [frustum.rv](../src/rustv/frustum.rv) |
| Stick filtering, camera look, crouch clearance, acceleration and gravity | [controller.rv](../src/rustv/controller.rv) |
| Pointer motion, pressure, tilt, focus changes and cancellations | [pointer.rv](../src/rustv/pointer.rv) |
| Pixel text, scaled bitmap cells and clipped drawing | [pixel.rv](../src/rustv/pixel.rv) and [text.rv](../src/native/text.rv) |
| Built-in label sizes, coverage and contrast | [ui_font.rv](../src/rustv/ui_font.rv) and [source rasters](../assets/fonts/README.md) |
| Proportional text, ordered fallback fonts, clip bounds and the glyph cache | [typeface.rv](../src/native/typeface.rv) and [RustV outline readers](../src/rustv/README.md) |
| Framebuffer colors, multiplication, shading and blending | [color.rv](../src/rustv/color.rv) |
| Small previews and data textures | [texture.rv](../src/rustv/texture.rv) and [example](#make-a-small-texture-preview) |
| Scaling, clipping and compositing images | [blit.rv](../src/rustv/blit.rv) |
| Fade, grain, vignette, color grading, FXAA and separable Gaussian bloom | [post.rv](../src/rustv/post.rv) |

The [frame adapter](../src/native/rustv/frame.rv) borrows ARGB pixels and reusable float arrays. Bloom works in two passes, adjusting its weights at the border. FXAA reads the original neighborhood while writing the next frame. The engine reuses the arrays on subsequent frames.

## Draw a route marker

![A mint route curves toward a gold beacon beside a rounded progress panel.](route.png)

Use `Frame` to draw straight into an image without opening a window.
Save this scene as `route.rv`. Run `scripts/rustv-example.sh route.rv`
with a Lantern-enabled SDK, then `target/rustv/route` to write `route.png`.

```rust
use rust native;
use lantern_engine::{Color, Frame, FrameBlend, RoundedShadow, draw_text_scaled};

fn main() -> result<(), text> {
    let mut frame = Frame::new(720, 360);
    frame.clear(Color::rgb(9, 21, 34));
    let clip = frame.push_clip_rect(32, 32, 656, 296);
    let blue = Color::rgb(25, 51, 72);
    frame.vertical_gradient_rect(32, 32, 656, 296, blue, Color::rgb(11, 34, 52));
    for y in (48..328).step_by(24) {
        for x in (48..688).step_by(24) {
            frame.filled_circle(x, y, 1.3, Color::rgb(48, 79, 102));
        }
    }
    let route = Color::rgb(100, 228, 207);
    let light = Color::rgb(255, 218, 141);
    for r in [58.0, 100.0, 142.0, 184.0] {
        frame.circle_outline(544, 114, r, 1.5, Color::rgb(49, 85, 105));
    }
    frame.cubic_bezier_thick(
        (-24.0, 248.0), (196.0, 352.0), (344.0, 48.0), (544.0, 114.0), 5.0, route,
    );
    frame.filled_circle(544, 114, 22.0, blue);
    frame.circle_outline(544, 114, 24.0, 4.0, light);
    frame.filled_circle(544, 114, 10.0, light);
    frame.restore_clip(clip);
    frame.filled_triangle((272, 164), (316, 166), (290, 202), Color::WHITE);

    let shadow = RoundedShadow::new(12, 10, Color::rgb(3, 12, 24), 120);
    let panel = FrameBlend::new(Color::rgb(8, 24, 40), 218);
    frame.rounded_rect_shadow(54, 54, 198, 76, shadow);
    frame.blend_rounded_rect(54, 54, 198, 76, 12, panel);
    frame.rounded_rect_outline(54, 54, 198, 76, 12, Color::rgb(52, 90, 111));
    frame.filled_circle(77, 78, 5.0, light);
    draw_text_scaled(&mut frame, 93, 71, 2, "BEACON 07", Color::WHITE);
    frame.rounded_rect(72, 101, 162, 9, 4, blue);
    frame.rounded_rect(72, 101, 98, 9, 4, route);
    frame.write_png("route.png")
}
```

A clip limits both the pixels and the work done by the
[shape renderer](../src/rustv/shapes.rv). Restore its token before
drawing outside the panel. Circles and strokes use the center of each
logical pixel. Triangles use four samples per pixel. Drawing into a
transparent frame preserves partial coverage along their edges.

Use `frame.set_logical_extent(720, 360)` to keep the same coordinates on
a larger or smaller frame. The renderer maps each physical pixel back
to its logical cell. It skips offscreen rows and cells with no visible
pixels, even when a stroke starts far outside the frame.

Draw the shadow before filling the panel. Its cutout keeps the interior
clear, so the translucent fill shows the map underneath. The outline
is one logical pixel wide. Both bars use the same corner radius and
share a left edge. Only the length of the bright bar changes as you
move along the route.

## Scale an image into a frame

Use `blit_argb_scaled` for sharp pixel art, `blit_argb_scaled_linear` for
smooth scaling of an opaque image, and `blit_argb_alpha_scaled` for a
straight-alpha sprite. For a sprite shown at its own logical size,
call `frame.blit_argb(x, y, width, height, pixels)` to copy all four
channels or `frame.blit_argb_alpha(x, y, width, height, pixels)` to
blend it over the frame. All five methods take a row-major slice of
`0xAARRGGBB` pixels. The destination uses logical coordinates. The source
size counts pixels in the slice. A short slice or empty extent draws
nothing.

```rustv
use rust native;
use lantern_engine::Frame;

pub fn draw_preview(&mut Frame frame, &[u32] image) {
    let saved = frame.push_clip_rect(12, 8, 160, 90);
    frame.blit_argb_scaled_linear(12, 8, (160, 90), (640, 360), image);
    let badge = [0xffff_9030, 0x80ff_9030, 0x80ff_9030, 0x0000_0000];
    frame.blit_argb_alpha_scaled(16, 12, (12, 12), (2, 2), &badge);
    frame.restore_clip(saved);
}
```

The [frame code](../src/native/frame/blit.rv) keeps the original sampling
position when a clip cuts through the image. The [RustV scaler](../src/rustv/blit.rv)
maps each visible column once for ordinary images. Unscaled sprites
follow the frame's logical pixel boundaries at fractional display scales.
When each column occupies one physical pixel, these sprites read the
source row directly and skip the column table.

The bilinear pass skips filtering on a one-to-one axis up to 16,777,216
source pixels along that axis. A one-to-one vertical mapping writes
each visible row straight to the frame. When there are at least as many
visible columns as source columns, repeated source rows can share their
filtered result. The scaler checks the last column that differed first.
A matching pixel there still requires a comparison of the entire row
before reuse.

Matching samples preserve all four channels. A blend of different
pixels writes opaque RGB. Use `blit_argb_alpha_scaled` to composite a
sprite. The frame reuses one column table and two filtered rows.
At 1,920 visible physical columns these hold 23,040 bytes of `u32` values.
The storage needed for filtering stays the same as source height grows.
A frame can retain capacity from a wider draw.

## Make a ring or a tapered column

Use a `Mesh::disc` for a flat pool or a shadow. Use `Mesh::ring` to
leave the center open. Both face up on the XZ plane. This example
places a marker around the base of a column.

```rust
use rust native;
use lantern_engine::{Color, Mesh};

fn marker() -> (Mesh, Mesh) {
    let amber = Color::rgb(255, 188, 73);
    let stone = Color::rgb(104, 158, 164);
    let rim = Mesh::ring(32, 0.8, 1.0, amber);
    let column = Mesh::tapered_cylinder(32, 0.8, 0.5, 2.0, stone);
    (rim, column)
}
```

The ring and column meet at radius 0.8. Each ring segment contributes
two triangles. It uses the outer radius’s magnitude and limits the inner
radius to the interval from zero to that distance. Both ends of a spoke
have the same UV, so a texture can vary around the ring while keeping
the same tint across its width.

For a straight column give both ends the same radius. For a point use
`Mesh::cone(32, 0.8, 2.0, stone)`. The cylinder and cone keep a separate
texture seam at U=1. Caps share positions with the sloped side and have
their own flat normals. See the [lighthouse](../src/native/examples/rustv_relief.rv)
for an example of stacking tapered sections.

### Draw several parts as one mesh

If the pieces share a material and always move together, combine them
once when the scene loads. Give each part a local transform. Draw the
result with a single world transform.

```rust
use rust native;
use lantern_engine::{Color, Mat4, Mesh, Vec3};

fn bollard() -> Mesh {
    let post = Mesh::tapered_cylinder(12, 0.16, 0.14, 0.8, Color::rgb(47, 80, 87));
    let cap = Mesh::cone(12, 0.20, 0.23, Color::rgb(249, 175, 77));
    Mesh::combine([
        (post, Mat4::IDENTITY),
        (cap, Mat4::translation(Vec3::new(0.0, 0.8, 0.0))),
    ])
}
```

`Mesh::combine` preserves the order of the triangles, offsets their
indices, transforms the positions and updates the bounds. For lighting
it applies the inverse transpose of each part’s transform to its normals.
A mirrored part keeps its index order, so a reflection reverses its
visible side. Colors and UVs carry over unchanged. An empty sequence
returns an empty mesh. Each part must contain complete triangles whose
indices refer to its own vertices.

In [Relief](../src/native/examples/rustv_relief.rv), the seven sections
of the lighthouse share one mesh. The pine trees use separate transforms
of a single mesh, so the scene can reposition them independently.

## Shape a colored landscape

Use `Mesh::grid` for a single-color height field. Use `Mesh::grid_with`
when a sample also changes the position, color or texture coordinates.
Both methods take the number of **cells** along X and Z and a cell size.
A 48 by 32 grid has 49 × 33 vertices and 3,072 triangles.

```rustv
use rust native;
use lantern_engine::{Color, Mesh};

pub fn landscape() -> Mesh {
    Mesh::grid_with(48, 32, 0.25, |_, _, v| {
        let ridge = (v.pos.x * 0.8).sin() * 0.7;
        let height = (v.pos.z + ridge).cos() * 0.6 + ridge;
        v.pos.y = height;
        let low = Color::rgb(20, 108, 129);
        let high = Color::rgb(249, 211, 124);
        v.color = low.mix(high, (height + 1.3) / 2.6);
        v.uv = v.uv * 4.0;
    })
}
```

The callback visits columns from left to right, then advances one row.
The two leading arguments are zero-based column and row indices. Use
them to read a height map. The third argument starts on the centered
XZ plane with white color and UVs from zero to one. The UV origin is
the first vertex. A zero-cell axis still emits its border with UV zero
on that axis. It contributes no triangles.

Set the vertex fields in the callback. Lantern builds the index buffer,
computes bounds from the edited positions and recalculates smooth normals
once. This avoids copying a finished mesh to add color or repeat a texture.
Keep the mesh between frames and draw it with `Renderer3D::draw_mesh`.

### Explore Lantern Relief

![Lantern Relief with a forested island, a lighthouse and tide controls](relief.png)

[Lantern Relief](../src/native/examples/rustv_relief.rv) samples an 88 by 88
grid. Try changing the height function in `altitude` or the shoreline
colors in `island`. Moving the camera reuses the mesh. A new island or
a change in water level rebuilds the land and places the trees again.

```sh
cargo run --locked --example rustv_relief
cargo run --locked --example rustv_relief -- --png relief.png
```

Drag across the island to turn and tilt the view. The left and right
arrows turn it. Use the up and down arrows, scroll or press the plus
and minus buttons to change the tide. Space or **Next island** cycles
through eight islands. Press R to restore the camera and tide on the
current island. Escape closes the desktop window.

The `--png` command renders the first view at 800 × 450 without a
display. With a [Lantern SDK](#build-a-scene-with-the-lantern-sdk)
that includes both `Mesh::grid_with` and `Mesh::combine`, run
`scripts/rustv-example.sh rustv_relief` and then
`target/rustv/rustv_relief --png relief.png`.

With [Emscripten set up](#run-ink-in-a-browser), build a single HTML file
that opens offline.

```sh
export EMCC_CFLAGS="-O2 -sALLOW_MEMORY_GROWTH=1 -sMIN_WEBGL_VERSION=2 -sMAX_WEBGL_VERSION=2 -sFULL_ES3=1 -sGL_ENABLE_GET_PROC_ADDRESS=1"
export CARGO_TARGET_DIR="$PWD/target/relief"
cargo build --locked --release --target wasm32-unknown-emscripten --example rustv_relief
programs="$CARGO_TARGET_DIR/wasm32-unknown-emscripten/release/examples"
node scripts/browser-example.mjs "$programs/rustv_relief.js" "$CARGO_TARGET_DIR/relief.html"
```

Open `target/relief/relief.html`. With Playwright installed, run
`node tests/web_relief.mjs target/relief/relief.html` to try the controls
and check the rendered scene in portrait and landscape.

## Choose a software 3D pass

Check `engine.graphics_backend()` after constructing the engine. With
`GraphicsBackendKind::Auto`, Lantern tries SDL GPU first. You can wait for
that decision before loading meshes, texture maps and framebuffers.

For a software pass without ambient occlusion, turn off `capture_surface`
before the first draw. Depth testing still works. The renderer skips two
optional arrays, one `f32` view depth and one `Vec3` normal per pixel. At
960 × 540 this saves 8,294,400 bytes.

```rustv
use rust native;

use lantern_engine::{Frame, RenderOptions, Renderer3D};

pub fn make_renderer(&Frame frame) -> Renderer3D {
    let mut renderer = Renderer3D::new(frame.width(), frame.height());
    renderer.set_options(RenderOptions {
        capture_surface: false,
        ..RenderOptions::default()
    });
    renderer
}
```

Call `renderer.begin(&frame)` or `begin_view` at the start of each pass.
For ambient occlusion, keep the default capture setting and run
`apply_ambient_occlusion` after drawing opaque geometry, before drawing
the interface. Fragment, flat and unlit shading record the same visible
surface for this pass.

Turning capture off clears the recording. Turning it back on records
subsequent visible geometry and preserves the depth test against earlier
draws. Start a new pass to capture the whole scene again.

## Pick a world position in a 2D scene

A `SceneCamera2D` and a `Frame` give you the exact transform used by the scene
renderer. Pass the pointer in logical frame coordinates. Positive Y runs down.

```rust
use lantern_engine::{Frame, SceneCamera2D, Vec2};

fn pick(camera: &SceneCamera2D, frame: &Frame, pointer: Vec2) -> Option<Vec2> {
    let view = camera.viewport(frame)?;
    view.screen_to_world(pointer)
}
```

Use `view.world_to_screen(position)` to place a label on a moving sprite and
`view.visible_bounds()` to find the visible world edges. Off-screen points
remain valid for dragging. Invalid dimensions, invalid zoom and non-finite
coordinates return `None`. For an independent overlay, use
`Viewport2D::new(center, logical_size, zoom)`. Zoom is measured in logical
screen units per world unit.

The default renderer searches each tile axis using the same projected centers
as sprite drawing. It visits only the rows and columns that can touch the
frame, in their original paint order. `Frame::line` also starts at the visible
part of a line, keeping the same pixel rounding across nested clip rectangles.

## Draw a pixel label

Call `draw_text_scaled(&mut frame, 8, 12, 2, "Fuel · 75%", Color::WHITE)`
to draw a label at twice the base size. The 5 × 7 font covers printable
ASCII, middle dots, bullets, dashes and ellipses. Other characters can
fall back to a question mark. For multilingual text, load a font stack.

The frame adapter maps the edges of each glyph to the drawable grid,
including nested clip rectangles. The synchronous RustV renderer borrows
the resulting edges and writes into the existing frame. The reference
configuration plots individual pixels. Run `cargo test --lib text::tests`
to compare both paths, including downscaled and fractional displays.

## Use a fallback font

The primary face controls the baseline and line spacing. For each missing Unicode scalar Lantern checks the other faces in order. If every face lacks the character, it uses the primary face's replacement character or its missing-glyph box. This is scalar fallback. Scripts requiring contextual shaping need a separate shaping step.

With the Lantern SDK built against this revision, use `lantern.font_stack_supported()` to detect support. See [stack.rv](../tests/fonts/stack.rv) for a runnable example with small geometric test fonts.

```sh
rustv1 --lantern
rustv1 run tests/fonts/stack.rv
```

A Cargo application can call `TrueTypeFont::from_faces([regular, fallback])` with an iterator of font bytes. Supply one to eight nonempty faces, up to 32 MiB each and 64 MiB total. Parse them once and reuse the resulting font for `measure`, `draw` and `draw_clipped`. The draw and measure paths use the same glyph positions. [Outline formats and working memory](rendering.md#outline-formats) describe the capabilities of both targets.

The tests use [two small fixtures](../tests/fonts) with different ascents, advances and glyph coverage. They need no installed fonts. To rebuild those fixtures, use `python3 tests/fonts/generate.py` with fontTools installed.

## Draw and replay with Lantern Ink

[Lantern Ink](../src/native/examples/rustv_ink.rv) is a small native RustV
program with a software drawing surface. Each finger gets a color.
Draw with a mouse, several fingers, or a pen. Pressure changes the width
of the stroke. A pen eraser restores the paper color when the device reports
an eraser tip. Tap **Replay** or press **R** to redraw the strokes.
Try dragging the text `#18b7f2` onto the canvas. The swatch shows the new
brush color. Draw a line, drop `#ff6f38` and draw another. Replay keeps
both colors. Ink accepts six hexadecimal digits after `#` and ignores
unrelated text. **Clear** or **C** restores the original palette and
resets the paper and recording.

For a repeatable desktop capture, set `LANTERN_CAPTURE_FRAME` to a writable
`.ppm` path. Ink renders the initial 640 × 360 frame, writes it and exits.
Leave it unset for an interactive drawing session.

```sh
cargo run --locked --example rustv_ink
cargo test --locked --example rustv_ink
```

The example keeps the last rendered paper in a `Frame` and records up to
1,800 active updates in memory. Idle gaps are omitted. A full recording
waits for **Clear**. The test renders two strokes with different pressures
and compares every pixel after replay. When an idle software window
is exposed or resized, Lantern presents the last frame again without
asking the game to draw it a second time. This preserves ink when the
browser rotates and clears the canvas.

### Run Ink in a browser

Use the RustV tools above with an active Emscripten SDK and a Rust backend
with the `wasm32-unknown-emscripten` target installed. From the repository
root, use the following commands in a shell with Python 3.

```sh
export EMCC_CFLAGS="-O2 -sALLOW_MEMORY_GROWTH=1 -sMIN_WEBGL_VERSION=2 -sMAX_WEBGL_VERSION=2 -sFULL_ES3=1 -sGL_ENABLE_GET_PROC_ADDRESS=1"
export CARGO_TARGET_DIR="$PWD/target/ink"
cargo build --locked --release --target wasm32-unknown-emscripten --example rustv_ink
out="$CARGO_TARGET_DIR/page"
mkdir -p "$out"
cp examples/rustv_ink.html "$out/"
for ext in js wasm; do
  cp "$CARGO_TARGET_DIR/wasm32-unknown-emscripten/release/examples/rustv_ink.$ext" "$out/"
done
python3 -m http.server 8080 --bind 127.0.0.1 --directory "$out"
```

Open [Lantern Ink on this machine](http://127.0.0.1:8080/rustv_ink.html).
For a [direct RustV-SDL build](#build-with-a-local-rustv-sdl-checkout),
use a separate output directory and replace the Cargo invocation above.

```sh
export CARGO_TARGET_DIR="$PWD/target/ink-rustv"
RUSTV_SDL_TARGET_DIR="$CARGO_TARGET_DIR" RUSTV_SDL_DIRECT=1 RUSTV_SDL_BINDINGS=1 \
  "$RUSTV_SDL_DIR/tools/cargo.sh" build --locked --release \
  --target wasm32-unknown-emscripten --example rustv_ink
```

The RustV-SDL browser driver preserves changes in finger pressure.
SDL 3.4.14's stock browser driver reports a fixed value for fingers.
Devices without pressure sensors can also report a single value.
Run the [screen test](../tests/web_ink.mjs) with Node.js and Playwright
after copying the three files. Use `node tests/web_ink.mjs "$out"` for a
direct build or `node tests/web_ink.mjs "$out" --stock` for stock SDL.
The test serves the files inside the browser and checks the rendered
strokes. Set `CHROMIUM` for a local browser executable, or use
`LANTERN_BROWSER=firefox` and optionally `LANTERN_HEADFUL=1`.

## Open an example offline

After building [Ink](#run-ink-in-a-browser),
[Lookout](#run-lookout-in-a-browser) or [Wind Study](#animate-a-model-in-webgl-2),
use Node.js to put the example,
its JavaScript and its WebAssembly in one new HTML file. This works
with the stock SDL and the direct builds. Use files you built yourself.
The [script](../scripts/browser-example.mjs) reads the matching template in `examples/` and refuses to
overwrite an existing file. For example, to open Lookout from disk, run

```sh
programs="$CARGO_TARGET_DIR/wasm32-unknown-emscripten/release/examples"
node scripts/browser-example.mjs "$programs/rustv_lookout.js" "$CARGO_TARGET_DIR/lookout.html"
```

Open `lookout.html` in a WebGL 2 browser. No server or internet
connection is needed. To do the same for Ink, use `rustv_ink.js`
and `ink.html`. For Wind Study, use `native_model.js` and `wind.html`.
The browser tests accept the HTML path in place
of a directory. They check for unexpected requests and policy errors.

```sh
node tests/web_lookout.mjs "$CARGO_TARGET_DIR/lookout.html"
```

## Read a stroke

Inside an update, `input.contacts()` yields at most 16 finger and pen samples in press order. Use the short-lived `id` to associate a sample with its previous position. The original hardware identifiers stay private to each window. A tap can begin and end during one update. Check both edges before dropping its ID.

```rust
for point in input.contacts() {
    if point.canceled { continue; }
    let start = (point.x - point.dx, point.y - point.dy);
    let end = (point.x, point.y);
    draw_segment(start, end, point.pressure, point.eraser);
}
```

Read `input.window_focused()` for the current state. Check `input.focus_lost()` and `input.focus_gained()` for changes. Both can be true if focus leaves and returns between ticks. A lost window cancels its active strokes. Lantern accounts for the renderer’s logical viewport before recording a sample. Synthetic touches from a mouse or pen are filtered out.

Use `input.has_frame_activity()` when deciding whether to redraw an
event-driven screen. A finger or pen keeps the screen active while held.
The last release, a cancellation or a change of focus also counts for one
update. A window that stays unfocused can return to idle. These checks
work with `Engine::with_touch_mouse_events(false)` and with replayed input.
For a prompt such as “press any key”, `input.any_key_pressed()` recognizes
a fresh keyboard press, including a quick tap. A held key or a repeated
character alone leaves it false.

## Replay a touch session

Use `InputReplay::record_input` once per fixed update. Supply the same
ordered list of up to 64 keys to `play_next`. A fresh `Input` keeps the
recording separate from live input. This native RustV example replays one
update in memory.

```rust
use rust native;
use lantern_engine::{Input, InputReplay, Key};

fn check_frame(&Input original) -> result<(), text> {
    let keys = [Key::W, Key::A, Key::S, Key::D];
    let mut log = InputReplay::default();
    log.record_input(original, &keys);
    let mut replay = InputReplay::from_text(&log.to_text())?;
    let mut input = Input::default();
    assert!(replay.play_next(&mut input, &keys));
    assert!(input.contacts().eq(original.contacts()));
    assert_eq!(input.focus_lost(), original.focus_lost());
    assert!(!replay.play_next(&mut input, &keys));
    replay.rewind();
    return ok(());
}
```

Use `save` and `load` for files. The default RustV feature preserves
contact order, logical positions and deltas, pressure, pen tilt and
buttons, press and release edges, cancellations and focus changes. A
window can lose and regain focus in the same update. Use
`input.set_contacts(&points)?` to supply a complete logical contact list
in tests. An invalid sample leaves the old list intact.

The [reader](../src/native/replay.rv) accepts the five earlier frame
layouts. New lines keep the existing 22 fields. A frame with contact or
focus data adds a `| p1` suffix. A build without the RustV feature rejects
that suffix. Both builds support an optional `| m1` section for the active
gamepad's motion samples. The original `InputFrame`, `record`, `frames` and
`next_frame` APIs keep their keyboard, mouse, axes and button fields. Use
`record_input` and `play_next` to include the additional samples. Lantern's SDK
commands for recording a game use a separate JSON format.

## Read a gamepad

Read the [active gamepad](../src/native/input.rv) in `Game::update`.
Use `gamepad_pressed` for one action, `gamepad_down` for a held control
and `gamepad_released` for the end of a press. A quick tap between two
updates can produce both edges with `gamepad_down` false. Lantern clears
the edges before the next simulation update, including catch-up steps.

```rust
use rust native;
use lantern_engine::{GamepadAxis, GamepadButton, Input};

fn read_pad(&Input input) -> ((f32, f32), f32, bool) {
    let movement = input.gamepad_left_stick(0.18);
    let strength = input.gamepad_axis(GamepadAxis::LeftTrigger);
    let chord = input.gamepad_pressed(GamepadButton::LeftTrigger);
    return (movement, strength, chord);
}
```

Sticks run from −1 to 1 with positive Y down. Triggers run from 0 to 1.
[Portable RustV](../src/rustv/controller.rv) normalizes the signed SDL
readings and computes six virtual buttons. Each trigger activates at
0.5. Left-stick directions activate at 0.55 on the corresponding axis.
A diagonal can press two directions at once. The stick dead zone affects
the returned movement vector independently of these thresholds.

The [input collector](../src/native/input/events.rv) tracks transitions
in SDL event order, then reads the active pad to settle the held state.
A press on another controller or a deliberate stick or trigger movement
switches the active device. The first four face buttons use positions
such as `South` and `West` so a game can keep its layout across brands.
Record and play taps through `InputReplay`. A press that ends with the
button up restores both edges from the existing replay fields.

For a queue-level regression test on Linux, use a build with SDL's virtual
joystick driver. The [local build](#build-with-a-local-rustv-sdl-checkout)
includes it in the `full` profile. This optional test queues a trigger tap
and both stick directions, removes a second controller, then checks the
next two updates. It uses the dummy driver and needs no physical pad.

```sh
SDL_VIDEO_DRIVER=dummy SDL_RENDER_DRIVER=software RUSTV_SDL_PROFILE=full \
  "$RUSTV_SDL_DIR/tools/cargo.sh" test --locked --lib virtual_axis_taps -- --ignored --test-threads=1
```

### Show the label on the active pad

Bind jump to `GamepadButton::South`. In a menu, look up the printed
label for that position. Lantern refreshes the labels when a player
switches controllers or SDL remaps the one in use.

```rust
use rust native;
use lantern_engine::{GamepadButton, GamepadLayout, Input};

fn jump_prompt(&Input input) -> &'static str {
    return input.gamepad_button_label(GamepadButton::South).unwrap_or("South");
}

fn preview_prompt(GamepadLayout layout) -> &'static str {
    let mut input = Input::default();
    input.set_gamepad_layout(layout);
    return jump_prompt(&input);
}
```

Call `input.gamepad_layout()` to read the whole layout. The preview
above supplies a layout for a test or a menu mockup. Setting a known
layout connects a simulated pad without pressing a button.

| GamepadLayout | South | East | West | North |
| --- | --- | --- | --- | --- |
| `Abxy` | A | B | X | Y |
| `Axby` | A | X | B | Y |
| `Bayx` | B | A | Y | X |
| `Symbols` | Cross | Circle | Square | Triangle |

An unknown layout, a disconnected pad or a button outside these four
positions returns `none()`. Supply a position or action as a fallback.
`InputReplay::record_input` saves known layouts in an optional field
such as `| l1 symbols`. Playback with `play_next` restores the labels
without storing the device name. Older recordings use `Unknown`.

### Give a player tactile feedback

Request vibration in `Game::update`. Use `rumble_gamepad` for the
low and high frequency motors. Use `rumble_gamepad_triggers` to pulse the
left and right triggers separately. Both methods target the active pad.
Keep a visual or audible cue for players without compatible hardware.

```rust
use rust native;
use lantern_engine::EngineControl;
use std::time::Duration;

fn pulse(&mut EngineControl control, bool left) {
    let duration = Duration::from_millis(65);
    control.rumble_gamepad(0.15, 0.0, duration);
    let (a, b) = if left { (0.5, 0.0) } else { (0.0, 0.5) };
    control.rumble_gamepad_triggers(a, b, duration);
}
```

Pass a strength from 0 to 1 for each motor. Lantern clamps the values
and treats nonfinite input as zero. A positive duration lasts at least
one millisecond and at most five seconds. A zero duration or two zero
strengths stops that pair. When several fixed updates share a frame,
the strongest request for each motor wins. Each pair keeps its own
longest duration. To cancel a pulse, send the stop request on a later
frame.

[Lantern Chimes](../src/native/examples/rustv_chimes.rv) uses short
pulses for individual notes and longer ones for chords. The browser
test records requests using a simulated controller.

### Read motion from a controller

Opt in when you create the engine with
`Engine::from_config(config)?.with_gamepad_motion(true)`. Lantern enables
the available sensors on the active gamepad. A button or stick can switch
pads. Moving a second pad leaves the active controller alone.

`input.gamepad_motion()` returns the latest three-axis samples. Acceleration
includes gravity and uses metres per second squared. Angular velocity uses
radians per second. Each field is `none()` until a valid reading arrives.
Use a stick for pads without a gyroscope and browsers that only supply
buttons and axes. Multiply the angular velocity by the duration
of each fixed update to get the angle in radians.

```rustv
use rust native;
use lantern_engine::Input;

fn turn(&Input input, f32 dt) -> f32 {
    let speed = match input.gamepad_motion().angular_velocity {
        some([_, y, _]) => y,
        none() => -2.0 * input.gamepad_right_stick(0.15).0,
    };
    speed * dt
}
```

A changed reading wakes `Input::has_frame_activity`. Fixed updates retain
the last measurement. Switching pads or disconnecting the active controller
clears it. Use `Input::set_gamepad_motion` to supply a synthetic snapshot.
Replay stores a bit mask after `m1` and three numbers for each present
field, acceleration first (1) and angular velocity second (2).

Run the two-pad test with a Linux build containing the virtual driver.

```sh
SDL_VIDEO_DRIVER=dummy SDL_AUDIO_DRIVER=dummy SDL_RENDER_DRIVER=software RUSTV_SDL_PROFILE=full \
  "$RUSTV_SDL_DIR/tools/cargo.sh" test --locked --lib virtual_motion -- --ignored --test-threads=1
```

## Add a thumbstick

With the default RustV feature, build the engine with
`Engine::from_config(config)?.with_touch_mouse_events(false)` if the game
handles fingers directly. This keeps SDL from sending a second click to the
game for each tap. It leaves mouse, pen and keyboard input available. The
choice is local to this instance. Keep the default for a mouse-only game.

Store the ID of the finger that pressed the pad. A second finger can then
control another pad or a button. In the fixed update, use the same logical
center and radius that you draw in the overlay.

```rust
let center = Vec2::new(112.0, 345.0);
let radius = 64.0;
let mut axis = Vec2::new(0.0, 0.0);
for point in input.contacts().filter(|point| !point.pen) {
    let delta = Vec2::new(point.x, point.y) - center;
    if self.pad_id.is_none() && point.pressed && delta.len() <= radius {
        self.pad_id = Some(point.id);
    }
    if self.pad_id == Some(point.id) {
        axis = point.virtual_stick(center, radius, 0.12);
        if point.released { self.pad_id = None; }
    }
}
```

`pad_id` is an `Option<u32>` initialized to `None`. The axis points right
and down. Its length rises from zero at 12 percent of the radius to one at
the rim. Dragging beyond the rim preserves direction. A release or focus
cancellation returns zero. The software renderer uses SDL’s viewport
conversion. GPU overlays convert normalized finger coordinates and pen
window positions into the logical frame used by `render_graphics_overlay`.

## Make a sound without an audio device

`AudioClip::render` mixes one block into a reusable stereo clip. Give it the
sample rate in Hz, the exact number of stereo frames and a closure. All
voices in that closure start together. For example, at 48 kHz, 4,800
frames last a tenth of a second.

```rustv
use rust native;
use lantern_engine::AudioClip;

pub fn chime() -> result<AudioClip, text> {
    AudioClip::render(48_000, 4800, |audio| {
        audio.tone(660.0, 0.10, 0.30);
        audio.tone(990.0, 0.06, 0.15);
        audio.noise_burst(0.012, 0.03, 17);
    })
}
```

Call this once when loading the scene. For playback, keep an
`AudioClipCursor` per voice. In your update, pass the clip, cursor,
step duration and `AudioClipPlayback::default()` to `audio.mix_clip`.
A one-shot returns `false` in the block that consumes its last frame,
even if the last frame fills the block exactly. Reset the cursor to play
from the start. A looping clip interpolates from its
last stereo pair to its first. The cursor retains fractional source
frames between updates, including when the output rate differs.

A silent part of the block stays zero. A longer tone keeps its fade
and stops at the edge of the block. Lantern clamps the final sum to
`[-1, 1]` after mixing. It accepts 8,000 to 192,000 Hz and requires
at least one frame. Read `clip.peak_amplitude()` for the largest
absolute sample and `clip.rms_amplitude()` for the root mean square
of both channels.

The [portable mixer](../src/rustv/audio.rv) borrows the voice and
output buffers. The [comparisons](../src/native/audio/comparison.rv)
check the sample bits and the cursor against a scalar implementation.
Run `cargo test --locked --lib audio::` to exercise it without a sound
device.

## Load and save a WAV file

The [WAVE reader](../src/native/audio/wave.rv) accepts mono or stereo,
8,000 through 192,000 Hz, with 16-, 24- or 32-bit integer PCM or 32-bit
IEEE float samples. It also accepts those encodings in a
`WAVEFORMATEXTENSIBLE` header, as used by common 24-bit exporters.
The reader checks the format identifier, sample precision, speaker count
and frame alignment. It duplicates a mono channel into both ears.

Append this function to the [chime above](#make-a-sound-without-an-audio-device)
to save a file. To load an existing file, pass its bytes to
`AudioClip::from_wav_bytes`.

```rustv
pub fn save_chime() -> result<(), text> {
    let source = chime()?;
    let bytes = source.to_wav_bytes()?;
    let copy = AudioClip::from_wav_bytes(&bytes)?;
    assert_eq!(source.stereo_frames(), copy.stereo_frames());
    std::fs::write("chime.wav", bytes).map_err(|e| e.to_string())
}
```

`to_wav_bytes` returns stereo IEEE float WAVE at the clip's sample rate.
It clamps out-of-range channels to `[-1, 1]` and preserves the other
sample bits, including signed zero. The file contains the decoded
samples and frame count. Source metadata and extra chunks are discarded.
The conversion uses [portable RustV](../src/rustv/wave.rv) over borrowed
slices. The file call in this example is optional. A browser app can keep
the bytes in memory.

```sh
cargo test --locked --lib audio::wave
cargo test --locked --lib audio::comparison::wave
```

## Play a sound across updates

In a game update, call `audio.tone(440.0, 0.09, 0.25)` once when an
event happens. A 90 ms tone spans more than five updates at 60 Hz.
Lantern keeps the fade going while the next sound starts on its own
tick. Calling `tone` again on every update starts overlapping voices.
The same rule applies to `noise_burst`. For sampled audio, keep the
cursor and call `mix_clip` each update until it returns `false`.

Lantern sends the device only the elapsed part of the mix. The rest
can still combine with later voices before the samples are clamped.
If the output device stops draining audio, the [SDL stream](../src/native/sdl.rv)
can fall behind the game. When a new update would bring the queued audio
past one second, Lantern drains small blocks from the oldest end before
adding the new mix. A note can start before this limit and finish after
it. Recording an `AudioClip` keeps every frame, even during a long pause.

Lantern ignores a procedural voice with a non-finite duration, frequency
or gain. A non-finite sample gain mutes that voice while the cursor keeps
moving. Non-finite pan defaults to center and non-finite playback rate
defaults to normal speed. A non-finite master volume mutes the mixer.
Fractional output frames carry over, so 120 updates per second can
alternate 368 and 367 stereo frames at 44,100 Hz. The samples are
the same when the engine runs several fixed updates before drawing.

## Play Lantern Chimes

[Chimes](../src/native/examples/rustv_chimes.rv) turns one synthesized
note into a stereo instrument. Press `A S D F G H J K`, tap the bars,
or drag across them. Use two fingers for a chord. Press Space or choose
**Play** to hear the demo. **Stop** lets the last notes fade. Escape
closes the desktop window.

On a gamepad use the D-pad for the low notes and the four face buttons
for the high notes. Each group follows **left, down, up, right**.
Press either trigger for a chord or **Start** for the demo. The keycaps
switch to controller diagrams as soon as you play a note on the pad.
A keyboard note switches the labels back. With vibration support, the
D-pad and face buttons pulse different motors. Each chord pulses its
own trigger on controllers with trigger motors.

```sh
cargo run --locked --example rustv_chimes
cargo run --locked --example rustv_chimes -- --wav chimes.wav
cargo test --locked --example rustv_chimes
```

The second command writes the same melody without opening a window or
an audio device. Choose a fresh file name to keep an earlier recording.
The 48 kHz stereo file is 4.55 seconds long, including a final decay
window. The test compares the export with playing each chord manually
and checks all the stereo pairs.

To change the tune, edit `SONG`. Each entry lasts twelve ticks at
60 updates per second. Set bit 0 to strike the leftmost bar, bit 7 for
the rightmost, or both for a chord. A zero lets the previous notes ring.
Each bar plays the same clip through its own `AudioClipCursor`.
Changing `rate` changes both pitch and duration. Changing `pan` places
the note between the left and right channels.

### Record a sequence

`AudioClip::render_blocks` calls a mixer once per block with the output
audio, the first frame index and the actual number of frames. One frame
holds two samples. The final block can be shorter. This example schedules
a pair of notes one tick apart, each with a tail spanning several ticks.

```rustv
use rust native;
use lantern_engine::AudioClip;

pub fn two_notes() -> result<AudioClip, text> {
    AudioClip::render_blocks(48_000, 6000, 800, |audio, start, _count| {
        if start == 0   { audio.tone(440.0, 0.10, 0.35); }
        if start == 800 { audio.tone(660.0, 0.10, 0.25); }
    })
}
```

For sampled voices, call `audio.mix_clip` on each active block with
the same cursor. Lantern mixes exactly the block length and advances
that cursor. It clips the combined output once, then returns the full
clip in memory. Use `to_wav_bytes` to save it.

### Play Chimes in a browser

With [the Emscripten toolchain](#run-ink-in-a-browser) and Node.js,
build the same example and package it as [one offline page](#open-an-example-offline).

```sh
export EMCC_CFLAGS="-O2 -sALLOW_MEMORY_GROWTH=1 -sMIN_WEBGL_VERSION=2 -sMAX_WEBGL_VERSION=2 -sFULL_ES3=1 -sGL_ENABLE_GET_PROC_ADDRESS=1"
export CARGO_TARGET_DIR="$PWD/target/chimes"
cargo build --locked --release --target wasm32-unknown-emscripten --example rustv_chimes
programs="$CARGO_TARGET_DIR/wasm32-unknown-emscripten/release/examples"
node scripts/browser-example.mjs "$programs/rustv_chimes.js" "$CARGO_TARGET_DIR/chimes.html"
```

Open `target/chimes/chimes.html` and tap a bar to enable sound. The
[Playwright test](../tests/web_chimes.mjs) listens to the stereo output
inside the browser. Run `node tests/web_chimes.mjs target/chimes/chimes.html`
with a working audio output. It checks pitch and panning on mouse,
keyboard, touch and simulated gamepad input. It disconnects and reconnects
the pad before playing both trigger chords and checks the pulse and stop
requests for all four motors. It also suspends Web Audio
for over a second, plays a high note while paused and checks the note
after playback resumes. Use `LANTERN_BROWSER=firefox` for Firefox.

## Read audio samples

`AudioClip::stereo_frames()` borrows the decoded master as stereo pairs in left/right order. Read a window with `clip.stereo_frames().get(first..end)`. The underlying storage stays with the clip.

## Check a change

The [trace program](../src/native/examples/rustv_trace.rv) runs the public engine API over 4,096 deterministic scenes without opening a window. It covers signed zero, tiny and non-finite values, antipodal rotations, collapsed scales, parallel rays, empty viewports, mirrored models, edited grid vertices and indices, mixed audio, analog movement and the order of game-supplied collision queries. The script compares the ordered output byte for byte and reports the first differing line. Finite floats use round-trippable representations. NaN payloads are ignored.

The [frame trace](../src/native/examples/rustv_frames.rv) compares every pixel in 5,376 captures across 256 scenes, including empty frames, narrow rows, fractional display scaling, transparent input, clipped sprites, circles, strokes, triangles, curves, gradients, rounded panels, shadows and repeated passes.

For a closer look at a difference, save both runs and inspect the named records around the reported line.

```sh
cargo run --locked --no-default-features --example rustv_trace -- rust > target/rust.trace
cargo run --locked --example rustv_trace -- rustv > target/rustv.trace
diff -u target/rust.trace target/rustv.trace
```

Keep the trace focused on game-visible behavior. When adding a new RustV routine, cover it in the owning module’s tests and add a representative call to the trace.
