//! Replies: their words and data, and notes put around them. Pure.

use crate::protocol::{ErrorKind, Observe, Reply, Target};
use crate::scene::{Scene, Scrolled};
use serde_json::json;

/// A target as a reply names it: its ref, or its point.
pub(super) fn target_words(target: &Target) -> String {
    match target {
        Target::Ref(r) => r.clone(),
        Target::Point([x, y]) => format!("{x},{y}"),
        Target::Named { name, .. } => format!("\"{name}\""),
    }
}

/// A refused reply as one line: its kind, then its words, as a failed call reads.
pub(super) fn refusal(reply: &Reply) -> String {
    let kind = reply
        .error
        .as_ref()
        .and_then(|k| serde_json::to_value(k).ok())
        .and_then(|k| k.as_str().map(str::to_owned))
        .unwrap_or_else(|| "error".to_owned());
    format!("{kind}: {}", reply.text)
}

pub(super) fn bad_request(id: u64, text: impl Into<String>) -> Reply {
    Reply::err(id, ErrorKind::BadRequest, text)
}

pub(super) fn status(s: &Scene) -> String {
    format!("ok · {}", status_words(s))
}

/// A read's number, and whether the screen was still: `scene 4 · settled`.
pub(super) fn status_words(s: &Scene) -> String {
    let state = match (&s.header.settled, &s.header.moving_cause) {
        (true, _) => "settled".to_owned(),
        (false, Some(cause)) => format!("moving ({cause})"),
        (false, None) => "moving".to_owned(),
    };
    format!("scene {} · {state}", s.header.number)
}

pub(super) fn read_reply(id: u64, text: String, s: &Scene) -> Reply {
    Reply {
        data: Some(json!({ "scene": s.header.number, "settled": s.header.settled })),
        ..Reply::ok(id, text)
    }
}

/// A reply with a note on a line before its text.
pub(super) fn with_note(mut reply: Reply, note: &str) -> Reply {
    reply.text = format!("{note}\n{}", reply.text);
    reply
}

/// A reply with each note on a line before its text, the last one first.
pub(super) fn with_notes(reply: Reply, notes: impl IntoIterator<Item = impl AsRef<str>>) -> Reply {
    notes
        .into_iter()
        .fold(reply, |reply, note| with_note(reply, note.as_ref()))
}

/// A reply with lines after its text.
pub(super) fn with_tail(mut reply: Reply, lines: &str) -> Reply {
    reply.text = format!("{}\n{lines}", reply.text.trim_end());
    reply
}

/// A scroll's reply with what it moved, in its data and its words: on the status line, or
/// after a diff or a scene.
pub(super) fn with_scrolled(reply: Reply, observe: Observe, what: &Scrolled) -> Reply {
    let mut reply = with_data(reply, what.data());
    if observe != Observe::None {
        return with_tail(reply, &what.line());
    }
    reply.text = format!("{} · {}", reply.text.trim_end(), what.line());
    reply
}

/// A reply with the data of `other` beside its own.
pub(super) fn with_data_of(reply: Reply, other: Option<Reply>) -> Reply {
    let more = other.and_then(|o| o.data).unwrap_or_default();
    with_data(reply, more)
}

/// A reply with the fields of `more` beside its own data.
pub(super) fn with_data(mut reply: Reply, more: serde_json::Value) -> Reply {
    if let (Some(serde_json::Value::Object(data)), serde_json::Value::Object(more)) =
        (&mut reply.data, more)
    {
        data.extend(more);
    }
    reply
}

/// An action's reply with a command's result before its text and inside its data.
pub(super) fn with_result(mut reply: Reply, result: serde_json::Value) -> Reply {
    let result = json!({ "result": result });
    reply.text = format!("{result}\n{}", reply.text);
    with_data(reply, result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_result_leads_the_text_and_joins_the_data() {
        let s = Scene::default();
        let reply = with_result(read_reply(3, "diff".into(), &s), json!({ "tasks": 2 }));
        assert_eq!(reply.text, "{\"result\":{\"tasks\":2}}\ndiff");
        let data = reply.data.expect("data");
        assert_eq!(data["result"]["tasks"], 2);
        assert_eq!(data["scene"], 0);
    }

    #[test]
    fn the_status_line_says_settled_or_why_it_moves() {
        let mut s = Scene::default();
        s.header.number = 4;
        s.header.settled = true;
        assert_eq!(status(&s), "ok · scene 4 · settled");
        s.header.settled = false;
        assert_eq!(status(&s), "ok · scene 4 · moving");
        s.header.moving_cause = Some("animation".into());
        assert_eq!(status(&s), "ok · scene 4 · moving (animation)");
    }
}
