//! What a phone's bars and keyboard do to a scene.

use super::*;

const PHONE: Vec2 = vec2(360.0, 780.0);

fn cover(kind: CoverKind, rect: Rect) -> Cover {
    Cover {
        kind,
        rect,
        read: true,
    }
}

fn keyboard() -> Cover {
    cover(CoverKind::Keyboard, at(0.0, 438.0, 360.0, 342.0))
}

fn bars() -> [Cover; 2] {
    [
        cover(CoverKind::StatusBar, at(0.0, 0.0, 360.0, 27.0)),
        cover(CoverKind::ButtonBar, at(0.0, 732.0, 360.0, 48.0)),
    ]
}

fn under(covers: &[Cover], app: impl FnMut(&mut egui::Ui)) -> Scene {
    let mut frame = capture(PHONE, app);
    frame.covers = covers.to_vec();
    build(&frame)
}

/// The scene once more, with the first field focused.
fn focused(covers: &[Cover], mut app: impl FnMut(&mut egui::Ui)) -> Scene {
    under(covers, move |ui| {
        app(ui);
        ui.memory_mut(|m| m.request_focus(egui::Id::unique("field")));
    })
}

fn button(ui: &mut egui::Ui, y: f32, name: &str) {
    ui.put(at(40.0, y, 80.0, 20.0), Button::new(name));
}

fn field(ui: &mut egui::Ui, y: f32) {
    let mut text = String::new();
    let edit = egui::TextEdit::singleline(&mut text)
        .id(egui::Id::unique("field"))
        .hint_text("Note");
    ui.put(at(40.0, y, 80.0, 20.0), edit);
}

/// A list of `n` buttons in the box `place`, scrolled down by `offset`.
fn list(ui: &mut egui::Ui, place: Rect, n: usize, offset: f32) {
    ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .vertical_scroll_offset(offset)
            .show(ui, |ui| {
                for i in 0..n {
                    let _ = ui.button(format!("Row {i}"));
                }
            });
    });
}

fn flagged(s: &Scene) -> Vec<String> {
    let all = kinds(s, "UNDER_BARS");
    assert!(all.iter().all(|(level, _)| *level == Severity::Note));
    all.into_iter().map(|(_, detail)| detail).collect()
}

#[test]
fn a_row_says_what_it_lies_under_and_a_half_covered_one_nothing() {
    let all = [&bars()[..], &[keyboard()]].concat();
    let page = |ui: &mut egui::Ui| {
        button(ui, 4.0, "Top");
        button(ui, 17.0, "Peeking");
        button(ui, 300.0, "Clear");
        button(ui, 427.0, "Half");
        button(ui, 600.0, "Low");
        button(ui, 750.0, "Bottom");
    };
    let state = |s: &Scene, name: &str| named(s, name).under;
    let s = under(&all, page);
    assert_eq!(state(&s, "Top"), Some(CoverKind::StatusBar));
    assert_eq!(state(&s, "Low"), Some(CoverKind::Keyboard));
    assert_eq!(state(&s, "Bottom"), Some(CoverKind::ButtonBar));
    for name in ["Peeking", "Clear", "Half"] {
        assert_eq!(state(&s, name), None, "{name}");
    }
    let text = rows(&s);
    assert!(text.contains("\"Top\"(under status bar)"), "{text}");
    assert!(text.contains("\"Low\"(under keyboard)"), "{text}");
    assert!(text.contains("\"Bottom\"(under button bar)"), "{text}");
}

#[test]
fn a_flag_names_three_and_counts_the_rest() {
    let page = |n: usize| {
        move |ui: &mut egui::Ui| {
            for i in 0..n {
                button(ui, 450.0 + 24.0 * i as f32, &format!("B{i}"));
            }
        }
    };
    let one = under(&[keyboard()], page(1));
    let b = |s: &Scene, i: usize| {
        let w = named(s, &format!("B{i}"));
        format!("{} button \"B{i}\"", w.r#ref)
    };
    assert_eq!(
        flagged(&one),
        [format!(
            "keyboard covers 1 control: {}. Press BrowserBack to close it, or scroll",
            b(&one, 0)
        )]
    );
    let seven = under(&[keyboard()], page(7));
    let said = format!(
        "keyboard covers 7 controls: {}, {}, {}, and 4 more. ",
        b(&seven, 0),
        b(&seven, 1),
        b(&seven, 2)
    );
    assert!(
        flagged(&seven)[0].starts_with(&said),
        "{:?}",
        flagged(&seven)
    );
}

#[test]
fn words_count_under_the_status_bar_alone() {
    let s = under(&bars(), |ui| {
        put_label(ui, at(40.0, 2.0, 80.0, 20.0), Label::new("Title"));
        put_label(ui, at(140.0, 2.0, 80.0, 20.0), Label::new("9:41"));
        put_label(ui, at(40.0, 750.0, 80.0, 20.0), Label::new("Footer"));
    });
    assert_eq!(
        flagged(&s),
        [
            "status bar covers 1 row: label \"Title\", label \"9:41\". Scroll it clear, or keep the page out from under it"
        ]
    );
}

#[test]
fn a_disabled_button_counts_and_a_row_under_a_window_does_not() {
    let off = under(&bars(), |ui| {
        ui.scope(|ui| {
            ui.disable();
            button(ui, 750.0, "Save");
        });
    });
    assert_eq!(flagged(&off).len(), 1, "{}", rows(&off));
    let hidden = under(&bars(), |ui| {
        button(ui, 750.0, "Save");
        Window::new("Over")
            .fixed_pos([10.0, 600.0])
            .show(ui.ctx(), |ui| ui.set_min_size(vec2(300.0, 150.0)));
    });
    assert!(named(&hidden, "Save").covered, "{}", rows(&hidden));
    assert!(flagged(&hidden).is_empty(), "{:?}", flagged(&hidden));
}

#[test]
fn a_row_a_scroll_brings_clear_is_no_fault() {
    let long = at(20.0, 100.0, 300.0, 680.0);
    let s = under(&bars(), |ui| list(ui, long, 100, 0.0));
    assert!(rows(&s).contains("under button bar"), "{}", rows(&s));
    assert!(flagged(&s).is_empty(), "{:?}", flagged(&s));

    // At its end the list still runs under the bar, so its last rows never come clear.
    let s = under(&bars(), |ui| list(ui, long, 100, 1717.0));
    let said = flagged(&s);
    assert!(
        said.len() == 1 && said[0].contains("\"Row 98\"") && said[0].contains("\"Row 99\""),
        "{said:?}\n{}",
        rows(&s)
    );
    // The first row of a list that starts under the status bar has nowhere to go either.
    let s = under(&bars(), |ui| {
        list(ui, at(20.0, 0.0, 300.0, 600.0), 100, 0.0);
    });
    assert!(flagged(&s)[0].contains("\"Row 0\""), "{:?}", flagged(&s));
    let s = under(&bars(), |ui| {
        list(ui, at(20.0, 0.0, 300.0, 600.0), 100, 500.0);
    });
    assert!(flagged(&s).is_empty(), "{:?}", flagged(&s));
}

#[test]
fn a_list_wholly_under_the_keyboard_is_a_fault() {
    let s = under(&[keyboard()], |ui| {
        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        list(ui, at(20.0, 450.0, 300.0, 282.0), 100, 0.0);
    });
    let flag = s.flags.iter().find(|f| f.kind == "UNDER_BARS");
    let named: Vec<&Widget> = s
        .widgets
        .iter()
        .filter(|w| flag.is_some_and(|f| f.refs.contains(&w.r#ref)))
        .collect();
    let bar = s.widgets.iter().find(|w| w.is_scrollbar()).expect("a bar");
    assert!(bar.under.is_some() && !named.iter().any(|w| w.is_scrollbar()));
    let said = flagged(&s);
    assert!(
        said.len() == 1 && said[0].contains("\"Row 0\""),
        "{said:?}\n{}",
        rows(&s)
    );
}

#[test]
fn a_page_that_scrolls_frees_the_short_list_in_it() {
    let s = under(&bars(), |ui| {
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .id_salt("page")
            .show(ui, |ui| {
                ui.add_space(660.0);
                ui.allocate_ui(vec2(300.0, 100.0), |ui| {
                    ScrollArea::vertical()
                        .max_height(100.0)
                        .id_salt("short")
                        // At its own end, so the page alone can bring its last rows up.
                        .vertical_scroll_offset(377.0)
                        .show(ui, |ui| {
                            for i in 0..20 {
                                let _ = ui.button(format!("Row {i}"));
                            }
                        });
                });
                ui.add_space(900.0);
            });
    });
    assert!(rows(&s).contains("under button bar"), "{}", rows(&s));
    assert!(flagged(&s).is_empty(), "{:?}\n{}", flagged(&s), rows(&s));
}

#[test]
fn a_bar_on_the_right_is_cleared_by_a_sideways_scroll_alone() {
    let bar = cover(CoverKind::ButtonBar, at(312.0, 0.0, 48.0, 780.0));
    let row = |sideways: bool, end: f32| {
        let s = under(&[bar], move |ui| {
            let place = at(0.0, 100.0, 360.0, 60.0);
            ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
                let area = match sideways {
                    true => ScrollArea::horizontal(),
                    false => ScrollArea::neither(),
                };
                area.auto_shrink([false, false]).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.add_space(320.0);
                        ui.add_sized([30.0, 20.0], Button::new("Go"));
                        ui.add_space(end);
                    });
                });
            });
        });
        assert!(
            rows(&s).contains("\"Go\"(under button bar)"),
            "{}",
            rows(&s)
        );
        flagged(&s).is_empty()
    };
    assert!(row(true, 400.0), "it scrolls clear");
    assert!(!row(false, 0.0), "nothing moves it");
}

#[test]
fn a_covered_field_with_focus_is_always_named() {
    let s = focused(&[keyboard()], |ui| field(ui, 600.0));
    assert!(flagged(&s)[0].contains("Note"), "{:?}", flagged(&s));
    let text = rows(&s);
    assert!(text.contains("\"Note\" (under keyboard)"), "{text}");
    let hidden = focused(&[keyboard()], |ui| {
        ui.set_clip_rect(at(0.0, 0.0, 360.0, 438.0));
        field(ui, 600.0);
    });
    assert!(rows(&hidden).contains("(hidden)"), "{}", rows(&hidden));
    assert!(
        flagged(&hidden)[0].contains("Note"),
        "{:?}",
        flagged(&hidden)
    );
}

#[test]
fn the_header_says_where_the_bars_and_the_keyboard_are() {
    let mut s = under(&[keyboard()], |_| {});
    s.header.surface = Some("phone");
    s.header.bars = Some("bars 27/48, app not told".into());
    s.header.settled = true;
    let head = |s: &Scene| rows(s).lines().next().unwrap_or_default().to_owned();
    assert_eq!(
        head(&s),
        "scene 0 · phone · 360x780 pt @1x · bars 27/48, app not told · keyboard from y438 · settled"
    );
    s.covers[0].read = false;
    assert!(head(&s).contains(" · keyboard guessed from y438 · "));
}

#[test]
fn a_diff_says_the_keyboard_moved_and_prints_no_covered_row() {
    let page = |ui: &mut egui::Ui| {
        button(ui, 500.0, "Save");
        ui.put(at(200.0, 502.0, 80.0, 20.0), Button::new("Same row"));
        button(ui, 600.0, "Add");
    };
    let (down, up) = (under(&bars(), page), under(&[keyboard()], page));
    assert_eq!(
        diff(&down, &up),
        "scene 0 since 0 · moving\nkeyboard up from y438, over 2 rows\n"
    );
    assert_eq!(
        diff(&up, &down),
        "scene 0 since 0 · moving\nkeyboard down\n"
    );
    assert!(reads_differ(&down, &up) && !rows_differ(&down, &up));
    assert!(diff(&up, &up).contains("no changes"));
}
