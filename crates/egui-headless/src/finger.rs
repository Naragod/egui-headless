//! A finger's acts as egui input: the events a touch screen makes, in the order egui's winit
//! backend sends them (egui-winit 0.38, `State::on_touch`).

use crate::input::{FrameInput, path_legs};
use egui::{Event, Pos2, Rect, TouchPhase, Vec2};

/// The first finger down, which moves the pointer too.
pub(crate) const FIRST: u64 = 0;
/// How many frames a swipe moves for: 200 ms at 60 Hz, as a thumb's flick takes.
const SWIPE_STEPS: usize = 12;
/// How many frames a pinch moves for.
const PINCH_STEPS: usize = 12;
/// How near to a pinch's center its fingers may be, and how far, in points across and down.
const REACH: std::ops::RangeInclusive<f32> = 4.0..=120.0;

pub(crate) fn down(finger: u64, at: Pos2) -> Vec<Event> {
    let pointer = vec![Event::PointerMoved(at), primary(at, true)];
    events(finger, TouchPhase::Start, at, pointer)
}

fn moved(finger: u64, at: Pos2) -> Vec<Event> {
    events(finger, TouchPhase::Move, at, vec![Event::PointerMoved(at)])
}

/// The finger lifts, and with it the pointer goes: a touch screen has no hover.
pub(crate) fn up(finger: u64, at: Pos2) -> Vec<Event> {
    let pointer = vec![primary(at, false), Event::PointerGone];
    events(finger, TouchPhase::End, at, pointer)
}

/// The moves of a finger already down at `from`, a frame each, cut at each of `stops`,
/// fractions of the way in rising order. It is still down at the end.
pub(crate) fn swipe_legs(from: Pos2, to: Pos2, stops: &[f32]) -> Vec<Vec<FrameInput>> {
    let frame = |at: Pos2| FrameInput::events(moved(FIRST, at));
    path_legs(from, to, stops, SWIPE_STEPS)
        .into_iter()
        .map(|leg| leg.into_iter().map(frame).collect())
        .collect()
}

/// Where a finger that starts at `from` ends after moving by `delta`, or how far along the
/// same line it may go when that leaves `window`, in whole points.
pub(crate) fn end_of(from: Pos2, delta: Vec2, window: Rect) -> Result<Pos2, Vec2> {
    let end = from + delta;
    if window.contains(end) {
        return Ok(end);
    }
    let share = |d: f32, from: f32, min: f32, max: f32| match d {
        d if d > 0.0 => (max - from) / d,
        d if d < 0.0 => (min - from) / d,
        _ => 1.0,
    };
    let most = share(delta.x, from.x, window.min.x, window.max.x).min(share(
        delta.y,
        from.y,
        window.min.y,
        window.max.y,
    ));
    let far = delta * most.clamp(0.0, 1.0);
    // Toward zero, and never "-0".
    Err(egui::vec2(far.x.trunc() + 0.0, far.y.trunc() + 0.0))
}

/// The fingers of a pinch, the first and the second, each `reach` points across and down from
/// `center`. On that slant egui zooms both axes alike.
pub(crate) fn pinch_at(center: Pos2, reach: f32) -> [Pos2; 2] {
    let off = Vec2::splat(reach);
    [center - off, center + off]
}

/// How far from `center` the fingers of a pinch by `scale` start and end: as far apart as
/// fits, with both starting inside `target` and never leaving `window`.
pub(crate) fn pinch_reach(
    center: Pos2,
    target: Rect,
    window: Rect,
    scale: f32,
) -> Result<(f32, f32), String> {
    let (near, far) = (*REACH.start(), *REACH.end());
    // A point clear of the target's edge, so the press is never a neighbour's.
    let widest = (room(center, target) - 1.0).min(far);
    let farthest = room(center, window).min(far);
    if widest < near || farthest < near {
        return Err(format!(
            "no room for two fingers at {:.0},{:.0}: a pinch starts {near} points or more from its center each way, inside its target. Pinch something larger, or farther from its edge",
            center.x, center.y
        ));
    }
    let start = widest.min(farthest / scale);
    if start < near || start * scale < near {
        return Err(format!(
            "a pinch by {scale} does not fit at {:.0},{:.0}; from there scale takes {:.2} to {:.2}",
            center.x,
            center.y,
            (near / widest * 100.0).ceil() / 100.0,
            (farthest / near * 100.0).floor() / 100.0
        ));
    }
    Ok((start, start * scale))
}

/// The least distance from `at` to a side of `rect`; below 0 when it lies outside.
fn room(at: Pos2, rect: Rect) -> f32 {
    let (a, b) = (at - rect.min, rect.max - at);
    a.x.min(a.y).min(b.x).min(b.y)
}

/// The rest of a pinch whose first finger is down: the second lands on a frame of its own,
/// since egui reads two landing in one frame as moving already, then both move, then the
/// second lifts first, or it would be left to move the pointer.
pub(crate) fn pinch(center: Pos2, (start, end): (f32, f32)) -> Vec<FrameInput> {
    let second = FIRST + 1;
    let moves = (1..=PINCH_STEPS).map(|i| {
        let reach = egui::lerp(start..=end, i as f32 / PINCH_STEPS as f32);
        let [a, b] = pinch_at(center, reach);
        [moved(FIRST, a), moved(second, b)].concat()
    });
    let [a, b] = pinch_at(center, end);
    std::iter::once(down(second, pinch_at(center, start)[1]))
        .chain(moves)
        .chain([up(second, b), up(FIRST, a)])
        .map(FrameInput::events)
        .collect()
}

/// A finger's touch, and for the first one the `pointer` events that go with it.
fn events(finger: u64, phase: TouchPhase, at: Pos2, pointer: Vec<Event>) -> Vec<Event> {
    let touch = Event::Touch {
        device_id: egui::TouchDeviceId(0),
        id: egui::TouchId(finger),
        phase,
        pos: at,
        force: None,
    };
    match finger {
        FIRST => std::iter::once(touch).chain(pointer).collect(),
        _ => vec![touch],
    }
}

fn primary(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: Pos2 = egui::pos2(30.0, 40.0);

    /// The phases and places of the touches among `events`.
    fn touches(events: &[Event]) -> Vec<(u64, TouchPhase, Pos2)> {
        events
            .iter()
            .filter_map(|e| match e {
                Event::Touch { id, phase, pos, .. } => Some((id.0, *phase, *pos)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_finger_sends_its_touch_then_the_pointer_events_winit_sends() {
        let down = down(FIRST, AT);
        assert_eq!(touches(&down[..1]), [(0, TouchPhase::Start, AT)]);
        assert_eq!(down[1..], [Event::PointerMoved(AT), primary(AT, true)]);
        let up = up(FIRST, AT);
        assert_eq!(touches(&up[..1]), [(0, TouchPhase::End, AT)]);
        assert_eq!(up[1..], [primary(AT, false), Event::PointerGone]);
    }

    #[test]
    fn a_swipe_moves_to_its_end_and_stops_on_the_way() {
        let to = egui::pos2(30.0, 160.0);
        let legs = swipe_legs(AT, to, &[0.25, 0.5]);
        let ends: Vec<Pos2> = legs
            .iter()
            .filter_map(|leg| touches(&leg.last()?.events).first().map(|t| t.2))
            .collect();
        assert_eq!(ends, [egui::pos2(30.0, 70.0), egui::pos2(30.0, 100.0), to]);
        assert_eq!(legs.concat().len(), SWIPE_STEPS);
        assert!(matches!(legs[0][0].events[1..], [Event::PointerMoved(p)] if p.y > AT.y));
    }

    #[test]
    fn a_swipe_past_the_edge_says_how_far_it_may_go() {
        let phone = Rect::from_min_size(Pos2::ZERO, egui::vec2(360.0, 780.0));
        let from = egui::pos2(180.5, 700.0);
        let end = |x: f32, y: f32| end_of(from, egui::vec2(x, y), phone);
        assert_eq!(end(0.0, -300.0), Ok(egui::pos2(180.5, 400.0)));
        assert_eq!(end(0.0, -900.0), Err(egui::vec2(0.0, -700.0)));
        assert_eq!(end(0.0, 100.0), Err(egui::vec2(0.0, 80.0)));
        assert_eq!(end(359.0, -10.0), Err(egui::vec2(179.0, -5.0)));
        assert_eq!(end(f32::MAX, 0.0), Err(egui::vec2(179.0, 0.0)));
    }

    #[test]
    fn a_pinch_starts_on_its_target_and_ends_in_the_window() {
        let phone = Rect::from_min_size(Pos2::ZERO, egui::vec2(360.0, 780.0));
        let middle = egui::pos2(180.0, 400.0);
        let reach = |center: Pos2, side: f32, scale: f32| {
            let target = Rect::from_center_size(center, Vec2::splat(side));
            pinch_reach(center, target, phone, scale)
        };
        assert_eq!(reach(middle, 300.0, 2.0), Ok((60.0, 120.0)));
        assert_eq!(reach(middle, 300.0, 0.5), Ok((120.0, 60.0)));
        assert_eq!(reach(middle, 32.0, 2.0), Ok((15.0, 30.0)));
        assert_eq!(reach(egui::pos2(350.0, 400.0), 32.0, 2.0), Ok((5.0, 10.0)));
        let small = reach(middle, 8.0, 2.0).expect_err("too small");
        assert!(small.contains("Pinch something larger"), "{small}");
        let edge = reach(egui::pos2(350.0, 400.0), 32.0, 3.0).expect_err("past the edge");
        assert!(edge.ends_with("scale takes 0.27 to 2.50"), "{edge}");
    }

    #[test]
    fn a_pinch_lands_and_lifts_its_second_finger_inside_the_firsts() {
        let frames = pinch(AT, (10.0, 20.0));
        let of = |i: usize| touches(&frames[i].events);
        let last = frames.len() - 1;
        assert_eq!(of(0), [(1, TouchPhase::Start, egui::pos2(40.0, 50.0))]);
        assert_eq!(of(1).len(), 2);
        assert_eq!(of(last - 1), [(1, TouchPhase::End, egui::pos2(50.0, 60.0))]);
        assert_eq!(of(last), [(0, TouchPhase::End, egui::pos2(10.0, 20.0))]);
    }

    #[test]
    fn a_second_finger_never_moves_the_pointer() {
        for events in [down(1, AT), up(1, AT)] {
            assert_eq!(events.len(), 1);
            assert_eq!(touches(&events).len(), 1);
        }
    }
}
