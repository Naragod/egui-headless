//! Waits for words to show, or to go.

use super::Runner;
use super::reply::{read_reply, status, with_notes};
use crate::protocol::{ErrorKind, Observe, Reply};
use crate::scene::{self, Widget};
use egui::Rect;
use std::time::{Duration, Instant};

/// What a wait looks for: words, and the role and the box they must show in.
pub(super) struct Wanted<'a> {
    pub text: &'a str,
    pub role: Option<&'a str>,
    pub region: Option<Rect>,
}

impl Wanted<'_> {
    /// A shown widget that draws something, whose words or value hold the text, case ignored
    /// and numbers whole, with the role and in the box asked for. Every drawn word is some
    /// widget's.
    fn matches(&self, w: &Widget) -> bool {
        self.holds(w, scene::holds_whole)
            && !w.hidden
            && !w.unpainted
            && self.region.is_none_or(|g| w.lies_in(g))
    }

    /// A widget of the role whose words or value hold the text, wherever it is.
    fn holds(&self, w: &Widget, holds: impl Fn(&str, &str) -> bool) -> bool {
        self.role.is_none_or(|r| w.role == r)
            && [&w.name, &w.value].iter().any(|v| holds(v, self.text))
    }

    fn what(&self) -> &str {
        self.role.unwrap_or("widget")
    }

    /// What no widget showed, in words, and the widget that came closest.
    fn missing(&self, widgets: &[Widget]) -> String {
        let what = self.what();
        let place = self
            .region
            .map(|g| {
                format!(
                    " in [{:.0}, {:.0}, {:.0}, {:.0}]",
                    g.min.x,
                    g.min.y,
                    g.width(),
                    g.height()
                )
            })
            .unwrap_or_default();
        let whole = widgets.iter().find(|w| self.holds(w, scene::holds_whole));
        let loose = || widgets.iter().find(|w| self.holds(w, scene::holds_words));
        let closest = whole
            .or_else(loose)
            .map(|w| format!("; closest: {}", scene::listed(w)))
            .unwrap_or_default();
        format!("no shown {what}{place} held \"{}\"{closest}", self.text)
    }
}

impl<A: eframe::App> Runner<A> {
    pub(super) fn wait_for(
        &mut self,
        id: u64,
        wanted: &Wanted,
        observe: Observe,
        max_ms: u64,
    ) -> Result<Reply, Reply> {
        let end = Instant::now() + Duration::from_millis(max_ms);
        loop {
            self.step_if_due();
            if let Some(w) = self.latest.widgets.iter().find(|w| wanted.matches(w)) {
                let proof = format!("found {}", scene::listed(w));
                let settled = !self.repaint_soon();
                return Ok(match observe {
                    Observe::Diff => {
                        let s = self.rebase(settled);
                        read_reply(id, scene::find_whole(&s, wanted.text), &s)
                    }
                    Observe::None => self.waited(id, settled, &proof),
                    Observe::Scene => self.observed(id, observe, settled, false),
                });
            }
            if Instant::now() >= end {
                let missing = wanted.missing(&self.latest.widgets);
                return Err(Reply::err(
                    id,
                    ErrorKind::Timeout,
                    format!("{missing} after {max_ms} ms"),
                ));
            }
            self.pace();
            self.step();
        }
    }

    /// Settles before each look, so the act before it has done its work, unless the screen
    /// never does.
    pub(super) fn wait_gone(
        &mut self,
        id: u64,
        wanted: &Wanted,
        observe: Observe,
        max_ms: u64,
    ) -> Result<Reply, Reply> {
        let end = Instant::now() + Duration::from_millis(max_ms);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let settled = self.settle(left.as_millis() as u64);
            let there = |w: &&Widget| wanted.holds(w, scene::holds_whole);
            let Some(w) = self.latest.widgets.iter().find(there) else {
                return Ok(self.gone(id, wanted, observe, settled));
            };
            if Instant::now() >= end {
                let still = format!(
                    "{} still holds \"{}\" after {max_ms} ms",
                    scene::listed(w),
                    wanted.text
                );
                return Err(Reply::err(id, ErrorKind::Timeout, still));
            }
        }
    }

    /// The reply once nothing holds the words, with what could make that a false good news.
    fn gone(&mut self, id: u64, wanted: &Wanted, observe: Observe, settled: bool) -> Reply {
        let mut widgets = self.latest.widgets.iter();
        let cut = widgets
            .find(|w| wanted.holds(w, scene::holds_words))
            .map(|w| {
                format!(
                    "note: {} has \"{}\" inside a longer number, which does not count",
                    scene::listed(w),
                    wanted.text
                )
            });
        let unread = (cut.is_none() && !self.has_shown(wanted)).then(|| {
            format!(
                "note: nothing this run remembers held \"{}\"; check the spelling",
                wanted.text
            )
        });
        let notes: Vec<String> = scene::unlaid_rows(&self.latest)
            .into_iter()
            .chain(cut)
            .chain(unread)
            .collect();
        let reply = match observe {
            Observe::Diff => {
                let s = self.rebase(settled);
                read_reply(id, scene::none_holds(&s, wanted.what(), wanted.text), &s)
            }
            Observe::None => self.waited(id, settled, "gone"),
            Observe::Scene => self.observed(id, observe, settled, false),
        };
        with_notes(reply, notes.iter().rev())
    }

    /// Whether a read, or a frame since the last one, showed the words.
    fn has_shown(&self, wanted: &Wanted) -> bool {
        let read = |w: &Widget| wanted.holds(w, scene::holds_whole);
        self.known_refs.values().any(read) || self.has_seen(wanted.text)
    }

    /// A status with what the wait came to.
    fn waited(&mut self, id: u64, settled: bool, came: &str) -> Reply {
        let s = self.numbered(settled);
        read_reply(id, format!("{} · {came}", status(&s)), &s)
    }
}
