"""Host checks for the Android packager. No emulator, SDK or app is required."""

from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory
import shutil
import subprocess
import unittest
from unittest.mock import patch
from zipfile import ZipFile

import stage


class AndroidBuild(unittest.TestCase):
    def setUp(self):
        default = patch.object(stage, "ABI", "arm64-v8a")
        default.start()
        self.addCleanup(default.stop)
        temporary = TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.application = self.root / "libdemo.so"
        self.out = self.root / "chosen"
        (self.out / "build").mkdir(parents=True)
        (self.out / "lib").mkdir()
        (self.out / "build/libSDL3.so").write_bytes(b"active")
        (self.out / "lib/libSDL3.so").write_bytes(b"active")
        (self.root / "stale").mkdir()
        (self.root / "stale/libSDL3.so").write_bytes(b"stale")
        self.port = self.root / "local port"
        toolchain = self.port / "port/cmake/android.toolchain.cmake"
        (self.out / "build/CMakeCache.txt").write_text(
            f"CMAKE_TOOLCHAIN_FILE:FILEPATH={toolchain}\nANDROID_ABI:UNINITIALIZED=arm64-v8a\n")
        self.metadata = {"packages": [], "resolve": {"root": "demo"}}
        self.messages = []
        for name, version in [("demo", "1"), ("sdl3-sys", "0.6.8+SDL-3.4.14"),
                              ("sdl3-src", "3.4.14"), ("rustls-platform-verifier-android", "0.1.1")]:
            self.metadata["packages"].append({
                "name": name, "id": name, "version": version,
                "manifest_path": str(self.root / name / "Cargo.toml"),
            })
            self.messages.append({
                "reason": "compiler-artifact", "package_id": name, "target": {"name": name},
                "filenames": [str(self.application)] if name == "demo" else [],
            })
        self.messages.append({"reason": "build-script-executed", "package_id": "sdl3-sys",
                              "out_dir": str(self.out)})

    @patch.dict("os.environ", {"LANTERN_SDL_ANDROID_PROJECT": ""})
    def test_activity_exit_targets_the_original_owner_on_the_ui_thread(self):
        project = self.root / "template"
        rel = Path("app/src/main/java/org/libsdl/app/SDLActivity.java")
        (project / rel).parent.mkdir(parents=True)
        (project / "gradlew").touch()
        source = """class SDLActivity {
    protected static Thread mSDLThread;
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
    }
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
    }
    protected void onDestroy() {
        if (SDLActivity.mSDLThread != null) {
            SDLActivity.mSDLThread.join(1000);
        }
        SDLActivity.nativeQuit();
        super.onDestroy();
    }
}
class SDLMain implements Runnable {
    public void run() {
        SDLActivity.nativeInitMainThread();
        SDLActivity.mSingleton.main();
        SDLActivity.nativeCleanupMainThread();
        if (SDLActivity.mSingleton != null) {
            SDLActivity.mSingleton.finish();
        }  // else: Activity is already being destroyed
    }
}
"""
        (project / rel).write_text(source)
        (project / rel).chmod(0o444)
        dest = self.root / "dest"
        stage.stage_project(project, dest, "3.4.14")
        self.assertEqual((project / rel).read_text(), source)
        guarded = (dest / rel).read_text()
        self.assertIn("owner.main()", guarded)
        self.assertIn("ActivityHandoff.defer(this)", guarded)
        self.assertIn("ActivityHandoff.shutdown()", guarded)
        self.assertIn("ActivityHandoff.completed(owner)", guarded)
        self.assertNotIn(".join(1000)", guarded)
        self.assertTrue((dest / rel).with_name("ActivityHandoff.java").is_file())
        self.assertNotIn("SDLActivity.mSingleton.finish()", guarded)
        with self.assertRaises(ValueError):
            stage.guard_activity_exit(guarded)
        with self.assertRaises(ValueError):
            stage.guard_activity_exit(source.replace("finish();", "stop();"))
        with patch.dict("os.environ", {"LANTERN_SDL_ANDROID_PROJECT": str(project)}):
            custom = self.root / "custom"
            stage.stage_project(self.root / "unused", custom, "3.4.14")
            self.assertEqual((custom / rel).read_text(), source)
        other = self.root / "other"
        stage.stage_project(project, other, "different")
        self.assertEqual((other / rel).read_text(), source)

    @unittest.skipUnless(shutil.which("javac") and shutil.which("java"), "requires a JDK")
    def test_worker_handoff(self):
        subprocess.run(["javac", "-d", self.root,
                        stage.TOOLS / "ActivityHandoff.java",
                        stage.TOOLS / "tests/ActivityHandoffTest.java"], check=True)
        subprocess.run(["java", "-ea", "-cp", self.root, "org.libsdl.app.ActivityHandoffTest"],
                       timeout=30, check=True)

    def test_only_the_active_binding_is_selected(self):
        app, out, project, verifier, version = stage.build_inputs(self.metadata, self.messages, "demo")
        self.assertEqual(version, "3.4.14")
        self.assertEqual(app, self.application)
        self.assertEqual(out, self.out)
        self.assertEqual(project, self.root / "sdl3-src/SDL/android-project")
        self.assertEqual(verifier.name, "rustls-platform-verifier-0.1.1.aar")
        self.messages.pop(3)
        self.assertIsNone(stage.build_inputs(self.metadata, self.messages, "demo")[3])

    def test_direct_library_uses_the_bindings_resolved_template(self):
        with self.assertRaisesRegex(SystemExit, "build script ran"):
            stage.build_inputs(self.metadata, self.messages, "demo", self.out)
        self.messages.pop()
        self.messages.pop(2)
        self.metadata["resolve"]["nodes"] = [
            {"id": "sdl3-sys", "deps": [{"pkg": "sdl3-src"}]},
            {"id": "demo", "deps": [{"pkg": "unused"}]},
        ]
        self.metadata["packages"].append({"id": "unused", "name": "sdl3-src", "version": "3.4.12"})
        _, out, project, _, version = stage.build_inputs(self.metadata, self.messages, "demo", self.out)
        self.assertEqual(version, "3.4.14")
        self.assertEqual(out, self.out)
        self.assertEqual(project, self.root / "sdl3-src/SDL/android-project")

    def test_rustv_bindings_must_match_the_direct_build(self):
        with self.assertRaisesRegex(SystemExit, "require the direct library"):
            stage.build_inputs(self.metadata, self.messages, "demo", rustv_bindings=True)
        with self.assertRaisesRegex(SystemExit, "did not select"):
            stage.build_inputs(self.metadata, self.messages, "demo", self.out, True)
        self.messages.pop()
        self.messages.pop(2)
        binding = self.metadata["packages"][1]
        binding["manifest_path"] = str(self.out / "rustv/sdl3-sys/Cargo.toml")
        self.messages[1]["package_id"] = "local-binding"
        with self.assertRaisesRegex(SystemExit, "metadata"):
            stage.build_inputs(self.metadata, self.messages, "demo", self.out, True)
        binding["id"] = "local-binding"
        self.metadata["resolve"]["nodes"] = [
            {"id": "local-binding", "deps": [{"pkg": "sdl3-src"}]},
        ]
        _, _, project, _, _ = stage.build_inputs(self.metadata, self.messages, "demo", self.out, True)
        self.assertEqual(project, self.root / "sdl3-src/SDL/android-project")

    @patch.object(stage, "ndk_tool")
    def test_direct_build_cannot_stage_a_stale_library(self, tool):
        tool.return_value = "".join(f"rustv_{name}.o\n" for name in stage.RUSTV_OBJECTS)
        (self.out / "CMakeCache.txt").write_text(
            f"CMAKE_HOME_DIRECTORY:INTERNAL={self.port}/port/cmake\nRUSTV_SDL_TARGET:STRING=android\n"
            "CMAKE_PROJECT_VERSION:STATIC=3.4.14\n")
        library = self.out / "libSDL3.so"
        library.write_bytes(b"current")
        digest = sha256(library.read_bytes()).hexdigest()
        (self.out / "rustv-sdl.toml").write_text(
            '[target.aarch64-linux-android.SDL3]\nrustc-link-lib = ["dylib=SDL3"]\n'
            f'rustc-link-search = ["native={self.out.resolve()}"]\n'
            f'rustc-env = {{ RUSTV_SDL_LIBRARY_SHA256 = "{digest}" }}\n')
        self.assertEqual(stage.verify_direct_runtime(self.out, self.port, "3.4.14"), library)
        with self.assertRaisesRegex(SystemExit, "Stale"):
            stage.verify_direct_runtime(self.out, self.root / "stale", "3.4.14")
        with self.assertRaisesRegex(SystemExit, "version"):
            stage.verify_direct_runtime(self.out, self.port, "3.4.12")
        config = self.out / "rustv-sdl.toml"
        current = config.read_text()
        config.write_text(current.replace(f"native={self.out.resolve()}", "native=/stale"))
        with self.assertRaisesRegex(SystemExit, "Cargo configuration"):
            stage.verify_direct_runtime(self.out, self.port, "3.4.14")
        config.write_text(current)
        library.write_bytes(b"other")
        with self.assertRaisesRegex(SystemExit, "Cargo configuration"):
            stage.verify_direct_runtime(self.out, self.port, "3.4.14")

    def test_conflicting_binding_and_header_versions(self):
        self.metadata["packages"][2]["version"] = "3.4.12"
        with self.assertRaisesRegex(SystemExit, "disagree"):
            stage.build_inputs(self.metadata, self.messages, "demo")

    def test_missing_or_ambiguous_binding(self):
        last = self.messages.pop()
        with self.assertRaisesRegex(SystemExit, "found 0"):
            stage.build_inputs(self.metadata, self.messages, "demo")
        self.messages.extend([last, dict(last, out_dir="another")])
        with self.assertRaisesRegex(SystemExit, "found 2"):
            stage.build_inputs(self.metadata, self.messages, "demo")

    @patch.object(stage, "ndk_tool")
    def test_all_rustv_objects_and_toolchain_are_required(self, tool):
        members = "".join(f"rustv_{name}.o\n" for name in stage.RUSTV_OBJECTS)
        tool.return_value = members
        library = stage.verify_runtime(self.out, self.port)
        self.assertEqual(library.read_bytes(), b"active")
        with self.assertRaisesRegex(SystemExit, "Stale"):
            stage.verify_runtime(self.out, self.root / "other")
        for wrong in (members + "driver.c.o\n", members + "rustv_math.o\n", members.split("\n")[0]):
            tool.return_value = wrong
            with self.assertRaisesRegex(SystemExit, "six"):
                stage.verify_runtime(self.out, self.port)
        tool.return_value = members
        library.write_bytes(b"different")
        with self.assertRaisesRegex(SystemExit, "different SDL"):
            stage.verify_runtime(self.out, self.port)

    @patch.object(stage, "ndk_tool")
    def test_segment_alignment_and_export(self, tool):
        def elf(segment, state="10"):
            return ["Machine: AArch64", segment,
                    f"123: 100 4 FUNC GLOBAL DEFAULT {state} SDL_main",
                    "NEEDED  Shared library: [libSDL3.so]"]
        tool.side_effect = elf(" LOAD 0x2000 0x6000 0 16 32 R E 0x4000")
        stage.verify_elf(self.application, "SDL_main")
        for bad in ("", " LOAD 0x0000 0x0000 0 16 32 R E 0x1000",
                    " LOAD 0x2000 0x3000 0 16 32 R E 0x4000"):
            tool.side_effect = elf(bad)
            with self.assertRaisesRegex(SystemExit, "16 KiB"):
                stage.verify_elf(self.application, "SDL_main")
        tool.side_effect = elf(" LOAD 0 0 0 16 32 R E 0x4000", "UND")
        with self.assertRaisesRegex(SystemExit, "exported SDL_main"):
            stage.verify_elf(self.application, "SDL_main")

    @patch.object(stage, "ABI", "x86_64")
    @patch.object(stage, "ndk_tool")
    def test_each_android_abi_requires_its_own_elf_and_cache(self, tool):
        tool.side_effect = ["Machine: AArch64"]
        with self.assertRaisesRegex(SystemExit, "x86_64"):
            stage.verify_elf(self.application, "SDL_main")
        tool.side_effect = [
            "  Machine:                           Advanced Micro Devices X86-64\n",
            " LOAD 0 0 0 16 32 R E 0x4000",
            "123: 100 4 FUNC GLOBAL DEFAULT 10 SDL_main",
            "NEEDED  Shared library: [libSDL3.so]",
        ]
        stage.verify_elf(self.application, "SDL_main")
        tool.side_effect = None
        tool.return_value = "".join(f"rustv_{name}.o\n" for name in stage.RUSTV_OBJECTS)
        with self.assertRaisesRegex(SystemExit, "Stale"):
            stage.verify_runtime(self.out, self.port)
        cache = self.out / "build/CMakeCache.txt"
        saved = cache.read_text()
        cache.write_text(saved.replace("arm64-v8a", "x86_64"))
        self.assertEqual(stage.verify_runtime(self.out, self.port).read_bytes(), b"active")
        for invalid in (saved.splitlines()[0] + "\n", saved + "ANDROID_ABI:STRING=x86_64\n"):
            cache.write_text(invalid)
            with self.assertRaisesRegex(SystemExit, "Android ABI"):
                stage.verify_runtime(self.out, self.port)

    @patch.object(stage, "ABI", "x86_64")
    @patch.object(stage, "ndk_tool")
    def test_direct_cargo_target_must_match_x86_64(self, tool):
        tool.return_value = "".join(f"rustv_{name}.o\n" for name in stage.RUSTV_OBJECTS)
        cache = self.out / "CMakeCache.txt"
        cache.write_text(f"CMAKE_HOME_DIRECTORY:INTERNAL={self.port}/port/cmake\n"
                         "RUSTV_SDL_TARGET:STRING=android\nCMAKE_PROJECT_VERSION:STATIC=3.4.14\n")
        with self.assertRaisesRegex(SystemExit, "Stale"):
            stage.verify_direct_runtime(self.out, self.port, "3.4.14")
        cache.write_text(cache.read_text().replace("=android\n", "=android-x86_64\n"))
        lib = self.out / "libSDL3.so"
        lib.write_bytes(b"current")
        digest = sha256(lib.read_bytes()).hexdigest()
        config = self.out / "rustv-sdl.toml"
        config.write_text('[target.aarch64-linux-android.SDL3]\nrustc-link-lib = ["dylib=SDL3"]\n'
                          f'rustc-link-search = ["native={self.out.resolve()}"]\n'
                          f'rustc-env = {{ RUSTV_SDL_LIBRARY_SHA256 = "{digest}" }}\n')
        with self.assertRaisesRegex(SystemExit, "Cargo configuration"):
            stage.verify_direct_runtime(self.out, self.port, "3.4.14")
        config.write_text(config.read_text().replace("aarch64-linux", "x86_64-linux"))
        self.assertEqual(stage.verify_direct_runtime(self.out, self.port, "3.4.14"), lib)

    @patch.object(stage.subprocess, "check_output")
    def test_dex_definitions_are_required(self, dump):
        listing = ("  Class descriptor  : 'Lorg/libsdl/app/SDLActivity;'\n"
                   "  Class descriptor  : 'Lorg/libsdl/app/SDL;'\n"
                   "  Class descriptor  : 'Lkotlin/jvm/internal/Intrinsics;'\n")
        verifier = "Lorg/rustls/platformverifier/CertificateVerifier;"
        dump.return_value = listing + f"    type : '{verifier}'\n"
        stage.verify_classes("demo.apk", "dexdump", False)
        with self.assertRaisesRegex(SystemExit, "CertificateVerifier"):
            stage.verify_classes("demo.apk", "dexdump", True)
        dump.return_value = listing + f"  Class descriptor : '{verifier}'\n"
        stage.verify_classes("demo.apk", "dexdump", True)

    @patch.object(stage, "verify_classes")
    def test_wrong_native_library_in_apk(self, classes):
        libs = self.root / "android/app/libs" / stage.ABI
        libs.mkdir(parents=True)
        apk = self.root / "debug.apk"
        with ZipFile(apk, "w") as archive:
            for name in ("libmain.so", "libSDL3.so"):
                (libs / name).write_bytes(b"expected")
                archive.write(libs / name, f"lib/{stage.ABI}/{name}")
        stage.verify(self.root, apk, "dexdump")
        (libs / "libSDL3.so").write_bytes(b"stale")
        with self.assertRaisesRegex(SystemExit, "Packaged libSDL3.so"):
            stage.verify(self.root, apk, "dexdump")
        (libs / "libSDL3.so").write_bytes(b"expected")
        (libs.parent / "rustls-platform-verifier.aar").touch()
        stage.verify(self.root, apk, "dexdump")
        classes.assert_called_with(apk, "dexdump", True)
        with ZipFile(apk, "a") as archive:
            archive.writestr("lib/x86_64/libmain.so", b"wrong ABI")
        with self.assertRaisesRegex(SystemExit, "Unexpected native libraries"):
            stage.verify(self.root, apk, "dexdump")


if __name__ == "__main__":
    unittest.main()
