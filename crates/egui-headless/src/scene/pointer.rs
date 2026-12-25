//! Which layer egui hands the pointer to at a point, as `Memory::layer_id_at` decides it: the
//! topmost visible floating layer that takes the pointer over a box holding the point, save
//! that no layer under the top modal takes it.

use super::Widget;
use egui::{LayerId, Order, Pos2, Rect};

/// How egui hands out the pointer after a pass, from [`pointer_layers`].
#[derive(Clone, Debug, Default)]
pub struct PointerLayers {
    /// Every visible layer, back to front, with the box where it takes the pointer, when it
    /// does.
    pub order: Vec<(LayerId, Option<Rect>)>,
    /// The top modal's layer: no layer under it takes the pointer.
    pub modal: Option<LayerId>,
}

/// A widget a layer above its own keeps the pointer from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blocked {
    /// The first layer above that takes the pointer instead.
    pub by: LayerId,
    /// The share of the points tried on the widget that layers above take.
    pub share: f32,
    /// That layer is the top modal, which keeps the pointer from every layer under it.
    pub modal: bool,
}

/// How egui hands out the pointer, as of the pass that just ended. Call it after
/// `Context::run_ui` returns and outside any `Context` closure.
pub fn pointer_layers(ctx: &egui::Context) -> PointerLayers {
    let (layers, modal) = ctx.memory(|m| {
        let visible: Vec<LayerId> = m.layer_ids().filter(|l| m.areas().is_visible(l)).collect();
        (visible, m.top_modal_layer())
    });
    let order = layers
        .into_iter()
        .map(|l| {
            let takes = egui::AreaState::load(ctx, l.id)
                .filter(|a| a.interactable)
                .map(|a| {
                    let to_global = ctx.layer_transform_to_global(l).unwrap_or_default();
                    to_global.mul_rect(a.rect())
                });
            (l, takes)
        })
        .collect();
    PointerLayers { order, modal }
}

impl PointerLayers {
    /// Where a layer stands: by its order, then by its place in the list, a layer missing
    /// from the list standing lowest in its order, as egui compares them.
    fn rank(&self, l: LayerId) -> (Order, Option<usize>) {
        (l.order, self.order.iter().position(|(o, _)| *o == l))
    }

    fn above(&self, a: LayerId, b: LayerId) -> bool {
        self.rank(a) > self.rank(b)
    }

    /// The top modal, when it keeps the pointer from `layer`.
    pub(super) fn modal_over(&self, layer: LayerId) -> Option<LayerId> {
        self.modal.filter(|m| self.above(*m, layer))
    }

    /// The layer egui hands the pointer at `p` to; `None` where no floating layer takes it.
    pub fn top_at(&self, p: Pos2) -> Option<LayerId> {
        let (top, _) = self
            .order
            .iter()
            .rev()
            .find(|(_, b)| b.is_some_and(|b| b.contains(p)))?;
        match self.modal {
            Some(m) if self.above(m, *top) => Some(m),
            _ => Some(*top),
        }
    }

    /// The layer above `w`'s own that takes the pointer at the points a click on `w` tries,
    /// and the share of them such layers take; `None` when its own layer takes them all.
    pub fn blocked(&self, w: &Widget) -> Option<Blocked> {
        let layer = w.layer?;
        if w.hidden || !w.shown.is_positive() {
            return None;
        }
        if let Some(m) = self.modal_over(layer) {
            return Some(Blocked {
                by: m,
                share: 1.0,
                modal: true,
            });
        }
        let points = aim_points(w.shown);
        let over: Vec<LayerId> = points
            .iter()
            .filter_map(|p| self.top_at(*p))
            .filter(|t| *t != layer && self.above(*t, layer))
            .collect();
        let by = *over.first()?;
        Some(Blocked {
            by,
            share: over.len() as f32 / points.len() as f32,
            modal: false,
        })
    }
}

/// The middle of the shown part first, then a grid across it, for a click that must miss
/// a window lying over part of the widget.
pub fn aim_points(shown: Rect) -> Vec<Pos2> {
    const AT: [f32; 3] = [0.5, 0.2, 0.8];
    AT.iter()
        .flat_map(|fy| {
            AT.iter()
                .map(move |fx| shown.lerp_inside(egui::vec2(*fx, *fy)))
        })
        .collect()
}
