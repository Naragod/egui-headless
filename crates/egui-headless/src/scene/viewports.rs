//! Scroll areas: the box each shows its content through, and what scrolls in it.

use super::Viewport;
use super::tree::{Tree, rect_of};
use accesskit::{NodeId, Role};
use ahash::AHashMap as HashMap;
use egui::{Pos2, Rect, Vec2, WidgetRect};

/// Scroll areas that clip their content, one per content with every axis its bars scroll,
/// top to bottom then left to right, so a still frame reads the same on every build. egui
/// gives a scroll area's content no AccessKit role or box, but its scroll bar has both, and
/// the content's `Ui` keeps a box clipped to the visible part. A scroll area that shows no bar
/// is found from where egui says it starts. The caller fills `container`.
pub(super) fn viewports(
    tree: &Tree,
    clips: &HashMap<u64, WidgetRect>,
    areas: &[(Pos2, Vec2)],
) -> Vec<(Viewport, NodeId)> {
    let clipping = clipping_boxes(tree, clips);
    let mut bars: Vec<(NodeId, Rect)> = tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::ScrollBar)
        .filter_map(|(id, n)| n.bounds().map(|b| (*id, rect_of(b))))
        .collect();
    bars.sort_by_key(|(id, _)| *id);
    let mut out: Vec<(Viewport, NodeId)> = Vec::new();
    for (id, bar) in bars {
        let vertical = bar.height() > bar.width();
        let Some((content, rect)) = bar_content(tree, &clipping, id, bar, vertical) else {
            continue;
        };
        let at = match out.iter().position(|(_, c)| *c == content) {
            Some(at) => at,
            None => {
                let whole = clips.get(&content.0).map_or(rect, |w| w.rect);
                out.push((
                    Viewport {
                        content: whole,
                        ..Viewport::new(rect)
                    },
                    content,
                ));
                out.len() - 1
            }
        };
        let v = &mut out[at].0;
        v.vertical |= vertical;
        v.horizontal |= !vertical;
    }
    let barless = barless_viewports(tree, clips, &clipping, areas);
    let barred: Vec<NodeId> = out.iter().map(|(_, c)| *c).collect();
    out.extend(barless.into_iter().filter(|(_, c)| !barred.contains(c)));
    out.sort_by(|(a, x), (b, y)| {
        a.rect
            .min
            .y
            .total_cmp(&b.rect.min.y)
            .then(a.rect.min.x.total_cmp(&b.rect.min.x))
            .then(x.cmp(y))
    });
    out
}

/// Scroll areas with no scroll bar, like one set to hide its bars. An area's content `Ui`
/// starts its scroll offset before where the area starts. The content scrolls along an axis it
/// is scrolled along, or one it runs past where it shows, unless its parent is cut at that
/// same edge: an axis that does not scroll lets the content grow its parent and clips the
/// content where it clips the parent. So a page that starts where an area does, and runs past
/// the window, scrolls no way; what the content holds may start where it does too, so the
/// content is the outermost box that scrolls.
fn barless_viewports(
    tree: &Tree,
    clips: &HashMap<u64, WidgetRect>,
    clipping: &[(NodeId, Rect)],
    areas: &[(Pos2, Vec2)],
) -> Vec<(Viewport, NodeId)> {
    let scrolling: Vec<(Viewport, NodeId, usize)> = clipping
        .iter()
        .filter_map(|(id, shown)| {
            let content = clips.get(&id.0)?;
            let area = areas
                .iter()
                .position(|(start, offset)| (content.rect.min + *offset - *start).length() < 1.0)?;
            let parent = tree.parent.get(id).and_then(|p| clips.get(&p.0));
            let scrolls = |axis: usize| {
                areas[area].1[axis] != 0.0
                    || (content.rect.max[axis] > shown.max[axis] + 0.5
                        && !parent.is_some_and(|p| cut_at(p, shown.max[axis], axis)))
            };
            let v = Viewport {
                vertical: scrolls(1),
                horizontal: scrolls(0),
                content: content.rect,
                ..Viewport::new(*shown)
            };
            (v.vertical || v.horizontal).then_some((v, *id, area))
        })
        .collect();
    let holds =
        |above: NodeId, area: usize| scrolling.iter().any(|(_, c, a)| *c == above && *a == area);
    scrolling
        .iter()
        .filter(|(_, id, area)| {
            let mut above = std::iter::successors(tree.parent.get(id), |p| tree.parent.get(p));
            !above.any(|p| holds(*p, *area))
        })
        .map(|(v, id, _)| (v.clone(), *id))
        .collect()
}

/// The box runs past `edge` along `axis`, and the part of it that shows stops there.
fn cut_at(w: &WidgetRect, edge: f32, axis: usize) -> bool {
    w.rect.max[axis] > edge + 0.5 && (w.interact_rect.max[axis] - edge).abs() < 0.5
}

/// Nodes whose `Ui` egui clipped to less than its content, with the part that shows, by id
/// so a tie always breaks the same way.
fn clipping_boxes(tree: &Tree, clips: &HashMap<u64, WidgetRect>) -> Vec<(NodeId, Rect)> {
    let mut out: Vec<(NodeId, Rect)> = tree
        .nodes
        .keys()
        .filter_map(|id| clips.get(&id.0).map(|w| (*id, w)))
        .filter(|(_, w)| {
            w.interact_rect.is_positive() && !w.interact_rect.expand(0.5).contains_rect(w.rect)
        })
        .map(|(id, w)| (id, w.interact_rect))
        .collect();
    out.sort_by_key(|(id, _)| *id);
    out
}

/// The content a scroll bar scrolls. egui makes the bar and the content's `Ui` children of
/// one scroll area node, and the content box is only as wide as what it holds, so the bar may
/// sit far past it: match by the tree, then by span. Two lists of one height in one parent
/// leave two boxes; the bar belongs to the one that starts nearest before it.
fn bar_content(
    tree: &Tree,
    clipping: &[(NodeId, Rect)],
    bar_id: NodeId,
    bar: Rect,
    vertical: bool,
) -> Option<(NodeId, Rect)> {
    let parent = tree.parent.get(&bar_id)?;
    clipping
        .iter()
        .filter(|(c, r)| tree.parent.get(c) == Some(parent) && spans_bar(*r, bar, vertical))
        .filter(|(_, r)| cross_start(*r, vertical) <= cross_start(bar, vertical) + 1.0)
        .max_by(|a, b| cross_start(a.1, vertical).total_cmp(&cross_start(b.1, vertical)))
        .copied()
}

/// The box spans what the bar spans along the bar's length.
fn spans_bar(r: Rect, bar: Rect, vertical: bool) -> bool {
    let (a, b) = match vertical {
        true => (r.y_range(), bar.y_range()),
        false => (r.x_range(), bar.x_range()),
    };
    (a.min - b.min).abs() < 1.5 && (a.max - b.max).abs() < 1.5
}

/// Where a box starts across a bar's length.
fn cross_start(r: Rect, vertical: bool) -> f32 {
    match vertical {
        true => r.min.x,
        false => r.min.y,
    }
}

/// The smallest scroll area that holds a clip. egui clips a list along its scroll axis only,
/// so the clip fits the list along that axis and need only meet it across.
pub(super) fn viewport_of(viewports: &[Viewport], clip: Rect) -> Option<usize> {
    viewports
        .iter()
        .enumerate()
        .filter(|(_, v)| holds_clip(v, clip))
        .min_by(|a, b| a.1.rect.area().total_cmp(&b.1.rect.area()))
        .map(|(i, _)| i)
}

fn holds_clip(v: &Viewport, clip: Rect) -> bool {
    let r = v.rect.expand(1.0);
    let fits = |a: egui::Rangef, b: egui::Rangef| a.min <= b.min && b.max <= a.max;
    let meets = |a: egui::Rangef, b: egui::Rangef| b.min < a.max && a.min < b.max;
    let along = |scrolls: bool, a, b| match scrolls {
        true => fits(a, b),
        false => meets(a, b),
    };
    along(v.vertical, r.y_range(), clip.y_range())
        && along(v.horizontal, r.x_range(), clip.x_range())
}
