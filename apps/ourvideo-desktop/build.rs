use std::{env, path::PathBuf, process::Command};

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let dir = "../../assets/branding";
    for file in ["ourvideo.rc", "ourvideo.ico", "ovproj.ico"] {
        println!("cargo:rerun-if-changed={dir}/{file}");
    }
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    if target_env == "gnu" {
        let obj = out_dir.join("ourvideo_res.o");
        match Command::new("windres")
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
        {
            Ok(status) if status.success() => {
                println!("cargo:rustc-link-arg={}", obj.display());
            }
            Ok(status) => panic!("windres failed with status {status}"),
            Err(err) => {
                println!("cargo:warning=windres not found ({err}); skipping Windows icon embedding");
            }
        }
    } else if target_env == "msvc" {
        let res = out_dir.join("ourvideo.res");
        match Command::new("rc.exe")
            .args(["/nologo", "/I", dir, "/fo"])
            .arg(&res)
            .arg("../../assets/branding/ourvideo.rc")
            .status()
        {
            Ok(status) if status.success() => {
                println!("cargo:rustc-link-arg={}", res.display());
            }
            Ok(status) => {
                println!("cargo:warning=rc.exe exited with {status}; skipping Windows icon embedding");
            }
            Err(_) => {
                println!("cargo:warning=rc.exe not found; skipping Windows icon embedding");
            }
        }
    }
}
