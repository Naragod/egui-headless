//! What a scroll moved: how each scroll area stands before and after, in words and as data.

use super::json::{rect, round};
use super::words::words;
use super::{Scene, Viewport, Widget, pointer_layers};
use egui::{Pos2, Rect, Vec2, WidgetRect, scroll_area};
use serde::Deserialize;
use serde_json::{Value, json};

/// A move or room under this many points is none: a layout may leave a list a hair too tall.
const LEAST: f32 = 0.5;
/// The most lists a line names before it counts the rest.
const NAMED: usize = 5;

/// How a scroll area stands.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ScrollPlace {
    pub id: egui::Id,
    /// The box it shows its content through, whether or not all of it is in view.
    pub area: Rect,
    /// How far it is scrolled.
    pub offset: Vec2,
    /// The farthest it scrolls; zero or less along an axis with no room.
    pub most: Vec2,
    /// The ids of the scroll areas it sits in.
    pub within: Vec<egui::Id>,
    /// The wheel can turn it: it is enabled, and no modal lies over it.
    pub turns: bool,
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
    Some(places_and_bars(ctx)?.0)
}

type Bars = Vec<Option<WidgetRect>>;

fn places_and_bars(ctx: &egui::Context) -> Option<(Vec<ScrollPlace>, Bars)> {
    let states = super::capture::scroll_states(ctx).into_iter();
    let mut places = states
        .map(|(id, _, state)| place(id, &state))
        .collect::<Option<Vec<_>>>()?;
    places.sort_by(|a, b| {
        let (at, other) = (a.area.min, b.area.min);
        at.y.total_cmp(&other.y)
            .then(at.x.total_cmp(&other.x))
            .then(a.id.value().cmp(&b.id.value()))
    });
    let bars: Bars = places.iter().map(|p| bar(ctx, p.id)).collect();
    let within: Vec<Vec<egui::Id>> = places
        .iter()
        .zip(&bars)
        .map(|(p, bar)| holders(ctx, (p.area, bar.as_ref()), &places, &bars))
        .zip(&places)
        .map(|(round, p)| round.into_iter().filter(|id| *id != p.id).collect())
        .collect();
    let pointer = pointer_layers(ctx);
    for ((p, bar), within) in places.iter_mut().zip(&bars).zip(within) {
        p.within = within;
        p.turns = bar
            .as_ref()
            .is_none_or(|b| b.enabled && pointer.modal_over(b.layer_id).is_none());
    }
    Some((places, bars))
}

/// The scroll areas `w` sits in, the innermost first, in view or not. Call it outside any
/// `Context` closure.
pub(crate) fn lists_round(ctx: &egui::Context, w: &Widget) -> Vec<egui::Id> {
    let Some((places, bars)) = places_and_bars(ctx) else {
        return Vec::new();
    };
    let own = ctx.viewport(|v| {
        let mut all = v.prev_pass.widgets.layers().flat_map(|(_, on)| on);
        all.find(|r| r.id.value() == w.id).copied()
    });
    let round = holders(ctx, (w.rect, own.as_ref()), &places, &bars);
    let mut lists: Vec<&ScrollPlace> = places.iter().filter(|p| round.contains(&p.id)).collect();
    lists.sort_by_key(|p| std::cmp::Reverse(p.within.len()));
    lists.iter().map(|p| p.id).collect()
}

fn place(id: egui::Id, state: &scroll_area::State) -> Option<ScrollPlace> {
    let saved: Saved = serde_json::from_value(serde_json::to_value(state).ok()?).ok()?;
    Some(ScrollPlace {
        id,
        area: saved.interact_rect,
        offset: state.unclamped_offset(),
        most: saved.max_offset,
        within: Vec::new(),
        turns: true,
    })
}

/// Scrolls an area to `offset` at its next frame, as a drag of its bar does: one that keeps
/// to its end lets go. Whether egui took it. Call it outside any `Context` closure.
pub(crate) fn set_scroll(ctx: &egui::Context, id: egui::Id, offset: Vec2) -> bool {
    let set = || {
        let mut state = serde_json::to_value(scroll_area::State::load(ctx, id)?).ok()?;
        state["offset"] = serde_json::to_value(offset).ok()?;
        state["offset_target"] = json!([null, null]);
        state["scroll_stuck_to_end"] = json!([false, false]);
        serde_json::from_value::<scroll_area::State>(state).ok()
    };
    let Some(state) = set() else {
        return false;
    };
    state.store(ctx, id);
    true
}

fn widget(ctx: &egui::Context, id: egui::Id) -> Option<WidgetRect> {
    ctx.viewport(|v| v.prev_pass.widgets.get(id).copied())
}

/// A scroll bar of the area, when it draws one. egui names a bar after its area and its axis,
/// and puts it in the `Ui` the area sits in, which no other box of the area tells.
fn bar(ctx: &egui::Context, area: egui::Id) -> Option<WidgetRect> {
    [1_usize, 0]
        .iter()
        .find_map(|axis| widget(ctx, area.with(axis)))
}

/// The ids of the scroll areas round `part`, itself too when it is one. `own`, a list's bar or
/// a control's box, tells the `Ui`s around it, and one of them is a holder's content: it sits
/// beside the holder's own bar and shows in the holder's box. With none to tell, a holder is
/// one whose content box spans `part`.
fn holders(
    ctx: &egui::Context,
    (part, own): (Rect, Option<&WidgetRect>),
    all: &[ScrollPlace],
    bars: &[Option<WidgetRect>],
) -> Vec<egui::Id> {
    let above = |w: &WidgetRect| widget(ctx, w.parent_id).filter(|up| up.id != w.id);
    let around: Vec<WidgetRect> = std::iter::successors(own.and_then(above), above)
        .take_while(|up| own.is_some_and(|b| b.layer_id == up.layer_id))
        .collect();
    let holds = |(h, its): &(&ScrollPlace, &Option<WidgetRect>)| match (own, its) {
        (Some(_), Some(its)) => around
            .iter()
            .any(|up| up.parent_id == its.parent_id && h.shows_in_it(up.interact_rect)),
        _ => h.content().expand(1.0).contains_rect(part),
    };
    all.iter()
        .zip(bars)
        .filter(|(h, _)| h.scrolls_at_all())
        .filter(holds)
        .map(|(h, _)| h.id)
        .collect()
}

impl ScrollPlace {
    pub(crate) fn scrolls(&self, axis: usize) -> bool {
        self.most[axis] >= LEAST
    }

    fn scrolls_at_all(&self) -> bool {
        self.scrolls(0) || self.scrolls(1)
    }

    /// Whether `part` lies in its box along each axis it scrolls: it clips no other.
    fn shows_in_it(&self, part: Rect) -> bool {
        let area = self.area.expand(1.0);
        let fits = |axis: usize| {
            !self.scrolls(axis)
                || (area.min[axis] <= part.min[axis] && part.max[axis] <= area.max[axis])
        };
        fits(0) && fits(1)
    }

    /// How much lies above it and to its left.
    pub(super) fn past(&self) -> Vec2 {
        self.offset.clamp(Vec2::ZERO, self.most.max(Vec2::ZERO))
    }

    /// How much lies below it and to its right.
    pub(super) fn to_go(&self) -> Vec2 {
        self.most.max(Vec2::ZERO) - self.past()
    }

    /// The whole content's box.
    fn content(&self) -> Rect {
        let size = self.area.size() + self.most.max(Vec2::ZERO);
        Rect::from_min_size(self.area.min - self.offset, size)
    }

    /// Whether `v` may be this area as the scene found it: it shows inside this one's box, and
    /// its content is as long along each axis this one scrolls.
    fn is(&self, v: &Viewport) -> bool {
        let content = self.content().size();
        let as_long = |axis: usize| {
            !self.scrolls(axis) || (v.content.size()[axis] - content[axis]).abs() < 2.0
        };
        self.scrolls_at_all()
            && self.area.expand(1.0).contains_rect(v.rect)
            && as_long(0)
            && as_long(1)
    }

    /// The one of `places` that `v` is; of those that fit alike, the smallest, for a list lies
    /// in the box of the list around it too.
    pub(crate) fn of<'a>(v: &Viewport, places: &'a [Self]) -> Option<&'a Self> {
        let fit = places.iter().filter(|p| p.is(v));
        fit.min_by(|a, b| a.area.area().total_cmp(&b.area.area()))
    }

    /// Its box in the scene; of lists that fit alike, the one that shows most.
    fn view<'a>(&self, s: &'a Scene) -> Option<&'a Viewport> {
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
}

/// What moved between two looks at one screen's scroll areas.
pub(crate) struct Scrolled {
    lists: Vec<List>,
}

/// A scroll area that moved, or one in view with room to.
struct List {
    now: ScrollPlace,
    moved: Vec2,
    /// The part of it in view.
    shown: Option<Rect>,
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
        let held = after
            .iter()
            .filter(|h| now.within.contains(&h.id))
            .fold(now.area.intersect(screen), |shown, h| {
                shown.intersect(h.area)
            });
        let lost = match now.within.is_empty() {
            true => (now.area.max - screen.max).max(Vec2::ZERO),
            false => Vec2::ZERO,
        };
        let shown = view.map_or(held, |v| now.shown_by(v, held));
        List {
            now: now.clone(),
            // A list pulled past its end springs back, and that moves no row for good.
            moved: was.map_or(Vec2::ZERO, |was| now.past() - was.past()),
            shown: Some(shown).filter(Rect::is_positive),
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
            return "no list moved; none in view can scroll".to_owned();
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
                "rect": l.shown.map(rect),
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
        self.shown.is_some() && self.now.turns && self.now.scrolls_at_all()
    }

    /// Its place as a row gives one: `the list at y32-472 @8-115`.
    fn name(&self) -> String {
        let Some(r) = self.shown else {
            return "a list now out of view".to_owned();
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
