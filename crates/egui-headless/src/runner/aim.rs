//! Where an act lands: a ref or a point as a place on the window, or why it cannot land there.

use super::reply::bad_request;
use super::{Runner, Turn};
use crate::protocol::{DEFAULT_MAX_MS, ErrorKind, Reply, Target};
use crate::scene::{self, Cover, CoverKind, Scene, Widget, called};
use crate::surface::Pointer;
use egui::{LayerId, Order, Pos2};
use serde_json::json;

/// What the pointer goes to a ref for, which decides what may lie over it there.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Aim {
    /// To press: the click has to be the widget's own.
    Press,
    /// To rest: a tooltip over the widget closes as the pointer moves away.
    Hover,
    /// To turn the wheel or let go: egui looks for what is under the pointer, whatever would
    /// take a click there.
    Over,
}

impl<A: eframe::App> Runner<A> {
    /// A point from the agent, inside the window. This refuses infinity and NaN too.
    pub(super) fn point(&self, id: u64, [x, y]: [f32; 2]) -> Result<Pos2, Reply> {
        let at = egui::pos2(x, y);
        if !self.window().contains(at) {
            return Err(bad_request(
                id,
                format!(
                    "point {x},{y} is outside the {:.0}x{:.0} window",
                    self.window().width(),
                    self.window().height()
                ),
            ));
        }
        Ok(at)
    }

    /// Where a press lands.
    pub(super) fn locate(&mut self, id: u64, target: &Target) -> Result<Pos2, Reply> {
        self.locate_for(id, target, Aim::Press)
    }

    /// Where a wheel turns, or a drag or swipe ends.
    pub(super) fn locate_over(&mut self, id: u64, target: &Target) -> Result<Pos2, Reply> {
        self.locate_for(id, target, Aim::Over)
    }

    pub(super) fn locate_for(&mut self, id: u64, target: &Target, aim: Aim) -> Result<Pos2, Reply> {
        match target {
            Target::Point(point) => {
                let at = self.point(id, *point)?;
                self.clear(id, aim, &[at], || format!("point {},{}", at.x, at.y))
            }
            Target::Ref(r) => self.aim(id, r, aim),
        }
    }

    /// The first of `points` a phone's bars and keyboard leave to the app. When they leave
    /// none, a press is refused, as the phone would keep it; where their size is a guess it
    /// goes to the first with a note. A swipe that ends on a cover stays with the app, so
    /// nothing but a press is held to this.
    pub(super) fn clear(
        &mut self,
        id: u64,
        aim: Aim,
        points: &[Pos2],
        what: impl Fn() -> String,
    ) -> Result<Pos2, Reply> {
        let covers = &self.latest.covers;
        let cover = match aim {
            Aim::Press => scene::blocker(covers, points),
            Aim::Hover | Aim::Over => return Ok(points[0]),
        };
        let Some(cover) = cover else {
            let free = |at: &&Pos2| scene::over(covers, **at).is_none();
            return Ok(*points.iter().find(free).unwrap_or(&points[0]));
        };
        if cover.read {
            return Err(kept(id, &what(), cover));
        }
        let note = format!(
            "note: {} lies under the {} ({}), a guessed size; the device may keep a touch there",
            what(),
            cover.kind.name(),
            span(cover)
        );
        self.turn.notes.push(note);
        Ok(points[0])
    }

    /// Where a click lands. A click on a disabled widget's ref is refused, as it would do
    /// nothing, so its reply never reads as though it acted.
    pub(super) fn locate_click(&mut self, id: u64, target: &Target) -> Result<Pos2, Reply> {
        if let Target::Ref(r) = target {
            let w = self.resolve(id, r)?;
            if w.is_disabled() {
                return Err(disabled(id, r, &w));
            }
        }
        self.locate(id, target)
    }

    /// Where the pointer goes for ref `r`: inside the part of its widget that shows, clear of
    /// any window or popup on top of it, and of any widget on its layer that egui would hand a
    /// click to instead.
    fn aim(&mut self, id: u64, r: &str, aim: Aim) -> Result<Pos2, Reply> {
        let w = self.resolve(id, r)?;
        let shown = w.shown.intersect(self.window());
        if w.hidden || !shown.is_positive() {
            let way_out = match scene::waits_on_keyboard(&self.latest, &w) {
                true => "press BrowserBack to close the keyboard, or scroll",
                false => "scroll or resize first",
            };
            return Err(out_of_view(id, r, &w, way_out));
        }
        let what = || format!("{r} {}", called(&w));
        let Some(layer) = w.layer else {
            return self.clear(id, aim, &[shown.center()], what);
        };
        let on_top = |at: Pos2| self.ctx.layer_id_at(at).unwrap_or_else(LayerId::background);
        let points = scene::aim_points(shown);
        let past_tooltips = aim == Aim::Hover;
        let clear = |top: LayerId| top == layer || (past_tooltips && top.order == Order::Tooltip);
        let on_layer: Vec<Pos2> = points.into_iter().filter(|at| clear(on_top(*at))).collect();
        if on_layer.is_empty() {
            return Err(covered(id, r, &w, on_top(shown.center()), &self.latest));
        }
        let taker = |at: &Pos2| click_taker(&self.latest, &w, *at);
        let own: Vec<Pos2> = on_layer
            .iter()
            .copied()
            .filter(|at| taker(at).is_none())
            .collect();
        match own.is_empty() {
            false => self.clear(id, aim, &own, what),
            true if aim == Aim::Over => Ok(on_layer[0]),
            true => Err(caught(id, r, &w, taker(&on_layer[0]))),
        }
    }

    /// The text field a ref names on the current frame, with the ref.
    pub(super) fn field_named(&self, target: &Target) -> Option<(String, Widget)> {
        let Target::Ref(r) = target else {
            return None;
        };
        let w = self
            .latest
            .widget(r)
            .filter(|w| w.role.ends_with("input"))?;
        Some((r.clone(), w.clone()))
    }

    pub(super) fn has_focus(&self, w: &Widget) -> bool {
        self.ctx
            .memory(|m| m.focused())
            .is_some_and(|f| f.value() == w.id)
    }

    /// A ref acts on the widget it named at the last read, if that widget still shows the same
    /// role and words on the current frame. A ref no reply has printed may come from an
    /// earlier run, so it is met first.
    pub(super) fn resolve(&mut self, id: u64, r: &str) -> Result<Widget, Reply> {
        if !self.printed.contains(r) {
            self.meet(id, r)?;
        }
        let Some(was) = self.known_refs.get(r).cloned() else {
            return Err(unknown_ref(id, r));
        };
        self.step_if_due();
        let here = self.latest.widget(r);
        let Some(w) = here.filter(|w| same_widget(w, &was)) else {
            return Err(ref_gone(id, r, &was, here, &self.latest));
        };
        Ok(w.clone())
    }

    /// Looks for a ref no reply has printed, waiting once a request for the app to settle. The
    /// widget it names is noted for the reply; one that only its order tells apart is refused,
    /// as in another run its ref may have named its twin.
    fn meet(&mut self, id: u64, r: &str) -> Result<(), Reply> {
        self.step_if_due();
        if self.latest.widget(r).is_none() && !self.turn.looked {
            self.settle(DEFAULT_MAX_MS);
            // What the app drew on its own is not what the act changed.
            self.turn = Turn {
                before: self.turn.before.is_some().then(|| self.latest.clone()),
                strangers: std::mem::take(&mut self.turn.strangers),
                notes: std::mem::take(&mut self.turn.notes),
                looked: true,
                ..Turn::default()
            };
        }
        let Some(w) = self.latest.widget(r).cloned() else {
            self.turn.strangers.push((r.to_owned(), None));
            return Ok(());
        };
        if w.by_order {
            self.turn.strangers.push((r.to_owned(), None));
            return Err(unsure_ref(id, r, &w));
        }
        let note = format!(
            "note: this run had not shown {r} yet; here it is {}",
            scene::at_a_glance(&w)
        );
        if !self.turn.strangers.iter().any(|(s, _)| s == r) {
            self.turn.strangers.push((r.to_owned(), Some(note)));
        }
        self.known_refs.insert(r.to_owned(), w);
        Ok(())
    }
}

/// Whether a widget is still the one a ref named: the same role and words, or for an id the
/// app chose, the same role and id, whatever its words now.
fn same_widget(w: &Widget, was: &Widget) -> bool {
    let named = w.named_id && was.named_id && w.id == was.id;
    w.role == was.role && (w.name == was.name || named)
}

fn unknown_ref(id: u64, r: &str) -> Reply {
    bad_request(
        id,
        format!("no recent scene has shown ref {r}; read the scene and use a ref from it"),
    )
}

fn unsure_ref(id: u64, r: &str, w: &Widget) -> Reply {
    bad_request(
        id,
        format!(
            "{r} is {} here, one of several alike that only their order tells apart, and this run had not shown it, so it may be another one. Read the screen first",
            called(w)
        ),
    )
}

fn out_of_view(id: u64, r: &str, w: &Widget, way_out: &str) -> Reply {
    bad_request(id, format!("{r} {} is out of view; {way_out}", called(w)))
}

fn disabled(id: u64, r: &str, w: &Widget) -> Reply {
    bad_request(
        id,
        format!(
            "{r} {} is disabled, so a click would do nothing; none was sent. Enable it first, or read the screen for why it is off",
            called(w)
        ),
    )
}

/// A click or tap on text field `r` at `at` left it without focus, so typing went nowhere: say
/// what shows of it, or that it takes no input.
pub(super) fn no_focus(id: u64, r: &str, w: &Widget, at: Pos2, with: Pointer) -> Reply {
    let press = match with {
        Pointer::Mouse => "click",
        Pointer::Finger => "tap",
    };
    let why = match (w.is_disabled(), w.shown == w.rect) {
        (true, _) => "It is disabled.".to_owned(),
        (false, false) => format!(
            "Only y{:.0}-{:.0} of its y{:.0}-{:.0} shows, cut by its list or panel; scroll it into view and type again.",
            w.shown.min.y, w.shown.max.y, w.rect.min.y, w.rect.max.y
        ),
        (false, true) => {
            "It shows whole, so it takes no typing, like a read-only field.".to_owned()
        }
    };
    bad_request(
        id,
        format!(
            "{r} {} took no focus from a {press} at {:.0},{:.0}, so nothing was typed. {why}",
            called(w),
            at.x,
            at.y
        ),
    )
}

/// Ref `r` lies under another layer at every point tried: a window or a popup.
fn covered(id: u64, r: &str, w: &Widget, top: LayerId, now: &Scene) -> Reply {
    let over = now
        .widgets
        .iter()
        .find(|o| o.role == "window" && o.layer == Some(top))
        .map_or("a window or popup".to_owned(), |o| {
            format!("{} ({})", called(o), o.r#ref)
        });
    bad_request(
        id,
        format!(
            "{r} {} is covered by {over}; a click there would land on it. Move or close it first.",
            called(w)
        ),
    )
}

/// The device keeps a touch on `what` for its own `cover`.
fn kept(id: u64, what: &str, cover: &Cover) -> Reply {
    let (taker, way_out) = match cover.kind {
        CoverKind::Keyboard => ("keyboard", "Press BrowserBack to close it, or scroll."),
        CoverKind::StatusBar | CoverKind::ButtonBar => (
            "bar",
            "Scroll it clear; if it cannot scroll, the app draws under the bar.",
        ),
    };
    bad_request(
        id,
        format!(
            "{what} lies under the {} ({}). The phone gives this touch to the {taker}, so none was sent. {way_out}",
            cover.kind.name(),
            span(cover)
        ),
    )
}

/// The part of the window's height a cover takes, or of its width for a bar that stands.
fn span(cover: &Cover) -> String {
    let r = cover.rect;
    match cover.is_upright() {
        true => format!("x{:.0}-{:.0}", r.min.x, r.max.x),
        false => format!("y{:.0}-{:.0}", r.min.y, r.max.y),
    }
}

/// The widget egui hands a click at `at` to instead of `w`: one on its layer, added after it,
/// that takes clicks and holds the point, like a control or words the reader may select.
fn click_taker<'a>(now: &'a Scene, w: &Widget, at: Pos2) -> Option<&'a Widget> {
    let takes = |o: &Widget| o.clickable || o.takes_click;
    now.widgets
        .iter()
        .filter(|o| takes(o) && !o.hidden && !o.is_disabled() && o.layer == w.layer)
        .filter(|o| o.hit_order.zip(w.hit_order).is_some_and(|(a, b)| a > b))
        .filter(|o| o.shown.contains(at))
        .max_by_key(|o| o.hit_order)
}

/// Ref `r` lies under a widget that takes the click at every point tried. When that widget
/// lies inside `r`, `r` names a list or another box that holds what takes the clicks.
fn caught(id: u64, r: &str, w: &Widget, taker: Option<&Widget>) -> Reply {
    let holds =
        |o: &&Widget| o.rect.area() < w.rect.area() && w.rect.expand(1.0).contains_rect(o.rect);
    if let Some(o) = taker.filter(holds) {
        return bad_request(
            id,
            format!(
                "{r} {} names a list or other box whose rows take the click at every point tried, like {} {}; a click there would land on a row, not on {r}. To act on a row, click a row in it",
                called(w),
                o.r#ref,
                called(o)
            ),
        );
    }
    let by = taker.map_or("another widget".to_owned(), |o| {
        let drawn = match o.unpainted {
            true => ", which draws nothing",
            false => "",
        };
        format!("{} {}{drawn}", o.r#ref, called(o))
    });
    bad_request(
        id,
        format!(
            "{r} {} lies under {by}, added later on its layer, so it takes the click at every point tried. A click there would land on it, not on {r}.",
            called(w)
        ),
    )
}

/// Why ref `r` no longer acts: what it was, what it names now, and the refs that show its
/// role and words on the frame `now`.
fn ref_gone(id: u64, r: &str, was: &Widget, here: Option<&Widget>, now: &Scene) -> Reply {
    let same: Vec<String> = now
        .widgets
        .iter()
        .filter(|w| same_widget(w, was))
        .map(|w| w.r#ref.clone())
        .collect();
    let names = here.map_or("nothing".to_owned(), called);
    let listed = match same.is_empty() {
        true => "none".to_owned(),
        false => same.join(", "),
    };
    let text = format!(
        "{r} was {} and now names {names}. Refs with the same words: {listed}. Read the scene again.",
        called(was),
    );
    Reply {
        data: Some(json!({ "same_words": same })),
        ..Reply::err(id, ErrorKind::RefGone, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::reads::tests::label;

    #[test]
    fn a_ref_under_an_app_id_still_acts_once_its_words_change() {
        let was = label("Atrás", 10.0);
        let now = label("Back", 10.0);
        assert!(!same_widget(&now, &was), "words alone name it");
        let named = |w: Widget| Widget {
            id: 7,
            named_id: true,
            ..w
        };
        assert!(same_widget(&named(now.clone()), &named(was.clone())));
        let other = Widget {
            id: 8,
            ..named(now)
        };
        assert!(!same_widget(&other, &named(was)), "another widget");
    }

    #[test]
    fn a_refusal_stays_on_one_line_whatever_the_widgets_words_hold() {
        let w = Widget {
            r#ref: "w1".into(),
            ..label("Pay \"rent\"\nnow", 10.0)
        };
        let at = Pos2::ZERO;
        for refused in [
            out_of_view(1, "w1", &w, "scroll"),
            disabled(1, "w1", &w),
            no_focus(1, "w1", &w, at, Pointer::Mouse),
            caught(1, "w1", &w, Some(&w)),
        ] {
            let text = refused.text;
            assert_eq!(text.lines().count(), 1, "{text}");
            assert!(text.contains(r#"label "Pay \"rent\"\nnow""#), "{text}");
        }
    }
}
