//! A phone's bars and keyboard over an app that fills the screen.

mod common;

use common::bars_app::{OWN_TOP_ENV, TOLD_ENV};
use common::{App, Client, STDERR_FILE, at, by_ref};
use egui_headless::BARS_ENV;
use egui_headless::protocol::{SIZE_ENV, SURFACE_ENV};
use serde_json::{Value, json};
use std::process::Stdio;
use std::time::Duration;

/// Not a test: the entry point the other tests start as an app process.
#[test]
fn child() {
    common::run_child();
}

fn start(surface: &str, envs: &[(&str, &str)]) -> (App, Client) {
    let envs: Vec<_> = envs
        .iter()
        .copied()
        .chain([(SURFACE_ENV, surface)])
        .collect();
    let app = App::start_with("bars", &envs);
    let c = app.client();
    (app, c)
}

/// A phone whose app is told of its bars, or not.
fn phone(told: bool) -> (App, Client) {
    match told {
        true => start("phone", &[(TOLD_ENV, "1")]),
        false => start("phone", &[]),
    }
}

fn facts(c: &mut Client) -> Value {
    c.command_result("facts", json!({}))
}

fn tap(c: &mut Client, role: &str, words: &str) -> String {
    let r = c.ref_of(role, words);
    c.ok(json!({ "op": "tap", "target": by_ref(&r) })).text
}

fn tap_field(c: &mut Client, words: &str) -> String {
    tap(c, "textinput", words)
}

/// A tap on bare page.
fn tap_away(c: &mut Client) -> String {
    c.ok(json!({ "op": "tap", "target": at(300.0, 250.0) }))
        .text
}

fn back(c: &mut Client) -> String {
    c.ok(json!({ "op": "press_key", "key": "BrowserBack" }))
        .text
}

const CLOSED: &str = "closed the keyboard; the app got no key";

#[test]
fn a_told_app_has_the_room_the_bars_and_the_keyboard_leave() {
    let (_app, mut c) = phone(true);
    let f = facts(&mut c);
    assert_eq!(f["room"], json!([0.0, 27.0, 360.0, 732.0]), "{f}");
    assert_eq!(f["keyboard_up"], false);

    let reply = tap_field(&mut c, "Name");
    assert!(reply.contains(" · settled"), "{reply}");
    let f = facts(&mut c);
    assert_eq!(f["room"], json!([0.0, 27.0, 360.0, 438.0]), "{f}");
    assert_eq!(f["keyboard_up"], true);

    tap_away(&mut c);
    let f = facts(&mut c);
    assert_eq!(f["room"], json!([0.0, 27.0, 360.0, 732.0]), "{f}");
    assert_eq!(f["keyboard_up"], false);
}

#[test]
fn an_app_that_does_not_ask_is_told_nothing() {
    let (_app, mut c) = phone(false);
    let whole = json!([0.0, 0.0, 360.0, 780.0]);
    assert_eq!(facts(&mut c)["room"], whole);
    tap_field(&mut c, "Name");
    let f = facts(&mut c);
    assert_eq!((&f["room"], &f["keyboard_up"]), (&whole, &json!(true)));
}

#[test]
fn a_mac_run_has_no_bars_and_no_keyboard() {
    let (_app, mut c) = start("mac", &[(TOLD_ENV, "1"), (SIZE_ENV, "360x780")]);
    let field = c.ref_of("textinput", "Name");
    c.click(&field);
    let f = facts(&mut c);
    assert_eq!(f["room"], json!([0.0, 0.0, 360.0, 780.0]), "{f}");
    assert_eq!(f["keyboard_up"], false);
}

#[test]
fn the_keyboard_stays_up_from_field_to_field() {
    for told in [true, false] {
        let (_app, mut c) = phone(told);
        for field in ["Name", "City", "Name"] {
            tap_field(&mut c, field);
        }
        let f = facts(&mut c);
        assert_eq!((&f["rises"], &f["keyboard_up"]), (&json!(1), &json!(true)));
    }
}

#[test]
fn a_page_that_hides_its_own_field_settles_with_the_keyboard_up() {
    let (_app, mut c) = phone(true);
    let reply = tap_field(&mut c, "Low");
    assert!(reply.contains(" · settled"), "{reply}");
    let f = facts(&mut c);
    assert_eq!((&f["rises"], &f["keyboard_up"]), (&json!(1), &json!(true)));

    // Back gives the room again, so the field shows and asks; the keyboard stays closed.
    let reply = back(&mut c);
    assert!(reply.starts_with(CLOSED), "{reply}");
    assert!(reply.contains(" · settled"), "{reply}");
    let f = facts(&mut c);
    assert_eq!((&f["rises"], &f["keyboard_up"]), (&json!(1), &json!(false)));
    assert_eq!(f["room"][3], 732.0);
}

#[test]
fn back_closes_the_keyboard_before_it_reaches_the_app() {
    let (_app, mut c) = phone(false);
    tap_field(&mut c, "Name");
    assert!(back(&mut c).starts_with(CLOSED));
    let f = facts(&mut c);
    assert_eq!((&f["backs"], &f["keyboard_up"]), (&json!(0), &json!(false)));

    let reply = back(&mut c);
    assert!(!reply.contains(CLOSED), "{reply}");
    assert_eq!(facts(&mut c)["backs"], 1);

    tap_field(&mut c, "Name");
    assert_eq!(facts(&mut c)["keyboard_up"], true, "a new tap raises it");
}

#[test]
fn a_phone_on_its_side_tells_of_the_camera_and_the_bar_on_the_right() {
    let (_app, mut c) = start("phone", &[(TOLD_ENV, "1"), (SIZE_ENV, "780x360")]);
    assert_eq!(facts(&mut c)["room"], json!([27.0, 30.0, 732.0, 360.0]));
    tap_field(&mut c, "Name");
    assert_eq!(facts(&mut c)["room"], json!([27.0, 30.0, 732.0, 160.0]));
}

#[test]
fn a_zoomed_app_is_told_in_its_own_points() {
    let (_app, mut c) = phone(true);
    c.command("zoom", json!({ "factor": 1.25 }));
    let f = facts(&mut c);
    let room: Vec<f64> = serde_json::from_value(f["room"].clone()).expect("a box");
    let wanted = [0.0, 27.0 / 1.25, 288.0, 732.0 / 1.25];
    let close = room.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 0.01);
    assert!(close, "{f}");
}

#[test]
fn an_app_that_sets_its_own_safe_area_wins() {
    let (_app, mut c) = start("phone", &[(TOLD_ENV, "1"), (OWN_TOP_ENV, "50")]);
    assert_eq!(facts(&mut c)["room"], json!([0.0, 50.0, 360.0, 780.0]));
}

#[test]
fn an_app_that_clears_what_egui_keeps_still_hears_of_the_keyboard() {
    let (_app, mut c) = phone(true);
    tap_field(&mut c, "Name");
    c.command("forget", json!({}));
    assert_eq!(facts(&mut c)["keyboard_up"], true);
}

#[test]
fn a_told_app_in_a_tiny_window_stays_up() {
    let (_app, mut c) = start("phone", &[(TOLD_ENV, "1"), (SIZE_ENV, "60x40")]);
    c.ok(json!({ "op": "scene" }));
    c.ok(json!({ "op": "resize", "width": 5.0, "height": 5.0 }));
}

#[test]
fn the_bars_can_be_switched_off() {
    let (_app, mut c) = start("phone", &[(TOLD_ENV, "1"), (BARS_ENV, "none")]);
    tap_field(&mut c, "Name");
    back(&mut c);
    let f = facts(&mut c);
    assert_eq!(f["room"], json!([0.0, 0.0, 360.0, 780.0]), "{f}");
    assert_eq!((&f["backs"], &f["keyboard_up"]), (&json!(1), &json!(false)));
}

#[test]
fn a_misspelt_bars_setting_stops_the_start() {
    let dir = tempfile::tempdir().expect("dir");
    let mut command = common::command("bars", dir.path(), &[(BARS_ENV, "off")]);
    let mut child = command.stdin(Stdio::null()).spawn().expect("spawn");
    let end = std::time::Instant::now() + Duration::from_secs(30);
    let status = loop {
        if let Some(status) = child.try_wait().expect("a status") {
            break status;
        }
        if std::time::Instant::now() > end {
            let _ = child.kill();
            panic!("it started");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let words = common::read(&dir.path().join(STDERR_FILE));
    assert!(
        !status.success() && words.contains("EGUI_HEADLESS_BARS=off: expected none"),
        "{words}"
    );
}

fn scene(c: &mut Client) -> String {
    c.ok(json!({ "op": "scene" })).text
}

#[test]
fn the_text_names_what_the_bars_and_the_keyboard_cover() {
    let (_app, mut c) = phone(false);
    let first = scene(&mut c);
    let head = " · phone · 360x780 pt (1080x2340 px) @3x · bars 27/48, app not told · settled";
    assert!(first.contains(head), "{first}");
    assert!(first.contains("\"Save\"(under button bar)"), "{first}");
    assert!(
        first.contains("! note UNDER_BARS button bar covers 1 control: "),
        "{first}"
    );

    let reply = tap_field(&mut c, "Name");
    assert!(reply.contains("\nkeyboard up from y438, over "), "{reply}");
    assert!(!reply.contains("\"Save\""), "{reply}");
    let up = scene(&mut c);
    assert!(up.contains(" · keyboard from y438 · "), "{up}");
    assert!(
        up.contains("UNDER_BARS keyboard covers 3 controls: "),
        "{up}"
    );

    let reply = tap_away(&mut c);
    assert!(reply.contains("\nkeyboard down\n"), "{reply}");
}

#[test]
fn a_told_app_gets_no_flag() {
    let (_app, mut c) = phone(true);
    let first = scene(&mut c);
    assert!(first.contains(" · bars 27/48, app told · "), "{first}");
    tap_field(&mut c, "Name");
    let up = scene(&mut c);
    assert!(up.contains(" · keyboard from y438 · "), "{up}");
    assert!(!format!("{first}{up}").contains("UNDER_BARS"), "{up}");
}

#[test]
fn a_field_its_page_pushed_out_of_view_is_named() {
    let (_app, mut c) = phone(true);
    tap_field(&mut c, "Low");
    let up = scene(&mut c);
    assert!(
        up.contains("UNDER_BARS keyboard covers 1 control: "),
        "{up}"
    );
    assert!(up.contains("\"Low\". Press BrowserBack"), "{up}");
}

#[test]
fn an_act_that_moves_the_keyboard_alone_is_not_called_dead() {
    let (_app, mut c) = phone(false);
    tap_field(&mut c, "Name");
    let reply = back(&mut c);
    assert!(reply.contains("\nkeyboard down\n"), "{reply}");
    assert!(!reply.contains("it changed no row"), "{reply}");

    let field = c.ref_of("textinput", "Name");
    let quiet = json!({ "op": "tap", "target": by_ref(&field), "observe": "none" });
    let status = c.ok(quiet).text;
    assert!(
        status.contains(" · settled · keyboard up from y438"),
        "{status}"
    );
}

#[test]
fn guessed_and_missing_bars_say_so() {
    let (_app, mut c) = start("tablet", &[]);
    let head = scene(&mut c);
    assert!(
        head.contains(" · bars guessed 24/48, app not told · "),
        "{head}"
    );
    let (_app, mut c) = start("phone", &[(BARS_ENV, "none")]);
    let head = scene(&mut c);
    assert!(head.contains(" · bars none · settled"), "{head}");
    assert!(!head.contains("under "), "{head}");
    let (_app, mut c) = start("windows", &[]);
    assert!(!scene(&mut c).contains("bars"));
}

/// A picture of the screen, or of `region`.
fn picture(app: &App, c: &mut Client, region: Option<[f32; 4]>) -> image::RgbaImage {
    let path = app.dir().join("shot.png");
    c.ok(json!({ "op": "screenshot", "path": path, "region": region }));
    image::open(&path).expect("a PNG").to_rgba8()
}

const FLAT: [u8; 4] = [96, 96, 96, 255];

/// The rows of pixels, down the picture's bare right side, that a gray lies over.
fn edges(image: &image::RgbaImage) -> Vec<u32> {
    let x = image.width() - 4;
    let at = |y: u32| image.get_pixel(x, y).0;
    (1..image.height())
        .filter(|y| at(*y) != at(y - 1))
        .collect()
}

#[test]
fn a_picture_shows_the_whole_window_with_its_bars() {
    let (app, mut c) = phone(true);
    let first = picture(&app, &mut c, None);
    assert_eq!(first.dimensions(), (1080, 2340));
    assert_eq!(edges(&first), [27 * 3, 732 * 3]);
    assert!(
        first == picture(&app, &mut c, None),
        "the same screen twice"
    );

    // Ten points either side of the button bar's top.
    let part = picture(&app, &mut c, Some([300.0, 722.0, 60.0, 20.0]));
    assert_eq!((part.dimensions(), edges(&part)), ((180, 60), vec![30]));

    tap_field(&mut c, "Name");
    let up = picture(&app, &mut c, None);
    assert_eq!(edges(&up)[..2], [27 * 3, 438 * 3]);
    assert_eq!(up.get_pixel(900, 600 * 3).0, FLAT);
}

#[test]
fn a_zoomed_apps_bars_keep_their_pixels() {
    let (app, mut c) = phone(false);
    c.command("zoom", json!({ "factor": 1.25 }));
    let shown = picture(&app, &mut c, None);
    assert_eq!(shown.dimensions(), (1080, 2340));
    assert_eq!(edges(&shown), [27 * 3, 732 * 3]);
    let head = scene(&mut c);
    assert!(head.contains(" · bars 22/38, app not told · "), "{head}");
    tap_field(&mut c, "Name");
    let head = scene(&mut c);
    assert!(head.contains(" · keyboard from y350 · "), "{head}");
}

#[test]
fn a_run_with_no_bars_pictures_the_page_alone() {
    let (app, mut c) = start("phone", &[(BARS_ENV, "none")]);
    assert!(edges(&picture(&app, &mut c, None)).is_empty());
}

#[test]
fn a_holds_picture_shows_the_screen_under_the_finger() {
    let (app, mut c) = phone(false);
    let field = c.ref_of("textinput", "Name");
    let path = app.dir().join("held.png");
    c.ok(json!({ "op": "hold", "target": by_ref(&field), "ms": 200, "path": path }));
    assert_eq!(facts(&mut c)["keyboard_up"], true, "it rose on the lift");
    let held = image::open(&path).expect("a PNG").to_rgba8();
    assert_ne!(held.get_pixel(900, 600 * 3).0, FLAT);
}
