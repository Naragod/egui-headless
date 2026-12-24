//! The scene as text: `rows` (default), `table`, `find`, and `diff`.

use super::cover::keyboard_words;
use super::refs::{ROW_BAND, TALL};
use super::words::{holds_whole, holds_words, words, words_in};
use super::{CoverKind, Filter, Flag, Scene, Viewport, Widget, tooltip};
use crate::protocol::Format;
use ahash::AHashSet as HashSet;
use egui::{LayerId, Rect, Vec2};
use std::fmt::Write as _;

/// The most words a `seen since last read` list prints before it counts the rest.
const SEEN_SHOWN: usize = 20;
/// The height of a line of small text, in points.
const SMALL_LINE: f32 = 12.0;

/// What parts a row's place and its cells.
pub(super) const CELL_GAP: &str = " | ";

/// The scene as text in `format`, cut to `filter`.
pub fn write(s: &Scene, format: Format, filter: &Filter) -> String {
    let whole = filter.root.is_none() && filter.region.is_none();
    // A part of the scene leaves the seen words for the next whole read, so it prints none.
    let mut out = header(s, whole);
    out.push_str(&limits(s));
    let (root, kept) = match kept(s, filter) {
        Ok(found) => found,
        Err(missing) => return format!("{out}{missing}"),
    };
    let body = match format {
        Format::Rows => rows_and_tooltips(s, &kept, filter.full),
        Format::Table => table(&kept, filter.full),
    };
    out.push_str(&body);
    out.push_str(&hidden_notes(s, root, filter.region));
    out.push_str(&flag_lines(&kept_flags(s, filter, &kept, whole), ""));
    out
}

/// The root a filter names, and the widgets it keeps that show; a line that says so when the
/// root is not in the scene.
pub(super) fn kept<'a>(
    s: &'a Scene,
    filter: &Filter,
) -> Result<(Option<&'a Widget>, Vec<&'a Widget>), String> {
    let wanted = filter.root.as_deref();
    let root = wanted.and_then(|r| s.widget(r));
    if let Some(r) = wanted
        && root.is_none()
    {
        return Err(format!("no widget {r} in scene {}\n", s.header.number));
    }
    let twins: Vec<LayerId> = root.map(|r| twin_layers(s, r)).unwrap_or_default();
    let keep = |w: &Widget| {
        !w.hidden
            && !w.unpainted
            && root.is_none_or(|r| inside(w, r, &twins))
            && filter.region.is_none_or(|g| w.lies_in(g))
    };
    Ok((root, s.widgets.iter().filter(|w| keep(w)).collect()))
}

/// Flags at the filter's severity or worse; for part of a scene, those about a kept widget.
fn kept_flags<'a>(s: &'a Scene, filter: &Filter, kept: &[&Widget], whole: bool) -> Vec<&'a Flag> {
    let refs: HashSet<&str> = kept.iter().map(|w| w.r#ref.as_str()).collect();
    s.flags
        .iter()
        .filter(|f| {
            f.severity >= filter.min_severity
                && (whole || f.refs.iter().any(|r| refs.contains(r.as_str())))
        })
        .collect()
}

/// The rows that hold `text` in their words, values, or refs, case ignored, hidden widgets
/// included and marked.
pub fn find(s: &Scene, text: &str) -> String {
    find_with(s, text, false)
}

/// [`find`]; with `full`, long words print whole rather than cut short.
pub fn find_with(s: &Scene, text: &str, full: bool) -> String {
    find_by(s, text, full, holds_words)
}

/// [`find`], with no number cut to make a match.
pub(crate) fn find_whole(s: &Scene, text: &str) -> String {
    find_by(s, text, false, holds_whole)
}

fn find_by(s: &Scene, text: &str, full: bool, holds: impl Fn(&str, &str) -> bool) -> String {
    let hit = |w: &Widget| w.r#ref == text || [&w.name, &w.value].iter().any(|v| holds(v, text));
    let all: Vec<&Widget> = s.widgets.iter().collect();
    let hits: Vec<String> = row_groups(&all)
        .iter()
        .filter(|g| g.iter().any(|w| hit(w)))
        .map(|g| row_line(g, |w| w.hidden, full))
        .collect();
    if hits.is_empty() {
        let mut out = none_holds(s, "widget", text);
        for (i, v) in s.viewports.iter().enumerate() {
            for (side, gap) in unlaid(s, i, v, v.rect.size()) {
                let _ = writeln!(
                    out,
                    "{} runs on {gap:.0} pt {side} with nothing laid out: rows there may show only once scrolled into view, so find cannot reach them; scroll it and find again",
                    viewport_name(v)
                );
            }
        }
        return out;
    }
    let mut out = header(s, true);
    for l in hits {
        let _ = writeln!(out, "{l}");
    }
    out
}

/// The read's first line, and that no `what`, a widget or a role, holds the words.
pub(crate) fn none_holds(s: &Scene, what: &str, text: &str) -> String {
    format!("{}no {what} holds \"{}\"\n", header(s, true), words(text))
}

/// A note for each list with room for a row or more that is not laid out, whose words no read
/// can rule out. Half a point of slack takes in a row of just that size.
pub(crate) fn unlaid_rows(s: &Scene) -> Vec<String> {
    let lists = s.viewports.iter().enumerate();
    lists
        .flat_map(|(i, v)| {
            let sides = unlaid(s, i, v, smallest(s, i) - Vec2::splat(0.5)).into_iter();
            sides.map(|(side, gap)| {
                format!(
                    "note: {} runs on {gap:.0} pt {side} with nothing laid out; scroll it to be sure",
                    viewport_name(v)
                )
            })
        })
        .collect()
}

/// The least width and height of a widget in scroll area `i`, neither under a line of small
/// text.
fn smallest(s: &Scene, i: usize) -> Vec2 {
    let inside = s.widgets.iter().filter(|w| w.viewport == Some(i));
    let least = inside.fold(Vec2::INFINITY, |least, w| least.min(w.rect.size()));
    least.max(Vec2::splat(SMALL_LINE))
}

/// Where keyboard focus is, as a reply's line: `focus` and the widget, or `focus none`.
pub fn focus_line(s: &Scene) -> String {
    format!("focus {}", focus_words(s))
}

/// What left the app since the last whole read: text it copied and a link it opened.
pub(super) fn taken_out(h: &super::Header) -> impl Iterator<Item = String> + use<> {
    let copied = h
        .copied
        .as_ref()
        .map(|c| format!("copied \"{}\"", words(c)));
    let link = h
        .opened_link
        .as_ref()
        .map(|l| format!("link \"{}\"", words(l)));
    copied.into_iter().chain(link)
}

pub(super) fn motion(s: &Scene) -> String {
    match (s.header.settled, &s.header.moving_cause) {
        (true, _) => "settled".into(),
        (false, Some(cause)) => format!("moving ({cause})"),
        (false, None) => "moving".into(),
    }
}

/// The read's first line; `seen` adds the words that came and went since the last read.
pub(super) fn header(s: &Scene, seen: bool) -> String {
    let h = &s.header;
    let zoom = h
        .zoom
        .map(|z| format!(" (zoom {})", number(z)))
        .unwrap_or_default();
    let mut parts = vec![format!("scene {}", h.number)];
    parts.extend(h.surface.map(str::to_owned));
    parts.extend([format!(
        "{}{} @{}x{zoom}",
        size_text(s.size, "pt"),
        pixels(s),
        number(s.pixels_per_point)
    )]);
    parts.extend(h.bars.clone());
    parts.extend(keyboard_words(s).map(|place| format!("keyboard {place}")));
    parts.push(motion(s));
    if focused(s).is_some() {
        parts.push(focus_line(s));
    }
    if let Some(c) = &h.cursor {
        parts.push(format!("cursor {c}"));
    }
    parts.extend(taken_out(h));
    if h.frame_ms > 0.0 {
        parts.push(format!("frame {:.1} ms", h.frame_ms));
    }
    if seen && !h.seen_since_last.is_empty() {
        parts.push(format!(
            "seen since last read: {}",
            quoted_list(&h.seen_since_last)
        ));
    }
    format!("{}\n", parts.join(" · "))
}

/// The widget that holds keyboard focus, wherever it is.
fn focused(s: &Scene) -> Option<&Widget> {
    s.widgets.iter().find(|w| w.has_state("focused"))
}

/// The widget that holds keyboard focus and where it is, or `none`: a focused row scrolled
/// out of view reads only here in a whole scene.
pub(super) fn focus_words(s: &Scene) -> String {
    let Some(w) = focused(s) else {
        return "none".to_owned();
    };
    let place = match (w.hidden, w.viewport) {
        (true, Some(v)) => Some(format!("hidden, in {}", viewport_name(&s.viewports[v]))),
        (true, None) => Some("hidden".to_owned()),
        (false, _) if w.unpainted => Some("unpainted".to_owned()),
        (false, _) if w.covered => Some("covered".to_owned()),
        (false, _) if w.under.is_some() => w.under.map(|c| c.state().to_owned()),
        (false, _) => None,
    };
    let place = place.map(|p| format!(" ({p})")).unwrap_or_default();
    format!(
        "{} {} \"{}\"{place}",
        w.r#ref,
        w.role,
        words(shown_words(w))
    )
}

/// A size as `WIDTHxHEIGHT unit`, rounded.
fn size_text(size: egui::Vec2, unit: &str) -> String {
    format!("{:.0}x{:.0} {unit}", size.x, size.y)
}

/// The window in pixels, when they differ from its points: a picture has this size.
fn pixels(s: &Scene) -> String {
    match s.pixels_per_point == 1.0 {
        true => String::new(),
        false => format!(" ({})", size_text(s.size * s.pixels_per_point, "px")),
    }
}

/// A scale to two decimals at most, with no trailing zeros: `1`, `1.1`, `2.25`.
fn number(v: f32) -> String {
    let text = format!("{v:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// What this scene cannot show.
fn limits(s: &Scene) -> String {
    let mut parts = vec![
        "extra windows draw inside this one",
        "glow-only apps are unsupported",
        "images still loading show blank",
        "lines and curves show only their words, filled shapes their boxes",
    ];
    if s.pixels_per_point <= 1.0 {
        parts.push("text wraps as on a 1x screen");
    }
    format!("limits: {}\n", parts.join(" · "))
}

/// The first [`SEEN_SHOWN`] items quoted, then a count of the rest.
pub(super) fn quoted_list(items: &[String]) -> String {
    let shown = items
        .iter()
        .take(SEEN_SHOWN)
        .map(|t| format!("\"{}\"", words(t)))
        .collect::<Vec<_>>()
        .join(", ");
    match items.len().saturating_sub(SEEN_SHOWN) {
        0 => shown,
        rest => format!("{shown} (+{rest} more)"),
    }
}

/// The layers of the other windows that share `root`'s title.
fn twin_layers(s: &Scene, root: &Widget) -> Vec<LayerId> {
    s.widgets
        .iter()
        .filter(|w| w.is_window() && w.name == root.name && w.layer != root.layer)
        .filter_map(|w| w.layer)
        .collect()
}

/// `root` holds `w`: its box holds `w`'s box, or `w` sits in the window `root` names, or in a
/// menu open over it, rather than in one of the `twins` that share its title.
fn inside(w: &Widget, root: &Widget, twins: &[LayerId]) -> bool {
    let in_twin = w.layer.is_some_and(|l| twins.contains(&l));
    let named_box = root.is_window() && w.container == root.name && !in_twin;
    std::ptr::eq(w, root) || named_box || root.rect.expand(1.0).contains_rect(w.rect)
}

/// A place in whole points, as `{:.0}` rounds it, with no minus on a zero.
fn whole(v: f32) -> f32 {
    v.round_ties_even() + 0.0
}

/// Shown widgets carry a ref when they act; text reads by its words alone.
fn cell(w: &Widget, mark_hidden: bool, full: bool) -> String {
    let id = match (w.clickable, w.role.as_str()) {
        (false, "label" | "text" | "shape") => String::new(),
        _ => format!("{}:", w.r#ref),
    };
    let size = match w.role.as_str() {
        "image" | "canvas" | "shape" => format!(" {:.0}x{:.0}", w.rect.width(), w.rect.height()),
        _ => String::new(),
    };
    format!(
        "{id}{}{size} \"{}\"{}{} @{}-{}{}",
        w.role,
        words_in(shown_words(w), full),
        value_in(w, full),
        state_part(w, mark_hidden),
        whole(w.rect.min.x),
        whole(w.rect.max.x),
        parts_in(w, full)
    )
}

/// The runs of words a control draws, with their edges: ` ["Buy milk" @12-60, "12" @560-596]`.
fn parts_in(w: &Widget, full: bool) -> String {
    if w.parts.is_empty() {
        return String::new();
    }
    let parts: Vec<String> = w
        .parts
        .iter()
        .map(|(text, x1, x2)| format!("\"{}\" @{x1:.0}-{x2:.0}", words_in(text, full)))
        .collect();
    format!(" [{}]", parts.join(", "))
}

/// The words as drawn: cut with an ellipsis when the widget cuts them.
pub(super) fn shown_words(w: &Widget) -> &str {
    w.elided.as_deref().unwrap_or(&w.name)
}

/// ` ="value"` when the widget holds a value other than its words.
pub(super) fn value_part(w: &Widget) -> String {
    value_in(w, false)
}

/// [`value_part`]; with `full`, a long value prints whole.
fn value_in(w: &Widget, full: bool) -> String {
    match w.value.is_empty() || w.value == w.name {
        true => String::new(),
        false => format!(" =\"{}\"", words_in(&w.value, full)),
    }
}

/// The widget's states in parentheses; nothing when it has none.
fn state_part(w: &Widget, mark_hidden: bool) -> String {
    let state = states(w, mark_hidden);
    match state.is_empty() {
        true => String::new(),
        false => format!("({})", state.join(",")),
    }
}

/// The widget's states, plus what the view knows: cut words, hidden, partly scrolled out,
/// covered, under a bar or the keyboard.
pub(super) fn states(w: &Widget, mark_hidden: bool) -> Vec<&str> {
    let mut state: Vec<&str> = w.state.split(',').filter(|s| !s.is_empty()).collect();
    if w.elided.is_some() {
        state.push("elided");
    }
    if mark_hidden {
        state.push("hidden");
    }
    if w.unpainted {
        state.push("unpainted");
    }
    if !w.hidden && w.viewport.is_some() && w.shown.area() < 0.9 * w.rect.area() {
        state.push("partly hidden");
    }
    if w.covered {
        state.push("covered");
    }
    state.extend(w.under.map(CoverKind::state));
    if w.faded {
        state.push("faded");
    }
    state
}

/// Widgets grouped into visual rows by their middles. A hidden widget only joins hidden
/// widgets of its own scroll area, so a scrolled-out row never merges with a shown one.
pub(super) fn row_groups<'a>(ws: &[&'a Widget]) -> Vec<Vec<&'a Widget>> {
    let mut groups: Vec<Vec<&Widget>> = Vec::new();
    for w in ws {
        let cy = w.rect.center().y;
        // A tall widget, like a window or a scroll bar, spans many rows and sits on a line of
        // its own; look past it for the row a cell belongs to.
        let joins = |g: &Vec<&Widget>| {
            !is_tall(g[0])
                && row_key(g[0]) == row_key(w)
                && (g[0].rect.center().y - cy).abs() < ROW_BAND
        };
        let row = match is_tall(w) {
            true => None,
            false => groups.iter().rev().take(8).position(joins),
        };
        match row {
            Some(back) => {
                let at = groups.len() - 1 - back;
                groups[at].push(w);
            }
            None => groups.push(vec![w]),
        }
    }
    for g in &mut groups {
        g.sort_by(|a, b| a.rect.min.x.total_cmp(&b.rect.min.x));
    }
    groups.sort_by(|a, b| top_of(a).total_cmp(&top_of(b)));
    groups
}

/// Shown widgets share rows with shown ones; hidden ones with hidden ones of their scroll area;
/// a window or popup's widgets with its own alone, never with the page under it.
fn row_key(w: &Widget) -> (bool, Option<usize>, Option<egui::LayerId>) {
    (
        w.hidden,
        w.viewport.filter(|_| w.hidden),
        w.floating_layer(),
    )
}

fn is_tall(w: &Widget) -> bool {
    w.rect.height() > TALL
}

fn top_of(g: &[&Widget]) -> f32 {
    g.iter().map(|w| w.rect.min.y).fold(f32::INFINITY, f32::min)
}

pub(super) fn row_line(g: &[&Widget], mark_hidden: impl Fn(&Widget) -> bool, full: bool) -> String {
    let cells: Vec<String> = g.iter().map(|w| cell(w, mark_hidden(w), full)).collect();
    format!("y{}{CELL_GAP}{}", whole(top_of(g)), cells.join(CELL_GAP))
}

fn rows(ws: &[&Widget], full: bool) -> String {
    row_groups(ws)
        .iter()
        .map(|g| row_line(g, |_| false, full) + "\n")
        .collect()
}

/// The page's rows, then each tooltip's rows under a line that says where it sits.
fn rows_and_tooltips(s: &Scene, kept: &[&Widget], full: bool) -> String {
    let tip = |w: &Widget| s.tooltips.iter().position(|t| w.layer == Some(t.layer));
    let page: Vec<&Widget> = kept.iter().copied().filter(|w| tip(w).is_none()).collect();
    let mut out = rows(&page, full);
    for (i, t) in s.tooltips.iter().enumerate() {
        let tip_rows: Vec<&Widget> = kept.iter().copied().filter(|w| tip(w) == Some(i)).collect();
        if tip_rows.is_empty() {
            continue;
        }
        out.push_str(&tooltip::head(s, t));
        out.push_str(&rows(&tip_rows, full));
    }
    out
}

fn table(ws: &[&Widget], full: bool) -> String {
    let mut out = String::from("ref\trole\twords\tvalue\tx\ty\tw\th\tstate\tin\n");
    for w in ws {
        let container = match w.container.is_empty() {
            true => "page".to_owned(),
            false => words_in(&w.container, full),
        };
        let r = &w.rect;
        let _ = writeln!(
            out,
            "{}\t{}\t{}\t{}\t{:.0}\t{:.0}\t{:.0}\t{:.0}\t{}\t{container}",
            w.r#ref,
            w.role,
            dash(shown_words(w), full),
            dash(&w.value, full),
            r.min.x,
            r.min.y,
            r.width(),
            r.height(),
            dash(&states(w, false).join(","), false)
        );
    }
    out
}

/// An empty cell reads `-`.
fn dash(v: &str, full: bool) -> String {
    match v.is_empty() {
        true => "-".to_owned(),
        false => words_in(v, full),
    }
}

/// One note per scroll area with rows out of view, and one for widgets past the window.
fn hidden_notes(s: &Scene, root: Option<&Widget>, region: Option<Rect>) -> String {
    let mut out = String::new();
    for (i, v) in s.viewports.iter().enumerate() {
        let in_scope = root.is_none_or(|r| r.rect.intersects(v.rect))
            && region.is_none_or(|g| g.intersects(v.rect));
        if in_scope {
            out.push_str(&viewport_notes(s, i, v));
        }
    }
    let loose = s
        .widgets
        .iter()
        .filter(|w| w.hidden && w.viewport.is_none())
        .count();
    let whole = root.is_none() && region.is_none();
    if loose > 0 && whole {
        let _ = writeln!(
            out,
            "({loose} more widgets clipped out of view by their window or panel; use find)"
        );
    }
    let unpainted = s.widgets.iter().filter(|w| w.unpainted).count();
    if unpainted > 0 && whole {
        let _ = writeln!(
            out,
            "({unpainted} more widgets drawn with no paint, like controls shown on hover; use find)"
        );
    }
    out
}

/// The sides of scroll area `i` past which its content runs on for more than `least` points
/// with no widget laid out there, and how far: a list that lays out only the rows in view.
fn unlaid(s: &Scene, i: usize, v: &Viewport, least: Vec2) -> Vec<(&'static str, f32)> {
    let laid = s
        .widgets
        .iter()
        .filter(|w| w.viewport == Some(i))
        .fold(v.rect, |all, w| all.union(w.rect));
    let before = laid.min - v.content.min;
    let after = v.content.max - laid.max;
    [
        ("above", before.y, v.vertical && before.y > least.y),
        ("below", after.y, v.vertical && after.y > least.y),
        ("to the left", before.x, v.horizontal && before.x > least.x),
        ("to the right", after.x, v.horizontal && after.x > least.x),
    ]
    .into_iter()
    .filter_map(|(side, gap, runs_on)| runs_on.then_some((side, gap)))
    .collect()
}

/// How many rows of scroll area `i` lie out of view on each side.
fn viewport_notes(s: &Scene, i: usize, v: &Viewport) -> String {
    let hidden: Vec<&Widget> = s
        .widgets
        .iter()
        .filter(|w| w.hidden && w.viewport == Some(i))
        .collect();
    let mut out = String::new();
    for side in ["above", "below", "left of", "right of"] {
        let ws: Vec<&Widget> = hidden
            .iter()
            .copied()
            .filter(|w| side_of(w, v) == side)
            .collect();
        if ws.is_empty() {
            continue;
        }
        let _ = writeln!(
            out,
            "({} more rows {side} {}; scroll or use find)",
            row_groups(&ws).len(),
            viewport_name(v)
        );
    }
    for (side, gap) in unlaid(s, i, v, v.rect.size()) {
        let _ = writeln!(
            out,
            "({} runs on {gap:.0} pt {side} with nothing laid out; rows there may show only once scrolled into view)",
            viewport_name(v)
        );
    }
    out
}

/// Where a hidden widget lies from its scroll area: above or below when the area scrolls up
/// and down and the widget sits past its top or bottom, else left or right of it.
fn side_of(w: &Widget, v: &Viewport) -> &'static str {
    let c = w.rect.center();
    let level = v.rect.y_range().contains(c.y);
    let sideways = v.horizontal && (!v.vertical || level);
    match (sideways, c.x < v.rect.center().x, c.y < v.rect.center().y) {
        (true, true, _) => "left of",
        (true, false, _) => "right of",
        (false, _, true) => "above",
        (false, _, false) => "below",
    }
}

fn viewport_name(v: &Viewport) -> String {
    let at = format!("the list at y{:.0}-{:.0}", v.rect.min.y, v.rect.max.y);
    match v.container.is_empty() {
        true => at,
        false => format!("{at} in \"{}\"", words(&v.container)),
    }
}

pub(super) fn flag_lines(flags: &[&Flag], prefix: &str) -> String {
    if flags.is_empty() {
        return String::new();
    }
    let mut out = String::from("flags:\n");
    for f in flags {
        let _ = writeln!(out, "{}", flag_line(f, prefix));
    }
    out
}

pub(super) fn flag_line(f: &Flag, prefix: &str) -> String {
    let severity = format!("{:?}", f.severity).to_lowercase();
    format!("! {prefix}{severity} {} {}", f.kind, f.detail)
}

/// Where a box sits, as a scene row names it: its top, then its left and right edges.
pub(super) fn place(r: Rect) -> String {
    let [y, left, right] = [r.min.y, r.min.x, r.max.x].map(whole);
    format!("y{y} @{left}-{right}")
}

/// A widget's role, words, and place, to tell a ref's widget without a read.
pub fn at_a_glance(w: &Widget) -> String {
    format!("{} \"{}\" {}", w.role, words(shown_words(w)), place(w.rect))
}

/// A widget's role and words, for a message that names it.
pub(crate) fn called(w: &Widget) -> String {
    format!("{} \"{}\"", w.role, words(&w.name))
}
