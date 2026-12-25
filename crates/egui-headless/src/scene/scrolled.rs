//! What a scroll moved: how each scroll area stands before and after, in words and as data.

use super::json::{rect, round};
use super::words::words;
use super::{Scene, Viewport};
use egui::{Pos2, Rect, Vec2, scroll_area};
use serde::Deserialize;
use serde_json::{Value, json};

/// A move or room under this many points is none: a layout may leave a list a hair too tall.
const LEAST: f32 = 0.5;
/// The most lists a line names before it counts the rest.
const NAMED: usize = 5;

/// How a scroll area stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScrollPlace {
    pub id: u64,
    /// The box it shows its content through, whether or not all of it is in view.
    pub area: Rect,
    /// How far it is scrolled.
    pub offset: Vec2,
    /// The farthest it scrolls; zero or less along an axis with no room.
    pub most: Vec2,
}

/// What egui saves of a scroll area's state and tells no other way.
#[derive(Deserialize)]
struct Saved {
    max_offset: Vec2,
    interact_rect: Rect,
}

/// Every scroll area of the pass that just ended, top to bottom then left to right; `None`
/// from an egui that no longer saves what this reads. Call it outside any `Context` closure.
pub(crate) fn scroll_places(ctx: &egui::Context) -> Option<Vec<ScrollPlace>> {
    let states = super::capture::scroll_states(ctx).into_iter();
    let mut places = states
        .map(|(id, _, state)| place(id, &state))
        .collect::<Option<Vec<_>>>()?;
    places.sort_by(|a, b| {
        let (at, other) = (a.area.min, b.area.min);
        at.y.total_cmp(&other.y)
            .then(at.x.total_cmp(&other.x))
            .then(a.id.cmp(&b.id))
    });
    Some(places)
}

fn place(id: egui::Id, state: &scroll_area::State) -> Option<ScrollPlace> {
    let saved: Saved = serde_json::from_value(serde_json::to_value(state).ok()?).ok()?;
    Some(ScrollPlace {
        id: id.value(),
        area: saved.interact_rect,
        offset: state.unclamped_offset(),
        most: saved.max_offset,
    })
}

impl ScrollPlace {
    fn scrolls(&self, axis: usize) -> bool {
        self.most[axis] >= LEAST
    }

    /// How much lies above it and to its left.
    pub(super) fn past(self) -> Vec2 {
        self.offset.clamp(Vec2::ZERO, self.most.max(Vec2::ZERO))
    }

    /// How much lies below it and to its right.
    pub(super) fn to_go(self) -> Vec2 {
        self.most.max(Vec2::ZERO) - self.past()
    }

    /// The whole content's box.
    fn content(&self) -> Rect {
        let size = self.area.size() + self.most.max(Vec2::ZERO);
        Rect::from_min_size(self.area.min - self.offset, size)
    }

    /// Whether `v` is this area as the scene found it: it shows inside this one's box, and its
    /// content is as long along each axis this one scrolls.
    pub(super) fn is(&self, v: &Viewport) -> bool {
        let content = self.content().size();
        let as_long = |axis: usize| {
            !self.scrolls(axis) || (v.content.size()[axis] - content[axis]).abs() < 2.0
        };
        self.area.expand(1.0).contains_rect(v.rect) && as_long(0) && as_long(1)
    }

    /// Its box in the scene; of lists that fit alike, the one that shows most.
    fn view<'a>(&self, s: &'a Scene) -> Option<&'a Viewport> {
        if !self.scrolls(0) && !self.scrolls(1) {
            return None;
        }
        let fit = s.viewports.iter().filter(|v| self.is(v));
        fit.max_by(|a, b| a.rect.area().total_cmp(&b.rect.area()))
    }

    /// The part in view, given the scene's box for it and what the lists around it leave of its
    /// own. The scene's ends where the content does, so across the scroll it may be too narrow:
    /// the wheel turns the list beside its rows too.
    fn shown_by(&self, v: &Viewport, held: Rect) -> Rect {
        let mut shown = held;
        if self.scrolls(0) {
            shown.set_left(v.rect.left());
            shown.set_right(v.rect.right());
        }
        if self.scrolls(1) {
            shown.set_top(v.rect.top());
            shown.set_bottom(v.rect.bottom());
        }
        shown
    }

    /// The scroll areas that may hold this one: it lies in their content.
    fn holders<'a>(&'a self, all: &'a [Self]) -> impl Iterator<Item = &'a Self> {
        all.iter()
            .filter(|h| h.id != self.id && h.content().expand(1.0).contains_rect(self.area))
            .filter(|h| h.scrolls(0) || h.scrolls(1))
    }
}

/// What moved between two looks at one screen's scroll areas.
pub(crate) struct Scrolled {
    lists: Vec<List>,
}

/// A scroll area that moved, or one in view with room to.
struct List {
    now: ScrollPlace,
    moved: Vec2,
    /// The part of it in view; empty when none is.
    shown: Rect,
    /// The window it sits in, when that has a name.
    container: String,
    /// How much of its end lies past the window's, where no scroll can bring it.
    lost: Vec2,
}

/// What moved from `before` to `after`, which `s` shows.
pub(crate) fn scrolled(before: &[ScrollPlace], after: &[ScrollPlace], s: &Scene) -> Scrolled {
    let screen = Rect::from_min_size(Pos2::ZERO, s.size);
    let list = |now: &ScrollPlace| {
        let was = before.iter().find(|b| b.id == now.id);
        let view = now.view(s);
        let held = now
            .holders(after)
            .fold(now.area.intersect(screen), |shown, h| {
                shown.intersect(h.area)
            });
        let lost = match now.holders(after).next() {
            Some(_) => Vec2::ZERO,
            None => (now.area.max - screen.max).max(Vec2::ZERO),
        };
        List {
            now: *now,
            moved: was.map_or(Vec2::ZERO, |was| now.offset - was.offset),
            shown: view.map_or(held, |v| now.shown_by(v, held)),
            container: view.map(|v| v.container.clone()).unwrap_or_default(),
            lost,
        }
    };
    let lists = after
        .iter()
        .map(list)
        .filter(|l| l.has_moved() || l.can_move())
        .collect();
    Scrolled { lists }
}

impl Scrolled {
    /// Each list that moved, how far, and how far it can still go that way; or that none did,
    /// and the lists in view.
    pub(crate) fn line(&self) -> String {
        let moved: Vec<String> = self
            .lists
            .iter()
            .filter(|l| l.has_moved())
            .map(|l| format!("{} moved {}", l.name(), l.moves()))
            .collect();
        if !moved.is_empty() {
            return moved.join("; ");
        }
        if self.lists.is_empty() {
            return "no list moved; none in view scrolls".to_owned();
        }
        let mut here: Vec<String> = self.lists.iter().take(NAMED).map(List::stands).collect();
        let rest = self.lists.len() - here.len();
        if rest > 0 {
            here.push(format!("and {rest} more"));
        }
        format!("no list moved; here: {}", here.join("; "))
    }

    /// The same for a script: every list that moved, or is in view with room to.
    pub(crate) fn data(&self) -> Value {
        let lists = self.lists.iter().map(|l| {
            json!({
                "rect": rect(l.shown),
                "moved": pair(l.moved),
                "past": pair(l.now.past()),
                "to_go": pair(l.now.to_go()),
            })
        });
        json!({ "lists": lists.collect::<Vec<_>>() })
    }
}

pub(super) fn pair(v: Vec2) -> [f64; 2] {
    [round(v.x), round(v.y)]
}

impl List {
    fn has_moved(&self) -> bool {
        self.moved.abs().max_elem() >= LEAST
    }

    fn can_move(&self) -> bool {
        self.shown.is_positive() && (self.now.scrolls(0) || self.now.scrolls(1))
    }

    /// Its place as a row gives one: `the list at y32-472 @8-115`.
    fn name(&self) -> String {
        let r = match self.shown.is_positive() {
            true => self.shown,
            false => self.now.area,
        };
        let container = match self.container.is_empty() {
            true => String::new(),
            false => format!(" in \"{}\"", words(&self.container)),
        };
        format!(
            "the list at y{:.0}-{:.0} @{:.0}-{:.0}{container}",
            r.min.y, r.max.y, r.min.x, r.max.x
        )
    }

    /// `380 pt down, 1245 pt to go`, for each way it moved.
    fn moves(&self) -> String {
        let ways = [(1, "down", "up"), (0, "right", "left")];
        let moves: Vec<String> = ways
            .into_iter()
            .filter(|(axis, ..)| self.moved[*axis].abs() >= LEAST)
            .map(|(axis, on, back)| {
                let by = self.moved[axis];
                let (way, end, room, lost) = match by > 0.0 {
                    true => (on, "end", self.now.to_go()[axis], self.lost[axis]),
                    false => (back, "start", self.now.past()[axis], 0.0),
                };
                let rest = match (room < LEAST, lost >= 1.0) {
                    (false, _) => format!("{room:.0} pt to go"),
                    (true, false) => format!("to its {end}"),
                    (true, true) => {
                        format!("to its {end}, though its last {lost:.0} pt lie past the window")
                    }
                };
                format!("{:.0} pt {way}, {rest}", by.abs())
            })
            .collect();
        moves.join(", and ")
    }

    /// Where a list that stood still is, and the room it has each way.
    fn stands(&self) -> String {
        let (past, to_go) = (self.now.past(), self.now.to_go());
        let ways = [(1, "up", "down"), (0, "left", "right")];
        let room: Vec<String> = ways
            .into_iter()
            .filter(|(axis, ..)| self.now.scrolls(*axis))
            .map(|(axis, back, on)| {
                format!("{:.0} pt {back} and {:.0} {on}", past[axis], to_go[axis])
            })
            .collect();
        format!("{}, room for {}", self.name(), room.join(", "))
    }
}
