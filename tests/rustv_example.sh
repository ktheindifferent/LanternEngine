#!/bin/sh
# Run from any folder with RUSTV_SDK set to a Lantern-enabled SDK.
set -eu
root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
build="$root/scripts/rustv-example.sh"
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
trap 'exit 1' HUP INT TERM
mkdir "$tmp/test project"
cd "$tmp/test project"

# Compile the program and tests via the SDK. No window or audio device.
"$build" rustv_frames
target/rustv/rustv_frames > frames.txt
test "$(wc -l < frames.txt)" -eq 2816
"$build" --test rustv_chimes
target/rustv/rustv_chimes-tests --test-threads=1

# Single-file scenes can return unit or any displayable error.
cat > "simple scene.rv" <<'SCENE'
use rust native;
use lantern_engine::Color;
fn main() {
    let ink = Color::rgb(19, 41, 83);
    println!("{} {} {}", ink.r(), ink.g(), ink.b());
}
SCENE
"$build" "simple scene.rv" -o "bin/my sample"
test "$("bin/my sample")" = "19 41 83"

# Keep a successful build intact on compiler failure.
printf 'use rust native;\nfn main() { missing_function(); }\n' > broken.rv
if "$build" broken.rv -o "bin/my sample" >broken.log 2>&1; then exit 1; fi
grep -q missing_function broken.log
test "$("bin/my sample")" = "19 41 83"
if "$build" "simple scene.rv" -o "simple scene.rv" >dup.log 2>&1; then exit 1; fi
grep -q 'Expected a program output path' dup.log
test -z "$(find . -type d -name '.lantern.*' -print)"
echo "SDK scene builds, tests, custom file names and failure cleanup passed"
