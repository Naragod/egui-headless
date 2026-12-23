//! A finger on the probe's touch page, on the surfaces that have one.

mod common;

use common::probe::FRAME_MS_ENV;
use common::{App, Client, Row, at, by_ref, find, has};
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
    assert!(f["pressed_frames"].as_u64() >= Some(2), "{f}");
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

/// The colour at the middle of `r`'s left edge, four points in, in the PNG at `path`.
fn colour_in(path: &std::path::Path, r: &Row, scale: f32) -> [u8; 4] {
    let image = image::open(path).expect("a PNG").to_rgba8();
    let (x, y) = ((r.x + 4.0) * scale, (r.y + r.h / 2.0) * scale);
    image.get_pixel(x as u32, y as u32).0
}

fn hold(c: &mut Client, words: &str, extra: Value) -> String {
    let r = c.ref_of("button", words);
    let mut request = json!({ "op": "hold", "target": by_ref(&r) });
    for (name, value) in extra.as_object().expect("fields") {
        request[name] = value.clone();
    }
    c.ok(request).text
}

#[test]
fn a_long_hold_opens_a_menu_and_a_short_one_clicks() {
    let (_app, mut c) = page("phone");
    let reply = hold(&mut c, "Menu", json!({ "ms": 100 }));
    assert!(!reply.contains("Menu row"), "{reply}");
    assert_eq!(facts(&mut c)["menu_clicks"], 1);
    let reply = hold(&mut c, "Menu", json!({}));
    assert!(reply.starts_with("while held 1000 ms at "), "{reply}");
    assert!(reply.contains("Menu row"), "{reply}");
    let f = facts(&mut c);
    assert_eq!(
        (&f["menu_clicks"], &f["pointer"]),
        (&json!(1), &json!(false)),
        "{f}"
    );
}

#[test]
fn a_tooltip_shows_under_a_held_finger_and_goes_with_it() {
    let (_app, mut c) = page("phone");
    let reply = hold(&mut c, "Tip", json!({}));
    let (held, after) = reply.split_once("after the lift:").expect("two parts");
    assert!(held.contains("Touch tip"), "{reply}");
    assert!(
        after.contains('-') && after.contains("Touch tip"),
        "{reply}"
    );
    assert!(!has(&c.table(), "Touch tip"));
}

#[test]
fn a_held_picture_shows_the_pressed_look() {
    let (app, mut c) = page("phone");
    let button = find(&c.table(), "button", "Press").clone();
    let (held, still) = (app.dir().join("held.png"), app.dir().join("still.png"));
    let reply = hold(&mut c, "Press", json!({ "ms": 300, "path": held }));
    assert!(
        reply.contains("saved ") && reply.contains("(1080x2340 px)"),
        "{reply}"
    );
    c.ok(json!({ "op": "screenshot", "path": still }));
    assert_ne!(
        colour_in(&held, &button, 3.0),
        colour_in(&still, &button, 3.0)
    );
}

#[test]
fn a_hold_whose_picture_fails_still_lifts_and_says_it_ran() {
    let (app, mut c) = page("phone");
    let press = c.ref_of("button", "Press");
    let file = app.dir().join("file");
    std::fs::write(&file, "x").expect("write");
    let request = json!({
        "op": "hold", "target": by_ref(&press), "ms": 100, "path": file.join("held.png"),
    });
    let failed = c.refused(request, ErrorKind::Io);
    assert!(
        failed.text.ends_with("The hold ran; do not send it again."),
        "{}",
        failed.text
    );
    let f = facts(&mut c);
    assert_eq!(
        (&f["clicks"], &f["touching"]),
        (&json!(1), &json!(false)),
        "{f}"
    );
}

#[test]
fn a_failed_held_picture_leaves_the_next_diff_whole() {
    let (app, mut c) = page("phone");
    let menu = c.ref_of("button", "Menu");
    let file = app.dir().join("file");
    std::fs::write(&file, "x").expect("write");
    let request = json!({ "op": "hold", "target": by_ref(&menu), "path": file.join("held.png") });
    c.refused(request, ErrorKind::Io);
    let diff = c.ok(json!({ "op": "press_key", "key": "F5" })).text;
    assert!(
        diff.contains("Menu row"),
        "the menu the failed hold opened: {diff}"
    );
}

#[test]
fn a_lift_near_the_long_press_is_noted() {
    let (_app, mut c) = page("phone");
    for (ms, near) in [(800, true), (1000, false)] {
        let reply = hold(&mut c, "Press", json!({ "ms": ms }));
        assert_eq!(
            reply.contains("close to this app's long press, 800 ms"),
            near,
            "{reply}"
        );
    }
}

#[test]
fn a_hold_past_its_limits_is_refused() {
    let (_app, mut c) = page("phone");
    for ms in [0, 10_001] {
        c.refused(
            json!({ "op": "hold", "target": at(10.0, 10.0), "ms": ms }),
            ErrorKind::BadRequest,
        );
    }
}
