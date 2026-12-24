//! The budget of an act, measured: `cargo test --release --test perf -- --ignored --nocapture`.

mod common;

use common::{App, by_ref, find};
use egui_headless::BARS_ENV;
use egui_headless::protocol::SURFACE_ENV;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// Not a test: the entry point the other tests start as an app process.
#[test]
fn child() {
    common::run_child();
}

fn percentile(mut samples: Vec<Duration>, p: f64) -> Duration {
    samples.sort();
    samples[((samples.len() - 1) as f64 * p).round() as usize]
}

/// The p50 and p95 of 50 acts on a tick box of the demo, each with its diff.
fn ticking(envs: &[(&str, &str)], tasks: usize, op: &str) -> (Duration, Duration) {
    let app = App::start_with("demo", envs);
    let mut c = app.client();
    c.command("seed", json!({ "n": tasks }));
    let rows = c.table();
    let label = find(&rows, "label", "Renew passport");
    let tick = rows
        .iter()
        .find(|r| r.role == "checkbox" && (r.y - label.y).abs() < 6.0)
        .expect("a tick box")
        .r#ref
        .clone();
    let samples: Vec<Duration> = (0..50)
        .map(|_| {
            let began = Instant::now();
            let reply = c.ok(json!({ "op": op, "target": by_ref(&tick) }));
            assert!(reply.text.contains(&tick), "{}", reply.text);
            began.elapsed()
        })
        .collect();
    (percentile(samples.clone(), 0.5), percentile(samples, 0.95))
}

/// The p50 of 50 clicks on one box, to a target its ref or its name gives.
fn clicking(target: impl Fn(&str) -> Value) -> Duration {
    let app = App::start("demo");
    let mut c = app.client();
    c.command("seed", json!({ "n": 200 }));
    let urgent = c.ref_of("checkbox", "Urgent");
    let samples = (0..50)
        .map(|_| {
            let began = Instant::now();
            c.ok(json!({ "op": "click", "target": target(&urgent) }));
            began.elapsed()
        })
        .collect();
    percentile(samples, 0.5)
}

#[test]
#[ignore = "a measurement; run it alone in release"]
fn a_click_by_name_costs_what_one_by_ref_does() {
    let by_ref = clicking(by_ref);
    let by_name = clicking(|_| json!({ "named": { "name": "Urgent" } }));
    eprintln!("click plus diff over 50 calls: p50 {by_name:?} by name, {by_ref:?} by ref");
    assert!(
        by_name < by_ref.mul_f32(1.2),
        "{by_name:?} against {by_ref:?}"
    );
}

#[test]
#[ignore = "a measurement; run it alone in release"]
fn act_plus_diff_stays_under_100_ms_at_p95() {
    let (p50, p95) = ticking(&[], 20, "click");
    eprintln!("click plus diff over 50 calls: p50 {p50:?}, p95 {p95:?}");
    assert!(p95 < Duration::from_millis(100), "p95 {p95:?}");
}

/// Most of a tap is the finger's own wait, so the bars are held to the same tap without them.
#[test]
#[ignore = "a measurement; run it alone in release"]
fn a_phones_bars_add_little_to_a_tap() {
    let phone = (SURFACE_ENV, "phone");
    let (bare, _) = ticking(&[phone, (BARS_ENV, "none")], 200, "tap");
    let (barred, _) = ticking(&[phone], 200, "tap");
    eprintln!("tap plus diff over 50 calls: p50 {barred:?} with bars, {bare:?} without");
    assert!(barred < bare.mul_f32(1.2), "{barred:?} against {bare:?}");
}
