//! The scene as text: `rows` (default), `table`, `find`, and `diff`.

use super::refs::ROW_BAND;
use super::{Filter, Flag, Scene, Viewport, Widget, tooltip};
use crate::protocol::{Format, Severity};
use ahash::{AHashMap as HashMap, AHashSet as HashSet};
use egui::Rect;
use std::fmt::Write as _;

/// Words longer than this are cut in view; matching still reads them whole.
const MAX_WORDS: usize = 100;
/// More widgets than this moving by one offset fold into a single diff line.
const MOVED_FOLD: usize = 3;
/// The most words a `seen since last read` list prints before it counts the rest.
const SEEN_SHOWN: usize = 20;
/// A diff longer than this, in bytes, and longer than the whole scene comes back as a summary:
/// past that point reading the scene costs less, and the rows read better than `+` and `-`.
/// Under it a summary saves next to nothing.
const SUMMARY_FLOOR: usize = 1000;
/// The most rows a summary prints to name the page.
const SUMMARY_ROWS: usize = 3;
/// The longest row a summary prints, in bytes.
const SUMMARY_ROW_BYTES: usize = 200;
/// What parts a row's place and its cells.
const CELL_GAP: &str = " | ";
/// A summary's last line: where the rows are.
const SUMMARY_TAIL: &str =
    "For the rows, read ui_scene; narrow it with root or region, or use ui_find.";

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
    let keep = |w: &Widget| {
        !w.hidden
            && !w.unpainted
            && root.is_none_or(|r| inside(w, r))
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

/// [`find`]; with `full`, long words print whole rather than cut at [`MAX_WORDS`].
pub fn find_with(s: &Scene, text: &str, full: bool) -> String {
    let hit =
        |w: &Widget| w.r#ref == text || [&w.name, &w.value].iter().any(|v| holds_words(v, text));
    let all: Vec<&Widget> = s.widgets.iter().collect();
    let hits: Vec<String> = row_groups(&all)
        .iter()
        .filter(|g| g.iter().any(|w| hit(w)))
        .map(|g| row_line(g, |w| w.hidden, full))
        .collect();
    let mut out = header(s, true);
    if hits.is_empty() {
        let _ = writeln!(out, "no widget holds \"{}\"", words(text));
        for (i, v) in s.viewports.iter().enumerate() {
            for (side, gap) in unlaid(s, i, v) {
                let _ = writeln!(
                    out,
                    "{} runs on {gap:.0} pt {side} with nothing laid out: rows there may show only once scrolled into view, so find cannot reach them; scroll it and find again",
                    viewport_name(v)
                );
            }
        }
        return out;
    }
    for l in hits {
        let _ = writeln!(out, "{l}");
    }
    out
}

/// Widgets that changed from `before` to `after`, keyed by ref: `+` new, `-` gone, `~` changed.
/// A `focus` line says where keyboard focus went when it moved.
pub fn diff(before: &Scene, after: &Scene) -> String {
    diff_with(before, after, false)
}

/// [`diff`], with a `focus` line whether focus moved or held, as after a key press, where
/// focus is what a key moves.
pub fn key_diff(before: &Scene, after: &Scene) -> String {
    diff_with(before, after, true)
}

/// Whether a diff from `before` to `after` would have a widget row to print.
pub fn rows_differ(before: &Scene, after: &Scene) -> bool {
    !widget_changes(before, after).lines.is_empty()
}

/// Whether a diff from `before` to `after` would have a widget row or a new flag to print.
pub fn reads_differ(before: &Scene, after: &Scene) -> bool {
    rows_differ(before, after) || !fresh_flags(before, after).is_empty()
}

/// What one hover of many shows: each tooltip on screen, or `no tooltip`, then each flag
/// raised since `before`, the last read, on a line of its own.
pub fn hover_card(before: &Scene, after: &Scene) -> String {
    let mut out = tooltip::cards(after);
    for f in fresh_flags(before, after) {
        let severity = format!("{:?}", f.severity).to_lowercase();
        let _ = write!(out, "\n  ! {severity} {} {}", f.kind, f.detail);
    }
    out
}

/// Where keyboard focus is, as a reply's line: `focus` and the widget, or `focus none`.
pub fn focus_line(s: &Scene) -> String {
    format!("focus {}", focus_words(s))
}

fn diff_with(before: &Scene, after: &Scene, always_focus: bool) -> String {
    let head = format!(
        "scene {} since {} · {}\n",
        after.header.number,
        before.header.number,
        motion(after)
    );
    let changes = widget_changes(before, after);
    let notes = diff_notes(before, after, always_focus);
    let fresh = fresh_flags(before, after);
    let same = notes.is_empty() || (always_focus && diff_notes(before, after, false).is_empty());
    if changes.lines.is_empty() && same && fresh.is_empty() {
        return format!("{head}no changes\n{}", lines_text(&[], &notes));
    }
    let flags = flag_lines(&fresh, "new ");
    let full = format!("{head}{}{flags}", lines_text(&changes.lines, &notes));
    match full.len() > SUMMARY_FLOOR
        && full.len() > write(after, Format::Rows, &Filter::default()).len()
    {
        true => format!("{head}{}{flags}{SUMMARY_TAIL}\n", summary(&changes, &notes)),
        false => full,
    }
}

/// The cursor, copied text, opened link, focus, and seen words lines of a diff.
fn diff_notes(before: &Scene, after: &Scene, always_focus: bool) -> Vec<String> {
    let mut notes = Vec::new();
    if before.header.cursor != after.header.cursor {
        notes.push(format!(
            "cursor {} (was {})",
            cursor_name(&after.header.cursor),
            cursor_name(&before.header.cursor)
        ));
    }
    notes.extend(taken_out(&after.header));
    let (was, now) = (focus_words(before), focus_words(after));
    match (was == now, always_focus) {
        (false, _) => notes.push(format!("focus {now} (was {was})")),
        (true, true) => notes.push(format!("focus {now}")),
        (true, false) => {}
    }
    if !after.header.seen_since_last.is_empty() {
        notes.push(format!(
            "seen since last read: {}",
            quoted_list(&after.header.seen_since_last)
        ));
    }
    notes
}

/// What left the app since the last whole read: text it copied and a link it opened.
fn taken_out(h: &super::Header) -> impl Iterator<Item = String> + use<> {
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

fn lines_text(widget_lines: &[String], notes: &[String]) -> String {
    widget_lines
        .iter()
        .chain(notes)
        .map(|l| format!("{l}\n"))
        .collect()
}

/// A diff that swapped most of the page, in short: counts, the notes, and the first rows that
/// came or changed, to name the page.
fn summary(changes: &Changes, notes: &[String]) -> String {
    let counts: Vec<String> = [
        (changes.new, "new"),
        (changes.gone, "gone"),
        (changes.changed, "changed"),
    ]
    .iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, what)| format!("{n} {what}"))
    .collect();
    let mut out = format!("most of the page changed: {}\n", counts.join(", "));
    out.push_str(&lines_text(&[], notes));
    let shown: Vec<&Widget> = changes
        .fresh
        .iter()
        .copied()
        .filter(|w| !w.hidden)
        .collect();
    let groups = row_groups(&shown);
    if !groups.is_empty() {
        out.push_str("first new or changed rows:\n");
    }
    for g in groups.iter().take(SUMMARY_ROWS) {
        let _ = writeln!(out, "{}", cut_row(row_line(g, |_| false, false)));
    }
    out
}

/// A row cut to [`SUMMARY_ROW_BYTES`] at a cell's end where it can be, one cell at least.
pub(super) fn cut_row(line: String) -> String {
    if line.len() <= SUMMARY_ROW_BYTES {
        return line;
    }
    let head = &line[..line.floor_char_boundary(SUMMARY_ROW_BYTES)];
    let cells = head.find(CELL_GAP).map_or(0, |i| i + CELL_GAP.len());
    let end = head[cells..]
        .rfind(CELL_GAP)
        .map_or(head.len(), |i| cells + i);
    format!("{} …", &line[..end])
}

/// What changed between two scenes: the diff's widget lines and counts, and the widgets that
/// came or read differently, in reading order.
struct Changes<'a> {
    lines: Vec<String>,
    fresh: Vec<&'a Widget>,
    new: usize,
    gone: usize,
    changed: usize,
}

/// `+` new widgets and `~` changed or resized ones in reading order, then moves, then `-`
/// gone ones.
fn widget_changes<'a>(before: &Scene, after: &'a Scene) -> Changes<'a> {
    // A widget that paints nothing is not on screen: one that starts to paint, like a control
    // shown on hover, comes as new.
    let (before_drawn, after_drawn) = (drawn(before), drawn(after));
    let old: HashMap<&str, &Widget> = before_drawn
        .iter()
        .map(|w| (w.r#ref.as_str(), *w))
        .collect();
    let new: HashSet<&str> = after_drawn.iter().map(|w| w.r#ref.as_str()).collect();
    let mut c = Changes {
        lines: Vec::new(),
        fresh: Vec::new(),
        new: 0,
        gone: 0,
        changed: 0,
    };
    let mut moved: Vec<(&Widget, &Widget)> = Vec::new();
    for w in after_drawn {
        let Some(o) = old.get(w.r#ref.as_str()) else {
            c.lines.push(format!("+ {}", diff_line(w)));
            c.fresh.push(w);
            c.new += 1;
            continue;
        };
        if reads_differently(o, w) {
            c.lines
                .push(format!("~ {}  (was {})", diff_line(w), was(o)));
            c.fresh.push(w);
            c.changed += 1;
            continue;
        }
        if (o.rect.size() - w.rect.size()).length() > 0.5 {
            let (ow, oh) = (o.rect.width(), o.rect.height());
            c.lines
                .push(format!("~ {}  (was {ow:.0}x{oh:.0})", diff_line(w)));
            c.changed += 1;
            continue;
        }
        if (o.rect.min - w.rect.min).length() > 0.5 && offset(o, w) != (0, 0) {
            moved.push((o, w));
        }
    }
    c.changed += moved.len();
    c.lines.extend(moved_lines(&moved));
    for w in before_drawn
        .into_iter()
        .filter(|w| !new.contains(w.r#ref.as_str()))
    {
        c.lines.push(format!("- {}", diff_line(w)));
        c.gone += 1;
    }
    c
}

fn reads_differently(o: &Widget, w: &Widget) -> bool {
    o.name != w.name
        || o.value != w.value
        || o.state != w.state
        || o.hidden != w.hidden
        || o.elided != w.elided
}

/// The widgets that draw something: one that paints nothing is not on screen.
fn drawn(s: &Scene) -> Vec<&Widget> {
    s.widgets.iter().filter(|w| !w.unpainted).collect()
}

/// Warnings and errors `before` did not raise.
fn fresh_flags<'a>(before: &Scene, after: &'a Scene) -> Vec<&'a Flag> {
    let known: HashSet<FlagKey> = before.flags.iter().map(flag_key).collect();
    after
        .flags
        .iter()
        .filter(|f| f.severity >= Severity::Warn && !known.contains(&flag_key(f)))
        .collect()
}

type FlagKey<'a> = (&'a str, u8, &'a [String], &'a str);

/// What makes a flag the same flag: its kind, severity, and widgets. Details hold places and
/// counts that change when a row only moves, so they count only for a flag with no widgets.
fn flag_key(f: &Flag) -> FlagKey<'_> {
    let detail = match f.refs.is_empty() {
        true => f.detail.as_str(),
        false => "",
    };
    (f.kind, f.severity as u8, &f.refs, detail)
}

/// The pointer's look; a header with none shows the default arrow.
fn cursor_name(cursor: &Option<String>) -> &str {
    cursor.as_deref().unwrap_or("Default")
}

fn motion(s: &Scene) -> String {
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
    parts.extend([
        format!(
            "{}{} @{}x{zoom}",
            size_text(s.size, "pt"),
            pixels(s),
            number(s.pixels_per_point)
        ),
        motion(s),
    ]);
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
    s.widgets
        .iter()
        .find(|w| w.state.split(',').any(|p| p == "focused"))
}

/// The widget that holds keyboard focus and where it is, or `none`: a focused row scrolled
/// out of view reads only here in a whole scene.
fn focus_words(s: &Scene) -> String {
    let Some(w) = focused(s) else {
        return "none".to_owned();
    };
    let place = match (w.hidden, w.viewport) {
        (true, Some(v)) => Some(format!("hidden, in {}", viewport_name(&s.viewports[v]))),
        (true, None) => Some("hidden".to_owned()),
        (false, _) if w.unpainted => Some("unpainted".to_owned()),
        (false, _) if w.covered => Some("covered".to_owned()),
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
fn quoted_list(items: &[String]) -> String {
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

/// Words as shown, on one line inside quotes: cut at [`MAX_WORDS`] characters, then quotes,
/// backslashes, tabs, line ends, and other control characters escaped, so app text can never
/// end a quote, a cell, or a line. Marks that draw nothing drop; an icon font's private
/// glyph prints as its code, so an icon never reads as empty words.
pub(super) fn words(text: &str) -> String {
    words_in(text, false)
}

/// [`words`]; with `full`, never cut.
fn words_in(text: &str, full: bool) -> String {
    let most = match full {
        true => usize::MAX,
        false => MAX_WORDS,
    };
    let mut out = String::with_capacity(text.len());
    for c in text.chars().filter(|c| !is_zero_width(*c)).take(most) {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() || is_private_use(c) || matches!(c, '\u{2028}' | '\u{2029}') => {
                let _ = write!(out, "\\u{{{:x}}}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    if text
        .chars()
        .filter(|c| !is_zero_width(*c))
        .nth(most)
        .is_some()
    {
        out.push_str("[...]");
    }
    out
}

/// A mark that takes no room and draws nothing: zero-width spaces and joiners, direction
/// marks and controls, the byte order mark, variation selectors, and a soft hyphen.
pub(super) fn is_zero_width(c: char) -> bool {
    matches!(
        c,
        '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206f}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'
    )
}

/// A character Unicode leaves to each font, like an icon font's glyphs.
fn is_private_use(c: char) -> bool {
    matches!(
        c,
        '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..='\u{ffffd}' | '\u{100000}'..='\u{10fffd}'
    )
}

/// `hay` holds `needle` as a reader sees them: case ignored, any run of space as one plain
/// space, and marks that draw nothing left out.
pub fn holds_words(hay: &str, needle: &str) -> bool {
    fold(hay).contains(&fold(needle))
}

fn fold(text: &str) -> String {
    let shown: String = text
        .chars()
        .filter(|c| !is_zero_width(*c))
        .flat_map(char::to_lowercase)
        .collect();
    shown.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `root` holds `w`: its box holds `w`'s box, or `w` sits in the window `root` names. Two
/// windows may share a title, and then the layer tells them apart.
fn inside(w: &Widget, root: &Widget) -> bool {
    let other_layer = w.layer.zip(root.layer).is_some_and(|(a, b)| a != b);
    let named_box = root.is_window() && w.container == root.name && !other_layer;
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
fn value_part(w: &Widget) -> String {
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
/// covered.
fn states(w: &Widget, mark_hidden: bool) -> Vec<&str> {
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
    if w.faded {
        state.push("faded");
    }
    state
}

/// Widgets grouped into visual rows by their middles. A hidden widget only joins hidden
/// widgets of its own scroll area, so a scrolled-out row never merges with a shown one.
fn row_groups<'a>(ws: &[&'a Widget]) -> Vec<Vec<&'a Widget>> {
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
    w.rect.height() > 3.0 * ROW_BAND * 2.0
}

fn top_of(g: &[&Widget]) -> f32 {
    g.iter().map(|w| w.rect.min.y).fold(f32::INFINITY, f32::min)
}

fn row_line(g: &[&Widget], mark_hidden: impl Fn(&Widget) -> bool, full: bool) -> String {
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

/// The sides of scroll area `i` past which its content runs on for more than the area shows,
/// with no widget laid out there, and how far: a list that lays out only the rows in view.
fn unlaid(s: &Scene, i: usize, v: &Viewport) -> Vec<(&'static str, f32)> {
    if !v.vertical {
        return Vec::new();
    }
    let laid = s
        .widgets
        .iter()
        .filter(|w| w.viewport == Some(i))
        .fold(v.rect, |all, w| all.union(w.rect));
    let above = laid.min.y - v.content.min.y;
    let below = v.content.max.y - laid.max.y;
    [("above", above), ("below", below)]
        .into_iter()
        .filter(|(_, gap)| *gap > v.rect.height())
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
    for (side, gap) in unlaid(s, i, v) {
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

fn flag_lines(flags: &[&Flag], prefix: &str) -> String {
    if flags.is_empty() {
        return String::new();
    }
    let mut out = String::from("flags:\n");
    for f in flags {
        let severity = format!("{:?}", f.severity).to_lowercase();
        let _ = writeln!(out, "! {prefix}{severity} {} {}", f.kind, f.detail);
    }
    out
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

fn diff_line(w: &Widget) -> String {
    let state = match (w.hidden, w.state.is_empty()) {
        (false, _) => w.state.clone(),
        (true, true) => "hidden".to_owned(),
        (true, false) => format!("{},hidden", w.state),
    };
    format!(
        "{} {} \"{}\"{} {} {state}",
        w.r#ref,
        w.role,
        words(shown_words(w)),
        value_part(w),
        place(w.rect)
    )
    .trim_end()
    .to_owned()
}

/// What a changed widget read before: its words, value, and state.
fn was(o: &Widget) -> String {
    let mut parts = vec![format!("\"{}\"", words(shown_words(o)))];
    let value = value_part(o);
    if !value.is_empty() {
        parts.push(value.trim_start().to_owned());
    }
    if !o.state.is_empty() {
        parts.push(o.state.clone());
    }
    if o.hidden {
        parts.push("hidden".into());
    }
    parts.join(" ")
}

/// A scroll moves every row by one offset; say so once rather than once a row.
/// How far a widget moved, in whole points.
fn offset(from: &Widget, to: &Widget) -> (i32, i32) {
    let by = to.rect.min - from.rect.min;
    (by.x.round() as i32, by.y.round() as i32)
}

fn moved_lines(moved: &[(&Widget, &Widget)]) -> Vec<String> {
    let mut by_offset: HashMap<(i32, i32), Vec<&Widget>> = HashMap::new();
    for (o, w) in moved {
        by_offset.entry(offset(o, w)).or_default().push(w);
    }
    let mut groups: Vec<((i32, i32), Vec<&Widget>)> = by_offset.into_iter().collect();
    groups.sort_by_key(|(d, ws)| (std::cmp::Reverse(ws.len()), *d));
    let mut out = Vec::new();
    for ((dx, dy), ws) in groups {
        if ws.len() > MOVED_FOLD {
            out.push(format!("~ {} widgets moved by {dx},{dy}", ws.len()));
            continue;
        }
        out.extend(
            ws.iter()
                .map(|w| format!("~ {}  (moved by {dx},{dy})", diff_line(w))),
        );
    }
    out
}
