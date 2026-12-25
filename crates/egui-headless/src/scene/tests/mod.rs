//! Tests of the whole scene, by what they read.

mod covers;
mod edges;
mod find;
mod flags;
mod focus;
mod formats;
mod json;
mod lists;
mod names;
mod paint;
mod refs;
mod targets;
mod tooltips;

use super::*;
use crate::protocol::Format;
use egui::{
    Align, Button, Color32, Label, Layout, Pos2, RichText, ScrollArea, Sense, TextWrapMode,
    UiBuilder, Window, pos2, vec2,
};
use std::collections::HashMap;

const SIZE: Vec2 = vec2(400.0, 300.0);

/// Run `app` for a few passes, as a window would, and capture the last frame.
fn capture(size: Vec2, app: impl FnMut(&mut egui::Ui)) -> FrameCapture {
    FrameCapture::from_passes(&egui::Context::default(), size, 3, None, app)
}

fn scene(app: impl FnMut(&mut egui::Ui)) -> Scene {
    build(&capture(SIZE, app))
}

fn rows(s: &Scene) -> String {
    rows_in(s, Filter::default())
}

fn rows_in(s: &Scene, filter: Filter) -> String {
    write(s, Format::Rows, &filter)
}

/// The flags of one kind, as severity and detail.
fn kinds(s: &Scene, kind: &str) -> Vec<(Severity, String)> {
    s.flags
        .iter()
        .filter(|f| f.kind == kind)
        .map(|f| (f.severity, f.detail.clone()))
        .collect()
}

fn named<'a>(s: &'a Scene, name: &str) -> &'a Widget {
    let found = s.widgets.iter().find(|w| w.name == name);
    found.unwrap_or_else(|| panic!("no {name:?} in\n{}", rows(s)))
}

fn put_label(ui: &mut egui::Ui, rect: Rect, label: Label) {
    put(ui, rect, Layout::left_to_right(Align::Center), label);
}

fn put(ui: &mut egui::Ui, rect: Rect, layout: Layout, label: Label) {
    ui.new_child(UiBuilder::new().max_rect(rect).layout(layout))
        .add(label);
}

fn at(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

fn page_bg(ui: &mut egui::Ui, color: Color32) {
    ui.painter()
        .rect_filled(Rect::from_min_size(Pos2::ZERO, SIZE), 0.0, color);
}

fn truncated(width: f32) -> Scene {
    scene(move |ui| {
        put_label(
            ui,
            at(20.0, 20.0, width, 22.0),
            Label::new("Saint-Hubert Rôtisserie Express Plateau").truncate(),
        )
    })
}

/// Two 15 pt tall labels, the second reaching `depth` points up into the first.
fn two_labels(depth: f32) -> Scene {
    scene(move |ui| {
        put_label(ui, at(20.0, 20.0, 200.0, 20.0), Label::new("Groceries"));
        put_label(
            ui,
            at(40.0, 35.0 - depth, 200.0, 20.0),
            Label::new("$288.10"),
        );
    })
}

const NAVY: Color32 = Color32::from_rgb(20, 40, 90);

/// Words drawn centred at `p` with the painter.
fn words_at(ui: &egui::Ui, p: Pos2, text: &str, color: Color32) {
    ui.painter().text(
        p,
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(14.0),
        color,
    );
}

/// The words a LOW_CONTRAST flag names, on a white page with `draw` on it.
fn faint(draw: impl Fn(&mut egui::Ui) + 'static) -> Vec<String> {
    let s = scene(move |ui| {
        page_bg(ui, Color32::WHITE);
        draw(ui);
    });
    kinds(&s, "LOW_CONTRAST")
        .into_iter()
        .map(|(_, d)| d)
        .collect()
}

fn export_at(x: f32) -> Scene {
    scene(move |ui| {
        ui.put(at(x, 20.0, 84.0, 24.0), Button::new("Export"));
    })
}

fn task_list(tasks: &[&'static str]) -> Scene {
    let tasks = tasks.to_vec();
    scene(move |ui| {
        for t in &tasks {
            ui.horizontal(|ui| {
                ui.label(*t);
                let _ = ui.button("Delete");
            });
        }
    })
}

/// The ref of the clickable widget with `name`.
fn ref_of(s: &Scene, name: &str) -> String {
    s.widgets
        .iter()
        .find(|w| w.clickable && w.name == name)
        .map(|w| w.r#ref.clone())
        .unwrap_or_default()
}

fn long_list() -> Scene {
    scene(|ui| {
        ui.label("Tasks");
        ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
            for i in 0..50 {
                ui.horizontal(|ui| {
                    ui.label(format!("Task {i}"));
                    let _ = ui.button("Delete");
                });
            }
        });
        ui.label("Footer");
    })
}

fn task_rows(ui: &mut egui::Ui, n: usize) {
    for i in 0..n {
        ui.horizontal(|ui| {
            ui.label(format!("Task {i}"));
            let _ = ui.button("Delete");
        });
    }
}

/// The notes a read prints for rows out of view.
fn notes(s: &Scene) -> Vec<String> {
    rows(s)
        .lines()
        .filter(|l| l.starts_with('('))
        .map(str::to_owned)
        .collect()
}

/// Three Delete buttons, the one on row `focused` holding keyboard focus.
fn focus_on(focused: Option<usize>) -> Scene {
    scene(move |ui| {
        for i in 0..3 {
            ui.horizontal(|ui| {
                ui.label(format!("Task {i}"));
                let delete = ui.button("Delete");
                if Some(i) == focused {
                    ui.memory_mut(|m| m.request_focus(delete.id));
                }
            });
        }
    })
}

fn numbered(mut s: Scene, number: u64) -> Scene {
    s.header.number = number;
    s
}

/// Paints a dot on two layers of `order` that no area lists, as an app's own painter layers
/// do: egui joins such layers in no set order.
fn unlisted_layers(ctx: &egui::Context, order: egui::Order) {
    for (x, name) in [(0.0, "focus ring"), (8.0, "toast")] {
        ctx.layer_painter(egui::LayerId::new(order, egui::Id::unique(name)))
            .rect_filled(at(x, 290.0, 4.0, 4.0), 0.0, Color32::RED);
    }
}

/// Two bars drawn with the painter, the pointer on the first, and a card on the tooltip
/// order at `card`.
fn bar_card_at(card: Pos2) -> Scene {
    let mut frame = capture(SIZE, move |ui| {
        page_bg(ui, Color32::WHITE);
        let blue = Color32::from_rgb(40, 90, 160);
        ui.painter()
            .rect_filled(at(20.0, 100.0, 40.0, 80.0), 0.0, blue);
        ui.painter()
            .rect_filled(at(200.0, 100.0, 40.0, 80.0), 0.0, blue);
        egui::Area::new(egui::Id::unique("card"))
            .order(egui::Order::Tooltip)
            .interactable(false)
            .fixed_pos(card)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_min_size(vec2(60.0, 60.0));
                    ui.label("Rent");
                });
            });
    });
    frame.hover = Some(pos2(40.0, 140.0));
    build(&frame)
}
