"""Host checks for the Android packager. No emulator, SDK or app is required."""

from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
from zipfile import ZipFile

import stage


class AndroidBuild(unittest.TestCase):
    def setUp(self):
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
        (self.out / "build/CMakeCache.txt").write_text(f"CMAKE_TOOLCHAIN_FILE:FILEPATH={toolchain}\n")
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

    def test_only_the_active_binding_is_selected(self):
        app, out, project, verifier = stage.build_inputs(self.metadata, self.messages, "demo")
        self.assertEqual(app, self.application)
        self.assertEqual(out, self.out)
        self.assertEqual(project, self.root / "sdl3-src/SDL/android-project")
        self.assertEqual(verifier.name, "rustls-platform-verifier-0.1.1.aar")
        self.messages.pop(3)
        self.assertIsNone(stage.build_inputs(self.metadata, self.messages, "demo")[3])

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


if __name__ == "__main__":
    unittest.main()
