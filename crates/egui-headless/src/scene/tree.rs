//! Widgets from the AccessKit tree, and the ones egui lists that the tree leaves out.

use super::refs::TALL as ROW_TALL;
use super::viewports::viewports;
use super::{Viewport, Widget};
use accesskit::{Node, NodeId, Role};
use ahash::{AHashMap as HashMap, AHashSet as HashSet};
use egui::{Pos2, Rect, Vec2, WidgetRect};

/// Tells an id the app chose from one egui numbered by place. egui numbers a widget from the
/// `Ui` it sits in, counting each widget and child `Ui` added there before it (egui 0.38,
/// `Ui::next_auto_id`), so any id off that count is the app's own.
#[derive(Default)]
pub(super) struct NamedIds {
    /// How many widgets and child `Ui`s each parent `Ui` holds, by its id.
    children: HashMap<u64, u64>,
    /// The ids numbered so far in each parent `Ui`, and how many places that took, by its id.
    numbered: HashMap<u64, (HashSet<u64>, u64)>,
}

impl NamedIds {
    pub(super) fn is_named(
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
        // egui numbers from just past the parent's own id, or for a root `Ui` from its "auto"
        // child, one a widget or child `Ui`. There is room for widgets that take more than one.
        let starts = [parent.value().wrapping_add(1), parent.with("auto").value()];
        let room = 4 * children + 32;
        let (numbered, tried) = self.numbered.entry(parent.value()).or_default();
        while !numbered.contains(&id) && *tried < room {
            numbered.extend(starts.map(|s| egui::Id::unique(s.wrapping_add(*tried)).value()));
            *tried += 1;
        }
        !numbered.contains(&id)
    }
}

/// Each widget's place in egui's list for its layer. The boxes come layer by layer, each
/// layer's in egui's order.
pub(super) fn hit_orders(rects: &[WidgetRect]) -> HashMap<u64, usize> {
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
pub(super) fn tree_widgets(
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

pub(super) struct Tree<'a> {
    pub(super) nodes: HashMap<NodeId, &'a Node>,
    pub(super) parent: HashMap<NodeId, NodeId>,
    focus: NodeId,
}

impl<'a> Tree<'a> {
    pub(super) fn new(update: &'a accesskit::TreeUpdate) -> Self {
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

pub(super) fn rect_of(b: accesskit::Rect) -> Rect {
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
pub(super) fn unseen_clickables(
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
pub(super) fn later_rows(tree: &Tree, clips: &HashMap<u64, WidgetRect>) -> HashSet<u64> {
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
