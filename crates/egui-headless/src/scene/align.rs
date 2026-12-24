//! MISALIGNED: text off the column its neighbours share, and text set higher or lower than
//! the row it sits in. Only text that shares a window, a floating layer, and an outlined box
//! is compared: a frame's margin or a popup's place is no fault.

use super::flags::{Kind, flag, refs_of, visible_texts};
use super::grid::Grid;
use super::refs::{ROW_BAND, is_plain_text};
use super::words::words;
use super::{Flag, Scene, TextRun, Widget};
use crate::protocol::Severity;
use ahash::AHashMap as HashMap;
use egui::{LayerId, Pos2, Rect};

/// An edge this close to a column is meant to sit on it; egui indents by 18.
const NEAR_COLUMN: f32 = 12.0;
/// Runs further apart than this up or down belong to different blocks, not one column.
const COLUMN_REACH: f32 = 240.0;
/// Items further apart sideways than this belong to different rows; egui spaces items by 8.
const ROW_GAP: f32 = 32.0;
/// A middle this far off its row's reads as set too high or too low.
const ROW_OFF: f32 = 2.0;
/// A widget taller than this spans rows, so its middle says nothing of one row.
const TALL: f32 = 6.0 * ROW_BAND;

pub fn misaligned(s: &Scene) -> Vec<Flag> {
    let homes = Homes::new(s);
    let mut out = columns(s, &homes);
    out.extend(rows(s, &homes));
    out
}

/// Where a widget sits: its window, its floating layer, and the smallest outlined box that
/// holds it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Home<'a> {
    container: &'a str,
    layer: Option<LayerId>,
    frame: Option<usize>,
}

struct Homes<'a> {
    s: &'a Scene,
    /// The outlined boxes, indexed; none when the scene draws none.
    frames: Option<Grid>,
}

impl<'a> Homes<'a> {
    fn new(s: &'a Scene) -> Self {
        let screen = Rect::from_min_size(Pos2::ZERO, s.size);
        Self {
            s,
            frames: (!s.frames.is_empty()).then(|| Grid::new(screen, s.frames.iter().copied())),
        }
    }

    fn of(&self, w: &'a Widget) -> Home<'a> {
        let frames = &self.s.frames;
        let frame = self
            .frames
            .as_ref()
            .map_or(&[][..], |g| g.near(w.rect.center()))
            .iter()
            .map(|i| *i as usize)
            .filter(|i| frames[*i].expand(1.0).contains_rect(w.rect))
            .min_by(|a, b| frames[*a].area().total_cmp(&frames[*b].area()));
        Home {
            container: &w.container,
            layer: w.floating_layer(),
            frame,
        }
    }

    fn of_run(&self, t: &TextRun) -> Option<Home<'a>> {
        t.item.map(|i| self.of(&self.s.widgets[i]))
    }
}

/// Each home as a small number, so the many compares a column check makes stay cheap.
fn numbered<T: std::hash::Hash + Eq>(homes: impl Iterator<Item = T>) -> Vec<usize> {
    let mut ids: HashMap<T, usize> = HashMap::new();
    homes
        .map(|h| {
            let next = ids.len();
            *ids.entry(h).or_insert(next)
        })
        .collect()
}

/// A run whose left or right edge sits a little off a column three or more other runs share.
/// Runs of one width share both edges by chance, so a column needs runs of several widths.
/// A control centres its words, so its words take no part.
fn columns(s: &Scene, homes: &Homes) -> Vec<Flag> {
    let runs: Vec<&TextRun> = visible_texts(s)
        .filter(|t| !t.owner.is_some_and(|o| s.widgets[o].clickable))
        .collect();
    let home = numbered(runs.iter().map(|t| homes.of_run(t)));
    let mut out = Vec::new();
    for (edge, at) in [
        ("left", Rect::left as fn(&Rect) -> f32),
        ("right", Rect::right),
    ] {
        let mut sorted: Vec<(f32, usize)> = runs
            .iter()
            .enumerate()
            .map(|(i, t)| (at(&t.rect), i))
            .collect();
        sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
        for &(x, i) in &sorted {
            let Some((off, peers)) = off_column(&runs, &home, &sorted, x, i) else {
                continue;
            };
            let t = runs[i];
            let severity = match off.abs() >= 2.0 {
                true => Severity::Warn,
                false => Severity::Note,
            };
            let detail = format!(
                "\"{}\" {edge} edge {off:+.0} pt off the column {peers} other rows share",
                words(&t.text)
            );
            out.push(flag(severity, Kind::Misaligned, detail, refs_of(s, t)));
        }
    }
    out
}

/// How far run `i`'s edge at `x` sits off the column nearby runs of its home share, and how
/// many share it; `sorted` holds every run's edge, sorted.
fn off_column(
    runs: &[&TextRun],
    home: &[usize],
    sorted: &[(f32, usize)],
    x: f32,
    i: usize,
) -> Option<(f32, usize)> {
    let t = runs[i];
    let start = sorted.partition_point(|(v, _)| *v < x - NEAR_COLUMN);
    let near = sorted[start..]
        .iter()
        .take_while(|(v, _)| *v <= x + NEAR_COLUMN)
        .filter(|(_, j)| *j != i && home[*j] == home[i])
        .map(|(v, j)| (*v, runs[*j]))
        .filter(|(_, o)| (o.rect.center().y - t.rect.center().y).abs() < COLUMN_REACH);
    let column = column(near)?;
    let off = x - column.x;
    if column.peers < 3 || column.spread < 1.0 || off.abs() < 0.5 {
        return None;
    }
    Some((off, column.peers))
}

struct Column {
    x: f32,
    peers: usize,
    /// How much the peers' widths differ.
    spread: f32,
}

/// The one edge the runs share, if they share one.
fn column<'a>(mut runs: impl Iterator<Item = (f32, &'a TextRun)>) -> Option<Column> {
    let (x, first) = runs.next()?;
    let (mut lo, mut hi) = (first.rect.width(), first.rect.width());
    let mut peers = 1;
    for (v, o) in runs {
        if (v - x).abs() >= 0.5 {
            return None;
        }
        lo = lo.min(o.rect.width());
        hi = hi.max(o.rect.width());
        peers += 1;
    }
    Some(Column {
        x,
        peers,
        spread: hi - lo,
    })
}

/// Plain text whose middle sits 2 pt or more off the middle most items of its row share,
/// like a name set lower than its checkbox, its tags, and its button. A row is three or more
/// shown widgets of one home and scroll area, side by side, whose middles lie close.
fn rows(s: &Scene, homes: &Homes) -> Vec<Flag> {
    let members: Vec<usize> = (0..s.widgets.len())
        .filter(|i| in_a_row(&s.widgets[*i]))
        .collect();
    let keys = numbered(members.iter().map(|i| {
        let w = &s.widgets[*i];
        (homes.of(w), w.viewport)
    }));
    let mut by_home: Vec<Vec<usize>> = Vec::new();
    for (i, key) in members.into_iter().zip(keys) {
        match by_home.get_mut(key) {
            Some(items) => items.push(i),
            None => by_home.push(vec![i]),
        }
    }
    let mut found: Vec<(usize, f32)> = Vec::new();
    for items in &mut by_home {
        items.sort_by(|a, b| middle(&s.widgets[*a]).total_cmp(&middle(&s.widgets[*b])));
        for band in bands(s, items) {
            for row in side_by_side(s, band) {
                found.extend(off_row(s, &row));
            }
        }
    }
    found.sort_by_key(|(i, _)| *i);
    found
        .into_iter()
        .map(|(i, off)| {
            let w = &s.widgets[i];
            let side = match off > 0.0 {
                true => "below",
                false => "above",
            };
            let detail = format!(
                "\"{}\" sits {:.0} pt {side} the middle of its row",
                words(&w.name),
                off.abs()
            );
            flag(
                Severity::Warn,
                Kind::Misaligned,
                detail,
                vec![w.r#ref.clone()],
            )
        })
        .collect()
}

fn in_a_row(w: &Widget) -> bool {
    !w.hidden
        && w.shown.is_positive()
        && !w.is_window()
        && !w.is_scrollbar()
        && !w.is_shape()
        && w.rect.height() <= TALL
}

fn middle(w: &Widget) -> f32 {
    w.rect.center().y
}

/// Runs of `items`, sorted by middle, whose middles lie within a row band of the first's.
fn bands(s: &Scene, items: &[usize]) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = Vec::new();
    for &i in items {
        let joins = out
            .last()
            .is_some_and(|b| middle(&s.widgets[i]) - middle(&s.widgets[b[0]]) < ROW_BAND);
        match (joins, out.last_mut()) {
            (true, Some(band)) => band.push(i),
            _ => out.push(vec![i]),
        }
    }
    out
}

/// A band split where a wide gap parts its items, left to right.
fn side_by_side(s: &Scene, mut band: Vec<usize>) -> Vec<Vec<usize>> {
    band.sort_by(|a, b| {
        s.widgets[*a]
            .rect
            .min
            .x
            .total_cmp(&s.widgets[*b].rect.min.x)
    });
    let mut out: Vec<Vec<usize>> = Vec::new();
    let mut right = f32::NEG_INFINITY;
    for i in band {
        let r = s.widgets[i].rect;
        let near = r.min.x - right <= ROW_GAP;
        match (near, out.last_mut()) {
            (true, Some(row)) => row.push(i),
            _ => out.push(vec![i]),
        }
        right = right.max(r.max.x);
    }
    out
}

/// The plain text of a row set off its middle, with how far: positive is lower.
fn off_row(s: &Scene, row: &[usize]) -> Vec<(usize, f32)> {
    if row.len() < 3 {
        return Vec::new();
    }
    let mut middles: Vec<f32> = row.iter().map(|i| middle(&s.widgets[*i])).collect();
    middles.sort_by(f32::total_cmp);
    let shared = middles[(middles.len() - 1) / 2];
    row.iter()
        .map(|i| (*i, middle(&s.widgets[*i]) - shared))
        .filter(|(i, off)| off.abs() >= ROW_OFF && is_plain_text(&s.widgets[*i]))
        .collect()
}
