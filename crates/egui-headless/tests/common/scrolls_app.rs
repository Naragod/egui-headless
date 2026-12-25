//! Pages of lists that scroll in the ways lists do, one shown at a time. Every row is
//! [`ROW`] tall, so a test knows where each list ends.

use eframe::egui;
use egui::scroll_area::ScrollBarVisibility;
use egui::{ScrollArea, Sense, Ui, vec2};
use serde_json::{Value, json};

const ROW: f32 = 20.0;

#[derive(Default)]
pub struct Scrolls {
    page: String,
    /// What egui told each list as it drew it: its name, how far it is scrolled, and how far
    /// it can be.
    told: Vec<(&'static str, egui::Vec2, egui::Vec2)>,
    /// The words of the last button pressed.
    pressed: String,
}

fn row(ui: &mut Ui, width: f32, words: String) {
    let size = vec2(width, ROW);
    ui.add_sized(size, egui::Label::new(words).selectable(false));
}

fn rows(ui: &mut Ui, count: usize) {
    for i in 0..count {
        row(ui, 100.0, format!("Row {i}"));
    }
}

impl Scrolls {
    fn list(
        &mut self,
        ui: &mut Ui,
        name: &'static str,
        area: ScrollArea,
        add: impl FnOnce(&mut Self, &mut Ui),
    ) {
        let out = area.id_salt(name).show(ui, |ui| add(self, ui));
        let most = out.content_size - out.inner_rect.size();
        let told = (name, out.state.unclamped_offset(), most);
        self.told.push(told);
    }

    fn button(&mut self, ui: &mut Ui, words: String) {
        if ui
            .add_sized(vec2(100.0, ROW), egui::Button::new(&words))
            .clicked()
        {
            self.pressed = words;
        }
    }

    /// 30 rows, a list of 20 more in 100 points, then 20 rows.
    fn nested(&mut self, ui: &mut Ui) {
        self.list(ui, "outer", ScrollArea::vertical(), |app, ui| {
            rows(ui, 30);
            app.list(
                ui,
                "inner",
                ScrollArea::vertical()
                    .max_height(100.0)
                    .min_scrolled_height(100.0),
                |_, ui| rows(ui, 20),
            );
            rows(ui, 20);
        });
    }

    /// A chart 700 points tall that keeps every wheel turn over it.
    fn chart(&mut self, ui: &mut Ui) {
        self.list(ui, "page", ScrollArea::vertical(), |_, ui| {
            let (_, chart) = ui.allocate_exact_size(vec2(300.0, 700.0), Sense::hover());
            if chart.hovered() {
                ui.input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
            }
            rows(ui, 20);
        });
    }

    /// A list that gives way to another once it is scrolled.
    fn gives_way(&mut self, ui: &mut Ui) {
        let scrolled = self
            .told
            .first()
            .is_some_and(|(name, by, _)| *name == "second" || by.y > 0.0);
        self.told.clear();
        let name = if scrolled { "second" } else { "first" };
        self.list(ui, name, ScrollArea::vertical(), |_, ui| rows(ui, 50));
    }

    fn page(&mut self, ui: &mut Ui) {
        let down = ScrollArea::vertical;
        match self.page.as_str() {
            "plain" => self.list(ui, "list", down(), |_, ui| rows(ui, 100)),
            "short" => self.list(ui, "list", down(), |_, ui| rows(ui, 3)),
            // Four tenths of a point too tall, as a layout may leave a list.
            "hair" => self.list(ui, "list", down().max_height(100.0), |_, ui| {
                ui.allocate_space(vec2(100.0, 100.4));
            }),
            "nested" => self.nested(ui),
            // The outer list ends at y200, and the inner one starts at y300.
            "boxed" => self.list(ui, "outer", down().max_height(200.0), |app, ui| {
                rows(ui, 15);
                app.list(ui, "inner", down().max_height(100.0), |_, ui| rows(ui, 20));
            }),
            // Both hold 900 points of rows, so their length does not tell them apart.
            "one_start" => self.list(ui, "outer", down(), |app, ui| {
                app.list(ui, "inner", down().max_height(100.0), |_, ui| rows(ui, 45));
                rows(ui, 40);
            }),
            "right" => {
                ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                    self.list(ui, "list", down().auto_shrink(false), |_, ui| rows(ui, 100));
                });
            }
            "panes" => {
                ui.columns(2, |sides| {
                    self.list(&mut sides[0], "left", down(), |_, ui| rows(ui, 50));
                    self.list(&mut sides[1], "right", down(), |_, ui| rows(ui, 60));
                });
            }
            "no_bar" => {
                let bare = down().scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden);
                self.list(ui, "list", bare, |_, ui| rows(ui, 100));
            }
            "sideways" => self.list(ui, "list", ScrollArea::horizontal(), |_, ui| {
                row(ui, 2000.0, "Wide".to_owned());
            }),
            "both" => self.list(ui, "list", ScrollArea::both(), |_, ui| {
                for i in 0..100 {
                    row(ui, 2000.0, format!("Row {i}"));
                }
            }),
            "wide" => self.list(ui, "list", down(), |_, ui| {
                row(ui, 900.0, "Wider than the window".to_owned());
                rows(ui, 100);
            }),
            // Its last 120 points lie under the window's end.
            "cut" => {
                let tall = down().min_scrolled_height(600.0);
                self.list(ui, "list", tall, |_, ui| rows(ui, 100));
            }
            // A page that fits holds a list that does not.
            "wrapped" => self.list(ui, "page", down().auto_shrink(false), |app, ui| {
                app.list(ui, "inner", down().max_height(200.0), |_, ui| rows(ui, 50));
            }),
            // The rows of the first are as long as both, and the window cuts the second.
            "stacked" => {
                self.list(ui, "top", down().max_height(200.0), |_, ui| rows(ui, 100));
                ui.group(|ui| {
                    let tall = down().min_scrolled_height(400.0).max_height(400.0);
                    self.list(ui, "bottom", tall, |_, ui| rows(ui, 60));
                });
            }
            "modal" => {
                self.list(ui, "page", down(), |_, ui| rows(ui, 100));
                egui::Modal::new(egui::Id::unique("modal")).show(ui.ctx(), |ui| ui.label("Sure?"));
            }
            // A list in a window that lies over the page's list, and ends past the screen.
            "window" => {
                self.list(ui, "page", down().auto_shrink(false), |_, ui| rows(ui, 100));
                let window = egui::Area::new(egui::Id::unique("window")).fixed_pos([200.0, 100.0]);
                window.constrain(false).show(ui.ctx(), |ui| {
                    let tall = down().min_scrolled_height(500.0).max_height(500.0);
                    self.list(ui, "tools", tall, |_, ui| rows(ui, 60));
                });
            }
            "disabled" => {
                ui.disable();
                self.list(ui, "list", down(), |_, ui| rows(ui, 100));
            }
            "chart" => self.chart(ui),
            "fast" => {
                let fast = down().wheel_scroll_multiplier(vec2(1.0, 3.0));
                self.list(ui, "list", fast, |_, ui| rows(ui, 100));
            }
            "lazy" => {
                let out = down().show_rows(ui, ROW, 300, |ui, shown| {
                    for i in shown {
                        row(ui, 100.0, format!("Row {i}"));
                    }
                });
                let most = out.content_size - out.inner_rect.size();
                self.told.push(("list", out.state.unclamped_offset(), most));
            }
            // Buttons in rows laid out as they come into view, and more in a list far down it.
            "buttons" => {
                let out = down()
                    .auto_shrink(false)
                    .show_rows(ui, ROW, 300, |ui, shown| {
                        for i in shown {
                            self.button(ui, format!("Pick {i}"));
                        }
                    });
                let most = out.content_size - out.inner_rect.size();
                self.told.push(("list", out.state.unclamped_offset(), most));
            }
            "deep" => self.list(ui, "outer", down().auto_shrink(false), |app, ui| {
                rows(ui, 60);
                let inner = down().max_height(100.0).min_scrolled_height(100.0);
                inner.id_salt("inner").show_rows(ui, ROW, 80, |ui, shown| {
                    for i in shown {
                        app.button(ui, format!("Deep {i}"));
                    }
                });
                rows(ui, 60);
            }),
            // The same with every row of the inner list laid out, from the top of the page on
            // or far down it.
            "near" | "far" => self.list(ui, "outer", down().auto_shrink(false), |app, ui| {
                let above = if app.page == "near" { 3 } else { 60 };
                rows(ui, above);
                let inner = down().max_height(100.0).min_scrolled_height(100.0);
                app.list(ui, "inner", inner, |app, ui| {
                    for i in 0..80 {
                        app.button(ui, format!("Deep {i}"));
                    }
                });
                rows(ui, 60);
            }),
            // It never settles.
            "busy" => {
                ui.spinner();
                down()
                    .auto_shrink(false)
                    .show_rows(ui, ROW, 5000, |ui, shown| {
                        for i in shown {
                            self.button(ui, format!("Pick {i}"));
                        }
                    });
            }
            // Columns laid out as they come into view, as a wide table's are.
            "columns" => self.list(ui, "list", ScrollArea::horizontal(), |app, ui| {
                let (whole, _) = ui.allocate_exact_size(vec2(12_000.0, ROW), Sense::hover());
                for i in 0..100_u8 {
                    let left = whole.left() + 120.0 * f32::from(i);
                    let place =
                        egui::Rect::from_min_size(egui::pos2(left, whole.top()), vec2(100.0, ROW));
                    if ui.is_rect_visible(place) {
                        ui.scope_builder(egui::UiBuilder::new().max_rect(place), |ui| {
                            app.button(ui, format!("Column {i}"));
                        });
                    }
                }
            }),
            // A modal lies over a list of buttons.
            "behind" => {
                self.list(ui, "page", down().auto_shrink(false), |app, ui| {
                    for i in 0..100 {
                        app.button(ui, format!("Pick {i}"));
                    }
                });
                egui::Modal::new(egui::Id::unique("modal")).show(ui.ctx(), |ui| ui.label("Sure?"));
            }
            // Keeps to its end, as a log does, with a button on its first row.
            "log" => {
                let log = down().auto_shrink(false).stick_to_bottom(true);
                self.list(ui, "log", log, |app, ui| {
                    app.button(ui, "Oldest".into());
                    rows(ui, 100);
                });
            }
            "gives_way" => self.gives_way(ui),
            other => panic!("no page {other}"),
        }
    }
}

impl eframe::App for Scrolls {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        if self.page != "gives_way" {
            self.told.clear();
        }
        egui::Frame::NONE.show(ui, |ui| self.page(ui));
    }
}

pub fn main() -> eframe::Result {
    egui_headless::app("scrolls", |_| Scrolls {
        page: "plain".into(),
        ..Scrolls::default()
    })
    .command("page", "Show a page: {name}", |app, args| {
        app.page = args["name"].as_str().unwrap_or_default().to_owned();
        app.told.clear();
        Ok(Value::Null)
    })
    .command("pressed", "The last button pressed", |app, _| {
        Ok(json!(app.pressed))
    })
    .command("told", "What egui told each list", |app, _| {
        let told = app.told.iter().map(|(name, by, most)| {
            json!({ "name": name, "by": [by.x, by.y], "most": [most.x, most.y] })
        });
        Ok(told.collect())
    })
    .run()
}
