use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    if std::env::var("TARGET")
        .ok()
        .is_some_and(|target| target.contains("emscripten"))
    {
        println!("cargo:rustc-link-arg=-sUSE_SDL=2");
        return;
    }

    if let Ok(output) = Command::new("sdl3-config").arg("--libs").output() {
        if output.status.success() {
            let libs = String::from_utf8_lossy(&output.stdout);
            for part in libs.split_whitespace() {
                if let Some(path) = part.strip_prefix("-L") {
                    println!("cargo:rustc-link-search=native={path}");
                } else if let Some(lib) = part.strip_prefix("-l") {
                    println!("cargo:rustc-link-lib={lib}");
                }
            }
            return;
        }
    }

    if let Ok(output) = Command::new("sdl2-config").arg("--libs").output() {
        if output.status.success() {
            let libs = String::from_utf8_lossy(&output.stdout);
            for part in libs.split_whitespace() {
                if let Some(path) = part.strip_prefix("-L") {
                    println!("cargo:rustc-link-search=native={path}");
                } else if let Some(lib) = part.strip_prefix("-l") {
                    println!("cargo:rustc-link-lib={lib}");
                }
            }
            return;
        }
    }

    println!("cargo:rustc-link-lib=SDL3");
}
