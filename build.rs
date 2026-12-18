//! アイコン（res/app.ico）・manifest（res/app.manifest）・版数を exe に埋め込む

use std::path::PathBuf;
use std::process::{Command, Stdio};

fn main() {
    println!("cargo:rerun-if-changed=res/resource.rc");
    println!("cargo:rerun-if-changed=res/app.ico");
    println!("cargo:rerun-if-changed=res/app.manifest");
    // 版数は Cargo.toml の version から渡す（プロパティの「ファイル バージョン」など）
    let version: Vec<String> = ["MAJOR", "MINOR", "PATCH"]
        .iter()
        .map(|part| {
            let value = std::env::var(format!("CARGO_PKG_VERSION_{part}")).unwrap();
            format!("HY_VER_{part}={value}")
        })
        .collect();
    embed_resource::compile("res/resource.rc", &version)
        .manifest_required()
        .unwrap();
    skip_default_manifest();
}

/// MinGW の gcc が自動で足す標準 manifest（default-manifest.o）を空のものに差し替える。
/// res/app.manifest と二重になると、リンク時に警告が出るため
fn skip_default_manifest() {
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("gnu") {
        return;
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let status = Command::new("gcc")
        .args(["-c", "-x", "c", "-", "-o"])
        .arg(out.join("default-manifest.o"))
        .stdin(Stdio::null())
        .status();
    // gcc を呼べないときは差し替えない（警告が出るだけで exe は作れる）
    if status.is_ok_and(|s| s.success()) {
        println!("cargo:rustc-link-arg-bins=-B{}/", out.display());
    }
}
