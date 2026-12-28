//! Offscreen-only measurements used by `examples/measure.rs`.

use cadence_ui::color::{TONES, Tone};
use rune::render::{Gpu, NO_CLIP};
use rune::wgpu;

use crate::gpu::{Engine, FieldParams, QuadParams, small_size};
use crate::liquid::{LiquidLook, LiquidParams, liquid_size};
use crate::state::FieldColors;

/// Hardware timings for the two pieces of the compositor. A timing is the elapsed timestamp span
/// of `iterations` back-to-back single-draw passes divided by `iterations`: pass pipelining is
/// therefore amortized instead of counted once for every overlapped pass.
#[derive(Clone, Copy, Debug)]
pub struct GpuPassMeasurement {
    pub points: [f32; 2],
    pub scale: f32,
    pub target_pixels: [u32; 2],
    pub field_size: [u32; 2],
    pub field_texture_bytes: u64,
    pub iterations: u32,
    pub small_pass_ms: Option<f64>,
    pub quad_ms: Option<f64>,
    pub empty_pass_ms: Option<f64>,
}

/// `liquid` measures the field of Now Playing instead of the calm one.
pub fn measure_gpu_passes(points: [f32; 2], scale: f32, iterations: u32, liquid: bool) -> Result<GpuPassMeasurement, String> {
    let gpu = Gpu::try_with_features(Gpu::instance(), None, wgpu::Features::TIMESTAMP_QUERY)?;
    let device = &gpu.device;
    let queue = &gpu.queue;
    let target_pixels = [(points[0] * scale).round() as u32, (points[1] * scale).round() as u32];
    let field_size = if liquid { liquid_size(points[0], points[1]) } else { small_size(points[0], points[1]) };
    let mut engine = Engine::new(device, queue, field_size);
    let texture_bytes = engine.texture_memory();

    let from: FieldColors = [[0.24, 0.16, 0.52], [0.07, 0.30, 0.60], [0.54, 0.16, 0.36], [0.12, 0.42, 0.38]];
    let to: FieldColors = [[0.32, 0.18, 0.58], [0.08, 0.36, 0.64], [0.60, 0.20, 0.34], [0.16, 0.44, 0.40]];
    engine.write_field(queue, FieldParams { time: 13.75, mix: 0.42, gain: 0.78, motion: 0.85, veil: 1.0, points, from: &from, to: &to });
    if liquid {
        let tones = cadence_ui::Theme::default().tones;
        let params = LiquidParams { size: field_size, time: 13.75, opacity: 1.0, look: LiquidLook::default(), tones, glow: 0.5 };
        engine.write_liquid(device, queue, Some(params));
    }

    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("cadence ambient measurement target"),
        size: wgpu::Extent3d { width: target_pixels[0], height: target_pixels[1], depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let target_view = target.create_view(&Default::default());
    let quad_rect = [0.0, 0.0, target_pixels[0] as f32, target_pixels[1] as f32];

    // Warm pipeline creation and the driver out of the timed passes.
    let mut warmup = device.create_command_encoder(&Default::default());
    engine.draw_field(&mut warmup);
    engine.write_quad(
        queue,
        QuadParams {
            rect: quad_rect,
            target_size: target_pixels,
            scale,
            srgb_blend: true,
            clip: NO_CLIP,
            fade: [0; 4],
            opacity: 1.0,
            fade_stops: [0.0, 0.0],
        },
    );
    {
        let mut pass = warmup.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cadence ambient quad warmup"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target_view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        engine.draw_prepared_quad(device, &mut pass, wgpu::TextureFormat::Rgba8Unorm);
    }
    queue.submit([warmup.finish()]);
    device.poll(wgpu::PollType::wait_indefinitely()).ok();

    let timestamps = device.features().contains(wgpu::Features::TIMESTAMP_QUERY);
    let (small_pass_ms, quad_with_pass_ms, empty_pass_ms) = if timestamps {
        (
            measure_field_span(device, queue, &engine, iterations),
            measure_quad_span(device, queue, &mut engine, &target_view, target_pixels, iterations, true),
            measure_quad_span(device, queue, &mut engine, &target_view, target_pixels, iterations, false),
        )
    } else {
        (None, None, None)
    };
    let quad_ms = match (quad_with_pass_ms, empty_pass_ms) {
        (Some(with), Some(empty)) => Some((with - empty).max(0.0)),
        _ => None,
    };

    Ok(GpuPassMeasurement {
        points,
        scale,
        target_pixels,
        field_size,
        field_texture_bytes: texture_bytes,
        iterations,
        small_pass_ms,
        quad_ms,
        empty_pass_ms,
    })
}

/// One picture of the liquid field as it lies in its texture: width, height and RGBA bytes.
pub fn liquid_picture(points: [f32; 2], time: f64, look: LiquidLook, tones: [Tone; TONES]) -> Result<(u32, u32, Vec<u8>), String> {
    let gpu = Gpu::try_with_features(Gpu::instance(), None, wgpu::Features::empty())?;
    let (device, queue) = (&gpu.device, &gpu.queue);
    let size = liquid_size(points[0], points[1]);
    let mut engine = Engine::new(device, queue, size);
    engine.write_liquid(device, queue, Some(LiquidParams { size, time, opacity: 1.0, look, tones, glow: 0.0 }));
    let row = (size[0] * 4).div_ceil(256) * 256;
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("cadence liquid picture"),
        size: u64::from(row) * u64::from(size[1]),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    engine.draw_field(&mut encoder);
    encoder.copy_texture_to_buffer(
        engine.field_texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &read,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(size[1]) },
        },
        wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
    );
    queue.submit([encoder.finish()]);
    read.slice(..).map_async(wgpu::MapMode::Read, |_| ());
    device.poll(wgpu::PollType::wait_indefinitely()).map_err(|error| error.to_string())?;
    let mapped = read.slice(..).get_mapped_range().map_err(|error| error.to_string())?;
    let texels = mapped.chunks(row as usize).flat_map(|line| line[..size[0] as usize * 4].as_chunks::<4>().0.iter().copied());
    let rgba = texels
        .flat_map(|texel| {
            let bits = u32::from_le_bytes(texel);
            [(bits >> 2) as u8, (bits >> 12) as u8, (bits >> 22) as u8, 255]
        })
        .collect();
    Ok((size[0], size[1], rgba))
}

fn pass_timestamps<'q>(query_set: &'q wgpu::QuerySet, index: u32, first: bool, last: bool) -> Option<wgpu::RenderPassTimestampWrites<'q>> {
    (first || last).then(|| wgpu::RenderPassTimestampWrites {
        query_set,
        beginning_of_pass_write_index: first.then_some(index),
        end_of_pass_write_index: last.then_some(index + 1),
    })
}

fn measure_field_span(device: &wgpu::Device, queue: &wgpu::Queue, engine: &Engine, iterations: u32) -> Option<f64> {
    let queries = query_set(device);
    let mut encoder = device.create_command_encoder(&Default::default());
    for pass_index in 0..iterations {
        let writes = pass_timestamps(&queries, 0, pass_index == 0, pass_index + 1 == iterations);
        engine.draw_field_timed(&mut encoder, 1, writes);
    }
    read_span_ms(device, queue, encoder, &queries, iterations)
}

fn measure_quad_span(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    engine: &mut Engine,
    target_view: &wgpu::TextureView,
    target_pixels: [u32; 2],
    iterations: u32,
    draw: bool,
) -> Option<f64> {
    let queries = query_set(device);
    let mut encoder = device.create_command_encoder(&Default::default());
    for pass_index in 0..iterations {
        let writes = pass_timestamps(&queries, 0, pass_index == 0, pass_index + 1 == iterations);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cadence ambient quad measurement"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target_view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: writes,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if draw {
            engine.draw_prepared_quad(device, &mut pass, wgpu::TextureFormat::Rgba8Unorm);
        }
    }
    let _ = target_pixels;
    read_span_ms(device, queue, encoder, &queries, iterations)
}

fn query_set(device: &wgpu::Device) -> wgpu::QuerySet {
    device.create_query_set(&wgpu::QuerySetDescriptor {
        label: Some("cadence ambient measurement"),
        ty: wgpu::QueryType::Timestamp,
        count: 2,
    })
}

fn read_span_ms(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: wgpu::CommandEncoder,
    queries: &wgpu::QuerySet,
    iterations: u32,
) -> Option<f64> {
    let resolve = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("cadence ambient measurement resolve"),
        size: 16,
        usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("cadence ambient measurement read"),
        size: 16,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let submission = queue.submit([encoder.finish()]);
    device.poll(wgpu::PollType::Wait { submission_index: Some(submission), timeout: None }).ok();
    let mut resolve_encoder = device.create_command_encoder(&Default::default());
    resolve_encoder.resolve_query_set(queries, 0..2, &resolve, 0);
    resolve_encoder.copy_buffer_to_buffer(&resolve, 0, &read, 0, 16);
    queue.submit([resolve_encoder.finish()]);
    read.slice(..).map_async(wgpu::MapMode::Read, |_| ());
    device.poll(wgpu::PollType::wait_indefinitely()).ok();
    let ticks = {
        let mapped = read.slice(..).get_mapped_range().ok()?;
        [u64::from_le_bytes(mapped[0..8].try_into().ok()?), u64::from_le_bytes(mapped[8..16].try_into().ok()?)]
    };
    read.unmap();
    timestamp_ms(ticks[0], ticks[1], f64::from(queue.get_timestamp_period())).map(|ms| ms / f64::from(iterations))
}

fn timestamp_ms(begin: u64, end: u64, period_ns: f64) -> Option<f64> {
    (end > begin && begin != 0 && end != u64::MAX && period_ns.is_finite() && period_ns > 0.0)
        .then(|| (end - begin) as f64 * period_ns / 1e6)
}
