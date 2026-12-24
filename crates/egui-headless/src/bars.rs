//! What a phone or tablet lays over an app: how much of each side its bars take, and how tall
//! its keyboard stands. Pure.

use crate::protocol::Surface;
use crate::scene::{Cover, CoverKind};
use egui::epaint::MarginF32;
use egui::{Rect, SafeAreaInsets, Vec2};

/// How a run treats the device's bars.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SafeArea {
    /// The app said it keeps clear of them, so it is told where they are.
    pub told: bool,
    /// The run has them at all.
    pub shown: bool,
}

/// The sides a device keeps for itself, in the host's points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bars {
    /// The status bar.
    top: f32,
    /// The strip the camera sits in on a phone's side. The app is told of it; touches pass.
    left: f32,
    /// The button bar, on the right of a phone on its side and at the bottom elsewhere.
    right: f32,
    bottom: f32,
    /// The keyboard's height from the window's bottom edge, the button bar under it included.
    keyboard: f32,
    /// The bars were read from a device, rather than guessed.
    read: bool,
    /// So was the keyboard.
    keyboard_read: bool,
}

/// A Galaxy S22 held upright, 360x780, with the three-button bar.
const UPRIGHT: Bars = Bars {
    top: 27.0,
    left: 0.0,
    right: 0.0,
    bottom: 48.0,
    keyboard: 342.0,
    read: true,
    keyboard_read: true,
};
/// The same phone on its side, 780x360.
const SIDEWAYS: Bars = Bars {
    top: 30.0,
    left: 27.0,
    right: 48.0,
    bottom: 0.0,
    keyboard: 198.0,
    read: true,
    keyboard_read: true,
};
/// The share of a window's height a keyboard of unknown height takes, upright and sideways.
const UPRIGHT_SHARE: f32 = 0.44;
const SIDEWAYS_SHARE: f32 = 0.55;
/// Android's stock bars. No tablet has been read.
const TABLET_BARS: (f32, f32) = (24.0, 48.0);
const TABLET_KEYBOARD: f32 = 300.0;

/// The bars and keyboard over a window of `size`; `None` where the app has a window of its own.
pub(crate) fn bars(surface: Option<Surface>, size: Vec2) -> Option<Bars> {
    match surface? {
        Surface::Phone => Some(phone(size)),
        Surface::Tablet => Some(tablet(size)),
        Surface::Mac | Surface::Windows => None,
    }
}

fn phone(size: Vec2) -> Bars {
    let (known, keyboard) = match size.x > size.y {
        true => (SIDEWAYS, size.y * SIDEWAYS_SHARE),
        false => (UPRIGHT, size.y * UPRIGHT_SHARE),
    };
    if size == egui::vec2(360.0, 780.0) || size == egui::vec2(780.0, 360.0) {
        return known;
    }
    Bars {
        keyboard,
        read: false,
        keyboard_read: false,
        ..known
    }
}

fn tablet(size: Vec2) -> Bars {
    let (top, bottom) = TABLET_BARS;
    Bars {
        top,
        left: 0.0,
        right: 0.0,
        bottom,
        keyboard: TABLET_KEYBOARD.min(size.y * SIDEWAYS_SHARE),
        read: false,
        keyboard_read: false,
    }
}

impl Bars {
    /// What an app at `zoom` in a window of `size` is told to keep clear of, in its own points.
    /// The keyboard's height holds the bar under it, so the bottom is the larger of the two. A
    /// tiny window leaves no room, never less: egui panics on a negative width.
    pub fn insets(&self, size: Vec2, zoom: f32, keyboard_up: bool) -> SafeAreaInsets {
        let bottom = match keyboard_up {
            true => self.bottom.max(self.keyboard),
            false => self.bottom,
        };
        let (left, top) = (self.left.min(size.x), self.top.min(size.y));
        SafeAreaInsets(MarginF32 {
            left: left / zoom,
            right: self.right.min(size.x - left) / zoom,
            top: top / zoom,
            bottom: bottom.min(size.y - top) / zoom,
        })
    }

    /// What lies over `window`, in the app's points, the one that takes a touch first.
    pub fn covers(&self, window: Rect, zoom: f32, keyboard_up: bool) -> Vec<Cover> {
        let cover = |kind, rect, read| Cover { kind, rect, read };
        // It stands between the camera strip and an upright button bar.
        let keyboard = Rect::from_x_y_ranges(
            window.min.x + self.left / zoom..=window.max.x - self.right / zoom,
            window.max.y - self.keyboard / zoom..=window.max.y,
        );
        let status = window.with_max_y(window.min.y + self.top / zoom);
        let buttons = match self.right > 0.0 {
            true => window.with_min_x(window.max.x - self.right / zoom),
            false => window.with_min_y(window.max.y - self.bottom / zoom),
        };
        let keyboard =
            keyboard_up.then(|| cover(CoverKind::Keyboard, keyboard, self.keyboard_read));
        // The button bar keeps its touches with the keyboard up.
        let bars = [
            cover(CoverKind::StatusBar, status, self.read),
            cover(CoverKind::ButtonBar, buttons, self.read),
        ];
        bars.into_iter().chain(keyboard).collect()
    }

    /// The bars as a header says them, like `bars 27/48`, in the app's points.
    pub fn words(&self, zoom: f32) -> String {
        let guessed = match self.read {
            true => "",
            false => "guessed ",
        };
        let sides = match self.right > 0.0 {
            true => format!("top {:.0}, right {:.0}", self.top / zoom, self.right / zoom),
            false => format!("{:.0}/{:.0}", self.top / zoom, self.bottom / zoom),
        };
        format!("bars {guessed}{sides}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Pos2, pos2, vec2};

    fn on(surface: Surface, w: f32, h: f32) -> Bars {
        bars(Some(surface), vec2(w, h)).expect("bars")
    }

    /// Each cover's kind, box, and whether it was read.
    fn covers(b: &Bars, size: Vec2, zoom: f32, up: bool) -> Vec<(CoverKind, Rect, bool)> {
        let window = Rect::from_min_size(Pos2::ZERO, size / zoom);
        let all = b.covers(window, zoom, up);
        all.iter().map(|c| (c.kind, c.rect, c.read)).collect()
    }

    fn boxed(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::from_min_max(pos2(x0, y0), pos2(x1, y1))
    }

    #[test]
    fn a_phone_upright_has_the_sizes_read_from_one() {
        let b = on(Surface::Phone, 360.0, 780.0);
        assert_eq!(b.words(1.0), "bars 27/48");
        let size = vec2(360.0, 780.0);
        let status = (CoverKind::StatusBar, boxed(0.0, 0.0, 360.0, 27.0), true);
        let buttons = (CoverKind::ButtonBar, boxed(0.0, 732.0, 360.0, 780.0), true);
        let keyboard = (CoverKind::Keyboard, boxed(0.0, 438.0, 360.0, 780.0), true);
        assert_eq!(covers(&b, size, 1.0, false), [status, buttons]);
        assert_eq!(covers(&b, size, 1.0, true), [status, buttons, keyboard]);
    }

    #[test]
    fn a_phone_on_its_side_moves_the_button_bar_to_the_right() {
        let b = on(Surface::Phone, 780.0, 360.0);
        assert_eq!(b.words(1.0), "bars top 30, right 48");
        let status = (CoverKind::StatusBar, boxed(0.0, 0.0, 780.0, 30.0), true);
        let buttons = (CoverKind::ButtonBar, boxed(732.0, 0.0, 780.0, 360.0), true);
        let keyboard = (CoverKind::Keyboard, boxed(27.0, 162.0, 732.0, 360.0), true);
        let size = vec2(780.0, 360.0);
        assert_eq!(covers(&b, size, 1.0, true), [status, buttons, keyboard]);
        let told = b.insets(size, 1.0, false).0;
        assert_eq!([told.left, told.right], [27.0, 48.0], "the camera strip");
    }

    #[test]
    fn a_size_nobody_read_is_guessed_and_keeps_some_room() {
        let tall = on(Surface::Phone, 412.0, 915.0);
        assert_eq!(tall.words(1.0), "bars guessed 27/48");
        assert_eq!(tall.keyboard, 915.0 * 0.44);
        let short = on(Surface::Phone, 700.0, 300.0);
        assert_eq!(short.words(1.0), "bars guessed top 30, right 48");
        assert_eq!(short.keyboard, 300.0 * 0.55);
        assert!(!tall.keyboard_read && !short.keyboard_read);

        let tablet = on(Surface::Tablet, 753.0, 1205.0);
        assert_eq!(tablet.words(1.0), "bars guessed 24/48");
        assert_eq!(tablet.keyboard, 300.0);
        assert_eq!(on(Surface::Tablet, 800.0, 400.0).keyboard, 400.0 * 0.55);
    }

    #[test]
    fn the_app_is_told_the_larger_of_the_bar_and_the_keyboard() {
        let b = on(Surface::Phone, 360.0, 780.0);
        let sides = |zoom, up| {
            let m = b.insets(vec2(360.0, 780.0), zoom, up).0;
            [m.top, m.bottom]
        };
        assert_eq!(sides(1.0, false), [27.0, 48.0]);
        assert_eq!(sides(1.0, true), [27.0, 342.0]);
        assert_eq!(sides(1.25, false), [21.6, 38.4], "a zoomed app's points");
    }

    #[test]
    fn a_tiny_window_is_left_no_less_than_nothing() {
        let size = vec2(60.0, 40.0);
        let window = Rect::from_min_size(Pos2::ZERO, size);
        for up in [false, true] {
            let left = window - on(Surface::Phone, 60.0, 40.0).insets(size, 1.0, up);
            assert!(left.width() >= 0.0 && left.height() >= 0.0, "{left:?}");
        }
    }

    #[test]
    fn a_window_of_the_apps_own_has_no_bars() {
        for surface in [None, Some(Surface::Mac), Some(Surface::Windows)] {
            assert_eq!(bars(surface, vec2(360.0, 780.0)), None, "{surface:?}");
        }
    }
}
