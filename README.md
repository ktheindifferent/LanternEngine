# Lantern Engine

Lantern is a RustV game engine for desktop, browser and Android games. It
combines SDL3 windowing, input and audio with a software renderer, SDL GPU
and WebGL 2. Games can use the engine through the RustV SDK or Cargo.

[Build Lantern Ink for Android](docs/rustv.md#build-a-local-android-apk-with-rustv) with the RustV SDK, RustV-SDL and Android tools. The same scene accepts mouse, pen and touch input.

## Run a scene

With a Linux [RustV 0.1.0-dev Lantern SDK](https://github.com/ktheindifferent/RustV/blob/main/docs/lantern.md#build-the-development-sdk),
run [Lantern Ink](src/native/examples/rustv_ink.rv) from this checkout.

```sh
export RUSTV_SDK=/absolute/path/to/lantern-sdk
scripts/rustv-example.sh rustv_ink
target/rustv/rustv_ink
```

The helper links the engine **in your SDK**. You can also pass a native
RustV file directly to `"$RUSTV_SDK/rustv1" build --lantern-host game.rv -o game`.
For a game with multiple modules, pass the directory containing `main.rv`.
The [scene guide](docs/rustv.md#build-a-scene-with-the-lantern-sdk) explains how
to share portable game logic and use `--logic`.

## Work on the engine

RustV pins this repository at `stdlib/lantern` and
[RustV-SDL](https://github.com/ktheindifferent/RustV-SDL) at `stdlib/rustv-sdl`.
Make engine changes here. The SDK consumes a reviewed commit and its
`Cargo.lock`. Use Cargo to exercise changes in this checkout before updating
the SDK pin.

```sh
export RUSTV_COMPILER=/absolute/path/to/rustv1
cargo run --locked --example native_scene
```

Keep `rustv-import` beside `rustv1`. See [build prerequisites](#native-prerequisites),
[the direct SDL build](docs/rustv.md#build-with-a-local-rustv-sdl-checkout)
and [how the build works](docs/rustv.md#how-the-build-works).

| Area | Where to start |
| --- | --- |
| Engine API | [Native RustV modules](src/native/lib.rv) and [prelude](src/native/prelude.rv) |
| Portable calculations | [RustV source](src/rustv) and [native adapters](src/native/rustv) |
| Messages and saves | [Read and write typed JSON packets](docs/json.md) |
| Examples | [Scene sources](src/native/examples) and [RustV guide](docs/rustv.md) |
| Windowless WebAssembly | [Build the browser worker from RustV](docs/rustv.md#compile-the-browser-worker-directly) without Cargo or a native SDL archive |
| Browser canvas | [Build an Emscripten player directly](docs/rustv.md#compile-an-emscripten-player-directly) with WebAssembly SIMD and RustV-SDL |
| Direct Linux SDK | [Build from RustV sources](docs/rustv.md#compile-the-engine-directly-on-linux) with [RustV-SDL](https://github.com/ktheindifferent/RustV-SDL) |
| Direct Win64 SDK | [Cross-compile Lantern Ink](docs/rustv.md#cross-compile-for-win64) with RustV-SDL and run the engine tests |
| Cargo integration | [Build script](build.rs) and [compatibility entry point](src/lib.rs) |

## Graphics backends and scene packets

Start with the [engine reference](docs/engine.md#graphics-backends-and-scene-packets)
for backend selection, draw calls, camera feeds and frame capture. For a worked
example, see [a live camera on a surface](docs/rustv.md#show-a-live-camera-on-a-surface)
or [the CPU renderer](docs/rustv.md#choose-a-software-3d-pass).

### Native PBR materials

The [material reference](docs/engine.md#native-pbr-materials) covers texture
slots, filtering, normal maps, material replacement and shader inputs.
See [offline model asset packs](docs/model_asset_packs.md) for importing and
storing animated models. The [RustV importer](docs/model_asset_packs.md#import-a-scene)
reads both JSON glTF and binary GLB. Use the native SDK or enable
`gltf-import` in a Cargo tool.

## Guides

| Topic | Guides |
| --- | --- |
| World and movement | [Terrain](docs/terrain.md), [navigation and collision](docs/navigation.md), [picking](docs/picking.md), [world time](docs/time.md) |
| Interface | [Single-line editing](docs/fields.md), [text in panels](docs/rendering.md), [fallback fonts](docs/rustv.md#use-a-fallback-font), [window controls](docs/engine.md#desktop-windows) |
| Players and devices | [Touch and replay](docs/rustv.md#replay-a-touch-session), [gamepads](docs/rustv.md#read-a-gamepad), [audio clips and waveforms](docs/audio.md) |
| Data | [Save and restore](docs/rustv.md#save-and-reopen-a-game), [asset queues](docs/rustv.md#load-images-and-sounds-during-a-game), [world manifests](docs/engine.md#authoring-files) |
| Platforms | [WebGL](docs/rustv.md#keep-webgl-input-responsive), [Android](docs/rustv.md#android-from-linux), [cross-compilation](docs/rustv.md#cross-compiling-with-an-external-sdl) |
| Example games | [Lantern Ink](docs/rustv.md#draw-and-replay-with-lantern-ink), [Lantern Chimes](docs/rustv.md#play-lantern-chimes), [Wind Study](docs/rustv.md#animate-a-model-in-webgl-2) |

## Native prerequisites

On x86-64 and ARM64 GNU/Linux, Cargo builds and statically links SDL
3.4.14 with the matching bindings. Install CMake, pkg-config and the
Wayland and X11 development headers. For Vulkan, install a compatible GPU
driver. Debian and Ubuntu provide the XScreenSaver headers in `libxss-dev`. See the [Linux CI setup](.github/workflows/ci.yml) for the full list.
The executable does not load a system `libSDL3.so` at runtime.
The checked-in Cargo configuration disables SDL's unused XTest input-injection
extension without disabling its normal X11 input backend. macOS and Windows
retain the system-SDL link path and require SDL3 development files. For a
cross-build or a local SDL build, point `LANTERN_SDL3_LIB_DIR` at the
absolute path to the target's [link libraries](docs/rustv.md#cross-compiling-with-an-external-sdl).

## Roadmap

The prioritized engine, Studio, hosted API, marketplace, and consumer migration
backlog lives in [`LANTERN-TODO.md`](LANTERN-TODO.md).

## License

Lantern Engine is licensed under the [GNU General Public License, version 3 only](LICENSE)
(`GPL-3.0-only`). Third-party components retain their own licenses.
