//! What a tool hands back: a reply turned into text or a picture, or a failure an agent can
//! branch on. Every failure starts with its kind, like `ref_gone: ...`.

use egui_headless::protocol::{ErrorKind, Reply};
use rmcp::model::{CallToolResult, ContentBlock};

use crate::args::ArgError;

/// A failure, with a kind an agent can branch on and words a person can read.
#[derive(Debug, PartialEq)]
pub struct Fail {
    pub kind: String,
    pub text: String,
}

impl Fail {
    pub fn new(kind: &str, text: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            text: text.into(),
        }
    }
}

impl From<ArgError> for Fail {
    fn from(ArgError(why): ArgError) -> Self {
        Fail::new("bad_args", why)
    }
}

pub fn kind_name(kind: &ErrorKind) -> String {
    serde_json::to_value(kind)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| format!("{kind:?}"))
}

/// How an app's refusal starts when its crate does not know the request or its target.
const UNKNOWN: &str = "not a request: unknown variant";

/// A failed reply keeps the app's own kind and words: they say whether the request ran, and
/// an added hint could invite a second send. An app too old for the request says how to get
/// one that knows it.
pub fn reply_fail(reply: &Reply) -> Fail {
    let kind = reply
        .error
        .as_ref()
        .map(kind_name)
        .unwrap_or_else(|| "failed".into());
    // An app built before its texts dropped the kind still leads with it; say it once.
    let text = reply
        .text
        .strip_prefix(&format!("{kind}: "))
        .unwrap_or(&reply.text);
    match text.starts_with(UNKNOWN) {
        true => Fail::new(
            &kind,
            format!(
                "{text}. The app is on an older egui-headless than this server; update that crate in the app"
            ),
        ),
        false => Fail::new(&kind, text),
    }
}

/// What a wait in a batch came to, as `step 2 found label "0 open" y57 @24-70`, with any note
/// on a line ahead; `None` from an app on an older crate, whose status says no more.
pub fn wait_line(index: usize, text: &str, reply: &str) -> Option<String> {
    let status = reply.lines().last()?;
    let step = format!("step {}", index + 1);
    let line = match status.split_once(" · found ") {
        Some((_, proof)) => format!("{step} found \"{text}\": {proof}"),
        None if status.ends_with(" · gone") => format!("{step} gone: \"{text}\""),
        None => return None,
    };
    Some(act_lines(index, reply).map_or(line.clone(), |said| format!("{said}\n{line}")))
}

/// What a scroll or swipe of a batch that read nothing back moved, as `step 2: the list ...`,
/// after what else it said; from an app on an older crate, whose status says no more, that
/// alone.
pub fn scroll_line(index: usize, reply: &str) -> Option<String> {
    let status = reply.lines().last()?;
    let moved = [" · the list at ", " · no list moved"]
        .iter()
        .find_map(|start| status.find(start))
        .map(|at| status[at..].trim_start_matches(" · "))
        .map(|line| format!("step {}: {line}", index + 1));
    let lines: Vec<String> = act_lines(index, reply).into_iter().chain(moved).collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

pub fn fail_result(fail: Fail) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(format!(
        "{}: {}",
        fail.kind, fail.text
    ))])
}

pub fn text_result(text: impl Into<String>) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(text)])
}

/// A reply as a tool result: its text, which leads with a command's result, and a picture
/// when the data holds one.
pub fn reply_result(reply: Reply) -> CallToolResult {
    if !reply.ok {
        return fail_result(reply_fail(&reply));
    }
    let data = reply.data.unwrap_or_default();
    let mut content = Vec::new();
    if !reply.text.is_empty() {
        content.push(ContentBlock::text(reply.text));
    }
    if let Some(png) = data.get("png_base64").and_then(|v| v.as_str()) {
        content.push(ContentBlock::image(png, "image/png"));
    }
    if content.is_empty() {
        content.push(ContentBlock::text("ok"));
    }
    CallToolResult::success(content)
}

/// Where focus went after a key step of a batch that read nothing back, as one line:
/// `step 2 focus wkrwas4 button "Help"`. A Tab walk in one batch keeps every stop. A note the
/// step gave, as when it closed a phone's keyboard, goes on a line ahead of it.
pub fn key_stop(index: usize, status: &str) -> String {
    let focus = status.split_once(" · focus ").map_or("unknown", |(_, f)| f);
    let stop = format!("step {} focus {focus}", index + 1);
    act_lines(index, status).map_or(stop.clone(), |said| format!("{said}\n{stop}"))
}

/// What a step of a batch that read nothing back still said beside its status: what showed
/// under a held finger or at a stop, and any note, as `step 2: ...`.
pub fn act_lines(index: usize, reply: &str) -> Option<String> {
    let (said, _status) = reply.rsplit_once("\nok · ")?;
    // The heading of the end part has nothing under it once the status is gone.
    let said = ["after the lift:", "at the end:"]
        .iter()
        .find_map(|end| said.strip_suffix(end))
        .unwrap_or(said);
    Some(format!("step {}: {}", index + 1, said.trim_end()))
}

/// What is known of the screen once a batch has failed.
pub enum After {
    /// What the steps that ran changed.
    Read(String),
    /// Nothing was read, though the app still answers.
    Unread,
    /// The app gave no answer to the step itself, so there is nothing to read.
    Gone,
}

/// A failure of one step: its own words, the steps that ran and did not, what the ones that
/// ran said, and what they changed.
pub fn step_fail(index: usize, total: usize, fail: &Fail, said: &[String], after: &After) -> Fail {
    let head = format!("step {} of {total}: {}", index + 1, fail.text);
    let next = match after {
        After::Unread if index > 0 => ". Next: ui_scene",
        _ => "",
    };
    let ran = steps_ran(index, total).map(|ran| format!("{ran}{next}"));
    let changes = match after {
        After::Read(text) => Some(text.clone()),
        After::Unread | After::Gone => None,
    };
    let lines: Vec<String> = std::iter::once(head)
        .chain(ran)
        .chain(said.iter().cloned())
        .chain(changes)
        .collect();
    Fail::new(&fail.kind, lines.join("\n"))
}

/// Which steps ran before the one at `index` failed, and which after it did not; `None` for a
/// batch of one.
pub fn steps_ran(index: usize, total: usize) -> Option<String> {
    let span = |first: usize, last: usize| match last.saturating_sub(first) {
        0 => format!("step {first}"),
        _ => format!("steps {first} to {last}"),
    };
    match (index > 0, index + 1 < total) {
        (true, true) => Some(format!(
            "{} ran; {} did not",
            span(1, index),
            span(index + 2, total)
        )),
        (true, false) => Some(format!("{} ran", span(1, index))),
        (false, true) => Some(format!("{} did not run", span(2, total))),
        (false, false) => None,
    }
}

/// A reply with `lines` ahead of its text.
pub fn with_lines_ahead(mut reply: Reply, lines: &[String]) -> Reply {
    if !lines.is_empty() {
        reply.text = format!("{}\n{}", lines.join("\n"), reply.text);
    }
    reply
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn texts(result: &CallToolResult) -> Vec<String> {
        result
            .content
            .iter()
            .filter_map(|c| c.as_text().map(|t| t.text.clone()))
            .collect()
    }

    #[test]
    fn an_ok_reply_is_its_text() {
        let result = reply_result(Reply::ok(1, "scene 3 settled"));
        assert_eq!(result.is_error, Some(false));
        assert_eq!(texts(&result), ["scene 3 settled"]);
    }

    #[test]
    fn a_picture_becomes_an_image() {
        let mut reply = Reply::ok(1, "");
        reply.data = Some(json!({"png_base64": "iVBORw0KGgo="}));
        let result = reply_result(reply);
        let image = result.content[0].as_image().expect("image");
        assert_eq!(
            (image.data.as_str(), image.mime_type.as_str()),
            ("iVBORw0KGgo=", "image/png")
        );
    }

    #[test]
    fn a_command_result_shows_once() {
        let mut reply = Reply::ok(1, "{\"result\":{\"tasks\":20}}\nscene 4 since 3");
        reply.data = Some(json!({"result": {"tasks": 20}}));
        let got = texts(&reply_result(reply)).join("\n");
        assert_eq!(got.matches("result").count(), 1, "{got}");
    }

    #[test]
    fn an_error_reply_starts_with_its_kind_once() {
        for text in [
            "w3f9ak is gone; same words: w8k2mp",
            "ref_gone: w3f9ak is gone; same words: w8k2mp",
        ] {
            let result = reply_result(Reply::err(1, ErrorKind::RefGone, text));
            assert_eq!(result.is_error, Some(true));
            let got = &texts(&result)[0];
            assert_eq!(got, "ref_gone: w3f9ak is gone; same words: w8k2mp");
        }
    }

    #[test]
    fn ui_blocked_forwards_the_apps_words_alone() {
        let words = "the app's own code has held its UI thread for 2.1 s. This request was dropped before it ran, so nothing happened.";
        let got = &texts(&reply_result(Reply::err(1, ErrorKind::UiBlocked, words)))[0];
        assert_eq!(got, &format!("ui_blocked: {words}"));
    }

    #[test]
    fn a_key_stop_names_the_focus_a_status_gives() {
        let status = r#"ok · scene 5 · settled · focus wkrwas4 button "Help""#;
        assert_eq!(key_stop(1, status), r#"step 2 focus wkrwas4 button "Help""#);
        assert_eq!(
            key_stop(0, "ok · scene 5 · settled"),
            "step 1 focus unknown"
        );
        let back = "closed the keyboard; the app got no key\nok · scene 5 · settled · focus none";
        assert_eq!(
            key_stop(0, back),
            "step 1: closed the keyboard; the app got no key\nstep 1 focus none"
        );
    }

    #[test]
    fn a_wait_step_names_its_proof_after_its_notes() {
        let line = |reply: &str| wait_line(2, "0 open", reply);
        let found = "ok · scene 4 · settled · found label \"0 open\" y57 @8-48";
        assert_eq!(
            line(found).as_deref(),
            Some("step 3 found \"0 open\": label \"0 open\" y57 @8-48")
        );
        let gone = "note: the list runs on\nok · scene 4 · moving · gone";
        assert_eq!(
            line(gone).as_deref(),
            Some("step 3: note: the list runs on\nstep 3 gone: \"0 open\"")
        );
        assert_eq!(line("ok · scene 4 · settled"), None, "an older crate");
    }

    #[test]
    fn an_app_too_old_for_a_request_says_to_update_it() {
        // The words an app gives come from this same parse.
        let unknown = |line: &str| {
            let why = serde_json::from_str::<egui_headless::protocol::Request>(line);
            format!("not a request: {}", why.expect_err("unknown"))
        };
        for line in [
            r#"{"op": "later_request"}"#,
            r#"{"op": "click", "target": {"later": 1}}"#,
        ] {
            let fail = reply_fail(&Reply::err(1, ErrorKind::BadRequest, unknown(line)));
            assert!(
                fail.text.ends_with("update that crate in the app"),
                "{fail:?}"
            );
        }
        let missing = unknown(r#"{"op": "click"}"#);
        let fail = reply_fail(&Reply::err(1, ErrorKind::BadRequest, missing.clone()));
        assert_eq!(fail.text, missing);
    }

    #[test]
    fn a_middle_act_keeps_all_but_its_status() {
        let held = "while held 1000 ms at 5,5:\nscene 3 since 2 · settled\n+ w1 menu\nafter the lift:\nok · scene 4 · settled";
        assert_eq!(
            act_lines(1, held).as_deref(),
            Some("step 2: while held 1000 ms at 5,5:\nscene 3 since 2 · settled\n+ w1 menu")
        );
        assert_eq!(
            act_lines(0, "note: swipe again\nok · scene 4 · settled").as_deref(),
            Some("step 1: note: swipe again")
        );
        assert_eq!(act_lines(0, "ok · scene 4 · settled"), None);
        assert_eq!(
            act_lines(0, "note: late\nok · scene 4 · settled\ntooltip: none").as_deref(),
            Some("step 1: note: late"),
            "a hover's reply ends with its tooltip"
        );
    }

    #[test]
    fn a_failed_step_keeps_what_the_steps_before_it_said() {
        let fail = Fail::new("ref_gone", "w1 is gone");
        let said = ["step 1: while held".to_owned()];
        let changes = After::Read("scene 5 since 2\n+ w2 label".into());
        assert_eq!(
            step_fail(1, 3, &fail, &said, &changes),
            Fail::new(
                "ref_gone",
                "step 2 of 3: w1 is gone\nstep 1 ran; step 3 did not\nstep 1: while held\nscene 5 since 2\n+ w2 label"
            )
        );
        assert_eq!(
            step_fail(1, 3, &fail, &[], &After::Unread).text,
            "step 2 of 3: w1 is gone\nstep 1 ran; step 3 did not. Next: ui_scene"
        );
        assert_eq!(
            step_fail(1, 3, &fail, &[], &After::Gone).text,
            "step 2 of 3: w1 is gone\nstep 1 ran; step 3 did not"
        );
        assert_eq!(
            step_fail(0, 3, &fail, &[], &After::Unread).text,
            "step 1 of 3: w1 is gone\nsteps 2 to 3 did not run"
        );
    }

    #[test]
    fn steps_ran_names_each_side_of_a_failure() {
        let ran = |index, total| steps_ran(index, total).unwrap_or_default();
        assert_eq!(ran(2, 4), "steps 1 to 2 ran; step 4 did not");
        assert_eq!(ran(1, 4), "step 1 ran; steps 3 to 4 did not");
        assert_eq!(ran(0, 4), "steps 2 to 4 did not run");
        assert_eq!(ran(3, 4), "steps 1 to 3 ran");
        assert_eq!(steps_ran(0, 1), None);
    }

    #[test]
    fn lines_go_ahead_of_a_replys_text() {
        let lines = ["step 1 focus none".to_owned()];
        let reply = with_lines_ahead(Reply::ok(1, "scene 3 since 2"), &lines);
        assert_eq!(reply.text, "step 1 focus none\nscene 3 since 2");
        assert_eq!(with_lines_ahead(Reply::ok(1, "x"), &[]).text, "x");
    }

    #[test]
    fn a_scroll_inside_a_batch_says_what_it_moved_after_its_notes() {
        let moved = "the list at y0-480 @0-100 moved 80 pt down, 20 pt to go";
        let status = format!("ok · scene 4 · settled · {moved}");
        let step = format!("step 2: {moved}");
        assert_eq!(scroll_line(1, &status), Some(step.clone()));
        let noted = format!("note: swipe again\n{status}");
        let both = format!("step 2: note: swipe again\n{step}");
        assert_eq!(scroll_line(1, &noted), Some(both));
        let none = "ok · scene 4 · settled · no list moved; none in view can scroll";
        let said = scroll_line(0, none);
        assert_eq!(
            said.as_deref(),
            Some("step 1: no list moved; none in view can scroll")
        );
        assert_eq!(scroll_line(0, "ok · scene 4 · settled"), None);
    }
}
