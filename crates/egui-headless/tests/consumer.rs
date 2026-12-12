//! An app that depends on this crate by path builds with no warning from this repo, even when
//! its own workspace sets lints.

use std::path::Path;
use std::process::Command;

const MANIFEST: &str = r#"[package]
name = "consumer"
version = "0.1.0"
edition = "2024"
publish = false

[workspace]

[workspace.lints.rust]
unsafe_code = "forbid"

[lints]
workspace = true

[dependencies]
egui-headless = { path = "CRATE", default-features = false }
"#;

#[test]
fn an_app_with_workspace_lints_builds_with_no_warning() {
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let app = tmp.join("consumer");
    std::fs::create_dir_all(app.join("src")).expect("app folder");
    let manifest = MANIFEST.replace("CRATE", env!("CARGO_MANIFEST_DIR"));
    std::fs::write(app.join("Cargo.toml"), manifest).expect("manifest");
    std::fs::write(
        app.join("src/main.rs"),
        "fn main() {\n    println!(\"{}\", egui_headless::protocol::PROTOCOL_VERSION);\n}\n",
    )
    .expect("main");
    // The repo's lock pins the same versions, so the build needs no network.
    let lock = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
    std::fs::copy(lock, app.join("Cargo.lock")).expect("lock");
    let out = Command::new(env!("CARGO"))
        .args(["check", "--offline", "--manifest-path"])
        .arg(app.join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", tmp.join("consumer-target"))
        .output()
        .expect("run cargo");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(!stderr.contains("warning"), "{stderr}");
}
