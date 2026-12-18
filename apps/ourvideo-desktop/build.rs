use std::{env, path::PathBuf, process::Command};
fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let dir = "../../assets/branding";
    for file in ["ourvideo.rc", "ourvideo.ico", "ovproj.ico"] {
        println!("cargo:rerun-if-changed={dir}/{file}");
    }
    let obj = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("ourvideo_res.o");
    let status = Command::new("windres")
        .args([
            "-I",
            dir,
            "-O",
            "coff",
            "-i",
            "../../assets/branding/ourvideo.rc",
            "-o",
        ])
        .arg(&obj)
        .status()
        .expect("windres");
    assert!(status.success(), "Failed to compile Windows resources");
    println!("cargo:rustc-link-arg={}", obj.display());
}
