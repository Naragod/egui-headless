//! Controls too small and too close together for a finger. A small one with clear space round
//! it is easy to hit, so size alone is no fault.

use super::flags::{Kind, flag};
use super::grid::Grid;
use super::words::words;
use super::{Flag, Scene, Widget};
use crate::protocol::Severity;
use egui::{Pos2, Rect, Vec2};

/// The least side of a target, in dp, and the circle its middle is judged by when it is less
/// (WCAG 2.5.8).
const LEAST: f32 = 24.0;
/// The side Android asks for, in dp.
const ANDROID: f32 = 48.0;
/// Meeting by this many dp or less is none: rows stacked at just the least size only touch.
const SLACK: f32 = 0.5;

/// `dp` is how many dp a point is, on a run that a finger alone acts on.
pub(super) fn small_targets(s: &Scene, dp: Option<f32>) -> Vec<Flag> {
    let Some(dp) = dp else {
        return Vec::new();
    };
    let targets: Vec<Target> = s
        .widgets
        .iter()
        .filter(|w| is_target(w))
        .map(|widget| Target {
            widget,
            rect: Rect::from_min_size(
                (widget.shown.min.to_vec2() * dp).to_pos2(),
                widget.shown.size() * dp,
            ),
        })
        .collect();
    let screen = Rect::from_min_size(Pos2::ZERO, s.size * dp);
    let grid = Grid::new(screen, targets.iter().map(|t| t.grown()));
    targets
        .iter()
        .filter(|t| t.side() < ANDROID - SLACK && t.widget.shows_whole())
        .filter_map(|t| {
            let near = |o: &&Target| {
                !std::ptr::eq(t.widget, o.widget)
                    && t.widget.same_layer(o.widget)
                    && !t.holds(o)
                    && !o.holds(t)
            };
            let others: Vec<&Target> = grid
                .over(t.grown())
                .map(|i| &targets[i])
                .filter(near)
                .collect();
            too_close(t, &others)
        })
        .collect()
}

/// A control and its box in dp.
struct Target<'a> {
    widget: &'a Widget,
    rect: Rect,
}

impl Target<'_> {
    fn side(&self) -> f32 {
        self.rect.width().min(self.rect.height())
    }

    fn is_tiny(&self) -> bool {
        self.side() < LEAST - SLACK
    }

    /// Its box, made as large as Android asks for round its middle.
    fn grown(&self) -> Rect {
        let size = self.rect.size().max(Vec2::splat(ANDROID));
        Rect::from_center_size(self.rect.center(), size)
    }

    /// `other` sits in it, like an edit button in a row that takes clicks.
    fn holds(&self, other: &Self) -> bool {
        self.rect.expand(1.0).contains_rect(other.rect)
    }

    /// The least circle on its middle meets `other`, or the circle of another tiny one.
    fn crowds(&self, other: &Self) -> bool {
        let middle = self.rect.center();
        let meets_box = other.rect.distance_to_pos(middle) < LEAST / 2.0 - SLACK;
        let meets_circle = other.is_tiny() && other.rect.center().distance(middle) < LEAST - SLACK;
        meets_box || meets_circle
    }
}

fn too_close(t: &Target, others: &[&Target]) -> Option<Flag> {
    let crowds = t.is_tiny() && others.iter().any(|o| t.crowds(o));
    let meets = || {
        let grown = t.grown();
        others
            .iter()
            .any(|o| grown.intersect(o.grown()).size().min_elem() > SLACK)
    };
    let (severity, what) = match crowds {
        true => (
            Severity::Warn,
            "too small for a finger: below 24 dp, with another control too close",
        ),
        false if meets() => (
            Severity::Note,
            "small for a finger: below 48 dp, with another control close by",
        ),
        false => return None,
    };
    let w = t.widget;
    let who = format!(
        "{} \"{}\" {:.0}x{:.0}",
        w.r#ref,
        words(&w.name),
        t.rect.width(),
        t.rect.height()
    );
    let detail = format!("{who} is {what}");
    let refs = vec![w.r#ref.clone()];
    Some(flag(severity, Kind::SmallTarget, detail, refs).folding(what, who))
}

/// A live control a finger aims at. A link sits in a line of words, whose height sets its own.
fn is_target(w: &Widget) -> bool {
    let acts = w.clickable || w.role == "slider";
    let live = !w.hidden && !w.unpainted && !w.covered && !w.is_disabled();
    let other = w.is_scrollbar() || w.is_window() || w.role == "link";
    acts && live && !other && w.shown.is_positive()
}

impl Widget {
    /// No list or window edge cuts it.
    pub(crate) fn shows_whole(&self) -> bool {
        self.shown.expand(SLACK).contains_rect(self.rect)
    }
}
