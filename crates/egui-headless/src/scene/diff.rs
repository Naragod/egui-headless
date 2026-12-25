//! What changed between two scenes, as lines or as a summary.

use super::cover::keyboard_moved;
use super::fold::{bare_lines, flag_lines};
use super::words::words;
use super::write::{
    CELL_GAP, focus_words, motion, place, quoted_list, row_groups, row_line, shown_words,
    taken_out, value_part, write,
};
use super::{Filter, Flag, Scene, Widget, tooltip};
use crate::protocol::{Format, Severity};
use ahash::{AHashMap as HashMap, AHashSet as HashSet};
use std::fmt::Write as _;

/// More widgets than this moving by one offset fold into a single diff line.
const MOVED_FOLD: usize = 3;

/// A diff longer than this, in bytes, and longer than the whole scene comes back as a summary:
/// past that point reading the scene costs less, and the rows read better than `+` and `-`.
/// Under it a summary saves next to nothing.
const SUMMARY_FLOOR: usize = 1000;

/// The most rows a summary prints to name the page.
const SUMMARY_ROWS: usize = 3;

/// The longest row a summary prints, in bytes.
const SUMMARY_ROW_BYTES: usize = 200;

/// A summary's last line: where the rows are.
const SUMMARY_TAIL: &str =
    "For the rows, read ui_scene; narrow it with root or region, or use ui_find.";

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

/// Whether a diff from `before` to `after` would have a widget row, a new flag, or a keyboard
/// that moved to print.
pub fn reads_differ(before: &Scene, after: &Scene) -> bool {
    rows_differ(before, after)
        || keyboard_moved(before, after).is_some()
        || !fresh_flags(before, after).is_empty()
}

/// What one hover of many shows: each tooltip on screen, or `no tooltip`, then each flag
/// raised since `before`, the last read, on lines of their own.
pub fn hover_card(before: &Scene, after: &Scene) -> String {
    let mut out = tooltip::cards(after);
    for line in bare_lines(&fresh_flags(before, after)) {
        let _ = write!(out, "\n  {line}");
    }
    out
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
    let flags = flag_lines(&fresh, "new ", false);
    let full = format!("{head}{}{flags}", lines_text(&changes.lines, &notes));
    match full.len() > SUMMARY_FLOOR
        && full.len() > write(after, Format::Rows, &Filter::default()).len()
    {
        true => format!("{head}{}{flags}{SUMMARY_TAIL}\n", summary(&changes, &notes)),
        false => full,
    }
}

/// The keyboard, cursor, copied text, opened link, focus, and seen words lines of a diff.
fn diff_notes(before: &Scene, after: &Scene, always_focus: bool) -> Vec<String> {
    let mut notes: Vec<String> = keyboard_moved(before, after).into_iter().collect();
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

/// How far a widget moved, in whole points.
fn offset(from: &Widget, to: &Widget) -> (i32, i32) {
    let by = to.rect.min - from.rect.min;
    (by.x.round() as i32, by.y.round() as i32)
}

/// A scroll moves every row by one offset; say so once rather than once a row.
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
