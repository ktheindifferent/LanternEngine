use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    #[cfg(feature = "rustv")]
    compile_rustv();

    // The worker backend doesn't use a platform SDL library.
    if std::env::var("TARGET").as_deref() == Ok("wasm32-unknown-unknown") {
        return;
    }

    if std::env::var("TARGET")
        .ok()
        .is_some_and(|target| target.contains("emscripten"))
    {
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

#[cfg(feature = "rustv")]
fn compile_rustv() {
    use std::{env, fs, path::PathBuf};

    println!("cargo:rerun-if-env-changed=RUSTV_COMPILER");
    println!("cargo:rerun-if-changed=src/rustv");
    let compiler = env::var_os("RUSTV_COMPILER")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("rustv1"));
    if compiler.is_file() {
        println!("cargo:rerun-if-changed={}", compiler.display());
    }
    let mut inputs = fs::read_dir("src/rustv")
        .expect("read Lantern RustV sources")
        .map(|entry| entry.expect("read RustV module").path())
        .filter(|path| path.extension().is_some_and(|suffix| suffix == "rv"))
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
