//! Draws a frame's output into an image of the whole window. `egui_kittest` draws the safe
//! part of it alone, so an app told of a phone's bars would lose the rows beside them. The
//! passes are the ones `WgpuTestRenderer::render` makes (egui_kittest 0.38).

use egui_wgpu::{RenderState, ScreenDescriptor, wgpu};
use image::RgbaImage;
use std::sync::mpsc;
use std::time::Duration;

/// How long the GPU gets to draw: a software one may take seconds.
const WAIT: Duration = Duration::from_secs(10);
/// Bytes a pixel takes.
const PIXEL: u32 = 4;

/// The frame `output` as `ctx` lays it out, over a clear background.
pub(super) fn render(
    state: &RenderState,
    ctx: &egui::Context,
    output: &egui::FullOutput,
) -> Result<RgbaImage, String> {
    let ppp = ctx.pixels_per_point();
    let size = (ctx.viewport_rect().size() * ppp).round();
    let screen = ScreenDescriptor {
        pixels_per_point: ppp,
        size_in_pixels: [size.x as u32, size.y as u32],
    };
    let shapes = ctx.tessellate(output.shapes.clone(), ppp);
    let texture = target(state, screen.size_in_pixels);
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let mut encoder = encoder(state);
    let mut renderer = state.renderer.write();
    let buffers =
        renderer.update_buffers(&state.device, &state.queue, &mut encoder, &shapes, &screen);
    let mut pass = encoder
        .begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("egui-headless picture"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            ..Default::default()
        })
        .forget_lifetime();
    renderer.render(&mut pass, &shapes, &screen);
    drop(pass);
    state
        .queue
        .submit(buffers.into_iter().chain([encoder.finish()]));
    read_back(state, &texture)
}

fn encoder(state: &RenderState) -> wgpu::CommandEncoder {
    let described = wgpu::CommandEncoderDescriptor::default();
    state.device.create_command_encoder(&described)
}

fn target(state: &RenderState, [width, height]: [u32; 2]) -> wgpu::Texture {
    state.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("egui-headless picture"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: state.target_format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// The texture's pixels, once the GPU has drawn them.
fn read_back(state: &RenderState, texture: &wgpu::Texture) -> Result<RgbaImage, String> {
    let (width, height) = (texture.width(), texture.height());
    let padded = (width * PIXEL).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = state.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("egui-headless picture"),
        size: u64::from(padded) * u64::from(height),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = encoder(state);
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: None,
            },
        },
        texture.size(),
    );
    let copied = state.queue.submit([encoder.finish()]);
    let (tx, rx) = mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |mapped| {
            let _ = tx.send(mapped);
        });
    state
        .device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(copied),
            timeout: Some(WAIT),
        })
        .map_err(|e| format!("the GPU did not finish: {e}"))?;
    rx.recv()
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let bytes = buffer
        .slice(..)
        .get_mapped_range()
        .map_err(|e| e.to_string())?;
    // Whole rows: the mapped memory can be slow to read a byte at a time.
    let pixels: Vec<u8> = bytes
        .chunks_exact(padded as usize)
        .flat_map(|row| &row[..(width * PIXEL) as usize])
        .copied()
        .collect();
    RgbaImage::from_raw(width, height, pixels).ok_or_else(|| "the picture came short".to_owned())
}

#[cfg(test)]
mod tests {
    use super::super::picture::renderer;
    use super::*;
    use egui_kittest::TestRenderer as _;

    /// A page drawn by `egui_kittest` and by [`render`], with `top` points told as not safe.
    fn both(top: f32) -> [RgbaImage; 2] {
        let mut kittest = renderer().expect("an adapter");
        let mut cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut frame = eframe::Frame::_new_kittest();
        kittest.setup_eframe(&mut cc, &mut frame);
        let ctx = egui::Context::default();
        let insets = egui::epaint::MarginF32 {
            top,
            ..Default::default()
        };
        // A width whose rows take padding on the way back.
        let size = egui::vec2(101.0, 60.0);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            safe_area_insets: Some(egui::SafeAreaInsets(insets)),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            let _ = ui.button("Pay rent");
        });
        kittest.handle_delta(&mut output.textures_delta);
        let state = frame.wgpu_render_state().expect("a render state");
        let ours = render(state, &ctx, &output).expect("drawn");
        [kittest.render(&ctx, &output).expect("drawn"), ours]
    }

    #[test]
    fn it_draws_what_egui_kittest_draws() {
        let [theirs, ours] = both(0.0);
        assert!(ours.pixels().any(|p| p[3] > 0), "something shows");
        assert!(theirs == ours);
    }

    #[test]
    fn it_draws_the_part_beside_the_safe_area_too() {
        let [theirs, ours] = both(20.0);
        assert_eq!(theirs.dimensions(), (101, 40));
        assert_eq!(ours.dimensions(), (101, 60));
    }
}
