//! Edges: the left and right edges widgets and outlined boxes share, and the ones that land a
//! few points off a shared edge, which the eye reads as a fault in a column.

use super::write::{header, kept, place, shown_words, words};
use super::{Filter, Scene, Widget};
use egui::{Rangef, Rect};
use std::fmt::Write as _;

/// Edges this close share a line: egui places boxes on whole and half points.
const SAME_LINE: f32 = 1.0;
/// An edge this close to a shared one, yet not on it, reads as a near miss.
const NEAR: f32 = 12.0;
/// A line this many boxes share is a column; a lone edge beside it is a miss.
const COLUMN: usize = 3;

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Left,
    Right,
}

impl Side {
    fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

/// One box's edge on one side: where it lies, the rows it spans, and what it is.
struct Edge {
    x: f32,
    span: Rangef,
    what: String,
}

/// Edges on one side within [`SAME_LINE`] of each other, left to right.
struct Line<'a> {
    side: Side,
    x: f32,
    span: Rangef,
    edges: Vec<&'a Edge>,
}

/// The left and right edges of the widgets the filter keeps and the outlined boxes in it,
/// shared ones first, then the near misses.
pub fn edges(s: &Scene, filter: &Filter) -> String {
    let mut out = header(s, false);
    let (root, kept) = match kept(s, filter) {
        Ok(found) => found,
        Err(missing) => return out + &missing,
    };
    let boxes: Vec<(Rect, String)> = kept
        .iter()
        .filter(|w| !w.is_scrollbar() && !w.is_window())
        .map(|w| (w.rect, named(w)))
        .chain(
            s.frames
                .iter()
                .filter(|f| root.is_none_or(|r| r.rect.expand(1.0).contains_rect(**f)))
                .filter(|f| filter.region.is_none_or(|g| g.contains(f.center())))
                .map(|f| (*f, format!("box {}", place(*f)))),
        )
        .collect();
    let lefts = side_edges(&boxes, |r| r.min.x);
    let rights = side_edges(&boxes, |r| r.max.x);
    let lines: Vec<Line> = [(Side::Left, &lefts), (Side::Right, &rights)]
        .into_iter()
        .flat_map(|(side, edges)| lines(side, edges))
        .collect();
    let shared: Vec<&Line> = lines.iter().filter(|l| l.edges.len() > 1).collect();
    if shared.is_empty() {
        out.push_str("no two boxes share a left or right edge\n");
    }
    for l in shared {
        let _ = writeln!(
            out,
            "{} x{:.0}: {} boxes, y{:.0}-{:.0}, first {}",
            l.side.name(),
            l.x,
            l.edges.len(),
            l.span.min,
            l.span.max,
            l.edges[0].what
        );
    }
    out.push_str(&misses(&lines));
    out
}

/// A widget as an edge line names it: its ref when it acts, its role, and its words.
fn named(w: &Widget) -> String {
    let id = match w.clickable {
        true => format!("{} ", w.r#ref),
        false => String::new(),
    };
    format!(
        "{id}{} \"{}\" y{:.0}",
        w.role,
        words(shown_words(w)),
        w.rect.min.y
    )
}

fn side_edges(boxes: &[(Rect, String)], at: fn(&Rect) -> f32) -> Vec<Edge> {
    let mut edges: Vec<Edge> = boxes
        .iter()
        .map(|(r, what)| Edge {
            x: at(r),
            span: r.y_range(),
            what: what.clone(),
        })
        .collect();
    edges.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.span.min.total_cmp(&b.span.min)));
    edges
}

/// Edges grouped into lines: an edge within [`SAME_LINE`] of the line's first joins it.
fn lines(side: Side, edges: &[Edge]) -> Vec<Line<'_>> {
    let mut out: Vec<Line> = Vec::new();
    for e in edges {
        match out.last_mut() {
            Some(l) if e.x - l.edges[0].x <= SAME_LINE => {
                l.span = l.span.union(e.span);
                l.edges.push(e);
            }
            _ => out.push(Line {
                side,
                x: e.x,
                span: e.span,
                edges: vec![e],
            }),
        }
    }
    for l in &mut out {
        l.edges.sort_by(|a, b| a.span.min.total_cmp(&b.span.min));
        l.x = l.edges.iter().map(|e| e.x).sum::<f32>() / l.edges.len() as f32;
    }
    out
}

/// Each edge of a line fewer than [`COLUMN`] boxes share that lands within [`NEAR`] points
/// of a line on its side that a column shares.
fn misses(lines: &[Line]) -> String {
    let mut out = String::new();
    for l in lines.iter().filter(|l| l.edges.len() < COLUMN) {
        let column = lines
            .iter()
            .filter(|c| c.side == l.side && c.edges.len() >= COLUMN)
            .map(|c| (c, c.x - l.x))
            .filter(|(_, d)| d.abs() > SAME_LINE && d.abs() <= NEAR)
            .min_by(|a, b| a.1.abs().total_cmp(&b.1.abs()));
        let Some((c, d)) = column else {
            continue;
        };
        let way = match d > 0.0 {
            true => "left",
            false => "right",
        };
        for e in &l.edges {
            let _ = writeln!(
                out,
                "! near miss: {} {} edge x{:.0} is {:.0} pt {way} of the {} x{:.0} that {} boxes share, y{:.0}-{:.0}",
                e.what,
                l.side.name(),
                e.x,
                d.abs(),
                c.side.name(),
                c.x,
                c.edges.len(),
                c.span.min,
                c.span.max
            );
        }
    }
    out
}
