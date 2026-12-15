#!/bin/sh
# Build a native RustV scene with a Lantern-enabled Linux SDK.
set -eu

usage() {
    echo "usage: scripts/rustv-example.sh [--test] [--logic PATH] NAME|FILE.rv|DIRECTORY [-o PROGRAM]"
    echo "A native scene directory must contain main.rv."
    echo "Pass a portable .rv file or a separate folder of .rv files to --logic."
    echo "Examples: rustv_ink, rustv_chimes, rustv_frames, rustv_lookout, rustv_relief"
    echo "Set RUSTV_SDK to the installed SDK directory or RUSTV_COMPILER to rustv1."
}

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
tests=
suffix=
logic=
while test "$#" -gt 0; do
    case "$1" in
        --help|-h) usage; exit 0 ;;
        --test)
            if test -n "$tests"; then usage >&2; exit 2; fi
            tests=--test
            suffix=-tests
            shift ;;
        --logic)
            if test -n "$logic" || test -z "${2:-}"; then usage >&2; exit 2; fi
            if ! test -d "$2" && ! test -f "$2"; then
                echo "No portable RustV source at $2" >&2
                exit 2
            fi
            logic=$(realpath -- "$2")
            shift 2 ;;
        *) break ;;
    esac
done
modules=
if test -d "${1:-}" && test -f "$1/main.rv"; then
    modules=$(realpath -- "$1")
    scene=$modules/main.rv
    name=$(basename -- "$modules")
else
    case "${1:-}" in
        *.rv) scene=$1 ;;
        ''|*[!A-Za-z0-9_]*) usage >&2; exit 2 ;;
        *) scene="$root/src/native/examples/$1.rv" ;;
    esac
    name=$(basename -- "$scene" .rv)
fi
if ! test -f "$scene"; then
    echo "No scene at $scene" >&2
    exit 1
fi
case "$#" in
    1) output="target/rustv/$name$suffix" ;;
    3)
        if test "$2" != -o || test -z "$3"; then usage >&2; exit 2; fi
        output=$3 ;;
    *) usage >&2; exit 2 ;;
esac
if test -L "$output" || test -e "$output"; then
    target=$(realpath -- "$output")
    case "$target" in
        *.rv) echo "Expected a program output path at $output" >&2; exit 2 ;;
    esac
    if test -L "$output" || ! test -f "$output" || ! test -x "$output" ||
            test "$target" = "$(realpath -- "$scene")" || test "$target" = "$(realpath -- "$0")"; then
        echo "Expected a program output path at $output" >&2
        exit 2
    fi
fi

# The SDK provides one main function. Portable files contribute helpers
# to the same rustv module, in addition to the startup function.
set -- "$root/scripts/sdk/start.rv"
if test -n "$logic"; then
    if test -d "$logic"; then
        set -- "$@" "$logic"/*.rv
    else
        set -- "$@" "$logic"
    fi
    for source do
        case "$source" in
            *.rv) if test -f "$source"; then continue; fi ;;
        esac
        echo "Expected a portable .rv file or a folder of .rv files at $logic" >&2
        exit 2
    done
fi
if test -n "$tests"; then set -- "$tests" "$@"; fi

driver=${RUSTV_COMPILER:-rustv1}
if test -n "${RUSTV_SDK:-}"; then driver=$RUSTV_SDK/rustv1; fi
engine=$("$driver" --lantern)
case "$engine" in
    "LanternEngine "*) ;;
    *) echo "Found $engine. Set RUSTV_SDK to a LanternEngine SDK." >&2; exit 1 ;;
esac

dir=$(dirname -- "$output")
mkdir -p -- "$dir"
dir=$(CDPATH='' cd -- "$dir" && pwd)
work=$(mktemp -d -- "$dir/.lantern.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
trap 'exit 1' HUP INT TERM
export CARGO_MANIFEST_DIR="${modules:-$root}"
if test -n "$modules"; then
    "$driver" project emit "$modules" -o "$work/scene" --modules-only
else
    mkdir "$work/scene"
    "$driver" project lower "$(realpath -- "$scene")" > "$work/scene/main.rs"
fi
# Put the small entry point next to the private main function. The scene
# stays a normal module so nested files and module docs work as usual.
printf '\n' >> "$work/scene/main.rs"
"$driver" project lower "$root/scripts/sdk/entry.rv" >> "$work/scene/main.rs"
"$driver" project lower "$root/scripts/sdk/host.rv" > "$work/host.rs"
"$driver" build -O --lantern-host "$work/host.rs" "$@" -o "$work/program"
mv -fT -- "$work/program" "$output"
printf 'Built %s with %s\n' "$output" "$engine"
