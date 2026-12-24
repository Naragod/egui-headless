//! One frame's scene: widgets from the AccessKit update, paint from the shape list,
//! graded flags, and the text formats agents read. Pure: no GPU, no clock, no I/O.

mod align;
mod edges;
mod flags;
mod grid;
mod model;
mod pointer;
mod refs;
#[cfg(test)]
mod tests;
mod tooltip;
mod write;

pub use edges::edges;
pub use pointer::{Blocked, PointerLayers, aim_points, pointer_layers};
pub use refs::{RefBook, refs_in};
pub use tooltip::{Anchor, Tooltip, TooltipLayer, hover_lines, tooltip_layers};
pub use write::{
    at_a_glance, diff, find, find_with, focus_line, holds_words, hover_card, key_diff,
    reads_differ, rows_differ, write,
};

use crate::protocol::Severity;
use egui::epaint::ClippedShape;
use egui::{Color32, FontFamily, Pos2, Rect, Vec2};
use std::sync::Arc;

/// One thing on screen an agent can read or act on: an AccessKit widget, or text, an image,
/// or custom paint no widget accounts for.
#[derive(Clone, Debug, PartialEq)]
pub struct Widget {
    pub r#ref: String,
    /// The egui id; 0 for paint no widget owns.
    pub id: u64,
    pub role: String,
    /// The words the widget carries: its label, its `labelled_by` targets, or the text it paints.
    pub name: String,
    /// What a text box holds or a slider is set to.
    pub value: String,
    /// The words as drawn when the text is cut short with an ellipsis.
    pub elided: Option<String>,
    /// The full box, scrolled out or not.
    pub rect: Rect,
    /// The part its clips let show; not positive when hidden.
    pub shown: Rect,
    /// Clipped fully out of view by a scroll area or the window.
    pub hidden: bool,
    pub clickable: bool,
    pub state: String,
    /// The nearest named window or dialog; empty for the page itself.
    pub container: String,
    /// Index into [`Scene::viewports`] of the scroll area it sits in.
    pub viewport: Option<usize>,
    /// The AccessKit id of the panel it sits in, like a side bar; `None` outside any.
    pub pane: Option<u64>,
    /// The egui layer it sits on, when egui reported its box.
    pub layer: Option<egui::LayerId>,
    /// Shown, yet mostly under later paint, like page text under a window, or under a layer
    /// that takes the pointer there, like a modal or a pop-up's backdrop.
    pub covered: bool,
    /// On screen, yet no shape is drawn inside its box, like a control faded out until its
    /// row is hovered, or a box laid over a row only to take its clicks.
    pub unpainted: bool,
    /// Its place in egui's list of widgets on its layer, when egui reported its box: of two
    /// that hold a point, egui hands the click to the later one.
    pub hit_order: Option<usize>,
    /// Its egui id is one the app chose, like a picker's `id_salt`, rather than one egui
    /// numbered by place: its ref follows the id, so it keeps it as its words change.
    pub named_id: bool,
    /// Only its place among widgets alike, or among all, tells its ref: in another run the
    /// same ref may name another widget.
    pub by_order: bool,
    /// The box of the outermost `Ui` around it no taller than a row, like the `horizontal` a
    /// task's box and words sit in; `None` when the `Ui` it sits in is taller.
    pub row_box: Option<Rect>,
    /// egui hands it a click on its box: a control, or words the reader may select, which
    /// take a click though they are no control.
    pub takes_click: bool,
    /// Every run of its words is faded under a live hover, as [`TextRun::faded`] says.
    pub faded: bool,
    /// The runs of words a control draws, left to right, when it draws two or more, like a
    /// row that is one button: each run's words and its left and right edges.
    pub parts: Vec<(String, f32, f32)>,
}

#[derive(Clone, Debug)]
pub struct TextRun {
    /// The text as laid out, before any ellipsis.
    pub text: String,
    /// The words drawn, ellipsis included, when they differ from `text`.
    pub drawn: Option<String>,
    /// The characters a clip lets show, when it trims the run sideways.
    pub visible: Option<String>,
    pub rect: Rect,
    /// The box of each row as drawn, from its first glyph: a run that starts partway along a
    /// wrapped line fills only part of its `rect`.
    pub rows: Vec<Rect>,
    pub clip: Rect,
    /// The first section's colour.
    pub color: Color32,
    /// The colour under the run from the paint before it, before any section's own background;
    /// not opaque when unknown, like over an image.
    pub bg: Color32,
    /// The first section's size.
    pub size: f32,
    /// Each style the run is drawn in, once.
    pub sections: Vec<Section>,
    pub elided: bool,
    /// Characters the fonts lack, drawn as a replacement box.
    pub missing: Vec<char>,
    /// Paint order across the whole frame.
    pub order: usize,
    /// The egui layer that drew it, when known.
    pub layer: Option<egui::LayerId>,
    /// The widget whose box holds the run.
    pub owner: Option<usize>,
    /// The widget the run is listed under: its owner when the owner's words hold it, else its own.
    pub item: Option<usize>,
    /// Drawn see-through while the pointer rests on the window, in a colour other words show
    /// at least twice as solid: a hover that fades the rest to pick one thing out.
    pub faded: bool,
}

/// One style a run is drawn in: words of one colour on their own background, at one size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section {
    pub color: Color32,
    /// Transparent when the words carry no background of their own.
    pub background: Color32,
    pub size: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillKind {
    Color,
    Image,
    /// Paint the scene cannot read: a paint callback's own GPU drawing, or a hole cleared so
    /// a view drawn under the window shows through.
    Callback,
    /// A filled circle or ellipse: its colour shows inside the ellipse its box holds.
    Round,
    /// A filled path, curve, or plain mesh: its colour shows somewhere in its box.
    Shape,
}

/// A filled box, a round or other filled shape, an image, or a paint callback.
#[derive(Clone, Debug)]
pub struct Fill {
    pub kind: FillKind,
    pub rect: Rect,
    /// The box its paint covers as drawn, an outline included: a round's stroke runs past the
    /// box it fills.
    pub ink: Rect,
    pub clip: Rect,
    pub color: Color32,
    pub order: usize,
    /// The egui layer that drew it, when known.
    pub layer: Option<egui::LayerId>,
    pub owner: Option<usize>,
}

/// A scroll area that clips its content, found from its scroll bars.
#[derive(Clone, Debug)]
pub struct Viewport {
    /// The part of the content on screen.
    pub rect: Rect,
    /// The whole content, scrolled out or not: a list that lays out only the rows in view
    /// still spans every row.
    pub content: Rect,
    /// Scrolls up and down.
    pub vertical: bool,
    /// Scrolls sideways.
    pub horizontal: bool,
    pub container: String,
}

impl Viewport {
    fn new(rect: Rect) -> Self {
        Self {
            rect,
            content: rect,
            vertical: false,
            horizontal: false,
            container: String::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Flag {
    pub severity: Severity,
    pub kind: &'static str,
    pub detail: String,
    /// Refs of the widgets the flag concerns, for `root` and `region` reads.
    pub refs: Vec<String>,
}

/// What the runner knows about a read that the frame alone cannot tell. The scene builder
/// leaves it empty; the runner fills it before writing.
#[derive(Clone, Debug, Default)]
pub struct Header {
    /// Counts reads, so a diff can say "since scene 4".
    pub number: u64,
    /// Two frames matched and no repaint was due soon.
    pub settled: bool,
    /// Why the app still asks for frames, when it does.
    pub moving_cause: Option<String>,
    pub cursor: Option<String>,
    pub copied: Option<String>,
    pub opened_link: Option<String>,
    pub frame_ms: f32,
    /// Widgets that showed and went between two reads, like a toast, by their words.
    pub seen_since_last: Vec<String>,
    /// The app's zoom factor, when it is not 1: egui points are the window's over it.
    pub zoom: Option<f32>,
    /// What the run tests, like `phone`, when it named one.
    pub surface: Option<&'static str>,
}

#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub header: Header,
    pub size: Vec2,
    pub pixels_per_point: f32,
    /// Top to bottom, then left to right, hidden ones included.
    pub widgets: Vec<Widget>,
    pub texts: Vec<TextRun>,
    pub fills: Vec<Fill>,
    /// Boxes drawn with an outline, like a group frame or a window: what sits in one lines up
    /// with what else sits in it.
    pub frames: Vec<Rect>,
    pub viewports: Vec<Viewport>,
    /// Layers on the tooltip order, top to bottom.
    pub tooltips: Vec<Tooltip>,
    /// Where the pointer rests over the window, when it does.
    pub hover: Option<Pos2>,
    pub flags: Vec<Flag>,
}

/// Asks the app's fonts whether they hold a character. egui draws a box for one they lack,
/// and the laid-out text keeps no mark of it, so the fonts must be asked.
#[derive(Clone)]
pub struct GlyphCheck(Arc<HasGlyph>);

type HasGlyph = dyn Fn(&FontFamily, char) -> bool + Send + Sync;

impl GlyphCheck {
    pub fn new(has_glyph: impl Fn(&FontFamily, char) -> bool + Send + Sync + 'static) -> Self {
        Self(Arc::new(has_glyph))
    }

    /// Ask `ctx`'s fonts. Call [`build`] outside any `Context` closure, as this locks it.
    pub fn from_context(ctx: &egui::Context) -> Self {
        let ctx = ctx.clone();
        Self::new(move |family, c| {
            ctx.fonts_mut(|f| f.has_glyph(&egui::FontId::new(14.0, family.clone()), c))
        })
    }

    fn has(&self, family: &FontFamily, c: char) -> bool {
        (self.0)(family, c)
    }
}

impl std::fmt::Debug for GlyphCheck {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("GlyphCheck")
    }
}

/// What the runner hands the scene builder after each frame. Build it with
/// `..Default::default()` so a new field never breaks a caller.
#[derive(Clone, Debug, Default)]
pub struct FrameCapture {
    /// The frame's paint list in final paint order, as `FullOutput::shapes` holds it.
    pub shapes: Vec<ClippedShape>,
    /// The last full AccessKit tree the app produced.
    pub tree: Option<accesskit::TreeUpdate>,
    /// Window size in points.
    pub size: Vec2,
    pub pixels_per_point: f32,
    /// The colour under everything: the app's panel fill.
    pub page_bg: Color32,
    /// The pass's widget boxes after clipping, from [`widget_rects`] right after the pass.
    /// Without them no widget reads as scrolled out of view.
    pub widget_rects: Vec<egui::WidgetRect>,
    /// Without it no text reads as missing a glyph.
    pub glyphs: Option<GlyphCheck>,
    /// Each layer's run of `shapes`, in paint order, from [`paint_layers`]. Empty when not
    /// known; paint then joins a layer by what lies under it.
    pub layers: Vec<(egui::LayerId, usize)>,
    /// Where each scroll area starts and how far it is scrolled, from [`scroll_areas`].
    /// Without them a scroll area that shows no scroll bar reads as a plain clip.
    pub scroll_areas: Vec<(egui::Pos2, Vec2)>,
    /// How egui hands out the pointer, from [`pointer_layers`]. Without it no widget reads
    /// covered by a modal or a backdrop that takes its clicks yet hides little of it.
    pub pointer: PointerLayers,
    /// The layers on the tooltip order that show, from [`tooltip_layers`]. Without them no
    /// rows read as a tooltip.
    pub tooltips: Vec<TooltipLayer>,
    /// Where the pointer rests over the window, from `Context::pointer_hover_pos`.
    pub hover: Option<Pos2>,
}

impl FrameCapture {
    /// All a scene needs from the pass that just ended. Call it right after `Context::run_ui`
    /// returns and outside any `Context` closure.
    pub fn from_output(ctx: &egui::Context, output: &egui::FullOutput, page_bg: Color32) -> Self {
        Self {
            shapes: output.shapes.clone(),
            tree: output.platform_output.accesskit_update.clone(),
            size: ctx.viewport_rect().size(),
            pixels_per_point: ctx.pixels_per_point(),
            page_bg,
            widget_rects: widget_rects(ctx),
            glyphs: Some(GlyphCheck::from_context(ctx)),
            layers: paint_layers(ctx, &output.shapes),
            scroll_areas: scroll_areas(ctx),
            pointer: pointer_layers(ctx),
            tooltips: tooltip_layers(ctx),
            hover: ctx.pointer_hover_pos(),
        }
    }

    /// Runs `app` in `ctx` for `passes` passes at `size`, as a window would, and captures the
    /// last. For tests and benches, which have no window; `page_bg` defaults to the panel fill.
    #[doc(hidden)]
    pub fn from_passes(
        ctx: &egui::Context,
        size: Vec2,
        passes: u32,
        page_bg: Option<Color32>,
        mut app: impl FnMut(&mut egui::Ui),
    ) -> Self {
        ctx.enable_accesskit();
        track_layers(ctx);
        let mut out = egui::FullOutput::default();
        for i in 0..passes {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)),
                time: Some(f64::from(i)),
                ..Default::default()
            };
            out = ctx.run_ui(input, &mut app);
            // No renderer here takes the textures.
            out.textures_delta.clear();
        }
        let page_bg = page_bg.unwrap_or(ctx.global_style().visuals.panel_fill);
        Self::from_output(ctx, &out, page_bg)
    }
}

/// Which part of a scene a read wants.
#[derive(Clone, Debug, Default)]
pub struct Filter {
    /// A ref: that widget and what lies inside it.
    pub root: Option<String>,
    /// Only widgets whose shown middle lies inside this box.
    pub region: Option<Rect>,
    pub min_severity: Severity,
    /// Long words print whole rather than cut at 100 characters.
    pub full: bool,
}

/// Every widget box of the pass that just ended, with the part its clip lets show. Call it
/// after `Context::run_ui` returns: egui keeps the finished pass as `prev_pass`.
pub fn widget_rects(ctx: &egui::Context) -> Vec<egui::WidgetRect> {
    ctx.viewport(|v| {
        v.prev_pass
            .widgets
            .layers()
            .flat_map(|(_, list)| list.iter().copied())
            .collect()
    })
}

/// Where each scroll area of the pass that just ended starts, and how far it is scrolled.
/// egui puts no scroll area in the AccessKit tree, and one may show no scroll bar, but each
/// marks where it starts under its own id and keeps its offset in memory under that id. Call
/// it after `Context::run_ui` returns and outside any `Context` closure.
pub fn scroll_areas(ctx: &egui::Context) -> Vec<(egui::Pos2, Vec2)> {
    let used: Vec<(egui::Id, egui::Pos2)> = ctx.viewport(|v| {
        v.prev_pass
            .used_ids
            .iter()
            .map(|(id, r)| (*id, r.min))
            .collect()
    });
    ctx.data_mut(|d| {
        used.into_iter()
            .filter_map(|(id, at)| {
                let state = d.get_persisted::<egui::scroll_area::State>(id)?;
                Some((at, state.unclamped_offset()))
            })
            .collect()
    })
}

/// Where each pass's paint counts per layer wait for [`paint_layers`].
fn layer_counts_id() -> egui::Id {
    egui::Id::unique("egui_headless_layer_counts")
}

/// One layer's paint at the end of a pass: its layer, how many shapes it drew, and where its
/// first shape lies, which tells apart layers egui joins in no set order.
type LayerCount = (egui::LayerId, usize, Option<ShapeMark>);

/// Where a shape is drawn: its clip and the box it covers.
type ShapeMark = (Rect, Rect);

fn mark(c: &ClippedShape) -> ShapeMark {
    (c.clip_rect, c.shape.visual_bounding_rect())
}

/// Counts each layer's paint at the end of every pass, before egui joins the layers into one
/// list, so [`paint_layers`] can tell which layer drew each shape. Call it once per context.
pub fn track_layers(ctx: &egui::Context) {
    ctx.on_end_pass(
        "egui_headless_layer_counts",
        Arc::new(|ui: &mut egui::Ui| {
            let ctx = ui.ctx().clone();
            let mut layers: Vec<egui::LayerId> = ctx.memory(|m| m.layer_ids().collect());
            layers.extend(ctx.viewport(|v| v.this_pass.widgets.layer_ids().collect::<Vec<_>>()));
            layers.push(egui::LayerId::background());
            layers.sort_by_key(|l| (l.order, l.id.value()));
            layers.dedup();
            let counts: Vec<LayerCount> = ctx.graphics(|g| {
                layers
                    .iter()
                    .filter_map(|l| {
                        let list = g.get(*l)?;
                        Some((*l, list.next_idx().0, list.all_entries().next().map(mark)))
                    })
                    .filter(|(_, n, _)| *n > 0)
                    .collect()
            });
            ctx.data_mut(|d| d.insert_temp(layer_counts_id(), counts));
        }),
    );
}

/// Each layer's run of the `shapes` the pass just painted, in the order egui joins them:
/// by layer order, then by the areas' paint order, then the layers no area lists. Each run
/// starts where its layer's first shape lies; paint between runs comes from a layer no count
/// names, like an app's own painter layer, and joins a stand-in layer of the order before it.
/// Empty when [`track_layers`] never ran, or when the counts cannot place every shape.
pub fn paint_layers(ctx: &egui::Context, shapes: &[ClippedShape]) -> Vec<(egui::LayerId, usize)> {
    let counts: Vec<LayerCount> = ctx
        .data(|d| d.get_temp(layer_counts_id()))
        .unwrap_or_default();
    let listed: Vec<egui::LayerId> = ctx.memory(|m| m.layer_ids().collect());
    let mut orders: Vec<egui::Order> = counts.iter().map(|(l, ..)| l.order).collect();
    orders.sort();
    orders.dedup();
    let mut runs = Runs {
        shapes,
        out: Vec::with_capacity(counts.len()),
        at: 0,
        whole: counts.iter().map(|(_, n, _)| n).sum::<usize>() == shapes.len(),
    };
    for order in orders {
        let known = listed.iter().filter(|l| l.order == order);
        for c in known.filter_map(|l| counts.iter().find(|(c, ..)| c == l)) {
            if !runs.place(c, true) {
                return Vec::new();
            }
        }
        let mut rest: Vec<&LayerCount> = counts
            .iter()
            .filter(|(l, ..)| l.order == order && !listed.contains(l))
            .collect();
        // egui joins these in no set order: take whichever starts first.
        while let Some(i) = (0..rest.len()).min_by_key(|i| runs.start_of(rest[*i], false)) {
            let sure = rest.len() == 1;
            if !runs.place(rest.remove(i), sure) {
                return Vec::new();
            }
        }
    }
    runs.finish()
}

/// Layer runs laid along the joined shape list, up to shape `at`.
struct Runs<'a> {
    shapes: &'a [ClippedShape],
    out: Vec<(egui::LayerId, usize)>,
    at: usize,
    /// The counts name every shape, so each run starts where the last ends.
    whole: bool,
}

impl Runs<'_> {
    /// Where `c`'s run can start: the first shape from `at` on that is its first shape. When
    /// the counts name every shape and `sure` says no other layer could come first, at `at`,
    /// since a layer egui moves after layout, like a popup growing in, no longer matches.
    fn start_of(&self, (_, n, first): &LayerCount, sure: bool) -> Option<usize> {
        if sure && self.whole {
            return Some(self.at);
        }
        let end = self.shapes.len().checked_sub(*n)?;
        (self.at..=end).find(|i| self.shapes.get(*i).map(mark) == *first)
    }

    /// Lays `c`'s run where it starts, after a stand-in run for any paint before it.
    fn place(&mut self, c: &LayerCount, sure: bool) -> bool {
        let Some(start) = self.start_of(c, sure) else {
            return false;
        };
        self.unnamed(start, c.0.order);
        self.out.push((c.0, c.1));
        self.at = start + c.1;
        true
    }

    /// Paint from `at` up to `end` that no counted layer drew.
    fn unnamed(&mut self, end: usize, next: egui::Order) {
        if end == self.at {
            return;
        }
        let order = self.out.last().map_or(next, |(l, _)| l.order);
        let layer = egui::LayerId::new(order, egui::Id::unique("egui_headless_unlisted_layer"));
        self.out.push((layer, end - self.at));
    }

    fn finish(mut self) -> Vec<(egui::LayerId, usize)> {
        let (end, last) = (self.shapes.len(), egui::Order::Debug);
        self.unnamed(end, last);
        self.out
    }
}

/// A widget more than half under later paint, or under a layer that takes the pointer there,
/// reads `covered`.
pub(crate) const COVERED_READ: f32 = 0.5;

pub fn build(frame: &FrameCapture) -> Scene {
    build_with(frame, &mut RefBook::default())
}

/// [`build`], with refs that keep to what `book` handed out before: a widget keeps the ref it
/// had, and a ref never passes to another widget whose words alone match.
pub fn build_with(frame: &FrameCapture, book: &mut RefBook) -> Scene {
    let mut scene = model::build(frame);
    refs::assign(&mut scene.widgets, book);
    scene.hover = frame.hover;
    scene.tooltips = tooltip::read(&scene, &frame.tooltips);
    let shares = flags::covered_shares(&scene);
    let caught = flags::caught_shares(&scene);
    let blocked: Vec<Option<Blocked>> = scene
        .widgets
        .iter()
        .map(|w| frame.pointer.blocked(w))
        .collect();
    let all = scene
        .widgets
        .iter_mut()
        .zip(&shares)
        .zip(&caught)
        .zip(&blocked);
    for (((w, share), catch), block) in all {
        w.covered = *share > COVERED_READ
            || catch.is_some_and(|(_, c)| c > COVERED_READ)
            || block.is_some_and(|b| b.share > COVERED_READ);
    }
    scene.flags = flags::all(&scene, &shares, &caught, &blocked);
    scene
}

impl TextRun {
    /// The part its clip lets show; not positive when clipped away.
    fn shown(&self) -> Rect {
        self.rect.intersect(self.clip)
    }

    /// The part of each row its clip lets show.
    fn shown_rows(&self) -> impl Iterator<Item = Rect> + '_ {
        self.rows.iter().map(|r| r.intersect(self.clip))
    }
}

impl Fill {
    /// The part its clip lets show; not positive when clipped away.
    fn shown(&self) -> Rect {
        self.rect.intersect(self.clip)
    }
}

impl Widget {
    fn is_window(&self) -> bool {
        matches!(self.role.as_str(), "window" | "dialog")
    }

    fn is_scrollbar(&self) -> bool {
        self.role == "scrollbar"
    }

    /// A painted mark, like a chart's bar: no part of the layout's rows or columns.
    fn is_shape(&self) -> bool {
        self.role == "shape"
    }

    pub fn is_disabled(&self) -> bool {
        self.state.split(',').any(|s| s == "disabled")
    }

    /// A text box of any kind: AccessKit names them all `...input`.
    fn is_text_input(&self) -> bool {
        self.role.ends_with("input")
    }

    /// The middle of the part that shows lies in `region`: a row that only pokes into a box
    /// belongs to the box it sits in.
    pub fn lies_in(&self, region: Rect) -> bool {
        region.contains(self.shown.center())
    }

    /// The window or popup layer it floats on; `None` on the page.
    fn floating_layer(&self) -> Option<egui::LayerId> {
        self.layer.filter(|l| l.order != egui::Order::Background)
    }
}

impl Scene {
    pub fn widget(&self, r#ref: &str) -> Option<&Widget> {
        self.widgets.iter().find(|w| w.r#ref == r#ref)
    }
}
