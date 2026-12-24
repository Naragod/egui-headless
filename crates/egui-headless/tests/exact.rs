//! Scene exactness: the scene accounts for everything the renderer draws.
//!
//! Each case runs a page off screen, builds its scene, and draws the frame with the same
//! wgpu renderer `ui_screenshot` uses. Then it checks the scene against the pixels:
//! - Drawing only the paint the scene lists, plus the paint a named limit leaves out, gives
//!   the full picture exactly.
//! - Every pixel of text ink lies in a run the scene shows, and every shown run has ink.
//! - A run the scene marks hidden draws nothing.
//! - Each shown widget's paint lies inside the box the scene prints for it.
//! - A widget reads unpainted exactly when no paint with ink lies in its box, and paint with
//!   no ink draws no pixel.
//!
//! `EXACT_DUMP=<dir>` saves each case's pictures there for a look.

#[path = "../examples/demo.rs"]
#[allow(dead_code, reason = "the test drives the app's frames, not its main")]
mod app;
#[path = "gallery/pages1.rs"]
#[allow(dead_code, reason = "the gallery's own test reads the rest")]
mod pages1;
#[path = "gallery/pages2.rs"]
#[allow(dead_code, reason = "the gallery's own test reads the rest")]
mod pages2;

use egui::emath::TSTransform;
use egui::epaint::{ClippedShape, Shape};
use egui::{Color32, Event, Pos2, Rect, Vec2};
use egui_headless::protocol::Format;
use egui_headless::scene::{self, Filter, FrameCapture, Scene};
use egui_kittest::TestRenderer as _;
use image::RgbaImage;

/// One frame of a page: its scene, and its paint as single shapes in paint order.
struct Shot {
    name: String,
    ctx: egui::Context,
    scene: Scene,
    /// The scene numbers paint from 1 in this order, so leaf `i` is paint `i + 1`.
    leaves: Vec<ClippedShape>,
}

impl Shot {
    /// Call it right after the pass, while egui still holds that pass's widget boxes.
    fn new(name: String, ctx: &egui::Context, out: &egui::FullOutput, page_bg: Color32) -> Self {
        let scene = scene::build(&FrameCapture::from_output(ctx, out, page_bg));
        let mut leaves = Vec::new();
        for c in &out.shapes {
            flatten(
                &c.shape,
                c.clip_rect,
                c.transform_after_tessellation,
                &mut leaves,
            );
        }
        Self {
            name,
            ctx: ctx.clone(),
            scene,
            leaves,
        }
    }

    /// Pixels per point.
    fn scale(&self) -> f32 {
        self.scene.pixels_per_point
    }

    /// Which leaves the scene lists: a text run, a fill, or an outlined box.
    fn listed(&self) -> Vec<bool> {
        let s = &self.scene;
        let mut listed = vec![false; self.leaves.len()];
        for order in s
            .texts
            .iter()
            .map(|t| t.order)
            .chain(s.fills.iter().map(|f| f.order))
        {
            listed[order - 1] = true;
        }
        for (i, c) in self.leaves.iter().enumerate() {
            if let Shape::Rect(r) = &c.shape
                && s.frames.contains(&r.rect)
            {
                listed[i] = true;
            }
        }
        listed
    }
}

fn flatten(shape: &Shape, clip: Rect, transform: TSTransform, out: &mut Vec<ClippedShape>) {
    match shape {
        Shape::Vec(list) => list.iter().for_each(|s| flatten(s, clip, transform, out)),
        shape => out.push(ClippedShape {
            clip_rect: clip,
            shape: shape.clone(),
            transform_after_tessellation: transform,
        }),
    }
}

/// The scene's own words for what it leaves out: paint drawn as a line or outline alone.
const LINES_LIMIT: &str = "lines and curves show only their words, filled shapes their boxes";

/// Paint the scene leaves to [`LINES_LIMIT`]: strokes with no fill of their own.
fn is_line(s: &Shape) -> bool {
    match s {
        Shape::LineSegment { .. } => true,
        Shape::Path(p) => !(p.closed && p.fill.a() > 0),
        Shape::QuadraticBezier(b) => !(b.closed && b.fill.a() > 0),
        Shape::CubicBezier(b) => !(b.closed && b.fill.a() > 0),
        Shape::Band(b) => b.fill.a() == 0,
        Shape::Circle(c) => c.fill.a() == 0,
        Shape::Ellipse(e) => e.fill.a() == 0,
        _ => false,
    }
}

/// The renderer `ui_screenshot` draws with.
struct Gpu(egui_kittest::wgpu::WgpuTestRenderer);

impl Gpu {
    fn new() -> Self {
        Self(egui_kittest::wgpu::WgpuTestRenderer::with_render_options(
            egui_wgpu::RendererOptions::PREDICTABLE,
        ))
    }

    /// The frame drawn with only the leaves `keep` picks, by index.
    fn draw(&mut self, shot: &Shot, keep: impl Fn(usize) -> bool) -> RgbaImage {
        let shapes = shot
            .leaves
            .iter()
            .enumerate()
            .filter(|(i, _)| keep(*i))
            .map(|(_, s)| s.clone())
            .collect();
        let out = egui::FullOutput {
            shapes,
            ..Default::default()
        };
        self.0
            .render(&shot.ctx, &out)
            .unwrap_or_else(|e| panic!("{}: render failed: {e}", shot.name))
    }
}

// ---------------------------------------------------------------------------------------
// Pixels, each as the box it fills in points.

/// Which pixels of a picture something holds.
struct Mask {
    width: u32,
    height: u32,
    /// Pixels per point.
    scale: f32,
    on: Vec<bool>,
}

impl Mask {
    fn from_fn(scale: f32, a: &RgbaImage, f: impl Fn(&[u8], usize) -> bool) -> Self {
        let on = a
            .as_raw()
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .map(|(i, p)| f(p, i))
            .collect();
        Self {
            width: a.width(),
            height: a.height(),
            scale,
            on,
        }
    }

    /// Pixels where two pictures differ.
    fn differing(scale: f32, a: &RgbaImage, b: &RgbaImage) -> Self {
        let b = b.as_raw();
        Self::from_fn(scale, a, |p, i| p[..] != b[i * 4..i * 4 + 4])
    }

    /// Pixels anything is drawn on.
    fn inked(scale: f32, a: &RgbaImage) -> Self {
        Self::from_fn(scale, a, |p, _| p[3] > 0)
    }

    fn count(&self) -> usize {
        self.on.iter().filter(|on| **on).count()
    }

    /// The pixels held, as `(x, y)`.
    fn pixels(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        let w = self.width as usize;
        self.on
            .iter()
            .enumerate()
            .filter(|(_, on)| **on)
            .map(move |(i, _)| ((i % w) as u32, (i / w) as u32))
    }

    /// The box of the pixels held whose middles lie in `area`; `Rect::NOTHING` for none.
    fn bounds_in(&self, area: Rect) -> Rect {
        let area = area * self.scale;
        let x0 = area.min.x.max(0.0).round() as u32;
        let y0 = area.min.y.max(0.0).round() as u32;
        let x1 = (area.max.x.round() as u32).min(self.width);
        let y1 = (area.max.y.round() as u32).min(self.height);
        let mut out = Rect::NOTHING;
        for y in y0..y1 {
            for x in x0..x1 {
                if self.on[(y * self.width + x) as usize] {
                    out = out.union(self.pixel_box(x, y));
                }
            }
        }
        out
    }

    fn bounds(&self) -> Rect {
        self.pixels()
            .fold(Rect::NOTHING, |r, (x, y)| r.union(self.pixel_box(x, y)))
    }

    fn pixel_box(&self, x: u32, y: u32) -> Rect {
        Rect::from_min_size(egui::pos2(x as f32, y as f32), Vec2::splat(1.0)) / self.scale
    }

    /// The pixels held whose middles lie in none of `boxes`.
    fn outside(&self, boxes: &[Rect]) -> Mask {
        let mut out = Mask {
            width: self.width,
            on: self.on.clone(),
            ..*self
        };
        for (x, y) in self.pixels() {
            let mid = self.pixel_box(x, y).center();
            if boxes.iter().any(|b| b.contains(mid)) {
                out.on[(y * self.width + x) as usize] = false;
            }
        }
        out
    }
}

fn dump(shot: &Shot, kind: &str, img: &RgbaImage) {
    let Ok(dir) = std::env::var("EXACT_DUMP") else {
        return;
    };
    let name = shot.name.replace([' ', '/'], "_");
    let _ = img.save(format!("{dir}/{name}-{kind}.png"));
}

// ---------------------------------------------------------------------------------------
// Checks: each returns what it found wrong, one line each.

/// How far a pixel's middle may sit past the box that should hold it: a point, as the
/// renderer smooths an edge into the next pixel.
const SLACK: f32 = 1.0;

/// The listed paint plus the paint [`LINES_LIMIT`] names redraws the frame exactly. Any
/// other paint the scene drops must draw nothing.
fn paint_is_accounted_for(gpu: &mut Gpu, shot: &Shot, full: &RgbaImage) -> Vec<String> {
    let listed = shot.listed();
    let line = |i: usize| !listed[i] && is_line(&shot.leaves[i].shape);
    let explained = |i: usize| listed[i] || line(i);
    let mut out = Vec::new();
    let text = scene::write(&shot.scene, Format::Rows, &Filter::default());
    let says_limit = text.lines().nth(1).is_some_and(|l| l.contains(LINES_LIMIT));
    if (0..shot.leaves.len()).any(line) && !says_limit {
        out.push(format!(
            "{}: drops lines without naming the limit",
            shot.name
        ));
    }
    let redrawn = gpu.draw(shot, explained);
    dump(shot, "explained", &redrawn);
    let diff = Mask::differing(shot.scale(), full, &redrawn);
    if diff.count() == 0 {
        return out;
    }
    let area = diff.bounds();
    let dropped: Vec<String> = shot
        .leaves
        .iter()
        .enumerate()
        .filter(|(i, c)| !explained(*i) && c.shape.visual_bounding_rect().intersects(area))
        .map(|(_, c)| describe(&c.shape))
        .collect();
    out.push(format!(
        "{}: {} pixels in {area:?} differ once unlisted paint goes; the scene drops {dropped:?}",
        shot.name,
        diff.count()
    ));
    out
}

/// A run clipped away, or listed under a hidden widget.
fn run_is_hidden(s: &Scene, t: &scene::TextRun) -> bool {
    !t.rect.intersect(t.clip).is_positive() || t.item.is_some_and(|w| s.widgets[w].hidden)
}

/// Text ink lies in shown runs, and every shown run that nothing covers has ink.
fn text_ink_matches_runs(gpu: &mut Gpu, shot: &Shot, full: &RgbaImage) -> Vec<String> {
    let s = &shot.scene;
    let mut is_text = vec![false; shot.leaves.len()];
    for t in &s.texts {
        is_text[t.order - 1] = true;
    }
    let ink = Mask::differing(shot.scale(), full, &gpu.draw(shot, |i| !is_text[i]));
    let shown: Vec<&scene::TextRun> = s.texts.iter().filter(|t| !run_is_hidden(s, t)).collect();
    let boxes: Vec<Rect> = shown
        .iter()
        .map(|t| t.rect.intersect(t.clip).expand(SLACK))
        .collect();
    let mut out = Vec::new();
    let stray = ink.outside(&boxes);
    if stray.count() > 0 {
        out.push(format!(
            "{}: {} pixels of text ink in {:?} lie in no shown run",
            shot.name,
            stray.count(),
            stray.bounds()
        ));
    }
    for t in shown {
        if t.item.is_some_and(|w| s.widgets[w].covered) {
            continue;
        }
        let r = t.rect.intersect(t.clip);
        if ink.bounds_in(r) == Rect::NOTHING {
            out.push(format!(
                "{}: shown run {:?} at {r:?} has no ink",
                shot.name, t.text
            ));
        }
    }
    out
}

/// Runs the scene marks hidden draw nothing.
fn hidden_runs_draw_nothing(gpu: &mut Gpu, shot: &Shot) -> Vec<String> {
    let s = &shot.scene;
    let mut hidden = vec![false; shot.leaves.len()];
    for t in s.texts.iter().filter(|t| run_is_hidden(s, t)) {
        hidden[t.order - 1] = true;
    }
    if !hidden.contains(&true) {
        return Vec::new();
    }
    let ink = Mask::inked(shot.scale(), &gpu.draw(shot, |i| hidden[i]));
    match ink.count() {
        0 => Vec::new(),
        n => vec![format!(
            "{}: runs marked hidden draw {n} pixels in {:?}",
            shot.name,
            ink.bounds()
        )],
    }
}

/// How far around its box a widget's paint is looked for. Widgets drawn together sit at
/// least twice this far apart, so paint near a box is that widget's own.
const REACH: f32 = 6.0;

/// Shown widgets that own paint, with the leaves they own: the runs listed under them and
/// the fills their box holds.
fn painted_widgets(shot: &Shot) -> Vec<(usize, Vec<usize>)> {
    let s = &shot.scene;
    let mut own: Vec<Vec<usize>> = vec![Vec::new(); s.widgets.len()];
    for t in &s.texts {
        if let Some(w) = t.item {
            own[w].push(t.order - 1);
        }
    }
    for f in &s.fills {
        if let Some(w) = f.owner {
            own[w].push(f.order - 1);
        }
    }
    own.into_iter()
        .enumerate()
        .filter(|(w, leaves)| {
            let w = &s.widgets[*w];
            !leaves.is_empty() && !w.hidden && !w.covered
        })
        .collect()
}

/// Widgets in groups whose boxes lie far enough apart to draw at once.
fn apart(s: &Scene, widgets: Vec<(usize, Vec<usize>)>) -> Vec<Vec<(usize, Vec<usize>)>> {
    let reach = |w: usize| s.widgets[w].shown.expand(REACH);
    let mut groups: Vec<Vec<(usize, Vec<usize>)>> = Vec::new();
    for item in widgets {
        let free = |g: &Vec<(usize, Vec<usize>)>| {
            g.iter().all(|(o, _)| !reach(*o).intersects(reach(item.0)))
        };
        match groups.iter_mut().find(|g| free(g)) {
            Some(g) => g.push(item),
            None => groups.push(vec![item]),
        }
    }
    groups
}

/// Each shown widget's own paint lies inside its box, within [`SLACK`].
fn widget_paint_fits_its_box(gpu: &mut Gpu, shot: &Shot) -> Vec<String> {
    let s = &shot.scene;
    let mut out = Vec::new();
    for group in apart(s, painted_widgets(shot)) {
        let mut keep = vec![false; shot.leaves.len()];
        for leaf in group.iter().flat_map(|(_, l)| l) {
            keep[*leaf] = true;
        }
        let ink = Mask::inked(shot.scale(), &gpu.draw(shot, |i| keep[i]));
        let reaches: Vec<Rect> = group
            .iter()
            .map(|(w, _)| s.widgets[*w].shown.expand(REACH))
            .collect();
        let far = ink.outside(&reaches);
        if far.count() > 0 {
            out.push(format!(
                "{}: {} pixels of widget paint in {:?} lie far from every box",
                shot.name,
                far.count(),
                far.bounds()
            ));
        }
        for (w, _) in &group {
            let w = &s.widgets[*w];
            let drawn = ink.bounds_in(w.shown.expand(REACH));
            if drawn == Rect::NOTHING || (fits(w.shown, drawn, shot.scale()) && spans(w, drawn)) {
                continue;
            }
            out.push(format!(
                "{}: {} {:?} printed at {:?} draws at {drawn:?}",
                shot.name, w.role, w.name, w.shown
            ));
        }
    }
    out
}

/// The paint's pixels all have their middles within [`SLACK`] of the box.
fn fits(shown: Rect, drawn: Rect, scale: f32) -> bool {
    let inner = drawn.shrink(0.5 / scale);
    shown.expand(SLACK).contains_rect(inner)
}

/// How far a glyph's ink may start or stop inside the box of its words: a font's side
/// bearing, like the gap before a "u" or after a "1", which runs to 2.2 pt at 12 pt.
const BEARING: f32 = 3.0;

/// Words fill their box from side to side, so a word's box is never wider than its words.
/// Other widgets may hold space they leave unpainted, like a button with no frame.
fn spans(w: &scene::Widget, drawn: Rect) -> bool {
    if !matches!(w.role.as_str(), "label" | "text") || w.shown != w.rect {
        return true;
    }
    drawn.min.x - w.rect.min.x <= BEARING && w.rect.max.x - drawn.max.x <= BEARING
}

fn describe(s: &Shape) -> String {
    let r = s.visual_bounding_rect();
    let kind = match s {
        Shape::Noop => "noop",
        Shape::Vec(_) => "vec",
        Shape::Circle(_) => "circle",
        Shape::Ellipse(_) => "ellipse",
        Shape::LineSegment { .. } => "line",
        Shape::Path(_) => "path",
        Shape::Band(_) => "band",
        Shape::Rect(_) => "rect",
        Shape::Text(_) => "text",
        Shape::Mesh(_) => "mesh",
        Shape::QuadraticBezier(_) => "quadratic bezier",
        Shape::CubicBezier(_) => "cubic bezier",
        Shape::Callback(_) => "callback",
        Shape::Clear(_) => "clear",
    };
    format!(
        "{kind} {:.0},{:.0} {:.0}x{:.0}",
        r.min.x,
        r.min.y,
        r.width(),
        r.height()
    )
}

/// Every run and fill knows the layer that drew it, so no page paint joins a window.
fn paint_knows_its_layer(shot: &Shot) -> Vec<String> {
    let s = &shot.scene;
    let unknown = s.texts.iter().filter(|t| t.layer.is_none()).count()
        + s.fills.iter().filter(|f| f.layer.is_none()).count();
    match unknown {
        0 => Vec::new(),
        n => vec![format!("{}: {n} runs and fills know no layer", shot.name)],
    }
}

/// How far past a widget's box its own paint may reach, as the scene allows.
const OWN_PAINT_REACH: f32 = 3.0;

/// Paint inside `w` that a smaller widget on its layer holds, which a box with no role of its
/// own, laid over that widget, does not draw.
fn inner_paint(s: &Scene, w: &scene::Widget, d: Rect) -> bool {
    w.role == "unknown"
        && s.widgets.iter().any(|o| {
            !std::ptr::eq(o, w)
                && !o.hidden
                && o.rect.area() < w.rect.area()
                && (o.layer.is_none() || w.layer.is_none() || o.layer == w.layer)
                && o.rect.expand(OWN_PAINT_REACH).contains_rect(d)
        })
}

/// The shape puts some colour on screen: a fill, a stroke, words, or a vertex that is not
/// wholly transparent. [`inkless_paint_draws_nothing`] holds this to the pixels.
fn has_ink(shape: &Shape) -> bool {
    use egui::epaint::{ColorMode, PathStroke};
    let line = |s: &egui::Stroke| s.width > 0.0 && s.color.a() > 0;
    let path =
        |s: &PathStroke| s.width > 0.0 && !matches!(s.color, ColorMode::Solid(c) if c.a() == 0);
    match shape {
        Shape::Noop | Shape::Vec(_) => false,
        Shape::Text(t) => {
            let job = &t.galley.job;
            let ink = |c: Color32| {
                let c = t.override_text_color.unwrap_or(match c {
                    Color32::PLACEHOLDER => t.fallback_color,
                    c => c,
                });
                c.gamma_multiply(t.opacity_factor).a() > 0
            };
            let words = job.sections.iter().any(|s| {
                let text = &job.text[s.byte_range.start.0..s.byte_range.end.0];
                !text.trim().is_empty() && ink(s.format.color)
            });
            let marks = job.sections.iter().any(|s| {
                s.format.background.a() > 0
                    || line(&s.format.underline)
                    || line(&s.format.strikethrough)
            });
            words || marks || line(&t.underline)
        }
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

/// Paint [`has_ink`] calls inkless draws no pixel.
fn inkless_paint_draws_nothing(gpu: &mut Gpu, shot: &Shot) -> Vec<String> {
    let inkless: Vec<bool> = shot.leaves.iter().map(|c| !has_ink(&c.shape)).collect();
    if !inkless.contains(&true) {
        return Vec::new();
    }
    let ink = Mask::inked(shot.scale(), &gpu.draw(shot, |i| inkless[i]));
    match ink.count() {
        0 => Vec::new(),
        n => vec![format!(
            "{}: paint with no ink draws {n} pixels in {:?}",
            shot.name,
            ink.bounds()
        )],
    }
}

/// The scene leaves a widget out as unpainted exactly when no shape with ink is drawn inside
/// its box, save paint a smaller widget holds under a box with no role.
fn unpainted_matches_the_paint(shot: &Shot) -> Vec<String> {
    let s = &shot.scene;
    let screen = Rect::from_min_size(Pos2::ZERO, s.size);
    let drawn: Vec<Rect> = shot
        .leaves
        .iter()
        .filter(|c| has_ink(&c.shape))
        .map(|c| {
            c.transform_after_tessellation
                .mul_rect(c.shape.visual_bounding_rect())
        })
        .filter(|r| r.is_finite() && !r.is_negative())
        .collect();
    s.widgets
        .iter()
        .filter(|w| w.id != 0 && !w.hidden && w.rect.intersects(screen))
        .filter_map(|w| {
            let reach = w.rect.expand(OWN_PAINT_REACH);
            let painted = drawn
                .iter()
                .any(|d| reach.contains_rect(*d) && !inner_paint(s, w, *d));
            (painted == w.unpainted).then(|| {
                format!(
                    "{}: {} {:?} reads unpainted {}, yet paint inside it is {painted}",
                    shot.name, w.role, w.name, w.unpainted
                )
            })
        })
        .collect()
}

/// Every check on one shot.
fn check(gpu: &mut Gpu, shot: &Shot) -> Vec<String> {
    let full = gpu.draw(shot, |_| true);
    dump(shot, "full", &full);
    let mut out = paint_knows_its_layer(shot);
    out.extend(unpainted_matches_the_paint(shot));
    out.extend(inkless_paint_draws_nothing(gpu, shot));
    out.extend(paint_is_accounted_for(gpu, shot, &full));
    out.extend(text_ink_matches_runs(gpu, shot, &full));
    out.extend(hidden_runs_draw_nothing(gpu, shot));
    out.extend(widget_paint_fits_its_box(gpu, shot));
    out
}

// ---------------------------------------------------------------------------------------
// Pages

/// Runs frames of an app the way the runner does, handing each frame's textures to the GPU.
struct Driver<'a, A: FnMut(&mut egui::Ui)> {
    ctx: egui::Context,
    gpu: &'a mut Gpu,
    app: A,
    size: Vec2,
    scale: f32,
    time: f64,
    out: egui::FullOutput,
    tree: Option<accesskit::TreeUpdate>,
    shot: Option<Shot>,
}

impl<'a, A: FnMut(&mut egui::Ui)> Driver<'a, A> {
    fn new(gpu: &'a mut Gpu, ctx: egui::Context, size: Vec2, app: A) -> Self {
        ctx.enable_accesskit();
        scene::track_layers(&ctx);
        Self {
            ctx,
            gpu,
            app,
            size,
            scale: 1.0,
            time: 0.0,
            out: egui::FullOutput::default(),
            tree: None,
            shot: None,
        }
    }

    /// One frame with `events`, a tenth of a second after the last.
    fn pass(&mut self, events: Vec<Event>) {
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let window = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        window.native_pixels_per_point = Some(self.scale);
        self.time += 0.1;
        let mut out = self.ctx.run_ui(input, &mut self.app);
        self.gpu.0.handle_delta(&mut out.textures_delta);
        // The runner keeps the last full tree, as egui sends one only when it changes.
        if let Some(t) = out.platform_output.accesskit_update.take() {
            self.tree = Some(t);
        }
        self.out = out;
        self.shot = None;
    }

    fn settle(&mut self) {
        for _ in 0..4 {
            self.pass(Vec::new());
        }
    }

    fn shot(&mut self, name: &str, page_bg: Color32) -> &Shot {
        self.out.platform_output.accesskit_update = self.tree.clone();
        let shot = Shot::new(name.to_owned(), &self.ctx, &self.out, page_bg);
        self.shot.insert(shot)
    }

    /// The middle of the shown widget with this role and these words.
    fn find(&self, role: &str, name: &str) -> Pos2 {
        let s = &self
            .shot
            .as_ref()
            .unwrap_or_else(|| panic!("take a shot before finding {role} {name:?}"))
            .scene;
        s.widgets
            .iter()
            .find(|w| !w.hidden && w.role == role && w.name == name)
            .unwrap_or_else(|| panic!("no shown {role} {name:?}"))
            .shown
            .center()
    }

    fn click(&mut self, at: Pos2) {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.pass(vec![Event::PointerMoved(at), button(true)]);
        self.pass(vec![button(false)]);
        self.settle();
    }

    fn scroll(&mut self, at: Pos2, dy: f32) {
        self.pass(vec![
            Event::PointerMoved(at),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, dy),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        self.settle();
    }

    fn type_text(&mut self, text: &str) {
        self.pass(vec![Event::Text(text.to_owned())]);
        self.settle();
    }
}

/// Long Spanish words, the longest a translated task name runs to.
const LONG_WORDS: &str = "Llamar al banco para reclamar la comisión extraordinaria de la tarjeta";

fn demo_shots(gpu: &mut Gpu, scale: f32) -> Vec<String> {
    let size = egui::vec2(640.0, 480.0);
    [0, 5, 40]
        .into_iter()
        .flat_map(|tasks| demo_case(gpu, size, scale, tasks))
        .collect()
}

fn demo_case(gpu: &mut Gpu, size: Vec2, scale: f32, tasks: usize) -> Vec<String> {
    let mut demo = app::Demo::default();
    demo.seed(tasks);
    let mut frame = eframe::Frame::_new_kittest();
    let ctx = egui::Context::default();
    ctx.set_theme(egui::Theme::Light);
    let bg = ctx.global_style().visuals.panel_fill;
    let mut d = Driver::new(gpu, ctx, size, |ui: &mut egui::Ui| {
        eframe::App::ui(&mut demo, ui, &mut frame)
    });
    d.scale = scale;
    d.settle();
    let mut found = check_driver(&mut d, &format!("demo {tasks}"), bg);
    match tasks {
        0 => {
            let field = d.find("textinput", "New task");
            d.click(field);
            d.type_text(LONG_WORDS);
            found.extend(check_driver(&mut d, "demo long words typed", bg));
            let add = d.find("button", "Add");
            d.click(add);
            found.extend(check_driver(&mut d, "demo long words added", bg));
        }
        5 => {
            let help = d.find("button", "Help");
            d.click(help);
            found.extend(check_driver(&mut d, "demo help open", bg));
            let list = d.find("combobox", "List");
            d.click(list);
            found.extend(check_driver(&mut d, "demo combo open", bg));
        }
        _ => {
            let row = d.find("label", "Renew passport");
            d.scroll(row, -150.0);
            found.extend(check_driver(&mut d, "demo 40 scrolled", bg));
        }
    }
    found
}

fn check_driver<A: FnMut(&mut egui::Ui)>(
    d: &mut Driver<'_, A>,
    name: &str,
    bg: Color32,
) -> Vec<String> {
    d.shot(name, bg);
    let Driver { gpu, shot, .. } = d;
    let shot = shot.as_ref().expect("just taken");
    check(gpu, shot)
}

fn gallery_shot(
    gpu: &mut Gpu,
    name: &str,
    size: Vec2,
    bg: Color32,
    app: impl FnMut(&mut egui::Ui),
) -> Vec<String> {
    let ctx = egui::Context::default();
    ctx.set_visuals(egui::Visuals::light());
    let mut d = Driver::new(gpu, ctx, size, app);
    d.settle();
    check_driver(&mut d, name, bg)
}

/// Paint egui's own widgets make that the demo and the galleries leave out.
fn widget_zoo(texture: &mut Option<egui::TextureHandle>, ui: &mut egui::Ui) {
    let swatch = texture.get_or_insert_with(|| {
        let image = egui::ColorImage::new([16, 16], vec![Color32::from_rgb(200, 80, 40); 256]);
        ui.ctx()
            .load_texture("swatch", image, egui::TextureOptions::default())
    });
    let swatch = swatch.id();
    egui::CentralPanel::default().show(ui, |ui| {
        let mut volume = 40.0;
        ui.add(egui::Slider::new(&mut volume, 0.0..=100.0).text("Volume"));
        caught_row(ui);
        let mut every = 1;
        ui.horizontal(|ui| {
            ui.radio_value(&mut every, 0, "Daily");
            ui.radio_value(&mut every, 1, "Weekly");
        });
        ui.add(egui::ProgressBar::new(0.4).text("40% synced"));
        ui.hyperlink_to("Read the guide", "https://example.com");
        ui.collapsing("More options", |ui| ui.label("Inside"));
        let mut count = 7;
        ui.add(egui::DragValue::new(&mut count));
        let mut color = Color32::from_rgb(40, 120, 200);
        ui.color_edit_button_srgba(&mut color);
        ui.image((swatch, egui::vec2(32.0, 32.0)));
        let mut notes = String::new();
        ui.add(
            egui::TextEdit::multiline(&mut notes)
                .hint_text("Notes")
                .desired_rows(2),
        );
        ui.separator();
        let _ = ui.selectable_label(true, "Selected");
        ui.code("let total = 12;");
        ui.add_enabled(false, egui::Button::new("Off"));
        faded_button(ui);
        quiet_button(ui);
        ghost_button(ui);
        linked_sentence(ui);
    });
}

/// A row under a box laid over it after its widgets, which takes its clicks and draws
/// nothing.
fn caught_row(ui: &mut egui::Ui) {
    let row = ui
        .horizontal(|ui| {
            ui.label("Groceries");
            let _ = ui.button("Delete");
        })
        .response
        .rect;
    ui.interact(row, egui::Id::unique("row-catch"), egui::Sense::click());
}

/// A sentence drawn as pieces of one wrapped line, a link among them, that runs onto a second
/// row: each piece after the first starts where the last one stopped.
fn linked_sentence(ui: &mut egui::Ui) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label("Your notes stay on this computer. Read");
        let _ = ui.link("Keyboard shortcuts");
        ui.label("for every key the app knows, and what each one does.");
    });
}

/// A row whose button paints nothing until the row is hovered: faded all the way out.
fn faded_button(ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.label("Groceries");
        ui.scope(|ui| {
            ui.set_opacity(0.0);
            let _ = ui.button("Pick one");
        });
    });
}

/// A button whose own words are drawn with no ink, its glyph painted over them in a colour of
/// its own, as a control that shows its glyph brighter under the pointer does.
fn quiet_button(ui: &mut egui::Ui) {
    let words = egui::RichText::new("Open").color(Color32::TRANSPARENT);
    let button = ui.add(egui::Button::new(words).frame(false));
    ui.painter().text(
        button.rect.center(),
        egui::Align2::CENTER_CENTER,
        "Open",
        egui::TextStyle::Button.resolve(ui.style()),
        Color32::from_gray(60),
    );
    let page = ui.visuals().panel_fill;
    ui.label(egui::RichText::new("Words in the page's colour").color(page));
}

/// A row whose star button draws its frame and glyph wholly transparent, as a control shown
/// only under the pointer is drawn while the pointer is away.
fn ghost_button(ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.label("Savings goal");
        let star = ui.add(
            egui::Button::new("")
                .frame(false)
                .min_size(egui::vec2(24.0, 20.0)),
        );
        let clear = Color32::TRANSPARENT;
        ui.painter().rect(
            star.rect,
            3.0,
            clear,
            egui::Stroke::new(1.0, clear),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            star.rect.center(),
            egui::Align2::CENTER_CENTER,
            "\u{2726}",
            egui::FontId::proportional(14.0),
            clear,
        );
    });
}

/// Every kind of shape a painter can add, filled and outlined.
fn shape_zoo(ui: &mut egui::Ui) {
    use egui::epaint::{BandPoint, BandShape, CubicBezierShape, EllipseShape, Mesh, PathShape};
    use egui::{Stroke, pos2, vec2};
    let p = ui.painter();
    let ink = Stroke::new(2.0, Color32::from_rgb(30, 40, 70));
    let fill = Color32::from_rgb(90, 140, 200);
    p.rect_filled(
        Rect::from_min_size(Pos2::ZERO, ui.ctx().content_rect().size()),
        0.0,
        Color32::WHITE,
    );
    let band = |y: f32| {
        (0..=10)
            .map(|i| {
                BandPoint::new(
                    20.0 + 18.0 * i as f32,
                    (y - i as f32)..=(y + 10.0 + i as f32),
                )
            })
            .collect::<Vec<_>>()
    };
    p.add(BandShape::new(band(30.0), fill, Stroke::NONE));
    p.add(BandShape::new(band(80.0), Color32::TRANSPARENT, ink));
    p.add(CubicBezierShape::from_points_stroke(
        [
            pos2(240.0, 60.0),
            pos2(260.0, 10.0),
            pos2(320.0, 10.0),
            pos2(340.0, 60.0),
        ],
        true,
        fill,
        ink,
    ));
    p.add(EllipseShape {
        center: pos2(420.0, 40.0),
        radius: vec2(40.0, 15.0),
        fill,
        stroke: ink,
        angle: 0.5,
    });
    p.add(PathShape::convex_polygon(
        vec![pos2(500.0, 20.0), pos2(560.0, 20.0), pos2(530.0, 70.0)],
        fill,
        ink,
    ));
    let mut mesh = Mesh::default();
    mesh.colored_vertex(pos2(20.0, 140.0), Color32::RED);
    mesh.colored_vertex(pos2(120.0, 140.0), Color32::GREEN);
    mesh.colored_vertex(pos2(70.0, 200.0), Color32::BLUE);
    mesh.add_triangle(0, 1, 2);
    p.add(mesh);
    p.circle(pos2(200.0, 170.0), 25.0, fill, ink);
    p.circle_stroke(pos2(270.0, 170.0), 25.0, ink);
    p.rect_filled(
        Rect::from_min_size(pos2(320.0, 140.0), vec2(120.0, 60.0)),
        4.0,
        fill,
    );
    // A hole that lets a view under the window show through.
    p.add(Shape::Clear(Rect::from_min_size(
        pos2(340.0, 150.0),
        vec2(40.0, 40.0),
    )));
    p.text(
        pos2(390.0, 170.0),
        egui::Align2::LEFT_CENTER,
        "Hole",
        egui::FontId::proportional(14.0),
        Color32::BLACK,
    );
    let mut job = egui::text::LayoutJob::default();
    job.append(
        "    ",
        0.0,
        egui::TextFormat {
            background: Color32::from_rgb(250, 220, 120),
            ..Default::default()
        },
    );
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    p.galley(pos2(470.0, 160.0), galley, Color32::BLACK);
    p.text(
        pos2(20.0, 240.0),
        egui::Align2::LEFT_TOP,
        "Plain words after the shapes",
        egui::FontId::proportional(14.0),
        Color32::BLACK,
    );
}

/// A floating box scaled after tessellation, as a popup is while it grows into place.
fn growing_popup(ui: &mut egui::Ui) {
    let area = egui::Area::new(egui::Id::unique("growing"))
        .fixed_pos(egui::pos2(100.0, 100.0))
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.label("Growing popup");
                let _ = ui.button("Choose");
            })
        });
    let grow = TSTransform::new(egui::vec2(50.0, 50.0), 0.5);
    ui.ctx()
        .transform_layer_shapes_after_rounding(area.response.layer_id, grow);
    ui.label("Page words");
}

fn zoo_shots(gpu: &mut Gpu) -> Vec<String> {
    let size = egui::vec2(640.0, 480.0);
    let white = Color32::WHITE;
    let mut texture = None;
    let mut found = gallery_shot(gpu, "widget zoo", size, white, |ui| {
        widget_zoo(&mut texture, ui)
    });
    found.extend(gallery_shot(gpu, "shape zoo", size, white, shape_zoo));
    found.extend(gallery_shot(
        gpu,
        "growing popup",
        size,
        white,
        growing_popup,
    ));
    found
}

fn assert_exact(found: &[String]) {
    assert!(
        found.is_empty(),
        "the scene and the pixels disagree; run with EXACT_DUMP=<dir> for pictures:\n{}",
        found.join("\n")
    );
}

#[test]
fn zoo_scenes_account_for_every_pixel() {
    let mut gpu = Gpu::new();
    let found = zoo_shots(&mut gpu);
    assert_exact(&found);
}

fn demo_is_exact_at(scale: f32) {
    assert_exact(&demo_shots(&mut Gpu::new(), scale));
}

#[test]
fn the_demo_scene_accounts_for_every_pixel() {
    demo_is_exact_at(1.0);
}

// The scales Windows laptops run at.
#[test]
fn the_demo_scene_accounts_for_every_pixel_at_125_percent() {
    demo_is_exact_at(1.25);
}

#[test]
fn the_demo_scene_accounts_for_every_pixel_at_150_percent() {
    demo_is_exact_at(1.5);
}

#[test]
fn the_demo_scene_accounts_for_every_pixel_at_175_percent() {
    demo_is_exact_at(1.75);
}

#[test]
fn gallery_one_scenes_account_for_every_pixel() {
    let mut gpu = Gpu::new();
    let mut found = Vec::new();
    for subtle in [false, true] {
        for (index, fault) in pages1::FAULTS.iter().enumerate() {
            for f in [Some(*fault), None] {
                let page = pages1::Page {
                    index,
                    fault: f,
                    subtle,
                };
                let name = format!("gallery 1 page {index} {f:?} subtle {subtle}");
                found.extend(gallery_shot(
                    &mut gpu,
                    &name,
                    pages1::SIZE,
                    pages1::BG,
                    |ui| pages1::draw(ui, &page),
                ));
            }
        }
    }
    assert_exact(&found);
}

#[test]
fn gallery_two_scenes_account_for_every_pixel() {
    let mut gpu = Gpu::new();
    let mut found = Vec::new();
    for page in pages2::pages() {
        let name = format!("gallery 2 page {}", page.id);
        found.extend(gallery_shot(
            &mut gpu,
            &name,
            pages2::SIZE,
            pages2::BG,
            |ui| pages2::draw(ui, &page),
        ));
    }
    assert_exact(&found);
}
