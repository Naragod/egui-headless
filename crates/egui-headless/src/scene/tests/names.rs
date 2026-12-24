//! Which control a name means.

use super::*;

fn asked(name: &str) -> Asked<'_> {
    Asked {
        name,
        role: None,
        field: false,
    }
}

fn names(found: &[&Widget]) -> Vec<String> {
    found.iter().map(|w| w.name.clone()).collect()
}

#[test]
fn a_name_is_whole_or_held_and_goes_to_controls_alone() {
    let s = scene(|ui| {
        ui.label("Save");
        let _ = ui.button("Save as");
        let _ = ui.button("Save");
        ui.add_enabled_ui(false, |ui| {
            ui.label("Save");
            ui.add(egui::ProgressBar::new(0.5).text("Save"));
            let _ = ui.button("save");
        });
    });
    assert_eq!(names(&asked("SAVE").exact(&s)), ["Save", "save"]);
    let held = names(&asked("save").holding(&s));
    assert_eq!(held, ["Save as", "Save", "save"]);
}

#[test]
fn a_name_reads_as_its_row_prints_it() {
    let long = "Pay the rent for the house on the hill before the end of the month";
    let s = scene(|ui| {
        ui.set_max_width(120.0);
        ui.add(Button::new(long).wrap_mode(TextWrapMode::Truncate));
        let _ = ui.button("Two\nlines");
    });
    let cut = named(&s, long).elided.clone().expect("cut short");
    assert_ne!(cut, long);
    assert_eq!(asked(&cut).exact(&s).len(), 1);
    assert_eq!(asked(long).exact(&s).len(), 1);
    assert_eq!(asked("Two\\nlines").exact(&s).len(), 1);
}

#[test]
fn a_name_held_by_cutting_a_longer_word_is_not_meant() {
    let s = scene(|ui| {
        for name in ["Delete 10", "Book a flight"] {
            let _ = ui.button(name);
        }
    });
    for cut in ["Delete 1", "OK"] {
        assert!(asked(cut).holding(&s).is_empty(), "{cut}");
        assert_eq!(closest(&asked(cut), &s).len(), 1, "{cut}");
    }
    assert_eq!(names(&asked("book").holding(&s)), ["Book a flight"]);
}

#[test]
fn a_slider_and_its_number_are_two_controls() {
    let mut volume = 3.0;
    let s = scene(|ui| {
        ui.add(egui::Slider::new(&mut volume, 0.0..=9.0).text("Volume"));
    });
    let found = asked("Volume").exact(&s);
    let mut roles: Vec<&str> = found.iter().map(|w| w.role.as_str()).collect();
    roles.sort_unstable();
    assert_eq!(roles, ["slider", "spinbutton"]);
}

#[test]
fn a_refusal_names_a_plain_label_and_no_bare_handle() {
    let s = scene(|ui| {
        ui.horizontal(|ui| {
            ui.label("Status");
            ui.allocate_response(vec2(6.0, 18.0), Sense::click_and_drag());
        });
    });
    assert!(
        s.widgets.iter().any(|w| w.role == "unknown"),
        "{}",
        rows(&s)
    );
    let near = closest(&asked("Status"), &s);
    assert_eq!(names(&near), ["Status"]);
    assert_eq!(near[0].role, "label");
}

#[test]
fn a_list_one_row_short_is_said_to_run_on() {
    let list = |count: usize| {
        scene(move |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ScrollArea::vertical()
                .max_height(100.0)
                .show_rows(ui, 20.0, count, |ui, range| {
                    for i in range {
                        ui.add_sized([80.0, 20.0], Button::new(format!("Item {i}")));
                    }
                });
        })
    };
    let laid = |s: &Scene| s.widgets.iter().filter(|w| w.role == "button").count();
    let whole = list(6);
    assert_eq!(laid(&whole), 6, "{}", rows(&whole));
    assert!(unlaid_rows(&whole).is_empty());
    let short = list(7);
    assert_eq!(laid(&short), 6, "{}", rows(&short));
    let notes = unlaid_rows(&short);
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains("runs on 20 pt below"), "{}", notes[0]);
}

#[test]
fn a_sideways_list_is_said_to_run_on() {
    let s = scene(|ui| {
        ScrollArea::horizontal().show_viewport(ui, |ui, view| {
            ui.set_width(2000.0);
            for i in 0..20 {
                let left = i as f32 * 100.0;
                if (view.min.x..view.max.x).contains(&left) {
                    let corner = ui.max_rect().min + vec2(left, 0.0);
                    let place = Rect::from_min_size(corner, vec2(90.0, 20.0));
                    ui.put(place, Button::new(format!("Col {i}")));
                }
            }
        });
    });
    let notes = unlaid_rows(&s);
    assert_eq!(notes.len(), 1, "{}", rows(&s));
    assert!(
        notes[0].contains("pt to the right with nothing"),
        "{}",
        notes[0]
    );
}

#[test]
fn a_refusal_names_the_closest_first() {
    let mut words = String::new();
    let mut other = String::new();
    let s = scene(|ui| {
        // Nearer to the label than the field on its row is, but on another.
        ui.add(egui::TextEdit::singleline(&mut other).desired_width(20.0));
        ui.horizontal(|ui| {
            ui.label("Email");
            ui.text_edit_singleline(&mut words);
        });
        let _ = ui.button("Send the email");
        let _ = ui.button("The end");
    });
    let field = Asked {
        field: true,
        ..asked("Email")
    };
    let near = closest(&field, &s);
    assert_eq!(names(&near), ["", "Send the email", "Email"]);
    let beside = named(&s, "Email").rect.y_range();
    assert!(near[0].is_text_input() && beside.contains(near[0].rect.center().y));
    let door = asked("Open the door");
    let why = none(&door, &closest(&door, &s));
    assert!(
        why.starts_with("no control is named \"Open the door\". Closest: w"),
        "{why}"
    );
    assert!(
        why.contains("\"The end\"") && !why.contains("\"Email\""),
        "{why}"
    );
    let zebra = asked("zebra");
    let why = none(&zebra, &closest(&zebra, &s));
    assert!(
        why.ends_with("read the scene for the names it has"),
        "{why}"
    );
}
