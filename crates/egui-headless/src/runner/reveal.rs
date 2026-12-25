//! Brings a control into view ahead of an act on it, wherever its lists stand, so a saved run
//! of steps works on a small screen as on a large one.

use super::Runner;
use super::aim::Aim;
use super::reply::{read_reply, with_data};
use crate::protocol::{DEFAULT_MAX_MS, Reply};
use crate::scene::{self, Asked, ScrollPlace, Widget};
use ahash::AHashSet as HashSet;
use egui::{Id, Vec2};
use serde_json::json;
use std::time::{Duration, Instant};

/// How much of its own height a list moves on as it is searched, so a row its edge cuts in
/// one look shows whole in the next.
const PAGE: f32 = 0.8;

impl<A: eframe::App> Runner<A> {
    /// Finds the one control with this very name, down lists that lay out the rows in view
    /// alone too, and scrolls until an act on it lands. It sets how far a list is scrolled, as
    /// the scroll bar does, so it leans on no wheel or finger.
    pub(super) fn reveal(
        &mut self,
        id: u64,
        asked: &Asked,
        aim: Aim,
        max_ms: u64,
    ) -> Result<Reply, Reply> {
        let end = Instant::now() + Duration::from_millis(max_ms);
        self.step_if_due();
        if asked.exact(&self.latest).is_empty() {
            self.look();
        }
        if asked.exact(&self.latest).is_empty() {
            self.search(asked, &mut HashSet::default(), end);
        }
        let found = asked.exact(&self.latest).into_iter().cloned().collect();
        let r = self.the_one(id, asked, found)?;
        if !self.shows_clear(id, &r, aim) {
            self.bring(&r, end);
        }
        self.aim(id, &r, aim)?;
        let settled = !self.repaint_soon();
        let s = self.numbered(settled);
        let shown = s.widget(&r).map(scene::at_a_glance).unwrap_or_default();
        let reply = read_reply(id, format!("{r} {shown}"), &s);
        Ok(with_data(reply, json!({ "ref": r })))
    }

    /// An act on `r` lands, on a part no list cuts and nothing of the device's lies over.
    fn shows_clear(&mut self, id: u64, r: &str, aim: Aim) -> bool {
        let clear = |w: &Widget| w.under.is_none() && w.shows_whole();
        self.latest.widget(r).is_some_and(clear) && self.aim(id, r, aim).is_ok()
    }

    /// Scrolls each list round `r` until its middle lies in the middle of what shows of the
    /// list, the outermost first. A phone's keyboard over it goes first, as a person would
    /// close it to see.
    fn bring(&mut self, r: &str, end: Instant) {
        let waits = |w: &Widget| scene::waits_on_keyboard(&self.latest, w);
        if self.latest.widget(r).is_some_and(waits) {
            self.keyboard = self.keyboard.closed();
            self.settle_by(end);
        }
        for list in self.lists_round(r) {
            let Some(place) = self.place(list) else {
                continue;
            };
            let Some(w) = self.latest.widget(r) else {
                return;
            };
            let free = scene::free_part(&self.latest.covers, self.window());
            let to = place.area.intersect(free).center();
            let offset = place.offset + (w.rect.center() - to);
            self.scroll_to(&place, offset, end);
        }
    }

    /// The lists `r` lies in, the outermost first.
    fn lists_round(&self, r: &str) -> Vec<Id> {
        let places = scene::scroll_places(&self.ctx).unwrap_or_default();
        let list = self.latest.widget(r).and_then(|w| w.viewport);
        let own = list.and_then(|i| ScrollPlace::of(&self.latest.viewports[i], &places));
        let Some(own) = own else {
            return Vec::new();
        };
        let mut round: Vec<&ScrollPlace> = places
            .iter()
            .filter(|p| p.id == own.id || own.within.contains(&p.id))
            .collect();
        round.sort_by_key(|p| p.within.len());
        round.iter().map(|p| p.id).collect()
    }

    /// Looks for the name down every list in view, and down the lists each brings into view.
    /// A list that does not hold it goes back to where it stood.
    fn search(&mut self, asked: &Asked, seen: &mut HashSet<Id>, end: Instant) -> bool {
        while let Some(list) = self.unseen_list(seen) {
            seen.insert(list.id);
            for axis in [1, 0] {
                if self.search_along(&list, axis, asked, seen, end) {
                    return true;
                }
            }
        }
        false
    }

    fn search_along(
        &mut self,
        list: &ScrollPlace,
        axis: usize,
        asked: &Asked,
        seen: &mut HashSet<Id>,
        end: Instant,
    ) -> bool {
        let page = list.area.size()[axis] * PAGE;
        let mut to = 0.0;
        // Room is asked for anew each time: a list of guessed length grows as it lays out rows.
        while let Some(now) = self.place(list.id)
            && Instant::now() < end
            && now.scrolls(axis)
            && to < now.most[axis] + page
        {
            let mut offset = now.offset;
            offset[axis] = to;
            self.scroll_to(&now, offset, end);
            if !asked.exact(&self.latest).is_empty() || self.search(asked, seen, end) {
                return true;
            }
            to += page;
        }
        if let Some(now) = self.place(list.id) {
            self.scroll_to(&now, list.offset, end);
        }
        false
    }

    /// A list in view that scrolls and was not searched yet, the outermost first.
    fn unseen_list(&self, seen: &HashSet<Id>) -> Option<ScrollPlace> {
        let places = scene::scroll_places(&self.ctx).unwrap_or_default();
        let fresh = places.into_iter().filter(|p| {
            !seen.contains(&p.id)
                && p.turns
                && (p.scrolls(0) || p.scrolls(1))
                && p.area.intersect(self.window()).is_positive()
        });
        fresh.min_by_key(|p| p.within.len())
    }

    fn place(&self, list: Id) -> Option<ScrollPlace> {
        let places = scene::scroll_places(&self.ctx)?;
        places.into_iter().find(|p| p.id == list)
    }

    /// Scrolls a list a person could scroll as near to `offset` as it goes.
    fn scroll_to(&mut self, list: &ScrollPlace, offset: Vec2, end: Instant) {
        if !list.turns {
            return;
        }
        let offset = offset.clamp(Vec2::ZERO, list.most.max(Vec2::ZERO));
        if offset != list.offset && scene::set_scroll(&self.ctx, list.id, offset) {
            self.settle_by(end);
        }
    }

    fn settle_by(&mut self, end: Instant) {
        let left = end.saturating_duration_since(Instant::now()).as_millis();
        self.settle((left as u64).min(DEFAULT_MAX_MS));
    }
}
