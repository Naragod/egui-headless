//! The scene model: widgets from the AccessKit tree and egui's clipped widget boxes, paint
//! from the shape list, and the join between them.

use super::grid::Grid;
use super::refs::TALL as ROW_TALL;
use super::{Fill, FillKind, FrameCapture, GlyphCheck, Scene, Section, TextRun, Viewport, Widget};
use accesskit::{Node, NodeId, Role};
use ahash::{AHashMap as HashMap, AHashSet as HashSet};
use egui::emath::TSTransform;
use egui::epaint::{ClippedShape, Galley, Shape, TextShape};
use egui::text::TextFormat;
use egui::{Color32, FontFamily, Pos2, Rect, TextureId, Vec2, WidgetRect};

pub fn build(frame: &FrameCapture) -> Scene {
    let screen = Rect::from_min_size(Pos2::ZERO, frame.size);
    let clips: HashMap<u64, WidgetRect> = frame
        .widget_rects
        .iter()
        .map(|w| (w.id.value(), *w))
        .collect();
    let orders = hit_orders(&frame.widget_rects);
    let tree = frame.tree.as_ref().map(Tree::new);
    let rows = tree
        .as_ref()
        .map_or_else(HashSet::new, |t| later_rows(t, &clips));
    let (mut widgets, viewports) = match &tree {
        Some(t) => tree_widgets(t, &clips, &rows, &frame.scroll_areas),
        None => (Vec::new(), Vec::new()),
    };
    widgets.extend(unseen_clickables(&clips, tree.as_ref(), &rows, screen));
    let mut named = NamedIds::default();
    for w in &mut widgets {
        w.hit_order = orders.get(&w.id).copied();
        w.named_id = named.is_named(&frame.widget_rects, &clips, w.id);
    }

    let (mut texts, mut fills, frames) = paint(&frame.shapes, &frame.layers, frame.glyphs.as_ref());
    let fill_grid = Grid::new(screen, fills.iter().map(Fill::shown));
    assign_owners(&widgets, &mut texts, &mut fills, &fill_grid, screen);
    backgrounds(&mut texts, &fills, &fill_grid, frame.page_bg);
    texts.retain(|t| !blends_in(t));
    if frame.hover.is_some() {
        mark_faded(&mut texts);
    }
    name_from_paint(&mut widgets, &mut texts);
    fit_labels_to_words(&mut widgets, &texts);
    add_text_items(&mut widgets, &mut texts, &viewports);
    add_fill_items(&mut widgets, &fills, &viewports);
    add_shape_items(&mut widgets, &mut fills, &texts, &viewports, screen);
    sort_widgets(&mut widgets, &mut texts, &mut fills);
    mark_faded_widgets(&mut widgets, &texts);
    list_parts(&mut widgets, &texts);
    mark_unpainted(&mut widgets, &marks(&frame.shapes), screen);
    Scene {
        size: frame.size,
        pixels_per_point: frame.pixels_per_point,
        widgets,
        texts,
        fills,
        frames,
        viewports,
        ..Scene::default()
    }
}

/// Tells an id the app chose from one egui numbered by place. egui numbers a widget from the
/// `Ui` it sits in, counting each widget and child `Ui` added there before it (egui 0.38,
/// `Ui::next_auto_id`), so any id off that count is the app's own.
#[derive(Default)]
struct NamedIds {
    /// How many widgets and child `Ui`s each parent `Ui` holds, by its id.
    children: HashMap<u64, u64>,
    /// Each parent `Ui`'s numbered ids, by its id.
    numbered: HashMap<u64, HashSet<u64>>,
}

impl NamedIds {
    fn is_named(
        &mut self,
        rects: &[WidgetRect],
        clips: &HashMap<u64, WidgetRect>,
        id: u64,
    ) -> bool {
        let Some(w) = clips.get(&id) else {
            return false;
        };
        if self.children.is_empty() {
            for r in rects {
                *self.children.entry(r.parent_id.value()).or_insert(0) += 1;
            }
        }
        let parent = w.parent_id;
        let children = self.children.get(&parent.value()).copied().unwrap_or(0);
        let numbered = self
            .numbered
            .entry(parent.value())
            .or_insert_with(|| numbered_ids(parent, children));
        !numbered.contains(&id)
    }
}

/// The ids egui would number the `children` widgets in `parent` with: from just past the
/// parent's own id, or for a root `Ui` from its `"auto"` child, one a widget or child `Ui`,
/// with room for widgets that take more than one.
fn numbered_ids(parent: egui::Id, children: u64) -> HashSet<u64> {
    let count = 4 * children + 32;
    let starts = [parent.value().wrapping_add(1), parent.with("auto").value()];
    starts
        .iter()
        .flat_map(|start| (0..count).map(move |k| egui::Id::unique(start.wrapping_add(k)).value()))
        .collect()
}

/// Each widget's place in egui's list for its layer. The boxes come layer by layer, each
/// layer's in egui's order.
fn hit_orders(rects: &[WidgetRect]) -> HashMap<u64, usize> {
    let mut next: HashMap<egui::LayerId, usize> = HashMap::new();
    rects
        .iter()
        .map(|w| {
            let n = next.entry(w.layer_id).or_insert(0);
            *n += 1;
            (w.id.value(), *n - 1)
        })
        .collect()
}

/// The tree's widgets and the scroll areas they sit in.
fn tree_widgets(
    tree: &Tree,
    clips: &HashMap<u64, WidgetRect>,
    rows: &HashSet<u64>,
    areas: &[(Pos2, Vec2)],
) -> (Vec<Widget>, Vec<Viewport>) {
    let mut viewports = viewports(tree, clips, areas);
    let context = tree.context(&viewports);
    for (v, content) in &mut viewports {
        v.container = context
            .get(content)
            .map(|p| p.container.to_owned())
            .unwrap_or_default();
    }
    let widgets = widgets(tree, clips, rows, &viewports, &context);
    (widgets, viewports.into_iter().map(|(v, _)| v).collect())
}

/// For every node: the label of the nearest named window or dialog above it, the index of
/// the scroll area above it, and the panel above it.
type Context<'a> = HashMap<NodeId, Place<'a>>;

#[derive(Clone, Copy, Default)]
struct Place<'a> {
    container: &'a str,
    viewport: Option<usize>,
    pane: Option<u64>,
}

struct Tree<'a> {
    nodes: HashMap<NodeId, &'a Node>,
    parent: HashMap<NodeId, NodeId>,
    focus: NodeId,
}

impl<'a> Tree<'a> {
    fn new(update: &'a accesskit::TreeUpdate) -> Self {
        let nodes: HashMap<NodeId, &Node> = update.nodes.iter().map(|(id, n)| (*id, n)).collect();
        let mut parent = HashMap::with_capacity(nodes.len());
        for (id, node) in &update.nodes {
            for child in node.children() {
                parent.insert(*child, *id);
            }
        }
        Self {
            nodes,
            parent,
            focus: update.focus,
        }
    }

    /// For every node: the nearest named window or dialog above it, the scroll area above
    /// it, and the panel above it, in one pass from the roots down.
    fn context(&self, viewports: &[(Viewport, NodeId)]) -> Context<'a> {
        let mut out = HashMap::with_capacity(self.nodes.len());
        let mut stack: Vec<(NodeId, Place)> = self
            .nodes
            .keys()
            .filter(|id| !self.parent.contains_key(id))
            .map(|id| (*id, Place::default()))
            .collect();
        while let Some((id, place)) = stack.pop() {
            out.insert(id, place);
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            let inner = Place {
                container: match is_box(node) {
                    true => node.label().unwrap_or_default(),
                    false => place.container,
                },
                viewport: viewports
                    .iter()
                    .position(|(_, c)| *c == id)
                    .or(place.viewport),
                pane: match node.role() {
                    Role::Pane => Some(id.0),
                    _ => place.pane,
                },
            };
            stack.extend(node.children().iter().map(|c| (*c, inner)));
        }
        out
    }
}

fn is_box(n: &Node) -> bool {
    matches!(n.role(), Role::Window | Role::Dialog) && n.label().is_some_and(|l| !l.is_empty())
}

fn rect_of(b: accesskit::Rect) -> Rect {
    Rect::from_min_max(
        egui::pos2(b.x0 as f32, b.y0 as f32),
        egui::pos2(b.x1 as f32, b.y1 as f32),
    )
}

/// egui's clipped box for a widget, when it describes the same box AccessKit does. A window
/// moved to fit the screen keeps a stale box from before the move.
fn clip_of(clips: &HashMap<u64, WidgetRect>, id: u64, rect: Rect) -> Option<Rect> {
    let w = clips.get(&id)?;
    let same = (w.rect.min - rect.min).length() < 1.0 && (w.rect.max - rect.max).length() < 1.0;
    same.then_some(w.interact_rect)
}

/// Scroll areas that clip their content, one per content with every axis its bars scroll,
/// top to bottom then left to right, so a still frame reads the same on every build. egui
/// gives a scroll area's content no AccessKit role or box, but its scroll bar has both, and
/// the content's `Ui` keeps a box clipped to the visible part. A scroll area that shows no bar
/// is found from where egui says it starts. The caller fills `container`.
fn viewports(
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

fn widgets(
    tree: &Tree,
    clips: &HashMap<u64, WidgetRect>,
    rows: &HashSet<u64>,
    viewports: &[(Viewport, NodeId)],
    context: &Context,
) -> Vec<Widget> {
    let mut roles: HashMap<Role, String> = HashMap::new();
    let mut out = Vec::new();
    for (id, node) in &tree.nodes {
        // A `Ui` that holds nothing ends with an infinite box. It is dropped, not hidden:
        // hidden means a place on the page that scrolled away, and this has no place, so no
        // click could ever land on it.
        let Some(rect) = node.bounds().map(rect_of).filter(Rect::is_finite) else {
            continue;
        };
        let role = node.role();
        // Text runs repeat their label's words; splitters are window resize edges.
        if matches!(role, Role::TextRun | Role::Splitter) {
            continue;
        }
        if role == Role::Unknown && rows.contains(&id.0) {
            continue;
        }
        let clickable = is_clickable(node) || takes_focus_and_clicks(clips, *id, role);
        let name = name_of(tree, node);
        let value = value_of(node);
        if !clickable && name.is_empty() && value.is_empty() {
            continue;
        }
        let Place {
            container,
            viewport,
            pane,
        } = context.get(id).copied().unwrap_or_default();
        let clipped = clip_of(clips, id.0, rect).unwrap_or(rect);
        let shown = viewport.map_or(clipped, |v| clipped.intersect(viewports[v].0.rect));
        out.push(Widget {
            r#ref: String::new(),
            id: id.0,
            role: roles
                .entry(role)
                .or_insert_with(|| format!("{role:?}").to_lowercase())
                .clone(),
            name,
            value,
            elided: None,
            rect,
            shown,
            hidden: rect.is_positive() && !shown.is_positive(),
            clickable,
            state: state_of(node, *id == tree.focus),
            container: container.to_owned(),
            viewport,
            pane,
            layer: clips.get(&id.0).map(|w| w.layer_id),
            covered: false,
            unpainted: false,
            hit_order: None,
            named_id: false,
            by_order: false,
            row_box: row_box(clips, id.0),
            takes_click: takes_click(clips, id.0),
            faded: false,
            parts: Vec::new(),
        });
    }
    out
}

/// egui hands widget `id` a click on its box.
fn takes_click(clips: &HashMap<u64, WidgetRect>, id: u64) -> bool {
    clips
        .get(&id)
        .is_some_and(|w| w.enabled && w.sense.senses_click())
}

/// The box of the outermost `Ui` around widget `id` no taller than a row, walking egui's
/// parent `Ui`s, each of which keeps a box of its own.
fn row_box(clips: &HashMap<u64, WidgetRect>, id: u64) -> Option<Rect> {
    let mut at = clips.get(&id)?;
    let mut found = None;
    while let Some(parent) = clips.get(&at.parent_id.value()) {
        if parent.id == at.id || parent.rect.height() > ROW_TALL {
            break;
        }
        found = Some(parent.rect);
        at = parent;
    }
    found
}

/// Labels and windows take a click action in AccessKit, yet a click on one does nothing.
fn is_clickable(node: &Node) -> bool {
    node.supports_action(accesskit::Action::Click)
        && !matches!(node.role(), Role::Label | Role::Window | Role::Dialog)
}

/// A label the app set to take clicks and keyboard focus acts as a control. A label whose
/// words can be selected takes clicks too, yet never focus.
fn takes_focus_and_clicks(clips: &HashMap<u64, WidgetRect>, id: NodeId, role: Role) -> bool {
    role == Role::Label
        && clips
            .get(&id.0)
            .is_some_and(|w| w.sense.senses_click() && w.sense.is_focusable())
}

/// A widget's name: its label, else (for a label) its text, else its `labelled_by` targets,
/// else its hint, like a field's grey words: drawn or not, it names the field.
fn name_of(tree: &Tree, node: &Node) -> String {
    if let Some(l) = node.label().filter(|l| !l.is_empty()) {
        return l.to_owned();
    }
    if node.role() == Role::Label {
        return node.value().unwrap_or_default().to_owned();
    }
    let by: Vec<&str> = node
        .labelled_by()
        .iter()
        .filter_map(|l| tree.nodes.get(l))
        .filter_map(|n| n.label().or_else(|| n.value()))
        .collect();
    if !by.is_empty() {
        return by.join(" ");
    }
    node.placeholder().unwrap_or_default().to_owned()
}

fn value_of(node: &Node) -> String {
    if node.role() == Role::Label {
        return String::new();
    }
    match (node.value(), node.numeric_value()) {
        (Some(v), _) => v.to_owned(),
        (None, Some(n)) => format!("{n}"),
        (None, None) => String::new(),
    }
}

fn state_of(node: &Node, focused: bool) -> String {
    let mut state = Vec::new();
    if node.is_selected() == Some(true) || node.toggled() == Some(accesskit::Toggled::True) {
        state.push("on");
    }
    if node.toggled() == Some(accesskit::Toggled::False) {
        state.push("off");
    }
    match node.is_expanded() {
        Some(true) => state.push("open"),
        Some(false) => state.push("closed"),
        None => {}
    }
    if node.is_disabled() {
        state.push("disabled");
    }
    if focused {
        state.push("focused");
    }
    state.join(",")
}

/// A box that takes clicks yet never reached the AccessKit tree still acts on a click. A
/// fixed floating area's backdrop takes clicks only to raise the area: no control.
fn unseen_clickables(
    clips: &HashMap<u64, WidgetRect>,
    tree: Option<&Tree>,
    rows: &HashSet<u64>,
    screen: Rect,
) -> Vec<Widget> {
    let known = |id: u64| tree.is_some_and(|t| t.nodes.contains_key(&NodeId(id)));
    let mut out: Vec<Widget> = clips
        .values()
        .filter(|w| w.sense.senses_click() && w.visible && !known(w.id.value()))
        .filter(|w| w.id != w.layer_id.id.with("move") && !rows.contains(&w.id.value()))
        .filter(|w| w.interact_rect.is_positive() && w.interact_rect.area() < 0.25 * screen.area())
        .map(|w| unseen_widget(clips, w))
        .collect();
    out.sort_by_key(|w| w.id);
    out
}

/// The boxes egui senses for the later rows of a label or link whose words wrap on a wrapping
/// row layout. Each has an id of its own, while the label's node keeps the first row's id and
/// the box around every row: they are more of the same words, not more controls. A focusable
/// one gets an AccessKit node with no role or words; the rest get none. Each later row starts
/// at the layout's left edge, which tells it from a widget set after the label's last row.
fn later_rows(tree: &Tree, clips: &HashMap<u64, WidgetRect>) -> HashSet<u64> {
    let wrapped: Vec<(&WidgetRect, Rect)> = tree
        .nodes
        .iter()
        .filter(|(_, n)| matches!(n.role(), Role::Label | Role::Link))
        .filter_map(|(id, n)| Some((clips.get(&id.0)?, rect_of(n.bounds()?))))
        .filter(|(first, all)| all.height() > first.rect.height() + 1.0)
        .collect();
    if wrapped.is_empty() {
        return HashSet::new();
    }
    let is_later_row = |w: &WidgetRect| {
        wrapped.iter().any(|(first, all)| {
            w.layer_id == first.layer_id
                && all.expand(1.0).contains_rect(w.rect)
                && w.rect.min.y >= first.rect.max.y - 1.0
                && (w.rect.min.x - all.min.x).abs() < 1.0
        })
    };
    clips
        .values()
        .filter(|w| w.sense.senses_click() && is_later_row(w))
        .map(|w| w.id.value())
        .collect()
}

fn unseen_widget(clips: &HashMap<u64, WidgetRect>, w: &WidgetRect) -> Widget {
    Widget {
        r#ref: String::new(),
        id: w.id.value(),
        role: "unknown".into(),
        name: String::new(),
        value: String::new(),
        elided: None,
        rect: w.rect,
        shown: w.interact_rect,
        hidden: false,
        clickable: true,
        state: match w.enabled {
            true => String::new(),
            false => "disabled".into(),
        },
        container: String::new(),
        viewport: None,
        pane: None,
        layer: Some(w.layer_id),
        covered: false,
        unpainted: false,
        hit_order: None,
        named_id: false,
        by_order: false,
        row_box: row_box(clips, w.id.value()),
        takes_click: w.enabled,
        faded: false,
        parts: Vec::new(),
    }
}

fn for_each_leaf(shape: &Shape, clip: Rect, f: &mut impl FnMut(&Shape, Rect)) {
    if let Shape::Vec(list) = shape {
        for s in list {
            for_each_leaf(s, clip, f);
        }
        return;
    }
    f(shape, clip);
}

/// The frame's text runs, fills, and outlined boxes, in paint order, where they are drawn:
/// a layer scaled after layout, like a popup growing into place, is drawn scaled. `layers`
/// holds each layer's run of `shapes`, when known.
fn paint(
    shapes: &[ClippedShape],
    layers: &[(egui::LayerId, usize)],
    glyphs: Option<&GlyphCheck>,
) -> (Vec<TextRun>, Vec<Fill>, Vec<Rect>) {
    let mut texts = Vec::new();
    let mut fills = Vec::new();
    let mut frames = Vec::new();
    let mut order = 0;
    let mut memo: HashMap<(FontFamily, char), bool> = HashMap::new();
    let mut layer_of = layers
        .iter()
        .flat_map(|(layer, n)| std::iter::repeat_n(*layer, *n));
    for clipped in shapes {
        let layer = layer_of.next();
        let moved = clipped.transform_after_tessellation;
        for_each_leaf(&clipped.shape, clipped.clip_rect, &mut |shape, clip| {
            order += 1;
            // Words drawn with no ink, like a control's glyph shown only under the pointer,
            // are not on screen; a background they carry still is, as a fill.
            if let Shape::Text(t) = shape
                && !t.galley.text().trim().is_empty()
                && sections(t).iter().any(|c| c.color.a() > 0)
            {
                texts.push(TextRun {
                    layer,
                    ..text_run(t, clip, moved, order, glyphs, &mut memo)
                });
                return;
            }
            if let Shape::Rect(r) = shape
                && r.stroke.width > 0.0
                && r.stroke.color.a() > 0
            {
                frames.push(moved.mul_rect(r.rect));
            }
            if let Some((kind, rect, color)) = fill_of(shape) {
                fills.push(Fill {
                    kind,
                    rect: moved.mul_rect(rect),
                    ink: moved.mul_rect(shape.visual_bounding_rect()),
                    clip,
                    color,
                    order,
                    layer,
                    owner: None,
                });
            }
        });
    }
    (texts, fills, frames)
}

/// The box a shape fills, when it fills one.
fn fill_of(shape: &Shape) -> Option<(FillKind, Rect, Color32)> {
    let textured = |id: TextureId| id != TextureId::default();
    let shaped = |fill: Color32, closed: bool, r: Rect| {
        (closed && fill.a() > 0).then_some((FillKind::Shape, r, fill))
    };
    match shape {
        Shape::Rect(r)
            if r.brush
                .as_ref()
                .is_some_and(|b| textured(b.fill_texture_id)) =>
        {
            Some((FillKind::Image, r.rect, r.fill))
        }
        Shape::Rect(r) if r.fill.a() > 0 => Some((FillKind::Color, r.rect, r.fill)),
        Shape::Mesh(m) if textured(m.texture_id) => {
            Some((FillKind::Image, m.calc_bounds(), Color32::WHITE))
        }
        Shape::Callback(c) => Some((FillKind::Callback, c.rect, Color32::TRANSPARENT)),
        Shape::Clear(r) => Some((FillKind::Callback, *r, Color32::TRANSPARENT)),
        Shape::Circle(c) if c.fill.a() > 0 => Some((
            FillKind::Round,
            Rect::from_center_size(c.center, egui::Vec2::splat(2.0 * c.radius)),
            c.fill,
        )),
        Shape::Ellipse(e) if e.fill.a() > 0 && e.angle == 0.0 => Some((
            FillKind::Round,
            Rect::from_center_size(e.center, 2.0 * e.radius),
            e.fill,
        )),
        Shape::Ellipse(e) => shaped(e.fill, true, e.visual_bounding_rect()),
        Shape::Path(p) => shaped(p.fill, p.closed, p.visual_bounding_rect()),
        Shape::Band(b) => shaped(b.fill, true, b.visual_bounding_rect()),
        Shape::Text(t) => blank_background(t),
        Shape::QuadraticBezier(b) => shaped(b.fill, b.closed, b.visual_bounding_rect()),
        Shape::CubicBezier(b) => shaped(b.fill, b.closed, b.visual_bounding_rect()),
        Shape::Mesh(m) if !m.is_empty() => Some((FillKind::Shape, m.calc_bounds(), mesh_color(m))),
        _ => None,
    }
}

/// A plain mesh's colour: its first corner's, or none for a fade that runs to clear, like a
/// list's edge fading over its rows, which marks nothing.
fn mesh_color(m: &egui::epaint::Mesh) -> Color32 {
    match m.vertices.iter().any(|v| v.color.a() == 0) {
        true => Color32::TRANSPARENT,
        false => m.vertices.first().map_or(Color32::TRANSPARENT, |v| v.color),
    }
}

/// Blank words drawn on a background of their own fill its box, like a highlighted gap.
fn blank_background(t: &TextShape) -> Option<(FillKind, Rect, Color32)> {
    let mut colors = t
        .galley
        .job
        .sections
        .iter()
        .map(|s| s.format.background)
        .filter(|c| c.a() > 0);
    let first = colors.next()?;
    let kind = match colors.all(|c| c == first) {
        true => FillKind::Color,
        false => FillKind::Shape,
    };
    Some((kind, t.visual_bounding_rect(), first))
}

/// `moved` is the transform the renderer applies after layout.
fn text_run(
    t: &TextShape,
    clip: Rect,
    moved: TSTransform,
    order: usize,
    glyphs: Option<&GlyphCheck>,
    memo: &mut HashMap<(FontFamily, char), bool>,
) -> TextRun {
    let galley = &t.galley;
    // Turned text, like a chart's side label, fills the box its turned corners span; which
    // characters a clip trims is no longer a matter of left and right.
    let turned = t.angle != 0.0;
    let rows: Vec<Rect> = match turned {
        true => vec![t.visual_bounding_rect()],
        false => row_boxes(galley)
            .map(|r| r.translate(t.pos.to_vec2()))
            .collect(),
    };
    let rows: Vec<Rect> = rows.into_iter().map(|r| moved.mul_rect(r)).collect();
    let rect = rows.iter().fold(Rect::NOTHING, |all, r| all.union(*r));
    let trimmed = !turned && (rect.min.x < clip.min.x - 0.5 || rect.max.x > clip.max.x + 0.5);
    TextRun {
        text: galley.text().to_owned(),
        drawn: galley.elided.then(|| drawn_chars(galley)),
        visible: trimmed.then(|| visible_chars(t, clip, moved)),
        rect,
        rows,
        clip,
        color: text_color(t, first_format(t)),
        bg: Color32::TRANSPARENT,
        size: first_format(t).map_or(0.0, |f| f.font_id.size),
        sections: sections(t),
        elided: galley.elided,
        missing: glyphs
            .map(|g| missing_glyphs(&galley.job, g, memo))
            .unwrap_or_default(),
        order,
        layer: None,
        owner: None,
        item: None,
        faded: false,
    }
}

/// Each row's box, the first without the room egui leaves before words that go on from a
/// widget earlier in a wrapped line. A section's background margin stays in, as it is drawn.
fn row_boxes(galley: &Galley) -> impl Iterator<Item = Rect> + '_ {
    let lead = galley.job.sections.first().map_or(0.0, |s| s.leading_space);
    galley.rows.iter().enumerate().map(move |(i, r)| {
        let mut rect = r.rect();
        if i == 0 {
            rect.min.x = (rect.min.x + lead).min(rect.max.x);
        }
        rect
    })
}

fn first_format(t: &TextShape) -> Option<&TextFormat> {
    t.galley.job.sections.first().map(|s| &s.format)
}

/// The override colour, else the section's own, else the painter's fallback, faded as drawn.
fn text_color(t: &TextShape, format: Option<&TextFormat>) -> Color32 {
    t.override_text_color
        .or_else(|| {
            format
                .map(|f| f.color)
                .filter(|c| *c != Color32::PLACEHOLDER)
        })
        .unwrap_or(t.fallback_color)
        .gamma_multiply(t.opacity_factor)
}

/// Each style the run's visible words are drawn in, once.
fn sections(t: &TextShape) -> Vec<Section> {
    let job = &t.galley.job;
    let mut out: Vec<Section> = Vec::new();
    for s in &job.sections {
        let words = job
            .text
            .get(s.byte_range.start.0..s.byte_range.end.0)
            .unwrap_or_default();
        let section = Section {
            color: text_color(t, Some(&s.format)),
            background: s.format.background,
            size: s.format.font_id.size,
        };
        if words.trim().is_empty() || out.contains(&section) {
            continue;
        }
        out.push(section);
    }
    out
}

/// The characters laid out, ellipsis included.
fn drawn_chars(galley: &Galley) -> String {
    galley
        .rows
        .iter()
        .flat_map(|r| r.row.glyphs.iter().map(|g| g.chr))
        .collect()
}

/// The characters whose middles fall inside the clip's width, as drawn.
fn visible_chars(t: &TextShape, clip: Rect, moved: TSTransform) -> String {
    let mut out = String::new();
    for row in &t.galley.rows {
        for g in &row.row.glyphs {
            let mid = t.pos.x + row.pos.x + g.pos.x + g.advance_width / 2.0;
            let mid = moved.mul_pos(Pos2::new(mid, 0.0)).x;
            if (clip.min.x..=clip.max.x).contains(&mid) {
                out.push(g.chr);
            }
        }
    }
    out
}

fn missing_glyphs(
    job: &egui::text::LayoutJob,
    glyphs: &GlyphCheck,
    memo: &mut HashMap<(FontFamily, char), bool>,
) -> Vec<char> {
    let mut out = Vec::new();
    for section in &job.sections {
        let family = &section.format.font_id.family;
        for c in job
            .text
            .get(section.byte_range.start.0..section.byte_range.end.0)
            .unwrap_or_default()
            .chars()
        {
            if c.is_whitespace() || c.is_control() || out.contains(&c) {
                continue;
            }
            let has = *memo
                .entry((family.clone(), c))
                .or_insert_with(|| glyphs.has(family, c));
            if !has {
                out.push(c);
            }
        }
    }
    out
}

/// The smallest widget `holds` accepts. Visible paint belongs to a visible widget near its
/// point; paint clipped away whole belongs to a hidden widget, or to one whose words a clip
/// trims while its box still shows, like a field at a list's edge.
fn smallest_holder(
    widgets: &[Widget],
    grid: &Grid,
    p: Pos2,
    visible: bool,
    holds: &impl Fn(&Widget) -> bool,
) -> Option<usize> {
    // Equal boxes (a click box laid exactly over a control) tie on area; the grid's order is a
    // hash order, so break the tie on something fixed: a named widget first, then the earlier one.
    let smallest = |a: &usize, b: &usize| {
        let (wa, wb) = (&widgets[*a], &widgets[*b]);
        wa.rect
            .area()
            .total_cmp(&wb.rect.area())
            .then_with(|| wa.name.is_empty().cmp(&wb.name.is_empty()))
            .then_with(|| a.cmp(b))
    };
    match visible {
        true => grid
            .near(p)
            .iter()
            .map(|i| *i as usize)
            .filter(|i| holds(&widgets[*i]))
            .min_by(smallest),
        false => (0..widgets.len())
            .filter(|i| holds(&widgets[*i]))
            .min_by(smallest),
    }
}

/// The smallest widget whose box holds the point, on layer `on` when the paint's layer is
/// known. A scroll bar paints no words, yet it lies over the rows it scrolls.
fn owner_at(
    widgets: &[Widget],
    grid: &Grid,
    p: Pos2,
    visible: bool,
    on: Option<egui::LayerId>,
) -> Option<usize> {
    let holds = |w: &Widget| {
        let r = match visible {
            true => w.shown,
            false => w.rect,
        };
        r.expand(0.5).contains(p) && !w.is_scrollbar() && on.is_none_or(|l| w.layer == Some(l))
    };
    smallest_holder(widgets, grid, p, visible, &holds)
}

/// Where to look for paint's owner: a point on the part that shows, else on the whole box,
/// and whether any part shows.
fn probe(rect: Rect, clip: Rect, at: fn(&Rect) -> Pos2) -> (Pos2, bool) {
    let shown = rect.intersect(clip);
    match shown.is_positive() {
        true => (at(&shown), true),
        false => (at(&rect), false),
    }
}

/// Just inside a run's left end: cut text spills past its widget on the right, and the left
/// end of a label set flush against the one before it lies on that one's edge too.
fn just_inside_left(r: &Rect) -> Pos2 {
    r.left_center() + egui::vec2(r.width().min(2.0) / 2.0, 0.0)
}

/// Where a run's words start: its first row that holds any. Words that go on from a widget
/// earlier in a wrapped line start partway along the run's box, whose left end lies on that
/// widget.
fn first_row(t: &TextRun) -> Rect {
    t.rows
        .iter()
        .copied()
        .find(|r| r.width() > 0.0)
        .unwrap_or(t.rect)
}

/// `fill_grid` indexes the fills' shown parts.
fn assign_owners(
    widgets: &[Widget],
    texts: &mut [TextRun],
    fills: &mut [Fill],
    fill_grid: &Grid,
    screen: Rect,
) {
    let grid = Grid::new(
        screen,
        widgets.iter().map(|w| match w.hidden {
            true => Rect::NOTHING,
            false => w.shown.expand(0.5),
        }),
    );
    // A fill belongs to a widget only when the widget's box holds it whole, so a window's
    // shadow never reads as part of the checkbox its middle lands on; and only to a widget
    // on the layer that drew it, so a page's paint never reads as part of a window over it.
    for f in fills.iter_mut() {
        let (p, visible) = probe(f.rect, f.clip, Rect::center);
        let shown = f.shown();
        let holds = |w: &Widget| {
            let inside = match visible {
                true => w.shown.expand(1.0).contains_rect(shown),
                false => w.rect.expand(1.0).contains_rect(f.rect),
            };
            inside && f.layer.is_none_or(|l| w.layer == Some(l))
        };
        f.owner = owner_at(widgets, &grid, p, visible, f.layer)
            .filter(|o| holds(&widgets[*o]))
            .or_else(|| smallest_holder(widgets, &grid, p, visible, &holds));
    }
    for t in texts.iter_mut() {
        let (p, visible) = probe(first_row(t), t.clip, just_inside_left);
        let on = t
            .layer
            .or_else(|| layer_under(widgets, fills, fill_grid, p, t.order));
        t.owner = owner_at(widgets, &grid, p, visible, on);
    }
}

/// The floating layer paint at `p` lies on: that of the window or popup whose opaque fill lies
/// last under it before `order`. A widget on the page beneath the window cannot own it.
fn layer_under(
    widgets: &[Widget],
    fills: &[Fill],
    grid: &Grid,
    p: Pos2,
    order: usize,
) -> Option<egui::LayerId> {
    grid.near(p)
        .iter()
        .map(|i| &fills[*i as usize])
        .filter(|f| f.kind == FillKind::Color && f.color.a() >= 128)
        .filter(|f| f.order < order && f.shown().contains(p))
        .max_by_key(|f| f.order)
        .and_then(|f| f.owner)
        .and_then(|o| widgets[o].floating_layer())
}

/// The colour under each run: the page, then every fill painted before the run over its middle.
/// `grid` indexes the fills' shown parts.
fn backgrounds(texts: &mut [TextRun], fills: &[Fill], grid: &Grid, page_bg: Color32) {
    for t in texts.iter_mut() {
        let p = t.shown().center();
        t.bg = grid
            .near(p)
            .iter()
            .map(|i| &fills[*i as usize])
            .filter(|f| f.order < t.order && f.shown().contains(p))
            .fold(page_bg, |bg, f| paint_over(bg, f, p));
    }
}

/// Words drawn in the colour of a known background they sit on leave no mark on screen, so
/// the scene leaves them out as it does words drawn with no ink.
fn blends_in(t: &TextRun) -> bool {
    t.bg.a() == 255
        && t.sections
            .iter()
            .all(|c| c.background.a() == 0 && t.bg.blend(c.color) == t.bg)
}

/// The colour at `p` once `f` paints over `bg`. Paint whose colour at a point the scene cannot
/// tell, like an image or a path, leaves it unknown: transparent, until an opaque fill covers it.
fn paint_over(bg: Color32, f: &Fill, p: Pos2) -> Color32 {
    match f.kind {
        FillKind::Color => bg.blend(f.color),
        FillKind::Round => match in_ellipse(f.rect, p) {
            true => bg.blend(f.color),
            false => bg,
        },
        FillKind::Shape | FillKind::Image | FillKind::Callback => Color32::TRANSPARENT,
    }
}

/// `p` lies in the ellipse `r` holds.
fn in_ellipse(r: Rect, p: Pos2) -> bool {
    let d = (p - r.center()) / (r.size() / 2.0).max(egui::Vec2::splat(f32::EPSILON));
    d.length_sq() <= 1.0
}

/// How much more solid a colour must show elsewhere for words in it to read faded.
const FADE_RATIO: u16 = 2;

/// Marks each run whose every section is see-through in a colour some section shows at least
/// [`FADE_RATIO`] times as solid. Call it only while the pointer rests on the window.
fn mark_faded(texts: &mut [TextRun]) {
    // A page draws its words in a few colours: compare against each once.
    let mut inks: Vec<[u8; 4]> = texts
        .iter()
        .flat_map(|t| &t.sections)
        .map(|c| c.color.to_srgba_unmultiplied())
        .collect();
    inks.sort_unstable();
    inks.dedup();
    let faded = |c: &Section| {
        let [r, g, b, a] = c.color.to_srgba_unmultiplied();
        let same = |x: u8, y: u8| x.abs_diff(y) <= 2;
        a < 255
            && inks.iter().any(|[ir, ig, ib, ia]| {
                same(r, *ir)
                    && same(g, *ig)
                    && same(b, *ib)
                    && u16::from(*ia) >= FADE_RATIO * u16::from(a)
            })
    };
    for t in texts.iter_mut() {
        t.faded = !t.sections.is_empty() && t.sections.iter().all(faded);
    }
}

/// A widget reads faded when every run listed under it is. Words on a disabled control are
/// see-through as egui draws them, so they never read faded.
fn mark_faded_widgets(widgets: &mut [Widget], texts: &[TextRun]) {
    let disabled = |i: Option<usize>| i.is_some_and(|i| widgets[i].is_disabled());
    let mut runs: HashMap<usize, bool> = HashMap::new();
    for t in texts {
        if let Some(i) = t.item {
            let faded = t.faded && !disabled(t.item) && !disabled(t.owner);
            *runs.entry(i).or_insert(true) &= faded;
        }
    }
    for (i, faded) in runs {
        widgets[i].faded = faded;
    }
}

/// Each control that draws two or more runs of words lists them, left to right, so the room
/// between them shows, like an empty column in a row that is one button.
fn list_parts(widgets: &mut [Widget], texts: &[TextRun]) {
    let mut runs: HashMap<usize, Vec<&TextRun>> = HashMap::new();
    for t in texts.iter().filter(|t| t.shown().is_positive()) {
        if let Some(i) = t.item.filter(|i| widgets[*i].clickable) {
            runs.entry(i).or_default().push(t);
        }
    }
    for (i, mut ws) in runs.into_iter().filter(|(_, ws)| ws.len() > 1) {
        ws.sort_by(|a, b| a.rect.min.x.total_cmp(&b.rect.min.x));
        widgets[i].parts = ws
            .iter()
            .map(|t| (t.text.trim().to_owned(), t.rect.min.x, t.rect.max.x))
            .collect();
    }
}

/// The runs each widget owns, in paint order.
fn runs_by_owner(texts: &[TextRun]) -> HashMap<usize, Vec<usize>> {
    let mut runs: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, t) in texts.iter().enumerate() {
        if let Some(o) = t.owner {
            runs.entry(o).or_default().push(i);
        }
    }
    runs
}

/// An unnamed widget takes the words it paints, like a button drawn with a painter. A run
/// its words hold is listed under it, unless the widget paints its words apart.
fn name_from_paint(widgets: &mut [Widget], texts: &mut [TextRun]) {
    for (o, runs) in runs_by_owner(texts) {
        let w = &mut widgets[o];
        if w.name.is_empty() && w.value.is_empty() {
            w.name = runs
                .iter()
                .map(|i| texts[*i].text.trim())
                .collect::<Vec<_>>()
                .join(" ");
        }
        if paints_apart(w, runs.len()) {
            continue;
        }
        for i in runs {
            let t = &mut texts[i];
            let words = t.text.trim();
            if !w.name.contains(words) && !w.value.contains(words) {
                continue;
            }
            t.item = Some(o);
            if t.drawn.is_some() {
                w.elided = t.drawn.clone();
            }
        }
    }
}

/// A tall widget that paints two or more runs of words, like a chart with its callouts: each
/// run reads as a row of its own with its own box, since folded into the widget's words it
/// would lose its place, and a long name cuts the later ones off.
fn paints_apart(w: &Widget, runs: usize) -> bool {
    runs > 1 && w.rect.height() > ROW_TALL && !w.is_window() && !w.is_text_input()
}

/// A label sits where its words are drawn. egui gives some labels the box of a larger
/// control, like a picker whose label names the picker and its words together.
fn fit_labels_to_words(widgets: &mut [Widget], texts: &[TextRun]) {
    let mut words: HashMap<usize, (Rect, Rect)> = HashMap::new();
    for t in texts {
        let Some(o) = t.item.filter(|o| widgets[*o].role == "label") else {
            continue;
        };
        let (rect, shown) = words.entry(o).or_insert((Rect::NOTHING, Rect::NOTHING));
        *rect = rect.union(t.rect);
        if t.shown().is_positive() {
            *shown = shown.union(t.shown());
        }
    }
    for (o, (rect, shown)) in words {
        let w = &mut widgets[o];
        w.shown = w.shown.intersect(shown);
        w.rect = rect;
        w.hidden = rect.is_positive() && !w.shown.is_positive();
    }
}

/// Text no widget's words account for becomes a widget of its own.
fn add_text_items(widgets: &mut Vec<Widget>, texts: &mut [TextRun], viewports: &[Viewport]) {
    for t in texts.iter_mut().filter(|t| t.item.is_none()) {
        let owner = t.owner.map(|o| &widgets[o]);
        let shown = t.shown();
        let item = Widget {
            name: t.text.clone(),
            elided: t.drawn.clone(),
            hidden: !shown.is_positive(),
            viewport: owner
                .and_then(|w| w.viewport)
                .or_else(|| viewport_of(viewports, t.clip)),
            layer: t.layer.or_else(|| owner.and_then(|w| w.layer)),
            ..paint_item("text", t.rect, shown, owner)
        };
        t.item = Some(widgets.len());
        widgets.push(item);
    }
}

/// An image or custom paint that shows and no widget owns becomes a widget of its own. A
/// window holds such paint without owning it.
fn add_fill_items(widgets: &mut Vec<Widget>, fills: &[Fill], viewports: &[Viewport]) {
    let unreadable = |f: &&Fill| matches!(f.kind, FillKind::Image | FillKind::Callback);
    for f in fills.iter().filter(unreadable) {
        let owner = f.owner.map(|o| &widgets[o]);
        let shown = f.shown();
        if owner.is_some_and(|w| !w.is_window()) || !shown.is_positive() {
            continue;
        }
        let role = match f.kind {
            FillKind::Image => "image",
            _ => "canvas",
        };
        let item = Widget {
            viewport: viewport_of(viewports, f.clip),
            layer: f.layer.or_else(|| owner.and_then(|w| w.layer)),
            ..paint_item(role, f.rect, shown, owner)
        };
        widgets.push(item);
    }
}

/// The smallest side and the least area a shape needs to read as one: a legend's swatch or a
/// grid line is too small to aim at, and a page of them would bury the rows.
const SHAPE_SIDE: f32 = 3.0;
const SHAPE_AREA: f32 = 144.0;

/// A filled shape no control accounts for, like a chart's bar or slice, becomes a widget of
/// its own, so where it sits reads without a picture, and owns its fill, so what paints over
/// it later reads as covering it. A box or a round that holds words or a widget is their
/// background, not a mark, and stays out; a path or mesh's box is no guide to what it holds,
/// so it stays in.
fn add_shape_items(
    widgets: &mut Vec<Widget>,
    fills: &mut [Fill],
    texts: &[TextRun],
    viewports: &[Viewport],
    screen: Rect,
) {
    let words = Grid::new(screen, texts.iter().map(TextRun::shown));
    let boxes = Grid::new(
        screen,
        widgets.iter().map(|w| match w.id == 0 || w.hidden {
            true => Rect::NOTHING,
            false => w.shown,
        }),
    );
    // The whole box, as a clip may trim a header band down to a sliver its words miss; and
    // only what lies on its layer, as a card over a bar holds none of the bar's.
    let holds = |f: &Fill| {
        let r = f.rect;
        let on = |l: Option<egui::LayerId>| f.layer.is_none() || l.is_none() || l == f.layer;
        let held = |c: Pos2, l| r.contains(c) && on(l);
        words
            .over(r)
            .any(|i| held(texts[i].shown().center(), texts[i].layer))
            || boxes
                .over(r)
                .any(|i| held(widgets[i].shown.center(), widgets[i].layer))
    };
    // A window holds a chart drawn on it with no widget of its own.
    let free = |f: &Fill| {
        f.owner.is_none_or(|o| {
            let w = &widgets[o];
            w.is_window() || (w.rect.height() > ROW_TALL && !w.is_text_input())
        })
    };
    let sized = |r: Rect| {
        r.width().min(r.height()) >= SHAPE_SIDE
            && r.area() >= SHAPE_AREA
            && r.area() <= 0.25 * screen.area()
    };
    let marks: Vec<usize> = (0..fills.len())
        .filter(|i| {
            let f = &fills[*i];
            matches!(f.kind, FillKind::Color | FillKind::Round | FillKind::Shape)
                && f.color.a() > 0
                && f.shown().is_positive()
                && sized(f.rect)
                && free(f)
                && (f.kind == FillKind::Shape || !holds(f))
        })
        .collect();
    for i in marks {
        let f = &fills[i];
        let owner = f.owner.map(|o| &widgets[o]);
        let item = Widget {
            viewport: owner
                .and_then(|w| w.viewport)
                .or_else(|| viewport_of(viewports, f.clip)),
            layer: f.layer.or_else(|| owner.and_then(|w| w.layer)),
            ..paint_item("shape", f.ink, f.ink.intersect(f.clip), owner)
        };
        fills[i].owner = Some(widgets.len());
        widgets.push(item);
    }
}

/// A shown widget for paint, in its owner's window and layer.
fn paint_item(role: &str, rect: Rect, shown: Rect, owner: Option<&Widget>) -> Widget {
    Widget {
        r#ref: String::new(),
        id: 0,
        role: role.into(),
        name: String::new(),
        value: String::new(),
        elided: None,
        rect,
        shown,
        hidden: false,
        clickable: false,
        state: String::new(),
        container: owner.map(window_of).unwrap_or_default(),
        viewport: None,
        pane: owner.and_then(|w| w.pane),
        layer: owner.and_then(|w| w.layer),
        covered: false,
        unpainted: false,
        hit_order: None,
        named_id: false,
        by_order: false,
        row_box: None,
        takes_click: false,
        faded: false,
        parts: Vec::new(),
    }
}

/// The named window a widget is or sits in.
fn window_of(w: &Widget) -> String {
    match w.is_window() {
        true => w.name.clone(),
        false => w.container.clone(),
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

/// How far past a widget's box its own paint may reach: a hovered button's frame grows by a
/// point, and a stroke draws half its width outside the box it outlines.
const OWN_PAINT_REACH: f32 = 3.0;

/// The box of every shape the frame draws with ink, as drawn. A shape drawn wholly
/// transparent, like a control's frame and words while the pointer is away, leaves no mark,
/// and neither does a shape a hidden `Ui` adds, which is a no-op.
fn marks(shapes: &[ClippedShape]) -> Vec<Rect> {
    let mut out = Vec::new();
    for clipped in shapes {
        let moved = clipped.transform_after_tessellation;
        for_each_leaf(&clipped.shape, clipped.clip_rect, &mut |shape, _| {
            let r = shape.visual_bounding_rect();
            if has_ink(shape) && r.is_finite() && !r.is_negative() {
                out.push(moved.mul_rect(r));
            }
        });
    }
    out
}

/// The shape puts some colour on screen: a fill, a stroke, words, or a vertex that is not
/// wholly transparent. Paint the scene cannot read, like a callback, counts as ink.
fn has_ink(shape: &Shape) -> bool {
    let line = |s: &egui::Stroke| s.width > 0.0 && s.color.a() > 0;
    let path = |s: &egui::epaint::PathStroke| {
        s.width > 0.0
            && match s.color {
                egui::epaint::ColorMode::Solid(c) => c.a() > 0,
                egui::epaint::ColorMode::UV(_) => true,
            }
    };
    match shape {
        Shape::Noop | Shape::Vec(_) => false,
        Shape::Text(t) => text_has_ink(t),
        Shape::Rect(r) => r.fill.a() > 0 || line(&r.stroke),
        Shape::Circle(c) => c.fill.a() > 0 || line(&c.stroke),
        Shape::Ellipse(e) => e.fill.a() > 0 || line(&e.stroke),
        Shape::Band(b) => b.fill.a() > 0 || line(&b.stroke),
        Shape::LineSegment { stroke, .. } => line(stroke),
        Shape::Path(p) => p.fill.a() > 0 || path(&p.stroke),
        Shape::QuadraticBezier(b) => b.fill.a() > 0 || path(&b.stroke),
        Shape::CubicBezier(b) => b.fill.a() > 0 || path(&b.stroke),
        Shape::Mesh(m) => m.vertices.iter().any(|v| v.color.a() > 0),
        Shape::Callback(_) | Shape::Clear(_) => true,
    }
}

/// Words with ink of their own, a background, or a line under or through them.
fn text_has_ink(t: &TextShape) -> bool {
    let line = |s: &egui::Stroke| s.width > 0.0 && s.color.a() > 0;
    let words = !t.galley.text().trim().is_empty() && sections(t).iter().any(|c| c.color.a() > 0);
    let marks = t.galley.job.sections.iter().any(|s| {
        s.format.background.a() > 0 || line(&s.format.underline) || line(&s.format.strikethrough)
    });
    words || marks || line(&t.underline)
}

/// A widget on screen that no shape is drawn inside, not even a clear one, like a control
/// faded out until its row is hovered: it shows nothing, so the rows leave it out. A box with
/// no role of its own, laid over other widgets only to take clicks, draws nothing either when
/// all the paint inside it lies inside a smaller widget.
fn mark_unpainted(widgets: &mut [Widget], marks: &[Rect], screen: Rect) {
    let grid = Grid::new(screen, marks.iter().copied());
    let boxes = Grid::new(
        screen,
        widgets.iter().map(|w| match w.hidden {
            true => Rect::NOTHING,
            false => w.rect.expand(OWN_PAINT_REACH),
        }),
    );
    let mut unpainted = vec![false; widgets.len()];
    for (i, w) in widgets.iter().enumerate() {
        if w.id == 0 || w.hidden || !w.rect.intersects(screen) {
            continue;
        }
        let reach = w.rect.expand(OWN_PAINT_REACH);
        let others = |m: Rect| {
            boxes.near(m.center()).iter().map(|o| *o as usize).any(|o| {
                let other = &widgets[o];
                o != i
                    && other.rect.area() < w.rect.area()
                    && same_layer(other, w)
                    && other.rect.expand(OWN_PAINT_REACH).contains_rect(m)
            })
        };
        let own = |m: &Rect| reach.contains_rect(*m) && (w.role != "unknown" || !others(*m));
        unpainted[i] = !grid.over(w.rect).any(|m| own(&marks[m]));
    }
    for (w, u) in widgets.iter_mut().zip(unpainted) {
        w.unpainted = u;
    }
}

/// Both sit on one layer, when egui reported each one's.
fn same_layer(a: &Widget, b: &Widget) -> bool {
    a.layer.is_none() || b.layer.is_none() || a.layer == b.layer
}

/// Top to bottom, then left to right, keeping every index into the widgets in step.
fn sort_widgets(widgets: &mut Vec<Widget>, texts: &mut [TextRun], fills: &mut [Fill]) {
    let keys: Vec<(f32, f32, u64)> = widgets
        .iter()
        .map(|w| (w.rect.min.y, w.rect.min.x, w.id))
        .collect();
    let mut order: Vec<usize> = (0..widgets.len()).collect();
    order.sort_by(|a, b| {
        let (x, y) = (keys[*a], keys[*b]);
        x.0.total_cmp(&y.0)
            .then(x.1.total_cmp(&y.1))
            .then(x.2.cmp(&y.2))
    });
    let mut new_index = vec![0; order.len()];
    for (new, old) in order.iter().enumerate() {
        new_index[*old] = new;
    }
    let mut old: Vec<Option<Widget>> = widgets.drain(..).map(Some).collect();
    widgets.extend(order.iter().filter_map(|i| old[*i].take()));
    for t in texts.iter_mut() {
        t.owner = t.owner.map(|o| new_index[o]);
        t.item = t.item.map(|o| new_index[o]);
    }
    for f in fills.iter_mut() {
        f.owner = f.owner.map(|o| new_index[o]);
    }
}
