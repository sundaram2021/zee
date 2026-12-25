// Link a Windows icon without adding runtime code or a dependency on a GUI framework.
use std::{env, path::PathBuf, process::Command};
fn main() {
    println!("cargo:rustc-check-cfg=cfg(zee_native)");
    println!("cargo:rerun-if-changed=src/ui/highlight.cpp");
    let Some(fltk) = env::var_os("DEP_CFLTK_ROOT").map(PathBuf::from) else {
        // Cargo can reuse analysis-only fltk-sys metadata. Allow checks, but
        // still require the native archive at link time.
        println!("cargo:rustc-link-lib=static=zee_highlight");
        return;
    };
    let mut native = cc::Build::new();
    let linux = env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux");
    if linux {
        let flags = Command::new("pkg-config")
            .args(["--cflags-only-I", "freetype2"])
            .output()
            .expect("Install pkg-config and FreeType development headers");
        assert!(
            flags.status.success(),
            "FreeType development headers missing"
        );
        for flag in String::from_utf8(flags.stdout).unwrap().split_whitespace() {
            if let Some(dir) = flag.strip_prefix("-I") {
                native.include(dir);
            }
        }
    }
    native
        .cpp(true)
        .cpp_link_stdlib(None) // Use the runtime already linked by fltk-sys.
        .include(fltk.join("include"))
        .file("src/ui/highlight.cpp")
        .compile("zee_highlight");
    if linux {
        // With --as-needed, FreeType must follow the archive that uses it.
        println!("cargo:rustc-link-lib=freetype");
    }
    println!("cargo:rustc-cfg=zee_native");

    println!("cargo:rerun-if-changed=assets/icon.ico");
    if !cfg!(windows) || env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let rc = out.join("zee.rc");
    std::fs::write(&rc, "1 ICON \"assets/icon.ico\"\n").unwrap();
    let msvc = env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    let obj = out.join(if msvc { "zee.res" } else { "zee-icon.o" });
    let mut command = if msvc {
        let sdk = PathBuf::from(env::var_os("ProgramFiles(x86)").unwrap_or_default())
            .join("Windows Kits/10/bin");
        let tool = std::fs::read_dir(sdk)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path().join("x64/rc.exe"))
            .filter(|p| p.is_file())
            .max()
            .unwrap_or_else(|| "rc.exe".into());
        let mut c = Command::new(tool);
        c.args(["/nologo", "/fo"]).arg(&obj).arg(&rc);
        c
    } else {
        let mut c = Command::new("windres");
        c.arg(&rc).arg(&obj);
        c
    };
    assert!(
        command
            .status()
            .expect("Install Windows SDK resource compiler")
            .success(),
        "Icon compiler failed"
    );
    println!("cargo:rustc-link-arg-bin=zee={}", obj.display());
}
