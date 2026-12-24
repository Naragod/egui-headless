//! Tooltips: the layers egui shows on its tooltip order, what each one says, and where it sits
//! from what it is shown for.

use super::refs::TALL;
use super::words::words;
use super::write::{place, shown_words};
use super::{Scene, TextRun, Widget};
use egui::{LayerId, Order, Pos2, Rect};

/// A layer on the tooltip order the pass showed, from [`tooltip_layers`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TooltipLayer {
    pub layer: LayerId,
    /// Its box on screen.
    pub rect: Rect,
    /// The egui id and box of the widget egui shows it for, when it shows it for one.
    pub anchor: Option<(u64, Rect)>,
}

/// What a tooltip is shown for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Anchor {
    /// A widget the scene lists, by its index.
    Widget(usize),
    /// The box of a widget the scene does not list, like a painted chart part.
    Box(Rect),
    /// The pointer: a layer on the tooltip order that names no widget.
    Pointer(Pos2),
    Unknown,
}

/// One tooltip on screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Tooltip {
    pub layer: LayerId,
    pub rect: Rect,
    pub anchor: Anchor,
    /// Lines of words as drawn: words side by side share a line.
    pub lines: usize,
    /// The first words, top left: its heading or first sentence.
    pub lead: String,
    /// How many lines the lead wraps to.
    pub lead_lines: usize,
    /// Two or more figures line up in a column, like a small table.
    pub figures: bool,
}

/// Every layer on the tooltip order that shows, with the widget egui shows it for. Call it
/// after `Context::run_ui` returns and outside any `Context` closure.
pub fn tooltip_layers(ctx: &egui::Context) -> Vec<TooltipLayer> {
    let anchors: Vec<(LayerId, u64, Option<Rect>)> = ctx.viewport(|v| {
        let pass = &v.prev_pass;
        pass.tooltips
            .widget_tooltips
            .iter()
            .flat_map(|(id, state)| {
                let rect = pass.widgets.get(*id).map(|w| w.rect);
                (0..state.tooltip_count).map(move |i| {
                    let layer = LayerId::new(Order::Tooltip, egui::Tooltip::tooltip_id(*id, i));
                    (layer, id.value(), rect)
                })
            })
            .collect()
    });
    let layers: Vec<(LayerId, Rect)> = ctx.memory(|m| {
        m.layer_ids()
            .filter(|l| l.order == Order::Tooltip && m.areas().is_visible(l))
            .filter_map(|l| Some((l, m.area_rect(l.id)?)))
            .collect()
    });
    layers
        .into_iter()
        .map(|(layer, rect)| TooltipLayer {
            layer,
            rect,
            anchor: anchors
                .iter()
                .find(|(l, ..)| *l == layer)
                .map(|(_, id, r)| (*id, r.unwrap_or(Rect::NOTHING))),
        })
        .collect()
}

/// The tooltips `layers` names, read from the scene's words; top to bottom.
pub(super) fn read(s: &Scene, layers: &[TooltipLayer]) -> Vec<Tooltip> {
    let mut out: Vec<Tooltip> = layers.iter().map(|l| tooltip(s, l)).collect();
    out.sort_by(|a, b| a.rect.min.y.total_cmp(&b.rect.min.y));
    out
}

fn tooltip(s: &Scene, l: &TooltipLayer) -> Tooltip {
    let mut runs: Vec<&TextRun> = s
        .texts
        .iter()
        .filter(|t| t.shown().is_positive() && on_layer(s, t, l.layer))
        .collect();
    runs.sort_by(|a, b| {
        let ((ay, ax), (by, bx)) = (top_left(a), top_left(b));
        ay.total_cmp(&by).then(ax.total_cmp(&bx))
    });
    let lead = runs.first();
    Tooltip {
        layer: l.layer,
        rect: l.rect,
        anchor: anchor(s, l),
        lines: line_count(runs.iter().flat_map(|t| t.shown_rows()).collect()),
        lead: lead.map(|t| t.text.clone()).unwrap_or_default(),
        lead_lines: lead.map_or(0, |t| t.rows.iter().filter(|r| r.width() > 0.0).count()),
        figures: has_figure_column(&runs),
    }
}

/// The run lies on `layer`: drawn there, or, when the paint's layer is unknown, owned by a
/// widget there.
fn on_layer(s: &Scene, t: &TextRun, layer: LayerId) -> bool {
    match t.layer {
        Some(l) => l == layer,
        None => t.owner.is_some_and(|o| s.widgets[o].layer == Some(layer)),
    }
}

fn top_left(t: &TextRun) -> (f32, f32) {
    let first = t.rows.first().copied().unwrap_or(t.rect);
    (first.min.y, first.min.x)
}

fn anchor(s: &Scene, l: &TooltipLayer) -> Anchor {
    let Some((id, rect)) = l.anchor else {
        return s.hover.map_or(Anchor::Unknown, Anchor::Pointer);
    };
    let listed = s.widgets.iter().position(|w| w.id == id && !w.hidden);
    match (listed, rect.is_positive()) {
        (Some(i), _) => Anchor::Widget(i),
        (None, true) => Anchor::Box(rect),
        (None, false) => Anchor::Unknown,
    }
}

/// Lines of words: a row starts a new line when its middle lies below the last line.
fn line_count(mut rows: Vec<Rect>) -> usize {
    rows.sort_by(|a, b| a.center().y.total_cmp(&b.center().y));
    let mut lines = 0;
    let mut last: Option<Rect> = None;
    for r in rows {
        if last.is_none_or(|l| r.center().y > l.max.y) {
            lines += 1;
            last = Some(r);
        }
    }
    lines
}

/// Most characters a figure holds, like `$12,345.67` or `12 of 20`.
const FIGURE_CHARS: usize = 16;
/// Edges this close line up.
const SAME_EDGE: f32 = 1.5;

/// Short words that hold a digit: an amount, a count, a share, a date.
fn is_figure(text: &str) -> bool {
    let text = text.trim();
    text.chars().count() <= FIGURE_CHARS && text.chars().any(|c| c.is_ascii_digit())
}

/// Two figures on different lines share a left or a right edge.
fn has_figure_column(runs: &[&TextRun]) -> bool {
    let figures: Vec<Rect> = runs
        .iter()
        .filter(|t| is_figure(&t.text))
        .map(|t| t.rect)
        .collect();
    figures.iter().enumerate().any(|(i, a)| {
        figures[i + 1..].iter().any(|b| {
            let apart = (a.center().y - b.center().y).abs() > a.height().min(b.height()) / 2.0;
            let lined =
                (a.min.x - b.min.x).abs() < SAME_EDGE || (a.max.x - b.max.x).abs() < SAME_EDGE;
            apart && lined
        })
    })
}

/// A tooltip of three or more lines of words with no column of figures, or one whose lead
/// wraps, asks the reader to read a paragraph to learn one thing.
const WALL_LINES: usize = 3;

/// Why a tooltip reads as a wall of words, when it does.
pub(super) fn wall(t: &Tooltip) -> Option<String> {
    let prose = !t.figures && t.lines >= WALL_LINES;
    let wraps = t.lead_lines >= 2;
    let lead = words(t.lead.trim());
    match (prose, wraps) {
        (true, true) => Some(format!(
            "tooltip \"{lead}\" is {} lines of words with no column of figures, and its lead wraps to {} lines",
            t.lines, t.lead_lines
        )),
        (true, false) => Some(format!(
            "tooltip \"{lead}\" is {} lines of words with no column of figures",
            t.lines
        )),
        (false, true) => Some(format!(
            "tooltip lead \"{lead}\" wraps to {} lines",
            t.lead_lines
        )),
        (false, false) => None,
    }
}

/// Where a tooltip sits, how wide and tall it reads, and what it is shown for:
/// `y27 @59-279 · 220 pt wide · 2 lines · 4 pt below wkrwas4 button "Help"`.
pub(super) fn facts(s: &Scene, t: &Tooltip) -> String {
    let lines = match t.lines {
        1 => "1 line".to_owned(),
        n => format!("{n} lines"),
    };
    let mut parts = vec![
        place(t.rect),
        format!("{:.0} pt wide", t.rect.width()),
        lines,
    ];
    let (what, to) = match t.anchor {
        Anchor::Widget(i) => (named(&s.widgets[i]), s.widgets[i].rect),
        Anchor::Box(r) => (format!("its widget at {}", place(r)), r),
        Anchor::Pointer(p) => (
            format!("the pointer at {:.0},{:.0}", p.x, p.y),
            Rect::from_min_max(p, p),
        ),
        Anchor::Unknown => return parts.join(" · "),
    };
    parts.push(format!("{} {what}", side(t.rect, to)));
    parts.join(" · ")
}

fn named(w: &Widget) -> String {
    format!("{} {} \"{}\"", w.r#ref, w.role, words(shown_words(w)))
}

/// A widget as a flag names it: by its ref when a row prints one, else by its words and place,
/// like `shape 40x80 y100 @20-60`.
pub(super) fn what(w: &Widget) -> String {
    match (w.clickable, w.role.as_str()) {
        (false, "shape") => format!(
            "shape {:.0}x{:.0} {}",
            w.rect.width(),
            w.rect.height(),
            place(w.rect)
        ),
        (false, "label" | "text") => {
            format!("{} \"{}\" {}", w.role, words(shown_words(w)), place(w.rect))
        }
        _ => named(w),
    }
}

/// The widgets a tooltip is shown for: its widget, or for a widget too tall to be one thing,
/// like a chart, or a card shown at the pointer, the parts under the pointer: a control, a
/// line of words, or a painted mark, like the bar a chart's card explains.
pub(super) fn subject(s: &Scene, t: &Tooltip) -> Vec<usize> {
    let tip_layer = |w: &Widget| s.tooltips.iter().any(|o| w.layer == Some(o.layer));
    let part = |w: &Widget| {
        let one_thing = w.is_shape() || w.rect.height() <= TALL;
        !w.hidden && !w.is_window() && one_thing && !tip_layer(w)
    };
    if let Anchor::Widget(i) = t.anchor
        && part(&s.widgets[i])
    {
        return vec![i];
    }
    let Some(p) = s.hover.filter(|_| t.anchor != Anchor::Unknown) else {
        return Vec::new();
    };
    (0..s.widgets.len())
        .filter(|i| part(&s.widgets[*i]) && s.widgets[*i].shown.contains(p))
        .collect()
}

/// Which side of `anchor` the tooltip lies on and how far: `4 pt below`, or `over` when they
/// meet.
fn side(tip: Rect, anchor: Rect) -> String {
    let gaps = [
        (tip.min.y - anchor.max.y, "below"),
        (anchor.min.y - tip.max.y, "above"),
        (tip.min.x - anchor.max.x, "right of"),
        (anchor.min.x - tip.max.x, "left of"),
    ];
    let (gap, way) = gaps
        .into_iter()
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap_or((0.0, "below"));
    match gap >= 0.0 {
        true => format!("{gap:.0} pt {way}"),
        false => "over".to_owned(),
    }
}

/// The block head a scene prints before a tooltip's rows.
pub(super) fn head(s: &Scene, t: &Tooltip) -> String {
    format!("tooltip {}\n", facts(s, t))
}

/// One line per tooltip on screen, with its lead, or `tooltip: none`: what a hover shows.
pub fn hover_lines(s: &Scene) -> String {
    if s.tooltips.is_empty() {
        return "tooltip: none".to_owned();
    }
    s.tooltips
        .iter()
        .map(|t| format!("tooltip: \"{}\" · {}", words(t.lead.trim()), facts(s, t)))
        .collect::<Vec<_>>()
        .join("\n")
}

/// [`hover_lines`] for one hover among many: `"lead" · facts`, or `no tooltip`; a second
/// tooltip goes on a line of its own.
pub(super) fn cards(s: &Scene) -> String {
    if s.tooltips.is_empty() {
        return "no tooltip".to_owned();
    }
    s.tooltips
        .iter()
        .map(|t| format!("\"{}\" · {}", words(t.lead.trim()), facts(s, t)))
        .collect::<Vec<_>>()
        .join("\n  ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_side_by_side_share_a_line() {
        let r = |x: f32, y: f32| Rect::from_min_size(egui::pos2(x, y), egui::vec2(40.0, 14.0));
        assert_eq!(line_count(vec![r(0.0, 0.0), r(50.0, 1.0), r(0.0, 16.0)]), 2);
        assert_eq!(line_count(Vec::new()), 0);
    }

    #[test]
    fn a_figure_is_short_and_holds_a_digit() {
        for yes in ["$1,200.00", "34%", "12 of 20", " 7 "] {
            assert!(is_figure(yes), "{yes}");
        }
        for no in ["Rent", "Spent $450 of your $500 budget this month"] {
            assert!(!is_figure(no), "{no}");
        }
    }

    #[test]
    fn a_side_names_the_widest_gap() {
        let anchor = Rect::from_min_max(egui::pos2(10.0, 10.0), egui::pos2(60.0, 30.0));
        let below = Rect::from_min_max(egui::pos2(10.0, 34.0), egui::pos2(200.0, 60.0));
        assert_eq!(side(below, anchor), "4 pt below");
        let left = Rect::from_min_max(egui::pos2(-100.0, 0.0), egui::pos2(2.0, 40.0));
        assert_eq!(side(left, anchor), "8 pt left of");
        assert_eq!(side(anchor.expand(2.0), anchor), "over");
    }
}
