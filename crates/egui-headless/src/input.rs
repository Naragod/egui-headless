//! Agent actions as egui input: key names, modifiers, and the frames of events a hand would
//! make.

use crate::protocol::{ClickButton, Modifiers};
use egui::{Event, Key, Pos2};
use std::path::PathBuf;
use std::sync::Arc;

const DRAG_STEPS: usize = 8;

/// The input one frame gets.
#[derive(Clone, Default)]
pub(crate) struct FrameInput {
    pub events: Vec<Event>,
    pub hovered: Vec<egui::HoveredFile>,
    pub dropped: Vec<egui::DroppedFileHandle>,
}

impl FrameInput {
    pub fn events(events: Vec<Event>) -> Self {
        Self {
            events,
            ..Self::default()
        }
    }
}

/// A key by egui's name, first letter case ignored: `Enter`, `enter`, `A`, `ArrowDown`.
pub(crate) fn key(name: &str) -> Result<Key, String> {
    Key::from_name(name)
        .or_else(|| Key::from_name(&capitalized(name)))
        .ok_or_else(|| {
            format!(
                "no key named \"{name}\"; use egui's names, like Enter, Escape, Tab, A, ArrowDown, F5"
            )
        })
}

fn capitalized(name: &str) -> String {
    let mut chars = name.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// `command` is Cmd on a Mac and Ctrl elsewhere, as egui reads it.
pub(crate) fn modifiers(m: &Modifiers, mac: bool) -> egui::Modifiers {
    egui::Modifiers {
        alt: m.alt,
        ctrl: m.ctrl || (m.command && !mac),
        shift: m.shift,
        mac_cmd: m.command && mac,
        command: m.command || (m.ctrl && !mac),
    }
}

pub(crate) fn button(b: ClickButton) -> egui::PointerButton {
    match b {
        ClickButton::Primary => egui::PointerButton::Primary,
        ClickButton::Secondary => egui::PointerButton::Secondary,
        ClickButton::Middle => egui::PointerButton::Middle,
    }
}

/// Press or release of a pointer button at `pos`.
fn pointer(
    pos: Pos2,
    button: egui::PointerButton,
    pressed: bool,
    modifiers: egui::Modifiers,
) -> Event {
    Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers,
    }
}

/// A key's press and release.
fn tap(key: Key, modifiers: egui::Modifiers) -> Vec<Event> {
    [true, false]
        .map(|pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        })
        .into()
}

/// A clipboard shortcut a windowed app gets as a copy, cut, or paste event, not as a key.
#[derive(Debug, PartialEq, Eq)]
enum Shortcut {
    Copy,
    Cut,
    Paste,
}

fn shortcut(key: Key, m: egui::Modifiers) -> Option<Shortcut> {
    if !m.command || m.alt {
        return None;
    }
    match key {
        Key::C => Some(Shortcut::Copy),
        Key::X => Some(Shortcut::Cut),
        Key::V => Some(Shortcut::Paste),
        _ => None,
    }
}

/// The events a key makes: a clipboard shortcut as its copy, cut, or paste event, which
/// pastes `clipboard`; any other key as a press and release.
pub(crate) fn key_events(key: Key, modifiers: egui::Modifiers, clipboard: &str) -> Vec<Event> {
    match shortcut(key, modifiers) {
        Some(Shortcut::Copy) => vec![Event::Copy],
        Some(Shortcut::Cut) => vec![Event::Cut],
        Some(Shortcut::Paste) => vec![Event::Paste(clipboard.to_owned())],
        None => tap(key, modifiers),
    }
}

/// Points along a straight drag, `steps` of them after the start, ending on `to`.
fn drag_path(from: Pos2, to: Pos2, steps: usize) -> Vec<Pos2> {
    (1..=steps)
        .map(|i| from.lerp(to, i as f32 / steps as f32))
        .collect()
}

/// Frames for `events` with `modifiers` held down, then let go on the frame after. egui keeps
/// modifiers from `ModifiersChanged` events, not per frame.
pub(crate) fn held(events: Vec<Event>, modifiers: egui::Modifiers) -> Vec<FrameInput> {
    if modifiers.is_none() {
        return vec![FrameInput::events(events)];
    }
    let down = std::iter::once(Event::ModifiersChanged(modifiers))
        .chain(events)
        .collect();
    vec![
        FrameInput::events(down),
        FrameInput::events(vec![Event::ModifiersChanged(egui::Modifiers::NONE)]),
    ]
}

/// A press and release in one frame, as a quick click lands between two frames.
pub(crate) fn click(
    at: Pos2,
    button: egui::PointerButton,
    modifiers: egui::Modifiers,
) -> Vec<Event> {
    vec![
        Event::PointerMoved(at),
        pointer(at, button, true, modifiers),
        pointer(at, button, false, modifiers),
    ]
}

pub(crate) fn hover(at: Pos2) -> Vec<FrameInput> {
    vec![FrameInput::events(vec![Event::PointerMoved(at)])]
}

/// A click to focus the target, then on the next frame the caret to the end and the text.
/// A click soon after another selects a word, and a click lands the caret mid text; moving
/// to the end first means the text always goes after what the field holds.
pub(crate) fn type_text(at: Pos2, text: String, mac: bool) -> Vec<FrameInput> {
    let command = Modifiers {
        command: true,
        ..Modifiers::default()
    };
    let end = tap(Key::ArrowDown, modifiers(&command, mac));
    vec![
        FrameInput::events(click(
            at,
            egui::PointerButton::Primary,
            egui::Modifiers::NONE,
        )),
        FrameInput::events(end.into_iter().chain([Event::Text(text)]).collect()),
    ]
}

/// The pointer moves to `at` and the wheel turns by `delta` points.
pub(crate) fn scroll(at: Pos2, delta: egui::Vec2) -> Vec<FrameInput> {
    let wheel = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: egui::Modifiers::NONE,
    };
    vec![FrameInput::events(vec![Event::PointerMoved(at), wheel])]
}

/// Press, a move each frame, release: the frames a hand makes, so egui sees a drag. It is cut
/// at each of `stops`, fractions of the way from `from` to `to` in rising order:
/// the press and the moves to the first stop, the moves to each next stop, then the moves
/// to `to` and the release. Between legs the button stays down.
pub(crate) fn drag_legs(from: Pos2, to: Pos2, stops: &[f32]) -> Vec<Vec<FrameInput>> {
    let primary = egui::PointerButton::Primary;
    let none = egui::Modifiers::NONE;
    let ends: Vec<f32> = stops.iter().copied().chain([1.0]).collect();
    let mut legs = Vec::with_capacity(ends.len());
    let mut was = 0.0;
    for end in ends {
        let steps = (DRAG_STEPS as f32 * (end - was)).ceil().max(1.0) as usize;
        let moves = drag_path(from.lerp(to, was), from.lerp(to, end), steps)
            .into_iter()
            .map(|at| FrameInput::events(vec![Event::PointerMoved(at)]));
        let mut leg: Vec<FrameInput> = Vec::new();
        if legs.is_empty() {
            leg.push(FrameInput::events(vec![
                Event::PointerMoved(from),
                pointer(from, primary, true, none),
            ]));
        }
        leg.extend(moves);
        legs.push(leg);
        was = end;
    }
    if let Some(last) = legs.last_mut() {
        last.push(FrameInput::events(vec![pointer(to, primary, false, none)]));
    }
    legs
}

/// Files hover first, then drop, as a window sees them.
pub(crate) fn drop_files(paths: Vec<PathBuf>, at: Pos2) -> Vec<FrameInput> {
    let hovered = paths
        .iter()
        .map(|p| egui::HoveredFile {
            path: Some(p.clone()),
            mime: String::new(),
        })
        .collect();
    let dropped = paths
        .into_iter()
        .map(|p| Arc::new(PathFile(p)) as egui::DroppedFileHandle)
        .collect();
    vec![
        FrameInput {
            events: vec![Event::PointerMoved(at)],
            hovered,
            ..FrameInput::default()
        },
        FrameInput {
            dropped,
            ..FrameInput::default()
        },
    ]
}

/// The paths a drop names, made absolute; each must be a file that exists, not a folder.
pub(crate) fn absolute_files(paths: &[String]) -> Result<Vec<PathBuf>, String> {
    if paths.is_empty() {
        return Err("drop_files needs at least one path".into());
    }
    paths
        .iter()
        .map(|p| match std::path::absolute(p) {
            Ok(abs) if abs.is_file() => Ok(abs),
            _ => Err(format!("no file at {p}")),
        })
        .collect()
}

/// A file an agent drops, read from disk when the app asks.
#[derive(Debug)]
struct PathFile(PathBuf);

impl egui::DroppedFile for PathFile {
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_read_by_name_with_a_lower_first_letter_too() {
        assert_eq!(key("Enter"), Ok(Key::Enter));
        assert_eq!(key("enter"), Ok(Key::Enter));
        assert_eq!(key("a"), Ok(Key::A));
        assert_eq!(key("ArrowDown"), Ok(Key::ArrowDown));
        assert!(key("Return!").expect_err("unknown").contains("Enter"));
        assert!(key("").is_err());
    }

    #[test]
    fn command_means_the_platform_key() {
        let command = Modifiers {
            command: true,
            ..Modifiers::default()
        };
        for mac in [true, false] {
            let m = modifiers(&command, mac);
            assert!(m.command);
            assert_eq!((m.mac_cmd, m.ctrl), (mac, !mac));
        }
    }

    #[test]
    fn clipboard_shortcuts_need_command() {
        let cmd = egui::Modifiers::COMMAND;
        assert_eq!(shortcut(Key::V, cmd), Some(Shortcut::Paste));
        assert_eq!(shortcut(Key::C, cmd), Some(Shortcut::Copy));
        assert_eq!(shortcut(Key::V, egui::Modifiers::NONE), None);
        assert_eq!(shortcut(Key::A, cmd), None);
    }

    #[test]
    fn a_drag_path_ends_on_its_target() {
        let p = drag_path(egui::pos2(0.0, 0.0), egui::pos2(100.0, 50.0), 4);
        assert_eq!(p.len(), 4);
        assert_eq!(p[0], egui::pos2(25.0, 12.5));
        assert_eq!(p[3], egui::pos2(100.0, 50.0));
    }

    #[test]
    fn a_paste_carries_the_stand_in_clipboard() {
        let cmd = egui::Modifiers::COMMAND;
        assert_eq!(
            key_events(Key::V, cmd, "Call Sam"),
            vec![Event::Paste("Call Sam".into())]
        );
        assert_eq!(key_events(Key::A, cmd, "x"), tap(Key::A, cmd));
    }

    #[test]
    fn held_modifiers_go_down_with_the_events_and_up_a_frame_later() {
        let at = egui::pos2(5.0, 5.0);
        assert_eq!(
            held(vec![Event::PointerMoved(at)], egui::Modifiers::NONE).len(),
            1
        );
        let frames = held(vec![Event::PointerMoved(at)], egui::Modifiers::SHIFT);
        assert_eq!(
            frames[0].events,
            vec![
                Event::ModifiersChanged(egui::Modifiers::SHIFT),
                Event::PointerMoved(at)
            ]
        );
        assert_eq!(
            frames[1].events,
            vec![Event::ModifiersChanged(egui::Modifiers::NONE)]
        );
    }

    fn drag(from: Pos2, to: Pos2) -> Vec<FrameInput> {
        drag_legs(from, to, &[]).concat()
    }

    #[test]
    fn a_drag_presses_moves_each_frame_and_releases_on_the_target() {
        let (from, to) = (egui::pos2(0.0, 0.0), egui::pos2(80.0, 0.0));
        let frames = drag(from, to);
        assert_eq!(frames.len(), DRAG_STEPS + 2);
        let primary = egui::PointerButton::Primary;
        let none = egui::Modifiers::NONE;
        assert_eq!(
            frames[1].events,
            vec![Event::PointerMoved(egui::pos2(10.0, 0.0))]
        );
        assert_eq!(
            frames[DRAG_STEPS + 1].events,
            vec![pointer(to, primary, false, none)]
        );
    }

    #[test]
    fn a_drag_with_stops_holds_the_button_down_at_each_one() {
        let (from, to) = (egui::pos2(0.0, 0.0), egui::pos2(80.0, 0.0));
        let legs = drag_legs(from, to, &[0.25, 0.5]);
        assert_eq!(legs.len(), 3);
        let primary = egui::PointerButton::Primary;
        let none = egui::Modifiers::NONE;
        assert!(
            legs[0][0]
                .events
                .contains(&pointer(from, primary, true, none))
        );
        let last_move = |leg: &[FrameInput]| leg.last().map(|f| f.events.clone());
        assert_eq!(
            last_move(&legs[0]),
            Some(vec![Event::PointerMoved(egui::pos2(20.0, 0.0))])
        );
        assert_eq!(
            last_move(&legs[1]),
            Some(vec![Event::PointerMoved(egui::pos2(40.0, 0.0))])
        );
        assert_eq!(
            last_move(&legs[2]),
            Some(vec![pointer(to, primary, false, none)])
        );
    }

    #[test]
    fn typing_clicks_first_then_types() {
        let frames = type_text(egui::pos2(1.0, 2.0), "hi".into(), false);
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].events.len(), 3);
        assert_eq!(frames[1].events.last(), Some(&Event::Text("hi".into())));
        assert!(matches!(
            frames[1].events[0],
            Event::Key { key: Key::ArrowDown, pressed: true, modifiers, .. } if modifiers.command
        ));
    }

    #[test]
    fn dropped_files_hover_then_drop() {
        let frames = drop_files(vec!["/a.csv".into()], egui::pos2(3.0, 4.0));
        assert_eq!(frames[0].hovered.len(), 1);
        assert!(frames[0].dropped.is_empty());
        assert_eq!(frames[1].dropped[0].path(), std::path::Path::new("/a.csv"));
    }

    #[test]
    fn drops_need_real_files() {
        assert!(absolute_files(&[]).is_err());
        assert!(
            absolute_files(&["/no/such/file.csv".into()])
                .expect_err("missing")
                .contains("/no/such/file.csv")
        );
        let here = absolute_files(&["Cargo.toml".into()]).expect("exists");
        assert!(here[0].is_absolute());
        assert!(
            absolute_files(&["src".into()]).is_err(),
            "a folder is no file"
        );
    }
}
