use std::path::Path;
use std::process::Command;

fn main() {
    let dir = "../../packaging/windows";
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={dir}/orangplayer.rc");
    println!("cargo:rerun-if-changed={dir}/orangplayer.manifest");
    println!("cargo:rerun-if-changed={dir}/orangplayer.ico");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("orangplayer.o");
    let numbers = format!("{},0", version.split('-').next().unwrap().replace('.', ","));
    let tool = std::env::var("WINDRES").unwrap_or_else(|_| "x86_64-w64-mingw32-windres".into());
    let ok = Command::new(&tool)
        .args(["-I", dir, "-D", &format!("VERSION_NUMBERS={numbers}"), "-D", &format!("VERSION_TEXT=\\\"{version}\\\"")])
        .arg(format!("{dir}/orangplayer.rc"))
        .arg(&out)
        .status()
        .is_ok_and(|s| s.success());
    assert!(ok, "{tool} could not build orangplayer.rc");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
