//! A finger on the probe's touch page, on the surfaces that have one.

mod common;

use common::probe::FRAME_MS_ENV;
use common::{App, Client, Row, at, by_ref, find, has, with};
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
fn the_touch_page_keeps_clear_of_a_phones_bars() {
    let (_app, mut c) = page("phone");
    let rows = c.table();
    for (role, words) in [
        ("button", "Press"),
        ("button", "Menu"),
        ("textinput", "Note"),
        ("button", "Small box"),
        ("button", "Chart"),
    ] {
        let row = find(&rows, role, words);
        let inside = row.y >= 27.0 && row.y + row.h <= 732.0;
        assert!(inside, "{words}: y{} h{}", row.y, row.h);
    }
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
fn a_tap_clicks_and_types_when_one_frame_outlasts_it() {
    let (_app, mut c) = page_with("phone", &[(FRAME_MS_ENV, "450")]);
    let reply = tap(&mut c, "Menu");
    assert!(!reply.contains("note:"), "{reply}");
    assert_eq!(facts(&mut c)["menu_clicks"], 1);
    type_note(&mut c, "milk");
    assert_eq!(note(&mut c), "milk");
}

#[test]
fn a_tap_says_when_a_frame_held_it_too_long_to_click() {
    let (_app, mut c) = page_with("phone", &[(FRAME_MS_ENV, "900")]);
    let reply = tap(&mut c, "Menu");
    assert!(reply.starts_with("note: the finger was down"), "{reply}");
    assert_eq!(facts(&mut c)["menu_clicks"], 0);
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
    let request = json!({ "op": "hold", "target": by_ref(&r) });
    c.ok(with(request, extra)).text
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
fn a_hold_right_after_a_tap_still_shows_a_tooltip() {
    let (_app, mut c) = page("phone");
    let press = c.ref_of("button", "Press");
    let tip = c.ref_of("button", "Tip");
    c.ok(json!({ "op": "tap", "target": by_ref(&press), "observe": "none" }));
    let reply = c.ok(json!({ "op": "hold", "target": by_ref(&tip) })).text;
    assert!(reply.contains("Touch tip"), "{reply}");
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
    let mut noted = |ms: u64| {
        let reply = hold(&mut c, "Press", json!({ "ms": ms }));
        reply.contains("close to this app's long press, 800 ms")
    };
    assert!(!noted(1000));
    // A busy machine may lift late, and then the note is not due.
    assert!((0..5).any(|_| noted(800)));
}

#[test]
fn a_hold_past_its_limits_is_refused() {
    let (_app, mut c) = page("phone");
    for ms in [0, 10_001] {
        c.refused(
            json!({ "op": "hold", "target": at(10.0, 100.0), "ms": ms }),
            ErrorKind::BadRequest,
        );
    }
}

/// A point on the touch page's list, beside its chart, and one on the chart.
const LIST: (f32, f32) = (300.0, 660.0);
const CHART: (f32, f32) = (80.0, 600.0);

fn swipe(c: &mut Client, from: (f32, f32), extra: Value) -> String {
    let request = json!({ "op": "swipe", "from": at(from.0, from.1) });
    c.ok(with(request, extra)).text
}

/// A swipe up the list that lifts at speed. A machine busy with other tests may run frames so
/// slow that egui reads none, and the reply then says so; that swipe goes again.
fn flick(c: &mut Client, max_ms: u64) -> String {
    for _ in 0..5 {
        let extra = json!({ "delta": [0.0, -300.0], "max_ms": max_ms });
        let reply = swipe(c, LIST, extra);
        if !reply.contains("no speed at the lift") {
            return reply;
        }
    }
    panic!("five swipes in a row lifted with no speed");
}

/// One of the page's facts, as a number.
fn number(c: &mut Client, fact: &str) -> f64 {
    facts(c)[fact].as_f64().expect("a number")
}

#[test]
fn the_first_swipe_of_a_run_moves_no_list_and_says_so() {
    let (_app, mut c) = page("phone");
    let reply = swipe(&mut c, LIST, json!({ "delta": [0.0, -300.0] }));
    assert!(
        reply.contains("note: this is the run's first touch"),
        "{reply}"
    );
    assert_eq!(number(&mut c, "list_offset"), 0.0);
    let before = number(&mut c, "list_offset");
    let reply = flick(&mut c, 5000);
    assert!(!reply.contains("note:"), "{reply}");
    let moved = number(&mut c, "list_offset") - before;
    assert!(moved > 400.0, "the list coasts past the finger: {moved}");
    let f = facts(&mut c);
    assert_eq!(
        (&f["pointer"], &f["touching"]),
        (&json!(false), &json!(false)),
        "{f}"
    );
}

#[test]
fn a_swipe_that_rests_moves_the_list_as_far_as_the_finger() {
    let (_app, mut c) = page("phone");
    tap(&mut c, "Press");
    swipe(
        &mut c,
        LIST,
        json!({ "to": at(LIST.0, LIST.1 - 300.0), "rest": true }),
    );
    let offset = number(&mut c, "list_offset");
    assert!((offset - 300.0).abs() <= 1.0, "{offset}");
}

#[test]
fn a_swipe_after_a_parked_mouse_moves_the_list_by_the_swipe_alone() {
    let (_app, mut c) = page("windows");
    tap(&mut c, "Press");
    let press = c.ref_of("button", "Press");
    c.click(&press);
    swipe(
        &mut c,
        LIST,
        json!({ "delta": [0.0, -300.0], "rest": true }),
    );
    let offset = number(&mut c, "list_offset");
    assert!((offset - 300.0).abs() <= 1.0, "{offset}");
}

#[test]
fn a_swipe_from_a_chart_that_takes_drags_leaves_the_list_still() {
    let (_app, mut c) = page("phone");
    tap(&mut c, "Press");
    swipe(&mut c, CHART, json!({ "delta": [0.0, -300.0] }));
    let f = facts(&mut c);
    assert_eq!(f["list_offset"], 0.0, "{f}");
    assert!(f["chart_dragged"].as_f64() < Some(-290.0), "{f}");
}

#[test]
fn a_swipe_cut_short_reads_as_moving() {
    let (_app, mut c) = page("phone");
    tap(&mut c, "Press");
    let reply = flick(&mut c, 200);
    assert!(reply.contains("moving"), "{reply}");
}

#[test]
fn a_swipe_moves_a_slider() {
    let (_app, mut c) = page("phone");
    let rows = c.table();
    let slider = rows.iter().find(|r| r.role == "slider").expect("a slider");
    let request = json!({
        "op": "swipe", "from": by_ref(&slider.r#ref), "delta": [30.0, 0.0], "rest": true,
    });
    c.ok(request);
    let level = number(&mut c, "slider");
    assert!((70.0..100.0).contains(&level), "{level}");
}

#[test]
fn a_swipe_reads_the_screen_at_each_stop() {
    let (_app, mut c) = page("phone");
    tap(&mut c, "Press");
    let extra = json!({ "delta": [0.0, -300.0], "rest": true, "frames_at": [0.5] });
    let reply = swipe(&mut c, LIST, extra);
    let (stop, end) = reply.split_once("at the end:").expect("an end part");
    assert!(
        stop.starts_with("at 50% of the swipe, finger down at 300,510:"),
        "{reply}"
    );
    assert!(stop.contains("-150") && end.contains("-150"), "{reply}");
}

#[test]
fn a_swipe_no_finger_should_make_is_refused() {
    let (_app, mut c) = page("phone");
    for (delta, words) in [
        ([0.0, -900.0], "the farthest from here is dx 0, dy -660"),
        ([0.0, 4.0], "use ui_tap"),
    ] {
        let refused = c.refused(
            json!({ "op": "swipe", "from": at(LIST.0, LIST.1), "delta": delta }),
            ErrorKind::BadRequest,
        );
        assert!(refused.text.contains(words), "{}", refused.text);
    }
    let f = facts(&mut c);
    assert_eq!(
        (&f["touching"], &f["pressed_frames"]),
        (&json!(false), &json!(0)),
        "{f}"
    );
}

#[test]
fn a_swipe_whose_frames_run_slow_says_why_nothing_coasts() {
    let (_app, mut c) = page_with("phone", &[(FRAME_MS_ENV, "150")]);
    let reply = swipe(&mut c, LIST, json!({ "delta": [0.0, -300.0] }));
    assert!(
        reply.contains("the finger had no speed at the lift"),
        "{reply}"
    );
}

#[test]
fn a_pinch_zooms_by_its_scale_and_leaves_no_finger_down() {
    let (_app, mut c) = page("phone");
    let big = c.ref_of("button", "Big box");
    for scale in [2.0, 0.5, 3.0] {
        let before = number(&mut c, "zoom");
        c.ok(json!({ "op": "pinch", "target": by_ref(&big), "scale": scale }));
        let got = number(&mut c, "zoom") / before;
        assert!((got / scale - 1.0).abs() < 0.01, "{got} for {scale}");
    }
    tap(&mut c, "Press");
    let f = facts(&mut c);
    assert_eq!(
        (&f["touching"], &f["pointer"]),
        (&json!(false), &json!(false)),
        "{f}"
    );
    assert_eq!(
        (&f["clicks"], &f["big_presses"]),
        (&json!(1), &json!(3)),
        "{f}"
    );
}

#[test]
fn a_pinch_on_a_small_box_presses_that_box() {
    let (_app, mut c) = page("phone");
    let small = c.ref_of("button", "Small box");
    c.ok(json!({ "op": "pinch", "target": by_ref(&small), "scale": 2.0 }));
    let f = facts(&mut c);
    assert_eq!(
        (&f["small_presses"], &f["big_presses"]),
        (&json!(1), &json!(0)),
        "{f}"
    );
    assert!((number(&mut c, "zoom") - 2.0).abs() < 0.02, "{f}");
}

#[test]
fn a_pinch_with_no_room_is_refused_before_a_finger_lands() {
    let (_app, mut c) = page("phone");
    let refused = c.refused(
        json!({ "op": "pinch", "target": at(355.0, 100.0), "scale": 3.0 }),
        ErrorKind::BadRequest,
    );
    assert!(refused.text.contains("scale takes"), "{}", refused.text);
    let reply = swipe(&mut c, LIST, json!({ "delta": [0.0, -300.0] }));
    assert!(reply.contains("the run's first touch"), "{reply}");
}

#[test]
fn acts_that_change_nothing_say_so_on_a_phone() {
    let (_app, mut c) = page("phone");
    let key = json!({ "op": "press_key", "key": "F5" });
    let reply = c.ok(key).text;
    assert!(
        reply.contains("no changes: the key was sent; it changed no row or state\nfocus none\n"),
        "{reply}"
    );
    let press = c.ref_of("button", "Press");
    let sent = format!("sent to {press} button \"Press\"; it changed no row or state");
    let reply = tap(&mut c, "Press");
    assert!(
        reply.contains(&format!("no changes: the tap was {sent}")),
        "{reply}"
    );
    let reply = hold(&mut c, "Press", json!({ "ms": 200 }));
    assert_eq!(reply.matches(&sent).count(), 1, "{reply}");
    // A hold that opens a menu, or one whose menu stays, is not dead.
    let reply = hold(&mut c, "Menu", json!({}));
    assert!(!reply.contains("was sent"), "{reply}");
}

#[test]
fn a_drag_that_moves_a_slider_is_not_called_dead() {
    let (_app, mut c) = page("phone");
    let level = c.ref_of("slider", "Level");
    let dragged =
        json!({ "op": "swipe", "from": by_ref(&level), "delta": [30.0, 0.0], "rest": true });
    let reply = c.ok(dragged).text;
    assert!(!reply.contains("was sent"), "{reply}");
}

#[test]
fn a_field_that_takes_no_typing_says_a_tap_was_tried() {
    let app = App::start_with("edge", &[(SURFACE_ENV, "phone")]);
    let mut c = app.client();
    let field = c.ref_of("textinput", "Locked");
    let typing = json!({ "op": "type_text", "target": by_ref(&field), "text": "x" });
    let refused = c.refused(typing, ErrorKind::BadRequest).text;
    assert!(refused.contains("took no focus from a tap at"), "{refused}");
}

#[test]
fn a_hold_by_an_old_ref_names_it_when_the_picture_is_not_saved() {
    let old = {
        let (_app, mut c) = page("phone");
        c.ref_of("button", "Press")
    };
    // The page opens in silence, or its reply would show the ref.
    let app = App::start_with("probe", &[(SURFACE_ENV, "phone")]);
    let mut c = app.client();
    c.ok(json!({ "op": "command", "name": "touch_page", "observe": "none" }));
    let file = app.dir().join("a file");
    std::fs::write(&file, "x").expect("write");
    let hold = json!({
        "op": "hold", "target": by_ref(&old), "ms": 100, "path": file.join("held.png"),
    });
    let failed = c.refused(hold, ErrorKind::Io).text;
    assert!(failed.starts_with("could not save"), "{failed}");
    let note = format!("\nnote: this run had not shown {old} yet; here it is button \"Press\"");
    assert!(failed.contains(&note), "{failed}");
}

#[test]
fn a_run_with_a_finger_alone_says_what_a_finger_may_miss() {
    let small = |surface| {
        let (_app, mut c) = page(surface);
        let text = c.ok(json!({ "op": "scene" })).text;
        text.contains("note SMALL_TARGET small for a finger: ")
    };
    assert_eq!(["phone", "tablet"].map(small), [true; 2]);
    assert_eq!(["mac", "windows"].map(small), [false; 2]);
}
