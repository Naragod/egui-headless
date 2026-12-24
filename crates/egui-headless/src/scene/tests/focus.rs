//! Where keyboard focus is.

use super::*;

#[test]
fn the_header_names_the_focused_widget_even_out_of_view() {
    let s = scene(|ui| {
        ScrollArea::vertical().max_height(100.0).show(ui, |ui| {
            for i in 0..20 {
                ui.horizontal(|ui| {
                    ui.label(format!("Task {i}"));
                    let delete = ui.button("Delete");
                    if i == 15 {
                        ui.memory_mut(|m| m.request_focus(delete.id));
                    }
                });
            }
        });
    });
    let delete = s
        .widgets
        .iter()
        .find(|w| w.state.contains("focused"))
        .expect("a focused widget");
    let head = rows(&s).lines().next().unwrap_or_default().to_owned();
    let want = format!(
        "focus {} button \"Delete\" (hidden, in the list at y0-100)",
        delete.r#ref
    );
    assert!(head.contains(&want), "{head}");
    let found = find(&s, "Task 1");
    assert!(
        found.lines().next().is_some_and(|l| l.contains(&want)),
        "{found}"
    );
    assert!(
        !rows(&scene(|ui| {
            ui.label("Nothing focused");
        }))
        .contains("focus ")
    );
}

#[test]
fn a_diff_says_where_focus_moved_and_stays_quiet_when_it_holds() {
    let none = numbered(focus_on(None), 1);
    let first = numbered(focus_on(Some(0)), 2);
    let last = numbered(focus_on(Some(2)), 3);
    let (a, b) = (ref_of(&first, "Delete"), {
        let w = last.widgets.iter().find(|w| w.state.contains("focused"));
        w.expect("focus").r#ref.clone()
    });
    let moved = diff(&none, &first);
    assert!(
        moved.contains(&format!("focus {a} button \"Delete\" (was none)\n")),
        "{moved}"
    );
    let moved = diff(&first, &last);
    assert!(
        moved.contains(&format!(
            "focus {b} button \"Delete\" (was {a} button \"Delete\")\n"
        )),
        "{moved}"
    );
    let gone = diff(&last, &numbered(focus_on(None), 4));
    assert!(
        gone.contains(&format!("focus none (was {b} button \"Delete\")\n")),
        "{gone}"
    );
    let held = diff(&first, &numbered(focus_on(Some(0)), 5));
    assert!(!held.contains("focus"), "{held}");
}

#[test]
fn the_table_names_the_focused_widget_in_its_header_and_its_line() {
    let s = focus_on(Some(1));
    let text = write(&s, Format::Table, &Filter::default());
    let r = s
        .widgets
        .iter()
        .find(|w| w.state.contains("focused"))
        .expect("focus")
        .r#ref
        .clone();
    let head = text.lines().next().unwrap_or_default();
    assert!(
        head.contains(&format!("focus {r} button \"Delete\"")),
        "{text}"
    );
    let line = text.lines().find(|l| l.starts_with(&r)).expect("its line");
    assert!(line.contains("\tfocused\t"), "{text}");
}

#[test]
fn a_label_that_takes_clicks_and_focus_reads_as_a_control() {
    let s = scene(|ui| {
        let open = ui.add(Label::new("Open goal").sense(Sense::click()));
        ui.memory_mut(|m| m.request_focus(open.id));
        ui.label("Plain words");
    });
    let text = rows(&s);
    let open = ref_of(&s, "Open goal");
    assert!(
        text.contains(&format!("{open}:label \"Open goal\"(focused)")),
        "{text}"
    );
    assert!(
        text.contains("| label \"Plain words\"") || text.contains("y19 | label \"Plain words\""),
        "{text}"
    );
}

#[test]
fn a_bare_click_box_that_holds_focus_reads_focused() {
    let s = scene(|ui| {
        let rect = at(10.0, 10.0, 120.0, 24.0);
        let id = egui::Id::unique("goal-row");
        let row = ui.interact(rect, id, Sense::click());
        ui.painter().text(
            rect.left_center(),
            egui::Align2::LEFT_CENTER,
            "More money",
            egui::FontId::proportional(14.0),
            Color32::BLACK,
        );
        ui.memory_mut(|m| m.request_focus(row.id));
    });
    let text = rows(&s);
    assert!(text.contains("\"More money\"(focused)"), "{text}");
}
