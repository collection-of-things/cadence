//! Glass over a picture, without the app: `beside <in.png> <out.png> x,y,w,h,r,thickness[,px,py] …`
//! in points of a picture at `SCALE` (2). Made for looking at it beside the system's own.

use cadence_glass::{Engine, Glass, Pane, Site};
use rune::render::{Gpu, NO_CLIP};
use rune::wgpu;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let scale: f32 = std::env::var("SCALE").map_or(2.0, |scale| scale.parse().unwrap());
    let solid = if std::env::var_os("SOLID").is_some() { 1.0 } else { 0.0 };
    let picture = image::open(&args[0]).unwrap().to_rgba8();
    let window = [picture.width(), picture.height()];
    let panes: Vec<Pane> = args[2..]
        .iter()
        .map(|arg| {
            let v: Vec<f32> = arg.split(',').map(|v| v.parse().unwrap()).collect();
            let press = if v.len() > 7 { ([v[6] * scale, v[7] * scale], 1.0) } else { ([0.0; 2], 0.0) };
            Pane {
                glass: Glass { thickness: v[5] },
                rect: [v[0] * scale, v[1] * scale, v[2] * scale, v[3] * scale],
                radii: [-v[4] * scale; 4],
                clip: NO_CLIP,
                fade: [0; 4],
                fade_stops: [0.0; 2],
                opacity: 1.0,
                press,
            }
        })
        .collect();

    let gpu = Gpu::try_with_features(Gpu::instance(), None, wgpu::Features::empty()).unwrap();
    let (device, queue) = (&gpu.device, &gpu.queue);
    let extent = wgpu::Extent3d { width: window[0], height: window[1], depth_or_array_layers: 1 };
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let row = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(window[0] * 4), rows_per_image: None };
    queue.write_texture(target.as_image_copy(), &picture, row, extent);
    let view = target.create_view(&Default::default());
    let mut engine = Engine::new(device);
    let mut encoder = device.create_command_encoder(&Default::default());
    let site = Site { origin: [0.0; 2], size: window, scale, srgb_blend: true };
    engine.look_behind(device, queue, &mut encoder, &view, scale, 0, &panes);
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        for (index, pane) in panes.iter().enumerate() {
            engine.draw(device, queue, &mut pass, format, site, 0, index, pane, window, solid);
        }
    }
    let line = (window[0] * 4).div_ceil(256) * 256;
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(line) * u64::from(window[1]),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(line), rows_per_image: None };
    encoder.copy_texture_to_buffer(target.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &read, layout }, extent);
    queue.submit([encoder.finish()]);
    read.slice(..).map_async(wgpu::MapMode::Read, |_| ());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let mapped = read.slice(..).get_mapped_range().unwrap();
    let pixels: Vec<u8> = mapped.chunks(line as usize).flat_map(|row| row[..window[0] as usize * 4].iter().copied()).collect();
    image::RgbaImage::from_raw(window[0], window[1], pixels).unwrap().save(&args[1]).unwrap();
}
