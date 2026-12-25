//! Bringing a control into view by its name, wherever its lists stand.

mod common;

use common::{App, Client, by_ref};
use egui_headless::protocol::{ErrorKind, SIZE_ENV, SURFACE_ENV};
use serde_json::{Value, json};

/// Not a test: the entry point the other tests start as an app process.
#[test]
fn child() {
    common::run_child();
}

fn page_on(surface: &str, name: &str) -> (App, Client) {
    let envs = [(SURFACE_ENV, surface), (SIZE_ENV, "640x480")];
    let app = App::start_with("scrolls", &envs);
    let mut c = app.client();
    c.command("page", json!({ "name": name }));
    (app, c)
}

fn reveal(name: &str) -> Value {
    json!({ "op": "reveal", "name": name, "max_ms": 20_000 })
}

/// The ref a reveal of `name` gives.
fn shown(c: &mut Client, name: &str) -> String {
    let data = c.ok(reveal(name)).data.expect("data");
    data["ref"].as_str().expect("a ref").to_owned()
}

/// Reveals `name`, presses it as the surface does, and says what the app took the press for.
fn pressed(surface: &str, page: &str, name: &str) -> Value {
    let (_app, mut c) = page_on(surface, page);
    let r = shown(&mut c, name);
    let op = match surface {
        "phone" => "tap",
        _ => "click",
    };
    c.ok(json!({ "op": op, "target": by_ref(&r) }));
    c.command_result("pressed", json!({}))
}

#[test]
fn a_row_not_yet_laid_out_is_found_and_pressed_by_mouse_and_as_a_runs_first_touch() {
    for surface in ["mac", "phone"] {
        assert_eq!(pressed(surface, "buttons", "Pick 250"), "Pick 250");
    }
}

#[test]
fn a_name_that_starts_a_longer_one_goes_to_its_own_row() {
    // "Pick 2" is on the first screen, and so is "Pick 20", which holds its words.
    assert_eq!(pressed("mac", "buttons", "Pick 2"), "Pick 2");
    // "Pick 29" is not, and "Pick 290" to "Pick 299" hold no such whole number.
    assert_eq!(pressed("mac", "buttons", "Pick 29"), "Pick 29");
}

#[test]
fn a_row_in_a_list_far_down_a_list_is_found() {
    for surface in ["mac", "phone"] {
        assert_eq!(pressed(surface, "deep", "Deep 70"), "Deep 70");
    }
}

#[test]
fn a_row_laid_out_in_a_list_in_a_list_is_brought_into_view() {
    for (surface, page) in [("mac", "near"), ("mac", "far"), ("phone", "far")] {
        for name in ["Deep 3", "Deep 12", "Deep 40", "Deep 79"] {
            assert_eq!(pressed(surface, page, name), name, "{surface} {page}");
        }
    }
}

#[test]
fn a_page_that_never_settles_is_searched_and_a_search_cut_short_says_so() {
    let (_app, mut c) = page_on("mac", "busy");
    let r = shown(&mut c, "Pick 900");
    c.ok(json!({ "op": "click", "target": by_ref(&r) }));
    assert_eq!(c.command_result("pressed", json!({})), "Pick 900");
    let short = json!({ "op": "reveal", "name": "Pick 4999", "max_ms": 500 });
    let why = c.refused(short, ErrorKind::BadRequest).text;
    assert!(why.contains("note: time ran out "), "{why}");
}

#[test]
fn a_list_that_keeps_to_its_end_lets_go() {
    assert_eq!(pressed("mac", "log", "Oldest"), "Oldest");
}

#[test]
fn a_column_not_yet_laid_out_is_found() {
    assert_eq!(pressed("mac", "columns", "Column 70"), "Column 70");
}

#[test]
fn a_list_behind_a_modal_does_not_move() {
    let (_app, mut c) = page_on("mac", "behind");
    c.refused(reveal("Pick 90"), ErrorKind::BadRequest);
    let told = c.command_result("told", json!({}));
    assert_eq!(told[0]["by"], json!([0.0, 0.0]), "{told}");
}

#[test]
fn a_control_in_view_moves_no_list() {
    let (_app, mut c) = page_on("mac", "buttons");
    shown(&mut c, "Pick 3");
    let told = c.command_result("told", json!({}));
    assert_eq!(told[0]["by"], json!([0.0, 0.0]), "{told}");
}

#[test]
fn a_name_nowhere_is_refused_and_the_list_goes_back() {
    let (_app, mut c) = page_on("mac", "buttons");
    shown(&mut c, "Pick 100");
    let before = c.command_result("told", json!({}));
    let why = c.refused(reveal("Pick 999"), ErrorKind::BadRequest).text;
    assert!(why.contains("no control is named \"Pick 999\""), "{why}");
    assert_eq!(c.command_result("told", json!({})), before);
}

#[test]
fn an_empty_name_is_refused() {
    let (_app, mut c) = page_on("mac", "buttons");
    let why = c.refused(reveal(" "), ErrorKind::BadRequest).text;
    assert!(why.starts_with("name is empty"), "{why}");
}
