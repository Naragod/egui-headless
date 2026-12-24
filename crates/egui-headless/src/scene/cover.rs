//! What a device lays over the app's window: its bars, and its keyboard while it is up. Which
//! widgets lie under them, and the flag that names those.

use super::flags::{Kind, flag};
use super::pointer::aim_points;
use super::write::row_groups;
use super::{Flag, Scene, Viewport, Widget, called};
use crate::protocol::Severity;
use egui::{Pos2, Rect};

/// The most widgets a flag names before it counts the rest.
const NAMED: usize = 3;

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

    /// The state of a widget that lies under it.
    pub(super) const fn state(self) -> &'static str {
        match self {
            Self::Keyboard => "under keyboard",
            Self::StatusBar => "under status bar",
            Self::ButtonBar => "under button bar",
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

    /// The button bar of a phone on its side stands along the right edge.
    pub(crate) fn is_upright(&self) -> bool {
        self.kind == CoverKind::ButtonBar && self.rect.min.y <= 0.0
    }

    /// The part of `area` on the free side of it; not positive when there is none.
    fn free_of(&self, area: Rect) -> Rect {
        match self.kind {
            CoverKind::StatusBar => area.with_min_y(area.min.y.max(self.rect.max.y)),
            _ if self.is_upright() => area.with_max_x(area.max.x.min(self.rect.min.x)),
            _ => area.with_max_y(area.max.y.min(self.rect.min.y)),
        }
    }

    /// Whether scrolling `v` to one of its ends brings `row` clear of it, into view.
    fn clears(&self, v: &Viewport, row: Rect) -> bool {
        let free = self.free_of(v.rect);
        match self.kind {
            CoverKind::StatusBar => {
                let down = v.rect.min.y - v.content.min.y;
                v.vertical && free.height() >= row.height() && row.min.y + down >= free.min.y
            }
            _ if self.is_upright() => {
                let left = v.rect.max.x - v.content.max.x;
                v.horizontal && free.width() >= row.width() && row.max.x + left <= free.max.x
            }
            _ => {
                let up = v.rect.max.y - v.content.max.y;
                v.vertical && free.height() >= row.height() && row.max.y + up <= free.max.y
            }
        }
    }
}

/// The first of `covers` that takes a touch at `at`.
pub(crate) fn over(covers: &[Cover], at: Pos2) -> Option<&Cover> {
    covers.iter().find(|c| c.holds(at))
}

/// What takes a touch at every one of `points`; `None` when one is free. The keyboard is named
/// first when it takes any, since it can be closed.
pub(crate) fn blocker<'a>(covers: &'a [Cover], points: &[Pos2]) -> Option<&'a Cover> {
    let takers: Vec<&Cover> = points
        .iter()
        .map(|at| over(covers, *at))
        .collect::<Option<_>>()?;
    let keyboard = takers.iter().find(|c| c.kind == CoverKind::Keyboard);
    keyboard.or(takers.first()).copied()
}

/// What `w` lies under, when a cover takes every point an act would try on it.
pub(super) fn under(covers: &[Cover], w: &Widget) -> Option<CoverKind> {
    if w.hidden || w.unpainted || !w.shown.is_positive() {
        return None;
    }
    // The middle first: it is the first point tried, and most widgets are clear there.
    over(covers, w.shown.center())?;
    blocker(covers, &aim_points(w.shown)).map(|c| c.kind)
}

/// Whether closing the keyboard is what a touch on `w` waits for: it lies under it, or its page
/// made room and cut it out of view there.
pub(crate) fn waits_on_keyboard(s: &Scene, w: &Widget) -> bool {
    let cut = |c: &Cover| is_cut_out(s, w, c);
    !w.covered && (w.under == Some(CoverKind::Keyboard) || keyboard(s).is_some_and(cut))
}

/// Whether `w` is out of view where `cover` lies. One its list scrolled away is not, when the
/// list ends short of the cover.
fn is_cut_out(s: &Scene, w: &Widget, cover: &Cover) -> bool {
    let reaches = |v: &Viewport| v.rect.expand(1.0).intersects(cover.rect);
    w.hidden
        && cover.rect.contains_rect(w.rect)
        && w.viewport.is_none_or(|i| reaches(&s.viewports[i]))
}

/// The part of `window` that no cover takes.
pub(crate) fn free_part(covers: &[Cover], window: Rect) -> Rect {
    covers.iter().fold(window, |free, c| c.free_of(free))
}

fn keyboard(s: &Scene) -> Option<&Cover> {
    s.covers.iter().find(|c| c.kind == CoverKind::Keyboard)
}

/// Where the keyboard starts, like `from y438`, while it is up.
pub(super) fn keyboard_words(s: &Scene) -> Option<String> {
    let cover = keyboard(s)?;
    let guessed = match cover.read {
        true => "",
        false => "guessed ",
    };
    Some(format!("{guessed}from y{:.0}", cover.rect.min.y))
}

/// Which way the keyboard went between two scenes, and how many rows it lies over now.
pub fn keyboard_moved(before: &Scene, after: &Scene) -> Option<String> {
    match (keyboard_words(before), keyboard_words(after)) {
        (Some(_), None) => Some("keyboard down".to_owned()),
        (None, Some(place)) => Some(format!("keyboard up {place}{}", rows_under(after))),
        (Some(was), Some(place)) if was != place => {
            Some(format!("keyboard now {place}{}", rows_under(after)))
        }
        _ => None,
    }
}

fn rows_under(s: &Scene) -> String {
    let lies = |w: &&Widget| w.under == Some(CoverKind::Keyboard);
    let widgets: Vec<&Widget> = s.widgets.iter().filter(lies).collect();
    match row_groups(&widgets).len() {
        0 => String::new(),
        1 => ", over 1 row".to_owned(),
        n => format!(", over {n} rows"),
    }
}

/// One flag for each cover that lies over what the reader would act on, or over words under
/// the status bar. A row a scroll brings clear is no fault.
pub(super) fn under_bars(s: &Scene) -> Vec<Flag> {
    s.covers.iter().filter_map(|c| covers_flag(s, c)).collect()
}

fn covers_flag(s: &Scene, cover: &Cover) -> Option<Flag> {
    let lost: Vec<&Widget> = s.widgets.iter().filter(|w| is_lost(s, w, cover)).collect();
    if lost.is_empty() {
        return None;
    }
    let count = match cover.kind {
        CoverKind::StatusBar => row_groups(&lost).len(),
        CoverKind::Keyboard | CoverKind::ButtonBar => lost.len(),
    };
    let what = match (cover.kind, count) {
        (CoverKind::StatusBar, 1) => "1 row".to_owned(),
        (CoverKind::StatusBar, n) => format!("{n} rows"),
        (_, 1) => "1 control".to_owned(),
        (_, n) => format!("{n} controls"),
    };
    let name = |w: &&Widget| match is_control(w) {
        true => format!("{} {}", w.r#ref, called(w)),
        false => called(w),
    };
    let names: Vec<String> = lost.iter().take(NAMED).map(name).collect();
    let more = match lost.len().saturating_sub(NAMED) {
        0 => String::new(),
        n => format!(", and {n} more"),
    };
    let way_out = match cover.kind {
        CoverKind::Keyboard => "Press BrowserBack to close it, or scroll",
        _ => "Scroll it clear, or keep the page out from under it",
    };
    Some(flag(
        Severity::Note,
        Kind::UnderBars,
        format!(
            "{} covers {what}: {}{more}. {way_out}",
            cover.kind.name(),
            names.join(", ")
        ),
        lost.iter().map(|w| w.r#ref.clone()).collect(),
    ))
}

/// Whether the reader loses `w` to `cover`. The field being typed in always counts, though
/// the page scrolled or cut it out of view under there.
fn is_lost(s: &Scene, w: &Widget, cover: &Cover) -> bool {
    let lies = w.under == Some(cover.kind);
    if w.is_text_input() && w.has_state("focused") {
        return lies || is_cut_out(s, w, cover);
    }
    let words = cover.kind == CoverKind::StatusBar && !w.name.is_empty();
    lies && !w.covered && (is_control(w) || words) && !can_clear(s, w, cover)
}

pub(super) fn is_control(w: &Widget) -> bool {
    let acts = w.clickable || w.is_text_input() || w.is_disabled();
    acts && !w.is_scrollbar() && !w.is_window()
}

/// Whether a scroll brings `w` clear of `cover`: of the scroll area it sits in, or of one that
/// holds that one.
fn can_clear(s: &Scene, w: &Widget, cover: &Cover) -> bool {
    let Some(inner) = w.viewport.map(|i| &s.viewports[i]) else {
        return false;
    };
    let holds = |v: &&Viewport| {
        std::ptr::eq(*v, inner)
            || (v.container == inner.container && v.content.contains_rect(inner.rect))
    };
    let around = s.viewports.iter().filter(holds);
    around.into_iter().any(|v| cover.clears(v, w.rect))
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
            cover(CoverKind::StatusBar, 0.0, 27.0),
            cover(CoverKind::ButtonBar, 732.0, 780.0),
            cover(CoverKind::Keyboard, 438.0, 780.0),
        ];
        let kind = |covers: &[Cover], y: f32| over(covers, egui::pos2(100.0, y)).map(|c| c.kind);
        assert_eq!(kind(&covers, 0.0), Some(CoverKind::StatusBar));
        assert_eq!(kind(&covers, 26.9), Some(CoverKind::StatusBar));
        assert_eq!(kind(&covers, 27.0), None);
        assert_eq!(kind(&covers, 437.9), None);
        assert_eq!(kind(&covers, 438.0), Some(CoverKind::Keyboard));
        assert_eq!(kind(&covers, 731.9), Some(CoverKind::Keyboard));
        assert_eq!(kind(&covers, 780.0), Some(CoverKind::ButtonBar));
    }

    #[test]
    fn a_button_bar_alone_stands_upright() {
        let tall = cover(CoverKind::Keyboard, 100.0, 780.0);
        assert!(!tall.is_upright(), "taller than wide, and still flat");
        assert!(!cover(CoverKind::ButtonBar, 732.0, 780.0).is_upright());
        assert!(cover(CoverKind::ButtonBar, 0.0, 780.0).is_upright());
    }

    #[test]
    fn the_keyboard_is_named_when_closing_it_frees_a_point() {
        let covers = [
            cover(CoverKind::ButtonBar, 732.0, 780.0),
            cover(CoverKind::Keyboard, 438.0, 780.0),
        ];
        let kind = |ys: &[f32]| {
            let points: Vec<Pos2> = ys.iter().map(|y| egui::pos2(100.0, *y)).collect();
            blocker(&covers, &points).map(|c| c.kind)
        };
        assert_eq!(kind(&[740.0, 720.0]), Some(CoverKind::Keyboard));
        assert_eq!(kind(&[740.0, 760.0]), Some(CoverKind::ButtonBar));
        assert_eq!(kind(&[740.0, 720.0, 430.0]), None);
        assert_eq!(kind(&[]), None);
    }
}
