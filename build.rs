use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    compile_rustv();

    // The worker backend doesn't use a platform SDL library.
    if std::env::var("TARGET").as_deref() == Ok("wasm32-unknown-unknown") {
        return;
    }

    if std::env::var("TARGET")
        .ok()
        .is_some_and(|target| target.contains("emscripten"))
    {
        link_web_storage();
        // sdl3-sys builds and links the pinned SDL3 source for Emscripten.
        // Emscripten's USE_SDL port is SDL2 and is ABI-incompatible here.
        return;
    }

    // sdl3-sys owns the pinned source build on Linux and Android. Emitting
    // another -lSDL3 here would reintroduce a host library or duplicate link.
    if std::env::var("CARGO_CFG_TARGET_OS")
        .is_ok_and(|os| matches!(os.as_str(), "linux" | "android"))
    {
        return;
    }

    // These targets use an external SDL. In particular a Linux host's
    // pkg-config output cannot describe a MinGW import library.
    println!("cargo:rerun-if-env-changed=LANTERN_SDL3_LIB_DIR");
    if let Some(directory) = std::env::var_os("LANTERN_SDL3_LIB_DIR") {
        let path = std::path::PathBuf::from(directory);
        assert!(
            path.is_absolute() && path.is_dir(),
            "LANTERN_SDL3_LIB_DIR must name an absolute directory of target SDL3 libraries"
        );
        println!("cargo:rustc-link-search=native={}", path.display());
        println!("cargo:rustc-link-lib=SDL3");
        return;
    }
    if std::env::var_os("HOST") != std::env::var_os("TARGET") {
        println!("cargo:rustc-link-lib=SDL3");
        return;
    }

    if let Ok(output) = Command::new("sdl3-config").arg("--libs").output()
        && output.status.success()
    {
        emit_link_flags(&String::from_utf8_lossy(&output.stdout));
        return;
    }

    if let Ok(output) = Command::new("pkg-config").args(["--libs", "sdl3"]).output()
        && output.status.success()
    {
        emit_link_flags(&String::from_utf8_lossy(&output.stdout));
        return;
    }

    println!("cargo:rustc-link-lib=SDL3");
}

// Package the fixed browser callback as EM_ASM data. Rust's wasm
// link_section attribute produces a custom section, but Emscripten looks
// for an addressable data segment. This object contains no instructions.
fn link_web_storage() {
    use std::{env, fs, path::PathBuf};
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=src/browser_storage.js");
    let source = fs::read_to_string("src/browser_storage.js").expect("browser storage callback");
    assert!(source.is_ascii() && !source.contains('\0'));
    let data = format!(
        r#"    .type lantern_storage_js,@object
    .section em_asm,"",@
    .globl lantern_storage_js
    .hidden lantern_storage_js
lantern_storage_js:
    .asciz {source:?}
    .size lantern_storage_js, .-lantern_storage_js
"#
    );
    fs::write(out.join("storage.s"), data).expect("write browser storage data");
    for (tool, args) in [
        ("emcc", &["-c", "storage.s", "-o", "storage.o"][..]),
        ("emar", &["crs", "liblantern_storage.a", "storage.o"][..]),
    ] {
        let status = Command::new(tool)
            .current_dir(&out)
            .args(args)
            .status()
            .unwrap_or_else(|e| panic!("could not run {tool} for browser storage: {e}"));
        assert!(status.success(), "{tool} failed for browser storage");
    }
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=lantern_storage");
}

fn compile_rustv() {
    use std::{env, fs, path::PathBuf};

    println!("cargo:rerun-if-env-changed=RUSTV_COMPILER");
    println!("cargo:rerun-if-env-changed=RUSTV_SDK");
    println!("cargo:rerun-if-changed=src/rustv");
    let compiler = env::var_os("RUSTV_COMPILER")
        .map(PathBuf::from)
        .or_else(|| env::var_os("RUSTV_SDK").map(|sdk| PathBuf::from(sdk).join("rustv1")))
        .unwrap_or_else(|| PathBuf::from("rustv1"));
    if compiler.is_file() {
        println!("cargo:rerun-if-changed={}", compiler.display());
    }
    lower_native(&compiler);
    // Both renderers share the RustV image and font kernels.
    // Keep scene and still-image readers in authoring builds only.
    let all = env::var_os("CARGO_FEATURE_RUSTV").is_some();
    let authoring = env::var_os("CARGO_FEATURE_GLTF_IMPORT").is_some();
    let mut inputs = fs::read_dir("src/rustv")
        .expect("read Lantern RustV sources")
        .map(|entry| entry.expect("read RustV module").path())
        .filter(|path| path.extension().is_some_and(|suffix| suffix == "rv"))
        .filter(|path| {
            if path.ends_with("image_import.rv")
                || path
                    .file_stem()
                    .is_some_and(|stem| stem.as_encoded_bytes().starts_with(b"gltf_"))
            {
                authoring
            } else {
                all || path.ends_with("png.rv")
                    || path.ends_with("packet.rv")
                    || (authoring && (path.ends_with("vector.rv") || path.ends_with("rotation.rv")))
                    || path
                        .file_stem()
                        .is_some_and(|stem| stem.as_encoded_bytes().starts_with(b"type_"))
            }
        })
        .collect::<Vec<_>>();
    inputs.sort();
    assert!(!inputs.is_empty(), "missing Lantern RustV sources");
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("lantern.rs");
    let status = Command::new(&compiler)
        .args(["emit-sync", "--slices"])
        .args(inputs)
        .arg("-o")
        .arg(output)
        .status()
        .unwrap_or_else(|err| {
            panic!(
                "Could not run {} ({err}). Set RUSTV_COMPILER to the path to rustv1.",
                compiler.display()
            )
        });
    assert!(
        status.success(),
        "compiling Lantern RustV sources failed ({status})"
    );
}

fn emit_link_flags(flags: &str) {
    for part in flags.split_whitespace() {
        if let Some(path) = part.strip_prefix("-L") {
            println!("cargo:rustc-link-search=native={path}");
        } else if let Some(lib) = part.strip_prefix("-l") {
            println!("cargo:rustc-link-lib={lib}");
        } else if let Some(arg) = part.strip_prefix("-Wl,") {
            for linker_arg in arg.split(',') {
                println!("cargo:rustc-link-arg={linker_arg}");
            }
        }
    }
}

// The native profile owns the module tree. Keep Cargo's ordinary entry
// points and generate the complete implementation inside this build only.
fn lower_native(compiler: &std::path::Path) {
    let source = "src/native";
    println!("cargo:rerun-if-changed={source}");
    let importer = compiler.with_file_name(format!("rustv-import{}", std::env::consts::EXE_SUFFIX));
    if importer.is_file() {
        println!("cargo:rerun-if-changed={}", importer.display());
    }
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("lowered");
    if out.exists() {
        std::fs::remove_dir_all(&out).expect("clear previous native module output");
    }
    let status = std::process::Command::new(compiler)
        .args(["project", "emit", source, "-o"])
        .arg(out)
        .arg("--modules-only")
        .status()
        .unwrap_or_else(|err| {
            panic!(
                "Cannot run {} ({err}). Set RUSTV_COMPILER to the RustV 0.1.0-dev driver.",
                compiler.display()
            )
        });
    assert!(
        status.success(),
        "RustV native module translation failed ({status})"
    );
}
