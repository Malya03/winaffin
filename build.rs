// Embed the application manifest and icon into every binary.
//
// - windows-msvc: the manifest goes to the MSVC linker via /MANIFEST:EMBED +
//                 /MANIFESTINPUT; the .rc holds only the icon, because a second
//                 RT_MANIFEST would fail the link with CVT1100.
// - windows-gnu:  the .rc holds both (RT_MANIFEST and the icon).
// Any other target (used only for checking) is a no-op. No external crates.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

// Relative to the package root, where Cargo runs build scripts.
const ICON_RC: &str = "1 ICON \"assets/winaffin.ico\"\n";
// CREATEPROCESS_MANIFEST_RESOURCE_ID (1), RT_MANIFEST (24).
const MANIFEST_RC: &str = "1 24 \"app.manifest\"\n";

fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=assets/winaffin.ico");
    println!("cargo:rerun-if-changed=build.rs");

    let target = env::var("TARGET").unwrap_or_default();
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let rc = out_dir.join("winaffin.rc");

    if target.ends_with("-pc-windows-msvc") {
        let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("app.manifest");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            manifest.display()
        );
        // Resolve imported DLLs from System32 only (LOAD_LIBRARY_SEARCH_SYSTEM32),
        // so a DLL planted next to the .exe is not loaded.
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
        if !cfg!(windows) {
            // The CRT from cargo-xwin comes without its PDBs (LNK4099).
            println!("cargo:rustc-link-arg-bins=/IGNORE:4099");
        }

        write_rc(&rc, ICON_RC);
        let res = out_dir.join("winaffin.res");
        let tool = if cfg!(windows) {
            find_rc_exe()
        } else {
            "llvm-rc".into()
        };
        run(Command::new(tool).arg("/fo").arg(&res).arg(&rc));
        println!("cargo:rustc-link-arg-bins={}", res.display());
    } else if target.ends_with("-pc-windows-gnu") {
        write_rc(&rc, &format!("{ICON_RC}{MANIFEST_RC}"));
        let obj = out_dir.join("winaffin.o");
        // On a Windows host use plain windres; cross-compiling from elsewhere use
        // the mingw-w64 prefixed tool.
        let windres = if cfg!(windows) {
            "windres"
        } else {
            "x86_64-w64-mingw32-windres"
        };
        run(Command::new(windres).args(["-O", "coff"]).arg(&rc).arg(&obj));
        println!("cargo:rustc-link-arg-bins={}", obj.display());
    }
}

fn write_rc(path: &Path, text: &str) {
    fs::write(path, text).expect("winaffin build.rs: failed to write .rc");
}

/// rc.exe from PATH (a developer prompt), else from the newest installed SDK:
/// a plain `cargo build` finds link.exe by itself, but not rc.exe.
fn find_rc_exe() -> PathBuf {
    let path = env::var_os("PATH").unwrap_or_default();
    if env::split_paths(&path).any(|dir| dir.join("rc.exe").is_file()) {
        return "rc.exe".into();
    }
    env::var_os("ProgramFiles(x86)")
        .and_then(|p| fs::read_dir(Path::new(&p).join("Windows Kits/10/bin")).ok())
        .into_iter()
        .flatten()
        .filter_map(|e| Some(e.ok()?.path().join("x64/rc.exe")))
        .filter(|rc| rc.is_file())
        .max()
        .unwrap_or_else(|| "rc.exe".into())
}

fn run(cmd: &mut Command) {
    let tool = cmd.get_program().to_string_lossy().into_owned();
    let status = cmd
        .status()
        .unwrap_or_else(|e| panic!("winaffin build.rs: failed to run {tool}: {e}"));
    assert!(status.success(), "winaffin build.rs: {tool} failed: {status}");
}
