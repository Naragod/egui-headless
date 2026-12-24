//! Acts by name, and waits for words to go.

mod common;

use common::{App, Client, by_ref, with};
use egui_headless::protocol::{ErrorKind, SURFACE_ENV};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// Not a test: the entry point the other tests start as an app process.
#[test]
fn child() {
    common::run_child();
}

fn start(surface: &str) -> (App, Client) {
    let app = App::start_with("names", &[(SURFACE_ENV, surface)]);
    let c = app.client();
    (app, c)
}

fn mac() -> (App, Client) {
    start("mac")
}

fn named(name: &str) -> Value {
    json!({ "named": { "name": name } })
}

fn click(name: &str) -> Value {
    json!({ "op": "click", "target": named(name) })
}

fn typed(name: &str, text: &str) -> Value {
    json!({ "op": "type_text", "target": named(name), "text": text })
}

fn gone(text: &str) -> Value {
    json!({ "op": "wait_gone", "text": text, "max_ms": 1000 })
}

fn refused(c: &mut Client, request: Value) -> String {
    c.refused(request, ErrorKind::BadRequest).text
}

fn timed_out(c: &mut Client, request: Value) -> String {
    c.refused(request, ErrorKind::Timeout).text
}

/// What the last press of a named button noted.
fn last(c: &mut Client) -> String {
    let rows = c.table();
    let last = common::find(&rows, "label", "last ");
    last.words.trim_start_matches("last ").to_owned()
}

/// The first ref in a reply's text.
fn first_ref(text: &str) -> String {
    let is_ref = |w: &&str| w.len() == 7 && w.starts_with('w');
    let mut words = text.split_whitespace();
    words.find(is_ref).expect("a ref").to_owned()
}

#[test]
fn a_name_finds_its_control_and_the_reply_opens_with_it() {
    let (_app, mut c) = mac();
    let hover = json!({ "op": "hover", "target": named("Tipped") });
    assert!(c.ok(hover).text.contains("A tip"));
    let reply = c.ok(click("  TIPPED ")).text;
    let head = reply.lines().next().expect("a line");
    assert!(head.starts_with("name \"  TIPPED \" is w"), "{reply}");
    assert!(head.contains(" button \"Tipped\" y"), "{reply}");
    assert!(!reply.contains("had not shown"), "{reply}");
    assert_eq!(last(&mut c), "Tipped");
}

#[test]
fn each_finger_act_goes_by_name_on_a_phone() {
    let (_app, mut c) = start("phone");
    c.ok(json!({ "op": "tap", "target": named("Tipped") }));
    assert_eq!(last(&mut c), "Tipped");
    let held = c
        .ok(json!({ "op": "hold", "target": named("Tipped") }))
        .text;
    assert!(held.starts_with("name \"Tipped\" is w"), "{held}");
    assert!(held.contains("while held 1000 ms at "), "{held}");
    c.ok(typed("Add a note", "Milk"));
    assert_eq!(
        common::find(&c.table(), "textinput", "Add a note").value,
        "Milk"
    );
    let mouse = refused(&mut c, click("Nothing here"));
    assert!(mouse.contains("Use ui_tap."), "{mouse}");
}

#[test]
fn a_quiet_act_by_name_says_which_control_it_used() {
    let (_app, mut c) = mac();
    let reply = c
        .ok(with(click("Tipped"), json!({ "observe": "none" })))
        .text;
    let (said, status) = reply.split_once('\n').expect("two lines");
    assert!(said.starts_with("name \"Tipped\" is w"), "{reply}");
    assert!(status.starts_with("ok · scene"), "{reply}");
}

#[test]
fn a_name_never_goes_to_a_longer_word_or_number() {
    let (_app, mut c) = mac();
    let why = refused(&mut c, click("Delete 1"));
    assert!(
        why.contains("no control is named \"Delete 1\". Closest: w"),
        "{why}"
    );
    assert!(why.contains("button \"Delete 10\""), "{why}");
    // A row it stands on may be one the list has not laid out.
    assert!(
        why.contains("nothing laid out; scroll it to be sure"),
        "{why}"
    );
    assert_eq!(last(&mut c), "");
}

#[test]
fn twins_are_refused_and_a_ref_from_the_refusal_acts() {
    let (_app, mut c) = mac();
    c.command("twins", json!({ "n": 7 }));
    let why = refused(&mut c, click("Twin"));
    assert!(
        why.contains("7 controls fit the name \"Twin\", so none was used"),
        "{why}"
    );
    assert_eq!(why.matches("button \"Twin\" y").count(), 5, "{why}");
    assert!(why.contains(" · and 2 more. Give the ref of one"), "{why}");
    assert!(!why.contains("or add role"), "{why}");
    assert_eq!(last(&mut c), "");
    let reply = c.click(&first_ref(&why)).text;
    assert!(!reply.contains("note:"), "{reply}");
    assert_eq!(last(&mut c), "Twin");
}

#[test]
fn a_lone_match_acts_though_its_ref_goes_by_order() {
    let (_app, mut c) = mac();
    c.ok(json!({ "op": "command", "name": "twins", "args": { "n": 1 }, "observe": "none" }));
    c.ok(click("Twin"));
    assert_eq!(last(&mut c), "Twin");
    // The box beside "Nickname" has no words, so its ref goes by order alone.
    let why = refused(&mut c, typed("Nickname", "Sam"));
    assert!(
        why.contains("no field is named \"Nickname\". Closest: w"),
        "{why}"
    );
    let bare = first_ref(&why);
    c.ok(json!({ "op": "type_text", "target": by_ref(&bare), "text": "Sam" }));
    assert!(
        c.table()
            .iter()
            .any(|r| r.r#ref == bare && r.value == "Sam")
    );
}

#[test]
fn a_role_settles_what_the_words_leave_open() {
    let (_app, mut c) = mac();
    let why = refused(&mut c, click("Reports"));
    assert!(why.contains("2 controls fit"), "{why}");
    assert!(
        why.contains("or add role \"button\" or role \"checkbox\""),
        "{why}"
    );
    let target = json!({ "named": { "name": "Reports", "role": "button" } });
    c.ok(json!({ "op": "click", "target": target }));
    assert_eq!(last(&mut c), "Reports");
    let window = json!({ "named": { "name": "Reports", "role": "window" } });
    let why = refused(&mut c, json!({ "op": "click", "target": window }));
    assert!(
        why.contains("no window is named \"Reports\". Closest: w"),
        "{why}"
    );
}

#[test]
fn a_control_that_takes_no_act_refuses_a_name_as_it_does_a_ref() {
    let (_app, mut c) = mac();
    let why = refused(&mut c, click("Far down"));
    assert!(why.contains("is out of view; scroll"), "{why}");
    assert!(why.contains("\nname \"Far down\" is w"), "{why}");
    let why = refused(&mut c, click("Locked"));
    assert!(why.contains("button \"Locked\" is disabled"), "{why}");
    c.command("dialog", json!({}));
    let why = refused(&mut c, click("Tipped"));
    assert!(why.contains("is covered by"), "{why}");
    c.ok(click("Close it"));
    c.ok(click("Tipped"));
}

#[test]
fn a_name_still_on_its_way_beats_a_longer_one_that_is_there() {
    let (_app, mut c) = mac();
    // The words are part of one name alone, so that one is meant.
    c.ok(click("as draft"));
    assert_eq!(last(&mut c), "Send as draft");
    let quick = json!({ "observe": "none", "max_ms": 20 });
    c.ok(with(click("Bring late"), quick));
    c.ok(click("Send"));
    assert_eq!(last(&mut c), "Send");
}

#[test]
fn typed_text_goes_to_a_field_by_its_hint_or_a_number_by_its_words() {
    let (_app, mut c) = mac();
    c.ok(typed("add a note", "Milk"));
    assert_eq!(
        common::find(&c.table(), "textinput", "Add a note").value,
        "Milk"
    );
    c.ok(typed("Amount", "7"));
    c.ok(click("Tipped"));
    let amount = c.ok(json!({ "op": "find", "text": "Amount" })).text;
    assert!(amount.contains('7'), "{amount}");
    let why = refused(&mut c, typed("Tipped", "Milk"));
    assert!(
        why.contains("no field is named \"Tipped\". Closest: w"),
        "{why}"
    );
    // The words typed in are no name, and the refusal says who holds them.
    let why = refused(&mut c, click("Milk"));
    assert!(why.contains("textinput \"Add a note\""), "{why}");
}

#[test]
fn a_name_goes_to_five_acts_alone_and_has_words() {
    let (_app, mut c) = mac();
    let to = named("Tipped");
    for request in [
        json!({ "op": "scroll", "target": to, "delta": [0.0, -9.0] }),
        json!({ "op": "drag", "from": to, "to": { "point": [9.0, 9.0] } }),
        json!({ "op": "drag", "from": { "point": [9.0, 9.0] }, "to": to }),
        json!({ "op": "swipe", "from": to, "delta": [0.0, -90.0] }),
        json!({ "op": "swipe", "from": { "point": [9.0, 9.0] }, "to": to }),
        json!({ "op": "pinch", "target": to, "scale": 2.0 }),
        json!({ "op": "hover_many", "targets": [to] }),
    ] {
        let why = refused(&mut c, request);
        assert!(why.contains("typed text goes to a name"), "{why}");
    }
    assert!(refused(&mut c, click(" ")).contains("name is empty"));
    assert!(refused(&mut c, gone(" ")).contains("text is empty"));
}

#[test]
fn a_row_that_goes_late_is_waited_for() {
    let (_app, mut c) = mac();
    let still = timed_out(&mut c, with(gone("Buy milk"), json!({ "max_ms": 100 })));
    assert!(still.contains("label \"Buy milk\" y"), "{still}");
    assert!(
        still.contains("still holds \"Buy milk\" after 100 ms"),
        "{still}"
    );
    let clicked = c.ok(click("Drop row")).text;
    assert!(
        clicked.contains("settled") && !clicked.contains("- w"),
        "{clicked}"
    );
    let reply = c.ok(with(gone("Buy milk"), json!({ "max_ms": 3000 }))).text;
    assert!(reply.contains("no widget holds \"Buy milk\""), "{reply}");
    assert!(!reply.contains("spelling"), "{reply}");
}

#[test]
fn a_row_scrolled_out_of_view_is_not_gone() {
    let (_app, mut c) = mac();
    let still = timed_out(&mut c, with(gone("Far down"), json!({ "max_ms": 100 })));
    assert!(still.contains("(hidden)"), "{still}");
}

#[test]
fn words_left_in_a_field_are_not_gone_unless_a_role_leaves_it_out() {
    let (_app, mut c) = mac();
    c.ok(typed("Add a note", "Eggs"));
    let still = timed_out(&mut c, with(gone("Eggs"), json!({ "max_ms": 100 })));
    assert!(still.contains("textinput \"Add a note\""), "{still}");
    let reply = c.ok(with(gone("Eggs"), json!({ "role": "label" }))).text;
    assert!(reply.contains("no label holds \"Eggs\""), "{reply}");
}

#[test]
fn a_wait_for_words_to_go_says_what_it_could_not_see() {
    let (_app, mut c) = mac();
    let quiet = json!({ "observe": "none" });
    let reply = c.ok(with(gone("Item 9"), quiet)).text;
    assert!(
        reply.contains("with nothing laid out; scroll it to be sure\n"),
        "{reply}"
    );
    assert!(
        reply.contains("held \"Item 9\"; check the spelling\n"),
        "{reply}"
    );
    assert!(reply.ends_with("· settled · gone"), "{reply}");
}

#[test]
fn words_that_came_and_went_between_reads_are_not_called_misspelt() {
    let (_app, mut c) = mac();
    c.table();
    let toast = c.ok(with(click("Toast"), json!({ "max_ms": 3000 }))).text;
    assert!(toast.contains("\"Saved it\""), "{toast}");
    let reply = c.ok(gone("Saved it")).text;
    assert!(!reply.contains("spelling"), "{reply}");
}

#[test]
fn a_screen_that_never_settles_still_gets_an_answer() {
    let (_app, mut c) = mac();
    c.command("spin", json!({}));
    let began = Instant::now();
    let reply = c.ok(with(
        gone("zebra"),
        json!({ "max_ms": 400, "observe": "none" }),
    ));
    let took = began.elapsed();
    assert!(reply.text.contains("moving"), "{}", reply.text);
    let expected = Duration::from_millis(400)..Duration::from_secs(3);
    assert!(expected.contains(&took), "{took:?}");
}

#[test]
fn a_wait_keeps_numbers_whole_and_names_what_came_closest() {
    let (_app, mut c) = mac();
    let wait = |text: &str| json!({ "op": "wait_for", "text": text, "max_ms": 100 });
    let why = timed_out(&mut c, wait("2 open"));
    assert!(why.contains("; closest: w"), "{why}");
    assert!(why.contains("label \"12 open\""), "{why}");
    assert!(c.ok(wait("12 open")).text.contains("label \"12 open\""));
    let reply = c.ok(gone("2 open")).text;
    assert!(reply.contains("no widget holds \"2 open\""), "{reply}");
    assert!(reply.contains("label \"12 open\""), "{reply}");
    assert!(
        reply.contains("has \"2 open\" inside a longer number"),
        "{reply}"
    );
    assert!(!reply.contains("spelling"), "{reply}");
    let found = c
        .ok(with(wait("12 open"), json!({ "observe": "none" })))
        .text;
    let (_, proof) = found.split_once(" · settled · found w").expect("proof");
    assert!(proof.contains(" label \"12 open\" y"), "{found}");
}

#[test]
fn a_toast_that_shows_for_a_second_is_still_caught() {
    let (_app, mut c) = mac();
    c.ok(with(
        click("Toast"),
        json!({ "observe": "none", "max_ms": 20 }),
    ));
    let reply = c.ok(json!({ "op": "wait_for", "text": "Saved it", "max_ms": 500 }));
    assert!(reply.text.contains("moving"), "{}", reply.text);
    let reply = c.ok(with(gone("Saved it"), json!({ "max_ms": 3000 }))).text;
    assert!(!reply.contains("spelling"), "{reply}");
}

#[test]
fn words_that_are_never_drawn_do_not_end_a_wait() {
    let (_app, mut c) = mac();
    let wait = json!({ "op": "wait_for", "text": "Unseen", "max_ms": 100 });
    let why = timed_out(&mut c, wait);
    assert!(why.contains("; closest: w"), "{why}");
    assert!(why.contains("button \"Unseen\""), "{why}");
}
