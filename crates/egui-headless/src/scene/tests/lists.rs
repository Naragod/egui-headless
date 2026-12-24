//! Scrolled lists and the rows they hide.

use super::*;

/// A field with only a hint for words, `drop` points down a list that shows 64 points.
fn hinted_field(drop: f32) -> Scene {
    scene(move |ui| {
        ScrollArea::vertical().max_height(60.0).show(ui, |ui| {
            ui.add_space(drop);
            let mut text = String::new();
            ui.add(egui::TextEdit::singleline(&mut text).hint_text("place or employer"));
            ui.add_space(100.0);
        });
    })
}

#[test]
fn a_field_keeps_its_name_and_ref_however_its_list_clips_it() {
    let field = |drop: f32| {
        let s = hinted_field(drop);
        let w = s
            .widgets
            .iter()
            .find(|w| w.is_text_input())
            .expect("the field")
            .clone();
        (w.name, w.r#ref, w.hidden)
    };
    let shown = field(0.0);
    assert_eq!(shown.0, "place or employer");
    // Its top point and a half show; the words below them do not.
    let edge = field(62.5);
    let gone = field(80.0);
    assert!(!edge.2 && gone.2, "{edge:?} {gone:?}");
    assert_eq!(edge.0, shown.0);
    assert_eq!(gone.0, shown.0);
    assert_eq!(gone.1, shown.1);
}

#[test]
fn a_field_named_by_its_hint_keeps_the_name_once_it_holds_text() {
    let field = |text: &'static str| {
        let s = scene(move |ui| {
            let mut text = text.to_owned();
            ui.add(egui::TextEdit::singleline(&mut text).hint_text("place or employer"));
        });
        let w = s
            .widgets
            .iter()
            .find(|w| w.is_text_input())
            .expect("a field");
        (w.name.clone(), w.value.clone(), w.r#ref.clone())
    };
    let (empty, typed) = (field(""), field("Main St"));
    assert_eq!(empty.0, "place or employer");
    assert_eq!(typed.0, empty.0);
    assert_eq!(typed.1, "Main St");
    assert_eq!(typed.2, empty.2);
}

#[test]
fn a_scrolled_list_shows_only_visible_rows_and_a_note() {
    let s = long_list();
    let text = rows(&s);
    assert!(text.contains("\"Task 0\""), "{text}");
    assert!(!text.contains("\"Task 49\""), "{text}");
    assert!(text.contains("\"Footer\""), "{text}");
    let note = text.lines().find(|l| l.starts_with('(')).expect("a note");
    assert!(note.contains("more rows below the list at y"), "{note}");
    assert!(note.ends_with("; scroll or use find)"), "{note}");
    let shown = text.lines().filter(|l| l.contains("\"Task ")).count();
    let hidden: usize = note
        .trim_start_matches('(')
        .split(' ')
        .next()
        .and_then(|n| n.parse().ok())
        .expect("a count");
    assert_eq!(shown + hidden, 50, "{text}");
    assert!(kinds(&s, "OFFSCREEN").is_empty(), "{:?}", s.flags);
    assert!(
        kinds(&s, "OVERLAP").is_empty(),
        "hidden rows overlap nothing: {:?}",
        s.flags
    );
}

/// Every list detected, no row reads off screen, and each list says what lies below it.
fn assert_lists_read(s: &Scene, lists: usize) {
    assert_eq!(s.viewports.len(), lists, "{}", rows(s));
    assert!(kinds(s, "OFFSCREEN").is_empty(), "{:?}", s.flags);
    let below = notes(s)
        .iter()
        .filter(|n| n.contains("more rows below the list"))
        .count();
    assert_eq!(below, lists, "{:?}", notes(s));
    assert!(
        !notes(s).iter().any(|n| n.contains("clipped out of view")),
        "{:?}",
        notes(s)
    );
}

#[test]
fn a_list_wider_than_its_words_reads_as_a_list() {
    let s = scene(|ui| {
        ui.label("Tasks");
        ScrollArea::vertical()
            .max_height(150.0)
            .auto_shrink(false)
            .show(ui, |ui| task_rows(ui, 40));
    });
    assert_lists_read(&s, 1);
}

#[test]
fn a_list_in_a_window_reads_as_a_list() {
    let s = scene(|ui| {
        Window::new("Pick")
            .fixed_pos(pos2(40.0, 40.0))
            .show(ui.ctx(), |ui| {
                ScrollArea::vertical()
                    .max_height(80.0)
                    .auto_shrink(false)
                    .show(ui, |ui| task_rows(ui, 20));
            });
    });
    assert_lists_read(&s, 1);
    assert_eq!(s.viewports[0].container, "Pick");
}

#[test]
fn a_list_inside_a_list_reads_as_two() {
    let s = scene(|ui| {
        ScrollArea::vertical()
            .id_salt("outer")
            .max_height(200.0)
            .auto_shrink(false)
            .show(ui, |ui| {
                task_rows(ui, 3);
                ScrollArea::vertical()
                    .id_salt("inner")
                    .max_height(60.0)
                    .auto_shrink(false)
                    .show(ui, |ui| task_rows(ui, 20));
                task_rows(ui, 20);
            });
    });
    assert_lists_read(&s, 2);
}

#[test]
fn two_stacked_lists_in_one_parent_read_as_two() {
    let s = scene(|ui| {
        for (salt, n) in [("a", 20), ("b", 30)] {
            ScrollArea::vertical()
                .id_salt(salt)
                .max_height(80.0)
                .auto_shrink(false)
                .show(ui, |ui| task_rows(ui, n));
        }
    });
    assert_lists_read(&s, 2);
}

#[test]
fn rows_drawn_with_the_painter_hide_inside_their_list() {
    let s = scene(|ui| {
        ui.label("Ledger");
        ScrollArea::vertical().max_height(100.0).show(ui, |ui| {
            for i in 0..40 {
                let (r, _) = ui.allocate_exact_size(vec2(200.0, 20.0), Sense::hover());
                ui.painter().text(
                    r.left_center(),
                    egui::Align2::LEFT_CENTER,
                    format!("Row {i}"),
                    egui::FontId::proportional(13.0),
                    Color32::WHITE,
                );
            }
        });
    });
    assert_lists_read(&s, 1);
}

#[test]
fn a_still_frame_reads_the_same_on_every_build() {
    let frame = capture(vec2(600.0, 600.0), |ui| {
        for k in 0..5 {
            ScrollArea::vertical()
                .id_salt(k)
                .max_height(60.0)
                .show(ui, |ui| task_rows(ui, 12));
        }
    });
    let first = build(&frame);
    assert_eq!(first.viewports.len(), 5);
    let text = rows(&first);
    for _ in 0..300 {
        let again = build(&frame);
        assert!(again.widgets == first.widgets, "widgets differ");
        assert_eq!(rows(&again), text);
    }
    let tops: Vec<f32> = first.viewports.iter().map(|v| v.rect.min.y).collect();
    assert!(tops.is_sorted(), "{tops:?}");
}

#[test]
fn a_list_that_scrolls_both_ways_is_one_list_with_both_axes() {
    let s = scene(|ui| {
        ScrollArea::both()
            .max_height(120.0)
            .max_width(200.0)
            .scroll_offset(vec2(30.0, 0.0))
            .show(ui, |ui| {
                for i in 0..30 {
                    ui.add(
                        Label::new(format!("Row {i} with a long line of words that runs wide"))
                            .wrap_mode(TextWrapMode::Extend),
                    );
                }
            });
    });
    assert_eq!(s.viewports.len(), 1);
    assert!(s.viewports[0].vertical && s.viewports[0].horizontal);
    let bar = s
        .widgets
        .iter()
        .find(|w| w.role == "scrollbar" && w.rect.width() > 100.0);
    assert_eq!(
        bar.map(|w| w.name.as_str()),
        Some(""),
        "a bar paints no words"
    );
    assert!(kinds(&s, "CUT").is_empty(), "{:?}", s.flags);
    let notes = notes(&s);
    assert!(
        notes.iter().any(|n| n.contains("more rows below the list")),
        "{notes:?}"
    );
}

/// A list with no scroll bar, after a heading and before a footer.
fn barless_list(area: ScrollArea, rows: impl FnOnce(&mut egui::Ui) + Clone) -> Scene {
    scene(move |ui| {
        ui.label("Tasks");
        area.clone()
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, rows.clone());
        ui.label("Footer");
    })
}

#[test]
fn a_list_with_no_scroll_bar_reads_as_a_list_up_and_down() {
    let s = barless_list(
        ScrollArea::vertical()
            .max_height(150.0)
            .scroll_offset(vec2(0.0, 31.0)),
        |ui| task_rows(ui, 40),
    );
    assert_lists_read(&s, 1);
    assert!(s.viewports[0].vertical && !s.viewports[0].horizontal);
    assert!(
        notes(&s)
            .iter()
            .any(|n| n.contains("more rows above the list")),
        "{:?}",
        notes(&s)
    );
    assert!(kinds(&s, "CUT").is_empty(), "{:?}", s.flags);
}

#[test]
fn a_list_with_no_scroll_bar_reads_as_a_list_sideways() {
    let s = barless_list(
        ScrollArea::horizontal()
            .max_width(300.0)
            .scroll_offset(vec2(100.0, 0.0)),
        |ui| {
            ui.horizontal(|ui| {
                for i in 0..20 {
                    let _ = ui.button(format!("Column {i}"));
                }
            });
        },
    );
    assert_eq!(s.viewports.len(), 1, "{}", rows(&s));
    assert!(s.viewports[0].horizontal && !s.viewports[0].vertical);
    let notes = notes(&s);
    assert!(
        notes
            .iter()
            .any(|n| n.contains("more rows right of the list")),
        "{notes:?}"
    );
    assert!(
        notes
            .iter()
            .any(|n| n.contains("more rows left of the list")),
        "{notes:?}"
    );
    assert!(
        !notes.iter().any(|n| n.contains("clipped out of view")),
        "{notes:?}"
    );
    assert!(kinds(&s, "CUT").is_empty(), "{:?}", s.flags);
    assert!(kinds(&s, "OFFSCREEN").is_empty(), "{:?}", s.flags);
}

#[test]
fn a_list_with_no_scroll_bar_at_the_window_corner_reads_as_a_list() {
    let s = scene(|ui| {
        ScrollArea::vertical()
            .max_height(150.0)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| task_rows(ui, 40));
    });
    assert_lists_read(&s, 1);
}

#[test]
fn a_page_that_starts_with_a_list_with_no_scroll_bar_is_no_list() {
    let s = scene(|ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            ScrollArea::vertical()
                .max_height(100.0)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| task_rows(ui, 20));
            task_rows(ui, 20);
        });
    });
    assert_eq!(s.viewports.len(), 1, "{}", rows(&s));
    assert!(s.viewports[0].rect.height() < 110.0, "{:?}", s.viewports);
}

#[test]
fn a_list_with_no_scroll_bar_scrolls_only_its_own_way() {
    let s = barless_list(ScrollArea::vertical().max_height(150.0), |ui| {
        ui.add(
            Label::new("A row of words far wider than the window that holds the list, so the window cuts it")
                .wrap_mode(TextWrapMode::Extend),
        );
        task_rows(ui, 40);
    });
    assert_eq!(s.viewports.len(), 1, "{}", rows(&s));
    assert!(s.viewports[0].vertical && !s.viewports[0].horizontal);
    assert_eq!(kinds(&s, "CUT").len(), 1, "the window cuts the wide row");
}
