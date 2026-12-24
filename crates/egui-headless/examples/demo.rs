//! A small to-do app to try egui-headless on. Run it in a window with
//! `cargo run --example demo`, or off screen with `EGUI_HEADLESS=1`.
//!
//! It has a form, a list that scrolls, a help window, a drop target, a chart drawn with the
//! painter whose hover fades the other bars, tooltips, a hover card, a toast, a fade, and an
//! "Open file…" button that holds the UI thread for 4 s the way a native file dialog does. It
//! also carries planted faults for an agent to find: the open count includes done tasks, the
//! footer is too faint to read, the task boxes have no names, a long task name sits lower than
//! its row, and the Details hover is a wall of words. The `sheet` command opens a page whose
//! button a phone's keyboard covers, or, with `safe`, one that makes room for it.

use eframe::egui;
use serde_json::json;

const LISTS: [&str; 3] = ["Home", "Work", "Errands"];
const SAMPLES: [&str; 6] = [
    "Buy milk",
    "Call the bank about the card fee",
    "Renew passport",
    "Water plants",
    "Book dentist",
    "File the quarterly receipts for the home office",
];

struct Task {
    name: String,
    list: usize,
    urgent: bool,
    done: bool,
}

/// A page to write one note on, its button at the foot of the screen.
struct Sheet {
    note: String,
    saved: usize,
    /// Whether the button keeps clear of a phone's bars and keyboard.
    safe: bool,
}

impl Sheet {
    fn show(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("New note");
            ui.horizontal(|ui| {
                let label = ui.label("Note");
                ui.text_edit_singleline(&mut self.note)
                    .labelled_by(label.id);
            });
            ui.label(format!("notes saved: {}", self.saved));
        });
        // Planted fault: without `safe`, the button clears a phone's button bar alone.
        let foot = match self.safe {
            true => ui.ctx().content_rect().left_bottom(),
            false => ui.ctx().viewport_rect().left_bottom() - egui::vec2(0.0, 48.0),
        };
        let place =
            egui::Rect::from_min_size(foot + egui::vec2(8.0, -36.0), egui::vec2(120.0, 28.0));
        if ui.put(place, egui::Button::new("Save note")).clicked() {
            self.saved += 1;
        }
    }
}

#[derive(Default)]
pub struct Demo {
    draft: String,
    draft_list: usize,
    draft_urgent: bool,
    tasks: Vec<Task>,
    toast: Option<(String, f64)>,
    details: bool,
    help: bool,
    keys_seen: usize,
    dropped: Option<String>,
    sheet: Option<Sheet>,
}

impl Demo {
    /// A light theme, so the faint footer is a fault on every host.
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.set_theme(egui::Theme::Light);
        Self::default()
    }

    pub fn seed(&mut self, n: usize) {
        for i in 0..n {
            let round = i / SAMPLES.len();
            let base = SAMPLES[i % SAMPLES.len()];
            let name = match round {
                0 => base.to_owned(),
                _ => format!("{base} {}", round + 1),
            };
            self.tasks.push(Task {
                name,
                list: i % LISTS.len(),
                urgent: i % 5 == 0,
                done: i % 4 == 3,
            });
        }
    }

    fn add(&mut self, now: f64) {
        let name = std::mem::take(&mut self.draft).trim().to_owned();
        self.toast = Some((format!("Added: {name}"), now));
        self.tasks.push(Task {
            name,
            list: self.draft_list,
            urgent: self.draft_urgent,
            done: false,
        });
        self.draft_urgent = false;
    }

    fn form(&mut self, ui: &mut egui::Ui, now: f64) {
        ui.horizontal(|ui| {
            let label = ui.label("New task");
            let edit = ui
                .add(egui::TextEdit::singleline(&mut self.draft).desired_width(240.0))
                .labelled_by(label.id);
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.checkbox(&mut self.draft_urgent, "Urgent");
            egui::ComboBox::from_label("List")
                .selected_text(LISTS[self.draft_list])
                .show_ui(ui, |ui| {
                    for (i, name) in LISTS.iter().enumerate() {
                        ui.selectable_value(&mut self.draft_list, i, *name);
                    }
                });
            let ready = !self.draft.trim().is_empty();
            let add = ui.add_enabled(ready, egui::Button::new("Add")).clicked();
            if (add || enter) && ready {
                self.add(now);
            }
        });
    }

    fn list(&mut self, ui: &mut egui::Ui) {
        let mut remove = None;
        egui::ScrollArea::vertical()
            .max_height(220.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (i, task) in self.tasks.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut task.done, "");
                        let (mut rect, _) =
                            ui.allocate_exact_size(egui::vec2(260.0, 18.0), egui::Sense::hover());
                        // Planted fault: a long name sits 3 points below its row.
                        if task.name.len() > 30 {
                            rect = rect.translate(egui::vec2(0.0, 3.0));
                        }
                        let row = egui::UiBuilder::new()
                            .max_rect(rect)
                            .layout(egui::Layout::left_to_right(egui::Align::Center));
                        ui.scope_builder(row, |ui| {
                            ui.add(
                                egui::Label::new(task.name.as_str())
                                    .wrap_mode(egui::TextWrapMode::Extend),
                            )
                        });
                        ui.label(LISTS[task.list]);
                        if task.urgent {
                            ui.colored_label(egui::Color32::from_rgb(200, 60, 40), "urgent");
                        }
                        if ui.button("Delete").clicked() {
                            remove = Some(i);
                        }
                    });
                }
            });
        if let Some(i) = remove {
            self.tasks.remove(i);
        }
    }

    fn drop_target(&mut self, ui: &mut egui::Ui) {
        let hovering = ui.input(|i| !i.raw.hovered_files.is_empty());
        if let Some(file) = ui.input(|i| i.raw.dropped_files.first().cloned()) {
            let size = file.bytes().map_or_else(
                |e| format!("unreadable: {e}"),
                |b| format!("{} bytes", b.len()),
            );
            let name = file.path().file_name().map_or_else(
                || file.path().display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            self.dropped = Some(format!("Dropped: {name} ({size})"));
        }
        let stroke = match hovering {
            true => ui.visuals().selection.stroke,
            false => ui.visuals().widgets.noninteractive.bg_stroke,
        };
        egui::Frame::group(ui.style())
            .stroke(stroke)
            .show(ui, |ui| {
                ui.set_min_size(egui::vec2(260.0, 40.0));
                ui.label(self.dropped.as_deref().unwrap_or("Drop a file here"));
            });
    }

    /// Tasks per list as bars, drawn with the painter rather than widgets. Hovering a bar fades
    /// the others and shows its open and done counts.
    fn chart(&self, ui: &mut egui::Ui) {
        ui.label("Tasks by list");
        let (rect, hover) = ui.allocate_exact_size(egui::vec2(260.0, 90.0), egui::Sense::hover());
        let painter = ui.painter_at(rect);
        let counts = LISTS.map(|_| 0usize);
        let counts = self.tasks.iter().fold(counts, |mut c, t| {
            c[t.list] += 1;
            c
        });
        let most = counts.iter().copied().max().unwrap_or(0).max(1) as f32;
        let slot = rect.width() / LISTS.len() as f32;
        let picked = hover
            .hover_pos()
            .map(|p| (((p.x - rect.left()) / slot) as usize).min(LISTS.len() - 1));
        for (i, (name, count)) in LISTS.iter().zip(counts).enumerate() {
            let fade = match picked {
                Some(p) if p != i => 0.3,
                _ => 1.0,
            };
            let left = rect.left() + slot * i as f32 + 10.0;
            let height = (rect.height() - 20.0) * count as f32 / most;
            let bar = egui::Rect::from_min_max(
                egui::pos2(left, rect.bottom() - 18.0 - height),
                egui::pos2(left + slot - 20.0, rect.bottom() - 18.0),
            );
            painter.rect_filled(
                bar,
                2.0,
                ui.visuals().selection.bg_fill.gamma_multiply(fade),
            );
            painter.text(
                egui::pos2(bar.center().x, rect.bottom()),
                egui::Align2::CENTER_BOTTOM,
                format!("{name} {count}"),
                egui::FontId::proportional(12.0),
                ui.visuals().text_color().gamma_multiply(fade),
            );
        }
        if let Some(p) = picked {
            let done = self.tasks.iter().filter(|t| t.list == p && t.done).count();
            hover.on_hover_ui(|ui| {
                ui.label(LISTS[p]);
                egui::Grid::new("chart tip").show(ui, |ui| {
                    ui.label("Open");
                    ui.label((counts[p] - done).to_string());
                    ui.end_row();
                    ui.label("Done");
                    ui.label(done.to_string());
                    ui.end_row();
                });
            });
        }
    }

    fn help_window(&mut self, ui: &mut egui::Ui) {
        let mut open = self.help;
        egui::Window::new("Help")
            .open(&mut open)
            .default_pos([700.0, 120.0])
            .resizable(false)
            .show(ui.ctx(), |ui| {
                ui.label("Type a task and press Enter or Add.");
                ui.label("Tick a box when a task is done.");
                // Each key row is one button that draws its action and its key apart.
                for (what, key) in [("Add a task", "Enter"), ("Next field", "Tab")] {
                    let row = egui::Button::new((what, egui::Atom::grow(), key));
                    ui.add(row.min_size(egui::vec2(220.0, 0.0)));
                }
                if ui.button("Close").clicked() {
                    self.help = false;
                }
            });
        self.help &= open;
    }
}

impl eframe::App for Demo {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.keys_seen += raw
            .events
            .iter()
            .filter(|e| matches!(e, egui::Event::Key { pressed: true, .. }))
            .count();
    }

    /// Everything sits in the part of the screen a phone's bars and keyboard leave.
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let safe = egui::UiBuilder::new().max_rect(ui.ctx().content_rect());
        ui.scope_builder(safe, |ui| match &mut self.sheet {
            Some(sheet) => sheet.show(ui),
            None => self.page(ui),
        });
    }
}

impl Demo {
    fn page(&mut self, ui: &mut egui::Ui) {
        let now = ui.input(|i| i.time);
        egui::Panel::bottom("footer").show(ui, |ui| {
            // Planted fault: the footer is too faint to read.
            ui.label(
                egui::RichText::new("v0.1 · offline · Sam Torres")
                    .color(egui::Color32::from_gray(205)),
            );
        });
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Tasks");
                let help = ui
                    .button("Help")
                    .on_hover_text("Opens a short guide to the app");
                if help.clicked() {
                    self.help = true;
                }
                let open = ui.button("Open file…");
                if open.hovered() {
                    open_card(ui, open.rect);
                }
                if open.clicked() {
                    // Stands in for a native file dialog, which holds the UI thread.
                    std::thread::sleep(std::time::Duration::from_secs(4));
                }
            });
            self.form(ui, now);
            // Planted fault: this counts every task, done or not.
            ui.label(format!("{} open", self.tasks.len()));
            ui.separator();
            self.list(ui);
            ui.separator();
            ui.horizontal(|ui| {
                ui.vertical(|ui| self.drop_target(ui));
                ui.vertical(|ui| self.chart(ui));
            });
            let details = match self.details {
                true => "Hide details",
                false => "Details",
            };
            // Planted fault: this hover is a wall of words.
            let tip = "Shows more about each task, like when you added it, which list it sits \
                on, and whether it is urgent. Click it again to hide the details.";
            if ui.button(details).on_hover_text(tip).clicked() {
                self.details = !self.details;
            }
            let open =
                ui.ctx()
                    .animate_bool_with_time(egui::Id::unique("details"), self.details, 0.4);
            ui.label(format!("details open {open:.2}"));
            ui.label(format!("keys seen: {}", self.keys_seen));
            if let Some((text, at)) = &self.toast
                && now - at < 1.2
            {
                ui.label(egui::RichText::new(text.as_str()).strong());
                ui.ctx().request_repaint();
            }
        });
        self.help_window(ui);
    }
}

/// A hover card drawn as its own area on the tooltip order, as apps draw rich hovers. Unlike
/// egui's tooltips it takes the pointer, and it lies over the form below the button.
fn open_card(ui: &egui::Ui, below: egui::Rect) {
    egui::Area::new(egui::Id::unique("open card"))
        .order(egui::Order::Tooltip)
        .fixed_pos(below.left_bottom() + egui::vec2(0.0, 4.0))
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(240.0);
                ui.label("Opens a file of tasks.");
                ui.label("Holds the app 4 s, like a file dialog.");
            });
        });
}

pub fn main() -> eframe::Result {
    if egui_headless::wanted() {
        return egui_headless::app("demo", Demo::new)
            .command(
                "seed",
                "Add n sample tasks (default 5); every fourth is done",
                |app: &mut Demo, args| {
                    let n = args["n"].as_u64().unwrap_or(5);
                    anyhow::ensure!(n <= 10_000, "n must be at most 10000; got {n}");
                    app.seed(n as usize);
                    Ok(json!({ "tasks": app.tasks.len() }))
                },
            )
            .command("clear", "Remove every task", |app: &mut Demo, _| {
                app.tasks.clear();
                Ok(json!({ "tasks": 0 }))
            })
            .command(
                "sheet",
                "Open the note page; its button hides under a phone's keyboard unless safe is true",
                |app: &mut Demo, args| {
                    let safe = args["safe"].as_bool().unwrap_or(false);
                    app.sheet = Some(Sheet {
                        note: String::new(),
                        saved: 0,
                        safe,
                    });
                    Ok(json!({ "safe": safe }))
                },
            )
            .knows_safe_area()
            .run();
    }
    eframe::run_native(
        "demo",
        eframe::NativeOptions::default(),
        Box::new(|cc| Ok(Box::new(Demo::new(cc)))),
    )
}
