//! A tiny app that reports on the runner from the inside: a slow fade, a key counter in its
//! raw input hook, an output hook counter, its own theme and style, a late repaint request,
//! panics on demand, a button that holds the UI thread until a file appears, and buttons
//! that open a link, copy, and send window commands, a button under a box that takes its
//! clicks, two lists that take clicks, one with room to spare and one full of words, a
//! card on the tooltip order that opens over a button, slow frames on demand, and a chart
//! drawn with the painter on one named box, and on demand an image, a slow start, and a window
//! title sent on every frame. Its touch page, a command away, holds what a finger
//! acts on; see [`TouchPage`].

use eframe::egui;
use serde_json::json;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::touch_page::TouchPage;

/// The file whose arrival ends the hold that the Hold button starts.
pub const RELEASE_ENV: &str = "EGUI_HEADLESS_PROBE_RELEASE";
/// The smallest window the app's viewport allows, `WIDTHxHEIGHT`, when set.
pub const MIN_SIZE_ENV: &str = "EGUI_HEADLESS_PROBE_MIN_SIZE";
/// Milliseconds each frame holds the UI thread, when set: a busy machine's slow frame.
pub const FRAME_MS_ENV: &str = "EGUI_HEADLESS_PROBE_FRAME_MS";

/// The middle of the image the app draws once asked for.
pub const IMAGE_AT: egui::Pos2 = egui::pos2(1000.0, 400.0);
/// Milliseconds the app takes to build, when set.
pub const BUILD_MS_ENV: &str = "EGUI_HEADLESS_PROBE_BUILD_MS";

/// The time in milliseconds that a variable holds, or none.
fn time_in(var: &str) -> Duration {
    std::env::var(var)
        .ok()
        .and_then(|v| v.parse().ok())
        .map_or(Duration::ZERO, Duration::from_millis)
}

pub struct Probe {
    ctx: egui::Context,
    fade: bool,
    keys: usize,
    outputs: usize,
    bumps: usize,
    pressed: String,
    /// The keys held with the last J pressed: `ctrl`, or `cmd` on a Mac.
    held: &'static str,
    release: Option<PathBuf>,
    /// When a background thread asked for a repaint, and when a frame first saw it.
    woke: Arc<Mutex<Option<Instant>>>,
    seen: Option<Instant>,
    frame: Duration,
    /// The pixels across an image that every frame loads, draws, and drops, once asked for.
    image: Option<usize>,
    /// Whether every frame sends the window its title.
    titled: bool,
    /// The touch page, once the app shows it in place of the first.
    touch: Option<TouchPage>,
    /// The name, type, and backend of what draws the app, once a frame has run.
    renderer: serde_json::Value,
}

impl Probe {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        std::thread::sleep(time_in(BUILD_MS_ENV));
        cc.egui_ctx.set_theme(egui::Theme::Light);
        cc.egui_ctx.all_styles_mut(|s| {
            s.visuals.panel_fill = egui::Color32::from_rgb(250, 240, 200);
            s.spacing.item_spacing = egui::vec2(13.0, 7.0);
        });
        Self {
            ctx: cc.egui_ctx.clone(),
            fade: false,
            keys: 0,
            outputs: 0,
            bumps: 0,
            pressed: "nothing".into(),
            held: "none",
            release: std::env::var_os(RELEASE_ENV).map(PathBuf::from),
            frame: time_in(FRAME_MS_ENV),
            image: None,
            titled: false,
            woke: Arc::default(),
            seen: None,
            touch: None,
            renderer: json!(null),
        }
    }

    fn style(&self) -> serde_json::Value {
        let style = self.ctx.global_style();
        let fill = style.visuals.panel_fill;
        json!({
            "panel_fill": [fill.r(), fill.g(), fill.b()],
            "item_spacing": [style.spacing.item_spacing.x, style.spacing.item_spacing.y],
            "theme": format!("{:?}", self.ctx.theme()),
            "os": format!("{:?}", self.ctx.os()),
        })
    }

    /// The app's Command J shortcut as it reads on this system, and the key J came with.
    fn shortcut(&self) -> String {
        let shortcut = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::J);
        format!("{} got {}", self.ctx.format_shortcut(&shortcut), self.held)
    }

    fn repaint_later(&self) {
        let (woke, ctx) = (Arc::clone(&self.woke), self.ctx.clone());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            *woke.lock().expect("woke") = Some(Instant::now());
            ctx.request_repaint();
        });
    }

    /// Holds the UI thread, as a native dialog does, until the release file appears.
    fn hold(&self) {
        let Some(release) = &self.release else {
            return;
        };
        while !release.exists() {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn note_press(&mut self, ui: &egui::Ui, press: &egui::Response) {
        let which = match (
            press.clicked(),
            press.secondary_clicked(),
            press.middle_clicked(),
        ) {
            (true, _, _) => "primary",
            (_, true, _) => "secondary",
            (_, _, true) => "middle",
            _ => return,
        };
        let shift = if ui.input(|i| i.modifiers.shift) {
            " shift"
        } else {
            ""
        };
        self.pressed = format!("{which}{shift}");
    }

    /// A list `height` tall that takes clicks on its own room, holding rows of plain words a
    /// row apart, which egui lets the reader select, so a click on them is theirs, not the
    /// list's.
    fn list(&mut self, ui: &mut egui::Ui, name: &str, height: f32, rows: &[&str]) {
        let (rect, list) = ui.allocate_exact_size(egui::vec2(220.0, height), egui::Sense::click());
        list.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::List, true, name));
        for (i, row) in rows.iter().enumerate() {
            let at = egui::Rect::from_min_size(
                rect.min + egui::vec2(0.0, 15.0 * i as f32),
                egui::vec2(220.0, 15.0),
            );
            ui.new_child(egui::UiBuilder::new().max_rect(at))
                .add(egui::Label::new(*row));
        }
        if list.clicked() {
            self.pressed = name.to_lowercase();
            // The pressed label above drew before this click; show it on the next frame.
            ui.ctx().request_repaint();
        }
    }

    /// A card on the tooltip order that opens over the button beside it while Card is
    /// hovered. It takes the pointer, as an `Area` does by default.
    fn card(ui: &mut egui::Ui) {
        let (card, under) = ui
            .horizontal(|ui| (ui.button("Card"), ui.button("Under card")))
            .inner;
        if !card.hovered() {
            return;
        }
        egui::Area::new(egui::Id::unique("probe card"))
            .order(egui::Order::Tooltip)
            .fixed_pos(under.rect.min - egui::vec2(10.0, 10.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_min_size(under.rect.size() + egui::vec2(10.0, 10.0));
                    ui.label("Card tip");
                });
            });
    }

    /// A chart drawn with the painter on one clickable box named for its parts, as a ring is:
    /// a bar for each part, and its name and share painted beside it.
    fn chart(ui: &mut egui::Ui) {
        let at = egui::Rect::from_min_size(egui::pos2(900.0, 20.0), egui::vec2(300.0, 160.0));
        let response = ui.interact(at, egui::Id::unique("chart"), egui::Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, "Spending: Rent, Food")
        });
        let painter = ui.painter_at(at);
        let ink = ui.visuals().text_color();
        for (i, (name, share)) in [("Rent", "60%"), ("Food", "40%")].iter().enumerate() {
            let left = at.left() + 20.0 + 140.0 * i as f32;
            let bar = egui::Rect::from_min_size(
                egui::pos2(left, at.top() + 40.0),
                egui::vec2(40.0, 100.0),
            );
            painter.rect_filled(bar, 0.0, egui::Color32::from_rgb(40, 90, 160));
            let font = egui::FontId::proportional(13.0);
            let name_at = egui::pos2(bar.right() + 6.0, bar.top());
            painter.text(name_at, egui::Align2::LEFT_TOP, *name, font.clone(), ink);
            let share_at = name_at + egui::vec2(0.0, 18.0);
            painter.text(share_at, egui::Align2::LEFT_TOP, *share, font, ink);
        }
    }

    /// A red image loaded and dropped within this frame, over [`IMAGE_AT`].
    fn draw_image(ui: &egui::Ui, side: usize) {
        let red = egui::ColorImage::filled([side, 4], egui::Color32::RED);
        let texture = ui.ctx().load_texture("red", red, Default::default());
        let at = egui::Rect::from_center_size(IMAGE_AT, egui::vec2(40.0, 40.0));
        let whole = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
        ui.painter()
            .image(texture.id(), at, whole, egui::Color32::WHITE);
    }

    fn wake_delay_ms(&self) -> Option<u128> {
        let woke = (*self.woke.lock().expect("woke"))?;
        Some(self.seen?.duration_since(woke).as_millis())
    }
}

impl eframe::App for Probe {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.keys += raw
            .events
            .iter()
            .filter(|e| matches!(e, egui::Event::Key { pressed: true, .. }))
            .count();
        for e in &raw.events {
            if let egui::Event::Key {
                key: egui::Key::J,
                pressed: true,
                modifiers,
                ..
            } = e
            {
                self.held = match (modifiers.ctrl, modifiers.mac_cmd) {
                    (true, false) => "ctrl",
                    (false, true) => "cmd",
                    _ => "neither or both",
                };
            }
        }
    }

    fn output_hook(&mut self, _ctx: &egui::Context, _output: &mut egui::FullOutput) {
        self.outputs += 1;
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if self.renderer.is_null() {
            self.renderer = renderer(frame);
        }
        if self.seen.is_none() && self.woke.lock().expect("woke").is_some() {
            self.seen = Some(Instant::now());
        }
        std::thread::sleep(self.frame);
        if let Some(page) = &mut self.touch {
            page.show(ui);
            return;
        }
        egui::CentralPanel::default().show(ui, |ui| {
            if ui.button("Fade").clicked() {
                self.fade = !self.fade;
            }
            let fade = ui
                .ctx()
                .animate_bool_with_time(egui::Id::unique("fade"), self.fade, 2.0);
            ui.label(format!("fade {fade:.3}"));
            ui.label(format!("keys {}", self.keys));
            if ui.button("Hold").clicked() {
                self.hold();
            }
            let press = ui.button("Press me");
            self.note_press(ui, &press);
            ui.label(format!("pressed {}", self.pressed));
            let hover = ui.button("Hover me").on_hover_text("Probe tip");
            if hover.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            ui.label(format!("hovered {}", hover.hovered()));
            Self::card(ui);
            if ui.button("Link").clicked() {
                ui.ctx()
                    .open_url(egui::OpenUrl::new_tab("https://example.com/docs"));
            }
            if ui.button("Copy").clicked() {
                ui.ctx().copy_text("probe text".into());
            }
            if ui.button("Copy image").clicked() {
                ui.ctx()
                    .copy_image(egui::ColorImage::filled([2, 3], egui::Color32::RED));
            }
            if ui.button("Title").clicked() {
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::Title("Probe two".into()));
            }
            ui.label(format!("bumps {}", self.bumps));
            // A box laid over a button after it, drawing nothing: egui hands it the clicks.
            let row = ui.horizontal(|ui| ui.button("Under band").clicked());
            if row.inner {
                self.pressed = "under band".into();
            }
            let band = ui.interact(
                row.response.rect,
                egui::Id::unique("band"),
                egui::Sense::click(),
            );
            if band.clicked() {
                self.pressed = "band".into();
            }
            self.list(ui, "Roomy list", 80.0, &["Row A"]);
            let full = [
                "Groceries at the corner market",
                "Coffee with the team on Friday",
                "Train pass for the whole month",
            ];
            self.list(ui, "Full list", 45.0, &full);
            Self::chart(ui);
            if let Some(side) = self.image {
                Self::draw_image(ui, side);
            }
            if self.titled {
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::Title("Probe".into()));
            }
        });
    }
}

/// The app's viewport, as its windowed `main` would hand eframe.
fn viewport() -> egui::ViewportBuilder {
    let min = std::env::var(MIN_SIZE_ENV).ok().and_then(|v| {
        let (w, h) = v.split_once('x')?;
        Some(egui::vec2(w.parse().ok()?, h.parse().ok()?))
    });
    match min {
        Some(min) => egui::ViewportBuilder::default().with_min_inner_size(min),
        None => egui::ViewportBuilder::default(),
    }
}

/// The width and height a command's arguments give.
fn size_in(args: &serde_json::Value) -> egui::Vec2 {
    let side = |name: &str| args[name].as_f64().unwrap_or(0.0) as f32;
    egui::vec2(side("width"), side("height"))
}

fn renderer(frame: &eframe::Frame) -> serde_json::Value {
    frame.wgpu_render_state().map_or(json!(null), |state| {
        let info = state.adapter.get_info();
        json!({
            "name": info.name,
            "type": format!("{:?}", info.device_type),
            "backend": info.backend.to_string(),
        })
    })
}

pub fn main() -> eframe::Result {
    egui_headless::app("probe", Probe::new)
        .viewport(viewport())
        .command(
            "style",
            "The app's theme, style, and OS as egui sees them",
            |p: &mut Probe, _| Ok(p.style()),
        )
        .command(
            "renderer",
            "The name, type, and backend of what draws the app",
            |p: &mut Probe, _| Ok(p.renderer.clone()),
        )
        .command(
            "shortcut",
            "The Command J shortcut in words, and the key the last J came with",
            |p: &mut Probe, _| Ok(json!(p.shortcut())),
        )
        .command(
            "repaint_later",
            "Ask for a repaint from another thread in 300 ms",
            |p: &mut Probe, _| {
                p.repaint_later();
                Ok(json!({}))
            },
        )
        .command(
            "wake_delay",
            "Milliseconds from that request to the frame that saw it",
            |p: &mut Probe, _| Ok(json!({ "ms": p.wake_delay_ms() })),
        )
        .command("touch_page", "Show the touch page", |p: &mut Probe, _| {
            p.touch = Some(TouchPage::default());
            p.ctx.request_repaint();
            Ok(json!({}))
        })
        .command(
            "touch_facts",
            "What the touch page counted so far",
            |p: &mut Probe, _| {
                let ctx = p.ctx.clone();
                Ok(p.touch.as_ref().map_or(json!(null), |t| t.facts(&ctx)))
            },
        )
        .command(
            "image",
            "Draw an image this many pixels across, loaded anew each frame",
            |p: &mut Probe, args| {
                p.image = args["side"].as_u64().map(|side| side as usize);
                p.ctx.request_repaint();
                Ok(json!({}))
            },
        )
        .command(
            "keep_title",
            "Send the window its title on every frame",
            |p: &mut Probe, _| {
                p.titled = true;
                Ok(json!({}))
            },
        )
        .command("bump", "Add one to the bumps count", |p: &mut Probe, _| {
            p.bumps += 1;
            Ok(json!({ "bumps": p.bumps }))
        })
        .command(
            "hooks",
            "How many frames ran the output hook, and the system theme egui got",
            |p: &mut Probe, _| {
                Ok(json!({
                    "outputs": p.outputs,
                    "system_theme": p.ctx.system_theme().map(|t| format!("{t:?}")),
                }))
            },
        )
        .command(
            "panic_thread",
            "Panic on a thread named worker",
            |_: &mut Probe, _| {
                let worker = std::thread::Builder::new()
                    .name("worker".into())
                    .spawn(|| panic!("boom in worker"))?;
                Ok(json!({ "joined_ok": worker.join().is_ok() }))
            },
        )
        .command(
            "zoom",
            "Set the app's zoom factor, as an app's zoom setting does",
            |p: &mut Probe, args| {
                let factor = args["factor"].as_f64().unwrap_or(1.0) as f32;
                p.ctx.set_zoom_factor(factor);
                Ok(json!({ "factor": factor }))
            },
        )
        .command(
            "min_size",
            "Send a window command setting the smallest window size",
            |p: &mut Probe, args| {
                let smallest = egui::ViewportCommand::MinInnerSize(size_in(&args));
                p.ctx.send_viewport_cmd(smallest);
                Ok(json!({}))
            },
        )
        .command(
            "max_size",
            "Send a window command setting the largest window size",
            |p: &mut Probe, args| {
                let largest = egui::ViewportCommand::MaxInnerSize(size_in(&args));
                p.ctx.send_viewport_cmd(largest);
                Ok(json!({}))
            },
        )
        .command("panic_ui", "Panic on the UI thread", |_: &mut Probe, _| {
            panic!("boom on the ui thread")
        })
        .run()
}
