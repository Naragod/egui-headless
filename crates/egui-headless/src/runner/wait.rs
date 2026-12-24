//! Waits for words to show.

use super::Runner;
use super::reply::read_reply;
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
    /// A shown widget that draws something, whose words or value hold the text, case
    /// ignored, with the role and in the box asked for. Every drawn word is some widget's.
    fn matches(&self, w: &Widget) -> bool {
        let holds = [&w.name, &w.value]
            .iter()
            .any(|v| scene::holds_words(v, self.text));
        holds
            && !w.hidden
            && !w.unpainted
            && self.role.is_none_or(|r| w.role == r)
            && self.region.is_none_or(|g| w.lies_in(g))
    }

    /// What no widget showed, in words.
    fn missing(&self) -> String {
        let what = self.role.unwrap_or("widget");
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
        format!("no shown {what}{place} held \"{}\"", self.text)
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
            if self.latest.widgets.iter().any(|w| wanted.matches(w)) {
                let settled = !self.repaint_soon();
                return Ok(match observe {
                    Observe::Diff => {
                        let s = self.rebase(settled);
                        read_reply(id, scene::find(&s, wanted.text), &s)
                    }
                    Observe::None | Observe::Scene => self.observed(id, observe, settled, false),
                });
            }
            if Instant::now() >= end {
                return Err(Reply::err(
                    id,
                    ErrorKind::Timeout,
                    format!("{} after {max_ms} ms", wanted.missing()),
                ));
            }
            self.pace();
            self.step();
        }
    }
}
