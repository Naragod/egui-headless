//! What each surface a run may test brings with it: its screen, its system, and what points
//! at it.

use crate::protocol::{ClickButton, Modifiers, Request, Surface};
use egui::os::OperatingSystem;

/// A device's screen: its size in points, and its pixels per point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Screen {
    pub size: egui::Vec2,
    pub pixels_per_point: f32,
}

/// A Galaxy S22 or S24, held upright.
const PHONE: Screen = Screen {
    size: egui::vec2(360.0, 780.0),
    pixels_per_point: 3.0,
};
/// A Galaxy Tab S11, held upright: 1600x2560 pixels.
const TABLET: Screen = Screen {
    size: egui::vec2(1600.0 / 2.125, 2560.0 / 2.125),
    pixels_per_point: 2.125,
};

/// The screen a phone or tablet app fills, whatever window it asks for; `None` where the app
/// has a window of its own.
pub(crate) fn screen(surface: Option<Surface>) -> Option<Screen> {
    match surface? {
        Surface::Phone => Some(PHONE),
        Surface::Tablet => Some(TABLET),
        Surface::Mac | Surface::Windows => None,
    }
}

/// The system egui tells the app it runs on.
pub(crate) fn os(surface: Surface) -> OperatingSystem {
    match surface {
        Surface::Mac => OperatingSystem::Mac,
        Surface::Windows => OperatingSystem::Windows,
        Surface::Phone | Surface::Tablet => OperatingSystem::Android,
    }
}

/// What points at the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pointer {
    Mouse,
    Finger,
}

/// The pointers a run has. A run that names no surface has what its system has: a Mac has no
/// touch screen, and any other system may.
pub(crate) fn pointers(given: Option<Surface>, os: OperatingSystem) -> &'static [Pointer] {
    match given {
        Some(Surface::Phone | Surface::Tablet) => &[Pointer::Finger],
        Some(Surface::Mac) => &[Pointer::Mouse],
        Some(Surface::Windows) => &[Pointer::Mouse, Pointer::Finger],
        None if os.is_mac() => &[Pointer::Mouse],
        None => &[Pointer::Mouse, Pointer::Finger],
    }
}

/// Why a run does not take this act, and what to use instead; `None` when it does.
pub(crate) fn refuse(
    given: Option<Surface>,
    os: OperatingSystem,
    request: &Request,
) -> Option<String> {
    let (tool, pointer) = act(request)?;
    if pointers(given, os).contains(&pointer) {
        return None;
    }
    Some(match pointer {
        Pointer::Mouse => {
            let run = given.map_or("touch screen", Surface::name);
            let instead = by_finger(request);
            format!("{tool} is a mouse; this run is a {run}. {instead}")
        }
        Pointer::Finger => format!(
            "{tool} is a finger; this run is a Mac, which has no touch screen. Start the app with surface phone, tablet, or windows."
        ),
    })
}

/// The tool an act came from and what it points with; `None` for a request that points at
/// nothing, or that either pointer can do.
fn act(request: &Request) -> Option<(&'static str, Pointer)> {
    match request {
        Request::Click { .. } => Some(("ui_click", Pointer::Mouse)),
        Request::Hover { .. } => Some(("ui_hover", Pointer::Mouse)),
        Request::HoverMany { .. } => Some(("ui_hover_many", Pointer::Mouse)),
        Request::Scroll { .. } => Some(("ui_scroll", Pointer::Mouse)),
        Request::Drag { .. } => Some(("ui_drag", Pointer::Mouse)),
        Request::Tap { .. } => Some(("ui_tap", Pointer::Finger)),
        Request::Hold { .. } => Some(("ui_hold", Pointer::Finger)),
        Request::Swipe { .. } => Some(("ui_swipe", Pointer::Finger)),
        Request::Pinch { .. } => Some(("ui_pinch", Pointer::Finger)),
        Request::Info
        | Request::Scene { .. }
        | Request::SaveScene { .. }
        | Request::Edges { .. }
        | Request::Find { .. }
        | Request::TypeText { .. }
        | Request::PressKey { .. }
        | Request::DropFiles { .. }
        | Request::SetClipboard { .. }
        | Request::Resize { .. }
        | Request::Screenshot { .. }
        | Request::Changes { .. }
        | Request::WaitFor { .. }
        | Request::WaitGone { .. }
        | Request::Reveal { .. }
        | Request::Command { .. }
        | Request::Log { .. } => None,
    }
}

/// How a finger does what this mouse act does.
fn by_finger(request: &Request) -> &'static str {
    match request {
        Request::Click { modifiers, .. } if *modifiers != Modifiers::default() => {
            "A finger holds no modifier keys."
        }
        Request::Click { button, .. } => match button {
            ClickButton::Primary => "Use ui_tap.",
            ClickButton::Secondary => "Use ui_hold.",
            ClickButton::Middle => "A finger has no middle button.",
        },
        Request::Scroll { .. } => "Use ui_swipe.",
        Request::Drag { .. } => "Use ui_swipe with rest.",
        _ => "Use ui_hold.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const AT: [f32; 2] = [5.0, 5.0];

    fn request(op: &str, extra: serde_json::Value) -> Request {
        let mut line = json!({ "op": op, "target": { "point": AT } });
        if let (Some(line), Some(extra)) = (line.as_object_mut(), extra.as_object()) {
            line.extend(extra.clone());
        }
        serde_json::from_value(line).expect("a request")
    }

    fn mouse_acts() -> Vec<Request> {
        let at = json!({ "point": AT });
        vec![
            request("click", json!({})),
            request("hover", json!({})),
            request("hover_many", json!({ "targets": [at] })),
            request("scroll", json!({ "delta": [0.0, 9.0] })),
            request("drag", json!({ "from": at, "to": at })),
        ]
    }

    fn finger_acts() -> Vec<Request> {
        vec![
            request("tap", json!({})),
            request("hold", json!({})),
            request("swipe", json!({ "from": { "point": AT } })),
            request("pinch", json!({ "scale": 2.0 })),
        ]
    }

    /// Whether every one of `acts` runs, or none does.
    fn all_run(acts: &[Request], given: Option<Surface>, os: OperatingSystem) -> bool {
        let run: Vec<bool> = acts
            .iter()
            .map(|r| refuse(given, os, r).is_none())
            .collect();
        assert!(run.iter().all(|r| *r == run[0]), "{given:?}: {run:?}");
        run[0]
    }

    #[test]
    fn each_surface_takes_the_acts_of_the_pointers_it_has() {
        let mac = OperatingSystem::Mac;
        for (given, os, mouse, finger) in [
            (None, mac, true, false),
            (None, OperatingSystem::Nix, true, true),
            (None, OperatingSystem::Windows, true, true),
            (Some(Surface::Mac), mac, true, false),
            (Some(Surface::Windows), mac, true, true),
            (Some(Surface::Phone), mac, false, true),
            (Some(Surface::Tablet), mac, false, true),
        ] {
            assert_eq!(all_run(&mouse_acts(), given, os), mouse, "{given:?} {os:?}");
            let got = all_run(&finger_acts(), given, os);
            assert_eq!(got, finger, "{given:?} {os:?}");
        }
    }

    #[test]
    fn what_either_pointer_can_do_runs_anywhere() {
        for given in [None, Some(Surface::Phone), Some(Surface::Mac)] {
            for r in [
                request("type_text", json!({ "text": "a" })),
                request("press_key", json!({ "key": "A" })),
                request("scene", json!({})),
            ] {
                assert_eq!(refuse(given, OperatingSystem::Mac, &r), None);
            }
        }
    }

    #[test]
    fn a_refusal_names_the_way_out() {
        let phone = |r: Request| {
            refuse(Some(Surface::Phone), OperatingSystem::Android, &r).expect("refused")
        };
        assert_eq!(
            phone(request("click", json!({}))),
            "ui_click is a mouse; this run is a phone. Use ui_tap."
        );
        for (r, way_out) in [
            (
                request("click", json!({ "button": "secondary" })),
                "Use ui_hold.",
            ),
            (
                request("click", json!({ "button": "middle" })),
                "A finger has no middle button.",
            ),
            (
                request("click", json!({ "modifiers": { "shift": true } })),
                "A finger holds no modifier keys.",
            ),
            (request("hover", json!({})), "Use ui_hold."),
            (
                request("scroll", json!({ "delta": [0.0, 9.0] })),
                "Use ui_swipe.",
            ),
        ] {
            let got = phone(r);
            assert!(got.ends_with(way_out), "{got}");
        }
        let mac = refuse(None, OperatingSystem::Mac, &request("tap", json!({})));
        assert_eq!(
            mac.as_deref(),
            Some(
                "ui_tap is a finger; this run is a Mac, which has no touch screen. Start the app with surface phone, tablet, or windows."
            )
        );
    }
}
