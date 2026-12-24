//! Refuses numbers no request may carry, before the UI thread sees them.

use crate::protocol::{MAX_HOLD_MS, MAX_HOVERS, MAX_WAIT_MS, PINCH_SCALES, Request};

/// The most stops one drag may make.
const MAX_STOPS: usize = 8;

pub(crate) fn check(request: &Request) -> Result<(), String> {
    let max_ms = match request {
        Request::Scene { max_ms, .. }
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
        Request::Hold { ms, .. } if !(1..=MAX_HOLD_MS).contains(ms) => {
            Err(format!("ms takes 1 to {MAX_HOLD_MS}; got {ms}"))
        }
        _ => Ok(()),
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
