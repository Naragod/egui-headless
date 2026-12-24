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
fn a_refusal_names_the_closest_first() {
    let mut words = String::new();
    let s = scene(|ui| {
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
    assert_eq!(names(&near), ["Send the email", ""]);
    assert!(near[1].is_text_input());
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
