//! One frame as egui gave it: its shapes, tree, boxes, and layers, ready to build a scene from.

use super::{Cover, PointerLayers, TooltipLayer, pointer_layers, tooltip_layers};
use egui::epaint::ClippedShape;
use egui::{Color32, FontFamily, Pos2, Rect, Vec2, scroll_area};
use std::sync::Arc;

/// Asks the app's fonts whether they hold a character. egui draws a box for one they lack,
/// and the laid-out text keeps no mark of it, so the fonts must be asked.
#[derive(Clone)]
pub struct GlyphCheck(Arc<HasGlyph>);

type HasGlyph = dyn Fn(&FontFamily, char) -> bool + Send + Sync;

impl GlyphCheck {
    pub fn new(has_glyph: impl Fn(&FontFamily, char) -> bool + Send + Sync + 'static) -> Self {
        Self(Arc::new(has_glyph))
    }

    /// Ask `ctx`'s fonts. Call `build` outside any `Context` closure, as this locks it.
    pub fn from_context(ctx: &egui::Context) -> Self {
        let ctx = ctx.clone();
        Self::new(move |family, c| {
            ctx.fonts_mut(|f| f.has_glyph(&egui::FontId::new(14.0, family.clone()), c))
        })
    }

    pub(super) fn has(&self, family: &FontFamily, c: char) -> bool {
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
    /// What the device lays over the window, the one that takes a touch first.
    pub covers: Vec<Cover>,
    /// How many of Android's dp a point is, on a run that a finger alone acts on: egui's zoom
    /// factor. Without it no control reads as too small for a finger.
    pub finger: Option<f32>,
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
            covers: Vec::new(),
            finger: None,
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
    let states = scroll_states(ctx).into_iter();
    states
        .map(|(_, at, state)| (at, state.unclamped_offset()))
        .collect()
}

/// The id, start, and state of each scroll area of the pass that just ended.
pub(super) fn scroll_states(ctx: &egui::Context) -> Vec<(egui::Id, Pos2, scroll_area::State)> {
    let used: Vec<(egui::Id, egui::Pos2)> = ctx.viewport(|v| {
        v.prev_pass
            .used_ids
            .iter()
            .map(|(id, r)| (*id, r.min))
            .collect()
    });
    ctx.data_mut(|d| {
        used.into_iter()
            .filter_map(|(id, at)| Some((id, at, d.get_persisted(id)?)))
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
