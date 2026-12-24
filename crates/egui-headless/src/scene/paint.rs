//! Paint as text runs, fills, and marks: what each shape draws, and whether it draws at all.

use super::words::is_zero_width;
use super::{Fill, FillKind, GlyphCheck, Section, TextRun};
use ahash::AHashMap as HashMap;
use egui::emath::TSTransform;
use egui::epaint::{ClippedShape, Galley, Shape, TextShape};
use egui::text::TextFormat;
use egui::{Color32, FontFamily, Pos2, Rect, TextureId};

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
pub(super) fn paint(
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
            if c.is_whitespace() || c.is_control() || is_zero_width(c) || out.contains(&c) {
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

/// The box of every shape the frame draws with ink, as drawn. A shape drawn wholly
/// transparent, like a control's frame and words while the pointer is away, leaves no mark,
/// and neither does a shape a hidden `Ui` adds, which is a no-op.
pub(super) fn marks(shapes: &[ClippedShape]) -> Vec<Rect> {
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
        Shape::Rect(r) => r.fill.a() > 0 || stroke_has_ink(&r.stroke),
        Shape::Circle(c) => c.fill.a() > 0 || stroke_has_ink(&c.stroke),
        Shape::Ellipse(e) => e.fill.a() > 0 || stroke_has_ink(&e.stroke),
        Shape::Band(b) => b.fill.a() > 0 || stroke_has_ink(&b.stroke),
        Shape::LineSegment { stroke, .. } => stroke_has_ink(stroke),
        Shape::Path(p) => p.fill.a() > 0 || path(&p.stroke),
        Shape::QuadraticBezier(b) => b.fill.a() > 0 || path(&b.stroke),
        Shape::CubicBezier(b) => b.fill.a() > 0 || path(&b.stroke),
        Shape::Mesh(m) => m.vertices.iter().any(|v| v.color.a() > 0),
        Shape::Callback(_) | Shape::Clear(_) => true,
    }
}

/// Words with ink of their own, a background, or a line under or through them.
fn text_has_ink(t: &TextShape) -> bool {
    let words = !t.galley.text().trim().is_empty() && sections(t).iter().any(|c| c.color.a() > 0);
    let marks = t.galley.job.sections.iter().any(|s| {
        s.format.background.a() > 0
            || stroke_has_ink(&s.format.underline)
            || stroke_has_ink(&s.format.strikethrough)
    });
    words || marks || stroke_has_ink(&t.underline)
}

fn stroke_has_ink(s: &egui::Stroke) -> bool {
    s.width > 0.0 && s.color.a() > 0
}
