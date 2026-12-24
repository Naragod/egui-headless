//! What a device lays over the app's window: its bars, and its keyboard while it is up.

use egui::{Pos2, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoverKind {
    Keyboard,
    StatusBar,
    ButtonBar,
}

impl CoverKind {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Keyboard => "keyboard",
            Self::StatusBar => "status bar",
            Self::ButtonBar => "button bar",
        }
    }
}

/// A part of the window the device keeps for itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cover {
    pub kind: CoverKind,
    /// Its box in the app's points.
    pub rect: Rect,
    /// Its size was read from a device, rather than guessed.
    pub read: bool,
}

impl Cover {
    /// Whether the device takes a touch at `at`. A cover holds its top edge and leaves its
    /// bottom one; every cover but the status bar ends at the window's edge and holds that.
    pub(crate) fn holds(&self, at: Pos2) -> bool {
        let below = self.kind == CoverKind::StatusBar && at.y >= self.rect.max.y;
        self.rect.contains(at) && !below
    }
}

/// The first of `covers` that takes a touch at `at`.
pub(crate) fn over(covers: &[Cover], at: Pos2) -> Option<&Cover> {
    covers.iter().find(|c| c.holds(at))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cover(kind: CoverKind, top: f32, bottom: f32) -> Cover {
        let rect = Rect::from_min_max(egui::pos2(0.0, top), egui::pos2(360.0, bottom));
        Cover {
            kind,
            rect,
            read: true,
        }
    }

    #[test]
    fn a_cover_holds_its_top_edge_and_leaves_its_bottom_one() {
        let covers = [
            cover(CoverKind::Keyboard, 438.0, 780.0),
            cover(CoverKind::StatusBar, 0.0, 27.0),
            cover(CoverKind::ButtonBar, 732.0, 780.0),
        ];
        let kind = |covers: &[Cover], y: f32| over(covers, egui::pos2(100.0, y)).map(|c| c.kind);
        assert_eq!(kind(&covers, 0.0), Some(CoverKind::StatusBar));
        assert_eq!(kind(&covers, 26.9), Some(CoverKind::StatusBar));
        assert_eq!(kind(&covers, 27.0), None);
        assert_eq!(kind(&covers, 437.9), None);
        assert_eq!(kind(&covers, 438.0), Some(CoverKind::Keyboard));
        assert_eq!(kind(&covers, 750.0), Some(CoverKind::Keyboard));
        assert_eq!(kind(&covers[1..], 780.0), Some(CoverKind::ButtonBar));
    }
}
