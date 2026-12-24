//! Scene time against its budgets at 3,000 shapes: build, write rows, and diff each under
//! 2 ms. The long list also times `find`.
//!
//! `cargo bench -p egui-headless --bench scene`

#[path = "../examples/demo.rs"]
#[allow(dead_code)]
mod demo;

use criterion::{Criterion, criterion_group, criterion_main};
use egui::{Button, Color32, Label, Rect, RichText, ScrollArea, UiBuilder, Vec2, pos2, vec2};
use egui_headless::protocol::Format;
use egui_headless::scene::{self, Cover, CoverKind, Filter, FrameCapture};

fn capture(size: Vec2, app: impl FnMut(&mut egui::Ui)) -> FrameCapture {
    FrameCapture::from_passes(&egui::Context::default(), size, 3, None, app)
}

/// Leaf shapes the dense table paints: 750 cells of a fill, a label, and a button's fill and
/// words.
const DENSE_SHAPES: usize = 3_000;

/// A dense table on a large window: every cell a fill, a label, and a button, all on screen.
/// `done` renames one cell, as an action might.
fn dense_table(done: bool) -> FrameCapture {
    capture(vec2(1600.0, 1200.0), move |ui| {
        for row in 0..75 {
            for col in 0..10 {
                let at = pos2(col as f32 * 160.0, row as f32 * 16.0);
                ui.painter().rect_filled(
                    Rect::from_min_size(at, vec2(150.0, 15.0)),
                    0.0,
                    Color32::from_gray(240),
                );
                let mut cell = ui.new_child(
                    UiBuilder::new().max_rect(Rect::from_min_size(at, vec2(80.0, 15.0))),
                );
                let words = match done && row == 0 && col == 0 {
                    true => "done".to_owned(),
                    false => format!("r{row} c{col}"),
                };
                cell.add(Label::new(RichText::new(words).size(10.0)));
                ui.put(
                    Rect::from_min_size(at + vec2(84.0, 0.0), vec2(60.0, 15.0)),
                    Button::new(RichText::new("Open").size(10.0)),
                );
            }
        }
    })
}

/// A long scrolled list: most rows are out of view, so egui paints few shapes.
fn long_list() -> FrameCapture {
    capture(vec2(1280.0, 800.0), |ui| {
        ScrollArea::vertical().show(ui, |ui| {
            for i in 0..430 {
                ui.horizontal(|ui| {
                    let mut done = i % 3 == 0;
                    ui.checkbox(&mut done, "");
                    ui.label(format!("Task number {i}"));
                    let _ = ui.button("Delete");
                });
            }
        });
    })
}

/// The demo app with `tasks` rows.
fn demo_app(tasks: usize) -> FrameCapture {
    let mut demo = demo::Demo::default();
    demo.seed(tasks);
    let mut frame = eframe::Frame::_new_kittest();
    capture(vec2(1280.0, 800.0), move |ui| {
        eframe::App::ui(&mut demo, ui, &mut frame)
    })
}

/// `frame` with a keyboard over its lower half.
fn under_a_keyboard(frame: FrameCapture) -> FrameCapture {
    let window = Rect::from_min_size(egui::Pos2::ZERO, frame.size);
    let keyboard = Cover {
        kind: CoverKind::Keyboard,
        rect: window.with_min_y(window.center().y),
        read: true,
    };
    FrameCapture {
        covers: vec![keyboard],
        ..frame
    }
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

fn bench(c: &mut Criterion) {
    let table = dense_table(false);
    let leaves = leaf_shapes(&table.shapes);
    assert!(
        (DENSE_SHAPES..DENSE_SHAPES + 50).contains(&leaves),
        "the dense table paints {leaves} shapes, not about {DENSE_SHAPES}"
    );
    let (before, after) = (scene::build(&table), scene::build(&dense_table(true)));
    c.bench_function("diff/dense_table", |b| {
        b.iter(|| scene::diff(std::hint::black_box(&before), std::hint::black_box(&after)))
    });
    let list = long_list();
    let s = scene::build(&list);
    c.bench_function("find/long_list", |b| {
        b.iter(|| scene::find(std::hint::black_box(&s), "Task number 400"))
    });
    let frames = [
        ("dense_table", table),
        ("long_list", list),
        ("covered_table", under_a_keyboard(dense_table(false))),
        ("covered_list", under_a_keyboard(long_list())),
        ("demo_20_tasks", demo_app(20)),
        ("demo_300_tasks", demo_app(300)),
    ];
    for (name, frame) in frames {
        let s = scene::build(&frame);
        println!(
            "{name}: {} leaf shapes, {} texts, {} fills, {} widgets",
            leaf_shapes(&frame.shapes),
            s.texts.len(),
            s.fills.len(),
            s.widgets.len()
        );
        c.bench_function(&format!("build/{name}"), |b| {
            b.iter(|| scene::build(std::hint::black_box(&frame)))
        });
        c.bench_function(&format!("rows/{name}"), |b| {
            b.iter(|| scene::write(std::hint::black_box(&s), Format::Rows, &Filter::default()))
        });
    }
}

criterion_group!(benches, bench);
criterion_main!(benches);
