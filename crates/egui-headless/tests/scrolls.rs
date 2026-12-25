//! What a scroll or a swipe says it moved.

mod common;

use common::{App, Client, at, with};
use egui_headless::protocol::{SIZE_ENV, SURFACE_ENV};
use serde_json::{Value, json};

/// Not a test: the entry point the other tests start as an app process.
#[test]
fn child() {
    common::run_child();
}

fn page(name: &str) -> (App, Client) {
    page_on("mac", name)
}

fn page_on(surface: &str, name: &str) -> (App, Client) {
    let envs = [(SURFACE_ENV, surface), (SIZE_ENV, "640x480")];
    let app = App::start_with("scrolls", &envs);
    let mut c = app.client();
    c.command("page", json!({ "name": name }));
    (app, c)
}

fn wheel(to: Value, delta: [f32; 2]) -> Value {
    json!({ "op": "scroll", "target": to, "delta": delta, "observe": "none", "max_ms": 20_000 })
}

/// The line on a wheel turn's status, by `dy` over the first rows.
fn down(c: &mut Client, dy: f32) -> String {
    turned(c, at(50.0, 60.0), [0.0, dy])
}

fn turned(c: &mut Client, to: Value, delta: [f32; 2]) -> String {
    line(&c.ok(wheel(to, delta)).text)
}

/// What a status says after `settled`.
fn line(status: &str) -> String {
    let last = status.lines().last().expect("a status");
    let said = last.split_once(" · settled · ");
    said.unwrap_or_else(|| panic!("no line in {status}"))
        .1
        .to_owned()
}

/// How far the page's lists are scrolled and can be, as egui told the page, in
/// whole points.
fn told(c: &mut Client) -> Vec<([f64; 2], [f64; 2])> {
    let told = c.command_result("told", json!({}));
    let pair = |v: &Value| [0, 1].map(|i| v[i].as_f64().expect("a number").round());
    let lists = told.as_array().expect("lists").iter();
    lists.map(|l| (pair(&l["by"]), pair(&l["most"]))).collect()
}

#[test]
fn a_list_says_how_far_it_moved_and_how_far_it_can_go() {
    for name in ["plain", "no_bar", "wide"] {
        let (_app, mut c) = page(name);
        let first = down(&mut c, -100.0);
        let (by, most) = told(&mut c)[0];
        assert_eq!(by[1], 100.0, "{name}");
        let to_go = most[1] - 100.0;
        assert!(to_go > 1000.0, "{name}: {to_go}");
        assert!(
            first.starts_with("the list at y0-480 @0-"),
            "{name}: {first}"
        );
        let want = format!(" moved 100 pt down, {to_go:.0} pt to go");
        assert!(first.ends_with(&want), "{name}: {first}");
        let last = down(&mut c, -9000.0);
        assert!(
            last.ends_with(&format!(" moved {to_go:.0} pt down, to its end")),
            "{name}: {last}"
        );
        let back = down(&mut c, 50.0);
        let want = format!(" moved 50 pt up, {:.0} pt to go", most[1] - 50.0);
        assert!(back.ends_with(&want), "{name}: {back}");
        let top = down(&mut c, 9000.0);
        assert!(top.ends_with(" pt up, to its start"), "{name}: {top}");
    }
}

#[test]
fn a_turn_beside_a_list_or_past_its_end_moves_none_and_says_where_lists_are() {
    let (_app, mut c) = page("plain");
    let beside = turned(&mut c, at(400.0, 300.0), [0.0, -100.0]);
    let (_, most) = told(&mut c)[0];
    let want = format!("room for 0 pt up and {:.0} down", most[1]);
    assert_eq!(
        beside,
        format!("no list moved; here: the list at y0-480 @0-100, {want}")
    );
    down(&mut c, -9000.0);
    let past = down(&mut c, -100.0);
    assert!(
        past.ends_with(&format!("room for {:.0} pt up and 0 down", most[1])),
        "{past}"
    );
}

#[test]
fn a_page_with_no_room_to_scroll_says_so() {
    for name in ["short", "hair"] {
        let (_app, mut c) = page(name);
        let said = down(&mut c, -100.0);
        assert_eq!(said, "no list moved; none in view can scroll", "{name}");
    }
}

#[test]
fn an_inner_list_that_takes_part_of_a_turn_is_named_too() {
    let (_app, mut c) = page("nested");
    down(&mut c, -500.0);
    // The inner list now shows from y100 to y200.
    let inner = turned(&mut c, at(50.0, 150.0), [0.0, -100.0]);
    assert_eq!(
        inner,
        "the list at y100-200 @0-100 moved 100 pt down, 200 pt to go"
    );
    let both = turned(&mut c, at(50.0, 150.0), [0.0, -260.0]);
    let lists = told(&mut c);
    let outer = lists
        .iter()
        .find(|(_, most)| most[1] != 300.0)
        .expect("the outer list");
    let parts: Vec<&str> = both.split("; ").collect();
    assert_eq!(parts.len(), 2, "{both}");
    assert!(parts[0].starts_with("the list at y0-480 @0-"), "{both}");
    let moved = format!(
        " moved {:.0} pt down, {:.0} pt to go",
        outer.0[1] - 500.0,
        outer.1[1] - outer.0[1]
    );
    assert!(parts[0].ends_with(&moved), "{both} against {lists:?}");
    assert!(
        parts[1].ends_with(" moved 200 pt down, to its end"),
        "{both}"
    );
}

#[test]
fn a_list_out_of_view_is_not_offered() {
    let (_app, mut c) = page("nested");
    let listed = |c: &mut Client| {
        let said = turned(c, at(400.0, 5.0), [0.0, -100.0]);
        said.matches("the list at").count()
    };
    assert_eq!(listed(&mut c), 1, "the inner list starts at y600");
    c.ok(wheel(at(50.0, 60.0), [0.0, -9000.0]));
    assert_eq!(listed(&mut c), 2);
}

#[test]
fn a_list_hidden_by_the_one_around_it_is_not_offered() {
    let (_app, mut c) = page("boxed");
    let said = turned(&mut c, at(400.0, 5.0), [0.0, -100.0]);
    assert_eq!(said.matches("the list at").count(), 1, "{said}");
    assert!(said.contains("the list at y0-200 "), "{said}");
}

#[test]
fn two_lists_that_start_at_one_place_keep_their_own_boxes() {
    let (_app, mut c) = page("one_start");
    let inner = down(&mut c, -100.0);
    assert!(
        inner.starts_with("the list at y0-100 @0-100 moved 100"),
        "{inner}"
    );
    let outer = turned(&mut c, at(50.0, 300.0), [0.0, -50.0]);
    assert!(
        outer.starts_with("the list at y0-480 @0-100 moved 50"),
        "{outer}"
    );
}

#[test]
fn a_list_wider_than_its_rows_is_named_where_the_wheel_turns_it() {
    let (_app, mut c) = page("right");
    for x in [30.0, 600.0] {
        let said = turned(&mut c, at(x, 60.0), [0.0, -100.0]);
        assert!(
            said.starts_with("the list at y0-480 @0-640 moved 100"),
            "{said}"
        );
    }
}

#[test]
fn two_panes_are_told_apart() {
    let (_app, mut c) = page("panes");
    let left = down(&mut c, -100.0);
    let right = turned(&mut c, at(350.0, 60.0), [0.0, -100.0]);
    assert!(
        left.starts_with("the list at y0-480 @0-320 moved 100"),
        "{left}"
    );
    assert!(
        right.starts_with("the list at y0-480 @320-640 moved 100"),
        "{right}"
    );
    turned(&mut c, at(350.0, 60.0), [0.0, -9000.0]);
    let none = turned(&mut c, at(350.0, 60.0), [0.0, -100.0]);
    assert!(none.contains("@0-320, room for 100 pt up"), "{none}");
    let ended = "; the list at y0-480 @320-640, room for 720 pt up and 0 down";
    assert!(none.contains(ended), "{none}");
}

#[test]
fn a_sideways_list_says_left_and_right() {
    let (_app, mut c) = page("sideways");
    let to = at(50.0, 10.0);
    let right = turned(&mut c, to.clone(), [-100.0, 0.0]);
    let (_, most) = told(&mut c)[0];
    let want = format!(" moved 100 pt right, {:.0} pt to go", most[0] - 100.0);
    assert!(right.ends_with(&want), "{right}");
    let left = turned(&mut c, to.clone(), [900.0, 0.0]);
    assert!(left.ends_with(" moved 100 pt left, to its start"), "{left}");
    let none = turned(&mut c, to, [100.0, 0.0]);
    assert!(
        none.ends_with(&format!("room for 0 pt left and {:.0} right", most[0])),
        "{none}"
    );
}

#[test]
fn a_list_that_scrolls_both_ways_says_both() {
    let (_app, mut c) = page("both");
    let none = turned(&mut c, at(50.0, 60.0), [0.0, 100.0]);
    assert!(none.contains(" down, 0 pt left and "), "{none}");
    let moved = turned(&mut c, at(50.0, 60.0), [-60.0, -100.0]);
    assert!(moved.contains(" moved 100 pt down, "), "{moved}");
    assert!(moved.contains(", and 60 pt right, "), "{moved}");
}

#[test]
fn a_list_the_window_cuts_says_what_no_scroll_shows() {
    let (_app, mut c) = page("cut");
    let none = turned(&mut c, at(400.0, 60.0), [0.0, -100.0]);
    assert!(
        none.starts_with("no list moved; here: the list at y0-480 @0-"),
        "{none}"
    );
    let some = down(&mut c, -100.0);
    assert!(some.ends_with(" pt to go"), "{some}");
    let end = down(&mut c, -9000.0);
    assert!(
        end.ends_with(", to its end, though its last 120 pt lie past the window"),
        "{end}"
    );
}

#[test]
fn a_list_under_another_or_over_a_page_is_not_taken_for_a_part_of_it() {
    let (_app, mut c) = page("stacked");
    let beside = turned(&mut c, at(600.0, 5.0), [0.0, -100.0]);
    assert_eq!(beside.matches("the list at").count(), 2, "{beside}");
    let end = turned(&mut c, at(50.0, 400.0), [0.0, -9000.0]);
    assert!(end.starts_with("the list at y20"), "{end}");
    let past = end.split_once("its last ").expect("rows past the window").1;
    assert!(past.ends_with(" pt lie past the window"), "{end}");
    let (_app, mut c) = page("window");
    let end = turned(&mut c, at(250.0, 200.0), [0.0, -9000.0]);
    assert!(end.starts_with("the list at y100-480 @200-300 "), "{end}");
    assert!(
        end.ends_with(", to its end, though its last 120 pt lie past the window"),
        "{end}"
    );
}

#[test]
fn a_list_that_ends_past_the_window_in_one_that_scrolls_loses_no_rows() {
    let (_app, mut c) = page("nested");
    down(&mut c, -150.0);
    // The inner list now runs from y450 to y550.
    let end = turned(&mut c, at(50.0, 465.0), [0.0, -300.0]);
    assert_eq!(
        end,
        "the list at y450-480 @0-100 moved 300 pt down, to its end"
    );
}

#[test]
fn a_list_the_wheel_cannot_turn_is_not_offered() {
    for name in ["modal", "disabled"] {
        let (_app, mut c) = page(name);
        let said = down(&mut c, -100.0);
        assert_eq!(said, "no list moved; none in view can scroll", "{name}");
    }
}

#[test]
fn a_list_pushed_out_of_view_says_so() {
    let (_app, mut c) = page("one_start");
    let reply = c.ok(wheel(at(50.0, 60.0), [0.0, -1300.0]));
    let said = line(&reply.text);
    let gone = "a list now out of view moved 800 pt down, to its end";
    assert!(said.split("; ").any(|part| part == gone), "{said}");
    let data = reply.data.expect("data");
    let lists = data["lists"].as_array().expect("lists");
    let out = lists.iter().find(|l| l["moved"] == json!([0.0, 800.0]));
    assert!(out.expect("the inner list")["rect"].is_null(), "{data}");
}

#[test]
fn a_chart_that_takes_the_wheel_moves_no_list() {
    let (_app, mut c) = page("chart");
    let said = down(&mut c, -100.0);
    assert!(
        said.starts_with("no list moved; here: the list at y0-480"),
        "{said}"
    );
}

#[test]
fn a_list_that_scrolls_faster_says_how_far_it_went() {
    let (_app, mut c) = page("fast");
    let said = down(&mut c, -100.0);
    assert_eq!(told(&mut c)[0].0[1], 300.0);
    assert!(said.contains(" moved 300 pt down, "), "{said}");
}

#[test]
fn a_list_that_lays_out_the_rows_in_view_knows_its_end() {
    let (_app, mut c) = page("lazy");
    let said = down(&mut c, -100.0);
    let (_, most) = told(&mut c)[0];
    assert!(
        said.ends_with(&format!(
            " moved 100 pt down, {:.0} pt to go",
            most[1] - 100.0
        )),
        "{said}"
    );
}

#[test]
fn a_list_that_gives_way_to_another_is_not_called_moved() {
    let (_app, mut c) = page("gives_way");
    let said = down(&mut c, -100.0);
    assert!(
        said.starts_with("no list moved; here: the list at y0-480"),
        "{said}"
    );
}

#[test]
fn a_diff_and_a_scene_end_with_the_line_and_data_holds_it() {
    let (_app, mut c) = page("plain");
    for observe in ["diff", "scene"] {
        let request = with(
            wheel(at(50.0, 60.0), [0.0, -100.0]),
            json!({ "observe": observe }),
        );
        let reply = c.ok(request.clone());
        let last = reply.text.lines().last().expect("a line");
        assert!(
            last.starts_with("the list at y0-480 @0-100 moved 100 pt down"),
            "{}",
            reply.text
        );
        assert_eq!(reply.text.matches(" moved 100 pt").count(), 1);
        let (by, most) = told(&mut c)[0];
        let data = reply.data.expect("data");
        let list = &data["lists"][0];
        assert_eq!(list["moved"], json!([0.0, 100.0]));
        assert_eq!(list["past"], json!([0.0, by[1]]));
        assert_eq!(list["to_go"], json!([0.0, most[1] - by[1]]));
        assert_eq!(list["rect"], json!([0.0, 0.0, 100.0, 480.0]));
        assert_eq!(data["settled"], true);
    }
    let beside = wheel(at(400.0, 60.0), [0.0, -100.0]);
    // The pointer leaves the list first, so its bar fades before the turn to read.
    c.ok(beside.clone());
    c.ok(json!({ "op": "scene" }));
    let text = c.ok(with(beside, json!({ "observe": "diff" }))).text;
    let lines: Vec<&str> = text.lines().rev().take(2).collect();
    assert!(lines[0].starts_with("no list moved; here: "), "{text}");
    assert!(
        lines[1].contains("the scroll was sent at 400,60; it changed no row"),
        "{text}"
    );
}

#[test]
fn acts_that_are_no_scroll_say_nothing_of_lists() {
    let (_app, mut c) = page("plain");
    let click = json!({ "op": "click", "target": at(50.0, 60.0), "observe": "none" });
    let reply = c.ok(click);
    assert!(reply.text.ends_with(" · settled"), "{}", reply.text);
    assert!(reply.data.expect("data").get("lists").is_none());
}

#[test]
fn a_swipe_says_what_it_moved_or_that_it_moved_none() {
    let (_app, mut c) = page_on("phone", "plain");
    let swipe = |rest: bool| {
        json!({
            "op": "swipe", "from": at(50.0, 400.0), "delta": [0.0, -200.0], "rest": rest, "observe": "none", "max_ms": 20_000,
        })
    };
    // egui learns of the touch screen from the first finger, so that one drags nothing.
    let first = line(&c.ok(swipe(true)).text);
    assert!(
        first.starts_with("no list moved; here: the list at y0-480"),
        "{first}"
    );
    let rested = line(&c.ok(swipe(true)).text);
    let by = told(&mut c)[0].0[1];
    assert!(
        rested.contains(&format!(" moved {by:.0} pt down, ")),
        "{rested}"
    );
    let coasted = line(&c.ok(swipe(false)).text);
    let further = told(&mut c)[0].0[1] - by;
    // On a busy machine the finger may lift with no speed, and the list then coasts no further.
    assert!(further >= 199.0, "{further}");
    assert!(
        coasted.contains(&format!(" moved {further:.0} pt down, ")),
        "{coasted}"
    );
}

#[test]
fn a_scroll_read_while_it_moves_names_its_list() {
    let (_app, mut c) = page("plain");
    let early = with(wheel(at(50.0, 60.0), [0.0, -400.0]), json!({ "max_ms": 0 }));
    let text = c.ok(early).text;
    assert!(text.contains(" · moving"), "{text}");
    assert!(text.contains("the list at y0-480 @0-100"), "{text}");
}

#[test]
fn a_saved_scene_tells_how_far_each_list_can_go() {
    for (name, turn, count) in [
        ("nested", -500.0, 2),
        ("one_start", -100.0, 2),
        ("wrapped", 0.0, 1),
        ("wrapped", -9000.0, 1),
    ] {
        let (app, mut c) = page(name);
        down(&mut c, turn);
        let file = app.dir().join("s.json");
        c.ok(json!({ "op": "save_scene", "path": file }));
        let scene: Value = serde_json::from_str(&common::read(&file)).expect("json");
        let lists = scene["lists"].as_array().expect("lists");
        assert_eq!(lists.len(), count, "{name}: {lists:?}");
        let scrolls = told(&mut c).into_iter().filter(|(_, most)| most[1] > 0.0);
        for (by, most) in scrolls {
            let to_go = json!([0.0, most[1] - by[1]]);
            let found = lists
                .iter()
                .find(|l| l["to_go"] == to_go && l["past"] == json!(by));
            assert!(found.is_some(), "{name}: no {by:?} {to_go} in {lists:?}");
        }
    }
}
