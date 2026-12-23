//! A finger's acts as egui input: the events a touch screen makes, in the order egui's winit
//! backend sends them (egui-winit 0.38, `State::on_touch`).

use crate::input::{FrameInput, path_legs};
use egui::{Event, Pos2, Rect, TouchPhase, Vec2};

/// The first finger down, which moves the pointer too.
pub(crate) const FIRST: u64 = 0;
/// How many frames a swipe moves for: 200 ms at 60 Hz, as a thumb's flick takes.
const SWIPE_STEPS: usize = 12;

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
    fn a_second_finger_never_moves_the_pointer() {
        for events in [down(1, AT), up(1, AT)] {
            assert_eq!(events.len(), 1);
            assert_eq!(touches(&events).len(), 1);
        }
    }
}
