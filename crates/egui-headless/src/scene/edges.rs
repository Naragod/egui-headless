//! Edges: the left and right edges widgets and outlined boxes share, and the ones that land a
//! few points off a shared edge, which the eye reads as a fault in a column.

use super::words::words;
use super::write::{header, kept, place, shown_words};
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

/// A box whose edges count: where it lies, what it is, and the layer it sits on, by its
/// place in [`Groups`].
struct Item {
    rect: Rect,
    what: String,
    group: usize,
    /// An outlined box, like a group frame or a card.
    frame: bool,
}

/// One box's edge on one side.
struct Edge<'a> {
    x: f32,
    item: &'a Item,
}

/// Edges on one side of one layer within [`SAME_LINE`] of each other.
struct Line<'a> {
    side: Side,
    group: usize,
    x: f32,
    span: Rangef,
    edges: Vec<Edge<'a>>,
}

/// The layers boxes sit on, the page first: edges on a window or a tooltip line up with each
/// other, never with the page under them.
struct Groups {
    layers: Vec<Option<egui::LayerId>>,
    names: Vec<String>,
}

impl Groups {
    fn new() -> Self {
        Self {
            layers: vec![None],
            names: vec![String::new()],
        }
    }

    fn of(&mut self, s: &Scene, w: &Widget) -> usize {
        let layer = w.floating_layer();
        if let Some(i) = self.layers.iter().position(|l| *l == layer) {
            return i;
        }
        let tooltip = s.tooltips.iter().any(|t| Some(t.layer) == layer);
        let name = match (tooltip, w.container.is_empty()) {
            (true, _) => " in the tooltip".to_owned(),
            (false, false) => format!(" in window \"{}\"", words(&w.container)),
            (false, true) => " in a pop-up".to_owned(),
        };
        self.layers.push(layer);
        self.names.push(name);
        self.layers.len() - 1
    }
}

/// The left and right edges of the widgets the filter keeps and the outlined boxes in it,
/// shared ones first, then the near misses.
pub fn edges(s: &Scene, filter: &Filter) -> String {
    let mut out = header(s, false);
    let (root, kept) = match kept(s, filter) {
        Ok(found) => found,
        Err(missing) => return out + &missing,
    };
    let mut groups = Groups::new();
    let mut items: Vec<Item> = kept
        .iter()
        .filter(|w| !w.is_scrollbar() && !w.is_window() && !w.is_shape())
        .map(|w| Item {
            rect: w.rect,
            what: named(w),
            group: groups.of(s, w),
            frame: false,
        })
        .collect();
    // A control's own outline is no second box.
    let outlines = |f: &Rect| {
        let within = |a: Rect, b: Rect| a.expand(SAME_LINE).contains_rect(b);
        items
            .iter()
            .any(|i| within(*f, i.rect) && within(i.rect, *f))
    };
    let frames = s
        .frames
        .iter()
        .filter(|f| !outlines(f))
        .filter(|f| root.is_none_or(|r| r.rect.expand(1.0).contains_rect(**f)))
        .filter(|f| filter.region.is_none_or(|g| g.contains(f.center())));
    let framed: Vec<Item> = frames
        .map(|f| Item {
            rect: *f,
            what: format!("box {}", place(*f)),
            // A frame sits on the layer of what it holds.
            group: items
                .iter()
                .find(|i| f.expand(1.0).contains_rect(i.rect))
                .map_or(0, |i| i.group),
            frame: true,
        })
        .collect();
    items.extend(framed);
    let lines: Vec<Line> = (0..groups.layers.len())
        .flat_map(|g| [Side::Left, Side::Right].map(|side| (g, side)))
        .flat_map(|(g, side)| lines(side, g, &items))
        .collect();
    let shared: Vec<&Line> = lines.iter().filter(|l| l.edges.len() > 1).collect();
    if shared.is_empty() {
        out.push_str("no two boxes share a left or right edge\n");
    }
    for l in shared {
        let _ = writeln!(
            out,
            "{} x{:.0}{}: {} boxes, y{:.0}-{:.0}, first {}",
            l.side.name(),
            l.x,
            groups.names[l.group],
            l.edges.len(),
            l.span.min,
            l.span.max,
            l.edges[0].item.what
        );
    }
    out.push_str(&misses(&lines, &items, &groups));
    out
}

/// A widget as an edge line names it: its ref when it acts, its role, its words, its top.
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

impl Side {
    fn of(self, r: Rect) -> f32 {
        match self {
            Self::Left => r.min.x,
            Self::Right => r.max.x,
        }
    }
}

/// One side's edges of one layer's boxes, as lines: an edge within [`SAME_LINE`] of a
/// line's first joins it.
fn lines(side: Side, group: usize, items: &[Item]) -> Vec<Line<'_>> {
    let mut edges: Vec<Edge> = items
        .iter()
        .filter(|i| i.group == group)
        .map(|item| Edge {
            x: side.of(item.rect),
            item,
        })
        .collect();
    edges.sort_by(|a, b| a.x.total_cmp(&b.x));
    let mut out: Vec<Line> = Vec::new();
    for e in edges {
        match out.last_mut() {
            Some(l) if e.x - l.edges[0].x <= SAME_LINE => l.edges.push(e),
            _ => out.push(Line {
                side,
                group,
                x: e.x,
                span: Rangef::NOTHING,
                edges: vec![e],
            }),
        }
    }
    for l in &mut out {
        l.edges
            .sort_by(|a, b| a.item.rect.min.y.total_cmp(&b.item.rect.min.y));
        l.x = l.edges.iter().map(|e| e.x).sum::<f32>() / l.edges.len() as f32;
        l.span = l
            .edges
            .iter()
            .fold(Rangef::NOTHING, |all, e| all.union(e.item.rect.y_range()));
    }
    out
}

/// Each edge of a line fewer than [`COLUMN`] boxes share that lands within [`NEAR`] points
/// of a column on its side and layer. A box set in from an outlined box whose edge is the
/// column's sits in its frame's margin, which is no miss; nor is a frame round the column.
fn misses(lines: &[Line], items: &[Item], groups: &Groups) -> String {
    let mut out = String::new();
    for l in lines.iter().filter(|l| l.edges.len() < COLUMN) {
        let column = lines
            .iter()
            .filter(|c| c.side == l.side && c.group == l.group && c.edges.len() >= COLUMN)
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
        let inset = |e: &Edge| {
            items.iter().any(|f| {
                f.frame
                    && f.rect != e.item.rect
                    && f.rect.expand(0.5).contains_rect(e.item.rect)
                    && (l.side.of(f.rect) - c.x).abs() <= SAME_LINE
            })
        };
        let holds_column = |e: &Edge| {
            e.item.frame
                && c.edges
                    .iter()
                    .any(|ce| e.item.rect.expand(0.5).contains_rect(ce.item.rect))
        };
        for e in l.edges.iter().filter(|e| !inset(e) && !holds_column(e)) {
            let _ = writeln!(
                out,
                "! near miss: {} {} edge x{:.0} is {:.0} pt {way} of the {} x{:.0} that {} boxes{} share, y{:.0}-{:.0}",
                e.item.what,
                l.side.name(),
                e.x,
                d.abs(),
                c.side.name(),
                c.x,
                c.edges.len(),
                groups.names[c.group],
                c.span.min,
                c.span.max
            );
        }
    }
    out
}
