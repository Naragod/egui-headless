//! The scene model: widgets from the AccessKit tree and egui's clipped widget boxes, paint
//! from the shape list, and the join between them.

use super::grid::Grid;
use super::paint::{marks, paint};
use super::refs::TALL as ROW_TALL;
use super::tree::{NamedIds, Tree, hit_orders, later_rows, tree_widgets, unseen_clickables};
use super::viewports::viewport_of;
use super::{Fill, FillKind, FrameCapture, Scene, Section, TextRun, Viewport, Widget};
use ahash::{AHashMap as HashMap, AHashSet as HashSet};
use egui::{Color32, Pos2, Rect, WidgetRect};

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

/// How far past a widget's box its own paint may reach: a hovered button's frame grows by a
/// point, and a stroke draws half its width outside the box it outlines.
const OWN_PAINT_REACH: f32 = 3.0;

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
