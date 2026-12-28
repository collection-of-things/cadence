//! The passes: a small blurred copy of what is behind, and the glass that shows it.

use rune::render::CLIP_WGSL;
use rune::wgpu;

use crate::Glass;
use crate::look::ROOM;

/// A full grid can share a single backdrop. Keep this in sync with Panes in glass.wgsl.
/// 64 × 176 bytes still fits the 16 KiB minimum uniform binding size.
pub const MOST: usize = 64;
/// Ten bits a channel: the copy is dark, and it is stretched.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgb10a2Unorm;
const WORDS: usize = 44;
const PANE_BYTES: u64 = WORDS as u64 * 4;

/// One piece of glass in a window, in window pixels.
#[derive(Clone, Copy, Debug)]
pub struct Pane {
    pub glass: Glass,
    pub rect: [f32; 4],
    pub radii: [f32; 4],
    pub clip: [f32; 4],
    pub fade: [u32; 4],
    pub fade_stops: [f32; 2],
    pub opacity: f32,
    /// Where it is pressed, and how much.
    pub press: ([f32; 2], f32),
}

/// What a pane is drawn into.
#[derive(Clone, Copy, Debug)]
pub struct Site {
    pub origin: [f32; 2],
    pub size: [u32; 2],
    /// Pixels in a point.
    pub scale: f32,
    pub srgb_blend: bool,
}

/// A window's worth of blurred copies. Glass over glass needs one each.
struct Copies {
    size: [u32; 2],
    /// The window in pixels, which the copy covers from its top left corner.
    window: [u32; 2],
    small: wgpu::TextureView,
    middle: wgpu::TextureView,
    far: wgpu::TextureView,
    panes: wgpu::Buffer,
    small_group: Option<wgpu::BindGroup>,
    across_group: wgpu::BindGroup,
    down_group: wgpu::BindGroup,
    glass_group: wgpu::BindGroup,
    /// A copy of the target, where that cannot be read directly.
    whole: Option<wgpu::Texture>,
    /// What the pieces were last drawn from, as it stands in the second half of `panes`.
    drawn: Vec<[u8; PANE_BYTES as usize]>,
}

pub struct Engine {
    module: wgpu::ShaderModule,
    layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    small: wgpu::RenderPipeline,
    across: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    glass: Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    sampler: wgpu::Sampler,
    layers: Vec<Copies>,
}

impl Engine {
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cadence glass"),
            source: wgpu::ShaderSource::Wgsl(format!("{CLIP_WGSL}{}", include_str!("glass.wgsl")).into()),
        });
        let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None };
        let picture = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let uniform = wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cadence glass"),
            entries: &[
                entry(0, both, uniform),
                entry(1, wgpu::ShaderStages::FRAGMENT, picture),
                entry(2, wgpu::ShaderStages::FRAGMENT, picture),
                entry(3, wgpu::ShaderStages::FRAGMENT, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cadence glass"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("cadence glass"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let of = |vs, fs| pipeline(device, &pipeline_layout, &module, (vs, fs), FORMAT, None);
        let (small, across, down) = (of("small_vs", "small_fs"), of("across_vs", "across_fs"), of("down_vs", "down_fs"));
        Self { module, layout, pipeline_layout, small, across, down, glass: Vec::new(), sampler, layers: Vec::new() }
    }

    /// Bytes of texture held.
    pub fn bytes(&self) -> u64 {
        let of = |copies: &Copies| {
            let small = u64::from(copies.size[0]) * u64::from(copies.size[1]) * 4 * 3;
            small + copies.whole.as_ref().map_or(0, |whole| u64::from(whole.width()) * u64::from(whole.height()) * 4)
        };
        self.layers.iter().map(of).sum()
    }

    /// Give back the copies of layers from `count` on.
    pub fn keep_layers(&mut self, count: usize) {
        self.layers.truncate(count);
    }

    /// Whether `layer` holds a copy to draw glass from, for a window of this size.
    pub fn has_layer(&self, layer: usize, window: [u32; 2]) -> bool {
        self.layers.get(layer).is_some_and(|copies| copies.window == window)
    }

    /// Copy what `target` holds behind `panes`, and blur it. The passes are the engine's own, so
    /// none may be open on `encoder`.
    #[allow(clippy::too_many_arguments)]
    pub fn look_behind(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        scale: f32,
        layer: usize,
        panes: &[Pane],
    ) {
        let texture = target.texture();
        let window = [texture.width(), texture.height()];
        // Two points a texel: finer than any blur here, and a sixteenth of the pixels at 2x.
        let shrink = (2.0 * scale).round().clamp(2.0, 6.0);
        let size = window.map(|side| (side as f32 / shrink).ceil().max(1.0) as u32);
        while self.layers.len() <= layer {
            let copies = self.copies(device, size, window);
            self.layers.push(copies);
        }
        if self.layers[layer].size != size || self.layers[layer].window != window {
            self.layers[layer] = self.copies(device, size, window);
        }
        let panes = &panes[..panes.len().min(MOST)];
        let reach = |pane: &Pane| 3.0 * pane.blur(scale) + 16.0;
        let copies = &mut self.layers[layer];
        let site = Site { origin: [0.0; 2], size: window, scale, srgb_blend: true };
        for (index, pane) in panes.iter().enumerate() {
            queue.write_buffer(&copies.panes, index as u64 * PANE_BYTES, &pane.bytes(site, window, 0.0));
        }

        let readable = texture.usage().contains(wgpu::TextureUsages::TEXTURE_BINDING);
        let source = if readable {
            target.clone()
        } else {
            let format = texture.format();
            let fits = |whole: &wgpu::Texture| [whole.width(), whole.height()] == window && whole.format() == format;
            let whole = match copies.whole.take().filter(fits) {
                Some(whole) => whole,
                None => device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("cadence glass, what is behind"),
                    size: texture.size(),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                }),
            };
            for pane in panes {
                let [x, y, w, h] = pane.rect;
                let room = reach(pane);
                let edge = |at: f32, most: u32| at.clamp(0.0, most as f32) as u32;
                let lo = [edge((x - room).floor(), window[0]), edge((y - room).floor(), window[1])];
                let hi = [edge((x + w + room).ceil(), window[0]), edge((y + h + room).ceil(), window[1])];
                let origin = wgpu::Origin3d { x: lo[0], y: lo[1], z: 0 };
                let extent =
                    wgpu::Extent3d { width: hi[0].saturating_sub(lo[0]), height: hi[1].saturating_sub(lo[1]), depth_or_array_layers: 1 };
                if extent.width == 0 || extent.height == 0 {
                    continue;
                }
                let at = |texture| wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin, aspect: wgpu::TextureAspect::All };
                encoder.copy_texture_to_texture(at(texture), at(&whole), extent);
            }
            let view = whole.create_view(&Default::default());
            copies.whole = Some(whole);
            view
        };
        // The window's texture is another one in every frame.
        copies.small_group = Some(group(device, &self.layout, &copies.panes, &source, &source, &self.sampler));

        let count = panes.len() as u32;
        let passes = [
            (&copies.small, &self.small, copies.small_group.as_ref()),
            (&copies.middle, &self.across, Some(&copies.across_group)),
            (&copies.far, &self.down, Some(&copies.down_group)),
        ];
        for (view, pipeline, group) in passes {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cadence glass, what is behind"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..4, 0..count);
        }
    }

    /// Draw the piece of glass `index` of `layer`. `solid` is how little shines through, up to 1.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pass: &mut wgpu::RenderPass<'_>,
        format: wgpu::TextureFormat,
        site: Site,
        layer: usize,
        index: usize,
        pane: &Pane,
        window: [u32; 2],
        solid: f32,
    ) {
        if index >= MOST {
            return;
        }
        // Solid glass has nothing behind it to look at, but the shader still names a picture.
        let solid = if self.has_layer(layer, window) { solid } else { 1.0 };
        while self.layers.len() <= layer {
            let copies = self.copies(device, [1, 1], [1, 1]);
            self.layers.push(copies);
        }
        if !self.glass.iter().any(|(made, _)| *made == format) {
            let blend = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
            let made = pipeline(device, &self.pipeline_layout, &self.module, ("glass_vs", "glass_fs"), format, blend);
            self.glass.push((format, made));
        }
        let Some((_, pipeline)) = self.glass.iter().find(|(made, _)| *made == format) else { return };
        let copies = &mut self.layers[layer];
        // The second half of the buffer is for drawing: the first one was read by the copies.
        let slot = MOST + index;
        let bytes = pane.bytes(site, window, solid);
        if copies.drawn[index] != bytes {
            copies.drawn[index] = bytes;
            queue.write_buffer(&copies.panes, slot as u64 * PANE_BYTES, &bytes);
        }
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &copies.glass_group, &[]);
        pass.draw(0..4, index as u32..index as u32 + 1);
    }

    fn copies(&self, device: &wgpu::Device, size: [u32; 2], window: [u32; 2]) -> Copies {
        let texture = || {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("cadence glass, small copy"),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            texture.create_view(&Default::default())
        };
        let panes = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cadence glass panes"),
            size: PANE_BYTES * MOST as u64 * 2,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let (small, middle, far) = (texture(), texture(), texture());
        let first = |near, far| group(device, &self.layout, &panes, near, far, &self.sampler);
        let (across_group, down_group) = (first(&small, &small), first(&middle, &middle));
        let glass_group = half_group(device, &self.layout, &panes, MOST as u64, &small, &far, &self.sampler);
        Copies {
            size,
            window,
            small,
            middle,
            far,
            panes,
            small_group: None,
            across_group,
            down_group,
            glass_group,
            whole: None,
            drawn: vec![[0; PANE_BYTES as usize]; MOST],
        }
    }
}

impl Pane {
    fn blur(&self, scale: f32) -> f32 {
        self.glass.look([1.0, 1.0], 1.0).blur * scale
    }

    fn bytes(&self, site: Site, window: [u32; 2], solid: f32) -> [u8; PANE_BYTES as usize] {
        let scale = site.scale;
        let [_, _, w, h] = self.rect;
        let radius = self.radii.iter().fold(0.0_f32, |most, radius| most.max(radius.abs()));
        let look = self.glass.look([w / scale, h / scale], radius / scale);
        let ([px, py], press) = self.press;
        let [drop, softness, strength] = look.shadow;
        let mut words = [0.0_f32; WORDS];
        let rows: [[f32; 4]; 11] = [
            self.rect,
            self.radii,
            self.clip,
            self.fade.map(f32::from_bits),
            [site.origin[0], site.origin[1], site.size[0] as f32, site.size[1] as f32],
            [look.bevel * scale, look.bend * scale, look.clear, look.blur * scale],
            [look.darkest, look.brightest, look.rich, solid],
            [px, py, press, 72.0 * scale],
            [drop * scale, softness * scale, strength, ROOM * scale],
            [1.0 / window[0] as f32, 1.0 / window[1] as f32, scale, if site.srgb_blend { 1.0 } else { 0.0 }],
            [self.fade_stops[0], self.fade_stops[1], self.opacity, 1.0],
        ];
        words.as_chunks_mut::<4>().0.iter_mut().zip(rows).for_each(|(to, row)| *to = row);
        let mut bytes = [0; PANE_BYTES as usize];
        bytes.as_chunks_mut::<4>().0.iter_mut().zip(words).for_each(|(to, word)| *to = word.to_le_bytes());
        bytes
    }
}

fn group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    panes: &wgpu::Buffer,
    near: &wgpu::TextureView,
    far: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    half_group(device, layout, panes, 0, near, far, sampler)
}

fn half_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    panes: &wgpu::Buffer,
    first: u64,
    near: &wgpu::TextureView,
    far: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    let size = std::num::NonZeroU64::new(PANE_BYTES * MOST as u64);
    let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("cadence glass"),
        layout,
        entries: &[
            entry(0, wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: panes, offset: first * PANE_BYTES, size })),
            entry(1, wgpu::BindingResource::TextureView(near)),
            entry(2, wgpu::BindingResource::TextureView(far)),
            entry(3, wgpu::BindingResource::Sampler(sampler)),
        ],
    })
}

fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    (vs, fs): (&str, &str),
    format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(fs),
        layout: Some(layout),
        vertex: wgpu::VertexState { module, entry_point: Some(vs), compilation_options: Default::default(), buffers: &[] },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(fs),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
        }),
        primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}
