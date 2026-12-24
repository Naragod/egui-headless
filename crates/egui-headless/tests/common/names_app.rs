//! An app to act on by name: twins, a button far down a list, one turned off, one under a
//! dialog, fields with and without a name, and words that come and go on their own time.

use eframe::egui;
use serde_json::json;
use std::time::{Duration, Instant};

/// How long work a click starts takes to show.
const SLOW: Duration = Duration::from_millis(300);
/// How long a toast shows, and how long a dropped row takes to go.
const TOAST: Duration = Duration::from_secs(1);

#[derive(Default)]
struct Names {
    last: String,
    note: String,
    bare: String,
    amount: f32,
    twins: usize,
    /// When the click that brings the late button, or the one that drops a row, came.
    late: Option<Instant>,
    dropped: Option<Instant>,
    toast: Option<Instant>,
    dialog: bool,
    spins: bool,
    reports: bool,
}

/// Whether `since` is at least `wait` ago. Until it is, the app asks for frames, or for one
/// when it will be, as work that says nothing until it is done does.
fn passed(ctx: &egui::Context, since: Option<Instant>, wait: Duration, silent: bool) -> bool {
    let Some(since) = since else {
        return false;
    };
    let left = wait.saturating_sub(since.elapsed());
    match (left.is_zero(), silent) {
        (true, _) => {}
        (false, true) => ctx.request_repaint_after(left),
        (false, false) => ctx.request_repaint(),
    }
    left.is_zero()
}

impl Names {
    fn press(&mut self, ui: &mut egui::Ui, name: &str) -> egui::Response {
        let press = ui.button(name);
        if press.clicked() {
            self.last = name.to_owned();
        }
        press
    }

    fn fields(&mut self, ui: &mut egui::Ui) {
        ui.add(egui::TextEdit::singleline(&mut self.note).hint_text("Add a note"));
        ui.horizontal(|ui| {
            ui.label("Nickname");
            ui.text_edit_singleline(&mut self.bare);
        });
        ui.add(egui::DragValue::new(&mut self.amount).prefix("Amount "));
    }

    fn slow_things(&mut self, ui: &mut egui::Ui) {
        if ui.button("Bring late").clicked() {
            self.late = Some(Instant::now());
        }
        self.press(ui, "Send as draft");
        if passed(ui.ctx(), self.late, SLOW, false) {
            self.press(ui, "Send");
        }
        if ui.button("Drop row").clicked() {
            self.dropped = Some(Instant::now());
        }
        if !passed(ui.ctx(), self.dropped, TOAST, true) {
            ui.label("Buy milk");
        }
        if ui.button("Toast").clicked() {
            self.toast = Some(Instant::now());
        }
        if self.toast.is_some() && !passed(ui.ctx(), self.toast, TOAST, false) {
            ui.label("Saved it");
        }
    }

    /// A button laid out and never drawn, like one shown on hover.
    fn undrawn(&mut self, ui: &mut egui::Ui) {
        ui.scope(|ui| {
            ui.set_opacity(0.0);
            let _ = ui.button("Unseen");
        });
    }

    fn lists(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical()
            .id_salt("long")
            .max_height(60.0)
            .show(ui, |ui| {
                for i in 0..12 {
                    ui.label(format!("Line {i}"));
                }
                self.press(ui, "Far down");
            });
        // Ten rows with room for a few, so the last are never laid out.
        egui::ScrollArea::vertical()
            .id_salt("lazy")
            .max_height(130.0)
            .show_rows(ui, 18.0, 10, |ui, rows| {
                for i in rows {
                    ui.label(format!("Item {i}"));
                }
            });
    }
}

impl eframe::App for Names {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.label(format!("last {}", self.last));
            ui.label("12 open");
            for _ in 0..self.twins {
                self.press(ui, "Twin");
            }
            ui.horizontal(|ui| {
                self.press(ui, "Reports");
                ui.checkbox(&mut self.reports, "Reports");
            });
            ui.add_enabled_ui(false, |ui| {
                ui.label("Locked");
                ui.button("Locked")
            });
            self.press(ui, "Tipped").on_hover_text("A tip");
            self.fields(ui);
            self.slow_things(ui);
            self.press(ui, "Delete 10");
            self.undrawn(ui);
            self.lists(ui);
            if self.spins {
                ui.spinner();
            }
        });
        if self.dialog {
            egui::Modal::new(egui::Id::unique("ask")).show(ui.ctx(), |ui| {
                ui.label("Sure?");
                if ui.button("Close it").clicked() {
                    self.dialog = false;
                }
            });
        }
    }
}

pub fn main() -> eframe::Result {
    egui_headless::app("names", |_| Names::default())
        .command("twins", "Show n buttons with one name", |app, args| {
            app.twins = args["n"].as_u64().unwrap_or(0) as usize;
            Ok(json!(null))
        })
        .command("dialog", "Open a dialog over the page", |app, _| {
            app.dialog = true;
            Ok(json!(null))
        })
        .command("spin", "Show a spinner that never stops", |app, _| {
            app.spins = true;
            Ok(json!(null))
        })
        .run()
}
