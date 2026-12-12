//! Budgets, measured: `cargo test --release --test perf -- --ignored --nocapture`.

mod common;

use common::{App, find};
use eframe::egui;
use egui_headless::scene;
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

/// One frame of the demo with `tasks` rows, captured as the runner captures it.
fn demo_frame(tasks: usize) -> scene::FrameCapture {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut demo = common::demo::Demo::default();
    demo.seed(tasks);
    let mut frame = eframe::Frame::_new_kittest();
    let size = egui::vec2(1280.0, 800.0);
    let mut out = egui::FullOutput::default();
    for _ in 0..3 {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            ..Default::default()
        };
        out = ctx.run_ui(raw, |ui| eframe::App::ui(&mut demo, ui, &mut frame));
        // No renderer here to take the textures.
        out.textures_delta.clear();
    }
    scene::FrameCapture::from_output(&ctx, &out, ctx.global_style().visuals.panel_fill)
}

fn leaf_shapes(shapes: &[egui::epaint::ClippedShape]) -> usize {
    fn count(s: &egui::Shape) -> usize {
        match s {
            egui::Shape::Vec(list) => list.iter().map(count).sum(),
            _ => 1,
        }
    }
    shapes.iter().map(|c| count(&c.shape)).sum()
}

#[test]
#[ignore = "a measurement; run it alone in release"]
fn scene_build_time_on_the_demo() {
    for tasks in [20, 300] {
        let capture = demo_frame(tasks);
        let samples: Vec<Duration> = (0..100)
            .map(|_| {
                let began = Instant::now();
                std::hint::black_box(scene::build(&capture));
                began.elapsed()
            })
            .collect();
        let widgets = scene::build(&capture).widgets.len();
        eprintln!(
            "scene build, {tasks} tasks, {} shapes, {widgets} widgets: p50 {:?}, p95 {:?}",
            leaf_shapes(&capture.shapes),
            percentile(samples.clone(), 0.5),
            percentile(samples, 0.95)
        );
    }
}
