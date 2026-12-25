//! One frame's scene: widgets from the AccessKit update, paint from the shape list,
//! graded flags, and the text formats agents read. Pure: no GPU, no clock, no I/O.

mod align;
mod capture;
mod cover;
mod diff;
mod edges;
mod flags;
mod fold;
mod grid;
mod json;
mod model;
mod names;
mod paint;
mod pointer;
mod refs;
mod scrolled;
mod targets;
#[cfg(test)]
mod tests;
mod tooltip;
mod tree;
mod viewports;
mod words;
mod write;

pub(crate) use crate::text::holds_whole;
pub use crate::text::holds_words;
pub use capture::{
    FrameCapture, GlyphCheck, paint_layers, scroll_areas, track_layers, widget_rects,
};
pub use cover::{Cover, CoverKind, keyboard_moved};
pub(crate) use cover::{blocker, free_part, over, waits_on_keyboard};
pub use diff::{diff, hover_card, key_diff, reads_differ, rows_differ};
pub use edges::edges;
pub(crate) use json::json;
pub(crate) use names::{Asked, closest, found, listed, none, several};
pub use pointer::{Blocked, PointerLayers, aim_points, pointer_layers};
pub use refs::{RefBook, refs_in};
pub(crate) use scrolled::{
    ScrollPlace, Scrolled, lists_round, scroll_places, scrolled, set_scroll,
};
pub use tooltip::{Anchor, Tooltip, TooltipLayer, hover_lines, tooltip_layers};
pub(crate) use words::has_words;
pub use write::{at_a_glance, find, find_with, focus_line, write};
pub(crate) use write::{called, find_whole, none_holds, unlaid_rows};

use crate::protocol::Severity;
use egui::{Color32, Pos2, Rect, Vec2};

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
    /// What of the device takes every point an act would try on it.
    pub under: Option<CoverKind>,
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
    /// Its words are read off its paint alone: a screen reader hears no name.
    pub unspoken: bool,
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
    /// How it joins flags of the same cause on one line; `None` for a fault of its own.
    pub fold: Option<Fold>,
}

/// A flag in two parts, so those of one cause print together.
#[derive(Clone, Debug, PartialEq)]
pub struct Fold {
    /// The cause, worded the same for each flag it raises.
    pub what: String,
    /// What this one flag is about.
    pub who: String,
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
    /// The device's bars, and whether the app is told of them.
    pub bars: Option<String>,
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
    /// What the device lays over the window, the one that takes a touch first.
    pub covers: Vec<Cover>,
    pub flags: Vec<Flag>,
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
    scene.covers.clone_from(&frame.covers);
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
        w.under = cover::under(&scene.covers, w);
    }
    scene.flags = flags::all(&scene, &shares, &caught, &blocked);
    scene
        .flags
        .extend(targets::small_targets(&scene, frame.finger));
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
    /// A shown widget with a role and a place, and nothing more.
    pub(crate) fn bare(role: &str, rect: Rect, shown: Rect) -> Self {
        Self {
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
            container: String::new(),
            viewport: None,
            pane: None,
            layer: None,
            covered: false,
            under: None,
            unpainted: false,
            hit_order: None,
            named_id: false,
            by_order: false,
            row_box: None,
            takes_click: false,
            unspoken: false,
            faded: false,
            parts: Vec::new(),
        }
    }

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

    fn has_state(&self, state: &str) -> bool {
        self.state.split(',').any(|s| s == state)
    }

    pub fn is_disabled(&self) -> bool {
        self.has_state("disabled")
    }

    /// Both sit on one layer, when egui reported each one's: a floating window or popup sits
    /// on a layer of its own, named or not.
    fn same_layer(&self, other: &Self) -> bool {
        self.layer.is_none() || other.layer.is_none() || self.layer == other.layer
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
