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
test "$(wc -l < frames.txt)" -eq 5376
"$build" --test rustv_chimes
target/rustv/rustv_chimes-tests --test-threads=1
"$build" --test rustv_relief
target/rustv/rustv_relief-tests --test-threads=1
"$build" rustv_relief
target/rustv/rustv_relief --png "first island.png"
test -s "first island.png"
cp "$root/docs/relief.png" island.png

# Compile the exact example from the guide and compare the decoded image.
# PNG encoders can choose different compression for the same pixels.
awk '
    /^## Draw a route marker$/ { marker=1; next }
    marker && /^```rust$/ { code=1; next }
    code && /^```$/ { exit }
    code { print }
' "$root/docs/rustv.md" > route.rv
grep -q 'frame.write_png' route.rv
cp "$root/docs/route.png" expected.png
cat >> route.rv <<'SCENE'

#[test]
fn matches_the_guide() {
    use lantern_engine::TextureAsset;
    main().unwrap();
    let expected = TextureAsset::load_png("expected.png").unwrap();
    let actual = TextureAsset::load_png("route.png").unwrap();
    assert_eq!((actual.width, actual.height), (720, 360));
    assert_eq!((expected.width, expected.height), (actual.width, actual.height));
    assert!(actual.pixels == expected.pixels, "route colors changed");
    assert!(actual.alpha == expected.alpha, "route transparency changed");
}

#[test]
fn island_matches_the_guide() {
    use lantern_engine::TextureAsset;
    let expected = TextureAsset::load_png("island.png").unwrap();
    let actual = TextureAsset::load_png("first island.png").unwrap();
    assert_eq!((actual.width, actual.height), (800, 450));
    assert_eq!((expected.width, expected.height), (actual.width, actual.height));
    assert!(actual.pixels == expected.pixels, "island colors changed");
    assert!(actual.alpha == expected.alpha, "island transparency changed");
}
SCENE
"$build" --test route.rv
target/rustv/route-tests --test-threads=1

# Build the two exact sources in the guide, then split the portable
# function across files while keeping the native scene unchanged.
awk '
    /^### Share portable logic with a native scene$/ { section=1; next }
    section && /^```rustv$/ { part++; code=1; next }
    code && /^```$/ { code=0; if (part==2) exit }
    code { print > (part==1 ? "glow.rv" : "beacon.rv") }
' "$root/docs/rustv.md"
printf '0 40\n5 140\n10 240\n15 140\n20 40\n' > expected.txt
"$build" --logic glow.rv beacon.rv
target/rustv/beacon > actual.txt
cmp expected.txt actual.txt
"$build" --test --logic glow.rv beacon.rv
target/rustv/beacon-tests
mkdir "signal rules" "beacon study"
cp beacon.rv "beacon study/main.rv"
sed 's/tick % 20/cycle(tick)/' glow.rv > "signal rules/lamp.rv"
echo 'fn cycle(int tick) -> int { return tick % 20; }' > "signal rules/phase clock.rv"
"$build" --logic "signal rules" "beacon study" -o "bin/beacon"
bin/beacon > actual.txt
cmp expected.txt actual.txt
"$build" --logic "signal rules" --test "beacon study" -o "bin/beacon tests"
"bin/beacon tests" --list | grep -F 'repeats: test'
"bin/beacon tests"
echo 'fn cycle(int tick) -> int { return lost_tick(tick); }' > "signal rules/phase clock.rv"
if "$build" --logic "signal rules" "beacon study" -o bin/beacon >broken.log 2>&1; then exit 1; fi
grep -q lost_tick broken.log
bin/beacon > actual.txt
cmp expected.txt actual.txt
mkdir "empty rules"
for missing in "missing.rv" "empty rules" expected.txt; do
    if "$build" --logic "$missing" beacon.rv -o bin/beacon >broken.log 2>&1; then exit 1; fi
    grep -q 'portable' broken.log
done
if "$build" --logic glow.rv --logic glow.rv beacon.rv >broken.log 2>&1; then exit 1; fi
grep -q usage broken.log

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

# The directory form keeps local modules, their tests and assets together.
mkdir -p "color study/palette"
cat > "color study/main.rv" <<'SCENE'
use rust native;
mod palette;

fn main() -> result<(), String> {
    let ink = palette::swatch();
    println!("{} {}", palette::label().trim(), ink.g());
    ok(())
}
SCENE
cat > "color study/palette.rv" <<'SCENE'
use rust native;
mod paper;
pub use self::paper::swatch;
pub fn label() -> &'static str {
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/name.txt"))
}
SCENE
cat > "color study/palette/paper.rv" <<'SCENE'
use rust native;
use lantern_engine::Color;
pub fn swatch() -> Color {
    Color::rgb(19, 41, 83)
}

#[test]
fn reads_blue() {
    assert_eq!(swatch().b(), 83);
}
SCENE
echo Midnight > "color study/name.txt"
(
    cd "color study"
    "$build" .
    test "$("target/rustv/color study")" = "Midnight 41"
)
"$build" --test "color study/" -o "bin/palette tests"
"bin/palette tests" --list | grep -F 'palette::paper::reads_blue: test'
"bin/palette tests"
chmod +x "color study/palette.rv"
if "$build" "color study" -o "color study/palette.rv" 2>dup.log; then exit 1; fi
grep -q 'Expected a program output path' dup.log
printf '\nfn broken() { missing_pigment(); }\n' >> "color study/palette/paper.rv"
if "$build" "color study" -o "bin/palette tests" >broken.log 2>&1; then exit 1; fi
grep -q missing_pigment broken.log
"bin/palette tests"

# Keep a successful build intact on compiler failure.
printf 'use rust native;\nfn main() { missing_function(); }\n' > broken.rv
if "$build" broken.rv -o "bin/my sample" >broken.log 2>&1; then exit 1; fi
grep -q missing_function broken.log
test "$("bin/my sample")" = "19 41 83"
if "$build" "simple scene.rv" -o "simple scene.rv" >dup.log 2>&1; then exit 1; fi
grep -q 'Expected a program output path' dup.log
test -z "$(find . -type d -name '.lantern.*' -print)"
echo "SDK scene files and trees, portable logic, tests, custom file names and failure cleanup passed"
