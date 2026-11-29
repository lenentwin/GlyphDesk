use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=res/app.rc");
    println!("cargo:rerun-if-changed=res/app.manifest");
    println!("cargo:rerun-if-changed=res/glyph.ico");
    println!("cargo:rerun-if-env-changed=GLYPH_DESK_RC");
    let target = std::env::var("TARGET").unwrap_or_default();
    if target != "x86_64-pc-windows-msvc" {
        panic!("Build Glyph Desk with the x86_64-pc-windows-msvc Rust target.");
    }
    let resource = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("glyph.res");
    let compiler = std::env::var_os("GLYPH_DESK_RC").unwrap_or_else(|| "rc.exe".into());
    let status = Command::new(compiler)
        .args(["/nologo", "/fo"])
        .arg(&resource)
        .arg("res\\app.rc")
        .status()
        .expect("Open Developer PowerShell for Visual Studio or set GLYPH_DESK_RC to the Windows SDK rc.exe.");
    assert!(status.success(), "Windows resource compilation failed.");
    println!("cargo:rustc-link-arg={}", resource.display());
}
