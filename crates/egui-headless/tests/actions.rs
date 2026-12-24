//! Every action on the demo app, each checked by what the scene shows after it.

mod common;

use base64::Engine as _;
use common::{App, Client, Row, at, by_ref, find, has, table};
use egui_headless::protocol::{ErrorKind, SURFACE_ENV};
use serde_json::json;
use std::time::Duration;

/// Not a test: the entry point the other tests start as an app process.
#[test]
fn child() {
    common::run_child();
}

fn seeded(n: u64) -> (App, Client) {
    let app = App::start("demo");
    let mut c = app.client();
    c.command("seed", json!({ "n": n }));
    (app, c)
}

/// Types a task and adds it with Enter, reading nothing.
fn add_task(c: &mut Client, name: &str) {
    let field = c.ref_of("textinput", "New task");
    c.ok(json!({ "op": "type_text", "target": by_ref(&field), "text": name, "observe": "none" }));
    c.ok(json!({ "op": "press_key", "key": "Enter", "observe": "none" }));
}

/// A point on a window's title bar to drag it by.
fn grip(window: &Row) -> (f32, f32) {
    (window.x + 60.0, window.y + 10.0)
}

/// The Delete button on the row that shows `task`.
fn delete_on(rows: &[common::Row], task: &str) -> String {
    let label = find(rows, "label", task);
    let row = rows.iter().find(|r| {
        r.role == "button"
            && r.words == "Delete"
            && (r.y + r.h / 2.0 - label.y - label.h / 2.0).abs() < 6.0
    });
    row.unwrap_or_else(|| panic!("no Delete beside {task}"))
        .r#ref
        .clone()
}

#[test]
fn a_deleted_rows_ref_is_gone_while_other_refs_still_work() {
    let (_app, mut c) = seeded(5);
    let rows = c.table();
    let (bank, plants) = (
        delete_on(&rows, "Call the bank"),
        delete_on(&rows, "Water plants"),
    );
    let diff = c.click(&bank).text;
    assert!(
        diff.contains("Call the bank"),
        "the diff names the removed row: {diff}"
    );
    let gone = c.refused(
        json!({ "op": "click", "target": by_ref(&bank) }),
        ErrorKind::RefGone,
    );
    assert!(
        !gone.data.expect("data")["same_words"]
            .as_array()
            .expect("refs")
            .is_empty()
    );
    // A ref read before the first delete still names its own row.
    c.click(&plants);
    let rows = c.table();
    assert!(!has(&rows, "Water plants") && !has(&rows, "Call the bank"));
    assert!(has(&rows, "Buy milk") && has(&rows, "Renew passport") && has(&rows, "Book dentist"));
}

#[test]
fn typing_and_enter_add_a_task_and_the_toast_shows_up() {
    let (_app, mut c) = seeded(0);
    let field = c.ref_of("textinput", "New task");
    c.ok(json!({ "op": "type_text", "target": by_ref(&field), "text": "Pay rent", "observe": "none" }));
    c.ok(json!({ "op": "press_key", "key": "Enter", "observe": "none", "max_ms": 0 }));
    let found = c.ok(json!({ "op": "wait_for", "text": "Added: Pay rent", "max_ms": 2000 }));
    assert!(found.text.contains("Added: Pay rent"), "{}", found.text);
    assert!(has(&c.table(), "Pay rent"));
    c.refused(
        json!({ "op": "wait_for", "text": "zebra", "max_ms": 200 }),
        ErrorKind::Timeout,
    );
}

#[test]
fn a_click_on_a_disabled_button_is_refused_and_sends_nothing() {
    let (_app, mut c) = seeded(0);
    let add = c.ref_of("button", "Add");
    let refused = c.refused(
        json!({ "op": "click", "target": by_ref(&add) }),
        ErrorKind::BadRequest,
    );
    assert!(
        refused
            .text
            .contains(&format!("{add} button \"Add\" is disabled")),
        "{}",
        refused.text
    );
    let field = c.ref_of("textinput", "New task");
    c.ok(json!({ "op": "type_text", "target": by_ref(&field), "text": "Pay rent", "observe": "none" }));
    let add = c.ref_of("button", "Add");
    let diff = c.click(&add).text;
    assert!(diff.contains("1 open"), "{diff}");
}

#[test]
fn paste_reads_the_stand_in_clipboard_and_copy_fills_it() {
    let (_app, mut c) = seeded(0);
    let field = c.ref_of("textinput", "New task");
    c.ok(json!({ "op": "set_clipboard", "text": "Call Sam" }));
    c.click(&field);
    let diff = c
        .ok(json!({ "op": "press_key", "key": "V", "modifiers": { "command": true } }))
        .text;
    assert!(diff.contains("Call Sam"), "{diff}");
    c.ok(json!({ "op": "press_key", "key": "A", "modifiers": { "command": true } }));
    c.ok(json!({ "op": "press_key", "key": "C", "modifiers": { "command": true } }));
    let log = c.ok(json!({ "op": "log" }));
    assert!(log.text.contains("copy Call Sam"), "{}", log.text);
}

/// The demo on `surface` with "Call Sam" typed and selected.
fn selected_on(surface: &str) -> (App, Client) {
    let app = App::start_with("demo", &[(SURFACE_ENV, surface)]);
    let mut c = app.client();
    let field = c.ref_of("textinput", "New task");
    c.ok(json!({ "op": "type_text", "target": by_ref(&field), "text": "Call Sam" }));
    press(&mut c, "A", "command");
    (app, c)
}

fn press(c: &mut Client, key: &str, modifier: &str) {
    c.ok(json!({ "op": "press_key", "key": key, "modifiers": { modifier: true } }));
}

fn field_holds(c: &mut Client, words: &str) -> bool {
    let rows = c.table();
    let field = find(&rows, "textinput", "New task");
    format!("{field:?}").contains(words)
}

#[test]
fn the_older_clipboard_keys_work_on_a_windows_run() {
    let (_app, mut c) = selected_on("windows");
    press(&mut c, "Delete", "shift");
    assert!(!field_holds(&mut c, "Call Sam"));
    press(&mut c, "Insert", "shift");
    assert!(field_holds(&mut c, "Call Sam"));
    let log = c.ok(json!({ "op": "log" })).text;
    assert!(log.contains("copy Call Sam"), "{log}");
    c.ok(json!({ "op": "set_clipboard", "text": "from elsewhere" }));
    press(&mut c, "A", "command");
    press(&mut c, "Insert", "ctrl");
    assert!(field_holds(&mut c, "Call Sam"), "a copy leaves the words");
    press(&mut c, "Insert", "shift");
    assert!(field_holds(&mut c, "Call Sam"), "the copy is what pastes");
}

#[test]
fn the_older_clipboard_keys_stay_keys_off_windows() {
    for surface in ["mac", "phone"] {
        let (_app, mut c) = selected_on(surface);
        c.ok(json!({ "op": "set_clipboard", "text": "from elsewhere" }));
        press(&mut c, "Insert", "shift");
        assert!(field_holds(&mut c, "Call Sam"), "{surface}");
        press(&mut c, "Delete", "shift");
        let log = c.ok(json!({ "op": "log" })).text;
        assert!(!log.contains("copy Call Sam"), "{surface}: {log}");
    }
}

#[test]
fn a_dropped_file_reaches_the_drop_target() {
    let (app, mut c) = seeded(0);
    let file = app.dir().join("notes.csv");
    std::fs::write(&file, "a,b\n1,2\n").expect("write");
    let reply = c.ok(json!({ "op": "drop_files", "paths": [file], "observe": "scene" }));
    assert!(
        reply.text.contains("Dropped: notes.csv (8 bytes)"),
        "{}",
        reply.text
    );
    c.refused(
        json!({ "op": "drop_files", "paths": [app.dir().join("nope.csv")] }),
        ErrorKind::BadRequest,
    );
}

#[test]
fn a_scroll_moves_the_list() {
    let (_app, mut c) = seeded(20);
    let before = find(&c.table(), "label", "Buy milk").clone();
    c.ok(json!({ "op": "scroll", "target": at(before.x + 20.0, before.y + 5.0), "delta": [0.0, -200.0] }));
    let rows = c.table();
    let moved = rows
        .iter()
        .find(|r| r.role == "label" && r.words == "Buy milk")
        .is_none_or(|r| r.y < before.y - 50.0);
    assert!(moved, "Buy milk stayed at y {}", before.y);
}

#[test]
fn a_scrolled_out_row_refuses_a_click() {
    let (_app, mut c) = seeded(40);
    let found = c.ok(json!({ "op": "find", "text": "Delete" })).text;
    let hidden = found
        .lines()
        .flat_map(|l| l.split(" | "))
        .find(|cell| cell.contains("button \"Delete\"") && cell.contains("hidden"))
        .unwrap_or_else(|| panic!("no hidden Delete in: {found}"));
    let r = hidden.split(':').next().expect("ref").trim();
    let refused = c.refused(
        json!({ "op": "click", "target": by_ref(r) }),
        ErrorKind::BadRequest,
    );
    assert!(refused.text.contains("out of view"), "{}", refused.text);
}

#[test]
fn a_drag_reads_the_screen_at_each_stop_with_the_button_held() {
    let (_app, mut c) = seeded(0);
    let help = c.ref_of("button", "Help");
    c.click(&help);
    let window = find(&c.table(), "window", "Help").clone();
    let held = grip(&window);
    let reply = c
        .ok(json!({ "op": "drag", "from": at(held.0, held.1), "to": at(held.0 - 200.0, held.1), "frames_at": [0.5] }))
        .text;
    let (stop, end) = reply
        .split_once("at the end:")
        .unwrap_or_else(|| panic!("no end part in {reply}"));
    assert!(
        stop.starts_with(&format!(
            "at 50% of the drag, pointer at {:.0},{:.0}, button down:",
            held.0 - 100.0,
            held.1
        )),
        "{reply}"
    );
    assert!(stop.contains("moved by -100,0"), "{reply}");
    assert!(end.contains("moved by -100,0"), "{reply}");
}

#[test]
fn a_drag_moves_the_help_window() {
    let (_app, mut c) = seeded(0);
    let help = c.ref_of("button", "Help");
    c.click(&help);
    let window = find(&c.table(), "window", "Help").clone();
    let held = grip(&window);
    c.ok(json!({ "op": "drag", "from": at(held.0, held.1), "to": at(held.0 - 200.0, held.1 + 150.0) }));
    let moved = find(&c.table(), "window", "Help").clone();
    assert!(
        (moved.x - (window.x - 200.0)).abs() < 3.0 && (moved.y - (window.y + 150.0)).abs() < 3.0,
        "{window:?} -> {moved:?}"
    );
}

#[test]
fn a_resize_moves_the_footer() {
    let (_app, mut c) = seeded(0);
    let footer = find(&c.table(), "label", "v0.1").y;
    let reply = c.ok(json!({ "op": "resize", "width": 900.0, "height": 600.0 }));
    assert!(
        reply.text.contains("v0.1"),
        "the diff shows the footer moving: {}",
        reply.text
    );
    let scene = c.ok(json!({ "op": "scene", "format": "table" })).text;
    assert!(scene.contains("900x600"), "{scene}");
    assert!((find(&table(&scene), "label", "v0.1").y - (footer - 200.0)).abs() < 1.0);
    c.refused(
        json!({ "op": "resize", "width": 0.0, "height": 600.0 }),
        ErrorKind::BadRequest,
    );
}

#[test]
fn screenshots_save_to_a_path_and_come_back_as_base64() {
    let (app, mut c) = seeded(3);
    let path = app.dir().join("shot.png");
    c.ok(json!({ "op": "screenshot", "path": path }));
    let saved = image::open(&path).expect("a PNG").to_rgba8();
    assert_eq!(saved.dimensions(), (1280, 800));
    let help = c.ref_of("button", "Help");
    c.click(&help);
    let data = c.ok(json!({ "op": "screenshot" })).data.expect("data");
    let png = base64::engine::general_purpose::STANDARD
        .decode(data["png_base64"].as_str().expect("base64"))
        .expect("decode");
    let shown = image::load_from_memory(&png).expect("a PNG").to_rgba8();
    assert_eq!(shown.dimensions(), (1280, 800));
    assert_ne!(saved, shown, "the help window shows in the second picture");
    assert!(
        shown.pixels().all(|p| p[3] == 255),
        "the picture is opaque over the clear colour"
    );
    assert_eq!(data["settled"], true);
    assert!(data["after_scene"].as_u64().expect("a scene number") > 0);

    // A region crops to what it names, and a scale sizes it.
    let card = app.dir().join("cards/help.png");
    let reply = c
        .ok(json!({ "op": "screenshot", "path": card, "region": [8.0, 8.0, 300.0, 200.0], "scale": 0.5 }))
        .text;
    assert!(
        reply.starts_with("saved ") && reply.contains("(150x100 px)"),
        "{reply}"
    );
    let part = image::open(&card).expect("a PNG").to_rgba8();
    assert_eq!(part.dimensions(), (150, 100));
    c.refused(
        json!({ "op": "screenshot", "region": [2000.0, 0.0, 10.0, 10.0] }),
        ErrorKind::BadRequest,
    );
}

#[test]
fn commands_run_and_fail_clearly() {
    let (_app, mut c) = seeded(3);
    assert_eq!(c.command_result("clear", json!({}))["tasks"], 0);
    let unknown = c.refused(
        json!({ "op": "command", "name": "explode" }),
        ErrorKind::UnknownCommand,
    );
    assert!(
        unknown.text.contains("seed") && unknown.text.contains("clear"),
        "{}",
        unknown.text
    );
    let failed = c.refused(
        json!({ "op": "command", "name": "seed", "args": { "n": 99_999 } }),
        ErrorKind::CommandFailed,
    );
    assert!(failed.text.contains("at most 10000"), "{}", failed.text);
}

#[test]
fn a_diff_covers_an_action_that_asked_for_no_reply() {
    let (_app, mut c) = seeded(0);
    let help = c.ref_of("button", "Help");
    c.ok(json!({ "op": "click", "target": by_ref(&help), "observe": "none" }));
    let diff = c
        .ok(json!({ "op": "hover", "target": at(5.0, 5.0), "observe": "diff" }))
        .text;
    assert!(diff.contains("window \"Help\""), "{diff}");
}

/// The demo's list shows 220 points of rows.
const LIST_HEIGHT: f32 = 220.0;

#[test]
fn a_click_on_a_partly_clipped_row_lands_on_its_shown_part() {
    let (_app, mut c) = seeded(40);
    let deletes = |rows: &[common::Row]| -> Vec<common::Row> {
        let mut d: Vec<_> = rows
            .iter()
            .filter(|r| r.role == "button" && r.words == "Delete")
            .cloned()
            .collect();
        d.sort_by(|a, b| a.y.total_cmp(&b.y));
        d
    };
    let first = deletes(&c.table())[0].clone();
    let clip_bottom = first.y + LIST_HEIGHT;
    // Scroll so the first row past the clip moves up until two points of it show. Its middle
    // then lies past egui's 5 point reach around a pointer, so a click there misses.
    c.ok(json!({ "op": "scroll", "target": at(first.x, first.y + 5.0), "delta": [0.0, -4.0] }));
    let rows = c.table();
    let delete = deletes(&rows).pop().expect("a Delete");
    assert!(
        delete.y < clip_bottom && delete.y + delete.h / 2.0 > clip_bottom + 5.0,
        "the last shown Delete is cut above its middle: {delete:?}, clip at {clip_bottom}"
    );
    let diff = c.click(&delete.r#ref).text;
    assert!(
        diff.contains("39 open"),
        "the click deletes its row: {diff}"
    );
}

#[test]
fn a_covered_button_is_refused_and_a_half_covered_one_is_clicked_where_it_shows() {
    let (_app, mut c) = seeded(0);
    let help = c.ref_of("button", "Help");
    c.click(&help);
    let rows = c.table();
    let details = find(&rows, "button", "Details").clone();
    let window = find(&rows, "window", "Help").clone();
    let held = grip(&window);
    // Lay the window over the whole button, then over its right half alone.
    let over = (details.x - 20.0 - window.x, details.y - 40.0 - window.y);
    c.ok(json!({ "op": "drag", "from": at(held.0, held.1), "to": at(held.0 + over.0, held.1 + over.1) }));
    let refused = c.refused(
        json!({ "op": "click", "target": by_ref(&details.r#ref) }),
        ErrorKind::BadRequest,
    );
    assert!(
        refused.text.contains("covered by window \"Help\""),
        "{}",
        refused.text
    );
    let moved = find(&c.table(), "window", "Help").clone();
    let held = grip(&moved);
    let right = details.x + details.w / 2.0 - moved.x;
    c.ok(json!({ "op": "drag", "from": at(held.0, held.1), "to": at(held.0 + right, held.1) }));
    let details = c.ref_of("button", "Details");
    let diff = c.click(&details).text;
    assert!(diff.contains("Hide details"), "{diff}");
}

/// What the New task field holds after typing 60 letters, then `then` after `gap`.
fn typed_after(gap: Duration, then: &str) -> String {
    let (_app, mut c) = seeded(0);
    let field = c.ref_of("textinput", "New task");
    let first = "a".repeat(60);
    c.ok(json!({ "op": "type_text", "target": by_ref(&field), "text": first, "observe": "none" }));
    std::thread::sleep(gap);
    c.ok(json!({ "op": "type_text", "target": by_ref(&field), "text": then, "observe": "none" }));
    find(&c.table(), "textinput", "New task").value.clone()
}

#[test]
fn typing_twice_appends_however_soon_the_second_comes() {
    let expected = format!("{}ZZ", "a".repeat(60));
    assert_eq!(typed_after(Duration::from_millis(100), "ZZ"), expected);
    assert_eq!(typed_after(Duration::from_secs(1), "ZZ"), expected);
}

#[test]
fn seen_since_last_read_lists_a_toast_once_and_a_fade_never() {
    let (_app, mut c) = seeded(0);
    let details = c.ref_of("button", "Details");
    let scene = c
        .ok(json!({ "op": "click", "target": by_ref(&details), "observe": "scene" }))
        .text;
    assert!(!scene.contains("seen since last read"), "{scene}");
    let field = c.ref_of("textinput", "New task");
    c.ok(json!({ "op": "type_text", "target": by_ref(&field), "text": "Pay rent", "observe": "none" }));
    let diff = c
        .ok(json!({ "op": "press_key", "key": "Enter", "max_ms": 5000 }))
        .text;
    let seen = diff
        .lines()
        .find(|l| l.starts_with("seen since last read"))
        .unwrap_or_else(|| panic!("no seen line in {diff}"));
    assert_eq!(seen, "seen since last read: \"Added: Pay rent\"", "{diff}");
}

/// What the field at the edge of the rail's list holds after typing into it, `drop` points
/// down a list that shows about 100.
fn typed_at_the_edge(drop: f32) -> String {
    let app = App::start("edge");
    let mut c = app.client();
    c.command("drop", json!({ "points": drop }));
    let field = c.ref_of("textinput", "Filter by text");
    c.ok(json!({ "op": "type_text", "target": by_ref(&field), "text": "abc" }));
    find(&c.table(), "label", "filter").words.clone()
}

#[test]
fn typing_into_a_field_at_a_list_edge_lands() {
    for drop in [0.0, 90.0, 99.0] {
        assert_eq!(typed_at_the_edge(drop), "filter abc", "{drop} points down");
    }
}

#[test]
fn typing_into_a_field_that_takes_no_focus_is_refused() {
    let app = App::start("edge");
    let mut c = app.client();
    let field = c.ref_of("textinput", "Locked");
    let refused = c.refused(
        json!({ "op": "type_text", "target": by_ref(&field), "text": "abc" }),
        ErrorKind::BadRequest,
    );
    assert!(refused.text.contains("took no focus"), "{}", refused.text);
    assert!(refused.text.contains("read-only"), "{}", refused.text);
}

#[test]
fn a_region_read_moves_the_diff_start() {
    let (_app, mut c) = seeded(0);
    let (field, details) = (
        c.ref_of("textinput", "New task"),
        c.ref_of("button", "Details"),
    );
    c.ok(json!({ "op": "scene" }));
    c.ok(json!({ "op": "type_text", "target": by_ref(&field), "text": "Pay rent", "observe": "none" }));
    c.ok(json!({ "op": "press_key", "key": "Enter", "observe": "none", "max_ms": 0 }));
    let part = c.ok(json!({ "op": "scene", "region": [0.0, 0.0, 640.0, 40.0], "max_ms": 0 }));
    assert!(!part.text.contains("1 open"), "{}", part.text);
    let part = part.data.expect("data")["scene"].clone();
    std::thread::sleep(Duration::from_millis(1500));
    let diff = c.click(&details).text;
    assert!(diff.contains(&format!("since {part}")), "{diff}");
    assert!(
        !diff.contains("\"1 open\""),
        "the count changed before the region read: {diff}"
    );
    assert!(
        diff.contains("\"Added: Pay rent\""),
        "the toast that left after the read: {diff}"
    );
    let found = c.ok(json!({ "op": "find", "text": "open" }));
    let found = found.data.expect("data")["scene"].clone();
    let diff = c
        .ok(json!({ "op": "hover", "target": by_ref(&field) }))
        .text;
    assert!(diff.contains(&format!("since {found}")), "{diff}");
}

/// The one line of a reply that says what came of the act.
fn outcome(reply: &str) -> &str {
    let says = |l: &&str| l.contains("no changes") || l.contains(" was sent ");
    let mut lines = reply.lines().filter(says);
    let line = lines
        .next()
        .unwrap_or_else(|| panic!("no such line: {reply}"));
    assert_eq!(lines.next(), None, "{reply}");
    line
}

const BARE: (f32, f32) = (600.0, 470.0);

fn click_at(c: &mut Client, (x, y): (f32, f32)) -> String {
    c.ok(json!({ "op": "click", "target": at(x, y) })).text
}

#[test]
fn a_click_that_changes_nothing_says_where_it_went() {
    let (_app, mut c) = seeded(0);
    assert_eq!(
        outcome(&click_at(&mut c, BARE)),
        "no changes: the click was sent at 600,470, and no control took it; it changed no row or state"
    );
    let help = c.ref_of("button", "Help");
    let opened = c.click(&help).text;
    assert!(!opened.contains("was sent"), "{opened}");
    let named = format!("{help} button \"Help\"");
    assert_eq!(
        outcome(&c.click(&help).text),
        format!("no changes: the click was sent to {named}; it changed no row or state")
    );
    // egui hands a click just outside a button to it, so the reply names it all the same.
    let near = find(&c.table(), "button", "Help").clone();
    let near = (near.x + near.w / 2.0, near.y - 3.0);
    let said = click_at(&mut c, near);
    assert!(
        outcome(&said).contains(&format!(", and {named} took it")),
        "{said}"
    );
}

#[test]
fn a_dead_act_after_live_ones_does_not_claim_their_changes() {
    let (_app, mut c) = seeded(0);
    let urgent = c.ref_of("checkbox", "Urgent");
    let quietly = |r: &str| json!({ "op": "click", "target": by_ref(r), "observe": "none" });
    c.ok(quietly(&urgent));
    let reply = click_at(&mut c, BARE);
    assert!(reply.contains("Urgent"), "{reply}");
    assert!(
        outcome(&reply).starts_with("the click was sent at 600,470"),
        "{reply}"
    );
    // Turned back, the screen reads as it did; the click still worked.
    c.ok(quietly(&urgent));
    c.ok(json!({ "op": "scene" }));
    c.ok(quietly(&urgent));
    assert_eq!(
        outcome(&c.click(&urgent).text),
        "no changes since your last read, though the screen changed in between"
    );
}

#[test]
fn an_act_whose_work_shows_on_no_row_is_not_called_dead() {
    let app = App::start("probe");
    let mut c = app.client();
    for (button, said) in [
        ("Copy", "copied \"probe text\""),
        ("Link", "link \"https://example.com/docs\""),
        (
            "Title",
            "no changes on screen, but the app sent a window or clipboard command; app_log lists it",
        ),
    ] {
        let r = c.ref_of("button", button);
        for _ in 0..2 {
            let reply = c.click(&r).text;
            assert!(reply.lines().any(|l| l == said), "{button}: {reply}");
            assert!(!reply.contains("was sent"), "{button}: {reply}");
        }
    }
}

#[test]
fn a_dead_click_is_called_dead_in_an_app_that_sends_its_title_every_frame() {
    let app = App::start("probe");
    let mut c = app.client();
    c.command("keep_title", json!({}));
    let reply = c.ok(json!({ "op": "click", "target": at(700.0, 700.0) }));
    assert!(reply.text.contains("the click was sent"), "{}", reply.text);
}

#[test]
fn text_sent_to_a_point_with_no_field_says_so() {
    let app = App::start("edge");
    let mut c = app.client();
    c.table();
    let typed = json!({ "op": "type_text", "target": at(BARE.0, BARE.1), "text": "abc" });
    assert_eq!(
        outcome(&c.ok(typed).text),
        "no changes: the text was sent at 600,470, and no field has focus; it changed no row or state"
    );
}

/// The ref of the `nth` control that reads `words`, from a run that is over.
fn ref_of_a_past_run(app: &str, words: &str, nth: usize) -> String {
    let app = App::start(app);
    let rows = app.client().table();
    let mut same = rows
        .iter()
        .filter(|r| r.role != "label" && r.words == words);
    same.nth(nth).expect("a control").r#ref.clone()
}

#[test]
fn a_ref_from_the_last_run_acts_and_is_named() {
    let old = ref_of_a_past_run("demo", "New task", 0);
    let app = App::start("demo");
    let mut c = app.client();
    let first = c.click(&old).text;
    let note =
        format!("note: this run had not shown {old} yet; here it is textinput \"New task\" y");
    assert!(first.starts_with(&note), "{first}");
    let second = c.click(&old).text;
    assert!(!second.contains("note:"), "{second}");
}

#[test]
fn a_silent_step_does_not_count_as_showing_a_ref() {
    let old = ref_of_a_past_run("demo", "New task", 0);
    let app = App::start("demo");
    let mut c = app.client();
    c.ok(json!({ "op": "press_key", "key": "F5", "observe": "none" }));
    c.ok(json!({ "op": "find", "text": "zebra" }));
    let first = c.click(&old).text;
    assert!(first.starts_with("note: this run had not shown"), "{first}");
}

#[test]
fn a_twins_ref_from_the_last_run_is_refused_and_clicks_nothing() {
    let old = ref_of_a_past_run("edge", "Twin", 1);
    let app = App::start("edge");
    let mut c = app.client();
    let click = json!({ "op": "click", "target": by_ref(&old) });
    for _ in 0..2 {
        let refused = c.refused(click.clone(), ErrorKind::BadRequest).text;
        let why = format!(
            "{old} is button \"Twin\" here, one of several alike that only their order tells apart, and this run had not shown it"
        );
        assert!(refused.contains(&why), "{refused}");
    }
    assert!(has(&c.table(), "twins clicked: 0"));
    c.ok(click);
    assert!(has(&c.table(), "twins clicked: 1"));
}

#[test]
fn a_ref_of_no_run_is_refused_as_before() {
    let app = App::start("demo");
    let mut c = app.client();
    let click = json!({ "op": "click", "target": by_ref("wzzzzzz") });
    let refused = c.refused(click, ErrorKind::BadRequest).text;
    assert!(
        refused.contains("no recent scene has shown ref wzzzzzz"),
        "{refused}"
    );
}

#[test]
fn an_old_ref_to_a_disabled_button_gets_the_disabled_refusal() {
    let old = ref_of_a_past_run("demo", "Add", 0);
    let app = App::start("demo");
    let mut c = app.client();
    let click = json!({ "op": "click", "target": by_ref(&old) });
    let refused = c.refused(click, ErrorKind::BadRequest).text;
    let why = format!("{old} button \"Add\" is disabled");
    assert!(refused.contains(&why), "{refused}");
}

#[test]
fn changes_reads_what_moved_since_the_last_read_once() {
    let (_app, mut c) = seeded(0);
    add_task(&mut c, "Pay rent");
    let changes = json!({ "op": "changes" });
    let first = c.ok(changes.clone()).text;
    assert!(first.contains("1 open"), "{first}");
    let second = c.ok(changes).text;
    assert!(!second.contains("1 open"), "{second}");
}

#[test]
fn a_quiet_wait_or_resize_leaves_earlier_changes_for_the_next_diff() {
    let (_app, mut c) = seeded(0);
    add_task(&mut c, "Pay rent");
    let waited = c.ok(json!({ "op": "wait_for", "text": "Pay rent", "observe": "none" }));
    assert!(waited.text.starts_with("ok · scene"), "{}", waited.text);
    let resize = json!({ "op": "resize", "width": 700, "height": 500, "observe": "none" });
    let resized = c.ok(resize);
    assert!(resized.text.starts_with("ok · scene"), "{}", resized.text);
    let diff = c.ok(json!({ "op": "changes" })).text;
    assert!(diff.contains("1 open"), "{diff}");
}

#[test]
fn a_slow_slide_is_not_called_dead() {
    let app = App::start("edge");
    let mut c = app.client();
    let slide = c.ref_of("button", "Slide");
    let reply = c.click(&slide).text;
    assert!(reply.contains("moved by 8,0"), "{reply}");
    assert!(!reply.contains("was sent"), "{reply}");
}

#[test]
fn an_act_that_raises_a_flag_alone_is_not_called_dead() {
    let app = App::start("edge");
    let mut c = app.client();
    let pale = c.ref_of("button", "Pale");
    let reply = c.click(&pale).text;
    assert!(reply.contains("new error LOW_CONTRAST"), "{reply}");
    assert!(!reply.contains("was sent"), "{reply}");
}
