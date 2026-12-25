//! Controls a finger may miss: what `SMALL_TARGET` fires on, and what it leaves alone.

use super::*;

/// The `SMALL_TARGET` flags of a page a finger acts on, where a point is `dp` dp.
fn small(dp: f32, app: impl FnMut(&mut egui::Ui)) -> Vec<(Severity, String)> {
    let mut frame = capture(SIZE, app);
    frame.finger = Some(dp);
    kinds(&build(&frame), "SMALL_TARGET")
}

fn severities(dp: f32, boxes: &'static [Rect]) -> Vec<Severity> {
    let flags = small(dp, move |ui| controls(ui, boxes));
    flags.into_iter().map(|(severity, _)| severity).collect()
}

/// Boxes that take a click, drawn where they lie.
fn controls(ui: &mut egui::Ui, boxes: &[Rect]) {
    for (i, r) in boxes.iter().enumerate() {
        let id = egui::Id::unique(("control", i));
        let _ = ui.interact(*r, id, Sense::click());
        ui.painter().rect_filled(*r, 0.0, NAVY);
        words_at(ui, r.center(), &i.to_string(), Color32::WHITE);
    }
}

const fn boxed(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect {
        min: pos2(x, y),
        max: pos2(x + w, y + h),
    }
}

#[test]
fn tiny_controls_side_by_side_are_a_warning_and_names_say_which() {
    const CLOSE: &[Rect] = &[boxed(20.0, 20.0, 16.0, 16.0), boxed(38.0, 20.0, 16.0, 16.0)];
    let flags = small(1.0, |ui| controls(ui, CLOSE));
    assert_eq!(flags.len(), 2, "{flags:?}");
    assert_eq!(flags[0].0, Severity::Warn);
    assert!(
        flags[0].1.contains("\"0\" 16x16 is too small for a finger"),
        "{}",
        flags[0].1
    );
    // A tiny one beside a large one is as easy to miss.
    const BY_LARGE: &[Rect] = &[boxed(20.0, 20.0, 16.0, 16.0), boxed(38.0, 0.0, 60.0, 60.0)];
    assert_eq!(severities(1.0, BY_LARGE), [Severity::Warn]);
    // Two tiny ones stand 24 apart, middle to middle, though neither box is near the other.
    const SPACED: &[Rect] = &[boxed(20.0, 20.0, 12.0, 12.0), boxed(42.0, 20.0, 12.0, 12.0)];
    assert_eq!(severities(1.0, SPACED), [Severity::Warn; 2]);
}

#[test]
fn small_controls_close_by_are_a_note_and_the_smaller_ones_no_less() {
    const FORTY: &[Rect] = &[boxed(20.0, 20.0, 40.0, 40.0), boxed(62.0, 20.0, 40.0, 40.0)];
    const TWENTY: &[Rect] = &[boxed(30.0, 30.0, 20.0, 20.0), boxed(72.0, 30.0, 20.0, 20.0)];
    assert_eq!(severities(1.0, FORTY), [Severity::Note; 2]);
    assert_eq!(severities(1.0, TWENTY), [Severity::Note; 2]);
}

#[test]
fn clear_space_or_a_large_control_raises_no_flag() {
    const APART: &[Rect] = &[boxed(20.0, 20.0, 16.0, 16.0), boxed(84.0, 20.0, 16.0, 16.0)];
    const LARGE: &[Rect] = &[boxed(20.0, 20.0, 48.0, 48.0), boxed(68.0, 20.0, 48.0, 48.0)];
    assert_eq!(severities(1.0, APART), []);
    assert_eq!(severities(1.0, LARGE), []);
}

#[test]
fn a_size_is_judged_in_dp_so_a_zoomed_app_has_larger_controls() {
    const PAIR: &[Rect] = &[boxed(20.0, 20.0, 40.0, 40.0), boxed(62.0, 20.0, 40.0, 40.0)];
    assert_eq!(severities(1.0, PAIR).len(), 2);
    assert_eq!(severities(1.25, PAIR), [], "50 dp each");
    assert_eq!(severities(0.5, PAIR), [Severity::Warn; 2], "20 dp each");
}

#[test]
fn links_and_a_control_under_another_layer_are_left_alone() {
    let flags = small(1.0, |ui| {
        let _ = ui.link("Terms");
        let _ = ui.link("Privacy");
        controls(ui, &[boxed(20.0, 100.0, 16.0, 16.0)]);
        let card = egui::Area::new(egui::Id::unique("card")).fixed_pos([38.0, 100.0]);
        card.show(ui.ctx(), |ui| {
            ui.push_id("on it", |ui| ui.add(egui::Button::new("B").small()));
        });
    });
    assert_eq!(flags, []);
}

#[test]
fn a_run_with_a_mouse_judges_no_size() {
    let s = scene(|ui| {
        controls(
            ui,
            &[boxed(20.0, 20.0, 9.0, 9.0), boxed(30.0, 20.0, 9.0, 9.0)],
        );
    });
    assert!(kinds(&s, "SMALL_TARGET").is_empty(), "{:?}", s.flags);
}

#[test]
fn buttons_in_a_row_that_takes_clicks_are_judged_by_each_other_not_the_row() {
    const ROW: Rect = boxed(0.0, 0.0, 300.0, 60.0);
    const ONE: &[Rect] = &[ROW, boxed(20.0, 20.0, 16.0, 16.0)];
    const TWO: &[Rect] = &[
        ROW,
        boxed(20.0, 20.0, 16.0, 16.0),
        boxed(38.0, 20.0, 16.0, 16.0),
    ];
    assert_eq!(severities(1.0, ONE), []);
    assert_eq!(severities(1.0, TWO), [Severity::Warn; 2]);
}

#[test]
fn eguis_own_rows_are_no_warning_and_a_slider_counts() {
    let mut volume = 0.5;
    let flags = small(1.0, move |ui| {
        let _ = ui.button("Save");
        let _ = ui.button("Close");
        ui.add(egui::Slider::new(&mut volume, 0.0..=1.0).show_value(false));
    });
    assert_eq!(flags.len(), 3, "{flags:?}");
    assert!(flags.iter().all(|f| f.0 == Severity::Note), "{flags:?}");
}

#[test]
fn a_row_the_list_cuts_and_a_disabled_or_hidden_control_are_left_alone() {
    let flags = small(1.0, |ui| {
        let list = ScrollArea::vertical().min_scrolled_height(0.0);
        list.max_height(30.0).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for name in ["one", "two", "three"] {
                let _ = ui.button(name);
            }
        });
        ui.add_enabled_ui(false, |ui| ui.button("off"));
    });
    assert_eq!(flags.len(), 1, "{flags:?}");
    assert!(flags[0].1.contains("\"one\""), "{flags:?}");
}
