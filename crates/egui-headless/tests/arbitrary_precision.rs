//! An app's own dependencies can turn on serde_json's `arbitrary_precision`, and features unify,
//! so the wire must parse with it on too. Cargo cannot turn a dependency's feature on for one
//! test, so this builds the wire types alone with the feature on, in a target of its own, and
//! runs the protocol tests there.

use std::process::Command;

#[test]
fn the_wire_parses_with_arbitrary_precision_on() {
    let target = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("arbitrary-precision");
    let out = Command::new(env!("CARGO"))
        .args(["test", "--quiet", "--lib", "--no-default-features"])
        .args(["--features", "serde_json/arbitrary_precision"])
        .args([
            "--manifest-path",
            concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"),
        ])
        .args(["--", "protocol::"])
        .env("CARGO_TARGET_DIR", target)
        .output()
        .expect("run cargo");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{text}");
    assert!(text.contains("0 failed"), "{text}");
}
