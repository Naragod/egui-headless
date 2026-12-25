//! Which control a name means, and what to say when it means none or several. Pure.

use super::cover::is_control;
use super::words::{same_words, words};
use super::write::{at_a_glance, shown_words, states};
use super::{Scene, Widget};
use crate::text::{holds_whole_words, holds_words};
use ahash::AHashSet as HashSet;

/// The most widgets a refusal lists of several with one name.
const LISTED: usize = 5;
/// The most widgets a refusal offers when nothing has the name.
const CLOSEST: usize = 3;
/// A word shorter than this is too common to call two names close.
const LONG_ENOUGH: usize = 3;

/// A control asked for by the words a row prints for it.
#[derive(Clone, Copy)]
pub(crate) struct Asked<'a> {
    pub name: &'a str,
    pub role: Option<&'a str>,
    /// Only one that takes typed text.
    pub field: bool,
}

impl Asked<'_> {
    /// The controls with this very name, scrolled out ones too.
    pub fn exact<'s>(&self, s: &'s Scene) -> Vec<&'s Widget> {
        self.pick(s, |w| is_called(w, self.name))
    }

    /// The controls whose name holds these words, cutting none.
    pub fn holding<'s>(&self, s: &'s Scene) -> Vec<&'s Widget> {
        self.pick(s, |w| holds_whole_words(&w.name, self.name))
    }

    fn pick<'s>(&self, s: &'s Scene, named: impl Fn(&Widget) -> bool) -> Vec<&'s Widget> {
        let in_role = |w: &Widget| self.role.is_none_or(|r| w.role == r);
        let all = s.widgets.iter();
        all.filter(|w| self.takes(w) && in_role(w) && named(w))
            .collect()
    }

    fn takes(&self, w: &Widget) -> bool {
        match self.field {
            true => w.is_text_input() || w.role == "spinbutton",
            // egui's slider takes a drag, and a press where it lies, but no click.
            false => w.role == "slider" || is_control(w) && !is_words_or_picture(w),
        }
    }

    fn what(&self) -> &str {
        self.role.unwrap_or(match self.field {
            true => "field",
            false => "control",
        })
    }
}

/// egui turns words and pictures off with the `Ui` around them, which makes them no control.
fn is_words_or_picture(w: &Widget) -> bool {
    !w.clickable && matches!(w.role.as_str(), "label" | "image" | "progressindicator")
}

/// `name` is the widget's own name, or its name as a row prints it, cut or escaped.
fn is_called(w: &Widget, name: &str) -> bool {
    same_words(&w.name, name) || same_words(&words(shown_words(w)), name)
}

/// Which control a name went to, for the head of the act's reply.
pub(crate) fn found(asked: &Asked, w: &Widget) -> String {
    format!(
        "name \"{}\" is {} {}",
        words(asked.name),
        w.r#ref,
        at_a_glance(w)
    )
}

/// Why a name that `found` all have was not acted on, and how to pick one.
pub(crate) fn several(asked: &Asked, found: &[Widget]) -> String {
    let listed: Vec<String> = found.iter().take(LISTED).map(listed).collect();
    let more = match found.len().saturating_sub(LISTED) {
        0 => String::new(),
        more => format!(" · and {more} more"),
    };
    let alone = |role: &&str| found.iter().filter(|w| w.role == *role).count() == 1;
    let roles: Vec<String> = found
        .iter()
        .map(|w| w.role.as_str())
        .filter(alone)
        .map(|role| format!("role \"{role}\""))
        .collect();
    let or_role = match roles.is_empty() {
        true => String::new(),
        false => format!(", or add {}", roles.join(" or ")),
    };
    format!(
        "{} {}s fit the name \"{}\", so none was used: {}{more}. Give the ref of one{or_role}",
        found.len(),
        asked.what(),
        words(asked.name),
        listed.join(" · ")
    )
}

/// That nothing has the name, with the widgets it may have meant.
pub(crate) fn none(asked: &Asked, near: &[&Widget]) -> String {
    let head = format!("no {} is named \"{}\"", asked.what(), words(asked.name));
    if near.is_empty() {
        return format!("{head}; read the scene for the names it has");
    }
    let near: Vec<String> = near.iter().map(|w| listed(w)).collect();
    format!("{head}. Closest: {}", near.join(" · "))
}

/// The widgets a name no control has may have meant, the likeliest first.
pub(crate) fn closest<'s>(asked: &Asked, s: &'s Scene) -> Vec<&'s Widget> {
    let any_role = Asked {
        role: None,
        ..*asked
    };
    let any = Asked {
        field: false,
        ..any_role
    };
    let holds = |w: &Widget| holds_words(&w.name, asked.name);
    let by_value = any_role.pick(s, |w| holds_words(&w.value, asked.name));
    let labels = || {
        let all = s.widgets.iter();
        all.filter(|w| w.role == "label" && !w.hidden && holds(w))
    };
    let beside = labels().filter_map(|label| nameless_beside(&any_role, s, label));
    let shared = any_role.pick(s, |w| shares_a_word(&w.name, asked.name));
    let mut seen = HashSet::default();
    any_role
        .pick(s, holds)
        .into_iter()
        .chain(by_value)
        .chain(beside)
        .chain(any.pick(s, holds))
        .chain(labels())
        .chain(shared)
        .filter(|w| seen.insert(w.r#ref.as_str()))
        .take(CLOSEST)
        .collect()
}

/// The nearest control with no name on a label's row: egui names a field for the label beside
/// it only when the app ties the two. One of no known role is most often a handle to drag.
fn nameless_beside<'s>(asked: &Asked, s: &'s Scene, label: &Widget) -> Option<&'s Widget> {
    let row = label.rect.y_range();
    let gap = |w: &Widget| (w.rect.center().x - label.rect.center().x).abs();
    asked
        .pick(s, |w| w.name.is_empty() && w.role != "unknown" && !w.hidden)
        .into_iter()
        .filter(|w| w.layer == label.layer && w.rect.y_range().contains(row.center()))
        .min_by(|a, b| gap(a).total_cmp(&gap(b)))
}

fn shares_a_word(a: &str, b: &str) -> bool {
    let long = |w: &&str| w.chars().count() >= LONG_ENOUGH;
    b.split_whitespace()
        .filter(long)
        .any(|word| a.split_whitespace().any(|other| same_words(word, other)))
}

/// A widget as a refusal or a wait names it: its ref, role, words, value, place, and states.
pub(crate) fn listed(w: &Widget) -> String {
    let states = states(w, w.hidden);
    let states = match states.is_empty() {
        true => String::new(),
        false => format!(" ({})", states.join(", ")),
    };
    format!("{} {}{states}", w.r#ref, at_a_glance(w))
}
