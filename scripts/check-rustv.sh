#!/bin/sh
# Compare the same game-facing API calls across both backends.
set -eu
cd "$(dirname "$0")/.."
scripts/rustv-api.sh --check
tmp=$(mktemp -d)
trap 'rm -r -- "$tmp"' EXIT
cargo run --locked --no-default-features --example rustv_trace -- rust > "$tmp/rust"
cargo run --locked --example rustv_trace -- rustv > "$tmp/rustv"
test -s "$tmp/rust"
cmp "$tmp/rust" "$tmp/rustv"
echo "Lantern matched $(wc -l < "$tmp/rust") records across 4,096 scenes."

cargo run --locked --no-default-features --example rustv_frames > "$tmp/frames"
cargo run --locked --example rustv_frames > "$tmp/frames-rustv"
test "$(wc -l < "$tmp/frames")" -eq 2816
cmp "$tmp/frames" "$tmp/frames-rustv"
echo "Lantern matched 2,816 framebuffer captures across 256 scenes."
