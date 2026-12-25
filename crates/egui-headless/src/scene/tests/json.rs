//! The scene as JSON, against what the text formats tell of it.

use super::*;
use serde_json::Value;

fn entry<'a>(all: &'a Value, name: &str) -> &'a Value {
    let widgets = all["widgets"].as_array().expect("widgets");
    let found = widgets.iter().find(|w| w["name"] == name);
    found.unwrap_or_else(|| panic!("no {name:?} in {all:#}"))
}

#[test]
fn json_holds_every_widget_with_its_words_box_and_states() {
    let mut on = true;
    let s = scene(|ui| {
        ui.label("Two\nlines, \"quoted\" \u{1f50d}");
        ui.checkbox(&mut on, "Mail me");
        ui.add_enabled(false, Button::new("Save"));
        ScrollArea::vertical().max_height(60.0).show(ui, |ui| {
            for i in 0..12 {
                ui.label(format!("Row {i}"));
            }
        });
    });
    let all = json(&s, &[]);
    let widgets = all["widgets"].as_array().expect("widgets");
    assert_eq!(widgets.len(), s.widgets.len());
    for (got, w) in widgets.iter().zip(&s.widgets) {
        assert_eq!(got["ref"], w.r#ref);
        assert_eq!(got["role"], w.role);
        assert_eq!(got["clickable"], w.clickable);
        assert_eq!(got["shown"].is_null(), w.hidden, "{got}");
    }
    let words = entry(&all, "Two\nlines, \"quoted\" \u{1f50d}");
    assert_eq!(words["role"], "label", "whole words, as the app wrote them");
    assert_eq!(entry(&all, "Mail me")["states"], serde_json::json!(["on"]));
    assert_eq!(
        entry(&all, "Save")["states"],
        serde_json::json!(["disabled"])
    );
    let last = entry(&all, "Row 11");
    assert_eq!(last["states"], serde_json::json!(["hidden"]));
    let list = &all["lists"][last["list"].as_u64().expect("in a list") as usize];
    assert_eq!(list["vertical"], true);
    assert_eq!(list["horizontal"], false);
    let height = |of: &str| list[of][3].as_f64().expect("a height");
    assert!(height("content") > height("rect") + 100.0, "{list}");
    assert!(entry(&all, "Save")["list"].is_null());
}

#[test]
fn json_boxes_are_as_region_takes_them_and_print_short() {
    let s = scene(|ui| put_label(ui, at(20.0, 30.1, 90.0, 22.0), Label::new("Here")));
    let all = json(&s, &[]);
    let got = &entry(&all, "Here")["rect"];
    let w = named(&s, "Here").rect;
    let near = |i: usize, v: f32| (got[i].as_f64().expect("a number") - f64::from(v)).abs() < 0.006;
    assert!(near(0, w.min.x) && near(1, w.min.y), "{got} {w:?}");
    assert!(near(2, w.width()) && near(3, w.height()), "{got} {w:?}");
    assert!(got.to_string().len() < 30, "{got}");
}

#[test]
fn json_tells_cut_words_from_whole_ones_and_ties_a_flag_to_its_widget() {
    let s = truncated(90.0);
    let all = json(&s, &[]);
    let cut = entry(&all, "Saint-Hubert Rôtisserie Express Plateau");
    let drawn = cut["drawn"].as_str().expect("the words drawn");
    assert!(drawn.ends_with('…'), "{drawn}");
    assert_eq!(cut["states"], serde_json::json!(["elided"]));
    assert_eq!(all["flags"].as_array().expect("flags").len(), s.flags.len());
    let flag = &all["flags"][0];
    assert_eq!(flag["kind"], s.flags[0].kind);
    assert_eq!(flag["detail"], s.flags[0].detail);
    assert_eq!(flag["refs"][0], cut["ref"]);
    assert!(json(&truncated(380.0), &[])["widgets"][0]["drawn"].is_null());
}

#[test]
fn json_takes_no_figures_from_a_page_that_fits() {
    let s = scene(|ui| {
        ScrollArea::vertical().max_height(60.0).show(ui, |ui| {
            for i in 0..12 {
                ui.label(format!("Row {i}"));
            }
        });
    });
    let page = ScrollPlace {
        id: egui::Id::unique("page"),
        area: s.viewports[0].rect.expand(50.0),
        offset: egui::Vec2::ZERO,
        most: egui::Vec2::ZERO,
        within: Vec::new(),
        turns: true,
    };
    let list = json(&s, &[page])["lists"][0].clone();
    assert!(list["past"].is_null() && list["to_go"].is_null(), "{list}");
}
