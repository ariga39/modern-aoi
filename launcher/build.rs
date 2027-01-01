use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=../profiles");
    println!("cargo:rerun-if-changed=../.git/HEAD");
    println!("cargo:rerun-if-changed=../.git/refs/heads");
    let revision = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|r| r.status.success())
        .and_then(|r| String::from_utf8(r.stdout).ok())
        .unwrap_or_else(|| "unknown".into());
    println!("cargo:rustc-env=BUILD_REVISION={}", revision.trim());
    let mut files = Vec::new();
    for item in fs::read_dir("../profiles").unwrap() {
        let path = item.unwrap().path();
        if path.extension().is_some_and(|s| s == "toml") {
            files.push((
                path.file_stem().unwrap().to_str().unwrap().to_owned(),
                fs::read_to_string(path).unwrap(),
            ));
        }
    }
    files.sort();
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("profiles.rs"),
        format!("&{files:?}"),
    )
    .unwrap();
}
