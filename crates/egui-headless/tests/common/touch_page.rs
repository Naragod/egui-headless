//! The probe's touch page, within a phone's 360 points of width: a button that counts the
//! frames it shows pressed, a button with a tooltip, one with a context menu, a field, a
//! slider, a big and a small box that zoom with a pinch, and a long list that holds a chart
//! which takes drags.

use eframe::egui;
use serde_json::json;

const ROWS: usize = 400;
/// Room at the top, so nothing sits under a phone's status bar.
const TOP: f32 = 30.0;

pub struct TouchPage {
    clicks: usize,
    pressed_frames: usize,
    hovered: bool,
    menu_clicks: usize,
    menu_presses: usize,
    field: String,
    slider: f32,
    zoom: f32,
    big_presses: usize,
    small_presses: usize,
    list_offset: f32,
    chart_dragged: f32,
    drop_frames: usize,
}

impl Default for TouchPage {
    fn default() -> Self {
        Self {
            clicks: 0,
            pressed_frames: 0,
            hovered: false,
            menu_clicks: 0,
            menu_presses: 0,
            field: String::new(),
            slider: 0.0,
            zoom: 1.0,
            big_presses: 0,
            small_presses: 0,
            list_offset: 0.0,
            chart_dragged: 0.0,
            drop_frames: 0,
        }
    }
}

/// A box of a set place, named for a scene, that senses `sense`.
fn named_box(
    ui: &mut egui::Ui,
    name: &str,
    size: egui::Vec2,
    sense: egui::Sense,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, sense);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, name));
    ui.painter()
        .rect_filled(rect, 0.0, egui::Color32::from_rgb(150, 180, 210));
    response
}

impl TouchPage {
    pub fn show(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.add_space(TOP);
            ui.horizontal(|ui| self.buttons(ui));
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.field)
                        .hint_text("Note")
                        .desired_width(90.0),
                );
                ui.add(egui::Slider::new(&mut self.slider, 0.0..=100.0).text("Level"));
            });
            ui.horizontal(|ui| self.pinch_boxes(ui));
            self.list(ui);
            self.drop_frames += usize::from(ui.input(|i| !i.raw.dropped_files.is_empty()));
        });
    }

    fn buttons(&mut self, ui: &mut egui::Ui) {
        let press = ui.button("Press");
        self.clicks += usize::from(press.clicked());
        self.pressed_frames += usize::from(press.is_pointer_button_down_on());
        self.hovered = press.hovered();
        ui.button("Tip").on_hover_text("Touch tip");
        let menu = ui.button("Menu");
        self.menu_clicks += usize::from(menu.clicked());
        self.menu_presses += usize::from(menu.long_touched());
        menu.context_menu(|ui| {
            ui.label("Menu row");
        });
        ui.add_enabled(false, egui::Button::new("Off"));
    }

    fn pinch_boxes(&mut self, ui: &mut egui::Ui) {
        self.zoom *= ui.input(|i| i.zoom_delta());
        let drag = egui::Sense::drag();
        let big = named_box(ui, "Big box", egui::vec2(260.0, 200.0), drag);
        self.big_presses += usize::from(big.drag_started());
        let small = named_box(ui, "Small box", egui::vec2(30.0, 30.0), drag);
        self.small_presses += usize::from(small.drag_started());
    }

    fn list(&mut self, ui: &mut egui::Ui) {
        let out = egui::ScrollArea::vertical()
            .auto_shrink([false, true])
            .max_height(420.0)
            .show(ui, |ui| {
                let size = egui::vec2(150.0, 380.0);
                let chart = named_box(ui, "Chart", size, egui::Sense::drag());
                self.chart_dragged += chart.drag_delta().y;
                for i in 0..ROWS {
                    ui.label(format!("Row {i}"));
                }
            });
        self.list_offset = out.state.clamped_offset().y;
    }

    /// Every count, and what egui holds of a pointer or a finger now.
    pub fn facts(&self, ctx: &egui::Context) -> serde_json::Value {
        json!({
            "clicks": self.clicks,
            "pressed_frames": self.pressed_frames,
            "hovered": self.hovered,
            "menu_clicks": self.menu_clicks,
            "long_presses": self.menu_presses,
            "slider": self.slider,
            "zoom": self.zoom,
            "big_presses": self.big_presses,
            "small_presses": self.small_presses,
            "list_offset": self.list_offset,
            "chart_dragged": self.chart_dragged,
            "drops": self.drop_frames,
            "pointer": ctx.input(|i| i.pointer.has_pointer()),
            "touching": ctx.input(|i| i.any_touches()),
        })
    }
}
