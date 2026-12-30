// Embed the application manifest into every binary.
//
// - windows-msvc: hand it to the MSVC linker via /MANIFEST:EMBED + /MANIFESTINPUT.
// - windows-gnu:  compile a tiny .rc (RT_MANIFEST) with windres into an object
//                 and pass that object to the linker.
// Any other target (used only for checking) is a no-op. No external crates.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=build.rs");

    let target = env::var("TARGET").unwrap_or_default();
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("app.manifest");

    if target.ends_with("-pc-windows-msvc") {
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            manifest.display()
        );
        // Resolve imported DLLs from System32 only (LOAD_LIBRARY_SEARCH_SYSTEM32),
        // so a DLL planted next to the .exe is not loaded.
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    } else if target.ends_with("-pc-windows-gnu") {
        embed_manifest_gnu(&manifest);
    }
}

/// Compile the manifest into a COFF object via windres and link it in.
fn embed_manifest_gnu(manifest: &Path) {
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc_path = out_dir.join("winaffin.rc");
    let obj_path = out_dir.join("manifest.o");

    // CREATEPROCESS_MANIFEST_RESOURCE_ID (1), RT_MANIFEST (24).
    let manifest_fwd = manifest.to_string_lossy().replace('\\', "/");
    fs::write(&rc_path, format!("1 24 \"{manifest_fwd}\"\n"))
        .expect("winaffin build.rs: failed to write manifest .rc");

    // On a Windows host use plain windres; cross-compiling from elsewhere use the
    // mingw-w64 prefixed tool.
    let windres = if cfg!(windows) {
        "windres"
    } else {
        "x86_64-w64-mingw32-windres"
    };
    let status = Command::new(windres)
        .arg("-O")
        .arg("coff")
        .arg(&rc_path)
        .arg(&obj_path)
        .status()
        .unwrap_or_else(|e| panic!("winaffin build.rs: failed to run {windres}: {e}"));
    if !status.success() {
        panic!(
            "winaffin build.rs: {windres} failed to compile {}",
            rc_path.display()
        );
    }
    println!("cargo:rustc-link-arg-bins={}", obj_path.display());
}
