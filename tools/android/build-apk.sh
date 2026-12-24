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
ANDROID_ABI="${LANTERN_ANDROID_ABI:-arm64-v8a}"
case "$ANDROID_ABI" in
  arm64-v8a)
    TARGET_TRIPLE=aarch64-linux-android
    TARGET_KEY=aarch64_linux_android
    CARGO_LINKER=CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER
    SDL_TARGET=android ;;
  x86_64)
    TARGET_TRIPLE=x86_64-linux-android
    TARGET_KEY=x86_64_linux_android
    CARGO_LINKER=CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER
    SDL_TARGET=android-x86_64 ;;
  *) echo "LANTERN_ANDROID_ABI must be arm64-v8a or x86_64" >&2; exit 2 ;;
esac
export LANTERN_ANDROID_ABI="$ANDROID_ABI"
ANDROID_API=21

test -f "${APP_ROOT}/Cargo.toml" || usage
case "${LIBRARY_NAME}" in ''|*[!a-zA-Z0-9_]*) usage ;; esac
case "${APPLICATION_ID}" in ''|*[!a-zA-Z0-9._]*) usage ;; esac
case "${VERSION}" in ''|*[!a-zA-Z0-9.+-]*) usage ;; esac
case "${VERSION_CODE}" in ''|*[!0-9]*) usage ;; esac
case "${ORIENTATION}" in portrait|landscape|sensorPortrait|sensorLandscape|unspecified) ;; *) usage ;; esac
case "${LABEL}" in ''|*'<'*|*'>'*|*'&'*) usage ;; esac

for command in cargo find java python3 sha256sum; do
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

if test -n "${ANDROID_NDK_HOME:-${ANDROID_NDK_ROOT:-}}"; then
  NDK_ROOT="${ANDROID_NDK_HOME:-${ANDROID_NDK_ROOT}}"
else
  NDK_ROOT="$(find "${SDK_ROOT}/ndk" -mindepth 1 -maxdepth 1 -type d -print | sort -V | tail -1)"
fi
test -x "${NDK_ROOT}/toolchains/llvm/prebuilt/linux-x86_64/bin/$TARGET_TRIPLE${ANDROID_API}-clang" || {
  echo "Android NDK $TARGET_TRIPLE clang is missing below ${NDK_ROOT}" >&2
  exit 1
}

BUILD_TOOLS="$(find "${SDK_ROOT}/build-tools" -mindepth 1 -maxdepth 1 -type d -print | sort -V | tail -1)"
test -x "${BUILD_TOOLS}/apksigner" || {
  echo "Android apksigner is missing below ${SDK_ROOT}" >&2
  exit 1
}
test -x "${BUILD_TOOLS}/dexdump" || {
  echo "Android dexdump is missing below ${SDK_ROOT}" >&2
  exit 1
}
test -x "${BUILD_TOOLS}/aapt" || {
  echo "Android aapt is missing below ${SDK_ROOT}" >&2
  exit 1
}

# Resolve relative paths before switching to the application root.
if test -n "${RUSTV_SDL_DIR:-}"; then
  RUSTV_SDL_DIR="$(cd "${RUSTV_SDL_DIR}" && pwd -P)"
  export RUSTV_SDL_DIR
  if ! test -x "${RUSTV_SDL_DIR}/tools/cargo.sh" ||
     ! test -f "${RUSTV_SDL_DIR}/port/cmake/android.toolchain.cmake"; then
    echo "RUSTV_SDL_DIR must point to a RustV-SDL checkout supporting $ANDROID_ABI" >&2
    exit 1
  fi
  CARGO="${RUSTV_SDL_DIR}/tools/cargo.sh"
else
  CARGO=cargo
fi

case "${LANTERN_ANDROID_PROFILE:-release}" in
  release) set -- --release ;;
  dev) set -- ;;
  *) echo "LANTERN_ANDROID_PROFILE must be dev or release" >&2; exit 2 ;;
esac

cd "${APP_ROOT}"
if test -n "${RUSTV_SDL_DIR:-}" && test "${RUSTV_SDL_DIRECT:-0}" = 1; then
  if ! test -f "${RUSTV_SDL_DIR}/port/cmake/DirectCargo.cmake"; then
    echo "The selected RustV-SDL checkout has no direct Cargo build." >&2
    exit 1
  fi
  target_dir="${RUSTV_SDL_TARGET_DIR:-${APP_ROOT}/target/rustv-sdl}"
  export RUSTV_SDL_DIRECT_DIR="${RUSTV_SDL_DIRECT_DIR:-${target_dir}/direct/$SDL_TARGET}"
fi
case ${RUSTV_SDL_BINDINGS:-0} in
  0) ;;
  1)
    if test -z "${RUSTV_SDL_DIR:-}" || test "${RUSTV_SDL_DIRECT:-0}" != 1 ||
       ! test -f "$RUSTV_SDL_DIR/bindings/Direct.cmake"; then
      echo "RUSTV_SDL_BINDINGS=1 needs the direct build and its RustV bindings." >&2
      exit 2
    fi ;;
  *) echo "RUSTV_SDL_BINDINGS must be 0 or 1." >&2; exit 2 ;;
esac
WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/lantern-android.XXXXXX")"
trap 'rm -rf "${WORK_DIR}"' EXIT
export ANDROID_HOME="${SDK_ROOT}" ANDROID_SDK_ROOT="${SDK_ROOT}"
export ANDROID_NDK_HOME="${NDK_ROOT}" ANDROID_NDK_ROOT="${NDK_ROOT}"
export ANDROID_PLATFORM="android-${ANDROID_API}" ANDROID_ABI
BIN="${NDK_ROOT}/toolchains/llvm/prebuilt/linux-x86_64/bin"
export CMAKE_TOOLCHAIN_FILE="${SCRIPT_DIR}/android.toolchain.cmake"
compiler="$BIN/$TARGET_TRIPLE${ANDROID_API}-clang"
export "CMAKE_TOOLCHAIN_FILE_$TARGET_KEY=$CMAKE_TOOLCHAIN_FILE"
export "CC_$TARGET_KEY=$compiler" "CXX_$TARGET_KEY=$compiler++"
export "AR_$TARGET_KEY=$BIN/llvm-ar" "RANLIB_$TARGET_KEY=$BIN/llvm-ranlib"
export "$CARGO_LINKER=$compiler"
if test "${LANTERN_ANDROID_OFFLINE:-0}" = 1; then
  export CARGO_NET_OFFLINE=true
fi

echo "Building ${LABEL} for ${ANDROID_ABI}..."
"${CARGO}" rustc --locked "$@" --lib --target "${TARGET_TRIPLE}" --crate-type cdylib \
  --message-format=json-render-diagnostics -- \
  -C link-arg=-Wl,-z,max-page-size=16384,-z,common-page-size=16384 > "${WORK_DIR}/cargo.jsonl"
# The direct build emits a paths override for the lowered RustV bindings.
# Resolve the Java project with the same package IDs Cargo just built.
set --
if test "${RUSTV_SDL_BINDINGS:-0}" = 1; then
  set -- --config "$RUSTV_SDL_DIRECT_DIR/rustv-bindings.toml"
fi
cargo "$@" metadata --locked --filter-platform "${TARGET_TRIPLE}" --format-version 1 > "${WORK_DIR}/metadata.json"
python3 "${SCRIPT_DIR}/stage.py" stage "${WORK_DIR}" "${LIBRARY_NAME}"

set -- --no-daemon --console=plain
if test "${LANTERN_ANDROID_OFFLINE:-0}" = 1; then
  set -- "$@" --offline
fi
echo "Packaging debug-signed internal-prealpha APK..."
"${WORK_DIR}/android/gradlew" "$@" -p "${WORK_DIR}/android" \
    -PLANTERN_APPLICATION_ID="${APPLICATION_ID}" \
    -PLANTERN_LABEL="${LABEL}" \
    -PLANTERN_VERSION="${VERSION}" \
    -PLANTERN_VERSION_CODE="${VERSION_CODE}" \
    -PLANTERN_ORIENTATION="${ORIENTATION}" \
    assembleDebug

PACKAGED_APK="${WORK_DIR}/android/app/build/outputs/apk/debug/app-debug.apk"
test -s "${PACKAGED_APK}" || {
  echo "Gradle did not produce an APK" >&2
  exit 1
}

python3 "${SCRIPT_DIR}/stage.py" verify "${WORK_DIR}" "${PACKAGED_APK}" "${BUILD_TOOLS}/dexdump"
"${BUILD_TOOLS}/apksigner" verify --verbose --print-certs "${PACKAGED_APK}" >/dev/null
"${BUILD_TOOLS}/aapt" dump badging "${PACKAGED_APK}" | grep -Fq "package: name='${APPLICATION_ID}'"
mkdir -p "$(dirname "${OUTPUT_APK}")"
cp "${PACKAGED_APK}" "${OUTPUT_APK}"
sha256sum "${OUTPUT_APK}"
echo "APK verification passed: ${OUTPUT_APK}"
