#!/usr/bin/env bash
set -euo pipefail

capture_path="${1:-target/qa/lantern_sdl3_demo.ppm}"
mkdir -p "$(dirname "$capture_path")"

LANTERN_CAPTURE_FRAME="$capture_path" cargo run --example sdl3_demo

python3 - "$capture_path" <<'PY'
import sys
from pathlib import Path

path = Path(sys.argv[1])
data = path.read_bytes()
header_end = data.find(b"255\n") + 4
if header_end < 4:
    raise SystemExit(f"{path} is not a raw PPM image")

pixels = data[header_end:]
triples = [pixels[i : i + 3] for i in range(0, len(pixels), 3)]
nonblack = sum(1 for pixel in triples if pixel != b"\x00\x00\x00")
unique = len(set(triples))

if not triples or nonblack == 0 or unique < 8:
    raise SystemExit(
        f"{path} did not capture a meaningful frame: pixels={len(triples)} "
        f"nonblack={nonblack} unique={unique}"
    )

print(f"{path}: pixels={len(triples)} nonblack={nonblack} unique={unique}")
PY
