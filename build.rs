use std::{env, process::Command};
fn main() {
    if env::var("CARGO_CFG_TARGET_OS").unwrap() != "windows" {
        return;
    }
    println!("cargo:rerun-if-changed=app.manifest");
    if env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc" {
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            concat!(env!("CARGO_MANIFEST_DIR"), "/app.manifest")
        );
    } else {
        println!("cargo:rerun-if-changed=app.rc");
        let obj = format!("{}/manifest.o", env::var("OUT_DIR").unwrap());
        assert!(Command::new("windres")
            .args(["app.rc", "-O", "coff", "-o", &obj])
            .status()
            .expect("Install MinGW windres")
            .success());
        println!("cargo:rustc-link-arg-bins={obj}");
    }
}
