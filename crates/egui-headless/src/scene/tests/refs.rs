//! Which ref each widget gets, and what keeps it.

use super::*;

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
