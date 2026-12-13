#!/bin/sh
# Compare the same game-facing API calls across both backends.
set -eu
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'rm -r -- "$tmp"' EXIT
cargo run --locked --example rustv_trace -- rust > "$tmp/rust"
cargo run --locked --features rustv --example rustv_trace -- rustv > "$tmp/rustv"
test -s "$tmp/rust"
cmp "$tmp/rust" "$tmp/rustv"
echo "Lantern matched $(wc -l < "$tmp/rust") records across 4,096 scenes."
