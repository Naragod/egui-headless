//! What each surface a run may test brings with it: its screen and its system.

use crate::protocol::Surface;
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
