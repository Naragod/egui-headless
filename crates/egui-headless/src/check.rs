//! Refuses numbers no request may carry, before the UI thread sees them.

use crate::protocol::{MAX_HOLD_MS, MAX_HOVERS, MAX_WAIT_MS, PINCH_SCALES, Request, Target};
use crate::scene::has_words;

/// The most stops one drag may make.
const MAX_STOPS: usize = 8;

pub(crate) fn check(request: &Request) -> Result<(), String> {
    let max_ms = match request {
        Request::Scene { max_ms, .. }
        | Request::SaveScene { max_ms, .. }
        | Request::Click { max_ms, .. }
        | Request::Tap { max_ms, .. }
        | Request::Hold { max_ms, .. }
        | Request::Hover { max_ms, .. }
        | Request::HoverMany { max_ms, .. }
        | Request::TypeText { max_ms, .. }
        | Request::PressKey { max_ms, .. }
        | Request::Scroll { max_ms, .. }
        | Request::Drag { max_ms, .. }
        | Request::Swipe { max_ms, .. }
        | Request::Pinch { max_ms, .. }
        | Request::DropFiles { max_ms, .. }
        | Request::Changes { max_ms }
        | Request::WaitFor { max_ms, .. }
        | Request::WaitGone { max_ms, .. }
        | Request::Reveal { max_ms, .. }
        | Request::Command { max_ms, .. } => *max_ms,
        Request::Info
        | Request::Edges { .. }
        | Request::Find { .. }
        | Request::SetClipboard { .. }
        | Request::Resize { .. }
        | Request::Screenshot { .. }
        | Request::Log { .. } => 0,
    };
    if max_ms > MAX_WAIT_MS {
        return Err(format!(
            "max_ms may be at most {MAX_WAIT_MS}; got {max_ms}. Call again to wait longer."
        ));
    }
    check_names(request)?;
    match request {
        Request::Scroll { delta, .. } if !delta.iter().all(|d| d.is_finite()) => {
            Err(format!("scroll delta must be finite; got {delta:?}"))
        }
        Request::Drag { frames_at, .. } => check_stops(frames_at),
        Request::Swipe {
            to,
            delta,
            rest,
            frames_at,
            ..
        } => check_swipe(to.is_some(), *delta, *rest, frames_at),
        Request::HoverMany { targets, .. } => check_hovers(targets.len()),
        Request::Pinch { scale, .. } if !PINCH_SCALES.contains(scale) || *scale == 1.0 => {
            let (least, most) = (PINCH_SCALES.start(), PINCH_SCALES.end());
            Err(format!(
                "scale takes {least} to {most}, above 1 to spread and below 1 to close; got {scale}"
            ))
        }
        Request::WaitGone { text, .. } if !has_words(text) => {
            Err("text is empty; give the words that should go".into())
        }
        Request::Hold { ms, .. } if !(1..=MAX_HOLD_MS).contains(ms) => {
            Err(format!("ms takes 1 to {MAX_HOLD_MS}; got {ms}"))
        }
        _ => Ok(()),
    }
}

/// What an act that takes no name says to one.
pub(crate) const NAMES_TAKEN: &str =
    "only a click, tap, hold, hover, or typed text goes to a name; give a ref or a point";

/// A name goes to one of the five acts that find it, and has words to find it by.
fn check_names(request: &Request) -> Result<(), String> {
    let is_name = |t: &Target| matches!(t, Target::Named { .. });
    let nameless = || Err("name is empty; give the words a row quotes for the control".into());
    let misplaced = match request {
        Request::Click { target, .. }
        | Request::Tap { target, .. }
        | Request::Hold { target, .. }
        | Request::Hover { target, .. }
        | Request::TypeText { target, .. } => match target {
            Target::Named { name, .. } if !has_words(name) => {
                return nameless();
            }
            _ => false,
        },
        Request::Reveal { name, .. } if !has_words(name) => return nameless(),
        Request::Scroll { target, .. } | Request::Pinch { target, .. } => is_name(target),
        Request::Drag { from, to, .. } => is_name(from) || is_name(to),
        Request::Swipe { from, to, .. } => is_name(from) || to.as_ref().is_some_and(is_name),
        Request::HoverMany { targets, .. } => targets.iter().any(is_name),
        _ => false,
    };
    match misplaced {
        true => Err(NAMES_TAKEN.into()),
        false => Ok(()),
    }
}

fn check_hovers(count: usize) -> Result<(), String> {
    if count == 0 || count > MAX_HOVERS {
        return Err(format!(
            "targets takes 1 to {MAX_HOVERS} refs or points; got {count}"
        ));
    }
    Ok(())
}

/// A swipe ends in one place, moves, and stops on the way only when it rests at the end.
fn check_swipe(to: bool, delta: Option<[f32; 2]>, rest: bool, stops: &[f32]) -> Result<(), String> {
    if to == delta.is_some() {
        return Err("a swipe takes to, or dx and dy, not both".into());
    }
    if let Some(by) = delta.filter(|by| !by.iter().all(|d| d.is_finite()) || *by == [0.0, 0.0]) {
        return Err(format!(
            "a swipe must move by finite dx and dy, not both 0; got {by:?}"
        ));
    }
    if !stops.is_empty() && !rest {
        return Err("frames_at rests the finger at each stop, so it takes rest: true".into());
    }
    check_stops(stops)
}

fn check_stops(stops: &[f32]) -> Result<(), String> {
    let inside = stops.iter().all(|f| *f > 0.0 && *f < 1.0);
    if !inside || stops.len() > MAX_STOPS {
        return Err(format!(
            "frames_at takes at most {MAX_STOPS} fractions, each between 0 and 1 and not either; got {stops:?}"
        ));
    }
    Ok(())
}
