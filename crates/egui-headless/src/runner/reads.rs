//! What the agent has read: the scene diffs run from, the refs it knows, and what came and went
//! between two reads.

use super::Runner;
use crate::protocol::{Reply, Surface};
use crate::scene::{self, Header, Scene, Widget};
use crate::surface;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash as _, Hasher as _};

/// Refs remembered from earlier reads, so a stale one can say what it was; also the most
/// places the seen-since-read list keeps.
const KNOWN_REFS: usize = 10_000;

/// A widget a frame showed: its ref and words.
#[derive(Debug)]
pub(super) struct Seen {
    r#ref: String,
    name: String,
}

/// What a whole read took over: the scene diffs ran from, the seen list, the header notes.
pub(super) struct Handover {
    before: Scene,
    seen: HashMap<u64, Seen>,
    copied: Option<String>,
    opened_link: Option<String>,
}

impl<A: eframe::App> Runner<A> {
    /// The refs a reply prints or saves, less the strangers it refused: a refusal repeats the agent's
    /// own ref back and shows nothing of the screen it came from.
    pub(super) fn printed_in(&self, reply: &Reply) -> Vec<String> {
        let refused = |r: &str| {
            let mut strangers = self.turn.strangers.iter();
            strangers.any(|(s, note)| s == r && (!reply.ok || note.is_none()))
        };
        scene::refs_in(&reply.text)
            .filter(|r| !refused(r))
            .map(str::to_owned)
            .chain(self.turn.saved.iter().cloned())
            .collect()
    }

    pub(super) fn note_printed(&mut self, refs: Vec<String>) {
        if self.printed.len() > KNOWN_REFS {
            let now = &self.latest;
            self.printed.retain(|r| now.widget(r).is_some());
        }
        self.printed.extend(refs);
    }

    /// Notes each widget the frame shows, with its first words, for the next read's header.
    /// Keyed by place, so a label that changes words each frame adds one entry, not one a frame.
    pub(super) fn note_seen(&mut self) {
        for w in &self.latest.widgets {
            if self.seen_since_read.len() >= KNOWN_REFS {
                return;
            }
            if w.name.is_empty() || w.unpainted {
                continue;
            }
            self.seen_since_read
                .entry(place(w))
                .or_insert_with(|| Seen {
                    r#ref: w.r#ref.clone(),
                    name: w.name.clone(),
                });
        }
    }

    /// Whether a frame of this run showed the words.
    pub(super) fn has_seen(&self, text: &str) -> bool {
        let since = self.seen_since_read.values().map(|w| &w.name);
        let mut seen = since.chain(&self.seen_before);
        seen.any(|name| scene::holds_whole(name, text))
    }

    /// The latest frame as a numbered read with its header. It moves nothing diffs run from,
    /// so a status leaves the next diff whole.
    pub(super) fn numbered(&mut self, settled: bool) -> Scene {
        let mut s = self.latest.clone();
        self.reads += 1;
        s.header = self.header(settled, &s);
        self.remember_refs(&s);
        self.shared.note_scene(self.reads);
        s
    }

    /// A read the agent gets whole: the next diff runs from it, and it takes the seen list and
    /// the header notes. Returns the scene the last diff ran from, and this one.
    pub(super) fn hand_over(&mut self, settled: bool) -> (&Scene, Scene) {
        let s = self.rebase(settled);
        let taken = self.handovers.len() - 1;
        let handover = &mut self.handovers[taken];
        handover.seen = std::mem::take(&mut self.seen_since_read);
        if self.seen_before.len() > KNOWN_REFS {
            self.seen_before.clear();
        }
        let names = handover.seen.values().map(|w| w.name.clone());
        self.seen_before.extend(names);
        handover.copied = self.copied.take();
        handover.opened_link = self.opened_link.take();
        (&handover.before, s)
    }

    /// A read of part of the screen: the next diff runs from it, so it covers only what changes
    /// after. The seen list and the header notes wait for the next whole read, which prints them.
    pub(super) fn rebase(&mut self, settled: bool) -> Scene {
        let s = self.numbered(settled);
        self.handovers.push(Handover {
            before: std::mem::replace(&mut self.last_read, s.clone()),
            seen: HashMap::new(),
            copied: None,
            opened_link: None,
        });
        s
    }

    /// Undoes every read this request made, last first, for a reply nobody received: the next
    /// diff runs from the scene the agent saw before it.
    pub(super) fn take_back(&mut self) {
        while let Some(h) = self.handovers.pop() {
            self.last_read = h.before;
            self.seen_since_read.extend(h.seen);
            self.copied = self.copied.take().or(h.copied);
            self.opened_link = self.opened_link.take().or(h.opened_link);
        }
    }

    /// What this read knows that the frame alone cannot tell. Copied text and an opened link
    /// show until a whole read takes them.
    fn header(&self, settled: bool, s: &Scene) -> Header {
        Header {
            number: self.reads,
            settled,
            moving_cause: (!settled)
                .then(|| self.ctx.repaint_causes().first().map(cause_text))
                .flatten(),
            cursor: (self.cursor != egui::CursorIcon::Default)
                .then(|| format!("{:?}", self.cursor)),
            copied: self.copied.clone(),
            opened_link: self.opened_link.clone(),
            frame_ms: self.frame_ms,
            seen_since_last: gone_between(&self.seen_since_read, s, &self.last_read),
            zoom: Some(self.ctx.zoom_factor()).filter(|z| *z != 1.0),
            surface: self.surface.map(Surface::name),
            bars: self.bars_words(),
        }
    }

    /// The device's bars, and whether the app is told of them, as a header says it.
    fn bars_words(&self) -> Option<String> {
        surface::screen(self.surface)?;
        let Some(bars) = self.bars() else {
            return Some("bars none".to_owned());
        };
        let told = match self.safe_area.told {
            true => "app told",
            false => "app not told",
        };
        Some(format!("{}, {told}", bars.words(self.ctx.zoom_factor())))
    }

    fn remember_refs(&mut self, s: &Scene) {
        if self.known_refs.len() > KNOWN_REFS {
            self.known_refs.clear();
        }
        for w in &s.widgets {
            self.known_refs.insert(w.r#ref.clone(), w.clone());
        }
    }
}

/// The words of widgets `seen` that showed and went since the read `last`: neither their ref
/// nor a widget of their role at their place is on `now` or `last`. A label that changed words
/// in place, or a row scrolled away, has not gone. When most of the refs changed, as with a
/// new page or language, what passed in between is no toast, so the list is empty.
fn gone_between(seen: &HashMap<u64, Seen>, now: &Scene, last: &Scene) -> Vec<String> {
    let kept: HashSet<&str> = last.widgets.iter().map(|w| w.r#ref.as_str()).collect();
    let stayed = now
        .widgets
        .iter()
        .filter(|w| kept.contains(w.r#ref.as_str()))
        .count();
    if 2 * stayed < now.widgets.len() {
        return Vec::new();
    }
    let shown = || now.widgets.iter().chain(&last.widgets);
    let refs: HashSet<&str> = shown().map(|w| w.r#ref.as_str()).collect();
    let places: HashSet<u64> = shown().map(place).collect();
    let mut gone: Vec<String> = seen
        .iter()
        .filter(|(p, seen)| !places.contains(p) && !refs.contains(seen.r#ref.as_str()))
        .map(|(_, seen)| seen.name.clone())
        .collect();
    gone.sort();
    gone.dedup();
    gone
}

/// Where a widget sits and what it is, as one number. Two frames of a label whose words
/// change share it.
fn place(w: &Widget) -> u64 {
    let r = w.rect;
    let mut h = ahash::AHasher::default();
    w.role.hash(&mut h);
    [r.min.x, r.min.y, r.max.x, r.max.y]
        .map(|v| v.round() as i32)
        .hash(&mut h);
    h.finish()
}

/// A repaint cause as its file name, line, and reason; never the build machine's full path.
fn cause_text(c: &egui::RepaintCause) -> String {
    let file = std::path::Path::new(c.file)
        .file_name()
        .map_or_else(|| c.file.into(), |n| n.to_string_lossy());
    if c.reason.is_empty() {
        return format!("{file}:{}", c.line);
    }
    format!("{file}:{} {}", c.line, c.reason)
}

/// Where each widget on a tooltip sits, as the seen list keys it.
pub(super) fn tooltip_places(s: &Scene) -> Vec<u64> {
    s.widgets
        .iter()
        .filter(|w| s.tooltips.iter().any(|t| w.layer == Some(t.layer)))
        .map(place)
        .collect()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use egui::Rect;

    #[test]
    fn a_repaint_cause_names_its_file_without_the_build_machines_path() {
        let cause = egui::RepaintCause {
            file: "/home/someone/.cargo/registry/src/egui-0.38.0/src/context.rs",
            line: 591,
            reason: "".into(),
        };
        assert_eq!(cause_text(&cause), "context.rs:591");
        let cause = egui::RepaintCause {
            reason: "animation".into(),
            ..cause
        };
        assert_eq!(cause_text(&cause), "context.rs:591 animation");
    }

    pub(in crate::runner) fn label(name: &str, y: f32) -> Widget {
        let rect = Rect::from_min_size(egui::pos2(8.0, y), egui::vec2(60.0, 14.0));
        Widget {
            r#ref: format!("w{name}"),
            name: name.into(),
            ..Widget::bare("label", rect, rect)
        }
    }

    fn page(names: &[&str]) -> Scene {
        Scene {
            widgets: names
                .iter()
                .enumerate()
                .map(|(i, n)| label(n, 20.0 * i as f32))
                .collect(),
            ..Scene::default()
        }
    }

    fn seen(widgets: &[Widget]) -> HashMap<u64, Seen> {
        widgets
            .iter()
            .map(|w| {
                let seen = Seen {
                    r#ref: w.r#ref.clone(),
                    name: w.name.clone(),
                };
                (place(w), seen)
            })
            .collect()
    }

    #[test]
    fn words_that_came_and_went_list_until_the_whole_page_changes() {
        let before = page(&["Home", "Rent", "Food"]);
        let toast = label("Saved", 200.0);
        let mut shown = before.widgets.clone();
        shown.push(toast);
        assert_eq!(gone_between(&seen(&shown), &before, &before), ["Saved"]);
        let mut other = page(&["Settings", "Language", "Theme"]);
        for w in &mut other.widgets {
            w.rect = w.rect.translate(egui::vec2(0.0, 7.0));
        }
        let mut passing = shown.clone();
        passing.extend(
            page(&["Ajustes", "Idioma", "Tema"])
                .widgets
                .into_iter()
                .map(|mut w| {
                    w.rect = w.rect.translate(egui::vec2(3.0, 0.0));
                    w
                }),
        );
        assert!(
            gone_between(&seen(&passing), &other, &before).is_empty(),
            "a page-wide change leaves no list of what passed"
        );
    }
}
