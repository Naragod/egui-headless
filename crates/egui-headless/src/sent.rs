//! What a reply says of an act nothing on screen came of: that it was sent, and where.

use crate::protocol::{Observe, Request, Target};

/// An act that should show in a diff.
pub(crate) struct Sent {
    /// The act in a word, as in "the click was sent".
    pub act: &'static str,
    /// Where it was aimed; `None` for a key.
    pub target: Option<Target>,
    /// Its reply holds more than one diff, as a held finger's does.
    pub in_parts: bool,
}

/// What came of an act.
pub(crate) struct Outcome {
    /// Some frame since the act was asked for read unlike the one before it, or the last one
    /// reads unlike the first.
    pub changed: bool,
    /// The app copied a picture, opened a link, or sent its window a command.
    pub outside: bool,
    /// The screen was still when the reply was read.
    pub settled: bool,
}

/// The act in `request`, when its reply is a diff.
pub(crate) fn act(request: &Request) -> Option<Sent> {
    let (act, target, observe, in_parts) = match request {
        Request::Click {
            target, observe, ..
        } => ("click", Some(target), observe, false),
        Request::Tap {
            target, observe, ..
        } => ("tap", Some(target), observe, false),
        Request::Hold {
            target, observe, ..
        } => ("hold", Some(target), observe, true),
        Request::TypeText {
            target, observe, ..
        } => ("text", Some(target), observe, false),
        Request::PressKey { observe, .. } => ("key", None, observe, false),
        Request::Scroll {
            target, observe, ..
        } => ("scroll", Some(target), observe, false),
        Request::Drag {
            from,
            observe,
            frames_at,
            ..
        } => ("drag", Some(from), observe, !frames_at.is_empty()),
        Request::Swipe {
            from,
            observe,
            frames_at,
            ..
        } => ("swipe", Some(from), observe, !frames_at.is_empty()),
        Request::Pinch {
            target, observe, ..
        } => ("pinch", Some(target), observe, false),
        _ => return None,
    };
    (*observe == Observe::Diff).then(|| Sent {
        act,
        target: target.cloned(),
        in_parts,
    })
}

const NONE: &str = "\nno changes\n";

/// A diff that says what came of the act: `no changes` in full, or a last line when what it
/// shows came before the act. `place` is where the act went, like ` to w3f9ak2 button "Save"`.
pub(crate) fn told(diff: &str, sent: &Sent, place: &str, came: &Outcome) -> String {
    let empty = diff.contains(NONE);
    let moving = match came.settled {
        true => "",
        false => "; the screen still moves",
    };
    let dead = format!(
        "the {} was sent{place}; it changed no row or state{moving}",
        sent.act
    );
    let line = match (came.changed, came.outside) {
        (false, false) if !empty => return format!("{}\n{dead}\n", diff.trim_end()),
        (false, false) => format!("no changes: {dead}"),
        _ if !empty || sent.in_parts => return diff.to_owned(),
        (_, true) => {
            "no changes on screen, but the app sent a window or clipboard command; app_log lists it"
                .to_owned()
        }
        (true, false) => {
            "no changes since your last read, though the screen changed in between".to_owned()
        }
    };
    diff.replacen(NONE, &format!("\n{line}\n"), 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sent(op: &str) -> Option<Sent> {
        let at = json!({ "point": [5.0, 5.0] });
        let line = json!({ "op": op, "target": at, "from": at, "to": at, "text": "a", "key": "A", "scale": 2.0, "delta": [0.0, 9.0], "width": 9.0, "height": 9.0 });
        act(&serde_json::from_value(line).expect("a request"))
    }

    fn said(diff: &str, changed: bool, outside: bool) -> String {
        let came = Outcome {
            changed,
            outside,
            settled: true,
        };
        told(diff, &sent("click").expect("an act"), " at 5,5", &came)
    }

    const EMPTY: &str = "scene 2 since 1 · settled\nno changes\n";
    const ROWS: &str = "scene 2 since 1 · settled\n+ w1 label \"Hi\"\n";

    #[test]
    fn a_dead_act_says_it_was_sent_with_or_without_older_changes() {
        assert_eq!(
            said(EMPTY, false, false),
            "scene 2 since 1 · settled\nno changes: the click was sent at 5,5; it changed no row or state\n"
        );
        assert_eq!(
            said(ROWS, false, false),
            format!("{ROWS}the click was sent at 5,5; it changed no row or state\n")
        );
    }

    #[test]
    fn a_live_act_is_never_called_dead() {
        for diff in [EMPTY, ROWS] {
            for (changed, outside) in [(true, false), (false, true), (true, true)] {
                let reply = said(diff, changed, outside);
                assert!(!reply.contains("was sent"), "{reply}");
                assert_eq!(reply == diff, diff == ROWS, "{reply}");
            }
        }
    }

    #[test]
    fn a_reply_in_parts_is_told_once_and_only_when_dead() {
        let hold = sent("hold").expect("an act");
        let parts = format!("while held:\n{EMPTY}after the lift:\n{EMPTY}");
        let came = |changed| Outcome {
            changed,
            outside: false,
            settled: false,
        };
        assert_eq!(told(&parts, &hold, "", &came(true)), parts);
        let dead = told(&parts, &hold, "", &came(false));
        assert_eq!(dead.matches("the hold was sent; it").count(), 1, "{dead}");
        assert!(dead.contains("; the screen still moves\n"), "{dead}");
    }

    #[test]
    fn only_acts_that_read_a_diff_are_told() {
        for op in [
            "click",
            "tap",
            "hold",
            "type_text",
            "press_key",
            "scroll",
            "drag",
            "swipe",
            "pinch",
        ] {
            assert!(sent(op).is_some(), "{op}");
        }
        for op in ["hover", "scene", "resize", "wait_for"] {
            assert!(sent(op).is_none(), "{op}");
        }
        let quiet = json!({ "op": "press_key", "key": "A", "observe": "none" });
        assert!(act(&serde_json::from_value(quiet).expect("a request")).is_none());
    }
}
