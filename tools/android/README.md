# Lantern Android packaging

Use [the RustV build driver](../../docs/rustv.md#build-a-local-android-apk-with-rustv)
to package a native RustV file or module directory and a local RustV-SDL
build. It produces a debug APK for Arm64 or x86-64 using the Android SDK
and JDK. The `--apk` command uses the activity loader in RustV-SDL.

## Package a Cargo project

Lantern uses SDLActivity with two 64-bit shared libraries. The package includes
the pinned SDL3 build and an application library exported as `libmain.so`.
In the native RustV library, define `run() -> result<(), text>` and invoke
`lantern_engine::android_main!(run, "Application name");` in the same module.
Cargo includes this module when it builds the application library. The packager
requests `cdylib` output only for Android, so browser and desktop builds do not
also link an unused shared-library artifact.

This helper builds one local APK per Android ABI with Gradle’s debug key.
It compiles against Android SDK 35 and targets API 21 or newer, depending on
the app's dependencies. Keep debug packages for local testing.

From the application directory, pass the library target name, package ID,
label, version, version code, orientation and output path.

```sh
lantern_engine/tools/android/build-apk.sh \
  . lantern_2048 games.openlantern.lantern2048 \
  "Lantern 2048" 0.1.1 2 portrait \
  dist/android/lantern-2048-0.1.1-android-arm64-v8a.apk
```

The default target is `arm64-v8a`. Set `LANTERN_ANDROID_ABI=x86_64` for
an x86-64 emulator. Install the matching Rust standard library and choose a
separate output filename when building both packages.

| Android ABI | Rust target | Direct SDL target |
| --- | --- | --- |
| `arm64-v8a` | `aarch64-linux-android` | `android` |
| `x86_64` | `x86_64-linux-android` | `android-x86_64` |

Use Linux x86-64 with RustV 0.1.0-dev, the selected Rust target,
Android SDK platform 35, Android build tools, NDK 27, CMake, Python 3,
Java and `sha256sum`. Set `ANDROID_SDK_ROOT` and
optionally `ANDROID_NDK_HOME`. The script reuses the Android Java/Gradle template
from the exact SDL source crate resolved by the application's lockfile, verifies
the exported `SDL_main`, APK signature, package ID, and both native libraries,
then prints the final SHA-256.

## Activity lifetime

The usual `lantern_engine::android_main!(run, "My app");` keeps the SDL
default policy. Use `lantern_engine::android_main!(run, "My app", recreate);`
to let Android run the entry point again in the same process. The macro
sets `SDL_HINT_ANDROID_ALLOW_RECREATE_ACTIVITY` before calling your runner.
Create one engine per call. Stop workers owned by the old session and
release its resources on return. Save any game state needed on a restart.
Use persistent storage for anything that should survive process death.

Lantern registers a process-wide application context with `ndk-context`
before entering the runner. The context is suitable for application services
and certificate verification. Get the current activity from SDL when you
need a live window. Release the JNI local reference after use.

For the stock SDL 3.4.14 template, staging adds a Java
[handoff](ActivityHandoff.java) in the build directory. When Android
destroys an activity, it asks the worker to quit. The UI stays responsive
while the worker finishes any pending GPU work and runs native cleanup.
If a replacement arrives early, the UI starts the latest one after the
old worker has finished. Normal completion can close only the worker's own
activity. The dependency cache stays unchanged. A custom
`LANTERN_SDL_ANDROID_PROJECT` supplies its own handler.

To try both paths on a test emulator, press Home and return to the app.
Next change the display size setting, then restore it. Check logcat for a
fresh `SDL_main` and engine startup after each activity replacement and
confirm that the new window responds to input.

## Build with RustV-SDL

Set `RUSTV_COMPILER` to the RustV driver. Put `rustv-import` next to it.
Use `RUSTV_SDL_DIR` for a checkout containing `tools/cargo.sh` and
`port/cmake/android.toolchain.cmake`. Leave it unset for stock SDL.

```sh
export RUSTV_COMPILER=/path/to/rustv1
export RUSTV_SDL_DIR=/path/to/RustV-SDL
export RUSTV_SDL_TARGET_DIR="$PWD/target/android-rustv"
lantern_engine/tools/android/build-apk.sh . demo local.lantern.demo \
  "Demo" 0.1.0 1 sensorLandscape target/android/demo-debug.apk
```

To build the same client for an x86-64 emulator with direct SDL, use a
checkout with the `android-x86_64` target. Both ABIs use the same CMake
toolchain. For builds through `sdl3-sys`, staging checks the ABI in
`CMakeCache.txt` before reading the shared library.

```sh
LANTERN_ANDROID_ABI=x86_64 RUSTV_SDL_DIRECT=1 \
  lantern_engine/tools/android/build-apk.sh . demo local.lantern.demo \
  "Demo" 0.1.0 1 sensorLandscape target/android/demo-x86_64-debug.apk
```

For a checkout with direct Android support, add `RUSTV_SDL_DIRECT=1`.
The SDL library then builds from the RustV modules through Ninja. The
packager looks up the binding's exact SDL Java project in Cargo metadata
even when its build script is skipped. It checks the six-object archive,
the configured source path and target, the SDL version against the Java
project, and the Cargo search path and digest against the shared library.

To build the binding declarations from RustV as well, set
`RUSTV_SDL_BINDINGS=1` with `RUSTV_SDL_DIRECT=1` and a checkout containing
`bindings/Direct.cmake`. The helper applies the same Cargo package override
to the build and the metadata query. Staging checks that Cargo selected the
generated manifest before following its dependency on the Android Java project.

The local RustV-SDL build defaults to `target/rustv-sdl`. Give it a fresh
`RUSTV_SDL_TARGET_DIR` when switching checkouts. The regular build follows
Cargo's `CARGO_TARGET_DIR`. To iterate faster, set `LANTERN_ANDROID_PROFILE=dev`.
The default `release` profile still produces a debug-signed package. With Cargo,
Gradle and the Gradle wrapper already cached, `LANTERN_ANDROID_OFFLINE=1`
runs the build without fetching dependencies.

[stage.py](stage.py) reads the Cargo artifact messages and the resolved package
graph. It selects the active `sdl3-sys` output and that build's `sdl3-src`
project. With the integrated RustV-SDL build it verifies the toolchain path and the six-member
archive. It checks the selected ELF architecture, the exports `SDL_main` and `JNI_OnLoad`, the
dynamic SDL dependency, and the installed `libSDL3.so`. It strips the two
libraries with the NDK and checks the packaged bytes against both staged files.
The package must contain only the two verified libraries for the requested ABI.

If the build includes `rustls-platform-verifier-android`, the builder also
stages the matching AAR and Kotlin runtime. The SDK’s `dexdump` checks for
definitions of the SDL and verifier classes in the final APK.
The verifier raises the application minimum to API 22. The NDK still compiles
the native libraries for API 21.
Initialize the verifier in application code after Lantern has registered the
Android context and before the client makes its first request.

Both native libraries use [16 KiB load segment alignment](https://developer.android.com/guide/practices/page-sizes).
The builder rejects stale 4 KiB libraries. If an older target directory still
contains a previous SDL build, choose a new target directory and rebuild.

## Launch and diagnose a debug build

Use `portrait`, `sensorPortrait`, `landscape`, `sensorLandscape` or `unspecified`.
The builder sets both the initial activity orientation and the SDL window hint.
Set `config.fullscreen = true` before `Engine::from_config` if your layout
uses the screen edges. Android can temporarily restore its system bars when
the user swipes from an edge.
With the automatic renderer, Lantern tries Vulkan with SPIR-V shaders and
falls back to the software presenter when the device cannot create an SDL
GPU context. On Android, `Log::info`, `Log::warn` and entry-point errors go
to logcat under `LanternEngine`. Keep secrets out of log messages.

On a test emulator, select its serial and use your own package ID.

```sh
adb -s "$ANDROID_SERIAL" install -r -t target/android/demo-debug.apk
adb -s "$ANDROID_SERIAL" shell am start -W -n local.lantern.demo/org.libsdl.app.SDLActivity
adb -s "$ANDROID_SERIAL" logcat -s LanternEngine SDL
```

Run `python3 -B tools/android/test_stage.py` from the engine directory to
test artifact selection and failure handling without an Android SDK.
