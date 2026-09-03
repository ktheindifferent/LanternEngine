#!/usr/bin/env sh
set -eu

usage() {
  echo "usage: build-apk.sh APP_ROOT LIBRARY_NAME APPLICATION_ID LABEL VERSION VERSION_CODE ORIENTATION OUTPUT_APK" >&2
  echo "orientation must be portrait, landscape, sensorPortrait, sensorLandscape, or unspecified" >&2
  exit 2
}

test "$#" -eq 8 || usage

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
APP_ROOT="$(cd "$1" && pwd)"
LIBRARY_NAME="$2"
APPLICATION_ID="$3"
LABEL="$4"
VERSION="$5"
VERSION_CODE="$6"
ORIENTATION="$7"
OUTPUT_APK="$8"
TARGET_TRIPLE="aarch64-linux-android"
ANDROID_ABI="arm64-v8a"
ANDROID_API=21

test -f "${APP_ROOT}/Cargo.toml" || usage
case "${LIBRARY_NAME}" in ''|*[!a-zA-Z0-9_]*) usage ;; esac
case "${APPLICATION_ID}" in ''|*[!a-zA-Z0-9._]*) usage ;; esac
case "${VERSION}" in ''|*[!a-zA-Z0-9.+-]*) usage ;; esac
case "${VERSION_CODE}" in ''|*[!0-9]*) usage ;; esac
case "${ORIENTATION}" in portrait|landscape|sensorPortrait|sensorLandscape|unspecified) ;; *) usage ;; esac
case "${LABEL}" in ''|*'<'*|*'>'*|*'&'*) usage ;; esac

for command in awk cargo find java sha256sum unzip; do
  command -v "${command}" >/dev/null 2>&1 || {
    echo "required command not found: ${command}" >&2
    exit 1
  }
done

SDK_ROOT="${ANDROID_SDK_ROOT:-${ANDROID_HOME:-${HOME}/.android-sdk}}"
test -d "${SDK_ROOT}/platforms/android-35" || {
  echo "Android SDK platform 35 is missing below ${SDK_ROOT}" >&2
  exit 1
}

if test -n "${ANDROID_NDK_HOME:-}"; then
  NDK_ROOT="${ANDROID_NDK_HOME}"
else
  NDK_ROOT="$(find "${SDK_ROOT}/ndk" -mindepth 1 -maxdepth 1 -type d -print | sort -V | tail -1)"
fi
test -x "${NDK_ROOT}/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android${ANDROID_API}-clang" || {
  echo "Android NDK aarch64 clang is missing below ${NDK_ROOT}" >&2
  exit 1
}

BUILD_TOOLS="$(find "${SDK_ROOT}/build-tools" -mindepth 1 -maxdepth 1 -type d -print | sort -V | tail -1)"
test -x "${BUILD_TOOLS}/apksigner" || {
  echo "Android apksigner is missing below ${SDK_ROOT}" >&2
  exit 1
}
test -x "${BUILD_TOOLS}/aapt" || {
  echo "Android aapt is missing below ${SDK_ROOT}" >&2
  exit 1
}

cd "${APP_ROOT}"
cargo fetch --locked

if test -n "${LANTERN_SDL_ANDROID_PROJECT:-}"; then
  SDL_ANDROID_PROJECT="${LANTERN_SDL_ANDROID_PROJECT}"
else
  SDL_SOURCE_VERSION="$(awk '
    /^name = "sdl3-src"$/ { package_found = 1; next }
    package_found && /^version = / {
      gsub(/^version = "|"$/, "")
      print
      exit
    }
  ' Cargo.lock)"
  test -n "${SDL_SOURCE_VERSION}" || {
    echo "sdl3-src is missing from ${APP_ROOT}/Cargo.lock" >&2
    exit 1
  }
  CARGO_REGISTRY_ROOT="${CARGO_HOME:-${HOME}/.cargo}/registry/src"
  SDL_ANDROID_PROJECT="$(find "${CARGO_REGISTRY_ROOT}" \
    -path "*/sdl3-src-${SDL_SOURCE_VERSION}/SDL/android-project" \
    -type d -print | head -1)"
fi
test -f "${SDL_ANDROID_PROJECT}/gradlew" || {
  echo "SDL3 Android project matching Cargo.lock was not found; set LANTERN_SDL_ANDROID_PROJECT" >&2
  exit 1
}

case "${CARGO_TARGET_DIR:-}" in
  '') TARGET_DIR="${APP_ROOT}/target" ;;
  /*) TARGET_DIR="${CARGO_TARGET_DIR}" ;;
  *) TARGET_DIR="${APP_ROOT}/${CARGO_TARGET_DIR}" ;;
esac

ANDROID_CLANG="${NDK_ROOT}/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android${ANDROID_API}-clang"
ANDROID_AR="${NDK_ROOT}/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-ar"
ANDROID_RANLIB="${NDK_ROOT}/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-ranlib"
ANDROID_TOOLCHAIN="${NDK_ROOT}/build/cmake/android.toolchain.cmake"

echo "Building ${LABEL} Rust cdylib for ${ANDROID_ABI}..."
ANDROID_HOME="${SDK_ROOT}" \
ANDROID_SDK_ROOT="${SDK_ROOT}" \
ANDROID_NDK_HOME="${NDK_ROOT}" \
ANDROID_NDK_ROOT="${NDK_ROOT}" \
ANDROID_PLATFORM="android-${ANDROID_API}" \
ANDROID_ABI="${ANDROID_ABI}" \
CMAKE_TOOLCHAIN_FILE="${ANDROID_TOOLCHAIN}" \
CC_aarch64_linux_android="${ANDROID_CLANG}" \
AR_aarch64_linux_android="${ANDROID_AR}" \
RANLIB_aarch64_linux_android="${ANDROID_RANLIB}" \
CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="${ANDROID_CLANG}" \
cargo rustc --locked --release --lib --target "${TARGET_TRIPLE}" --crate-type cdylib

RUST_LIBRARY="${TARGET_DIR}/${TARGET_TRIPLE}/release/lib${LIBRARY_NAME}.so"
test -s "${RUST_LIBRARY}" || {
  echo "Rust cdylib was not produced at ${RUST_LIBRARY}" >&2
  exit 1
}

SDL_LIBRARY="$(find "${TARGET_DIR}/${TARGET_TRIPLE}/release" -type f -name libSDL3.so -print | head -1)"
test -s "${SDL_LIBRARY}" || {
  echo "sdl3-sys did not leave a packageable libSDL3.so" >&2
  exit 1
}

READELF="${NDK_ROOT}/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-readelf"
"${READELF}" --dyn-syms "${RUST_LIBRARY}" | grep -q ' SDL_main$' || {
  echo "Rust cdylib does not export SDL_main; invoke lantern_engine::android_main!" >&2
  exit 1
}

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/lantern-android.XXXXXX")"
trap 'rm -rf "${WORK_DIR}"' EXIT
cp -R "${SDL_ANDROID_PROJECT}/." "${WORK_DIR}/"
cp "${SCRIPT_DIR}/app-build.gradle" "${WORK_DIR}/app/build.gradle"
cp "${SCRIPT_DIR}/AndroidManifest.xml" "${WORK_DIR}/app/src/main/AndroidManifest.xml"
mkdir -p "${WORK_DIR}/app/libs/${ANDROID_ABI}"
cp "${RUST_LIBRARY}" "${WORK_DIR}/app/libs/${ANDROID_ABI}/libmain.so"
cp "${SDL_LIBRARY}" "${WORK_DIR}/app/libs/${ANDROID_ABI}/libSDL3.so"

echo "Packaging debug-signed internal-prealpha APK..."
ANDROID_HOME="${SDK_ROOT}" ANDROID_SDK_ROOT="${SDK_ROOT}" \
  "${WORK_DIR}/gradlew" --no-daemon --console=plain \
    -p "${WORK_DIR}" \
    -PLANTERN_APPLICATION_ID="${APPLICATION_ID}" \
    -PLANTERN_LABEL="${LABEL}" \
    -PLANTERN_VERSION="${VERSION}" \
    -PLANTERN_VERSION_CODE="${VERSION_CODE}" \
    -PLANTERN_ORIENTATION="${ORIENTATION}" \
    assembleDebug

PACKAGED_APK="${WORK_DIR}/app/build/outputs/apk/debug/app-debug.apk"
test -s "${PACKAGED_APK}" || {
  echo "Gradle did not produce an APK" >&2
  exit 1
}

OUTPUT_DIR="$(dirname "${OUTPUT_APK}")"
mkdir -p "${OUTPUT_DIR}"
cp "${PACKAGED_APK}" "${OUTPUT_APK}"

"${BUILD_TOOLS}/apksigner" verify --verbose --print-certs "${OUTPUT_APK}" >/dev/null
"${BUILD_TOOLS}/aapt" dump badging "${OUTPUT_APK}" | grep -q "package: name='${APPLICATION_ID}'"
unzip -l "${OUTPUT_APK}" | grep -q "lib/${ANDROID_ABI}/libmain.so"
unzip -l "${OUTPUT_APK}" | grep -q "lib/${ANDROID_ABI}/libSDL3.so"
sha256sum "${OUTPUT_APK}"
echo "APK verification passed: ${OUTPUT_APK}"
