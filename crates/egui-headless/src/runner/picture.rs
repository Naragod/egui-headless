//! Pictures of the last frame: drawn, cut, scaled, and saved or sent inline.

use super::render::render;
use super::reply::{bad_request, with_data};
use super::{Runner, region_rect};
use crate::protocol::{DEFAULT_MAX_MS, ErrorKind, Reply};
use crate::scene::{Cover, CoverKind};
use base64::Engine as _;
use egui::Rect;
use serde_json::json;

/// The largest texture side when the renderer cannot say, as WebGPU guarantees.
const MIN_TEXTURE_SIDE: u32 = 8192;
/// The most a picture's pixels may be scaled up.
const MAX_SCALE: f32 = 4.0;
/// The keyboard's flat gray.
const KEYBOARD: [f32; 4] = [96.0, 96.0, 96.0, 255.0];
/// The bars' gray, and how much of it lies over the page: enough to see on black and on white.
const BAR: [f32; 4] = [128.0, 128.0, 128.0, 255.0];
const BAR_SHARE: f32 = 0.45;

impl<A: eframe::App> Runner<A> {
    /// A picture of the settled screen, or of the part `region` names, its pixels scaled by
    /// `scale`; saved or inline, saying which read it follows.
    pub(super) fn screenshot(
        &mut self,
        id: u64,
        path: Option<String>,
        region: Option<[f32; 4]>,
        scale: Option<f32>,
    ) -> Result<Reply, Reply> {
        let scale = picture_scale(scale).map_err(|e| bad_request(id, e))?;
        let ppp = self.ctx.pixels_per_point();
        let part = region
            .map(|r| pixel_box(r, self.window(), ppp))
            .transpose()
            .map_err(|e| bad_request(id, e))?;
        let settled = self.settle(DEFAULT_MAX_MS);
        self.picture_fits().map_err(|e| bad_request(id, e))?;
        let image = self
            .picture(&self.last_output, &self.latest.covers)
            .map_err(|e| Reply::err(id, ErrorKind::Io, format!("render failed: {e}")))?;
        let image = match part {
            Some([x, y, w, h]) => image::imageops::crop_imm(&image, x, y, w, h).to_image(),
            None => image,
        };
        let image = resized(image, scale);
        let reply = match path {
            Some(path) => save_png(id, &image, path)?,
            None => inline_png(id, &image)?,
        };
        Ok(picture_facts(reply, settled, self.reads))
    }

    /// The most pixels across that the renderer takes an image or draws a picture.
    pub(super) fn max_texture_side(&self) -> u32 {
        self.frame
            .wgpu_render_state()
            .map_or(MIN_TEXTURE_SIDE, |s| {
                s.device.limits().max_texture_dimension_2d
            })
    }

    /// Whether the renderer can make a picture of the window at its scale.
    pub(super) fn picture_fits(&self) -> Result<(), String> {
        let px = (self.ctx.viewport_rect().size() * self.ctx.pixels_per_point()).round();
        let most = self.max_texture_side();
        let fits = |side: f32| (1.0..=most as f32).contains(&side);
        if !fits(px.x) || !fits(px.y) {
            return Err(format!(
                "a picture of {}x{} pixels does not fit: each side must be 1 to {most} pixels. Resize the window first.",
                px.x, px.y
            ));
        }
        Ok(())
    }

    /// A frame's `output` as the screen shows it, with what the device laid over it then.
    pub(super) fn picture(
        &self,
        output: &egui::FullOutput,
        covers: &[Cover],
    ) -> Result<image::RgbaImage, String> {
        let state = self.frame.wgpu_render_state().ok_or("no renderer")?;
        let clear = self.app.clear_color(&self.ctx.global_style().visuals);
        let mut image = over(render(state, &self.ctx, output)?, clear);
        lay_covers(&mut image, covers, self.ctx.pixels_per_point());
        Ok(image)
    }
}

/// The GPU renderer pictures come from; a machine with no adapter fails here, at start.
pub(super) fn renderer() -> Result<egui_kittest::wgpu::WgpuTestRenderer, String> {
    let setup = egui_kittest::wgpu::default_wgpu_setup();
    let instance = pollster::block_on(setup.new_instance());
    let config = egui_wgpu::WgpuConfiguration {
        wgpu_setup: setup,
        ..Default::default()
    };
    let state = pollster::block_on(egui_wgpu::RenderState::create(
        &config,
        &instance,
        None,
        egui_wgpu::RendererOptions::PREDICTABLE,
    ))
    .map_err(|e| format!("no GPU adapter to draw pictures with: {e}"))?;
    Ok(egui_kittest::wgpu::WgpuTestRenderer::from_render_state(
        state,
    ))
}

/// A picture's scale: 1 when none is given, else above 0 and at most [`MAX_SCALE`].
fn picture_scale(scale: Option<f32>) -> Result<f32, String> {
    match scale.unwrap_or(1.0) {
        s if s > 0.0 && s <= MAX_SCALE => Ok(s),
        s => Err(format!(
            "scale must be above 0 and at most {MAX_SCALE}; got {s}"
        )),
    }
}

/// The pixels `[x, y, w, h]` of a region given in points, cut to the window: whole pixels
/// that cover it. Refused when it has no width or height, or lies outside the window.
fn pixel_box([x, y, w, h]: [f32; 4], window: Rect, ppp: f32) -> Result<[u32; 4], String> {
    let finite = [x, y, w, h].iter().all(|v| v.is_finite());
    if !finite || w <= 0.0 || h <= 0.0 {
        return Err(format!(
            "region [{x}, {y}, {w}, {h}] needs numbers, and a width and height above 0"
        ));
    }
    let shown = region_rect([x, y, w, h]).intersect(window);
    if !shown.is_positive() {
        return Err(format!(
            "region [{x}, {y}, {w}, {h}] lies outside the {:.0}x{:.0} window",
            window.width(),
            window.height()
        ));
    }
    let (min, max) = (shown.min * ppp, shown.max * ppp);
    let (x0, y0) = (min.x.floor(), min.y.floor());
    let (x1, y1) = (max.x.ceil(), max.y.ceil());
    Ok([x0, y0, x1 - x0, y1 - y0].map(|v| v as u32))
}

/// The picture with its width and height times `scale`, at least a pixel each.
fn resized(image: image::RgbaImage, scale: f32) -> image::RgbaImage {
    if scale == 1.0 {
        return image;
    }
    let side = |v: u32| ((v as f32 * scale).round() as u32).max(1);
    let (w, h) = image.dimensions();
    image::imageops::resize(
        &image,
        side(w),
        side(h),
        image::imageops::FilterType::Triangle,
    )
}

/// Saves the picture at `path`, making the folders it names first.
pub(super) fn save_png(id: u64, image: &image::RgbaImage, path: String) -> Result<Reply, Reply> {
    let (w, h) = image.dimensions();
    let failed = |e: &dyn std::fmt::Display| {
        Reply::err(id, ErrorKind::Io, format!("could not save {path}: {e}"))
    };
    if let Some(folder) = std::path::Path::new(&path).parent() {
        std::fs::create_dir_all(folder).map_err(|e| failed(&e))?;
    }
    image
        .save_with_format(&path, image::ImageFormat::Png)
        .map_err(|e| failed(&e))?;
    Ok(Reply {
        data: Some(json!({ "path": path })),
        ..Reply::ok(id, format!("saved {path} ({w}x{h} px)"))
    })
}

fn inline_png(id: u64, image: &image::RgbaImage) -> Result<Reply, Reply> {
    let (w, h) = image.dimensions();
    let mut png = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| {
            Reply::err(
                id,
                ErrorKind::Io,
                format!("could not encode the picture: {e}"),
            )
        })?;
    let data = json!({ "png_base64": base64::engine::general_purpose::STANDARD.encode(&png) });
    Ok(Reply {
        data: Some(data),
        ..Reply::ok(id, format!("{w}x{h} px PNG, {} bytes", png.len()))
    })
}

/// Says in a picture's reply whether the screen had settled and which read it follows.
fn picture_facts(mut reply: Reply, settled: bool, after_scene: u64) -> Reply {
    let state = match settled {
        true => "settled",
        false => "moving",
    };
    reply.text = format!("{} · {state} · after scene {after_scene}", reply.text);
    let facts = json!({ "settled": settled, "after_scene": after_scene });
    with_data(reply, facts)
}

/// The picture laid over the app's clear colour, as a window shows it. The renderer clears
/// to transparent and writes premultiplied colour.
fn over(mut image: image::RgbaImage, clear: [f32; 4]) -> image::RgbaImage {
    for px in image.pixels_mut() {
        let rest = 1.0 - f32::from(px[3]) / 255.0;
        for (c, base) in px.0.iter_mut().zip(clear) {
            *c = (f32::from(*c) + base * 255.0 * rest)
                .round()
                .clamp(0.0, 255.0) as u8;
        }
    }
    image
}

/// Lays each cover over the picture, the first on top: the keyboard flat, the bars see-through.
fn lay_covers(image: &mut image::RgbaImage, covers: &[Cover], ppp: f32) {
    let (width, height) = image.dimensions();
    let edge = |v: f32, most: u32| ((v * ppp).round().max(0.0) as u32).min(most);
    for cover in covers.iter().rev() {
        let (gray, share) = match cover.kind {
            CoverKind::Keyboard => (KEYBOARD, 1.0),
            CoverKind::StatusBar | CoverKind::ButtonBar => (BAR, BAR_SHARE),
        };
        let r = cover.rect;
        for y in edge(r.min.y, height)..edge(r.max.y, height) {
            for x in edge(r.min.x, width)..edge(r.max.x, width) {
                for (c, over) in image.get_pixel_mut(x, y).0.iter_mut().zip(gray) {
                    *c = egui::lerp(f32::from(*c)..=over, share).round() as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Pos2;

    #[test]
    fn a_transparent_picture_takes_the_clear_colour() {
        let mut image = image::RgbaImage::new(2, 1);
        image.put_pixel(1, 0, image::Rgba([10, 20, 30, 255]));
        let out = over(image, [1.0, 0.5, 0.0, 1.0]);
        assert_eq!(out.get_pixel(0, 0).0, [255, 128, 0, 255]);
        assert_eq!(out.get_pixel(1, 0).0, [10, 20, 30, 255]);
    }

    #[test]
    fn covers_fill_their_boxes_and_no_more() {
        let page = image::Rgba([200, 100, 0, 255]);
        let mut image = image::RgbaImage::from_pixel(4, 8, page);
        let cover = |kind, top, bottom| Cover {
            kind,
            rect: Rect::from_min_max(Pos2::new(0.0, top), Pos2::new(9.0, bottom)),
            read: true,
        };
        let covers = [
            cover(CoverKind::Keyboard, 3.0, 9.0),
            cover(CoverKind::StatusBar, 0.0, 1.0),
        ];
        lay_covers(&mut image, &covers, 2.0);
        let column = |y| image.get_pixel(3, y).0;
        assert_eq!([column(0), column(1)], [[168, 113, 58, 255]; 2]);
        assert_eq!([column(2), column(5)], [page.0; 2]);
        assert_eq!([column(6), column(7)], [[96, 96, 96, 255]; 2]);
    }

    #[test]
    fn a_picture_saves_into_a_folder_it_makes() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("shots/hover/card.png");
        let reply =
            save_png(1, &image::RgbaImage::new(3, 2), path.display().to_string()).expect("saved");
        assert!(reply.text.ends_with("(3x2 px)"), "{}", reply.text);
        assert_eq!(image::open(&path).expect("a PNG").width(), 3);
    }

    #[test]
    fn a_region_becomes_the_pixels_that_cover_it_inside_the_window() {
        let window = Rect::from_min_size(Pos2::ZERO, egui::vec2(640.0, 480.0));
        assert_eq!(
            pixel_box([10.0, 20.0, 300.0, 200.0], window, 2.0),
            Ok([20, 40, 600, 400])
        );
        assert_eq!(
            pixel_box([10.25, 0.0, 10.0, 10.0], window, 1.0),
            Ok([10, 0, 11, 10]),
            "part pixels count whole"
        );
        assert_eq!(
            pixel_box([600.0, 400.0, 100.0, 100.0], window, 1.0),
            Ok([600, 400, 40, 80]),
            "cut to the window"
        );
        let outside = pixel_box([700.0, 0.0, 10.0, 10.0], window, 1.0).expect_err("outside");
        assert!(outside.contains("outside the 640x480 window"), "{outside}");
        assert!(pixel_box([0.0, 0.0, 0.0, 10.0], window, 1.0).is_err());
        assert!(pixel_box([f32::NAN, 0.0, 10.0, 10.0], window, 1.0).is_err());
    }

    #[test]
    fn the_first_cover_is_laid_on_top() {
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(1.0, 1.0));
        let cover = |kind| Cover {
            kind,
            rect,
            read: true,
        };
        let covers = [CoverKind::ButtonBar, CoverKind::Keyboard].map(cover);
        let mut image = image::RgbaImage::new(1, 1);
        lay_covers(&mut image, &covers, 1.0);
        let gray = egui::lerp(KEYBOARD[0]..=BAR[0], BAR_SHARE).round() as u8;
        assert_eq!(
            image.get_pixel(0, 0).0[0],
            gray,
            "the bar over the keyboard"
        );
    }

    #[test]
    fn a_scale_sizes_the_picture_within_its_bounds() {
        assert_eq!(picture_scale(None), Ok(1.0));
        assert_eq!(picture_scale(Some(0.5)), Ok(0.5));
        for bad in [0.0, -1.0, 4.5, f32::NAN] {
            assert!(picture_scale(Some(bad)).is_err(), "{bad}");
        }
        let image = image::RgbaImage::new(300, 201);
        assert_eq!(resized(image.clone(), 0.5).dimensions(), (150, 101));
        assert_eq!(resized(image, 0.001).dimensions(), (1, 1));
    }
}
