//! Layout faults computed in code, each with a severity, so a reader can skip notes.

use super::grid::Grid;
use super::viewports::viewport_of;
use super::words::words;
use super::write::place;
use super::{
    Blocked, COVERED_READ, Fill, FillKind, Flag, Fold, Scene, Section, TextRun, Tooltip, Widget,
    align, cover, tooltip,
};
use crate::protocol::Severity;
use egui::{Color32, Pos2, Rect};

/// Text this size or larger is "large" in WCAG terms (18 pt is 24 px), with a lower floor.
const LARGE_TEXT: f32 = 24.0;
/// A later fill hides a control when it covers more than this share of it.
const COVERED_SHARE: f32 = 0.15;
/// A fill this opaque or more hides what lies under it; a dimming scrim does not.
const OPAQUE: u8 = 128;

/// Every flag; `shares` holds [`covered_shares`] for the scene, `caught` its
/// [`caught_shares`], and `blocked` what keeps the pointer from each widget.
pub fn all(
    s: &Scene,
    shares: &[f32],
    caught: &[Option<(usize, f32)>],
    blocked: &[Option<Blocked>],
) -> Vec<Flag> {
    let mut out = Vec::new();
    out.extend(cut(s));
    out.extend(elided(s));
    out.extend(overlap(s));
    out.extend(low_contrast(s));
    out.extend(offscreen(s));
    out.extend(unlabelled(s));
    out.extend(unspoken(s));
    out.extend(missing_glyph(s));
    out.extend(align::misaligned(s));
    out.extend(covered(s, &page_shares(s)));
    out.extend(words_painted_over(s));
    out.extend(tooltips_over_their_subject(s));
    out.extend(caught_flags(s, caught));
    out.extend(blocked_flags(s, shares, blocked));
    out.extend(placeholder(s));
    out.extend(hover_wall(s));
    out.extend(cover::under_bars(s));
    out
}

/// Every kind of flag, so a misspelt kind fails to build.
#[derive(Clone, Copy)]
pub(super) enum Kind {
    Cut,
    Elided,
    Overlap,
    LowContrast,
    Offscreen,
    Unlabelled,
    MissingGlyph,
    Misaligned,
    Covered,
    Placeholder,
    HoverWall,
    UnderBars,
    SmallTarget,
}

impl Kind {
    /// The name a flag line prints.
    const fn name(self) -> &'static str {
        match self {
            Self::Cut => "CUT",
            Self::Elided => "ELIDED",
            Self::Overlap => "OVERLAP",
            Self::LowContrast => "LOW_CONTRAST",
            Self::Offscreen => "OFFSCREEN",
            Self::Unlabelled => "UNLABELLED",
            Self::MissingGlyph => "MISSING_GLYPH",
            Self::Misaligned => "MISALIGNED",
            Self::Covered => "COVERED",
            Self::Placeholder => "PLACEHOLDER",
            Self::HoverWall => "HOVER_WALL",
            Self::UnderBars => "UNDER_BARS",
            Self::SmallTarget => "SMALL_TARGET",
        }
    }
}

pub(super) fn flag(severity: Severity, kind: Kind, detail: String, refs: Vec<String>) -> Flag {
    Flag {
        severity,
        kind: kind.name(),
        detail,
        refs,
        fold: None,
    }
}

impl Flag {
    /// Joins others of the same cause on one line.
    pub(super) fn folding(self, what: impl Into<String>, who: String) -> Self {
        let what = what.into();
        Self {
            fold: Some(Fold { what, who }),
            ..self
        }
    }
}

fn item_of<'a>(s: &'a Scene, t: &TextRun) -> Option<&'a Widget> {
    t.item.map(|i| &s.widgets[i])
}

pub(super) fn refs_of(s: &Scene, t: &TextRun) -> Vec<String> {
    item_of(s, t)
        .map(|w| vec![w.r#ref.clone()])
        .unwrap_or_default()
}

/// A run some of which shows: a run clipped away whole is scrolled out, not faulty.
pub(super) fn visible_texts(s: &Scene) -> impl Iterator<Item = &TextRun> {
    s.texts.iter().filter(|t| t.shown().is_positive())
}

/// How much of a run's height a clip may trim before words lose ink: a run's box carries
/// line spacing above and below its letters.
const CUT_TALL: f32 = 2.0;

/// Text a clip trims: sideways, or top or bottom, like a page running under a footer.
/// Scrolling trims text along its axis by design, and so does a text box that holds more
/// than it shows.
fn cut(s: &Scene) -> Vec<Flag> {
    let mut out = Vec::new();
    for t in visible_texts(s).filter(|t| !item_of(s, t).is_some_and(Widget::is_text_input)) {
        let (shown, rect) = (t.shown(), t.rect);
        let detail = match () {
            _ if shown.width() + 0.5 < rect.width() && !scrolls(s, t, false) => {
                let shows = t
                    .visible
                    .as_deref()
                    .map(|v| format!(" (\"{}\")", words(v)))
                    .unwrap_or_default();
                format!(
                    "\"{}\" shows {:.0} of {:.0} pt wide{shows}",
                    words(&t.text),
                    shown.width(),
                    rect.width()
                )
            }
            _ if shown.height() + CUT_TALL < rect.height() && !scrolls(s, t, true) => format!(
                "\"{}\" shows {:.0} of {:.0} pt tall",
                words(&t.text),
                shown.height(),
                rect.height()
            ),
            _ => continue,
        };
        out.push(flag(Severity::Error, Kind::Cut, detail, refs_of(s, t)));
    }
    out
}

/// The run sits in a scroll area that scrolls up and down, or sideways: its widget's, or the
/// one whose clip trims it, as a control laid over a list lists the list's words.
fn scrolls(s: &Scene, t: &TextRun, vertical: bool) -> bool {
    let of_item = item_of(s, t).and_then(|w| w.viewport);
    let of_clip = viewport_of(&s.viewports, t.clip);
    [of_item, of_clip]
        .into_iter()
        .flatten()
        .any(|v| match vertical {
            true => s.viewports[v].vertical,
            false => s.viewports[v].horizontal,
        })
}

fn elided(s: &Scene) -> Vec<Flag> {
    visible_texts(s)
        .filter(|t| t.elided)
        .map(|t| {
            flag(
                Severity::Warn,
                Kind::Elided,
                format!(
                    "\"{}\" stands for \"{}\"",
                    words(t.drawn.as_deref().unwrap_or_default()),
                    words(&t.text)
                ),
                refs_of(s, t),
            )
        })
        .collect()
}

fn overlap(s: &Scene) -> Vec<Flag> {
    let mut runs: Vec<&TextRun> = visible_texts(s).collect();
    runs.sort_by(|a, b| a.shown().min.y.total_cmp(&b.shown().min.y));
    let mut out = Vec::new();
    for (i, a) in runs.iter().enumerate() {
        let ra = a.shown();
        for b in runs[i + 1..]
            .iter()
            .take_while(|b| b.shown().min.y < ra.max.y)
        {
            let (hit, px) = deepest_meeting(a, b);
            // Under one physical pixel no ink can touch: text boxes carry line spacing.
            if !hit.is_positive()
                || px * s.pixels_per_point.max(1.0) < 1.0
                || a.item == b.item
                || hidden_between(s, a, b, hit)
            {
                continue;
            }
            let severity = match px >= 2.0 {
                true => Severity::Error,
                false => Severity::Note,
            };
            let mut refs = refs_of(s, a);
            refs.extend(refs_of(s, b));
            out.push(flag(
                severity,
                Kind::Overlap,
                format!(
                    "\"{}\" and \"{}\" by {px:.1} pt",
                    words(&a.text),
                    words(&b.text)
                ),
                refs,
            ));
        }
    }
    out
}

/// Where two runs' rows cut deepest into each other, and how deep: the smaller of the cut's
/// width and height. Rows, not whole boxes: a run that starts partway along a wrapped line
/// shares its box with the words before it, never its ink.
fn deepest_meeting(a: &TextRun, b: &TextRun) -> (Rect, f32) {
    let mut deepest = (Rect::NOTHING, 0.0);
    if !a.shown().intersects(b.shown()) {
        return deepest;
    }
    for ra in a.shown_rows() {
        for rb in b.shown_rows() {
            let hit = ra.intersect(rb);
            let px = hit.width().min(hit.height());
            if hit.is_positive() && px > deepest.1 {
                deepest = (hit, px);
            }
        }
    }
    deepest
}

/// A fill that hides painted between two runs over their meeting: the later run sits on a
/// window or popup that covers the earlier one, so their words never touch on screen.
fn hidden_between(s: &Scene, a: &TextRun, b: &TextRun, hit: Rect) -> bool {
    let (lo, hi) = (a.order.min(b.order), a.order.max(b.order));
    s.fills.iter().any(|f| {
        f.order > lo && f.order < hi && hides(s, f) && f.shown().expand(0.5).contains_rect(hit)
    })
}

fn low_contrast(s: &Scene) -> Vec<Flag> {
    // Most text on a page shares a few colour pairs.
    let mut ratios: ahash::AHashMap<(Color32, Color32), f32> = ahash::AHashMap::new();
    let mut out = Vec::new();
    let disabled: Vec<&Widget> = s.widgets.iter().filter(|w| w.is_disabled()).collect();
    // Words a hover fades to pick out another thing are meant to step back.
    for t in visible_texts(s).filter(|t| !t.faded) {
        // WCAG exempts inactive controls, and the words drawn on one, like a label laid
        // over a disabled button.
        let p = t.shown().center();
        let on_disabled = disabled
            .iter()
            .any(|w| w.shown.expand(1.0).contains(p) && (t.layer.is_none() || w.layer == t.layer));
        if on_disabled {
            continue;
        }
        let mut ratio_of = |c: &Section| {
            // A background we cannot see through is unknown.
            let bg = t.bg.blend(c.background);
            (bg.a() == 255).then(|| {
                *ratios
                    .entry((c.color, bg))
                    .or_insert_with(|| contrast(bg.blend(c.color), bg))
            })
        };
        // The faintest section, judged against its own size's floor.
        let worst = t
            .sections
            .iter()
            .filter_map(|c| ratio_of(c).map(|r| (r, floor_for(&t.text, c.size))))
            .min_by(|a, b| (a.0 / a.1).total_cmp(&(b.0 / b.1)));
        let Some((ratio, floor)) = worst else {
            continue;
        };
        let severity = match ratio {
            r if r < 3.0 => Severity::Error,
            r if r < floor => Severity::Warn,
            _ => continue,
        };
        let (who, what) = (
            format!("\"{}\"", words(&t.text)),
            format!("{ratio:.1}:1, floor {floor}"),
        );
        let detail = format!("{who} {what}");
        out.push(flag(severity, Kind::LowContrast, detail, refs_of(s, t)).folding(what, who));
    }
    out
}

/// The WCAG floor: large text and icons need 3:1, the rest 4.5:1.
fn floor_for(text: &str, size: f32) -> f32 {
    match size >= LARGE_TEXT || is_icon(text) {
        true => 3.0,
        false => 4.5,
    }
}

/// One mark that is no letter or digit, like a cross, or marks of an icon font, which has
/// them in Unicode's private places. A mark may carry a selector that picks its drawn form.
fn is_icon(text: &str) -> bool {
    let is_selector = |c: &char| matches!(c, '\u{FE00}'..='\u{FE0F}');
    let is_private = |c: &char| matches!(c, '\u{E000}'..='\u{F8FF}' | '\u{F0000}'..='\u{FFFFD}' | '\u{100000}'..='\u{10FFFD}');
    let marks: Vec<char> = text.trim().chars().filter(|c| !is_selector(c)).collect();
    match marks.as_slice() {
        [] => false,
        [one] => !one.is_alphanumeric(),
        many => many.iter().all(is_private),
    }
}

/// The WCAG 2.1 contrast ratio of two opaque colours.
fn contrast(a: Color32, b: Color32) -> f32 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// WCAG relative luminance.
fn luminance(c: Color32) -> f32 {
    0.2126 * linear(c.r()) + 0.7152 * linear(c.g()) + 0.0722 * linear(c.b())
}

/// An sRGB channel in linear light.
fn linear(v: u8) -> f32 {
    let s = v as f32 / 255.0;
    match s <= 0.03928 {
        true => s / 12.92,
        false => ((s + 0.055) / 1.055).powf(2.4),
    }
}

/// How far a box reaches past each window edge, worst first.
fn past(r: Rect, screen: Rect) -> Option<(f32, &'static str)> {
    let edges = [
        (screen.min.x - r.min.x, "left"),
        (r.max.x - screen.max.x, "right"),
        (screen.min.y - r.min.y, "top"),
        (r.max.y - screen.max.y, "bottom"),
    ];
    edges
        .into_iter()
        .filter(|(d, _)| *d >= 0.5)
        .max_by(|a, b| a.0.total_cmp(&b.0))
}

/// The part of a widget past the window, judged on what its scroll area lets show, so a row
/// scrolled out of a list reads hidden rather than off screen.
fn offscreen(s: &Scene) -> Vec<Flag> {
    let screen = Rect::from_min_size(Pos2::ZERO, s.size);
    let mut out = Vec::new();
    for w in &s.widgets {
        let in_view = w
            .viewport
            .map_or(w.rect, |v| w.rect.intersect(s.viewports[v].rect));
        let Some((by, edge)) = past(in_view, screen) else {
            continue;
        };
        if w.viewport.is_some() && !in_view.is_positive() {
            continue;
        }
        let named = format!("{} \"{}\"", w.r#ref, words(&w.name));
        let (detail, what, who) = match screen.intersects(w.rect) {
            true => (
                format!("{named} {by:.0} pt past the {edge} edge"),
                format!("past the {edge} edge"),
                format!("{named} {by:.0} pt"),
            ),
            false => {
                let what = format!("wholly past the {edge} edge");
                (format!("{named} lies {what}"), what, named)
            }
        };
        let refs = vec![w.r#ref.clone()];
        out.push(flag(Severity::Warn, Kind::Offscreen, detail, refs).folding(what, who));
    }
    out
}

fn unlabelled(s: &Scene) -> Vec<Flag> {
    s.widgets
        .iter()
        .filter(|w| {
            w.clickable
                && !w.hidden
                && !w.unpainted
                && w.name.trim().is_empty()
                && w.value.trim().is_empty()
                && !w.is_scrollbar()
        })
        .map(|w| {
            let (r, role, at) = (&w.r#ref, &w.role, place(w.rect));
            let detail = format!("clickable {r} {role} {at} has no name or words");
            flag(Severity::Error, Kind::Unlabelled, detail, vec![r.clone()]).folding(
                format!("clickable {role} with no name or words"),
                format!("{r} {at}"),
            )
        })
        .collect()
}

/// A control that paints its words and tells a screen reader none: the page looks whole, and
/// someone who listens to it hears a control with no name.
fn unspoken(s: &Scene) -> Vec<Flag> {
    s.widgets
        .iter()
        .filter(|w| w.unspoken && w.clickable && !w.hidden && !w.unpainted && !w.is_disabled())
        .map(|w| {
            let who = format!("{} \"{}\"", w.r#ref, words(&w.name));
            let what = "words painted, with no name for a screen reader";
            let refs = vec![w.r#ref.clone()];
            flag(
                Severity::Note,
                Kind::Unlabelled,
                format!("{who} {what}"),
                refs,
            )
            .folding(what, who)
        })
        .collect()
}

fn missing_glyph(s: &Scene) -> Vec<Flag> {
    visible_texts(s)
        .filter(|t| !t.missing.is_empty())
        .map(|t| {
            let chars: Vec<String> = t
                .missing
                .iter()
                .map(|c| format!("'{c}' U+{:04X}", *c as u32))
                .collect();
            flag(
                Severity::Warn,
                Kind::MissingGlyph,
                format!(
                    "\"{}\" draws a box for {}",
                    words(&t.text),
                    chars.join(", ")
                ),
                refs_of(s, t),
            )
        })
        .collect()
}

/// A control a later fill, image, or window paints over by more than 15%. The paint list is
/// in final paint order, so "later" is "on top". `shares` leaves out tooltips, which
/// [`tooltips_over_their_subject`] judges.
fn covered(s: &Scene, shares: &[f32]) -> Vec<Flag> {
    s.widgets
        .iter()
        .zip(shares.iter().copied())
        .filter(|(w, share)| w.clickable && *share > COVERED_SHARE)
        .map(|(w, share)| {
            let who = format!("{} \"{}\" {:.0}%", w.r#ref, words(&w.name), share * 100.0);
            let what = "hidden under later paint";
            let refs = vec![w.r#ref.clone()];
            flag(Severity::Warn, Kind::Covered, format!("{who} {what}"), refs).folding(what, who)
        })
        .collect()
}

/// Painted words a later fill on their own layer hides by more than 15%, like a chart's label
/// drawn before the bar over it. A window or a tooltip over them is another layer, and
/// expected.
fn words_painted_over(s: &Scene) -> Vec<Flag> {
    let screen = Rect::from_min_size(Pos2::ZERO, s.size);
    let grid = Grid::new(screen, s.fills.iter().map(Fill::shown));
    let mut out = Vec::new();
    for t in visible_texts(s) {
        let Some(item) = item_of(s, t).filter(|w| w.role == "text") else {
            continue;
        };
        let shown = t.shown();
        let share = grid
            .over(shown)
            .map(|i| &s.fills[i])
            .filter(|f| f.order > t.order && f.layer == t.layer && hides(s, f))
            .map(|f| f.shown().intersect(shown))
            .filter(Rect::is_positive)
            .map(|hit| hit.area() / shown.area())
            .fold(0.0, f32::max);
        if share <= COVERED_SHARE {
            continue;
        }
        out.push(flag(
            Severity::Warn,
            Kind::Covered,
            format!(
                "text \"{}\" {} {:.0}% hidden under later paint",
                words(&t.text),
                place(item.rect),
                share * 100.0
            ),
            vec![item.r#ref.clone()],
        ));
    }
    out
}

/// For each shown control, the box that draws nothing yet lies over it and takes its clicks,
/// with the largest share of it one such box covers: of two widgets that hold a point, egui
/// hands the click to the one added later on their layer.
pub fn caught_shares(s: &Scene) -> Vec<Option<(usize, f32)>> {
    let catchers: Vec<usize> = (0..s.widgets.len())
        .filter(|i| {
            let w = &s.widgets[*i];
            w.clickable && w.unpainted && !w.hidden && !w.is_disabled()
        })
        .collect();
    s.widgets
        .iter()
        .enumerate()
        .map(|(i, w)| {
            if !w.clickable || w.unpainted || w.hidden || !w.shown.is_positive() {
                return None;
            }
            catchers
                .iter()
                .filter(|c| **c != i)
                .filter_map(|c| {
                    let band = &s.widgets[*c];
                    let later = band.layer == w.layer
                        && band.hit_order.zip(w.hit_order).is_some_and(|(b, o)| b > o);
                    let hit = band.shown.intersect(w.shown);
                    (later && hit.is_positive()).then(|| (*c, hit.area() / w.shown.area()))
                })
                .max_by(|a, b| a.1.total_cmp(&b.1))
        })
        .collect()
}

/// A control a box that draws nothing takes the clicks of, over 15% of it.
fn caught_flags(s: &Scene, caught: &[Option<(usize, f32)>]) -> Vec<Flag> {
    s.widgets
        .iter()
        .zip(caught)
        .filter_map(|(w, c)| {
            let (band, share) = (*c)?;
            (share > COVERED_SHARE).then(|| {
                let band = &s.widgets[band];
                flag(
                    Severity::Warn,
                    Kind::Covered,
                    format!(
                        "{} \"{}\" lies under {}, a box that takes clicks and draws nothing; a click on {:.0}% of it lands there",
                        w.r#ref,
                        words(&w.name),
                        band.r#ref,
                        share * 100.0
                    ),
                    vec![w.r#ref.clone(), band.r#ref.clone()],
                )
            })
        })
        .collect()
}

/// One flag for each layer that keeps the pointer from live controls under it, like a modal
/// or a pop-up's backdrop, counting them: under a modal every control on the page reads
/// covered, and a line for each would bury the rest. A control later paint already flags
/// is left to that flag.
fn blocked_flags(s: &Scene, shares: &[f32], blocked: &[Option<Blocked>]) -> Vec<Flag> {
    let mut groups: Vec<(Blocked, Vec<&Widget>)> = Vec::new();
    let live = |w: &Widget| w.clickable && !w.is_disabled() && !w.unpainted && !w.is_window();
    for ((w, share), block) in s.widgets.iter().zip(shares).zip(blocked) {
        // A card on the tooltip order that takes the pointer is judged by what it covers.
        let counts = |b: &Blocked| b.by.order != egui::Order::Tooltip;
        let Some(b) = block.filter(|b| b.share > COVERED_READ && live(w) && counts(b)) else {
            continue;
        };
        if *share > COVERED_SHARE {
            continue;
        }
        match groups.iter_mut().find(|(g, _)| g.by == b.by) {
            Some((_, ws)) => ws.push(w),
            None => groups.push((b, vec![w])),
        }
    }
    groups
        .into_iter()
        .map(|(b, ws)| {
            let count = match ws.len() {
                1 => "1 control lies".to_owned(),
                n => format!("{n} controls lie"),
            };
            let over = match b.modal {
                true => "a modal; a click on any lands on the modal until it closes",
                false => "a layer that takes the pointer over them, like a pop-up's backdrop; a click on any lands on it",
            };
            let like = format!("{} \"{}\"", ws[0].r#ref, words(&ws[0].name));
            flag(
                Severity::Warn,
                Kind::Covered,
                format!("{count} under {over}, like {like}"),
                ws.iter().map(|w| w.r#ref.clone()).collect(),
            )
        })
        .collect()
}

/// The order of the first paint each widget owns, `usize::MAX` for none.
fn first_paint(s: &Scene) -> Vec<usize> {
    let mut first = vec![usize::MAX; s.widgets.len()];
    let owned = s
        .texts
        .iter()
        .flat_map(|t| [(t.owner, t.order), (t.item, t.order)])
        .chain(s.fills.iter().map(|f| (f.owner, f.order)));
    for (owner, order) in owned {
        if let Some(o) = owner {
            first[o] = first[o].min(order);
        }
    }
    first
}

/// For each shown widget, the largest share of it one hiding fill painted after its own first
/// paint covers. A window holds the paint over it.
pub fn covered_shares(s: &Scene) -> Vec<f32> {
    shares_under(s, |_| true)
}

/// [`covered_shares`] from paint off the tooltips. A tooltip an agent hovers for lies over the
/// page by design: what it hides there is no fault, save what it is shown for.
fn page_shares(s: &Scene) -> Vec<f32> {
    shares_under(s, |f| tooltip_of(s, f).is_none())
}

/// The tooltip a fill is painted on: on its layer, or owned by a widget there when the
/// paint's layer is unknown.
fn tooltip_of<'a>(s: &'a Scene, f: &Fill) -> Option<&'a Tooltip> {
    let layer = f
        .layer
        .or_else(|| f.owner.and_then(|o| s.widgets[o].layer))?;
    s.tooltips.iter().find(|t| t.layer == layer)
}

/// [`covered_shares`], counting only the fills `counts` keeps.
fn shares_under(s: &Scene, counts: impl Fn(&Fill) -> bool) -> Vec<f32> {
    let screen = Rect::from_min_size(Pos2::ZERO, s.size);
    let first = first_paint(s);
    let target = |w: &Widget| !w.hidden && w.shown.is_positive() && !w.is_window();
    let grid = Grid::new(
        screen,
        s.widgets.iter().map(|w| match target(w) {
            true => w.shown,
            false => Rect::NOTHING,
        }),
    );
    // A widget met twice through two cells takes the same max twice: harmless.
    let mut worst = vec![0.0f32; s.widgets.len()];
    // A control's own paint, or paint of a control it holds, like a card's button, hides
    // nothing of it.
    let part_of = |f: &Fill, i: usize| {
        f.owner.is_some_and(|o| {
            o == i
                || s.widgets[i]
                    .rect
                    .expand(1.0)
                    .contains_rect(s.widgets[o].rect)
        })
    };
    for f in s.fills.iter().filter(|f| hides(s, f) && counts(f)) {
        let top = f.shown();
        for i in grid.over(top) {
            if f.order <= first[i] || first[i] == usize::MAX || part_of(f, i) {
                continue;
            }
            let w = &s.widgets[i];
            let hit = top.intersect(w.shown);
            if hit.is_positive() {
                worst[i] = worst[i].max(hit.area() / w.shown.area());
            }
        }
    }
    worst
}

/// A tooltip that hides more than 15% of what it is shown for, like a card over the bar it
/// explains: the reader loses the very thing they pointed at.
fn tooltips_over_their_subject(s: &Scene) -> Vec<Flag> {
    let mut out = Vec::new();
    for t in &s.tooltips {
        let fills: Vec<&Fill> = s
            .fills
            .iter()
            .filter(|f| hides(s, f) && tooltip_of(s, f).is_some_and(|o| o.layer == t.layer))
            .collect();
        for i in tooltip::subject(s, t) {
            let w = &s.widgets[i];
            let share = fills
                .iter()
                .map(|f| f.shown().intersect(w.shown))
                .filter(Rect::is_positive)
                .map(|hit| hit.area() / w.shown.area())
                .fold(0.0, f32::max);
            if share <= COVERED_SHARE {
                continue;
            }
            out.push(flag(
                Severity::Warn,
                Kind::Covered,
                format!(
                    "tooltip \"{}\" covers {:.0}% of {}, what it is shown for",
                    words(t.lead.trim()),
                    share * 100.0,
                    tooltip::what(w)
                ),
                vec![w.r#ref.clone()],
            ));
        }
    }
    out
}

/// Paint that hides what lies under it. A scroll bar floats over its list by design; a round
/// or drawn shape, like a badge or a chart, fills only part of its box.
fn hides(s: &Scene, f: &Fill) -> bool {
    let opaque = match f.kind {
        FillKind::Color => f.color.a() >= OPAQUE,
        FillKind::Image | FillKind::Callback => true,
        FillKind::Round | FillKind::Shape => false,
    };
    let bar = f.owner.is_some_and(|o| s.widgets[o].is_scrollbar());
    opaque && !bar
}

fn placeholder(s: &Scene) -> Vec<Flag> {
    visible_texts(s)
        .filter(|t| looks_unfinished(&t.text))
        .map(|t| {
            flag(
                Severity::Warn,
                Kind::Placeholder,
                format!("\"{}\" looks like filler left in", words(&t.text)),
                refs_of(s, t),
            )
        })
        .collect()
}

/// A tooltip that reads as a wall of words: three or more lines with no column of figures,
/// or a lead that wraps.
fn hover_wall(s: &Scene) -> Vec<Flag> {
    s.tooltips
        .iter()
        .filter_map(|t| {
            let detail = tooltip::wall(t)?;
            let refs = s
                .widgets
                .iter()
                .filter(|w| w.layer == Some(t.layer))
                .map(|w| w.r#ref.clone())
                .collect();
            Some(flag(Severity::Warn, Kind::HoverWall, detail, refs))
        })
        .collect()
}

/// Filler words, a marker, a `{template}` slot, or a number that failed to format.
fn looks_unfinished(text: &str) -> bool {
    const WORDS: [&str; 6] = ["TODO", "FIXME", "XXX", "TBD", "NaN", "undefined"];
    let words = text.split(|c: char| !c.is_alphanumeric());
    let marked = words.into_iter().any(|w| WORDS.contains(&w));
    marked || text.to_lowercase().contains("lorem ipsum") || has_template_slot(text)
}

fn has_template_slot(text: &str) -> bool {
    text.split('{').skip(1).any(|rest| {
        let Some((slot, _)) = rest.split_once('}') else {
            return false;
        };
        let starts_alpha = slot
            .chars()
            .next()
            .is_some_and(|c| c.is_alphabetic() || c == '_');
        starts_alpha
            && slot.len() <= 40
            && slot
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
    })
}
