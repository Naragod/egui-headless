//! A side rail whose list clips a text field at its bottom edge, the way a filter field sits
//! half under a panel's edge, a field that takes no clicks, two buttons that read alike, one
//! that slides words over a slow second, and one that turns words pale.

use eframe::egui;
use serde_json::json;

#[derive(Default)]
pub struct Edge {
    filter: String,
    locked: String,
    twins_clicked: u32,
    slid: bool,
    pale: bool,
    /// How far down the list the field sits, in points.
    drop: f32,
}

impl eframe::App for Edge {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::left("rail").show(ui, |ui| {
            ui.label(format!("filter {}", self.filter));
            egui::ScrollArea::vertical()
                .max_height(100.0)
                .show(ui, |ui| {
                    ui.add_space(self.drop);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.filter).hint_text("Filter by text"),
                    );
                    ui.add_space(300.0);
                });
        });
        egui::CentralPanel::default().show(ui, |ui| {
            // Clear of a phone's status bar.
            ui.add_space(28.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.locked)
                    .hint_text("Locked")
                    .interactive(false),
            );
            for _ in 0..2 {
                self.twins_clicked += u32::from(ui.button("Twin").clicked());
            }
            ui.label(format!("twins clicked: {}", self.twins_clicked));
            self.slid |= ui.button("Slide").clicked();
            let by = match self.slid {
                true => 8.0,
                false => 0.0,
            };
            let by = ui
                .ctx()
                .animate_value_with_time(ui.scope_id().with("slide"), by, 0.8);
            ui.horizontal(|ui| {
                ui.add_space(by);
                ui.label("Sliding words");
            });
            self.pale |= ui.button("Pale").clicked();
            let color = match self.pale {
                true => ui.visuals().widgets.noninteractive.bg_stroke.color,
                false => ui.visuals().text_color(),
            };
            ui.colored_label(color, "Some words");
        });
    }
}

pub fn main() -> eframe::Result {
    egui_headless::app("edge", |_| Edge::default())
        .command(
            "drop",
            "Move the field this many points down the list",
            |e: &mut Edge, args| {
                e.drop = args["points"].as_f64().unwrap_or(0.0) as f32;
                Ok(json!({ "drop": e.drop }))
            },
        )
        .run()
}
