//! Incrusta el icono y la información de versión en el ejecutable (Windows, GNU).
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/specterdocs.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("app-res.o");
    // windres de MinGW-w64: el del PATH, o el que indique la variable WINDRES.
    let candidates = [std::env::var("WINDRES").unwrap_or_default(), "windres".into()];
    for exe in candidates.iter().filter(|c| !c.is_empty()) {
        let ok = Command::new(exe)
            .current_dir("assets")
            .args(["-i", "app.rc", "-O", "coff", "-o"])
            .arg(&out)
            .status()
            .is_ok_and(|s| s.success());
        if ok {
            println!("cargo:rustc-link-arg-bins={}", out.display());
            return;
        }
    }
    println!("cargo:warning=windres no disponible: el ejecutable no llevará icono");
}
