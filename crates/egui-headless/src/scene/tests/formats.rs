//! How rows, tables, and diffs print.

use super::*;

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
    let first = named(&s, "First");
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
fn root_reads_a_window_with_the_menu_open_over_it() {
    let s = scene(|ui| {
        Window::new("Card")
            .fixed_pos(pos2(10.0, 10.0))
            .show(ui.ctx(), |ui| {
                let button = ui.button("Pick");
                egui::Popup::from_response(&button)
                    .open(true)
                    .show(|ui| (0..8).for_each(|i| drop(ui.button(format!("Option {i}")))));
            });
    });
    let card = s.widgets.iter().find(|w| w.is_window()).expect("a window");
    let text = rows_in(
        &s,
        Filter {
            root: Some(card.r#ref.clone()),
            ..Filter::default()
        },
    );
    assert!(
        text.contains("Option 0") && text.contains("Option 7"),
        "{text}"
    );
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
    let line = |i: usize| named(&s, &format!("Line {i}")).rect;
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
        bars: None,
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
    assert_eq!(d.matches("! new error UNLABELLED").count(), 1, "{d}");
    assert!(d.contains("with no name or words: 12 in all, w"), "{d}");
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

#[test]
fn a_read_folds_flags_of_one_cause_and_a_full_read_lists_each() {
    let s = page_of("Ledger", 5, false);
    let flags = |full| {
        let text = rows_in(
            &s,
            Filter {
                full,
                ..Filter::default()
            },
        );
        let lines = text.lines().filter(|l| l.starts_with("! error UNLABELLED"));
        lines.map(str::to_owned).collect::<Vec<_>>()
    };
    let folded = flags(false);
    assert_eq!(folded.len(), 1, "{folded:?}");
    assert!(
        folded[0].contains("clickable checkbox with no name or words: 5 in all, w")
            && folded[0].ends_with(", and 2 more"),
        "{folded:?}"
    );
    let each = flags(true);
    assert_eq!(each.len(), 5, "{each:?}");
    assert!(each[0].ends_with("has no name or words"), "{each:?}");
}
