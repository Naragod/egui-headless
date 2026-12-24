//! The budget of an act, measured: `cargo test --release --test perf -- --ignored --nocapture`.

mod common;

use common::{App, find};
use serde_json::json;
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

#[test]
#[ignore = "a measurement; run it alone in release"]
fn act_plus_diff_stays_under_100_ms_at_p95() {
    let app = App::start("demo");
    let mut c = app.client();
    c.command("seed", json!({ "n": 20 }));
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
            let reply = c.click(&tick);
            assert!(reply.text.contains(&tick), "{}", reply.text);
            began.elapsed()
        })
        .collect();
    let (p50, p95) = (percentile(samples.clone(), 0.5), percentile(samples, 0.95));
    eprintln!("click plus diff over 50 calls: p50 {p50:?}, p95 {p95:?}");
    assert!(p95 < Duration::from_millis(100), "p95 {p95:?}");
}
