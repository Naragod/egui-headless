//! What a search for words returns.

use super::*;

#[test]
fn find_reaches_a_hidden_row_and_marks_it() {
    let s = long_list();
    let hit = find(&s, "Task 49");
    let line = hit.lines().nth(1).expect("a row");
    assert!(line.contains("label \"Task 49\"(hidden)"), "{hit}");
    assert!(
        line.contains(":button \"Delete\"(hidden)"),
        "the row's button comes along: {hit}"
    );
    assert!(find(&s, "nothing like this").contains("no widget holds"));
}

#[test]
fn find_by_an_exact_ref_returns_its_row() {
    let s = task_list(&["Pay rent", "Buy milk"]);
    let delete = s
        .widgets
        .iter()
        .find(|w| w.name == "Delete")
        .expect("a delete button");
    let hit = find(&s, &delete.r#ref);
    let rows: Vec<&str> = hit.lines().skip(1).collect();
    assert_eq!(rows.len(), 1, "{hit}");
    assert!(rows[0].contains("\"Pay rent\""), "{hit}");
}

/// A list of 1000 rows that lays out only the rows in view, scrolled `offset` points down.
fn rows_laid_out_in_view(offset: f32) -> Scene {
    scene(move |ui| {
        ui.label("Merchants");
        ScrollArea::vertical()
            .max_height(100.0)
            .scroll_offset(vec2(0.0, offset))
            .show_rows(ui, 18.0, 1000, |ui, range| {
                for i in range {
                    ui.label(format!("Row {i}"));
                }
            });
    })
}

#[test]
fn find_says_a_list_lays_out_only_the_rows_in_view() {
    let s = rows_laid_out_in_view(0.0);
    let miss = find(&s, "Row 900");
    assert!(miss.contains("no widget holds \"Row 900\""), "{miss}");
    assert!(
        miss.contains("the list at y19-119 runs on")
            && miss.contains("below with nothing laid out"),
        "{miss}"
    );
    let text = rows(&s);
    assert!(text.contains("below with nothing laid out"), "{text}");
    let middle = rows(&rows_laid_out_in_view(9000.0));
    assert!(middle.contains("above with nothing laid out"), "{middle}");
    assert!(middle.contains("below with nothing laid out"), "{middle}");
    let short = rows(&long_list());
    assert!(!short.contains("nothing laid out"), "{short}");
}

#[test]
fn find_matches_the_words_each_run_draws() {
    let s = scene(|ui| {
        ui.add(egui::ProgressBar::new(0.96).show_percentage());
        egui::ComboBox::from_id_salt("sort")
            .selected_text("Sort: Date")
            .show_ui(ui, |_| {});
    });
    assert!(find(&s, "%").contains("\"96%\""), "{}", find(&s, "%"));
    assert!(
        find(&s, "sort: d").contains("=\"Sort: Date\""),
        "{}",
        find(&s, "sort: d")
    );
}

/// A palette of rows, each a click box with three runs of words painted on it, over a
/// backdrop that takes every click outside it.
fn palette_of_painted_rows() -> Scene {
    scene(|ui| {
        ui.label("Settings page");
        unlisted_layers(ui.ctx(), egui::Order::Middle);
        let screen = ui.ctx().content_rect();
        egui::Area::new(egui::Id::unique("scrim"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ui.ctx(), |ui| {
                ui.painter()
                    .rect_filled(screen, 0.0, Color32::from_black_alpha(60));
                let _ = ui.allocate_rect(screen, Sense::click());
            });
        egui::Area::new(egui::Id::unique("palette"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(20.0, 40.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    for name in ["Profile and data", "About you"] {
                        let (rect, _) = ui.allocate_exact_size(vec2(340.0, 24.0), Sense::click());
                        let (p, ink) = (ui.painter(), ui.visuals().text_color());
                        let small = egui::FontId::proportional(11.0);
                        let at_left = rect.left_center();
                        let left = egui::Align2::LEFT_CENTER;
                        p.text(at_left, left, "Settings", small.clone(), ink);
                        let big = egui::FontId::proportional(14.0);
                        p.text(at_left + vec2(70.0, 0.0), left, name, big, ink);
                        let right = egui::Align2::RIGHT_CENTER;
                        p.text(rect.right_center(), right, "Settings", small, ink);
                    }
                });
            });
    })
}

#[test]
fn find_lists_each_row_whose_words_hold_the_text() {
    let s = palette_of_painted_rows();
    let found = find(&s, "Settings");
    for row in [
        "Settings Profile and data Settings",
        "Settings About you Settings",
    ] {
        let quoted = format!("\"{row}\"");
        assert!(found.lines().any(|l| l.contains(&quoted)), "{found}");
    }
    let one = find(&s, "profile and data");
    assert!(!one.contains("About you"), "{one}");
}

#[test]
fn find_matches_a_comma_joined_name_across_any_space() {
    let s = scene(|ui| {
        let row = ui.add(Button::new("Profile and data"));
        row.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                true,
                "Settings, Profile and data, Settings",
            )
        });
        ui.label("Bank sync");
    });
    for text in [
        "settings",
        "Profile and data",
        "profile  and\ndata",
        " Settings, Profile ",
    ] {
        let found = find(&s, text);
        assert!(
            found.contains("Settings, Profile and data, Settings"),
            "{text}: {found}"
        );
        assert!(!found.contains("Bank sync"), "{text}: {found}");
    }
}
