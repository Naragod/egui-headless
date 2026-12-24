//! An app that fills a phone's screen, laid out in what egui says is safe: two fields near
//! the top, one low enough for the keyboard to cover, a button that hangs half over the
//! button bar, a button pinned to the bottom, and a list on demand. It counts what it gets.

use eframe::egui;
use egui::{Rect, pos2, vec2};
use serde_json::json;

/// Set, the app says it knows the safe area.
pub const TOLD_ENV: &str = "EGUI_HEADLESS_TEST_TOLD";
/// Points the app's own input hook keeps clear at the top on every frame, when set.
pub const OWN_TOP_ENV: &str = "EGUI_HEADLESS_TEST_OWN_TOP";

struct List {
    top: f32,
    height: f32,
    rows: usize,
}

struct BarsApp {
    ctx: egui::Context,
    fields: [String; 3],
    half: usize,
    saved: usize,
    picked: usize,
    backs: usize,
    /// How far down the last press landed.
    pressed: f32,
    /// Frames that saw the keyboard come up.
    rises: usize,
    was_up: bool,
    own_top: Option<f32>,
    list: Option<List>,
    /// How far down a window lies over the page, once open.
    window: Option<f32>,
    /// The low field takes no input.
    locked: bool,
}

/// Each field, and how far down it sits.
const FIELDS: [(&str, f32); 3] = [("Name", 100.0), ("City", 140.0), ("Low", 600.0)];

impl BarsApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.set_theme(egui::Theme::Light);
        Self {
            ctx: cc.egui_ctx.clone(),
            fields: Default::default(),
            half: 0,
            saved: 0,
            picked: 0,
            backs: 0,
            pressed: 0.0,
            rises: 0,
            was_up: false,
            own_top: std::env::var(OWN_TOP_ENV).ok().and_then(|v| v.parse().ok()),
            list: None,
            window: None,
            locked: false,
        }
    }

    fn page(&mut self, ui: &mut egui::Ui, area: Rect) {
        let row = |y: f32, w: f32, h: f32| Rect::from_min_size(pos2(40.0, y), vec2(w, h));
        for ((name, y), text) in FIELDS.iter().zip(&mut self.fields) {
            let field = egui::TextEdit::singleline(text)
                .hint_text(*name)
                .interactive(*name != "Low" || !self.locked);
            ui.put(row(*y, 150.0, 20.0), field);
        }
        let half = Rect::from_min_size(pos2(250.0, 712.0), vec2(60.0, 40.0));
        self.half += usize::from(ui.put(half, egui::Button::new("Half")).clicked());
        if let Some(list) = &self.list {
            let place = row(list.top, 280.0, list.height);
            ui.scope_builder(egui::UiBuilder::new().max_rect(place), |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for i in 0..list.rows {
                            self.picked += usize::from(ui.button(format!("Row {i}")).clicked());
                        }
                    });
            });
        }
        let save = row(area.bottom() - 28.0, 60.0, 20.0);
        self.saved += usize::from(ui.put(save, egui::Button::new("Save")).clicked());
    }

    fn facts(&self) -> serde_json::Value {
        let room = self.ctx.content_rect();
        json!({
            "half": self.half,
            "typed": self.fields,
            "saved": self.saved,
            "picked": self.picked,
            "backs": self.backs,
            "pressed": self.pressed,
            "rises": self.rises,
            "keyboard_up": egui_headless::keyboard_up(&self.ctx),
            "room": [room.min.x, room.min.y, room.max.x, room.max.y],
            "scale": self.ctx.pixels_per_point(),
        })
    }
}

impl eframe::App for BarsApp {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if let Some(top) = self.own_top {
            let own = egui::epaint::MarginF32 {
                top,
                ..Default::default()
            };
            raw.safe_area_insets = Some(egui::SafeAreaInsets(own));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let up = egui_headless::keyboard_up(ui.ctx());
        self.rises += usize::from(up && !self.was_up);
        self.was_up = up;
        self.backs += ui.input(|i| i.num_presses(egui::Key::BrowserBack));
        if let Some(at) = ui.input(|i| i.pointer.press_origin()) {
            self.pressed = at.y;
        }
        let area = ui.ctx().content_rect();
        ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
            ui.set_clip_rect(area);
            self.page(ui, area);
        });
        if let Some(top) = self.window {
            let over = egui::Window::new("Over").fixed_pos([20.0, top]);
            over.show(ui.ctx(), |ui| {
                ui.set_min_size(vec2(200.0, 60.0));
                ui.label("A window over the page");
            });
        }
    }
}

pub fn main() -> eframe::Result {
    let app = egui_headless::app("bars", BarsApp::new)
        .command("facts", "What the app counted", |a: &mut BarsApp, _| {
            Ok(a.facts())
        })
        .command(
            "list",
            "Show a list of buttons: top and height in points, and rows",
            |a: &mut BarsApp, args| {
                let points = |name: &str| args[name].as_f64().unwrap_or(0.0) as f32;
                a.list = Some(List {
                    top: points("top"),
                    height: points("height"),
                    rows: args["rows"].as_u64().unwrap_or(0) as usize,
                });
                Ok(json!({}))
            },
        )
        .command(
            "window",
            "Open a window over the page: top in points",
            |a: &mut BarsApp, args| {
                a.window = args["top"].as_f64().map(|top| top as f32);
                Ok(json!({}))
            },
        )
        .command(
            "lock",
            "Make the low field take no input",
            |a: &mut BarsApp, _| {
                a.locked = true;
                Ok(json!({}))
            },
        )
        .command(
            "zoom",
            "Set the app's zoom factor",
            |a: &mut BarsApp, args| {
                a.ctx
                    .set_zoom_factor(args["factor"].as_f64().unwrap_or(1.0) as f32);
                Ok(json!({}))
            },
        )
        .command(
            "forget",
            "Clear what egui keeps for the app",
            |a: &mut BarsApp, _| {
                a.ctx.data_mut(|d| d.clear());
                Ok(json!({}))
            },
        );
    match std::env::var_os(TOLD_ENV) {
        Some(_) => app.knows_safe_area().run(),
        None => app.run(),
    }
}
