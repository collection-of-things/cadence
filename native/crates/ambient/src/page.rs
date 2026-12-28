//! The light behind the ordinary pages: one large piece of silk in the colours of a cover, lit from what the
//! page is about. It fills the head of the page and goes down to a faint, dark shade of itself where
//! the rows begin. It keeps the cover's own softness, so that the cover stays the brightest and strongest thing on its page.
//!
//! It is drawn in place of the calm field once a page has said where its light stands. It stays
//! where it is while a page scrolls over it.

use std::cell::Cell;

use cadence_ui::Light;
use cadence_ui::color::oklab;
use rune::wgpu;

use crate::gpu::FIELD_FORMAT;

/// How a page wants its light. Lengths are shares of the window's height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageLook {
    /// Where it comes from, from the window's upper left.
    pub at: [f32; 2],
    /// How far it goes across and down at its own strength. Beyond that the cloth is lit as far away.
    pub reach: [f32; 2],
    /// The folds hang from the side the light is on, and from this place.
    pub from_left: bool,
    pub hang: [f32; 2],
    /// How much they show, 0 to 1. Without them the cloth is one soft glow.
    pub folds: f32,
    /// The size of the folds, each about half of it wide.
    pub unit: f32,
    /// How far the first edge is from the light, and from one edge to the next, in units.
    pub first: f32,
    pub step: f32,
    /// How bright it is, 1 as beside a sleeve.
    pub level: f32,
    /// Where the head of the page begins to end and where it has ended. It goes away with the page.
    pub head_ends: [f32; 2],
    /// How bright the cloth is out of the light's reach, in the head and under the rows. 1 is as far from a sleeve.
    pub far: f32,
    pub under: f32,
    /// How much brighter it may be at its middle than words can stand on, 0 to 1, and how far that goes.
    /// Nothing but large words and covers may stand in it.
    pub head: f32,
    pub spot: f32,
    /// How far a page scrolls, in points, until its brighter middle has gone and words may pass there.
    pub sinks: f32,
}

impl PageLook {
    /// Behind a sleeve at the left of a page, `side` large with its middle at `at`. The rows begin at `rows`.
    pub fn sleeve([x, y]: [f32; 2], side: f32, rows: f32) -> Self {
        let at = [x - side * 0.04, y - side * 0.20];
        Self {
            at,
            hang: at,
            folds: 1.0,
            reach: [side * 2.5, side * 1.27],
            from_left: true,
            unit: side * 1.25,
            first: 1.84,
            step: 0.42,
            level: 1.0,
            head_ends: [rows - side * 0.75, rows + side * 0.04],
            far: 1.0,
            under: 0.38,
            head: 1.0,
            spot: side * 1.1,
            sinks: 140.0,
        }
    }

    /// From a side of the window, for a page without a sleeve. `size` is how far it goes down.
    pub fn side(at: [f32; 2], size: f32, level: f32) -> Self {
        Self {
            at,
            hang: at,
            folds: 1.0,
            reach: [size * 1.35, size],
            from_left: false,
            unit: size * 0.66,
            first: 1.9,
            step: 0.38,
            level,
            head_ends: [0.0, 0.9],
            far: 0.7,
            under: 0.58,
            head: 0.13,
            spot: size * 0.45,
            sinks: 140.0,
        }
    }

    /// The light moves over. So does the cloth on the same side; from the other one its folds smooth out
    /// and new ones come up there, while the page stays lit.
    fn between(self, to: Self, t: f32) -> Self {
        let on = |from: f32, to: f32| from + (to - from) * t;
        let both = |from: [f32; 2], to: [f32; 2]| [on(from[0], to[0]), on(from[1], to[1])];
        let cloth = if self.from_left == to.from_left {
            Self {
                hang: both(self.hang, to.hang),
                folds: on(self.folds, to.folds),
                unit: on(self.unit, to.unit),
                first: on(self.first, to.first),
                step: on(self.step, to.step),
                ..to
            }
        } else if t < 0.5 {
            Self { folds: self.folds * (1.0 - 2.0 * t), ..self }
        } else {
            Self { folds: to.folds * (2.0 * t - 1.0), ..to }
        };
        Self {
            at: both(self.at, to.at),
            reach: both(self.reach, to.reach),
            level: on(self.level, to.level),
            head_ends: both(self.head_ends, to.head_ends),
            far: on(self.far, to.far),
            under: on(self.under, to.under),
            head: on(self.head, to.head),
            spot: on(self.spot, to.spot),
            sinks: on(self.sinks, to.sinks),
            ..cloth
        }
    }
}

/// How long the light takes from one page's place to the next one's, and one cover's colours to pour
/// into another's.
const GLIDE_S: f32 = 1.1;
const POUR_S: f32 = 1.4;
/// How far behind the scroll it is.
const FOLLOW_S: f32 = 0.09;

/// Where the light is on its way, on the clock of the frames.
pub(crate) struct PageLight {
    /// What the open page asked for last.
    pub(crate) wanted: Cell<Option<PageLook>>,
    look: Option<Way<PageLook>>,
    light: Option<Way<Lit>>,
    /// The window's size in points.
    window: [f32; 2],
    /// How far the page has gone over it, in points and no more than the window's height. It follows the scroll
    /// a moment behind, so that a jump, or another page that starts at its top, is a change and not a cut.
    gone: f32,
    follows: bool,
    drawn: Option<(PageLook, Lit)>,
}

#[derive(Clone, Copy)]
struct Way<T> {
    from: T,
    to: T,
    /// 0 to 1.
    gone: f32,
}

impl<T: Copy + PartialEq> Way<T> {
    fn at(&self, between: impl Fn(T, T, f32) -> T) -> T {
        // Move on the first frame, then spend the long part of the glide settling.
        if self.gone >= 1.0 { self.to } else { between(self.from, self.to, 1.0 - (1.0 - self.gone).powi(3)) }
    }
}

/// Go on towards `to`, from wherever the way is now.
fn go<T: Copy + PartialEq>(way: &mut Option<Way<T>>, to: T, dt: f32, duration: f32, between: impl Fn(T, T, f32) -> T) {
    match way {
        Some(way) if duration > 0.0 => {
            let mut elapsed = dt;
            if way.to != to {
                // The previous frame may have been before the click, even before a long idle.
                elapsed = dt.clamp(1.0 / 120.0, 1.0 / 60.0);
                *way = Way { from: way.at(between), to, gone: 0.0 };
            }
            way.gone = (way.gone + elapsed / duration).min(1.0);
        }
        _ => *way = Some(Way { from: to, to, gone: 1.0 }),
    }
}

/// A light in Oklab, and how far each of its colours is lit.
type Lit = [[f32; 4]; 3];

/// On its way from one colour to one across from it a light has little colour, and that would be grey.
/// So it goes out there and comes back. Silver has no colour to lose and stays lit.
fn mixed(from: Lit, to: Lit, t: f32) -> Lit {
    std::array::from_fn(|i| {
        let chroma = |of: [f32; 4]| of[1].hypot(of[2]);
        let mut on: [f32; 4] = std::array::from_fn(|k| from[i][k] + (to[i][k] - from[i][k]) * t);
        let expected = chroma(from[i]) + (chroma(to[i]) - chroma(from[i])) * t;
        let left = ((chroma(on) + 0.02) / (expected + 0.02)).min(1.0);
        on[3] *= left * left * (3.0 - 2.0 * left);
        on
    })
}

impl PageLight {
    pub(crate) fn new() -> Self {
        Self { wanted: Cell::new(None), look: None, light: None, window: [0.0; 2], gone: 0.0, follows: false, drawn: None }
    }

    /// In a window of another size its place is another one, but it has not moved.
    pub(crate) fn fit(&mut self, window: [f32; 2]) {
        if self.window != window {
            self.window = window;
            self.look = None;
        }
    }

    /// With `glides` off the light is where it should be at once. Its colours still pour.
    pub(crate) fn step(&mut self, light: Light, scrolled: f32, glides: bool, dt: f32) {
        let Some(wanted) = self.wanted.get() else { return };
        go(&mut self.look, wanted, dt, if glides { GLIDE_S } else { 0.0 }, PageLook::between);
        let light = light.map(|color| {
            let [l, a, b] = oklab(color);
            [l, a, b, 1.0]
        });
        go(&mut self.light, light, dt, POUR_S, mixed);
        let gone = scrolled.clamp(0.0, self.window[1]);
        let left = (gone - self.gone) * (-dt / FOLLOW_S).exp();
        self.gone = if left.abs() < 0.5 { gone } else { gone - left };
        self.follows = self.gone != gone;
    }

    /// Whether the next frame differs from this one though no music moves it.
    pub(crate) fn flowing(&self) -> bool {
        self.follows || self.look.is_some_and(|way| way.gone < 1.0) || self.light.is_some_and(|way| way.gone < 1.0)
    }

    fn now(&self) -> Option<(PageLook, Lit)> {
        let look = self.look?.at(PageLook::between);
        // The end of the head goes up with the page, so the rows bring their own dark along.
        let head_ends = look.head_ends.map(|at| at - self.gone / self.window[1].max(1.0));
        let sunk = (self.gone / look.sinks.max(1.0)).min(1.0);
        let head = look.head * (1.0 - sunk * sunk * (3.0 - 2.0 * sunk));
        Some((PageLook { head, head_ends, ..look }, self.light?.at(mixed)))
    }

    /// Whether it no longer looks as it was drawn last, its own drift aside.
    pub(crate) fn changed(&self) -> bool {
        self.now() != self.drawn
    }

    /// What to draw. `None` until a page has said where its light stands.
    pub(crate) fn params(&self, size: [u32; 2], time: f64) -> Option<PageParams> {
        self.now().map(|(look, light)| PageParams { size, time, look, light })
    }

    pub(crate) fn drawn(&mut self) {
        self.drawn = self.now();
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PageParams {
    /// Texels of the target.
    pub(crate) size: [u32; 2],
    pub(crate) time: f64,
    pub(crate) look: PageLook,
    pub(crate) light: Lit,
}

pub(crate) struct PagePass {
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
}

const UNIFORM_BYTES: usize = (24 + 3 * 4) * 4;
/// How far it drifts in a second of the liquid's time.
const DRIFT: f64 = 0.9;
/// The most light that words stand on, as a share of white's. The quietest ones, two thirds white, have
/// 4.5:1 there under a hovered row as well.
const MOST: f32 = 0.05;
/// The most there is anywhere, behind a sleeve. White still has 4.5:1 on what is left of it beside that,
/// where the line under a record's name is.
const HEAD: f32 = 0.34;

impl PagePass {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cadence page light"),
            source: wgpu::ShaderSource::Wgsl(include_str!("page.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadence page light"),
            layout: None,
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: FIELD_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cadence page light uniforms"),
            size: UNIFORM_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadence page light uniforms"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
        });
        Self { pipeline, uniform, group }
    }

    pub(crate) fn write(&self, queue: &wgpu::Queue, params: PageParams) {
        let PageParams { size, time, look, light } = params;
        // The shader takes the time in sines by whole hundredths, so it begins again without a seam.
        let time = (time * DRIFT) % (std::f64::consts::TAU * 100.0);
        let side = if look.from_left { -1.0 } else { 1.0 };
        let mut values = Vec::with_capacity(UNIFORM_BYTES / 4);
        values.extend([size[0] as f32, size[1] as f32, time as f32, MOST]);
        values.extend([look.at[0], look.at[1], look.reach[0], look.reach[1]]);
        values.extend([side, look.unit, look.first, look.step]);
        values.extend([look.hang[0], look.hang[1], look.folds, 0.0]);
        values.extend([look.head_ends[0], look.head_ends[1], look.far, look.under]);
        values.extend([look.level, look.spot, look.head, HEAD]);
        values.extend(light.iter().flatten());
        let bytes: Vec<u8> = values.iter().flat_map(|value| value.to_le_bytes()).collect();
        queue.write_buffer(&self.uniform, 0, &bytes);
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.draw(0..3, 0..1);
    }
}
