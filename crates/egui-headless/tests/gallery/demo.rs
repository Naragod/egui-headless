//! The demo app's own scene at 640 by 480 with 40 tasks: its list reads as a list, rows
//! scrolled out of it are hidden rather than off screen, and its planted faults are flagged.

#[path = "../../examples/demo.rs"]
#[allow(dead_code, reason = "the test drives the app's frames, not its main")]
mod app;

use egui_headless::protocol::Format;
use egui_headless::scene::{self, Filter, FrameCapture, Scene};

fn demo(tasks: usize) -> Scene {
    let ctx = egui::Context::default();
    ctx.set_theme(egui::Theme::Light);
    let mut demo = app::Demo::default();
    demo.seed(tasks);
    let mut frame = eframe::Frame::_new_kittest();
    let size = egui::vec2(640.0, 480.0);
    let capture = FrameCapture::from_passes(&ctx, size, 3, None, |ui| {
        eframe::App::ui(&mut demo, ui, &mut frame)
    });
    scene::build(&capture)
}

#[test]
fn the_demo_list_reads_as_a_list() {
    let s = demo(40);
    let text = scene::write(&s, Format::Rows, &Filter::default());
    assert_eq!(s.viewports.len(), 1, "{text}");
    assert!(text.contains("more rows below the list at y"), "{text}");
    for f in s.flags.iter().filter(|f| f.kind == "OFFSCREEN") {
        let listed = f
            .refs
            .iter()
            .filter_map(|r| s.widget(r))
            .any(|w| w.viewport.is_some());
        assert!(
            !listed,
            "a row scrolled out of the list is no OFFSCREEN: {}",
            f.detail
        );
    }
}

#[test]
fn the_demo_flags_long_names_set_low_in_their_rows() {
    let s = demo(40);
    let low: Vec<&str> = s
        .flags
        .iter()
        .filter(|f| f.kind == "MISALIGNED")
        .filter_map(|f| f.refs.first().and_then(|r| s.widget(r)))
        .map(|w| w.name.as_str())
        .collect();
    let shown_long: Vec<&str> = s
        .widgets
        .iter()
        .filter(|w| !w.hidden && w.role == "label" && w.viewport.is_some() && w.name.len() > 30)
        .map(|w| w.name.as_str())
        .collect();
    assert!(!shown_long.is_empty());
    assert_eq!(low, shown_long);
}

#[test]
fn the_demo_flags_its_faint_footer() {
    let s = demo(5);
    assert!(
        s.flags
            .iter()
            .any(|f| f.kind == "LOW_CONTRAST" && f.detail.contains("Sam Torres")),
        "{:?}",
        s.flags
    );
}
