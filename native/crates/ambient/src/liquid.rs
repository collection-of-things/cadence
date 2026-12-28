//! The liquid field of Now Playing: six tones of the cover, folded through each other like thick
//! glass, with light catching on the folds.
//!
//! It is drawn over the calm field into the same small texture and fades in with Now Playing, so
//! the rest of the app never runs it.

use rune::wgpu;

use cadence_ui::color::{TONES, Tone};

use crate::gpu::FIELD_FORMAT;

/// How a page wants the field: where its light stands, and where words need it calm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiquidLook {
    /// The brightest place, as shares of the window's width and height.
    pub light: [f32; 2],
    /// How far that light reaches, as a share of the window's height.
    pub reach: f32,
    /// How large the folds are. 1 gives two or three across the window.
    pub scale: f32,
    /// How far the folds bend the colours behind them.
    pub glass: f32,
    /// The words' place as left, top, right and bottom shares of the window. The field is held
    /// darker and quieter there, with no edge to see.
    pub calm: [f32; 4],
    /// How much, 0 to 1.
    pub calming: f32,
    /// Lightness of the whole field, 1 as designed.
    pub level: f32,
}

impl Default for LiquidLook {
    fn default() -> Self {
        Self { light: [0.3, 0.4], reach: 0.9, scale: 1.0, glass: 1.0, calm: [0.5, 0.0, 1.0, 1.0], calming: 0.5, level: 1.0 }
    }
}

impl LiquidLook {
    pub(crate) fn toward(&mut self, to: &Self, share: f32) {
        let go = |from: &mut f32, to: f32| {
            *from += (to - *from) * share;
            if (to - *from).abs() < 0.0005 {
                *from = to;
            }
        };
        go(&mut self.light[0], to.light[0]);
        go(&mut self.light[1], to.light[1]);
        go(&mut self.reach, to.reach);
        go(&mut self.scale, to.scale);
        go(&mut self.glass, to.glass);
        for (from, to) in self.calm.iter_mut().zip(to.calm) {
            go(from, to);
        }
        go(&mut self.calming, to.calming);
        go(&mut self.level, to.level);
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct LiquidParams {
    /// Texels of the target.
    pub(crate) size: [u32; 2],
    pub(crate) time: f64,
    pub(crate) opacity: f32,
    pub(crate) look: LiquidLook,
    pub(crate) tones: [Tone; TONES],
    /// How far the light has opened for a beat, 0 to about 1.
    pub(crate) glow: f32,
}

/// The texture is this share of the window's points while the liquid field shows. Its folds have
/// finer edges than the calm field, which is drawn at 0.24.
const SHARE: f32 = 0.4;

pub(crate) fn liquid_size(width_points: f32, height_points: f32) -> [u32; 2] {
    [(width_points * SHARE).round().max(240.0) as u32, (height_points * SHARE).round().max(140.0) as u32]
}

pub(crate) struct LiquidPass {
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
}

const UNIFORM_BYTES: usize = (20 + TONES * 4) * 4;
/// How far the liquid gets in a second of its time. Slow enough to read words over.
const DRIFT: f64 = 0.5;

impl LiquidPass {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cadence liquid field"),
            source: wgpu::ShaderSource::Wgsl(LIQUID_WGSL.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadence liquid field"),
            layout: None,
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: FIELD_FORMAT,
                    // The texture has two bits of alpha, so the opacity is blended here and not kept.
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::COLOR,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cadence liquid field uniforms"),
            size: UNIFORM_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadence liquid field uniforms"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
        });
        Self { pipeline, uniform, group }
    }

    pub(crate) fn write(&self, queue: &wgpu::Queue, params: LiquidParams) {
        let LiquidParams { size, time, opacity, look, tones, glow } = params;
        // Hours of music would leave no digits for the motion. The shader takes the time in sines by
        // whole hundredths and in folds by whole thousandths, so both begin again without a seam.
        let time = time * DRIFT;
        let (waves, folds) = (time % (std::f64::consts::TAU * 100.0), time % 1000.0);
        let mut values = Vec::with_capacity(UNIFORM_BYTES / 4);
        values.extend([size[0] as f32, size[1] as f32, waves as f32, folds as f32]);
        values.extend([opacity, glow, 0.0, 0.0]);
        values.extend([look.light[0], look.light[1], look.reach, look.scale]);
        values.extend(look.calm);
        values.extend([look.calming, look.glass, look.level, 0.0]);
        values.extend(tones.as_flattened());
        let bytes: Vec<u8> = values.iter().flat_map(|value| value.to_le_bytes()).collect();
        queue.write_buffer(&self.uniform, 0, &bytes);
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.draw(0..3, 0..1);
    }
}

pub(crate) const LIQUID_WGSL: &str = r#"
struct Liquid {
    /// Texels, then the time in sines and in folds.
    frame: vec4<f32>,
    /// Opacity, and how far the light has opened for a beat.
    now: vec4<f32>,
    /// Light x and y, its reach, scale.
    light: vec4<f32>,
    /// Left, top, right, bottom.
    calm: vec4<f32>,
    /// Calming, glass, level.
    look: vec4<f32>,
    /// Oklab, and how much of its fold each takes: two for the deep, three bodies, and the light.
    tones: array<vec4<f32>, 6>,
}

@group(0) @binding(0) var<uniform> u: Liquid;

@vertex
fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    return vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
}

// Bending the plane along sines again and again draws it out like stirred paint. Sines have no
// cells or seams, so the motion stays smooth however far it goes.
fn stir(at: vec2<f32>, t: f32) -> vec2<f32> {
    var q = at;
    q += 0.62 * vec2<f32>(sin(1.15 * q.y + 0.31 * t + 0.4), cos(1.05 * q.x - 0.27 * t + 2.1));
    q += 0.38 * vec2<f32>(sin(1.9 * q.y - 0.23 * t + 1.9), cos(2.1 * q.x + 0.29 * t + 4.4));
    q += 0.1 * vec2<f32>(sin(3.7 * q.y + 0.37 * t + 5.1), cos(3.4 * q.x - 0.33 * t + 0.7));
    return q;
}

/// One set of bodies of liquid. `along` runs across them and one starts at each whole number, takes
/// `room` of the way to the next, and ends softly. `soft` is how much of it the near edge takes, so
/// that some edges are crisp and others out of focus.
/// Returns how much of the body is there, how thick it is, and the light its edge catches.
fn body(along: f32, soft: f32, room: f32) -> vec3<f32> {
    let f = fract(along);
    let rise = smoothstep(0.0, soft, f);
    let there = rise * (1.0 - smoothstep(room - 0.28, room, f));
    let glint = there * exp(-(f - soft * 0.8) * (f - soft * 0.8) / (soft * soft * 0.32 + 0.0006));
    return vec3<f32>(there, 1.0 - min(f / room, 1.0), glint);
}

fn lay(under: vec3<f32>, tone: vec3<f32>, body: vec3<f32>, density: f32, glint: f32) -> vec3<f32> {
    // Light goes through it where it is thin.
    let inside = vec3<f32>(tone.x * (0.856 + 0.24 * body.y), tone.yz);
    let col = mix(under, inside, body.x * density);
    // The lit edge is the body's own colour, lighter.
    return mix(col, vec3<f32>(min(tone.x + 0.16, 0.88), tone.yz * 0.95), body.z * glint);
}

fn liquid(p: vec2<f32>, t: f32, turns: f32) -> vec3<f32> {
    let q = stir(p, t);
    let glass = u.look.y;
    // Focus wanders over the page, slower than the bodies.
    let focus = 0.5 + 0.5 * sin(1.1 * q.x - 0.8 * q.y + 0.11 * t + 0.9);
    let focus2 = 0.5 + 0.5 * sin(0.7 * q.x + 1.3 * q.y - 0.09 * t + 3.0);
    // On a beat the light takes more room and is a little stronger, and settles again.
    let glow = u.now.y;
    let room = 0.06 * glow;
    let edge = glass * (1.0 + 0.5 * glow);
    let lit = vec3<f32>(1.0 + 0.08 * glow, 1.0, 1.0);

    // The deep water, between the two darkest tones.
    var col = mix(u.tones[0].xyz, u.tones[1].xyz, 0.5 + 0.5 * sin(0.8 * q.x + 0.6 * q.y + 0.12 * t));
    let a = 0.33 * q.x + 0.21 * q.y + 0.10 * sin(1.7 * q.y + 0.21 * t) + 0.017 * turns;
    col = lay(col, u.tones[2].xyz, body(a, mix(0.10, 0.5, focus), u.tones[2].w), 0.95, 0.25 * glass);
    let b = -0.24 * q.x + 0.36 * q.y + 0.12 * sin(1.3 * q.x - 0.17 * t + 1.0) - 0.013 * turns + 0.35;
    col = lay(col, u.tones[3].xyz, body(b, mix(0.07, 0.45, focus2), u.tones[3].w), 0.95, 0.3 * glass);
    let c = 0.41 * q.x - 0.17 * q.y + 0.11 * sin(1.9 * q.y + 0.19 * t + 2.4) + 0.021 * turns + 0.6;
    col = lay(col, u.tones[4].xyz * lit, body(c, mix(0.4, 0.07, focus), u.tones[4].w + room), 0.95, 0.35 * edge);
    let d = 0.25 * q.x + 0.36 * q.y - 0.13 * sin(1.5 * q.x + 0.14 * t + 4.0) + 0.015 * turns + 0.12;
    col = lay(col, u.tones[5].xyz * lit, body(d, mix(0.42, 0.05, focus2), u.tones[5].w + room), 0.95, 0.45 * edge);
    // And some of it comes up again over everything, so that the light always stands against the dark.
    let e = 0.3 * q.x - 0.28 * q.y + 0.12 * sin(1.2 * q.x + 0.16 * t + 2.0) - 0.019 * turns + 0.3;
    return lay(col, u.tones[0].xyz, body(e, mix(0.12, 0.45, focus2), u.tones[0].w), 0.9, 0.0);
}

fn encode(linear: vec3<f32>) -> vec3<f32> {
    let c = clamp(linear, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055, 12.92 * c, c <= vec3<f32>(0.0031308));
}

fn from_oklab(c: vec3<f32>) -> vec3<f32> {
    let l = pow(c.x + 0.39633778 * c.y + 0.21580376 * c.z, 3.0);
    let m = pow(c.x - 0.10556135 * c.y - 0.06385417 * c.z, 3.0);
    let s = pow(c.x - 0.08948418 * c.y - 1.2914855 * c.z, 3.0);
    return vec3<f32>(
        4.0767417 * l - 3.3077116 * m + 0.23096994 * s,
        -1.268438 * l + 2.6097574 * m - 0.3413194 * s,
        -0.004196086 * l - 0.7034186 * m + 1.7076147 * s,
    );
}

@fragment
fn fs(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let res = u.frame.xy;
    let uv = position.xy / res;
    let aspect = res.x / res.y;
    // As much of the field shows in a narrow window as in a wide one.
    let fit = 2.0 * u.light.w / sqrt(aspect);
    var col = liquid((uv - 0.5) * vec2<f32>(aspect, 1.0) * fit, u.frame.z, u.frame.w);

    // The page's own light, and the dusk around it.
    let from_light = (uv - u.light.xy) * vec2<f32>(aspect, 1.0);
    let lit = exp(-dot(from_light, from_light) / (u.light.z * u.light.z));
    col.x *= u.look.z * mix(0.72, 1.12, lit);
    col = vec3<f32>(col.x, col.yz * mix(0.9, 1.08, lit));

    // Where words stand: darker and with less between its light and dark.
    let soft = vec2<f32>(0.2, 0.24);
    let within = smoothstep(u.calm.xy - soft, u.calm.xy + soft * 0.5, uv) * (1.0 - smoothstep(u.calm.zw - soft * 0.5, u.calm.zw + soft, uv));
    let calm = within.x * within.y * u.look.x;
    col.x = mix(col.x, 0.08 + 0.66 * col.x, calm);

    // Never so light that white controls are lost on it, and words even less.
    let most = 0.56 - 0.08 * calm;
    col.x = min(col.x, most) + max(col.x - most, 0.0) * (0.45 - 0.15 * calm);
    return vec4<f32>(encode(from_oklab(col)), u.now.x);
}
"#;
