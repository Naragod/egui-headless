//! The whole scene as JSON, for a script to read: what the text formats tell, hidden widgets
//! and whole words included, with boxes to a hundredth of a point.

use super::scrolled::pair;
use super::write::states;
use super::{Cover, Flag, Scene, ScrollPlace, Viewport, Widget};
use egui::Rect;
use serde_json::{Value, json};

/// Counts up when a field changes its meaning. A new field leaves it as it is.
const FORMAT: u32 = 1;

/// `places` tells how far each list is scrolled, when egui told.
pub(crate) fn json(s: &Scene, places: &[ScrollPlace]) -> Value {
    json!({
        "format": FORMAT,
        "scene": s.header.number,
        "settled": s.header.settled,
        "size": [round(s.size.x), round(s.size.y)],
        "scale": round(s.pixels_per_point),
        "zoom": round(s.header.zoom.unwrap_or(1.0)),
        "widgets": s.widgets.iter().map(|w| widget(s, w)).collect::<Vec<_>>(),
        "lists": s.viewports.iter().map(|v| list(v, places)).collect::<Vec<_>>(),
        "flags": s.flags.iter().map(flag).collect::<Vec<_>>(),
        "covers": s.covers.iter().map(cover).collect::<Vec<_>>(),
    })
}

fn widget(s: &Scene, w: &Widget) -> Value {
    let shown = !w.hidden && w.shown.is_positive();
    json!({
        "ref": w.r#ref,
        "role": w.role,
        "name": w.name,
        // The words on screen, when an ellipsis cuts the name short.
        "drawn": w.elided,
        "value": w.value,
        "parts": w.parts.iter().map(part).collect::<Vec<_>>(),
        "rect": rect(w.rect),
        "shown": shown.then(|| rect(w.shown)),
        "states": states(w, w.hidden),
        "in": w.container,
        "list": w.viewport,
        "clickable": w.clickable,
        "tooltip": s.tooltips.iter().any(|t| w.layer == Some(t.layer)),
    })
}

/// One run of the words a control draws, and its left and right edges.
fn part((text, x1, x2): &(String, f32, f32)) -> Value {
    json!({ "text": text, "x": [round(*x1), round(*x2)] })
}

fn list(v: &Viewport, places: &[ScrollPlace]) -> Value {
    let place = places.iter().find(|p| p.is(v));
    json!({
        "rect": rect(v.rect),
        "content": rect(v.content),
        "vertical": v.vertical,
        "horizontal": v.horizontal,
        "past": place.map(|p| pair(p.past())),
        "to_go": place.map(|p| pair(p.to_go())),
        "in": v.container,
    })
}

fn flag(f: &Flag) -> Value {
    json!({ "severity": f.severity, "kind": f.kind, "detail": f.detail, "refs": f.refs })
}

fn cover(c: &Cover) -> Value {
    json!({ "kind": c.kind.name(), "rect": rect(c.rect) })
}

/// A box as `[x, y, width, height]`, the way a `region` is given.
pub(super) fn rect(r: Rect) -> [f64; 4] {
    [r.min.x, r.min.y, r.width(), r.height()].map(round)
}

/// To a hundredth, so a box prints as `55.2` and not as the nearest `f32`, `55.20000076`.
pub(super) fn round(v: f32) -> f64 {
    (f64::from(v) * 100.0).round() / 100.0 + 0.0
}
