//! Device-owned resources for the low-resolution field pass and the covering quad.

use std::collections::HashMap;

use rune::render::{CLIP_WGSL, EffectSite};
use rune::wgpu;

use crate::liquid::{LiquidParams, LiquidPass};
use crate::page::{PageParams, PagePass};
use crate::shader::{FIELD_WGSL, GRAIN_SIDE, QUAD_WGSL};
use crate::state::{FieldColors, WEIGHTS};

#[derive(Clone, Copy)]
pub(crate) struct QuadParams {
    pub(crate) rect: [f32; 4],
    pub(crate) target_size: [u32; 2],
    pub(crate) scale: f32,
    pub(crate) srgb_blend: bool,
    pub(crate) clip: [f32; 4],
    pub(crate) fade: [u32; 4],
    pub(crate) opacity: f32,
    pub(crate) fade_stops: [f32; 2],
}

/// The opacity of the film grain over the calm field, and over the liquid one.
const GRAIN: f32 = 0.05;
const LIQUID_GRAIN: f32 = 0.012;

pub(crate) struct Engine {
    pub(crate) size: [u32; 2],
    field_pipeline: wgpu::RenderPipeline,
    field_uniform: wgpu::Buffer,
    pub(crate) field_texture: wgpu::Texture,
    field_view: wgpu::TextureView,
    field_group: wgpu::BindGroup,
    /// Made when Now Playing first opens. Drawn while it holds the opacity to draw it with.
    liquid: Option<LiquidPass>,
    liquid_opacity: f32,
    /// Made when a page first says where its light stands, and drawn in place of the calm field.
    page: Option<PagePass>,
    page_shows: bool,
    quad_module: wgpu::ShaderModule,
    quad_uniform: wgpu::Buffer,
    quad_uniform_cache: Option<[u8; QUAD_UNIFORM_BYTES]>,
    quad_sampler: wgpu::Sampler,
    grain_view: wgpu::TextureView,
    quad_group: wgpu::BindGroup,
    quad_pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
}

impl Engine {
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue, size: [u32; 2]) -> Self {
        use wgpu::BufferUsages as B;
        let field_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cadence ambient field"),
            source: wgpu::ShaderSource::Wgsl(FIELD_WGSL.into()),
        });
        let field_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadence ambient field"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &field_module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &field_module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: FIELD_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, ..Default::default() },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let field_uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cadence ambient field uniforms"),
            size: FIELD_UNIFORM_BYTES as u64,
            usage: B::UNIFORM | B::COPY_DST,
            mapped_at_creation: false,
        });
        let quad_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cadence ambient quad"),
            source: wgpu::ShaderSource::Wgsl(format!("{CLIP_WGSL}{QUAD_WGSL}").into()),
        });
        let quad_uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cadence ambient quad uniforms"),
            size: QUAD_UNIFORM_BYTES as u64,
            usage: B::UNIFORM | B::COPY_DST,
            mapped_at_creation: false,
        });
        let quad_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("cadence ambient linear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let (field_texture, field_view) = field_texture(device, size);
        let field_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadence ambient field uniforms"),
            layout: &field_pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: field_uniform.as_entire_binding() }],
        });
        let grain_view = grain_texture(device, queue);
        let quad_group = quad_group(device, &quad_uniform, &quad_sampler, &field_view, &grain_view);
        Self {
            size,
            field_pipeline,
            field_uniform,
            field_texture,
            field_view,
            field_group,
            liquid: None,
            liquid_opacity: 0.0,
            page: None,
            page_shows: false,
            quad_module,
            quad_uniform,
            quad_uniform_cache: None,
            quad_sampler,
            grain_view,
            quad_group,
            quad_pipelines: HashMap::new(),
        }
    }

    /// Reallocates only the small texture; pipelines and uniform buffers survive resizes.
    pub(crate) fn resize(&mut self, device: &wgpu::Device, size: [u32; 2]) {
        if self.size == size {
            return;
        }
        self.size = size;
        let (texture, view) = field_texture(device, size);
        self.field_texture = texture;
        self.field_view = view;
        self.quad_group = quad_group(device, &self.quad_uniform, &self.quad_sampler, &self.field_view, &self.grain_view);
    }

    pub(crate) fn texture_memory(&self) -> u64 {
        u64::from(self.size[0]) * u64::from(self.size[1]) * 4
    }

    pub(crate) fn write_field(&mut self, queue: &wgpu::Queue, params: FieldParams<'_>) {
        queue.write_buffer(&self.field_uniform, 0, &field_uniform_bytes(self.size, params));
    }

    /// The liquid field to lay over the calm one from now on, if any.
    pub(crate) fn write_liquid(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, params: Option<LiquidParams>) {
        self.liquid_opacity = params.map_or(0.0, |params| params.opacity);
        if let Some(params) = params {
            self.liquid.get_or_insert_with(|| LiquidPass::new(device)).write(queue, params);
        }
    }

    /// The light of the open page from now on, if it shows.
    pub(crate) fn write_page(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, params: Option<PageParams>) {
        self.page_shows = params.is_some();
        if let Some(params) = params {
            self.page.get_or_insert_with(|| PagePass::new(device)).write(queue, params);
        }
    }

    pub(crate) fn draw_field(&self, encoder: &mut wgpu::CommandEncoder) {
        self.draw_field_timed(encoder, 1, None);
    }

    pub(crate) fn draw_field_timed(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        iterations: u32,
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cadence ambient field"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.field_view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        for _ in 0..iterations {
            if let Some(page) = self.page.as_ref().filter(|_| self.page_shows) {
                page.draw(&mut pass);
            } else if self.liquid_opacity < 1.0 {
                pass.set_pipeline(&self.field_pipeline);
                pass.set_bind_group(0, &self.field_group, &[]);
                pass.draw(0..3, 0..1);
            }
            if let Some(liquid) = self.liquid.as_ref().filter(|_| self.liquid_opacity > 0.0) {
                liquid.draw(&mut pass);
            }
        }
    }

    pub(crate) fn draw_quad(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, pass: &mut wgpu::RenderPass<'_>, site: &EffectSite<'_>) {
        if site.instance.rect[2] <= 0.0 || site.instance.rect[3] <= 0.0 || site.size[0] == 0 || site.size[1] == 0 || site.opacity <= 0.0 {
            return;
        }
        let [x, y, w, h] = site.instance.rect;
        let local = [x - site.origin[0], y - site.origin[1], w, h];
        let [cx0, cy0, cx1, cy1] = site.instance.clip;
        let clip = [cx0 - site.origin[0], cy0 - site.origin[1], cx1 - site.origin[0], cy1 - site.origin[1]];
        self.write_quad(
            queue,
            QuadParams {
                rect: local,
                target_size: site.size,
                scale: site.scale,
                srgb_blend: site.srgb_blend,
                clip,
                fade: site.instance.fade,
                opacity: site.opacity,
                fade_stops: site.fade_stops,
            },
        );
        self.draw_prepared_quad(device, pass, site.format);
    }

    pub(crate) fn write_quad(&mut self, queue: &wgpu::Queue, params: QuadParams) {
        // Glass is clean: the liquid field keeps only enough grain not to look printed.
        let grain = GRAIN + (LIQUID_GRAIN - GRAIN) * self.liquid_opacity;
        let bytes = quad_uniform_bytes(params, grain);
        if self.quad_uniform_cache != Some(bytes) {
            queue.write_buffer(&self.quad_uniform, 0, &bytes);
            self.quad_uniform_cache = Some(bytes);
        }
    }

    pub(crate) fn draw_prepared_quad(&mut self, device: &wgpu::Device, pass: &mut wgpu::RenderPass<'_>, format: wgpu::TextureFormat) {
        pass.set_pipeline(self.quad_pipeline(device, format));
        pass.set_bind_group(0, &self.quad_group, &[]);
        pass.draw(0..4, 0..1);
    }

    fn quad_pipeline(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) -> &wgpu::RenderPipeline {
        let module = &self.quad_module;
        self.quad_pipelines.entry(format).or_insert_with(|| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("cadence ambient quad"),
                bind_group_layouts: &[Some(&quad_layout(device))],
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("cadence ambient quad"),
                layout: Some(&layout),
                vertex: wgpu::VertexState { module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct FieldParams<'a> {
    pub(crate) time: f32,
    pub(crate) mix: f32,
    pub(crate) gain: f32,
    pub(crate) motion: f32,
    pub(crate) veil: f32,
    /// The slot's size in points.
    pub(crate) points: [f32; 2],
    pub(crate) from: &'a FieldColors,
    pub(crate) to: &'a FieldColors,
}

pub(crate) fn small_size(width_points: f32, height_points: f32) -> [u32; 2] {
    // The Electron comment says a quarter, but its canvas uses 0.24 with 240x140 minima;
    // behaviour is the specification here.
    [(width_points * 0.24).round().max(240.0) as u32, (height_points * 0.24).round().max(140.0) as u32]
}

/// The folds behind the pages have finer edges than the calm field.
pub(crate) fn page_size(width_points: f32, height_points: f32) -> [u32; 2] {
    [width_points, height_points].map(|points| (points * 0.4).round().max(1.0) as u32)
}

fn field_texture(device: &wgpu::Device, size: [u32; 2]) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("cadence ambient field"),
        size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FIELD_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    (texture, view)
}

fn quad_group(
    device: &wgpu::Device,
    uniform: &wgpu::Buffer,
    sampler: &wgpu::Sampler,
    view: &wgpu::TextureView,
    grain: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("cadence ambient quad"),
        layout: &quad_layout(device),
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
            wgpu::BindGroupEntry { binding: 2, resource: uniform.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(grain) },
        ],
    })
}

fn quad_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
    let texture = wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: true },
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("cadence ambient quad"),
        entries: &[
            entry(0, texture),
            entry(1, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            },
            entry(3, texture),
        ],
    })
}

/// Film grain in the colour channels and triangular dither in alpha, from one fixed sequence.
fn grain_texture(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    let size = wgpu::Extent3d { width: GRAIN_SIDE, height: GRAIN_SIDE, depth_or_array_layers: 1 };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("cadence ambient grain"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut seed = 0x9E37_79B9_u32;
    let mut noise = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed >> 24) as u8
    };
    let texels: Vec<u8> = (0..GRAIN_SIDE * GRAIN_SIDE).flat_map(|_| [noise(), noise(), noise(), (noise() / 2) + (noise() / 2)]).collect();
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        &texels,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(GRAIN_SIDE * 4), rows_per_image: None },
        size,
    );
    texture.create_view(&Default::default())
}

/// Ten bits a channel in the same four bytes: the field is dark and stretched eightfold, where
/// eight bits show steps.
pub(crate) const FIELD_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgb10a2Unorm;
const FIELD_UNIFORM_BYTES: usize = 48 * 4;
const QUAD_UNIFORM_BYTES: usize = 24 * 4;

fn push(out: &mut [u8], at: &mut usize, value: f32) {
    out[*at..*at + 4].copy_from_slice(&value.to_le_bytes());
    *at += 4;
}

fn push_u32(out: &mut [u8], at: &mut usize, value: u32) {
    out[*at..*at + 4].copy_from_slice(&value.to_le_bytes());
    *at += 4;
}

fn field_uniform_bytes(size: [u32; 2], params: FieldParams<'_>) -> [u8; FIELD_UNIFORM_BYTES] {
    let mut out = [0_u8; FIELD_UNIFORM_BYTES];
    let mut at = 0;
    for value in [
        size[0] as f32,
        size[1] as f32,
        params.time,
        params.mix,
        params.gain,
        params.motion,
        WEIGHTS[0],
        WEIGHTS[1],
        WEIGHTS[2],
        WEIGHTS[3],
        0.0,
        0.0,
        params.veil,
        params.points[0],
        params.points[1],
        0.0,
    ] {
        push(&mut out, &mut at, value);
    }
    for colors in [params.from, params.to] {
        for color in colors {
            for channel in color {
                push(&mut out, &mut at, *channel);
            }
            push(&mut out, &mut at, 0.0);
        }
    }
    debug_assert_eq!(at, FIELD_UNIFORM_BYTES);
    out
}

fn quad_uniform_bytes(params: QuadParams, grain: f32) -> [u8; QUAD_UNIFORM_BYTES] {
    let mut out = [0_u8; QUAD_UNIFORM_BYTES];
    let mut at = 0;
    for value in params.rect {
        push(&mut out, &mut at, value);
    }
    for value in [params.target_size[0] as f32, params.target_size[1] as f32, if params.srgb_blend { 1.0 } else { 0.0 }, params.opacity] {
        push(&mut out, &mut at, value);
    }
    let scale = params.scale.max(0.0001);
    for value in [params.rect[2] / scale, params.rect[3] / scale, 0.0, scale] {
        push(&mut out, &mut at, value);
    }
    for value in params.clip {
        push(&mut out, &mut at, value);
    }
    for value in params.fade {
        push_u32(&mut out, &mut at, value);
    }
    for value in [params.fade_stops[0], params.fade_stops[1], grain, 0.0] {
        push(&mut out, &mut at, value);
    }
    debug_assert_eq!(at, QUAD_UNIFORM_BYTES);
    out
}
