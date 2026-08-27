# Lantern Android packaging

Lantern's Android runtime is an SDLActivity plus two arm64 shared libraries:
the pinned SDL3 build and an application library exported as `libmain.so`.
Applications keep an ordinary Rust library with one
`run() -> Result<(), String>` function for every target and invoke
`lantern_engine::android_main!(run, "Application name")` there. The packager
requests `cdylib` output only for Android, so browser and desktop builds do not
also link an unused shared-library artifact.

The initial internal-prealpha packager targets Android API 21+, compiles against
SDK 35, emits one `arm64-v8a` APK, and uses Gradle's standard debug signature.
That signature makes the package installable for private testing; it is not a
Play Store release identity. Public promotion requires an offline release key,
key rotation/recovery policy, Android App Bundle output, multiple ABIs, emulator
and device launch tests, permission review, and Play signing decisions.

An application calls the script with explicit immutable package identity:

```sh
lantern_engine/tools/android/build-apk.sh \
  . lantern_2048 games.openlantern.lantern2048 \
  "Lantern 2048" 0.1.1 2 portrait \
  dist/android/lantern-2048-0.1.1-android-arm64-v8a.apk
```

Required tools are Rust with `aarch64-linux-android`, Android SDK platform 35,
Android build tools, NDK 27+, Java, and `sha256sum`. Set `ANDROID_SDK_ROOT` and
optionally `ANDROID_NDK_HOME`. The script reuses the Android Java/Gradle template
from the exact SDL source crate resolved by the application's lockfile, verifies
the exported `SDL_main`, APK signature, package ID, and both native libraries,
then prints the final SHA-256.
