//! What each flag fires on, and the twin it stays quiet on.

use super::*;

fn severities(s: &Scene, kind: &str) -> Vec<Severity> {
    kinds(s, kind)
        .into_iter()
        .map(|(severity, _)| severity)
        .collect()
}

fn put_label_right(ui: &mut egui::Ui, rect: Rect, text: &str) {
    put(
        ui,
        rect,
        Layout::right_to_left(Align::Center),
        Label::new(text),
    );
}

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
        let open = named(&s, "Open");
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
        let w = named(&s, name);
        assert!(w.covered, "{name}: {text}");
    }
    let delete = named(&s, "Delete");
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
    let charge = |i: usize| named(&s, &format!("Charge {i}"));
    assert!(charge(2).covered, "{text}");
    assert!(!charge(7).covered, "{text}");
    let export = named(&s, "Export");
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
    let export = named(&s, "Export");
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
    let saved = named(&s, "Saved to disk");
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
    let done = named(&s, "Done");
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

#[test]
fn an_icon_has_the_lower_floor_and_a_letter_does_not() {
    // 3.5:1 on white: over the floor for an icon, under the one for words.
    let gray = Color32::from_gray(136);
    let faint_mark =
        |mark: &'static str| faint(move |ui| words_at(ui, pos2(100.0, 100.0), mark, gray)).len();
    assert_eq!(faint_mark("×"), 0);
    assert_eq!(faint_mark("✔\u{FE0F}"), 0, "a selector is no second mark");
    assert_eq!(
        faint_mark("\u{E001}\u{E002}"),
        0,
        "an icon font's own marks"
    );
    assert_eq!(faint_mark("x"), 1);
    assert_eq!(faint_mark("7"), 1);
    assert_eq!(faint_mark("××"), 1);
}

#[test]
fn unlabelled_notes_words_a_control_only_paints() {
    let s = scene(|ui| {
        let tile = at(20.0, 20.0, 100.0, 30.0);
        let _ = ui.interact(tile, egui::Id::unique("tile"), Sense::click());
        ui.painter().rect_filled(tile, 0.0, NAVY);
        words_at(ui, tile.center(), "Pay rent", Color32::WHITE);
        ui.add_space(60.0);
        let _ = ui.button("Save");
    });
    let found = kinds(&s, "UNLABELLED");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, Severity::Note);
    assert!(
        found[0]
            .1
            .contains("\"Pay rent\" words painted, with no name"),
        "{}",
        found[0].1
    );
}
