#!/usr/bin/env python3
"""Stage the exact Cargo artifacts that the Android app was built against."""

from collections import Counter
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
from zipfile import ZipFile


ABI = "arm64-v8a"
TOOLS = Path(__file__).resolve().parent
RUSTV_OBJECTS = ("sdl", "native", "software", "math", "android_args", "android_runtime")


def unique(items, label):
    matches = set(items)
    if len(matches) != 1:
        raise SystemExit(f"Expected one {label} from this Cargo build, found {len(matches)}")
    return matches.pop()


def build_inputs(metadata, messages, name):
    packages = {p["id"]: p for p in metadata["packages"]}
    root = metadata["resolve"]["root"]
    built = {m["package_id"] for m in messages if m["reason"] == "compiler-artifact"}

    def package(label):
        return packages[unique((i for i in built if packages[i]["name"] == label), label)]

    app = unique((Path(path) for m in messages if m["reason"] == "compiler-artifact"
                  and m["package_id"] == root and m["target"]["name"] == name
                  for path in m["filenames"] if Path(path).name == f"lib{name}.so"),
                 "application cdylib")
    binding = package("sdl3-sys")
    out = unique((Path(m["out_dir"]) for m in messages if m["reason"] == "build-script-executed"
                  and m["package_id"] == binding["id"]), "sdl3-sys output directory")
    source = package("sdl3-src")
    if binding["version"].split("+SDL-")[-1] != source["version"]:
        raise SystemExit("The sdl3-sys headers and sdl3-src Android project disagree")
    project = Path(source["manifest_path"]).parent / "SDL/android-project"
    verifier = None
    if any(packages[i]["name"] == "rustls-platform-verifier-android" for i in built):
        support = package("rustls-platform-verifier-android")
        repo = Path(support["manifest_path"]).parent / "maven/rustls/rustls-platform-verifier"
        version = support["version"]
        verifier = repo / version / f"rustls-platform-verifier-{version}.aar"
    return app, out, project, verifier


def ndk_tool(name, *args):
    directory = Path(os.environ["ANDROID_NDK_HOME"]) / "toolchains/llvm/prebuilt/linux-x86_64/bin"
    return subprocess.check_output([directory / f"llvm-{name}", *args], text=True)


def verify_runtime(out, port):
    cache = out / "build/CMakeCache.txt"
    toolchains = [line.split("=", 1)[1] for line in cache.read_text().splitlines()
                  if line.startswith("CMAKE_TOOLCHAIN_FILE:")]
    toolchain = Path(unique(toolchains, "CMake toolchain")).resolve()
    if port:
        expected = Path(port) / "port/cmake/android.toolchain.cmake"
        archive = out / "build/libSDL3.a"
        members = Counter(ndk_tool("ar", "t", archive).splitlines())
        if members != Counter(f"rustv_{name}.o" for name in RUSTV_OBJECTS):
            raise SystemExit("Expected all six Android RustV-SDL objects and no C/C++ fallback")
    else:
        expected = TOOLS / "android.toolchain.cmake"
    if toolchain != expected.resolve():
        raise SystemExit(f"Stale SDL toolchain {toolchain}. Use a fresh target directory.")
    installed = out / "lib/libSDL3.so"
    if installed.read_bytes() != (out / "build/libSDL3.so").read_bytes():
        raise SystemExit("sdl3-sys installed a different SDL library from the one just built")
    return installed


def verify_elf(binary, entry):
    header = ndk_tool("readelf", "--file-header", binary)
    if not re.search(r"Machine:\s+AArch64\b", header):
        raise SystemExit(f"Expected an AArch64 library at {binary}")
    segments = ndk_tool("readelf", "--program-headers", "--wide", binary)
    loads = [line.split() for line in segments.splitlines() if line.lstrip().startswith("LOAD ")]
    if not loads or any(int(row[-1], 0) < 16384 or
                        (int(row[1], 0) - int(row[2], 0)) % 16384 for row in loads):
        raise SystemExit(f"Expected 16 KiB aligned LOAD segments in {binary}. "
                         "Rebuild with NDK 27 or newer and a clean target directory.")
    symbols = ndk_tool("readelf", "--dyn-syms", "--wide", binary).splitlines()
    if not any(len(row) >= 8 and row[3] == "FUNC" and row[4] == "GLOBAL"
               and row[6] != "UND" and row[7].split("@")[0] == entry
               for row in map(str.split, symbols)):
        raise SystemExit(f"Missing exported {entry} in {binary}")
    linked = ndk_tool("readelf", "--dynamic", binary)
    if entry == "SDL_main" and not re.search(r"NEEDED.*\[libSDL3\.so\]", linked):
        raise SystemExit("The application must link the shared Android SDL3 library")
    if "[libc++_shared.so]" in linked:
        raise SystemExit("This app requires an additional libc++_shared.so")


def stage(work, library_name):
    metadata = json.loads((work / "metadata.json").read_text())
    messages = [json.loads(line) for line in (work / "cargo.jsonl").read_text().splitlines()]
    app, out, project, verifier = build_inputs(metadata, messages, library_name)
    sdl = verify_runtime(out, os.getenv("RUSTV_SDL_DIR"))
    verify_elf(app, "SDL_main")
    verify_elf(sdl, "JNI_OnLoad")

    project = Path(os.getenv("LANTERN_SDL_ANDROID_PROJECT") or project)
    if not (project / "gradlew").is_file():
        raise SystemExit(f"Missing SDL Android project at {project}")
    dest = work / "android"
    shutil.copytree(project, dest, ignore=shutil.ignore_patterns(
        ".gradle", "build", "*.so", "local.properties"))
    shutil.copyfile(TOOLS / "app-build.gradle", dest / "app/build.gradle")
    shutil.copyfile(TOOLS / "AndroidManifest.xml", dest / "app/src/main/AndroidManifest.xml")
    libs = dest / "app/libs"
    (libs / ABI).mkdir(parents=True, exist_ok=True)
    for source, filename in ((app, "libmain.so"), (sdl, "libSDL3.so")):
        target = libs / ABI / filename
        ndk_tool("strip", "--strip-unneeded", "-o", target, source)
        print(f"{filename}  {sha256(target.read_bytes()).hexdigest()}")
    if verifier:
        shutil.copyfile(verifier, libs / "rustls-platform-verifier.aar")


def verify_classes(apk, dexdump, verifier):
    # Strings can mention a type which is referenced but not defined. Check
    # class definitions in every DEX file, including secondary DEX files.
    listing = subprocess.check_output([dexdump, apk], text=True, errors="replace")
    classes = set(re.findall(r"^\s*Class descriptor\s*:\s*'([^']+)'", listing, re.MULTILINE))
    required = {"Lorg/libsdl/app/SDLActivity;", "Lorg/libsdl/app/SDL;"}
    if verifier:
        required.update(("Lorg/rustls/platformverifier/CertificateVerifier;",
                         "Lkotlin/jvm/internal/Intrinsics;"))
    missing = required - classes
    if missing:
        raise SystemExit("Missing Android classes: " + ", ".join(sorted(missing)))


def verify(work, apk, dexdump):
    libs = work / "android/app/libs"
    with ZipFile(apk) as archive:
        for filename in ("libmain.so", "libSDL3.so"):
            name = f"lib/{ABI}/{filename}"
            if (archive.namelist().count(name) != 1 or
                    archive.read(name) != (libs / ABI / filename).read_bytes()):
                raise SystemExit(f"Packaged {filename} differs from the verified Cargo build")
    verify_classes(apk, dexdump, (libs / "rustls-platform-verifier.aar").is_file())


if __name__ == "__main__":
    action, directory, value, *tools = sys.argv[1:]
    if action == "stage" and not tools:
        stage(Path(directory), value)
    elif action == "verify" and len(tools) == 1:
        verify(Path(directory), Path(value), Path(tools[0]))
    else:
        raise SystemExit("Choose stage or verify")
