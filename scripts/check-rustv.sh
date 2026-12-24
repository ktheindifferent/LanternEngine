#!/bin/sh
# Compare the same game-facing API calls across both backends.
set -eu
cd "$(dirname "$0")/.."
scripts/rustv-api.sh --check
tmp=$(mktemp -d)
trap 'rm -r -- "$tmp"' EXIT
# Match the file selection in RustV tools/build_lantern.py. A manifest
# that relies on Cargo finding files in examples/ breaks SDK installation.
mkdir -p "$tmp/sdk/.cargo" "$tmp/sdk/build-support"
cp Cargo.toml Cargo.lock build.rs "$tmp/sdk/"
cp .cargo/config.toml "$tmp/sdk/.cargo/"
cp build-support/linux-sdl.cmake "$tmp/sdk/build-support/"
cp -R src assets "$tmp/sdk/"
# Cargo metadata can silently omit a missing target. Exercise the same
# library build as the SDK and reuse this checkout's dependency cache.
cargo check --locked --offline --lib --features gltf-import --manifest-path "$tmp/sdk/Cargo.toml" \
    --target-dir "${CARGO_TARGET_DIR:-target}"
cargo run --locked --no-default-features --example rustv_trace -- rust > "$tmp/rust"
cargo run --locked --example rustv_trace -- rustv > "$tmp/rustv"
test -s "$tmp/rust"
cmp "$tmp/rust" "$tmp/rustv"
echo "Lantern matched $(wc -l < "$tmp/rust") records across 4,096 scenes."

cargo run --locked --no-default-features --example rustv_frames > "$tmp/frames"
cargo run --locked --example rustv_frames > "$tmp/frames-rustv"
test "$(wc -l < "$tmp/frames")" -eq 5376
cmp "$tmp/frames" "$tmp/frames-rustv"
echo "Lantern matched 5,376 framebuffer captures across 256 scenes."
