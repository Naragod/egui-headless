//! A finger's acts as egui input: the events a touch screen makes, in the order egui's winit
//! backend sends them (egui-winit 0.38, `State::on_touch`).

use egui::{Event, Pos2, TouchPhase};

/// The first finger down, which moves the pointer too.
pub(crate) const FIRST: u64 = 0;

pub(crate) fn down(finger: u64, at: Pos2) -> Vec<Event> {
    let pointer = vec![Event::PointerMoved(at), primary(at, true)];
    events(finger, TouchPhase::Start, at, pointer)
}

/// The finger lifts, and with it the pointer goes: a touch screen has no hover.
pub(crate) fn up(finger: u64, at: Pos2) -> Vec<Event> {
    let pointer = vec![primary(at, false), Event::PointerGone];
    events(finger, TouchPhase::End, at, pointer)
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
    fn a_second_finger_never_moves_the_pointer() {
        for events in [down(1, AT), up(1, AT)] {
            assert_eq!(events.len(), 1);
            assert_eq!(touches(&events).len(), 1);
        }
    }
}
