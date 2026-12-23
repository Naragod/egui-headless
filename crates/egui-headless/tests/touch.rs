//! A finger on the probe's touch page, on the surfaces that have one.

mod common;

use common::probe::FRAME_MS_ENV;
use common::{App, Client, at, by_ref, has};
use egui_headless::protocol::{ErrorKind, SURFACE_ENV};
use serde_json::{Value, json};

/// Not a test: the entry point the other tests start as an app process.
#[test]
fn child() {
    common::run_child();
}

/// The touch page on `surface`.
fn page_with(surface: &str, envs: &[(&str, &str)]) -> (App, Client) {
    let envs: Vec<_> = envs
        .iter()
        .copied()
        .chain([(SURFACE_ENV, surface)])
        .collect();
    let app = App::start_with("probe", &envs);
    let mut c = app.client();
    c.command("touch_page", json!({}));
    (app, c)
}

fn page(surface: &str) -> (App, Client) {
    page_with(surface, &[])
}

fn facts(c: &mut Client) -> Value {
    c.command_result("touch_facts", json!({}))
}

fn tap(c: &mut Client, words: &str) -> String {
    let r = c.ref_of("button", words);
    c.ok(json!({ "op": "tap", "target": by_ref(&r) })).text
}

#[test]
fn a_tap_clicks_once_shows_its_press_and_leaves_no_pointer() {
    let (_app, mut c) = page("phone");
    tap(&mut c, "Press");
    let f = facts(&mut c);
    assert_eq!(f["clicks"], 1, "{f}");
    assert!(f["pressed_frames"].as_u64() >= Some(3), "{f}");
    assert_eq!(
        [&f["hovered"], &f["pointer"], &f["touching"]],
        [false; 3],
        "{f}"
    );
}

#[test]
fn a_tap_stays_a_tap_when_frames_run_slow() {
    let (_app, mut c) = page_with("phone", &[(FRAME_MS_ENV, "300")]);
    tap(&mut c, "Menu");
    let f = facts(&mut c);
    assert_eq!(
        (&f["menu_clicks"], &f["long_presses"]),
        (&json!(1), &json!(0)),
        "{f}"
    );
}

#[test]
fn a_tap_waits_for_no_tooltip() {
    let (_app, mut c) = page("phone");
    let reply = tap(&mut c, "Tip");
    assert!(reply.contains("settled"), "{reply}");
    assert!(!has(&c.table(), "Touch tip"));
}

#[test]
fn a_tap_is_refused_where_a_click_is() {
    let (_app, mut c) = page("phone");
    let off = c.ref_of("button", "Off");
    let refused = c.refused(
        json!({ "op": "tap", "target": by_ref(&off) }),
        ErrorKind::BadRequest,
    );
    assert!(refused.text.contains("is disabled"), "{}", refused.text);
    let outside = json!({ "op": "tap", "target": at(500.0, 10.0) });
    c.refused(outside, ErrorKind::BadRequest);
}

#[test]
fn a_phone_refuses_the_mouse_and_a_mac_the_finger() {
    let (_app, mut c) = page("phone");
    let press = c.ref_of("button", "Press");
    let refused = c.refused(
        json!({ "op": "click", "target": by_ref(&press) }),
        ErrorKind::BadRequest,
    );
    assert!(refused.text.contains("Use ui_tap."), "{}", refused.text);
    assert_eq!(facts(&mut c)["pressed_frames"], 0);

    let (_app, mut c) = page("mac");
    let press = c.ref_of("button", "Press");
    let refused = c.refused(
        json!({ "op": "tap", "target": by_ref(&press) }),
        ErrorKind::BadRequest,
    );
    assert!(refused.text.contains("no touch screen"), "{}", refused.text);
    assert_eq!(facts(&mut c)["pressed_frames"], 0);
}

#[test]
fn a_windows_run_takes_a_click_and_a_tap_in_turn() {
    let (_app, mut c) = page("windows");
    let press = c.ref_of("button", "Press");
    c.click(&press);
    assert_eq!(facts(&mut c)["pointer"], true, "a mouse stays where it is");
    tap(&mut c, "Press");
    assert_eq!(facts(&mut c)["pointer"], false, "a finger does not");
    c.click(&press);
    assert_eq!(facts(&mut c)["clicks"], 3);
}

fn type_note(c: &mut Client, text: &str) {
    let note = c.ref_of("textinput", "Note");
    c.ok(json!({ "op": "type_text", "target": by_ref(&note), "text": text }));
}

fn note(c: &mut Client) -> String {
    let rows = c.table();
    let field = rows.iter().find(|r| r.role == "textinput");
    field.expect("the field").value.clone()
}

#[test]
fn typing_taps_its_field_on_a_phone_and_appends() {
    let (_app, mut c) = page("phone");
    type_note(&mut c, "ab");
    type_note(&mut c, "cd");
    assert_eq!(note(&mut c), "abcd");
    assert_eq!(facts(&mut c)["pointer"], false);
}

#[test]
fn typing_on_windows_points_with_what_pointed_last() {
    let (_app, mut c) = page("windows");
    type_note(&mut c, "a");
    assert_eq!(facts(&mut c)["pointer"], true, "a mouse at first");
    tap(&mut c, "Press");
    type_note(&mut c, "b");
    assert_eq!(facts(&mut c)["pointer"], false, "a finger after a tap");
    let press = c.ref_of("button", "Press");
    c.click(&press);
    type_note(&mut c, "c");
    assert_eq!(facts(&mut c)["pointer"], true, "a mouse after a click");
    assert_eq!(note(&mut c), "abc");
}

#[test]
fn a_file_dropped_on_a_phone_leaves_no_pointer() {
    let (app, mut c) = page("phone");
    let file = app.dir().join("notes.csv");
    std::fs::write(&file, "a,b\n").expect("write");
    c.ok(json!({ "op": "drop_files", "paths": [file] }));
    let f = facts(&mut c);
    assert_eq!(
        (&f["drops"], &f["pointer"]),
        (&json!(1), &json!(false)),
        "{f}"
    );
}
