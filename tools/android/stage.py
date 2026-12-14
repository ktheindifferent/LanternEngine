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
from typing import NamedTuple
from zipfile import ZipFile


class AndroidTarget(NamedTuple):
    triple: str
    direct_target: str
    machine: str


TARGETS = {
    "arm64-v8a": AndroidTarget("aarch64-linux-android", "android", "AArch64"),
    "x86_64": AndroidTarget("x86_64-linux-android", "android-x86_64",
                            "Advanced Micro Devices X86-64"),
}
ABI = os.getenv("LANTERN_ANDROID_ABI") or "arm64-v8a"
if ABI not in TARGETS:
    raise SystemExit("LANTERN_ANDROID_ABI must be arm64-v8a or x86_64")

TOOLS = Path(__file__).resolve().parent
RUSTV_OBJECTS = ("sdl", "native", "software", "math", "android_args", "android_runtime")


def unique(items, label):
    matches = set(items)
    if len(matches) != 1:
        raise SystemExit(f"Expected one {label} from this Cargo build, found {len(matches)}")
    return matches.pop()


def build_inputs(metadata, messages, name, direct=None, rustv_bindings=False):
    packages = {p["id"]: p for p in metadata["packages"]}
    root = metadata["resolve"]["root"]
    built = {m["package_id"] for m in messages if m["reason"] == "compiler-artifact"}

    if built - packages.keys():
        raise SystemExit("Cargo metadata does not describe the built packages. Check the SDL overrides.")

    def package(label):
        return packages[unique((i for i in built if packages[i]["name"] == label), label)]

    app = unique((Path(path) for m in messages if m["reason"] == "compiler-artifact"
                  and m["package_id"] == root and m["target"]["name"] == name
                  for path in m["filenames"] if Path(path).name == f"lib{name}.so"),
                 "application cdylib")
    binding = package("sdl3-sys")
    if rustv_bindings:
        if direct is None:
            raise SystemExit("RustV SDL bindings require the direct library")
        expected = (Path(direct) / "rustv/sdl3-sys/Cargo.toml").resolve()
        if Path(binding["manifest_path"]).resolve() != expected:
            raise SystemExit("Cargo did not select the requested RustV SDL bindings")
    outputs = {Path(m["out_dir"]) for m in messages if m["reason"] == "build-script-executed"
               and m["package_id"] == binding["id"]}
    if direct is None:
        out = unique(outputs, "sdl3-sys output directory")
        source = package("sdl3-src")
    else:
        if outputs:
            raise SystemExit("Direct SDL was requested but the sdl3-sys build script ran")
        out = Path(direct)
        # A Cargo links override skips the binding's build dependencies. Find
        # the Java template on its exact edge in the resolved lockfile graph.
        source_id = unique((dep["pkg"] for node in metadata["resolve"]["nodes"]
                            if node["id"] == binding["id"] for dep in node["deps"]
                            if packages[dep["pkg"]]["name"] == "sdl3-src"), "sdl3-src")
        source = packages[source_id]
    if binding["version"].split("+SDL-")[-1] != source["version"]:
        raise SystemExit("The sdl3-sys headers and sdl3-src Android project disagree")
    project = Path(source["manifest_path"]).parent / "SDL/android-project"
    verifier = None
    if any(packages[i]["name"] == "rustls-platform-verifier-android" for i in built):
        support = package("rustls-platform-verifier-android")
        repo = Path(support["manifest_path"]).parent / "maven/rustls/rustls-platform-verifier"
        version = support["version"]
        verifier = repo / version / f"rustls-platform-verifier-{version}.aar"
    return app, out, project, verifier, source["version"]


def ndk_tool(name, *args):
    directory = Path(os.environ["ANDROID_NDK_HOME"]) / "toolchains/llvm/prebuilt/linux-x86_64/bin"
    return subprocess.check_output([directory / f"llvm-{name}", *args], text=True)


def verify_objects(archive):
    members = Counter(ndk_tool("ar", "t", archive).splitlines())
    if members != Counter(f"rustv_{name}.o" for name in RUSTV_OBJECTS):
        raise SystemExit("Expected all six Android RustV-SDL objects and no C/C++ fallback")


def verify_direct_runtime(out, port, version):
    # CMake records the source tree and target. Its Cargo configuration
    # fingerprints the exact shared library selected by the binding.
    cache = (out / "CMakeCache.txt").read_text().splitlines()
    expected = (Path(port) / "port/cmake").resolve()
    homes = [Path(row.partition("=")[2]).resolve() for row in cache
             if row.startswith("CMAKE_HOME_DIRECTORY:")]
    if homes != [expected] or f"RUSTV_SDL_TARGET:STRING={TARGETS[ABI].direct_target}" not in cache:
        raise SystemExit("Stale RustV-SDL source directory or target")
    if f"CMAKE_PROJECT_VERSION:STATIC={version}" not in cache:
        raise SystemExit("Direct SDL version differs from the locked Java project")
    verify_objects(out / "libSDL3.a")
    library = out / "libSDL3.so"
    digest = sha256(library.read_bytes()).hexdigest()
    config = (out / "rustv-sdl.toml").read_text().splitlines()
    search = json.dumps(f"native={out.resolve()}", ensure_ascii=False)
    if (f"[target.{TARGETS[ABI].triple}.SDL3]" not in config or
            f"rustc-link-search = [{search}]" not in config or
            'rustc-link-lib = ["dylib=SDL3"]' not in config or
            f'rustc-env = {{ RUSTV_SDL_LIBRARY_SHA256 = "{digest}" }}' not in config):
        raise SystemExit("Direct SDL library does not match its Cargo configuration")
    return library


def verify_runtime(out, port):
    cache = (out / "build/CMakeCache.txt").read_text().splitlines()
    abis = [line.split("=", 1)[1] for line in cache if line.startswith("ANDROID_ABI:") and "=" in line]
    if abis != [ABI]:
        raise SystemExit(f"Stale SDL build. Expected exactly one Android ABI of {ABI}.")
    toolchains = [line.split("=", 1)[1] for line in cache if line.startswith("CMAKE_TOOLCHAIN_FILE:")]
    toolchain = Path(unique(toolchains, "CMake toolchain")).resolve()
    if port:
        expected = Path(port) / "port/cmake/android.toolchain.cmake"
        verify_objects(out / "build/libSDL3.a")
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
    if not re.search(rf"^\s*Machine:\s+{re.escape(TARGETS[ABI].machine)}\s*$", header, re.M):
        raise SystemExit(f"Expected a {ABI} library at {binary}")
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


def guard_activity_exit(code):
    """Connect the SDL 3.4.14 template to the Android activity handoff."""
    def once(source, old, new):
        if source.count(old) != 1:
            raise ValueError("Check SDLActivity's lifecycle against SDL 3.4.14")
        return source.replace(old, new)

    code = once(code, "super.onCreate(savedInstanceState);", """super.onCreate(savedInstanceState);
        if (ActivityHandoff.defer(this)) {
            waitingForWorker = true;
            return;
        }""")
    code = once(code, "super.onWindowFocusChanged(hasFocus);",
                "super.onWindowFocusChanged(hasFocus);\n        if (waitingForWorker) return;")
    code = once(code, "protected void onDestroy() {", """protected void onDestroy() {
        if (waitingForWorker) {
            ActivityHandoff.discard(this);
            super.onDestroy();
            return;
        }""")
    code = once(code, "protected static Thread mSDLThread;",
                "private boolean waitingForWorker;\n    protected static Thread mSDLThread;")
    start = code.index("        if (SDLActivity.mSDLThread != null) {", code.index("protected void onDestroy()"))
    end = code.index("        SDLActivity.nativeQuit();", start) + len("        SDLActivity.nativeQuit();")
    if "SDLActivity.mSDLThread.join(1000);" not in code[start:end]:
        raise ValueError("Check the SDLActivity shutdown timeout against SDL 3.4.14")
    code = code[:start] + "        ActivityHandoff.shutdown();" + code[end:]
    code = once(code, "class SDLMain implements Runnable {", """class SDLMain implements Runnable {
    private final SDLActivity owner = SDLActivity.mSingleton;""")
    start = code.index("        SDLActivity.nativeInitMainThread();", code.index("class SDLMain implements"))
    marker = "}  // else: Activity is already being destroyed"
    end = code.index(marker, start) + len(marker)
    if "SDLActivity.mSingleton.finish();" not in code[start:end]:
        raise ValueError("Unexpected SDLActivity completion handler")
    return code[:start] + """        SDLActivity.nativeInitMainThread();
        try {
            if (ActivityHandoff.shouldRun()) owner.main();
        } finally {
            SDLActivity.nativeCleanupMainThread();
            ActivityHandoff.completed(owner);
        }""" + code[end:]


def stage_project(project, dest, version):
    custom = os.getenv("LANTERN_SDL_ANDROID_PROJECT")
    project = Path(custom or project)
    if not (project / "gradlew").is_file():
        raise SystemExit(f"Missing SDL Android project at {project}")
    shutil.copytree(project, dest, ignore=shutil.ignore_patterns(
        ".gradle", "build", "*.so", "local.properties"))
    if not custom and version == "3.4.14":
        activity = dest / "app/src/main/java/org/libsdl/app/SDLActivity.java"
        code = guard_activity_exit(activity.read_text(encoding="utf-8"))
        # A registry template may have been installed read-only.
        activity.unlink()
        activity.write_text(code, encoding="utf-8")
        shutil.copyfile(TOOLS / "ActivityHandoff.java", activity.with_name("ActivityHandoff.java"))


def stage(work, library_name):
    metadata = json.loads((work / "metadata.json").read_text())
    messages = [json.loads(line) for line in (work / "cargo.jsonl").read_text().splitlines()]
    port = os.getenv("RUSTV_SDL_DIR")
    direct = os.environ["RUSTV_SDL_DIRECT_DIR"] if port and os.getenv("RUSTV_SDL_DIRECT") == "1" else None
    app, out, project, verifier, version = build_inputs(
        metadata, messages, library_name, direct, os.getenv("RUSTV_SDL_BINDINGS") == "1")
    sdl = verify_direct_runtime(out, port, version) if direct else verify_runtime(out, port)
    verify_elf(app, "SDL_main")
    verify_elf(sdl, "JNI_OnLoad")

    dest = work / "android"
    stage_project(project, dest, version)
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
        native = {name for name in archive.namelist() if name.startswith("lib/") and name.endswith(".so")}
        extra = native - {f"lib/{ABI}/libmain.so", f"lib/{ABI}/libSDL3.so"}
        if extra:
            raise SystemExit(f"Unexpected native libraries in APK: {sorted(extra)}")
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
