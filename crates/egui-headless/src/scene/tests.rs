use super::*;
use crate::protocol::Format;
use egui::{
    Align, Button, Color32, Label, Layout, Pos2, RichText, ScrollArea, Sense, TextWrapMode,
    UiBuilder, Window, pos2, vec2,
};
use std::collections::HashMap;

const SIZE: Vec2 = vec2(400.0, 300.0);

/// Run `app` for a few passes, as a window would, and capture the last frame.
fn capture(size: Vec2, app: impl FnMut(&mut egui::Ui)) -> FrameCapture {
    FrameCapture::from_passes(&egui::Context::default(), size, 3, None, app)
}

fn scene(app: impl FnMut(&mut egui::Ui)) -> Scene {
    build(&capture(SIZE, app))
}

fn rows(s: &Scene) -> String {
    rows_in(s, Filter::default())
}

fn rows_in(s: &Scene, filter: Filter) -> String {
    write(s, Format::Rows, &filter)
}

/// The flags of one kind, as severity and detail.
fn kinds(s: &Scene, kind: &str) -> Vec<(Severity, String)> {
    s.flags
        .iter()
        .filter(|f| f.kind == kind)
        .map(|f| (f.severity, f.detail.clone()))
        .collect()
}

fn severities(s: &Scene, kind: &str) -> Vec<Severity> {
    kinds(s, kind)
        .into_iter()
        .map(|(severity, _)| severity)
        .collect()
}

fn put_label(ui: &mut egui::Ui, rect: Rect, label: Label) {
    put(ui, rect, Layout::left_to_right(Align::Center), label);
}

fn put_label_right(ui: &mut egui::Ui, rect: Rect, text: &str) {
    put(
        ui,
        rect,
        Layout::right_to_left(Align::Center),
        Label::new(text),
    );
}

fn put(ui: &mut egui::Ui, rect: Rect, layout: Layout, label: Label) {
    ui.new_child(UiBuilder::new().max_rect(rect).layout(layout))
        .add(label);
}

fn at(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

fn page_bg(ui: &mut egui::Ui, color: Color32) {
    ui.painter()
        .rect_filled(Rect::from_min_size(Pos2::ZERO, SIZE), 0.0, color);
}

// ---- flags: each fires on its fault and stays quiet on the twin ----

fn clipped_label(width: f32) -> Scene {
    scene(move |ui| {
        let col = at(20.0, 20.0, width, 22.0);
        let mut child = ui.new_child(UiBuilder::new().max_rect(col));
        child.set_clip_rect(col);
        put_label(
            &mut child,
            at(20.0, 20.0, 300.0, 22.0),
            Label::new("Canadian Tire Gas Bar Main").wrap_mode(TextWrapMode::Extend),
        );
    })
}

#[test]
fn cut_fires_when_a_clip_trims_text_sideways() {
    let cut = kinds(&clipped_label(100.0), "CUT");
    assert_eq!(cut.len(), 1, "{cut:?}");
    assert_eq!(cut[0].0, Severity::Error);
    assert!(cut[0].1.contains("shows 100 of"), "{}", cut[0].1);
    assert!(
        cut[0].1.contains("(\"Canadian Tire"),
        "names the part that shows: {}",
        cut[0].1
    );
    assert!(kinds(&clipped_label(300.0), "CUT").is_empty());
}

/// A page whose last label runs under a footer panel by `over` points.
fn page_over_footer(over: f32) -> Scene {
    scene(move |ui| {
        egui::Panel::bottom("footer").show(ui, |ui| ui.label("Version 1"));
        egui::CentralPanel::default().show(ui, |ui| {
            let room = ui.available_height();
            ui.add_space(room - 15.0 + over);
            ui.label("Last line of the page");
        });
    })
}

#[test]
fn cut_fires_when_a_panel_trims_text_top_or_bottom() {
    let cut = kinds(&page_over_footer(12.0), "CUT");
    assert_eq!(cut.len(), 1, "{cut:?}");
    assert_eq!(cut[0].0, Severity::Error);
    assert!(cut[0].1.contains("tall"), "{}", cut[0].1);
    assert!(kinds(&page_over_footer(0.0), "CUT").is_empty());
}

#[test]
fn cut_stays_quiet_on_a_row_half_scrolled_out_of_its_list() {
    let s = scene(|ui| {
        ScrollArea::vertical().max_height(100.0).show(ui, |ui| {
            ui.add_space(90.0);
            ui.label("Half a row");
            ui.add_space(200.0);
        });
    });
    assert!(kinds(&s, "CUT").is_empty(), "{:?}", s.flags);
}

#[test]
fn cut_stays_quiet_on_icons_a_list_scrolls_under_a_control_laid_over_it() {
    let s = scene(|ui| {
        let list = ScrollArea::both()
            .max_height(100.0)
            .max_width(120.0)
            .scroll_offset(vec2(5.0, 7.0))
            .show(ui, |ui| {
                for i in 0..8 {
                    let (r, _) = ui.allocate_exact_size(vec2(200.0, 22.0), Sense::hover());
                    let at = r.left_center();
                    let font = egui::FontId::proportional(14.0);
                    let ink = Color32::BLACK;
                    ui.painter()
                        .text(at, egui::Align2::LEFT_CENTER, "⏵", font.clone(), ink);
                    let words = format!("Tool row {i} with a long name");
                    ui.painter().text(
                        at + vec2(20.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        words,
                        font,
                        ink,
                    );
                }
            });
        let _ = ui.interact(list.inner_rect, egui::Id::unique("card"), Sense::click());
    });
    assert!(kinds(&s, "CUT").is_empty(), "{:?}", s.flags);
}

#[test]
fn cut_stays_quiet_on_a_text_box_that_scrolls_its_words() {
    let s = scene(|ui| {
        let mut address = String::from("sam.torres.with.a.long.address@example-company.com");
        ui.add(egui::TextEdit::singleline(&mut address).desired_width(120.0));
    });
    assert!(kinds(&s, "CUT").is_empty(), "{:?}", s.flags);
}

fn truncated(width: f32) -> Scene {
    scene(move |ui| {
        put_label(
            ui,
            at(20.0, 20.0, width, 22.0),
            Label::new("Saint-Hubert Rôtisserie Express Plateau").truncate(),
        )
    })
}

#[test]
fn elided_fires_on_an_ellipsis_and_rows_show_the_drawn_words() {
    let s = truncated(120.0);
    let elided = kinds(&s, "ELIDED");
    assert_eq!(elided.len(), 1, "{elided:?}");
    assert_eq!(elided[0].0, Severity::Warn);
    let text = rows(&s);
    assert!(text.contains("…\"(elided)"), "{text}");
    assert!(
        find(&s, "Plateau").contains("Saint-Hubert"),
        "find matches the full words"
    );
    assert!(kinds(&truncated(390.0), "ELIDED").is_empty());
}

/// Two 15 pt tall labels, the second reaching `depth` points up into the first.
/// A sentence with a link in it, drawn as three pieces in one wrapped row, then one label of
/// several styles that wraps. Each piece after the first starts where the last one stopped.
fn linked_sentence(width: f32) -> Scene {
    build(&capture(vec2(width, 300.0), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label("Your notes stay here. Read");
            let _ = ui.link("Keyboard shortcuts");
            ui.label("for every key the app knows.");
        });
        let mut job = egui::text::LayoutJob::default();
        for (words, color) in [
            ("A bold start, ", Color32::BLACK),
            (
                "then plain words that wrap onto a row below ",
                Color32::DARK_RED,
            ),
            ("and an end.", Color32::BLACK),
        ] {
            job.append(
                words,
                0.0,
                egui::text::TextFormat::simple(Default::default(), color),
            );
        }
        ui.label(job);
    }))
}

#[test]
fn pieces_of_one_wrapped_line_never_overlap() {
    for width in [400.0, 250.0] {
        let s = linked_sentence(width);
        let overlaps = kinds(&s, "OVERLAP");
        assert!(
            overlaps.is_empty(),
            "at {width}: {overlaps:?}\n{}",
            rows(&s)
        );
        let link = s
            .widgets
            .iter()
            .find(|w| w.role == "link")
            .expect("the link");
        let run = s
            .texts
            .iter()
            .find(|t| t.text == "Keyboard shortcuts")
            .expect("the link's words");
        assert!(
            (run.rect.min.x - link.rect.min.x).abs() < 1.0,
            "at {width}: words drawn at {:?}, read at {:?}",
            link.rect,
            run.rect
        );
    }
}

fn two_labels(depth: f32) -> Scene {
    scene(move |ui| {
        put_label(ui, at(20.0, 20.0, 200.0, 20.0), Label::new("Groceries"));
        put_label(
            ui,
            at(40.0, 35.0 - depth, 200.0, 20.0),
            Label::new("$288.10"),
        );
    })
}

#[test]
fn overlap_grades_by_depth() {
    let deep = kinds(&two_labels(5.0), "OVERLAP");
    assert_eq!(deep.len(), 1, "{deep:?}");
    assert_eq!(deep[0].0, Severity::Error);
    assert_eq!(severities(&two_labels(1.5), "OVERLAP"), [Severity::Note]);
    assert!(kinds(&two_labels(-4.0), "OVERLAP").is_empty());
}

fn colored(color: Color32, size: f32, enabled: bool) -> Scene {
    scene(move |ui| {
        page_bg(ui, Color32::WHITE);
        let mut child = ui.new_child(UiBuilder::new().max_rect(at(20.0, 20.0, 300.0, 40.0)));
        child.add_enabled(
            enabled,
            Button::new(RichText::new("Pay rent").size(size).color(color)).frame(false),
        );
    })
}

#[test]
fn low_contrast_grades_by_wcag_floor_and_exempts_disabled() {
    let graded = |gray: u8, size: f32, enabled: bool| {
        severities(
            &colored(Color32::from_gray(gray), size, enabled),
            "LOW_CONTRAST",
        )
    };
    assert_eq!(graded(0xC0, 14.0, true), [Severity::Error]);
    assert_eq!(graded(0x8A, 14.0, true), [Severity::Warn]);
    assert!(
        graded(0x8A, 26.0, true).is_empty(),
        "large text has a 3:1 floor"
    );
    assert!(graded(0xC0, 14.0, false).is_empty(), "disabled is exempt");
    assert!(graded(0x20, 14.0, true).is_empty());
}

const NAVY: Color32 = Color32::from_rgb(20, 40, 90);

/// Words drawn centred at `p` with the painter.
fn words_at(ui: &egui::Ui, p: Pos2, text: &str, color: Color32) {
    ui.painter().text(
        p,
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(14.0),
        color,
    );
}

/// The words a LOW_CONTRAST flag names, on a white page with `draw` on it.
fn faint(draw: impl Fn(&mut egui::Ui) + 'static) -> Vec<String> {
    let s = scene(move |ui| {
        page_bg(ui, Color32::WHITE);
        draw(ui);
    });
    kinds(&s, "LOW_CONTRAST")
        .into_iter()
        .map(|(_, d)| d)
        .collect()
}

/// A frameless button on a white page whose words are drawn in `rest`, as a control that shows
/// its words only under the pointer is drawn while the pointer is away.
fn quiet_button(rest: Color32) -> Scene {
    scene(move |ui| {
        page_bg(ui, Color32::WHITE);
        ui.put(
            at(20.0, 20.0, 60.0, 20.0),
            Button::new(RichText::new("Open").color(rest)).frame(false),
        );
        ui.label(RichText::new("Page words").color(Color32::BLACK));
    })
}

#[test]
fn words_drawn_with_no_visible_ink_neither_print_nor_flag() {
    for rest in [Color32::TRANSPARENT, Color32::WHITE] {
        let s = quiet_button(rest);
        let runs: Vec<&str> = s.texts.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(runs, ["Page words"], "{rest:?}");
        let faint = kinds(&s, "LOW_CONTRAST");
        assert!(faint.is_empty(), "{rest:?} {faint:?}");
        let open = s.widgets.iter().find(|w| w.name == "Open").expect("Open");
        assert_eq!(open.unpainted, rest == Color32::TRANSPARENT, "{rest:?}");
    }
    let gray = quiet_button(Color32::from_gray(160));
    assert_eq!(kinds(&gray, "LOW_CONTRAST").len(), 1);
}

#[test]
fn low_contrast_reads_a_round_badge_by_its_colour() {
    let flags = faint(|ui| {
        ui.painter().circle_filled(pos2(60.0, 60.0), 30.0, NAVY);
        words_at(ui, pos2(60.0, 60.0), "12", Color32::WHITE);
        ui.painter().circle_filled(pos2(60.0, 160.0), 30.0, NAVY);
        words_at(ui, pos2(60.0, 160.0), "34", Color32::from_rgb(30, 50, 100));
    });
    assert_eq!(flags.len(), 1, "{flags:?}");
    assert!(flags[0].starts_with("\"34\""), "{flags:?}");
}

#[test]
fn low_contrast_leaves_text_on_a_drawn_shape_or_image_unjudged() {
    let flags = faint(|ui| {
        let arrow = vec![
            pos2(150.0, 40.0),
            pos2(300.0, 40.0),
            pos2(310.0, 60.0),
            pos2(300.0, 80.0),
            pos2(150.0, 80.0),
        ];
        ui.painter()
            .add(egui::Shape::convex_polygon(arrow, NAVY, egui::Stroke::NONE));
        words_at(ui, pos2(225.0, 60.0), "Next step", Color32::WHITE);
        let dark = egui::ColorImage::filled([4, 4], NAVY);
        let tex = ui.ctx().load_texture("dark", dark, Default::default());
        let r = at(20.0, 120.0, 200.0, 80.0);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter().image(tex.id(), r, uv, Color32::WHITE);
        words_at(ui, r.center(), "Summer sale", Color32::WHITE);
        words_at(ui, pos2(320.0, 160.0), "Beside it", Color32::from_gray(235));
    });
    assert_eq!(flags.len(), 1, "{flags:?}");
    assert!(flags[0].starts_with("\"Beside it\""), "{flags:?}");
}

#[test]
fn low_contrast_reads_the_words_own_background() {
    let flags = faint(|ui| {
        ui.painter()
            .rect_filled(at(0.0, 150.0, 400.0, 60.0), 0.0, Color32::from_gray(20));
        let mut child = ui.new_child(UiBuilder::new().max_rect(at(20.0, 170.0, 200.0, 20.0)));
        child.horizontal(|ui| {
            ui.label(
                RichText::new("WARN")
                    .color(Color32::BLACK)
                    .background_color(Color32::YELLOW),
            );
            ui.label(
                RichText::new("HUSH")
                    .color(Color32::from_gray(40))
                    .background_color(Color32::from_gray(60)),
            );
        });
    });
    assert_eq!(flags.len(), 1, "{flags:?}");
    assert!(flags[0].starts_with("\"HUSH\""), "{flags:?}");
}

#[test]
fn low_contrast_judges_every_section_of_a_run() {
    let flags = faint(|ui| {
        let mut job = egui::text::LayoutJob::default();
        for (text, gray) in [("Due ", 20), ("tomorrow", 230)] {
            job.append(
                text,
                0.0,
                egui::TextFormat::simple(
                    egui::FontId::proportional(14.0),
                    Color32::from_gray(gray),
                ),
            );
        }
        ui.label(job);
    });
    assert_eq!(flags.len(), 1, "{flags:?}");
    assert!(
        flags[0].contains("1.2:1"),
        "the faint section's ratio: {flags:?}"
    );
}

fn export_at(x: f32) -> Scene {
    scene(move |ui| {
        ui.put(at(x, 20.0, 84.0, 24.0), Button::new("Export"));
    })
}

#[test]
fn offscreen_fires_on_a_button_past_the_window() {
    let past = kinds(&export_at(SIZE.x - 80.0), "OFFSCREEN");
    assert_eq!(past.len(), 1, "{past:?}");
    assert_eq!(past[0].0, Severity::Warn);
    assert!(
        past[0].1.contains("4 pt past the right edge"),
        "{}",
        past[0].1
    );
    assert!(kinds(&export_at(SIZE.x - 90.0), "OFFSCREEN").is_empty());
}

fn gear(labelled: bool) -> Scene {
    scene(move |ui| {
        let r = at(20.0, 20.0, 30.0, 30.0);
        if labelled {
            ui.put(r, Button::new("Settings"));
            return;
        }
        let resp = ui.allocate_rect(r, Sense::click());
        ui.painter()
            .circle_filled(resp.rect.center(), 8.0, Color32::GRAY);
    })
}

#[test]
fn unlabelled_fires_on_a_clickable_with_no_words() {
    let flags = kinds(&gear(false), "UNLABELLED");
    assert_eq!(flags.len(), 1, "{flags:?}");
    assert_eq!(flags[0].0, Severity::Error);
    assert!(kinds(&gear(true), "UNLABELLED").is_empty());
}

#[test]
fn a_label_or_link_wrapped_over_rows_reads_as_one_widget() {
    for width in [150.0, 250.0, 400.0] {
        let s = linked_sentence(width);
        let text = rows(&s);
        assert!(!find(&s, "").contains("unknown"), "at {width}: {text}");
        assert!(kinds(&s, "UNLABELLED").is_empty(), "at {width}: {text}");
        let links = s.widgets.iter().filter(|w| w.role == "link").count();
        assert_eq!(links, 1, "at {width}: {text}");
    }
}

#[test]
fn a_wrapped_label_or_link_lists_its_words_once() {
    for width in [250.0, 400.0] {
        let s = linked_sentence(width);
        let all = find(&s, "");
        for words in ["Keyboard shortcuts", "for every key the app knows."] {
            let times = all.matches(&format!("\"{words}\"")).count();
            assert_eq!(times, 1, "at {width}: {all}");
        }
    }
}

/// A link that wraps, then a link and a bare click box set on its last row.
fn controls_after_a_wrapped_link() -> Scene {
    build(&capture(vec2(250.0, 300.0), |ui| {
        ui.horizontal_wrapped(|ui| {
            let _ = ui.link("Keyboard shortcuts for every key the app knows");
            let _ = ui.link("Help");
            let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::click());
            ui.painter().circle_filled(r.center(), 4.0, Color32::GRAY);
        });
    }))
}

#[test]
fn controls_after_a_wrapped_link_on_its_last_row_still_read() {
    let s = controls_after_a_wrapped_link();
    let text = rows(&s);
    let link = s.widgets.iter().find(|w| w.role == "link").expect("link");
    assert!(link.rect.height() > 20.0, "the link wraps: {text}");
    let help = s.widgets.iter().find(|w| w.name == "Help");
    assert!(
        help.is_some_and(|h| h.rect.min.y > link.rect.min.y + 10.0),
        "{text}"
    );
    assert_eq!(kinds(&s, "UNLABELLED").len(), 1, "the bare box: {text}");
}

#[test]
fn a_clickable_with_no_box_on_screen_neither_prints_nor_flags() {
    let s = scene(|ui| {
        ui.label("Top");
        // A `Ui` that senses clicks yet holds nothing ends with no box at all.
        ui.scope_builder(UiBuilder::new().sense(Sense::click()), |_| {});
        let _ = ui.new_child(UiBuilder::new().sense(Sense::click()));
    });
    let text = rows(&s);
    assert!(!text.contains("inf"), "{text}");
    assert!(kinds(&s, "UNLABELLED").is_empty(), "{text}");
    assert!(find(&s, "").contains("Top"));
    assert!(!find(&s, "").contains("inf"), "{}", find(&s, ""));
}

#[test]
fn missing_glyph_fires_on_a_character_the_fonts_lack() {
    let s = scene(|ui| {
        ui.label("Name: 한글");
    });
    let flags = kinds(&s, "MISSING_GLYPH");
    assert_eq!(flags.len(), 1, "{flags:?}");
    assert!(flags[0].1.contains("U+D55C"), "{}", flags[0].1);
    // The mark after the letter picks its style and draws nothing.
    let plain = scene(|ui| {
        ui.label("Name: Café\u{fe0f}");
    });
    assert!(
        kinds(&plain, "MISSING_GLYPH").is_empty(),
        "{:?}",
        plain.flags
    );
}

fn amounts(shift: f32, values: [&'static str; 5]) -> Scene {
    scene(move |ui| {
        for (i, v) in values.iter().enumerate() {
            let dx = match i == 3 {
                true => shift,
                false => 0.0,
            };
            put_label_right(ui, at(100.0 + dx, 20.0 + i as f32 * 30.0, 100.0, 22.0), v);
        }
    })
}

#[test]
fn misaligned_grades_by_distance_and_ignores_equal_widths() {
    let mixed = ["$412.30", "$84.10", "$96.55", "$1,018.99", "$249.00"];
    assert_eq!(
        severities(&amounts(2.0, mixed), "MISALIGNED"),
        [Severity::Warn]
    );
    assert_eq!(
        severities(&amounts(1.0, mixed), "MISALIGNED"),
        [Severity::Note]
    );
    assert!(kinds(&amounts(0.0, mixed), "MISALIGNED").is_empty());
    // Left-aligned words of one width share a right edge by chance; that is no column.
    let same = scene(|ui| {
        for i in 0..5 {
            let dx = match i == 3 {
                true => 2.0,
                false => 0.0,
            };
            put_label(
                ui,
                at(100.0 + dx, 20.0 + i as f32 * 30.0, 100.0, 22.0),
                Label::new("0000"),
            );
        }
    });
    assert!(
        kinds(&same, "MISALIGNED")
            .iter()
            .all(|f| f.1.contains("left")),
        "{:?}",
        same.flags
    );
}

/// A column of page labels, then `extra` beside it.
fn column_beside(extra: impl Fn(&mut egui::Ui) + 'static) -> Scene {
    scene(move |ui| {
        for t in [
            "Tasks",
            "New task here",
            "0 open",
            "details open 0.00",
            "keys",
        ] {
            ui.label(t);
        }
        extra(ui);
    })
}

#[test]
fn misaligned_compares_text_in_one_frame_window_and_layer() {
    let framed = column_beside(|ui| {
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.label("Drop a file here");
        });
    });
    let window = column_beside(|ui| {
        Window::new("Help")
            .fixed_pos(pos2(3.0, 150.0))
            .show(ui.ctx(), |ui| {
                ui.label("Type a task and press Enter.");
            });
    });
    let popup = column_beside(|ui| {
        egui::Area::new(egui::Id::unique("tip"))
            .order(egui::Order::Tooltip)
            .fixed_pos(pos2(4.0, 200.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.label("Removes the task for good");
                });
            });
    });
    for s in [framed, window, popup] {
        assert!(kinds(&s, "MISALIGNED").is_empty(), "{:?}", s.flags);
    }
}

/// Task rows of a checkbox, a name, a tag, and a button; `low` sets row 2's name lower.
fn tagged_rows(low: f32) -> Scene {
    scene(move |ui| {
        for (i, name) in [
            "Buy milk",
            "Renew passport",
            "Call the bank",
            "Water plants",
        ]
        .iter()
        .enumerate()
        {
            ui.horizontal(|ui| {
                let mut done = false;
                ui.checkbox(&mut done, "");
                let (mut rect, _) = ui.allocate_exact_size(vec2(120.0, 18.0), Sense::hover());
                if i == 2 {
                    rect = rect.translate(vec2(0.0, low));
                }
                let row = UiBuilder::new()
                    .max_rect(rect)
                    .layout(Layout::left_to_right(Align::Center));
                ui.scope_builder(row, |ui| ui.label(*name));
                ui.label("Home");
                let _ = ui.button("Delete");
            });
        }
    })
}

#[test]
fn misaligned_fires_on_text_set_low_in_its_row() {
    let flags = kinds(&tagged_rows(3.0), "MISALIGNED");
    assert_eq!(flags.len(), 1, "{flags:?}");
    assert_eq!(flags[0].0, Severity::Warn);
    assert!(
        flags[0].1.starts_with("\"Call the bank\" sits 2 pt below"),
        "{flags:?}"
    );
    assert!(kinds(&tagged_rows(0.0), "MISALIGNED").is_empty());
    assert!(
        kinds(&tagged_rows(1.0), "MISALIGNED").is_empty(),
        "under 2 pt reads as rounding"
    );
}

fn banner(y: f32, color: Color32) -> Scene {
    scene(move |ui| {
        ui.put(at(20.0, 20.0, 110.0, 28.0), Button::new("Add account"));
        ui.painter()
            .rect_filled(at(60.0, y, 250.0, 32.0), 4.0, color);
    })
}

#[test]
fn covered_fires_when_later_paint_hides_a_control() {
    let warm = Color32::from_rgb(0xFB, 0xE3, 0xB8);
    let flags = kinds(&banner(30.0, warm), "COVERED");
    assert_eq!(flags.len(), 1, "{flags:?}");
    assert_eq!(flags[0].0, Severity::Warn);
    assert!(kinds(&banner(60.0, warm), "COVERED").is_empty());
    assert!(
        kinds(&banner(30.0, Color32::from_black_alpha(70)), "COVERED").is_empty(),
        "a dimming scrim hides nothing"
    );
}

#[test]
fn covered_stays_quiet_on_a_control_that_holds_a_control() {
    let s = scene(|ui| {
        let card = at(20.0, 20.0, 240.0, 40.0);
        let _ = ui.interact(card, egui::Id::unique("card"), Sense::click());
        ui.painter().rect_filled(card, 4.0, Color32::from_gray(40));
        ui.painter().text(
            card.left_center() + vec2(8.0, 0.0),
            egui::Align2::LEFT_CENTER,
            "Chequing",
            egui::FontId::proportional(14.0),
            Color32::WHITE,
        );
        ui.put(at(170.0, 26.0, 80.0, 28.0), Button::new("Open"));
    });
    assert!(kinds(&s, "COVERED").is_empty(), "{:?}", s.flags);
}

fn window_over_labels() -> Scene {
    scene(|ui| {
        for i in 0..8 {
            ui.label(format!("Account number {i} with its balance"));
        }
        Window::new("Confirm")
            .fixed_pos(pos2(20.0, 30.0))
            .show(ui.ctx(), |ui| {
                ui.label("Delete this account?");
                let _ = ui.button("Delete");
            });
    })
}

#[test]
fn a_window_over_page_text_raises_no_overlap() {
    let s = window_over_labels();
    assert!(kinds(&s, "OVERLAP").is_empty(), "{:?}", s.flags);
}

#[test]
fn page_text_under_a_window_reads_covered() {
    let text = rows(&window_over_labels());
    let under = text
        .lines()
        .find(|l| l.contains("Account number 3"))
        .expect("a page label under the window");
    assert!(under.contains("(covered)"), "{text}");
    let clear = text
        .lines()
        .find(|l| l.contains("Account number 7"))
        .expect("a page label below the window");
    assert!(!clear.contains("covered"), "{text}");
    assert!(!text.contains("Delete this account?\"(covered)"), "{text}");
}

/// Page rows whose words start under a pop-up menu of dates.
fn menu_over_rows() -> Scene {
    scene(|ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            for i in 0..6 {
                ui.horizontal(|ui| {
                    ui.add_space(70.0);
                    ui.label(format!("Charge {i}"));
                });
            }
        });
        egui::Area::new(egui::Id::unique("dates"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(60.0, 30.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    for d in ["Today", "This week", "This month"] {
                        let _ = ui.button(d);
                    }
                });
            });
    })
}

#[test]
fn a_menus_own_buttons_are_not_covered_and_the_rows_under_it_are() {
    let s = menu_over_rows();
    let text = rows(&s);
    assert!(kinds(&s, "COVERED").is_empty(), "{:?}", s.flags);
    let under = text
        .lines()
        .find(|l| l.contains("Charge 2"))
        .expect("a row under the menu");
    assert!(under.contains("label \"Charge 2\"(covered)"), "{text}");
    assert!(
        !text.contains("text \"Charge"),
        "each row's words list once: {text}"
    );
}

/// Page controls under a modal, whose backdrop dims the page and takes every click on it.
fn page_under_modal() -> Scene {
    scene(|ui| {
        ui.horizontal(|ui| {
            ui.label("Savings");
            let _ = ui.button("Edit");
            let _ = ui.add_enabled(false, Button::new("Archive"));
        });
        for i in 0..6 {
            let _ = ui.button(format!("Goal {i}"));
        }
        egui::Modal::new(egui::Id::unique("confirm")).show(ui.ctx(), |ui| {
            ui.label("Delete this goal?");
            let _ = ui.button("Delete");
        });
    })
}

#[test]
fn controls_under_a_modal_read_covered_and_one_flag_counts_the_live_ones() {
    let s = page_under_modal();
    let text = rows(&s);
    for name in ["Savings", "Edit", "Archive", "Goal 0", "Goal 5"] {
        let w = s.widgets.iter().find(|w| w.name == name).expect(name);
        assert!(w.covered, "{name}: {text}");
    }
    let delete = s
        .widgets
        .iter()
        .find(|w| w.name == "Delete")
        .expect("Delete");
    assert!(!delete.covered, "{text}");
    let flags = kinds(&s, "COVERED");
    assert_eq!(flags.len(), 1, "{flags:?}");
    assert!(
        flags[0].1.starts_with("7 controls lie under a modal"),
        "{flags:?}"
    );
}

/// Rows of controls under a wide pop-up list, like a command palette, that sits over the
/// middle of the rows and draws its own opaque frame; with `backdrop`, over a faint scrim
/// laid across the window that takes every click outside the list.
fn rows_under_palette(backdrop: bool) -> Scene {
    scene(move |ui| {
        for i in 0..8 {
            ui.horizontal(|ui| {
                let _ = ui.add_sized([360.0, 20.0], Button::new(format!("Charge {i}")));
            });
        }
        let screen = ui.ctx().content_rect();
        if backdrop {
            egui::Area::new(egui::Id::unique("scrim"))
                .order(egui::Order::Middle)
                .fixed_pos(screen.min)
                .show(ui.ctx(), |ui| {
                    ui.painter()
                        .rect_filled(screen, 0.0, Color32::from_black_alpha(60));
                    let _ = ui.allocate_rect(screen, Sense::click());
                });
        }
        egui::Area::new(egui::Id::unique("palette"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(60.0, 40.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(240.0);
                    for cmd in ["Open ledger", "Add rule", "Export"] {
                        let _ = ui.button(cmd);
                    }
                });
            });
    })
}

#[test]
fn controls_mostly_under_a_popup_that_takes_the_pointer_read_covered() {
    let s = rows_under_palette(false);
    let text = rows(&s);
    let charge = |i: usize| {
        s.widgets
            .iter()
            .find(|w| w.name == format!("Charge {i}"))
            .expect("a row")
    };
    assert!(charge(2).covered, "{text}");
    assert!(!charge(7).covered, "{text}");
    let export = s
        .widgets
        .iter()
        .find(|w| w.name == "Export")
        .expect("Export");
    assert!(!export.covered, "{text}");
}

#[test]
fn controls_under_a_backdrop_that_takes_every_click_read_covered() {
    let s = rows_under_palette(true);
    let text = rows(&s);
    for i in [0, 2, 7] {
        let row = s.widgets.iter().find(|w| w.name == format!("Charge {i}"));
        assert!(row.expect("a row").covered, "Charge {i}: {text}");
    }
    let export = s
        .widgets
        .iter()
        .find(|w| w.name == "Export")
        .expect("Export");
    assert!(!export.covered, "{text}");
    let flags = kinds(&s, "COVERED");
    let fold: Vec<&String> = flags
        .iter()
        .map(|(_, d)| d)
        .filter(|d| d.contains("controls lie under"))
        .collect();
    assert_eq!(fold.len(), 1, "{flags:?}");
    assert!(fold[0].contains("takes the pointer"), "{fold:?}");
}

/// Tabs drawn with the painter, under a backdrop that spans the window to catch clicks.
fn tabs_under_backdrop() -> Scene {
    scene(|ui| {
        egui::Panel::top("tabs").show(ui, |ui| {
            ui.horizontal(|ui| {
                for name in ["Overview", "Ledger", "Tools"] {
                    let (r, _) = ui.allocate_exact_size(vec2(80.0, 24.0), Sense::click());
                    let font = egui::FontId::proportional(14.0);
                    let ink = ui.visuals().text_color();
                    ui.painter()
                        .text(r.center(), egui::Align2::CENTER_CENTER, name, font, ink);
                }
            });
        });
        let screen = ui.ctx().content_rect();
        egui::Area::new(egui::Id::unique("backdrop"))
            .order(egui::Order::Foreground)
            .fixed_pos(Pos2::ZERO)
            .show(ui.ctx(), |ui| {
                let _ = ui.allocate_rect(screen, Sense::click());
            });
    })
}

#[test]
fn tabs_keep_their_words_under_a_backdrop_that_spans_the_window() {
    let s = tabs_under_backdrop();
    for name in ["Overview", "Ledger", "Tools"] {
        assert!(
            s.widgets.iter().any(|w| w.clickable && w.name == name),
            "{}",
            rows(&s)
        );
    }
    assert!(
        !s.widgets.iter().any(|w| w.name.contains("Overview Ledger")),
        "{}",
        rows(&s)
    );
}

#[test]
fn a_window_keeps_its_words_from_a_click_area_under_it() {
    let s = scene(|ui| {
        let r = at(40.0, 60.0, 20.0, 20.0);
        let _ = ui.allocate_rect(r, Sense::click());
        Window::new("Notice")
            .fixed_pos(pos2(20.0, 30.0))
            .title_bar(false)
            .show(ui.ctx(), |ui| {
                ui.allocate_space(vec2(150.0, 30.0));
                ui.painter().text(
                    pos2(48.0, 70.0),
                    egui::Align2::LEFT_CENTER,
                    "Saved to disk",
                    egui::FontId::proportional(14.0),
                    Color32::WHITE,
                );
            });
    });
    let saved = s
        .widgets
        .iter()
        .find(|w| w.name == "Saved to disk")
        .expect("the window's words");
    assert_eq!(saved.role, "text", "{}", rows(&s));
    assert!(
        saved
            .layer
            .is_some_and(|l| l.order != egui::Order::Background)
    );
}

#[test]
fn a_window_never_shares_a_row_line_with_the_page() {
    let text = rows(&window_over_labels());
    let line = text
        .lines()
        .find(|l| l.contains("Delete this account?"))
        .expect("the window's label");
    assert!(!line.contains("Account number"), "{text}");
}

/// Rows whose "Pick one" button paints nothing until its row is hovered, and whose "Clear"
/// button paints its words with no ink.
fn rows_with_hover_buttons() -> Scene {
    scene(|ui| {
        for i in 0..3 {
            ui.horizontal(|ui| {
                ui.label(format!("Item {i}"));
                ui.scope(|ui| {
                    ui.set_opacity(0.0);
                    let _ = ui.button("Pick one");
                });
                let clear = egui::RichText::new("Clear").color(Color32::TRANSPARENT);
                let _ = ui.add(Button::new(clear).frame(false));
            });
        }
    })
}

#[test]
fn a_control_that_paints_nothing_stays_out_of_the_rows() {
    let s = rows_with_hover_buttons();
    let text = rows(&s);
    assert!(!text.contains("Pick one"), "{text}");
    assert!(
        !text.contains("Clear"),
        "words drawn with no ink draw nothing: {text}"
    );
    assert!(
        text.contains("6 more widgets drawn with no paint"),
        "{text}"
    );
    let found = find(&s, "Pick one");
    assert!(found.contains(":button \"Pick one\"(unpainted)"), "{found}");
    let found = find(&s, "Clear");
    assert!(found.contains(":button \"Clear\"(unpainted)"), "{found}");
    assert!(kinds(&s, "UNLABELLED").is_empty(), "{:?}", s.flags);
}

/// A row whose star button draws its frame and words wholly transparent until hovered, as a
/// control shown only under the pointer is drawn while the pointer is away; and whose blank
/// button draws only spaces.
fn row_with_ghost_star(rest: Color32) -> Scene {
    scene(move |ui| {
        ui.horizontal(|ui| {
            ui.label("Groceries");
            let star = ui.put(at(120.0, 8.0, 24.0, 20.0), Button::new("").frame(false));
            ui.painter().rect(
                star.rect,
                3.0,
                rest,
                egui::Stroke::new(1.0, rest),
                egui::StrokeKind::Inside,
            );
            ui.painter().text(
                star.rect.center(),
                egui::Align2::CENTER_CENTER,
                "\u{2726}",
                egui::FontId::proportional(14.0),
                rest,
            );
            let _ = ui.put(at(160.0, 8.0, 40.0, 20.0), Button::new("   ").frame(false));
        });
    })
}

#[test]
fn a_control_drawn_with_no_ink_reads_unpainted() {
    let s = row_with_ghost_star(Color32::TRANSPARENT);
    let ghosts: Vec<&Widget> = s.widgets.iter().filter(|w| w.role == "button").collect();
    assert_eq!(ghosts.len(), 2, "{}", rows(&s));
    assert!(ghosts.iter().all(|w| w.unpainted), "{ghosts:?}");
    assert!(!rows(&s).contains(":button"), "{}", rows(&s));
    let shown = row_with_ghost_star(Color32::from_gray(90));
    let star = shown
        .widgets
        .iter()
        .find(|w| w.role == "button" && w.rect.min.x < 150.0)
        .expect("the star");
    assert!(!star.unpainted, "{star:?}");
}

#[test]
fn placeholder_fires_on_template_slots_and_markers() {
    for text in [
        "Signed in as {name}",
        "TODO: wire this",
        "Total: $NaN",
        "Lorem ipsum dolor",
    ] {
        let s = scene(move |ui| {
            ui.label(text);
        });
        assert_eq!(kinds(&s, "PLACEHOLDER").len(), 1, "{text}");
    }
    for text in ["Signed in as Sam", "My todo list", "Banana", "Set {} aside"] {
        let s = scene(move |ui| {
            ui.label(text);
        });
        assert!(kinds(&s, "PLACEHOLDER").is_empty(), "{text}");
    }
}

#[test]
fn labels_set_flush_side_by_side_list_each_word_once() {
    let s = scene(|ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for words in ["Hi ", "there, world", "!", " Balance due"] {
                ui.label(words);
            }
        });
    });
    let text = rows(&s);
    assert_eq!(text.matches("there, world").count(), 1, "{text}");
    assert!(!text.contains("text \""), "{text}");
}

#[test]
fn a_menu_backdrop_is_no_control() {
    let s = scene(|ui| {
        let _ = ui.button("Page button");
        egui::Area::new(egui::Id::unique("menu"))
            .movable(false)
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(50.0, 50.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    let _ = ui.button("Home");
                    let _ = ui.button("Work");
                });
            });
    });
    assert!(
        s.widgets.iter().all(|w| w.role != "unknown"),
        "{}",
        rows(&s)
    );
    assert!(kinds(&s, "UNLABELLED").is_empty(), "{:?}", s.flags);
    assert!(kinds(&s, "COVERED").is_empty(), "{:?}", s.flags);
}

#[test]
fn turned_text_reads_in_the_box_it_fills() {
    let s = scene(|ui| {
        let galley = ui.painter().layout_no_wrap(
            "Monthly spending".to_owned(),
            egui::FontId::proportional(14.0),
            Color32::WHITE,
        );
        let side = egui::epaint::TextShape::new(pos2(380.0, 200.0), galley, Color32::WHITE)
            .with_angle(-std::f32::consts::FRAC_PI_2);
        ui.painter().add(side);
    });
    assert!(s.flags.is_empty(), "{:?}", s.flags);
    let item = s
        .widgets
        .iter()
        .find(|w| w.name == "Monthly spending")
        .expect("the label");
    let screen = Rect::from_min_size(Pos2::ZERO, SIZE);
    assert!(screen.contains_rect(item.rect), "{:?}", item.rect);
    assert!(item.rect.height() > item.rect.width(), "{:?}", item.rect);
}

// ---- boxes match paint ----

#[test]
fn a_picker_label_sits_where_its_words_are_drawn() {
    let s = scene(|ui| {
        egui::ComboBox::from_label("List")
            .selected_text("Home")
            .show_ui(ui, |_| {});
    });
    let picker = s
        .widgets
        .iter()
        .find(|w| w.role == "combobox")
        .expect("the picker");
    let label = s
        .widgets
        .iter()
        .find(|w| w.role == "label" && w.name == "List")
        .expect("the label");
    let words = s
        .texts
        .iter()
        .find(|t| t.text == "List")
        .expect("the words");
    assert!(
        label.rect.min.x >= picker.rect.max.x,
        "{:?} vs {:?}",
        label.rect,
        picker.rect
    );
    assert!(
        (label.rect.min - words.rect.min).length() < 0.5,
        "{:?} vs {:?}",
        label.rect,
        words.rect
    );
    assert!(
        (label.rect.max - words.rect.max).length() < 0.5,
        "{:?} vs {:?}",
        label.rect,
        words.rect
    );
}

#[test]
fn a_filled_band_reads_as_a_filled_shape() {
    let s = scene(|ui| {
        let points = (0..=4)
            .map(|i| egui::epaint::BandPoint::new(20.0 + 40.0 * i as f32, 30.0..=50.0))
            .collect();
        let band = egui::epaint::BandShape::new(points, NAVY, egui::Stroke::NONE);
        ui.painter().add(band);
    });
    let band = s
        .fills
        .iter()
        .find(|f| f.kind == FillKind::Shape)
        .expect("the band");
    assert!(
        (band.rect.min - pos2(20.0, 30.0)).length() < 1.0,
        "{:?}",
        band.rect
    );
    assert!(
        (band.rect.max - pos2(180.0, 50.0)).length() < 1.0,
        "{:?}",
        band.rect
    );
}

#[test]
fn a_cleared_hole_reads_as_paint_the_scene_cannot_see() {
    let flags = faint(|ui| {
        let hole = at(20.0, 20.0, 200.0, 60.0);
        ui.painter().add(egui::Shape::Clear(hole));
        words_at(ui, hole.center(), "Map view", Color32::from_gray(250));
    });
    assert!(flags.is_empty(), "{flags:?}");
    let s = scene(|ui| {
        ui.painter()
            .add(egui::Shape::Clear(at(20.0, 20.0, 200.0, 60.0)));
    });
    let hole = s
        .widgets
        .iter()
        .find(|w| w.role == "canvas")
        .expect("the hole");
    assert_eq!(hole.rect, at(20.0, 20.0, 200.0, 60.0));
}

#[test]
fn blank_words_on_a_background_read_as_a_fill() {
    let s = scene(|ui| {
        let mut job = egui::text::LayoutJob::default();
        let format = egui::TextFormat {
            background: NAVY,
            ..Default::default()
        };
        job.append("    ", 0.0, format);
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        ui.painter()
            .galley(pos2(50.0, 50.0), galley, Color32::BLACK);
    });
    let fill = s
        .fills
        .iter()
        .find(|f| f.color == NAVY)
        .expect("the background");
    assert_eq!(fill.kind, FillKind::Color);
    assert!(
        fill.rect.contains(pos2(55.0, 55.0)) && fill.rect.width() > 10.0,
        "{:?}",
        fill.rect
    );
}

#[test]
fn a_layer_scaled_after_layout_reads_where_it_is_drawn() {
    let s = scene(|ui| {
        let area = egui::Area::new(egui::Id::unique("growing"))
            .fixed_pos(pos2(100.0, 100.0))
            .show(ui.ctx(), |ui| ui.label("Growing popup"));
        let half = egui::emath::TSTransform::new(vec2(50.0, 50.0), 0.5);
        ui.ctx()
            .transform_layer_shapes_after_rounding(area.response.layer_id, half);
    });
    let words = s
        .texts
        .iter()
        .find(|t| t.text == "Growing popup")
        .expect("the words");
    assert!(
        (words.rect.min - pos2(100.0, 100.0)).length() < 1.0,
        "{:?}",
        words.rect
    );
    assert!(words.rect.height() < 10.0, "{:?}", words.rect);
}

// ---- refs ----

fn task_list(tasks: &[&'static str]) -> Scene {
    let tasks = tasks.to_vec();
    scene(move |ui| {
        for t in &tasks {
            ui.horizontal(|ui| {
                ui.label(*t);
                let _ = ui.button("Delete");
            });
        }
    })
}

/// Each task's Delete button ref, by the task's words.
fn delete_refs(s: &Scene) -> HashMap<String, String> {
    let labels: Vec<&Widget> = s.widgets.iter().filter(|w| w.role == "label").collect();
    s.widgets
        .iter()
        .filter(|w| w.name == "Delete")
        .map(|b| {
            let row = labels
                .iter()
                .find(|l| (l.rect.center().y - b.rect.center().y).abs() < 6.0)
                .expect("a label on the row");
            (row.name.clone(), b.r#ref.clone())
        })
        .collect()
}

#[test]
fn deleting_a_row_leaves_every_other_ref_unchanged() {
    let before = delete_refs(&task_list(&[
        "Pay rent",
        "Buy milk",
        "Call mom",
        "Book flight",
    ]));
    let after = delete_refs(&task_list(&["Pay rent", "Call mom", "Book flight"]));
    for (task, r) in &after {
        assert_eq!(before.get(task), Some(r), "{task}");
    }
    assert!(
        !after.values().any(|r| *r == before["Buy milk"]),
        "the deleted row's ref is gone"
    );
}

#[test]
fn inserting_a_row_above_leaves_every_other_ref_unchanged() {
    let before = delete_refs(&task_list(&["Pay rent", "Buy milk"]));
    let after = delete_refs(&task_list(&["Water plants", "Pay rent", "Buy milk"]));
    assert_eq!(before["Pay rent"], after["Pay rent"]);
    assert_eq!(before["Buy milk"], after["Buy milk"]);
}

#[test]
fn identical_rows_get_distinct_stable_refs() {
    let refs = |s: &Scene| {
        s.widgets
            .iter()
            .filter(|w| w.name == "Delete")
            .map(|w| w.r#ref.clone())
            .collect::<Vec<_>>()
    };
    let a = refs(&task_list(&["Buy milk", "Buy milk"]));
    let b = refs(&task_list(&["Buy milk", "Buy milk"]));
    assert_eq!(a.len(), 2);
    assert_ne!(a[0], a[1]);
    assert_eq!(a, b);
}

/// Switches, each on a row below its title, so no text shares a switch's row.
fn switches(on: [bool; 4]) -> Scene {
    scene(move |ui| {
        for (i, on) in on.iter().enumerate() {
            ui.label(format!("Tool {i}"));
            let mut v = *on;
            let words = if v { "On" } else { "Off" };
            ui.toggle_value(&mut v, words);
        }
    })
}

/// Each switch's ref, top to bottom.
fn switch_refs(s: &Scene) -> Vec<String> {
    s.widgets
        .iter()
        .filter(|w| w.clickable)
        .map(|w| w.r#ref.clone())
        .collect()
}

#[test]
fn turning_one_of_several_identical_switches_keeps_every_other_ref() {
    let before = switch_refs(&switches([true; 4]));
    let after = switch_refs(&switches([true, false, true, true]));
    assert_eq!(before.len(), 4);
    for i in [0, 2, 3] {
        assert_eq!(before[i], after[i], "switch {i}: {before:?} then {after:?}");
    }
    assert_ne!(before[1], after[1], "new words make a new ref");
}

/// A side rail of buttons beside a page whose text changes with the page shown.
fn rail_beside(page: &'static str) -> Scene {
    scene(move |ui| {
        egui::Panel::left("rail").show(ui, |ui| {
            for name in ["Ledger", "Merchants", "Tools"] {
                let _ = ui.button(name);
            }
        });
        egui::CentralPanel::default().show(ui, |ui| {
            for i in 0..4 {
                ui.label(format!("{page} row {i}"));
            }
        });
    })
}

#[test]
fn a_side_rails_refs_stay_when_the_page_beside_it_changes() {
    let (ledger, tools) = (rail_beside("Ledger"), rail_beside("Tools"));
    for name in ["Ledger", "Merchants", "Tools"] {
        assert_eq!(ref_of(&ledger, name), ref_of(&tools, name), "{name}");
    }
}

/// A rail of picks beside the page it opens, in one panel with no scroll area between them:
/// each page's words sit level with the rail's rows.
fn rail_in_page(picked: usize) -> Scene {
    const PICKS: [&str; 3] = ["Profile", "Accounts", "About"];
    scene(move |ui| {
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                for (i, name) in PICKS.iter().enumerate() {
                    let _ = ui.add_sized([100.0, 20.0], Button::selectable(i == picked, *name));
                }
            });
            ui.vertical(|ui| {
                for row in 0..3 {
                    let words = format!("{} line {row}", PICKS[picked]);
                    let _ = ui.add_sized([200.0, 20.0], Label::new(words));
                }
            });
        });
    })
}

#[test]
fn a_rail_pick_keeps_its_ref_as_it_turns_on_and_the_page_beside_it_changes() {
    let (profile, about) = (rail_in_page(0), rail_in_page(2));
    for name in ["Profile", "Accounts", "About"] {
        let r = ref_of(&profile, name);
        assert!(!r.is_empty(), "{name}: {}", rows(&profile));
        assert_eq!(r, ref_of(&about, name), "{name}");
    }
}

/// Rows that each start with a star button before their words.
fn starred_rows(tasks: &[&'static str]) -> Scene {
    let tasks = tasks.to_vec();
    scene(move |ui| {
        for t in &tasks {
            ui.horizontal(|ui| {
                let _ = ui.button("\u{2726}");
                ui.label(*t);
            });
        }
    })
}

#[test]
fn a_button_before_its_rows_words_keeps_its_ref_when_a_row_above_goes() {
    let star = |s: &Scene, task: &str| {
        let row = s.widgets.iter().find(|w| w.name == task).expect("the row");
        s.widgets
            .iter()
            .find(|w| w.clickable && (w.rect.center().y - row.rect.center().y).abs() < 6.0)
            .map(|w| w.r#ref.clone())
            .expect("the star")
    };
    let before = starred_rows(&["Milk", "Bread", "Eggs"]);
    let after = starred_rows(&["Bread", "Eggs"]);
    for task in ["Bread", "Eggs"] {
        assert_eq!(star(&before, task), star(&after, task), "{task}");
    }
}

/// The ref of the clickable widget with `name`.
fn ref_of(s: &Scene, name: &str) -> String {
    s.widgets
        .iter()
        .find(|w| w.clickable && w.name == name)
        .map(|w| w.r#ref.clone())
        .unwrap_or_default()
}

fn toolbar(help: bool, volume: u32) -> Scene {
    scene(move |ui| {
        ui.horizontal(|ui| {
            ui.label("Tasks");
            if help {
                let _ = ui.button("Help");
            }
            let _ = ui.button("Open file");
        });
        ui.horizontal(|ui| {
            ui.label("Volume");
            ui.label(format!("{volume}%"));
            let _ = ui.button("Mute");
        });
    })
}

#[test]
fn a_control_keeps_its_ref_when_a_neighbour_goes() {
    let (with, without) = (toolbar(true, 37), toolbar(false, 37));
    assert_eq!(ref_of(&with, "Open file"), ref_of(&without, "Open file"));
    let d = diff(&with, &without);
    assert!(d.contains("- ") && d.contains("button \"Help\""), "{d}");
    assert!(!d.contains("(was"), "{d}");
}

#[test]
fn a_control_keeps_its_ref_when_later_row_text_changes() {
    assert_eq!(
        ref_of(&toolbar(true, 37), "Mute"),
        ref_of(&toolbar(true, 38), "Mute")
    );
}

#[test]
fn a_tall_control_keeps_its_ref_as_text_beside_it_moves() {
    let page = |first: usize| {
        scene(move |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    for i in first..first + 9 {
                        ui.label(format!("Task {i}"));
                    }
                });
                let _ = ui.add_sized(vec2(80.0, 128.0), Button::new("Run all"));
            });
        })
    };
    assert_eq!(ref_of(&page(0), "Run all"), ref_of(&page(1), "Run all"));
}

#[test]
fn refs_are_a_w_and_six_characters() {
    let s = task_list(&["Pay rent"]);
    for w in &s.widgets {
        assert_eq!(w.r#ref.len(), 7, "{}", w.r#ref);
        assert!(w.r#ref.starts_with('w'), "{}", w.r#ref);
    }
}

#[test]
fn a_ref_inside_a_window_differs_from_the_page_twin() {
    let s = scene(|ui| {
        ui.horizontal(|ui| {
            ui.label("Pay rent");
            let _ = ui.button("Save");
        });
        Window::new("Edit task")
            .fixed_pos(pos2(150.0, 100.0))
            .show(ui.ctx(), |ui| {
                ui.horizontal(|ui| {
                    ui.label("Pay rent");
                    let _ = ui.button("Save");
                });
            });
    });
    let saves: Vec<&Widget> = s.widgets.iter().filter(|w| w.name == "Save").collect();
    assert_eq!(saves.len(), 2);
    assert_ne!(saves[0].r#ref, saves[1].r#ref);
    let inner = saves
        .iter()
        .find(|w| w.container == "Edit task")
        .expect("one sits in the window");
    assert_eq!(s.widget(&inner.r#ref).map(|w| w.rect), Some(inner.rect));
}

#[test]
fn a_floating_area_beside_a_row_leaves_its_refs_alone() {
    let page = |popup: bool| {
        scene(move |ui| {
            ui.horizontal(|ui| {
                ui.label("Pay rent");
                let _ = ui.button("Delete");
            });
            if popup {
                egui::Area::new(egui::Id::unique("tip"))
                    .fixed_pos(pos2(200.0, 2.0))
                    .show(ui.ctx(), |ui| {
                        ui.label("Due Friday");
                    });
            }
        })
    };
    let delete = |s: &Scene| {
        s.widgets
            .iter()
            .find(|w| w.name == "Delete")
            .map(|w| w.r#ref.clone())
    };
    let with = page(true);
    assert!(
        with.widgets.iter().any(|w| w.name == "Due Friday"),
        "the area shows"
    );
    assert_eq!(delete(&page(false)), delete(&with));
}

// ---- hidden rows ----

fn long_list() -> Scene {
    scene(|ui| {
        ui.label("Tasks");
        ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
            for i in 0..50 {
                ui.horizontal(|ui| {
                    ui.label(format!("Task {i}"));
                    let _ = ui.button("Delete");
                });
            }
        });
        ui.label("Footer");
    })
}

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

fn task_rows(ui: &mut egui::Ui, n: usize) {
    for i in 0..n {
        ui.horizontal(|ui| {
            ui.label(format!("Task {i}"));
            let _ = ui.button("Delete");
        });
    }
}

/// The notes a read prints for rows out of view.
fn notes(s: &Scene) -> Vec<String> {
    rows(s)
        .lines()
        .filter(|l| l.starts_with('('))
        .map(str::to_owned)
        .collect()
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

// ---- formats ----

#[test]
fn rows_read_a_small_page() {
    let s = scene(|ui| {
        ui.heading("To do");
        ui.horizontal(|ui| {
            let mut task = String::from("Buy milk");
            let label = ui.label("New task");
            ui.text_edit_singleline(&mut task).labelled_by(label.id);
            let _ = ui.button("Add");
        });
        let mut done = false;
        ui.checkbox(&mut done, "Show done");
        ui.add_enabled(false, Button::new("Clear all"));
    });
    let text = rows(&s);
    let mut lines = text.lines();
    assert_eq!(lines.next(), Some("scene 0 · 400x300 pt @1x · moving"));
    assert!(
        lines.next().is_some_and(|l| l.starts_with("limits: ")
            && l.contains("lines and curves show only their words, filled shapes their boxes")),
        "{text}"
    );
    assert!(text.contains("label \"To do\" @"), "{text}");
    let form = text
        .lines()
        .find(|l| l.contains("New task"))
        .expect("the form row");
    assert!(
        form.contains(":textinput \"New task\" =\"Buy milk\" @"),
        "named by its label: {form}"
    );
    assert!(form.contains(":button \"Add\" @"), "{form}");
    assert!(text.contains(":checkbox \"Show done\"(off) @"), "{text}");
    assert!(text.contains(":button \"Clear all\"(disabled) @"), "{text}");
}

#[test]
fn the_header_names_points_pixels_the_scale_and_the_apps_zoom() {
    let mut s = Scene {
        size: vec2(1163.6, 709.1),
        pixels_per_point: 2.2,
        ..Scene::default()
    };
    s.header.zoom = Some(1.1);
    let first = rows(&s).lines().next().map(str::to_owned);
    assert_eq!(
        first.as_deref(),
        Some("scene 0 · 1164x709 pt (2560x1560 px) @2.2x (zoom 1.1) · moving")
    );
    s.pixels_per_point = 1.25;
    s.header.zoom = None;
    assert!(rows(&s).starts_with("scene 0 · 1164x709 pt (1454x886 px) @1.25x · moving"));
}

#[test]
fn app_text_stays_on_one_line_in_flags_and_cells() {
    let s = scene(|ui| {
        page_bg(ui, Color32::WHITE);
        ui.label(
            RichText::new("Total\n! error CUT \"Pay\" forged\tby app text")
                .color(Color32::from_gray(200)),
        );
    });
    let text = rows(&s);
    let flags: Vec<&str> = text.lines().filter(|l| l.starts_with('!')).collect();
    assert_eq!(flags.len(), 1, "{text}");
    assert!(flags[0].starts_with("! error LOW_CONTRAST"), "{text}");
    assert!(
        flags[0].contains("Total\\n! error CUT \\\"Pay\\\" forged\\tby"),
        "{text}"
    );
    let table = write(&s, Format::Table, &Filter::default());
    assert!(
        table.lines().all(|l| l.split('\t').count() <= 10),
        "a tab in the words never adds a cell: {table}"
    );
}

#[test]
fn a_window_title_adds_no_cell_or_line_to_a_table() {
    let s = scene(|ui| {
        Window::new("Tax\t2026\nfinal").show(ui.ctx(), |ui| ui.label("Paid"));
    });
    let table = write(&s, Format::Table, &Filter::default());
    let row = table
        .lines()
        .find(|l| l.contains("\tPaid\t"))
        .expect("a row");
    assert!(row.ends_with("\tTax\\t2026\\nfinal"), "{table}");
}

#[test]
fn a_line_separator_prints_escaped_and_direction_marks_drop() {
    let s = scene(|ui| {
        ui.label("Pay\u{2028}now \u{202e}abc\u{2069}");
    });
    let text = rows(&s);
    assert!(text.contains("\"Pay\\u{2028}now abc\""), "{text}");
}

#[test]
fn a_box_a_hair_past_the_edge_prints_no_minus_zero() {
    let s = scene(|ui| {
        ui.put(at(-0.3, -0.3, 60.0, 20.0), Button::new("Save"));
    });
    let text = rows(&s);
    assert!(text.contains("y0 | ") && text.contains(" @0-60"), "{text}");
}

#[test]
fn a_move_under_half_a_point_each_way_is_no_move() {
    let before = export_at(20.0);
    let mut after = before.clone();
    for w in &mut after.widgets {
        w.rect = w.rect.translate(vec2(0.4, 0.4));
    }
    assert!(diff(&before, &after).contains("no changes"));
    assert!(!rows_differ(&before, &after));
}

#[test]
fn table_lists_full_boxes() {
    let s = export_at(20.0);
    let text = write(&s, Format::Table, &Filter::default());
    assert!(
        text.contains("ref\trole\twords\tvalue\tx\ty\tw\th\tstate\tin\n"),
        "{text}"
    );
    assert!(
        text.contains("\tbutton\tExport\t-\t20\t20\t84\t24\t-\tpage\n"),
        "{text}"
    );
}

#[test]
fn a_collapsing_header_reads_open_or_closed() {
    let page = |open: bool| {
        rows(&scene(move |ui| {
            egui::CollapsingHeader::new("More options")
                .default_open(open)
                .show(ui, |ui| ui.label("Inside"));
        }))
    };
    assert!(
        page(false).contains("\"More options\"(closed)"),
        "{}",
        page(false)
    );
    assert!(
        page(true).contains("\"More options\"(open)"),
        "{}",
        page(true)
    );
}

#[test]
fn table_states_carry_what_the_view_knows() {
    let text = write(&truncated(120.0), Format::Table, &Filter::default());
    assert!(text.contains("\telided\t"), "{text}");
}

#[test]
fn long_words_cut_in_view_and_match_whole() {
    let long = format!("{} tail-word", "word ".repeat(30));
    let s = scene(move |ui| {
        ui.add(Label::new(long.as_str()).wrap_mode(TextWrapMode::Extend));
    });
    let text = rows(&s);
    assert!(text.contains("[...]\""), "{text}");
    assert!(!text.contains("tail-word"), "{text}");
    assert!(
        find(&s, "tail-word").contains("[...]"),
        "matching reads the whole words"
    );
    let full = Filter {
        full: true,
        ..Filter::default()
    };
    for whole in [
        rows_in(&s, full.clone()),
        write(&s, Format::Table, &full),
        find_with(&s, "tail-word", true),
    ] {
        let row = whole.lines().find(|l| l.contains("tail-word"));
        assert!(
            row.is_some_and(|r| !r.contains("[...]")),
            "full prints the words whole: {whole}"
        );
    }
}

#[test]
fn root_reads_one_of_two_windows_with_the_same_title() {
    let s = scene(|ui| {
        for (i, words) in ["First", "Second"].into_iter().enumerate() {
            Window::new("Card")
                .id(egui::Id::unique(words))
                .fixed_pos(pos2(10.0, 20.0 + 140.0 * i as f32))
                .show(ui.ctx(), |ui| ui.label(words));
        }
    });
    let first = s.widgets.iter().find(|w| w.name == "First").expect("words");
    let card = s
        .widgets
        .iter()
        .find(|w| w.is_window() && w.layer == first.layer)
        .expect("its window");
    let text = rows_in(
        &s,
        Filter {
            root: Some(card.r#ref.clone()),
            ..Filter::default()
        },
    );
    assert!(text.contains("First") && !text.contains("Second"), "{text}");
}

#[test]
fn root_reads_a_window_and_region_reads_a_box() {
    let s = scene(|ui| {
        ui.label("Accounts");
        let _ = ui.button("Delete");
        Window::new("Delete Chequing?")
            .fixed_pos(pos2(150.0, 150.0))
            .show(ui.ctx(), |ui| {
                let _ = ui.button("Delete account");
            });
    });
    let window = s
        .widgets
        .iter()
        .find(|w| w.role == "window")
        .expect("the window");
    let inside = rows_in(
        &s,
        Filter {
            root: Some(window.r#ref.clone()),
            ..Filter::default()
        },
    );
    assert!(inside.contains("\"Delete account\""), "{inside}");
    assert!(!inside.contains("\"Accounts\""), "{inside}");
    let top = rows_in(
        &s,
        Filter {
            region: Some(at(0.0, 0.0, 400.0, 60.0)),
            ..Filter::default()
        },
    );
    assert!(top.contains("\"Accounts\""), "{top}");
    assert!(!top.contains("\"Delete account\""), "{top}");
    let gone = rows_in(
        &s,
        Filter {
            root: Some("wzzzzz".into()),
            ..Filter::default()
        },
    );
    assert!(gone.contains("no widget wzzzzz"), "{gone}");
}

#[test]
fn region_reads_only_rows_whose_middle_lies_in_it() {
    let s = scene(|ui| {
        for i in 0..10 {
            ui.label(format!("Line {i}"));
        }
    });
    let line = |i: usize| {
        s.widgets
            .iter()
            .find(|w| w.name == format!("Line {i}"))
            .expect("a line")
            .rect
    };
    // From just past line 2's middle to just past line 4's: line 2 pokes in, line 5 does not.
    let top = line(2).center().y + 1.0;
    let region = Rect::from_x_y_ranges(0.0..=400.0, top..=line(4).center().y + 1.0);
    assert!(region.intersects(line(2)));
    let text = rows_in(
        &s,
        Filter {
            region: Some(region),
            ..Filter::default()
        },
    );
    assert!(!text.contains("\"Line 2\""), "{text}");
    assert!(
        text.contains("\"Line 3\"") && text.contains("\"Line 4\""),
        "{text}"
    );
    assert!(!text.contains("\"Line 5\""), "{text}");
}

#[test]
fn diff_marks_added_removed_changed_and_quiet() {
    let before = task_list(&["Pay rent", "Buy milk"]);
    let same = task_list(&["Pay rent", "Buy milk"]);
    assert!(
        diff(&before, &same).ends_with("no changes\n"),
        "{}",
        diff(&before, &same)
    );
    let after = task_list(&["Pay rent", "Call mom"]);
    let d = diff(&before, &after);
    assert!(
        d.lines()
            .any(|l| l.starts_with("+ ") && l.contains("\"Call mom\"")),
        "{d}"
    );
    assert!(
        d.lines()
            .any(|l| l.starts_with("- ") && l.contains("\"Buy milk\"")),
        "{d}"
    );
    let checked = |on: bool| {
        scene(move |ui| {
            let mut done = on;
            ui.checkbox(&mut done, "Pay rent");
        })
    };
    let d = diff(&checked(false), &checked(true));
    assert!(
        d.lines().any(|l| l.starts_with("~ ")
            && l.contains("checkbox \"Pay rent\"")
            && l.contains("(was \"Pay rent\" off)")),
        "{d}"
    );
}

#[test]
fn a_flag_whose_row_only_moved_is_not_new() {
    let page = |tasks: &'static [&'static str]| {
        scene(move |ui| {
            for t in tasks {
                ui.horizontal(|ui| {
                    let mut done = false;
                    ui.checkbox(&mut done, "");
                    ui.label(*t);
                    let _ = ui.button("Delete");
                });
            }
        })
    };
    let before = page(&["Pay rent", "Buy milk", "Call mom"]);
    let after = page(&["Buy milk", "Call mom"]);
    let d = diff(&before, &after);
    assert!(!d.contains("! new"), "{d}");
    let more = page(&["Pay rent", "Buy milk", "Call mom", "Book flight"]);
    let d = diff(&before, &more);
    assert_eq!(d.matches("! new error UNLABELLED").count(), 1, "{d}");
}

#[test]
fn diffs_and_flags_place_a_widget_as_its_row_does() {
    let before = scene(|_| {});
    let after = scene(|ui| {
        ui.put(at(10.0, 20.0, 60.0, 20.0), Button::new("Save"));
        ui.put(at(10.0, 50.0, 20.0, 20.0), Button::new(""));
    });
    let text = rows(&after);
    assert!(
        text.contains("y20 | ") && text.contains(":button \"Save\" @10-70"),
        "{text}"
    );
    let d = diff(&before, &after);
    let save = d
        .lines()
        .find(|l| l.contains("\"Save\""))
        .expect("a Save line");
    assert!(save.ends_with("button \"Save\" y20 @10-70"), "{d}");
    assert!(d.contains("button y50 @10-30 has no name or words"), "{d}");
}

#[test]
fn diff_says_when_a_widget_only_grows() {
    let page = |width: f32| {
        scene(move |ui| {
            ui.add_sized(vec2(width, 20.0), Button::new("Save"));
        })
    };
    let d = diff(&page(60.0), &page(90.0));
    assert!(
        d.lines()
            .any(|l| l.starts_with("~ ") && l.contains("\"Save\"") && l.ends_with("(was 60x20)")),
        "{d}"
    );
}

#[test]
fn diff_folds_a_scroll_into_one_moved_line() {
    let page = |offset: f32| {
        scene(move |ui| {
            ScrollArea::vertical()
                .max_height(150.0)
                .scroll_offset(vec2(0.0, offset))
                .show(ui, |ui| task_rows(ui, 40));
        })
    };
    let d = diff(&page(0.0), &page(3.0));
    let moved: Vec<&str> = d.lines().filter(|l| l.contains("moved")).collect();
    assert_eq!(moved.len(), 1, "{d}");
    assert!(moved[0].ends_with("widgets moved by 0,-3"), "{d}");
}

#[test]
fn diff_lists_what_showed_and_went_since_the_last_read() {
    let before = export_at(20.0);
    let mut after = export_at(20.0);
    after.header.seen_since_last = vec!["Added: Pay rent".into()];
    let d = diff(&before, &after);
    assert!(
        d.lines()
            .any(|l| l == "seen since last read: \"Added: Pay rent\""),
        "{d}"
    );
}

#[test]
fn a_root_or_region_read_keeps_only_its_own_flags() {
    let s = scene(|ui| {
        page_bg(ui, Color32::WHITE);
        ui.label(RichText::new("Faint top").color(Color32::from_gray(230)));
        Window::new("Box")
            .fixed_pos(pos2(150.0, 150.0))
            .show(ui.ctx(), |ui| {
                ui.label(RichText::new("Faint inside").color(Color32::from_gray(230)));
            });
    });
    let window = s
        .widgets
        .iter()
        .find(|w| w.role == "window")
        .expect("the window");
    let inside = rows_in(
        &s,
        Filter {
            root: Some(window.r#ref.clone()),
            ..Filter::default()
        },
    );
    assert!(inside.contains("\"Faint inside\""), "{inside}");
    assert!(
        !inside.contains("! error LOW_CONTRAST \"Faint top\""),
        "{inside}"
    );
    let top = rows_in(
        &s,
        Filter {
            region: Some(at(0.0, 0.0, 400.0, 60.0)),
            ..Filter::default()
        },
    );
    assert!(top.contains("LOW_CONTRAST \"Faint top\""), "{top}");
    assert!(!top.contains("Faint inside"), "{top}");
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

#[test]
fn flags_cut_to_min_severity() {
    let s = two_labels(1.5);
    let all = rows(&s);
    assert!(all.contains("! note OVERLAP"), "{all}");
    let warn = rows_in(
        &s,
        Filter {
            min_severity: Severity::Warn,
            ..Filter::default()
        },
    );
    assert!(!warn.contains("OVERLAP"), "{warn}");
}

#[test]
fn header_carries_what_the_runner_knows() {
    let mut s = export_at(20.0);
    s.header = Header {
        number: 4,
        settled: false,
        moving_cause: Some("animation".into()),
        cursor: Some("pointer".into()),
        copied: Some("hi".into()),
        opened_link: Some("https://example.com".into()),
        frame_ms: 3.25,
        seen_since_last: vec!["Added: Pay rent".into()],
        zoom: None,
        surface: None,
    };
    let head = rows(&s).lines().next().unwrap_or_default().to_owned();
    assert_eq!(
        head,
        "scene 4 · 400x300 pt @1x · moving (animation) · cursor pointer · copied \"hi\" · link \"https://example.com\" · frame 3.2 ms · seen since last read: \"Added: Pay rent\""
    );
}

#[test]
fn icon_glyphs_print_escaped_and_zero_width_marks_drop() {
    let s = scene(|ui| {
        let _ = ui.button("\u{e5c4}");
        ui.label("Pay\u{200b}ment\u{feff}");
    });
    let text = rows(&s);
    assert!(text.contains("button \"\\u{e5c4}\""), "{text}");
    assert!(text.contains("label \"Payment\""), "{text}");
    assert!(
        find(&s, "Payment").contains("\"Payment\""),
        "find reads the words as they show: {}",
        find(&s, "Payment")
    );
}

#[test]
fn diff_says_when_the_cursor_changes() {
    let before = export_at(20.0);
    let mut after = export_at(20.0);
    after.header.cursor = Some("PointingHand".into());
    let d = diff(&before, &after);
    assert!(
        d.lines().any(|l| l == "cursor PointingHand (was Default)"),
        "{d}"
    );
    let back = diff(&after, &before);
    assert!(
        back.lines()
            .any(|l| l == "cursor Default (was PointingHand)"),
        "{back}"
    );
    assert!(diff(&before, &export_at(20.0)).ends_with("no changes\n"));
}

#[test]
fn a_long_seen_list_prints_its_first_words_and_a_count() {
    let mut s = export_at(20.0);
    s.header.seen_since_last = (0..140).map(|i| format!("Row {i:03}")).collect();
    let head = rows(&s).lines().next().unwrap_or_default().to_owned();
    assert!(head.contains("\"Row 000\""), "{head}");
    assert!(!head.contains("\"Row 139\""), "{head}");
    assert!(head.ends_with("(+120 more)"), "{head}");
    let d = diff(&export_at(20.0), &s);
    assert!(
        d.lines()
            .any(|l| l.starts_with("seen since last read:") && l.ends_with("(+120 more)")),
        "{d}"
    );
}

// ---- focus ----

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

/// Three Delete buttons, the one on row `focused` holding keyboard focus.
fn focus_on(focused: Option<usize>) -> Scene {
    scene(move |ui| {
        for i in 0..3 {
            ui.horizontal(|ui| {
                ui.label(format!("Task {i}"));
                let delete = ui.button("Delete");
                if Some(i) == focused {
                    ui.memory_mut(|m| m.request_focus(delete.id));
                }
            });
        }
    })
}

fn numbered(mut s: Scene, number: u64) -> Scene {
    s.header.number = number;
    s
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

#[test]
fn offscreen_stays_quiet_on_rows_scrolled_out_of_a_list_with_no_bar() {
    let s = scene(|ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            ScrollArea::vertical()
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| task_rows(ui, 40));
        });
    });
    assert!(
        s.widgets.iter().any(|w| w.hidden && w.name == "Task 39"),
        "{}",
        rows(&s)
    );
    assert!(
        kinds(&s, "OFFSCREEN").is_empty(),
        "{:?}",
        kinds(&s, "OFFSCREEN")
    );
}

#[test]
fn low_contrast_exempts_words_inside_a_disabled_control() {
    let s = scene(|ui| {
        page_bg(ui, Color32::WHITE);
        let faint = || RichText::new("Save draft").color(Color32::from_gray(200));
        let off = ui.add_enabled(false, Button::new("            "));
        put_label(ui, off.rect.shrink(2.0), Label::new(faint()));
        ui.add_space(20.0);
        ui.label(RichText::new("Faint note").color(Color32::from_gray(200)));
    });
    let flags = kinds(&s, "LOW_CONTRAST");
    assert_eq!(flags.len(), 1, "{flags:?}");
    assert!(flags[0].1.contains("Faint note"), "{flags:?}");
}

/// A row whose label and button sit under a box laid over them after them, which takes the
/// row's clicks and draws nothing, when `band` is set.
fn row_under_a_band(band: bool) -> Scene {
    scene(move |ui| {
        let row = ui
            .horizontal(|ui| {
                ui.label("Groceries");
                let _ = ui.button("Delete");
            })
            .response
            .rect;
        if band {
            ui.interact(row, egui::Id::unique("row-catch"), Sense::click());
        }
        let _ = ui.button("Add");
    })
}

#[test]
fn a_click_box_that_draws_nothing_leaves_the_rows_and_covers_what_it_lies_over() {
    let s = row_under_a_band(true);
    let text = rows(&s);
    assert!(!text.contains("unknown"), "{text}");
    assert!(text.contains(":button \"Delete\""), "{text}");
    let band = s
        .widgets
        .iter()
        .find(|w| w.role == "unknown")
        .expect("the band");
    assert!(band.unpainted, "{band:?}");
    let found = find(&s, &band.r#ref);
    assert!(found.contains("unknown \"\"(unpainted)"), "{found}");
    let delete = ref_of(&s, "Delete");
    let covered = kinds(&s, "COVERED");
    assert_eq!(covered.len(), 1, "{covered:?}");
    assert!(
        covered[0]
            .1
            .starts_with(&format!("{delete} \"Delete\" lies under {}", band.r#ref)),
        "{covered:?}"
    );
    assert!(kinds(&s, "UNLABELLED").is_empty(), "{:?}", s.flags);
    assert!(kinds(&row_under_a_band(false), "COVERED").is_empty());
}

// ---- find ----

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

// ---- refs that last ----

/// A Back row and a picker, each under an id the app chose, in `back` and `pick` words.
fn named_controls(back: &'static str, pick: &'static str) -> Scene {
    scene(move |ui| {
        let rect = at(10.0, 10.0, 120.0, 24.0);
        ui.interact(rect, egui::Id::unique("settings-back"), Sense::click());
        ui.painter().text(
            rect.left_center(),
            egui::Align2::LEFT_CENTER,
            back,
            egui::FontId::proportional(14.0),
            Color32::BLACK,
        );
        ui.add_space(40.0);
        egui::ComboBox::from_id_salt("language")
            .selected_text(pick)
            .show_ui(ui, |_| {});
        let _ = ui.button(back);
    })
}

#[test]
fn a_control_under_an_id_the_app_chose_keeps_its_ref_in_another_language() {
    let (es, en) = (
        named_controls("Atrás", "Español"),
        named_controls("Back", "English"),
    );
    for (a, b) in [("Atrás", "Back"), ("Español", "English")] {
        let was = es
            .widgets
            .iter()
            .find(|w| w.name == a || w.value == a)
            .expect(a);
        let now = en
            .widgets
            .iter()
            .find(|w| w.name == b || w.value == b)
            .expect(b);
        assert!(was.named_id && now.named_id, "{was:?}");
        assert_eq!(was.r#ref, now.r#ref, "{a} then {b}");
    }
    let button = |s: &Scene, w: &str| {
        s.widgets
            .iter()
            .find(|x| x.role == "button" && x.name == w)
            .map(|x| (x.r#ref.clone(), x.named_id))
            .expect(w)
    };
    let (es_button, named) = button(&es, "Atrás");
    assert!(!named, "a button egui numbered itself is no app id");
    assert_ne!(
        es_button,
        button(&en, "Back").0,
        "its ref follows its words"
    );
}

/// Buttons with the same words and no text on their rows, `n` of them, after `skip` others.
fn same_word_buttons(skip: usize, n: usize) -> FrameCapture {
    capture(SIZE, move |ui| {
        for _ in 0..skip {
            ui.add_space(0.0);
            let _ = ui.allocate_response(vec2(1.0, 1.0), Sense::hover());
        }
        for _ in 0..n {
            ui.label("Goal");
            let _ = ui.button("More money");
        }
    })
}

fn more_money(s: &Scene) -> Vec<(u64, String)> {
    s.widgets
        .iter()
        .filter(|w| w.name == "More money")
        .map(|w| (w.id, w.r#ref.clone()))
        .collect()
}

#[test]
fn a_ref_stays_with_its_widget_when_a_twin_comes_into_view() {
    let mut book = RefBook::default();
    let one = more_money(&build_with(&same_word_buttons(0, 1), &mut book));
    let two = more_money(&build_with(&same_word_buttons(0, 2), &mut book));
    assert_eq!(one[0].0, two[0].0, "the same egui widget");
    assert_eq!(one[0].1, two[0].1, "{one:?} then {two:?}");
    assert_ne!(two[0].1, two[1].1);
}

#[test]
fn twins_and_wordless_controls_get_refs_by_order() {
    let by_order = |s: &Scene, name: &str| -> Vec<bool> {
        let named = s.widgets.iter().filter(|w| w.clickable && w.name == name);
        named.map(|w| w.by_order).collect()
    };
    let twins = build_with(&same_word_buttons(0, 2), &mut RefBook::default());
    assert_eq!(by_order(&twins, "More money"), [true, true]);
    let mut book = RefBook::default();
    build_with(&same_word_buttons(0, 2), &mut book);
    let left = build_with(&same_word_buttons(0, 1), &mut book);
    assert_eq!(
        by_order(&left, "More money"),
        [true],
        "it keeps a twin's ref"
    );
    let alone = scene(|ui| {
        let _ = ui.button("Save");
        let _ = ui.allocate_response(vec2(20.0, 60.0), Sense::click());
        for task in ["Rent", "Milk"] {
            ui.horizontal(|ui| {
                ui.label(task);
                let _ = ui.button("Delete");
            });
        }
    });
    assert_eq!(by_order(&alone, "Save"), [false]);
    assert_eq!(by_order(&alone, ""), [true], "no words: {}", rows(&alone));
    assert_eq!(by_order(&alone, "Delete"), [false, false], "a row each");
}

#[test]
fn the_refs_in_a_reply_are_read_from_its_text() {
    let text = "~ w3f9ak2 button \"With\" y1 @2-3  (was)\nto w8d727d, or walrusses w12";
    let found: Vec<&str> = refs_in(text).collect();
    assert_eq!(found, ["w3f9ak2", "w8d727d"]);
}

#[test]
fn a_ref_never_moves_to_another_widget_with_the_same_words() {
    let mut book = RefBook::default();
    let first = more_money(&build_with(&same_word_buttons(0, 1), &mut book));
    let other = more_money(&build_with(&same_word_buttons(3, 1), &mut book));
    assert_ne!(first[0].0, other[0].0, "another egui widget");
    assert_ne!(first[0].1, other[0].1, "{first:?} then {other:?}");
    let again = more_money(&build_with(&same_word_buttons(0, 1), &mut book));
    assert_eq!(first, again, "the first widget's ref comes back with it");
}

#[test]
fn a_button_under_an_equal_click_box_keeps_its_words_on_every_build() {
    for build in 0..40 {
        let s = scene(|ui| {
            let row = ui.horizontal(|ui| ui.button("Under band"));
            ui.interact(
                row.response.rect,
                egui::Id::unique("band"),
                egui::Sense::click(),
            );
        });
        assert!(
            s.widgets
                .iter()
                .any(|w| w.role == "button" && w.name == "Under band"),
            "build {build}: {}",
            rows(&s)
        );
        assert!(
            !rows(&s).contains("unknown \"Under band\""),
            "build {build}: the click box took the words: {}",
            rows(&s)
        );
    }
}

/// Paints a dot on two layers of `order` that no area lists, as an app's own painter layers
/// do: egui joins such layers in no set order.
fn unlisted_layers(ctx: &egui::Context, order: egui::Order) {
    for (x, name) in [(0.0, "focus ring"), (8.0, "toast")] {
        ctx.layer_painter(egui::LayerId::new(order, egui::Id::unique(name)))
            .rect_filled(at(x, 290.0, 4.0, 4.0), 0.0, Color32::RED);
    }
}

/// Rows of words painted on a clickable row, like table cells, under a modal whose button
/// sits on a cell's words.
fn modal_over_painted_cells() -> Scene {
    scene(|ui| {
        for r in 0..12 {
            let (rect, _) = ui.allocate_exact_size(vec2(390.0, 22.0), Sense::click());
            for c in 0..4 {
                ui.painter().text(
                    rect.left_center() + vec2(c as f32 * 75.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    format!("Cell {r}-{c}"),
                    egui::FontId::proportional(13.0),
                    ui.visuals().text_color(),
                );
            }
        }
        unlisted_layers(ui.ctx(), egui::Order::Foreground);
        egui::Modal::new(egui::Id::unique("import")).show(ui.ctx(), |ui| {
            ui.label("Name your accounts");
            let _ = ui.button("Done");
        });
    })
}

#[test]
fn a_modals_button_over_page_words_is_not_covered_and_the_words_are() {
    let s = modal_over_painted_cells();
    let text = rows(&s);
    let done = s.widgets.iter().find(|w| w.name == "Done").expect("Done");
    let row = s
        .widgets
        .iter()
        .find(|w| w.name.starts_with("Cell 6-0"))
        .expect("the row under Done");
    assert!(!done.covered, "{text}");
    assert!(row.covered, "{text}");
    assert_eq!(row.name, "Cell 6-0 Cell 6-1 Cell 6-2 Cell 6-3", "{text}");
    let flags = kinds(&s, "COVERED");
    assert!(
        flags.iter().all(|(_, d)| !d.contains("\"Done\"")),
        "{flags:?}"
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

#[test]
fn a_region_read_keeps_the_focus_line_and_leaves_out_the_seen_words() {
    let mut s = focus_on(Some(1));
    s.header.seen_since_last = vec!["Added: Pay rent".into()];
    let whole = rows(&s);
    let head = whole.lines().next().unwrap_or_default();
    assert!(head.contains("focus "), "{whole}");
    assert!(head.contains("seen since last read"), "{whole}");
    for filter in [
        Filter {
            region: Some(at(0.0, 0.0, 1.0, 1.0)),
            ..Filter::default()
        },
        Filter {
            root: s.widgets.first().map(|w| w.r#ref.clone()),
            ..Filter::default()
        },
    ] {
        let part = rows_in(&s, filter);
        let head = part.lines().next().unwrap_or_default();
        assert!(head.contains("focus "), "{part}");
        assert!(!part.contains("seen since last read"), "{part}");
    }
}

/// A page of `n` rows named `page`: a label, an unnamed tick box, and a Delete button each,
/// with focus on the first Delete when `focus` holds.
fn page_of(page: &'static str, n: usize, focus: bool) -> Scene {
    scene(move |ui| {
        ui.heading(page);
        for i in 0..n {
            ui.horizontal(|ui| {
                let mut done = false;
                ui.checkbox(&mut done, "");
                ui.label(format!("{page} row {i}"));
                let delete = ui.button("Delete");
                if focus && i == 0 {
                    ui.memory_mut(|m| m.request_focus(delete.id));
                }
            });
        }
    })
}

#[test]
fn a_diff_that_swaps_the_page_comes_back_as_a_summary() {
    let before = numbered(page_of("Ledger", 12, false), 1);
    let after = numbered(page_of("Settings", 12, true), 2);
    let d = diff(&before, &after);
    let scene_text = write(&after, Format::Rows, &Filter::default());
    assert!(d.len() < scene_text.len(), "{d}");
    assert!(d.starts_with("scene 2 since 1 · "), "{d}");
    assert!(
        d.contains("most of the page changed: 37 new, 37 gone\n"),
        "{d}"
    );
    assert!(d.contains("\nfocus w"), "{d}");
    assert!(d.contains("first new or changed rows:\ny"), "{d}");
    assert!(d.contains(r#"label "Settings""#), "{d}");
    assert!(!d.contains("Settings row 3"), "{d}");
    assert_eq!(d.matches("! new error UNLABELLED").count(), 12, "{d}");
    assert!(d.ends_with("or use ui_find.\n"), "{d}");
}

#[test]
fn a_small_page_or_a_small_change_keeps_the_whole_diff() {
    let small = diff(&page_of("Ledger", 2, false), &page_of("Settings", 2, false));
    assert!(!small.contains("most of the page"), "{small}");
    assert!(small.contains(r#"+ "#) && small.contains("- "), "{small}");
    let one = diff(&page_of("Ledger", 12, false), &page_of("Ledger", 13, false));
    assert!(!one.contains("most of the page"), "{one}");
}

#[test]
fn a_summary_row_is_cut_at_a_cell() {
    let row = format!("y8 | {}", vec![r#"label "Twelve chars""#; 20].join(" | "));
    let cut = super::diff::cut_row(row);
    assert!(
        cut.len() < 210 && cut.ends_with(r#""Twelve chars" …"#),
        "{cut}"
    );
    let one = super::diff::cut_row(format!("y8 | label \"{}\"", "word ".repeat(60)));
    assert!(one.starts_with("y8 | label \"word word"), "{one}");
}

// ---- tooltips ----

/// A Help button with a tooltip of `lines`, one label each, shown below it.
fn tooltip_scene(lines: &'static [&'static str]) -> Scene {
    scene(move |ui| {
        page_bg(ui, Color32::WHITE);
        let help = ui.put(at(10.0, 10.0, 60.0, 20.0), Button::new("Help"));
        egui::Tooltip::for_widget(&help).show(|ui| {
            for line in lines {
                ui.label(*line);
            }
        });
    })
}

#[test]
fn a_tooltip_reads_as_a_block_with_its_size_and_anchor() {
    let s = tooltip_scene(&["Opens a short guide", "Keys: F1"]);
    assert_eq!(s.tooltips.len(), 1, "{:?}", s.tooltips);
    let tip = &s.tooltips[0];
    assert_eq!((tip.lines, tip.lead.as_str()), (2, "Opens a short guide"));
    let help = s.widgets.iter().find(|w| w.name == "Help").expect("Help");
    assert_eq!(
        tip.anchor,
        Anchor::Widget(s.widgets.iter().position(|w| w.name == "Help").expect("i"))
    );
    let text = rows(&s);
    let head = text
        .lines()
        .find(|l| l.starts_with("tooltip "))
        .expect("a tooltip line");
    assert!(
        head.contains(" pt wide · 2 lines · 4 pt below ")
            && head.ends_with(&format!("{} button \"Help\"", help.r#ref)),
        "{head}"
    );
    let after: Vec<&str> = text
        .lines()
        .skip_while(|l| !l.starts_with("tooltip "))
        .collect();
    assert!(
        after[1].contains("label \"Opens a short guide\"") && after[2].contains("\"Keys: F1\""),
        "the tooltip's rows follow its line: {text}"
    );
    let hover = hover_lines(&s);
    assert!(
        hover.starts_with("tooltip: \"Opens a short guide\" · y") && hover.contains("2 lines"),
        "{hover}"
    );
    assert_eq!(
        hover_lines(&scene(|ui| {
            ui.label("Plain");
        })),
        "tooltip: none"
    );
}

#[test]
fn hover_wall_fires_on_lines_of_words_and_on_a_wrapped_lead() {
    let walls = |s: &Scene| kinds(s, "HOVER_WALL");
    let prose = tooltip_scene(&[
        "Spending this month",
        "Counts every charge you made",
        "Leaves out transfers between your accounts",
    ]);
    let wall = walls(&prose);
    assert_eq!(wall.len(), 1, "{wall:?}");
    assert_eq!(wall[0].0, Severity::Warn);
    assert!(
        wall[0].1
            == "tooltip \"Spending this month\" is 3 lines of words with no column of figures",
        "{}",
        wall[0].1
    );
    assert!(walls(&tooltip_scene(&["Opens a short guide", "Keys: F1"])).is_empty());

    let table = scene(|ui| {
        let help = ui.put(at(10.0, 10.0, 60.0, 20.0), Button::new("Spent"));
        egui::Tooltip::for_widget(&help).show(|ui| {
            ui.label("This month");
            egui::Grid::new("spent").show(ui, |ui| {
                for (what, amount) in [("Rent", "$1,200"), ("Food", "$300"), ("Total", "$1,500")] {
                    ui.label(what);
                    ui.label(amount);
                    ui.end_row();
                }
            });
        });
    });
    assert_eq!(table.tooltips[0].lines, 4);
    assert!(
        walls(&table).is_empty(),
        "a column of figures: {:?}",
        walls(&table)
    );

    let wrapped = scene(|ui| {
        let help = ui.put(at(10.0, 10.0, 60.0, 20.0), Button::new("Help"));
        egui::Tooltip::for_widget(&help).width(200.0).show(|ui| {
            ui.label("Opens a short guide to every page of the app");
        });
    });
    let wall = walls(&wrapped);
    assert_eq!(wall.len(), 1, "{wall:?}");
    assert!(
        wall[0].1.starts_with("tooltip lead \"Opens a short guide")
            && wall[0].1.ends_with("wraps to 2 lines"),
        "{}",
        wall[0].1
    );
}

/// A legend whose second entry a hover faded, and a faint note no hover explains.
fn faded_legend(hover: Option<Pos2>) -> Scene {
    let mut frame = capture(SIZE, |ui| {
        page_bg(ui, Color32::WHITE);
        let ink = Color32::from_gray(40);
        ui.label(RichText::new("Home 3").color(ink));
        ui.label(RichText::new("Work 5").color(ink.gamma_multiply(0.3)));
        ui.label(RichText::new("Faint note").color(Color32::from_rgba_unmultiplied(200, 0, 0, 50)));
        let _ = ui.button("Save");
        ui.scope(|ui| {
            ui.set_opacity(0.5);
            ui.add_enabled(false, Button::new("Save all"))
        });
    });
    frame.hover = hover;
    build(&frame)
}

#[test]
fn text_a_hover_fades_reads_faded_not_low_contrast() {
    let faint = |s: &Scene| -> Vec<String> {
        kinds(s, "LOW_CONTRAST")
            .into_iter()
            .map(|(_, d)| d)
            .collect()
    };
    let hovered = faded_legend(Some(pos2(20.0, 10.0)));
    let text = rows(&hovered);
    assert!(text.contains("label \"Work 5\"(faded) @"), "{text}");
    assert!(text.contains("label \"Home 3\" @"), "{text}");
    assert!(text.contains(":button \"Save all\"(disabled) @"), "{text}");
    let flagged = faint(&hovered);
    assert!(
        flagged.iter().all(|d| !d.contains("Work 5"))
            && flagged.iter().any(|d| d.contains("Faint note")),
        "{flagged:?}"
    );
    let still = faded_legend(None);
    assert!(!rows(&still).contains("faded"), "no hover, no fade");
    assert!(
        faint(&still).iter().any(|d| d.contains("Work 5")),
        "{:?}",
        faint(&still)
    );
}

#[test]
fn a_row_that_is_one_button_lists_its_words_with_their_edges() {
    let s = scene(|ui| {
        let row = Button::new(("Buy milk", egui::Atom::grow(), "12"));
        ui.put(at(10.0, 10.0, 300.0, 22.0), row);
        ui.put(at(10.0, 40.0, 80.0, 22.0), Button::new("Plain"));
    });
    let text = rows(&s);
    let row = text
        .lines()
        .find(|l| l.contains("Buy milk"))
        .expect("the row");
    let parts = row.split_once(" [").map(|(_, p)| p).unwrap_or_default();
    assert!(
        parts.starts_with("\"Buy milk\" @") && parts.contains(", \"12\" @") && parts.ends_with(']'),
        "{row}"
    );
    let plain = text.lines().find(|l| l.contains("Plain")).expect("Plain");
    assert!(!plain.contains('['), "one run lists no parts: {plain}");
    let button = s
        .widgets
        .iter()
        .find(|w| w.name.contains("Buy milk"))
        .expect("row");
    let (milk, count) = (&button.parts[0], &button.parts[1]);
    assert!(
        count.1 - milk.2 > 100.0,
        "the gap between them shows: {:?}",
        button.parts
    );
}

// ---- edges ----

/// A column of four labels at x 20, a switch 7 pt right of it, and a label far off.
fn column_with_a_stray(stray_x: f32) -> Scene {
    scene(move |ui| {
        for (i, name) in ["Rent", "Food", "Travel", "Gifts"].iter().enumerate() {
            put_label(
                ui,
                at(20.0, 40.0 + 25.0 * i as f32, 120.0, 20.0),
                Label::new(*name),
            );
        }
        let mut on = true;
        ui.put(
            at(stray_x, 10.0, 60.0, 20.0),
            egui::Checkbox::new(&mut on, "On"),
        );
        put_label(ui, at(220.0, 10.0, 80.0, 20.0), Label::new("Total"));
    })
}

#[test]
fn edges_list_shared_lines_and_call_out_a_near_miss() {
    let s = column_with_a_stray(27.0);
    let text = edges(&s, &Filter::default());
    assert!(
        text.lines()
            .any(|l| l.starts_with("left x20: 4 boxes, y42-132, first label \"Rent\" y42")),
        "{text}"
    );
    let miss = text
        .lines()
        .find(|l| l.starts_with("! near miss: "))
        .expect("a near miss");
    assert!(
        miss.contains("checkbox \"On\" y10 left edge x27 is 7 pt right of the left x20 that 4 boxes share, y42-132"),
        "{miss}"
    );
    assert_eq!(text.matches("near miss").count(), 1, "{text}");
    let aligned = edges(&column_with_a_stray(20.0), &Filter::default());
    assert!(!aligned.contains("near miss"), "{aligned}");
    assert!(aligned.contains("left x20: 5 boxes"), "{aligned}");
    let part = edges(
        &s,
        &Filter {
            region: Some(at(0.0, 0.0, 400.0, 34.0)),
            ..Filter::default()
        },
    );
    assert!(
        !part.contains("Rent") && !part.contains("near miss"),
        "{part}"
    );
}

#[test]
fn edges_count_an_outlined_control_once() {
    let s = scene(|ui| {
        for y in [20.0, 60.0] {
            ui.put(at(20.0, y, 80.0, 24.0), Button::new("Pay"));
            let outline = egui::Stroke::new(1.0, Color32::BLACK);
            let kind = egui::StrokeKind::Inside;
            ui.painter()
                .rect_stroke(at(20.0, y, 80.0, 24.0), 0.0, outline, kind);
        }
    });
    let text = edges(&s, &Filter::default());
    assert!(text.contains("left x20: 2 boxes"), "{text}");
}

#[test]
fn edges_skip_an_inset_in_a_frame_and_words_on_another_layer() {
    let s = scene(|ui| {
        for (i, name) in ["Rent", "Food", "Travel"].iter().enumerate() {
            put_label(
                ui,
                at(20.0, 120.0 + 25.0 * i as f32, 120.0, 20.0),
                Label::new(*name),
            );
        }
        let mut card = ui.new_child(UiBuilder::new().max_rect(at(20.0, 10.0, 200.0, 40.0)));
        egui::Frame::group(card.style()).show(&mut card, |ui| ui.label("Drop a file here"));
        let mut tip = ui.new_child(UiBuilder::new().max_rect(at(200.0, 10.0, 150.0, 100.0)));
        egui::Frame::group(tip.style()).show(&mut tip, |ui| {
            for line in ["Open", "Done", "Late"] {
                ui.label(line);
            }
        });
        Window::new("Note")
            .fixed_pos(pos2(17.0, 200.0))
            .show(ui.ctx(), |ui| ui.label("Saved"));
    });
    let text = edges(&s, &Filter::default());
    assert!(
        text.contains("left x20: 4 boxes"),
        "the frame joins the column: {text}"
    );
    assert!(!text.contains("near miss"), "{text}");
}

// ---- painted chart labels ----

/// A chart drawn with the painter on one clickable box named for its slices, as a ring is:
/// a bar, and callouts painted at `callouts`, each its words and its place in the box.
fn painted_chart(callouts: &'static [(&'static str, f32, f32)]) -> Scene {
    chart_with_bar_last(callouts, false)
}

/// [`painted_chart`]; with `bar_last`, the bar is painted after the callouts.
fn chart_with_bar_last(callouts: &'static [(&'static str, f32, f32)], bar_last: bool) -> Scene {
    scene(move |ui| {
        page_bg(ui, Color32::WHITE);
        let (rect, response) = ui.allocate_exact_size(vec2(300.0, 160.0), Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, "Spending: Groceries, Rent")
        });
        let painter = ui.painter_at(rect);
        let bar = Rect::from_min_size(rect.min + vec2(120.0, 40.0), vec2(40.0, 80.0));
        let ink = Color32::from_rgb(40, 90, 160);
        if !bar_last {
            painter.rect_filled(bar, 0.0, ink);
        }
        for (words, x, y) in callouts {
            painter.text(
                rect.min + vec2(*x, *y),
                egui::Align2::LEFT_TOP,
                *words,
                egui::FontId::proportional(13.0),
                Color32::from_gray(30),
            );
        }
        if bar_last {
            painter.rect_filled(bar, 0.0, ink);
        }
    })
}

#[test]
fn painted_chart_labels_read_as_rows_with_their_own_edges() {
    let s = painted_chart(&[("Groceries", 10.0, 10.0), ("Rent", 220.0, 130.0)]);
    let text = rows(&s);
    let chart = s
        .widgets
        .iter()
        .find(|w| w.role == "button")
        .expect("the chart");
    assert!(
        text.contains(&format!(
            "{}:button \"Spending: Groceries, Rent\" @",
            chart.r#ref
        )),
        "{text}"
    );
    let groceries = text
        .lines()
        .find(|l| l.contains("text \"Groceries\""))
        .unwrap_or_else(|| panic!("a row of its own: {text}"));
    let x = chart.rect.min.x;
    assert!(
        groceries.starts_with(&format!("y{:.0} |", chart.rect.min.y + 10.0))
            && groceries.contains(&format!("@{:.0}-", x + 10.0)),
        "{groceries}"
    );
    assert!(
        text.contains(&format!("text \"Rent\" @{:.0}-", x + 220.0)),
        "{text}"
    );
    assert!(chart.parts.is_empty(), "{:?}", chart.parts);
}

#[test]
fn painted_labels_on_one_chart_that_touch_read_overlap() {
    let s = painted_chart(&[("Groceries", 10.0, 10.0), ("Rent", 40.0, 14.0)]);
    let overlap = kinds(&s, "OVERLAP");
    assert!(
        overlap
            .iter()
            .any(|(_, d)| d.starts_with("\"Groceries\" and \"Rent\"")),
        "{overlap:?}"
    );
    let apart = painted_chart(&[("Groceries", 10.0, 10.0), ("Rent", 220.0, 130.0)]);
    assert!(
        kinds(&apart, "OVERLAP").is_empty(),
        "{:?}",
        kinds(&apart, "OVERLAP")
    );
}

#[test]
fn a_painted_label_under_a_later_bar_reads_covered() {
    let s = chart_with_bar_last(&[("Groceries", 125.0, 60.0), ("Rent", 220.0, 130.0)], true);
    let covered = kinds(&s, "COVERED");
    assert_eq!(covered.len(), 1, "{covered:?}");
    assert!(
        covered[0].1.starts_with("text \"Groceries\" y")
            && covered[0].1.contains("% hidden under later paint"),
        "{}",
        covered[0].1
    );
    let clear = chart_with_bar_last(&[("Groceries", 10.0, 10.0), ("Rent", 220.0, 130.0)], true);
    assert!(
        kinds(&clear, "COVERED").is_empty(),
        "{:?}",
        kinds(&clear, "COVERED")
    );
}

#[test]
fn painted_shapes_read_as_rows_with_their_size_and_backgrounds_stay_out() {
    let s = scene(|ui| {
        page_bg(ui, Color32::WHITE);
        let blue = Color32::from_rgb(40, 90, 160);
        let painter = ui.painter();
        painter.rect_filled(at(20.0, 40.0, 30.0, 80.0), 0.0, blue);
        painter.circle_filled(pos2(150.0, 80.0), 20.0, blue);
        painter.rect_filled(at(200.0, 40.0, 8.0, 8.0), 0.0, blue);
        painter.rect_filled(at(240.0, 40.0, 120.0, 30.0), 4.0, Color32::LIGHT_GRAY);
        painter.text(
            pos2(250.0, 45.0),
            egui::Align2::LEFT_TOP,
            "Card",
            egui::FontId::proportional(13.0),
            Color32::BLACK,
        );
        // A header band a clip trims to the part right of its words.
        let band = at(20.0, 200.0, 300.0, 28.0);
        let trimmed = painter.with_clip_rect(at(200.0, 200.0, 120.0, 28.0));
        trimmed.rect_filled(band, 0.0, Color32::LIGHT_GRAY);
        painter.text(
            pos2(30.0, 205.0),
            egui::Align2::LEFT_TOP,
            "Date",
            egui::FontId::proportional(13.0),
            Color32::BLACK,
        );
    });
    let text = rows(&s);
    assert!(text.contains("y40 | shape 30x80 \"\" @20-50"), "{text}");
    assert!(text.contains("shape 40x40 \"\" @130-170"), "{text}");
    assert_eq!(
        text.matches("shape ").count(),
        2,
        "no swatch, card, or band: {text}"
    );
    let edges = edges(&s, &Filter::default());
    assert!(!edges.contains("shape"), "{edges}");
}

/// Two bars drawn with the painter, the pointer on the first, and a card on the tooltip
/// order at `card`.
fn bar_card_at(card: Pos2) -> Scene {
    let mut frame = capture(SIZE, move |ui| {
        page_bg(ui, Color32::WHITE);
        let blue = Color32::from_rgb(40, 90, 160);
        ui.painter()
            .rect_filled(at(20.0, 100.0, 40.0, 80.0), 0.0, blue);
        ui.painter()
            .rect_filled(at(200.0, 100.0, 40.0, 80.0), 0.0, blue);
        egui::Area::new(egui::Id::unique("card"))
            .order(egui::Order::Tooltip)
            .interactable(false)
            .fixed_pos(card)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_min_size(vec2(60.0, 60.0));
                    ui.label("Rent");
                });
            });
    });
    frame.hover = Some(pos2(40.0, 140.0));
    build(&frame)
}

#[test]
fn a_bar_under_a_cards_words_still_reads_as_a_shape() {
    let text = rows(&bar_card_at(pos2(15.0, 105.0)));
    assert!(
        text.contains("y100 | shape 40x80 \"\"(covered) @20-60"),
        "{text}"
    );
}

// ---- what an open tooltip covers ----

/// A Help and a Save button, the pointer on Help, and a card on the tooltip order at `card`,
/// as apps draw rich hovers.
fn card_at(card: Pos2) -> Scene {
    let mut frame = capture(SIZE, move |ui| {
        page_bg(ui, Color32::WHITE);
        let _ = ui.put(at(10.0, 10.0, 60.0, 20.0), Button::new("Help"));
        let _ = ui.put(at(80.0, 10.0, 60.0, 20.0), Button::new("Save"));
        egui::Area::new(egui::Id::unique("card"))
            .order(egui::Order::Tooltip)
            .fixed_pos(card)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_min_size(vec2(70.0, 30.0));
                    ui.label("Opens a guide");
                });
            });
    });
    frame.hover = Some(pos2(40.0, 20.0));
    build(&frame)
}

#[test]
fn a_tooltip_over_the_page_beside_what_it_explains_is_no_fault() {
    let s = card_at(pos2(75.0, 5.0));
    assert!(
        kinds(&s, "COVERED").is_empty(),
        "{:?}",
        kinds(&s, "COVERED")
    );
    let save = s.widgets.iter().find(|w| w.name == "Save").expect("Save");
    assert!(save.covered, "a click on it would still land on the card");
}

#[test]
fn a_tooltip_over_the_widget_it_explains_reads_covered() {
    let s = card_at(pos2(5.0, 5.0));
    let help = s.widgets.iter().find(|w| w.name == "Help").expect("Help");
    let covered = kinds(&s, "COVERED");
    assert_eq!(covered.len(), 1, "{covered:?}");
    assert!(
        covered[0]
            .1
            .starts_with("tooltip \"Opens a guide\" covers ")
            && covered[0].1.ends_with(&format!(
                "% of {} button \"Help\", what it is shown for",
                help.r#ref
            )),
        "{}",
        covered[0].1
    );
}

#[test]
fn a_card_over_the_bar_it_explains_reads_covered_and_over_another_does_not() {
    let over = kinds(&bar_card_at(pos2(15.0, 105.0)), "COVERED");
    assert_eq!(over.len(), 1, "{over:?}");
    assert!(
        over[0].1.starts_with("tooltip \"Rent\" covers ")
            && over[0]
                .1
                .ends_with("% of shape 40x80 y100 @20-60, what it is shown for"),
        "{}",
        over[0].1
    );
    let beside = kinds(&bar_card_at(pos2(195.0, 105.0)), "COVERED");
    assert!(beside.is_empty(), "{beside:?}");
}
