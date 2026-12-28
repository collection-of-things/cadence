//! The painted interface, kept in one texture while only the field behind it moves.
//!
//! The field ticks 30 times a second, and everything above it would be shaded again each time. So
//! whatever has stood still for a few frames is painted once into a transparent texture, and a
//! tick draws the field, that texture, and then the few things that do change: a playhead, level
//! bars, a lyric. A page that scrolls is drawn under the texture, which then holds the player and
//! the sidebar. Nothing here decides what the interface looks like. When the rules below do not
//! hold, the frame is drawn the ordinary way.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use cadence_glass::Glazing;
use rune::render::{Instance, Kind};
use rune::wgpu;

/// Frames that something must stand still before it is kept.
const STILL_FRAMES: u32 = 4;
const STILL_FRAMES_MOST: u32 = 64;
/// How long a build must last for the next one to wait no longer than usual.
const LASTED_FRAMES: u32 = 120;
/// The texture is painted again this often, should an image have arrived without moving anything.
const REPAINT_FRAMES: u32 = 30;
/// Windows' worth of painting that a texture must save, because showing it costs some too. Most pages
/// paint little but words over the field: at 0.2 of a window it makes no difference, at 0.45 it saves a
/// quarter of the frame.
const WORTH_WINDOWS: f32 = 0.1;
/// The same when a test wants to see whatever could be kept.
const ANY_WINDOWS: f32 = 0.01;
/// From this many windows' worth of things that are drawn live, they are watched every frame, so
/// that a page which has stopped scrolling is kept again soon.
const WATCH_WINDOWS: f32 = 0.2;
/// The share of the window a still thing must cover for what moves beneath it to be drawn under
/// the texture.
const LID_WINDOWS: f32 = 0.01;
/// Something this large lies behind much of the interface. Were its place drawn live from then on,
/// so would be everything on it.
const GROUND_WINDOWS: f32 = 0.4;
const RESTLESS_MOST: usize = 16;
const REACH_RECTS: usize = 8;
/// The side of the squares the texture is shown in, in pixels.
const CELL: f32 = 64.0;

type Rect = [f32; 4];

/// One instance, or a layer with everything in it: what may be kept or drawn live on its own.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Unit {
    start: u32,
    end: u32,
    bounds: Rect,
    hash: u64,
    /// Glass shows what is under it, so it is always drawn live, and so is all that lies on it.
    glass: bool,
}

/// Where a unit is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Under,
    Kept,
    Over,
}

/// How to draw a frame in pieces.
#[derive(Debug, PartialEq)]
pub(crate) struct Pieces {
    /// Instances up to and including the last slot of the compositor's own.
    pub(crate) below: u32,
    /// What to paint into the texture first; empty when it already holds the right picture.
    pub(crate) repaint: Vec<Range<u32>>,
    /// Where the freshly painted texture holds anything, in pixels.
    pub(crate) cells: Vec<Rect>,
    /// What to draw between the slot and the texture.
    pub(crate) under: Vec<Range<u32>>,
    /// What to draw above the texture.
    pub(crate) over: Vec<Range<u32>>,
}

/// What is in the texture, and what is known about the rest.
#[derive(Default)]
pub(crate) struct Keeper {
    kept: Vec<Unit>,
    /// Frames since the texture was built.
    age: u32,
    /// For each thing that is watched, how many frames it has looked the same.
    still: HashMap<u64, u32>,
    wait: u32,
    /// Where something that was kept moved after all, so it is drawn live there from now on.
    restless: Vec<Rect>,
    /// Keep what stands still even where that saves next to nothing.
    pub(crate) eager: bool,
    units: Vec<Unit>,
    places: Vec<Place>,
}

impl Keeper {
    pub(crate) fn forget(&mut self) {
        *self = Self { eager: self.eager, ..Self::default() };
    }

    /// Decide how to draw `instances`, whose last compositor slot is at `slot`, in a window of
    /// `size` pixels. `None` draws everything.
    pub(crate) fn plan(&mut self, instances: &[Instance], slot: usize, size: [f32; 2]) -> Option<Pieces> {
        let below = slot as u32 + 1;
        if !split(instances, below, &mut self.units) {
            self.forget();
            return None;
        }
        self.wait = self.wait.max(STILL_FRAMES);
        if !self.kept.is_empty() {
            self.age += 1;
            if self.age == LASTED_FRAMES {
                self.wait = STILL_FRAMES;
            }
            if !self.find_kept() {
                self.note_gone(size);
            } else if self.settle(false, size) {
                let stopped = self.live_area(size) > WATCH_WINDOWS * size[0] * size[1] && self.watch_live(size);
                if !stopped && !self.age.is_multiple_of(REPAINT_FRAMES) && self.glass_is_clear() {
                    return Some(self.pieces(below, None));
                }
            }
            // What the texture holds has stood still for long enough already.
            self.still.extend(self.kept.iter().map(|unit| (unit.hash, STILL_FRAMES_MOST)));
        }
        (self.choose(size) && self.glass_is_clear()).then(|| self.pieces(below, Some(size)))
    }

    /// Whether every piece of glass, and what lies on it, is drawn after what it shows.
    fn glass_is_clear(&self) -> bool {
        let mut glass = Reach::default();
        self.units.iter().zip(&self.places).all(|(unit, place)| {
            let clear = *place == Place::Over || !unit.glass && !glass.overlaps(unit.bounds);
            if unit.glass {
                glass.add(unit.bounds);
            }
            clear
        })
    }

    fn pieces(&self, below: u32, painted: Option<[f32; 2]>) -> Pieces {
        Pieces {
            below,
            repaint: painted.map_or_else(Vec::new, |_| self.runs(Place::Kept)),
            cells: painted.map_or_else(Vec::new, |size| self.cells(size)),
            under: self.runs(Place::Under),
            over: self.runs(Place::Over),
        }
    }

    /// Choose what to keep from this frame, by how long each thing has looked the same. False when
    /// that would save too little.
    fn choose(&mut self, size: [f32; 2]) -> bool {
        let still = std::mem::take(&mut self.still);
        self.still = self.units.iter().map(|unit| (unit.hash, still.get(&unit.hash).map_or(0, |frames| frames + 1))).collect();
        // What lies over something that moves is either drawn live with it, or kept with the
        // moving thing under it. The first suits a spinner under a label, the second a page that
        // scrolls under the player.
        let window = size[0] * size[1];
        let over = self.arrange(f32::INFINITY, size);
        let under = self.arrange(LID_WINDOWS * window, size);
        if over.max(under) < if self.eager { ANY_WINDOWS } else { WORTH_WINDOWS } * window {
            self.kept.clear();
            return false;
        }
        if over >= under {
            self.arrange(f32::INFINITY, size);
        }
        self.kept.clear();
        self.kept.extend(self.units.iter().zip(&self.places).filter(|(_, place)| **place == Place::Kept).map(|(unit, _)| *unit));
        true
    }

    /// Give everything its place, with still things from `lid` pixels on kept over what moves.
    /// Returns how many pixels of painting the texture saves.
    fn arrange(&mut self, lid: f32, size: [f32; 2]) -> f32 {
        self.places.clear();
        self.places.extend(self.units.iter().map(|unit| {
            let keep = !unit.glass && self.still[&unit.hash] >= self.wait && !self.restless.iter().any(|rect| contains(*rect, unit.bounds));
            if keep { Place::Kept } else { Place::Over }
        }));
        self.leave_out_small(lid);
        self.settle(true, size);
        let window = [0.0, 0.0, size[0], size[1]];
        let kept = self.units.iter().zip(&self.places).filter(|(_, place)| **place == Place::Kept);
        kept.map(|(unit, _)| area(intersection(unit.bounds, window))).sum()
    }

    /// Draw the still things live that lie over a moving one, unless one of them covers `lid`
    /// pixels or more: then what moves there goes under the texture.
    fn leave_out_small(&mut self, lid: f32) {
        let (mut lids, mut covered) = (Reach::default(), Reach::default());
        for (unit, place) in self.units.iter().zip(&mut self.places).rev() {
            if *place == Place::Over && !unit.glass && (lids.overlaps(unit.bounds) || covered.overlaps(unit.bounds)) {
                *place = Place::Under;
                covered.add(unit.bounds);
            } else if *place == Place::Kept && area(unit.bounds) >= lid {
                lids.add(unit.bounds);
            }
        }
        let mut over = Reach::default();
        for (unit, place) in self.units.iter().zip(&mut self.places) {
            if *place == Place::Kept && over.overlaps(unit.bounds) {
                *place = Place::Over;
            }
            if *place == Place::Over {
                over.add(unit.bounds);
            }
        }
    }

    /// Put everything that is drawn live on the side of the texture where it belongs, from the
    /// front to the back. A kept thing that would have to go under something live can only be
    /// left out of the texture, if `leave_out`; false when it may not be.
    fn settle(&mut self, leave_out: bool, size: [f32; 2]) -> bool {
        let (mut kept, mut under) = (Reach::default(), Reach::default());
        for (unit, place) in self.units.iter().zip(&mut self.places).rev() {
            let covered = under.overlaps(unit.bounds);
            if *place == Place::Kept {
                if !covered {
                    kept.add(unit.bounds);
                    continue;
                }
                if !leave_out {
                    let bounds = unit.bounds;
                    self.draw_live_at(bounds, size);
                    return false;
                }
            }
            *place = if covered || kept.overlaps(unit.bounds) { Place::Under } else { Place::Over };
            if *place == Place::Under {
                under.add(unit.bounds);
            }
        }
        true
    }

    /// Find everything the texture holds in this frame, in the same order. The rest is live.
    fn find_kept(&mut self) -> bool {
        let mut next = 0;
        self.places.clear();
        for unit in &self.units {
            let kept = self.kept.get(next).is_some_and(|kept| kept.hash == unit.hash);
            next += usize::from(kept);
            self.places.push(if kept { Place::Kept } else { Place::Over });
        }
        next == self.kept.len()
    }

    fn live_area(&self, size: [f32; 2]) -> f32 {
        let window = [0.0, 0.0, size[0], size[1]];
        self.live().map(|unit| area(intersection(unit.bounds, window))).sum()
    }

    fn live(&self) -> impl Iterator<Item = &Unit> {
        self.units.iter().zip(&self.places).filter(|(_, place)| **place != Place::Kept).map(|(unit, _)| unit)
    }

    /// Count how long the live things have stood still. True once enough of them have for the
    /// texture to take them in.
    fn watch_live(&mut self, size: [f32; 2]) -> bool {
        let still = std::mem::take(&mut self.still);
        let count = |unit: &Unit| (unit.hash, still.get(&unit.hash).map_or(0, |frames| frames + 1));
        let watched: HashMap<u64, u32> = self.live().map(count).collect();
        self.still = watched;
        // Only those that come to rest in this frame: some can never be taken in.
        let rested = self.live().filter(|unit| self.still[&unit.hash] == self.wait);
        rested.map(|unit| area(unit.bounds)).sum::<f32>() >= WATCH_WINDOWS * size[0] * size[1]
    }

    /// Remember where the kept things that changed were, so that they are drawn live there. When
    /// much changed, by a scroll or on another page, only what is left is worth keeping.
    fn note_gone(&mut self, size: [f32; 2]) {
        let now: HashSet<u64> = self.units.iter().map(|unit| unit.hash).collect();
        let gone = self.kept.iter().filter(|unit| !now.contains(&unit.hash));
        if gone.clone().count() * 4 > self.kept.len() {
            self.wait = if self.age < LASTED_FRAMES { (self.wait * 2).min(STILL_FRAMES_MOST) } else { STILL_FRAMES };
            self.age = 0;
            self.restless.clear();
            self.still.clear();
        } else {
            let gone: Vec<Rect> = gone.map(|unit| unit.bounds).collect();
            gone.into_iter().for_each(|bounds| self.draw_live_at(bounds, size));
        }
    }

    fn draw_live_at(&mut self, bounds: Rect, size: [f32; 2]) {
        if area(bounds) >= GROUND_WINDOWS * size[0] * size[1] {
            return;
        }
        let [x0, y0, x1, y1] = bounds;
        self.restless.push([x0 - 8.0, y0 - 8.0, x1 + 8.0, y1 + 8.0]);
        let extra = self.restless.len().saturating_sub(RESTLESS_MOST);
        self.restless.drain(..extra);
    }

    fn runs(&self, of: Place) -> Vec<Range<u32>> {
        let mut runs: Vec<Range<u32>> = Vec::new();
        for (unit, _) in self.units.iter().zip(&self.places).filter(|(_, place)| **place == of) {
            match runs.last_mut() {
                Some(last) if last.end == unit.start => last.end = unit.end,
                _ => runs.push(unit.start..unit.end),
            }
        }
        runs
    }

    /// Where the texture will hold anything, as rows of square cells joined sideways.
    fn cells(&self, size: [f32; 2]) -> Vec<Rect> {
        let [columns, rows] = size.map(|side| (side / CELL).ceil() as usize);
        let mut filled = vec![false; columns * rows];
        for unit in &self.kept {
            let [x0, y0, x1, y1] = unit.bounds;
            if area(unit.bounds) == 0.0 {
                continue;
            }
            let cell = |at: f32, most: usize| ((at / CELL).floor().max(0.0) as usize).min(most);
            for row in cell(y0, rows)..cell(y1, rows - 1) + 1 {
                filled[row * columns..][cell(x0, columns)..(cell(x1, columns - 1) + 1).max(cell(x0, columns))].fill(true);
            }
        }
        let mut cells = Vec::new();
        for (row, filled) in filled.chunks_exact(columns).enumerate() {
            let mut column = 0;
            for run in filled.chunk_by(|a, b| a == b) {
                if run[0] {
                    let [x, y] = [column, row].map(|at| at as f32 * CELL);
                    cells.push([x, y, (x + run.len() as f32 * CELL).min(size[0]), (y + CELL).min(size[1])]);
                }
                column += run.len();
            }
        }
        cells
    }
}

/// Cut everything from `below` on into units. False when it holds something that reads what is
/// under it, or when `below` is inside a layer.
fn split(instances: &[Instance], below: u32, units: &mut Vec<Unit>) -> bool {
    units.clear();
    let depth = instances[..below as usize].iter().fold(0_i32, |depth, instance| match instance.kind() {
        Some(Kind::Layer) => depth + 1,
        Some(Kind::LayerEnd) => depth - 1,
        _ => depth,
    });
    if depth != 0 {
        return false;
    }
    let mut depth = 0;
    let mut clip = [0.0; 4];
    for (index, instance) in instances.iter().enumerate().skip(below as usize) {
        let kind = instance.kind();
        let glass = Glazing::is_glass(instance);
        if matches!(kind, None | Some(Kind::Effect | Kind::BackdropBlur)) && !glass {
            return false;
        }
        let hash = hash(instance);
        // A layer's own reach is its rectangle and what its filters add around it.
        let bounds = match kind {
            Some(Kind::Layer) => {
                let [x, y, w, h] = instance.rect;
                [x - 32.0, y - 32.0, x + w + 32.0, y + h + 32.0]
            }
            Some(Kind::LayerEnd) => [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
            _ => instance.layer_bounds(),
        };
        match units.last_mut() {
            Some(open) if depth > 0 => {
                open.end = index as u32 + 1;
                open.hash = (open.hash.rotate_left(7) ^ hash).wrapping_mul(HASH);
                open.bounds = union(open.bounds, bounds);
            }
            _ => {
                units.push(Unit { start: index as u32, end: index as u32 + 1, bounds, hash, glass });
                clip = instance.clip;
            }
        }
        depth += match kind {
            Some(Kind::Layer) => 1,
            Some(Kind::LayerEnd) => -1,
            _ => 0,
        };
        // What is in a layer is clipped with it, once it is complete.
        if depth == 0
            && kind == Some(Kind::LayerEnd)
            && let Some(layer) = units.last_mut()
        {
            layer.bounds = intersection(layer.bounds, clip);
        }
    }
    depth == 0
}

const HASH: u64 = 0x9E37_79B9_7F4A_7C15;

fn hash(instance: &Instance) -> u64 {
    let words = [
        instance.rect,
        instance.radii,
        instance.fill,
        instance.border,
        instance.params,
        instance.uv,
        instance.clip,
        instance.fade.map(f32::from_bits),
    ];
    words.iter().fold(HASH, |hash, [a, b, c, d]| {
        let low = u64::from(a.to_bits()) << 32 | u64::from(b.to_bits());
        let high = u64::from(c.to_bits()) << 32 | u64::from(d.to_bits());
        let hash = (hash.rotate_left(23) ^ low).wrapping_mul(HASH);
        (hash.rotate_left(23) ^ high).wrapping_mul(HASH)
    })
}

/// Where a set of things is. A few rectangles, which may claim too much but never too little,
/// answer most questions; the things themselves answer the rest.
#[derive(Default)]
struct Reach {
    all: Vec<Rect>,
    rough: [Rect; REACH_RECTS],
    count: usize,
}

impl Reach {
    fn add(&mut self, rect: Rect) {
        if area(rect) == 0.0 {
            return;
        }
        self.all.push(rect);
        let growth = |held: Rect| area(union(held, rect)) - area(held) - area(rect);
        let best = (0..self.count).min_by(|a, b| growth(self.rough[*a]).total_cmp(&growth(self.rough[*b])));
        match best {
            Some(best) if self.count == REACH_RECTS || growth(self.rough[best]) <= area(self.rough[best]) * 0.25 => {
                self.rough[best] = union(self.rough[best], rect);
            }
            _ => {
                self.rough[self.count] = rect;
                self.count += 1;
            }
        }
    }

    fn overlaps(&self, rect: Rect) -> bool {
        self.rough[..self.count].iter().any(|held| overlaps(*held, rect)) && self.all.iter().any(|held| overlaps(*held, rect))
    }
}

fn union(a: Rect, b: Rect) -> Rect {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

fn intersection(a: Rect, b: Rect) -> Rect {
    [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]
}

fn area([x0, y0, x1, y1]: Rect) -> f32 {
    (x1 - x0).max(0.0) * (y1 - y0).max(0.0)
}

fn overlaps(a: Rect, b: Rect) -> bool {
    area(intersection(a, b)) > 0.0
}

fn contains(outer: Rect, inner: Rect) -> bool {
    outer[0] <= inner[0] && outer[1] <= inner[1] && outer[2] >= inner[2] && outer[3] >= inner[3]
}

/// The texture and the one quad that shows it.
pub(crate) struct KeptTexture {
    size: (u32, u32),
    format: wgpu::TextureFormat,
    view: wgpu::TextureView,
    group: wgpu::BindGroup,
    pipeline: wgpu::RenderPipeline,
    cells: wgpu::Buffer,
    cell_count: u32,
}

impl KeptTexture {
    pub(crate) fn new(device: &wgpu::Device, size: (u32, u32), format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cadence kept interface"),
            source: wgpu::ShaderSource::Wgsl(KEPT_WGSL.into()),
        });
        let cells = [Some(wgpu::VertexBufferLayout {
            array_stride: size_of::<Rect>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x4],
        })];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cadence kept interface"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &cells,
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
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
        });
        let view = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("cadence kept interface"),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cadence kept interface"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }],
        });
        let most = u64::from(size.0.div_ceil(CELL as u32) * size.1.div_ceil(CELL as u32));
        let cells = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cadence kept cells"),
            size: most * size_of::<Rect>() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { size, format, view, group, pipeline, cells, cell_count: 0 }
    }

    /// Whether `format` can carry the transparency this needs.
    pub(crate) fn supports(format: wgpu::TextureFormat) -> bool {
        use wgpu::TextureFormat as F;
        matches!(format, F::Bgra8Unorm | F::Rgba8Unorm | F::Bgra8UnormSrgb | F::Rgba8UnormSrgb)
    }

    pub(crate) fn fits(&self, size: (u32, u32), format: wgpu::TextureFormat) -> bool {
        self.size == size && self.format == format
    }

    pub(crate) fn bytes(&self) -> u64 {
        u64::from(self.size.0) * u64::from(self.size.1) * 4
    }

    pub(crate) fn paint(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        cells: &[Rect],
        draw: impl FnOnce(&mut wgpu::RenderPass<'_>),
    ) {
        // In the target's own coordinates, so the vertex shader only passes them on.
        let [w, h] = [self.size.0 as f32, self.size.1 as f32];
        let corners =
            cells.iter().flat_map(|[x0, y0, x1, y1]| [x0 / w * 2.0 - 1.0, 1.0 - y0 / h * 2.0, x1 / w * 2.0 - 1.0, 1.0 - y1 / h * 2.0]);
        queue.write_buffer(&self.cells, 0, &corners.flat_map(f32::to_le_bytes).collect::<Vec<u8>>());
        self.cell_count = cells.len() as u32;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cadence kept interface"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        draw(&mut pass);
    }

    pub(crate) fn show(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_scissor_rect(0, 0, self.size.0, self.size.1);
        pass.set_viewport(0.0, 0.0, self.size.0 as f32, self.size.1 as f32, 0.0, 1.0);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.set_vertex_buffer(0, self.cells.slice(..));
        pass.draw(0..4, 0..self.cell_count);
    }
}

const KEPT_WGSL: &str = r#"
@group(0) @binding(0) var kept: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) index: u32, @location(0) cell: vec4<f32>) -> @builtin(position) vec4<f32> {
    return vec4<f32>(select(cell.x, cell.z, (index & 1u) == 1u), select(cell.y, cell.w, index > 1u), 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(kept, vec2<i32>(at.xy), 0);
}
"#;

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;

    const SIZE: [f32; 2] = [1000.0, 1000.0];

    fn instance(kind: Kind, [x0, y0, x1, y1]: Rect, shade: f32) -> Instance {
        Instance {
            rect: [x0, y0, x1 - x0, y1 - y0],
            radii: [0.0; 4],
            fill: [shade, shade, shade, 1.0],
            border: [0.0; 4],
            params: [0.0, kind.as_f32(), 0.0, 1.0],
            uv: [0.0; 4],
            clip: [-1e6, -1e6, 1e6, 1e6],
            fade: [0; 4],
        }
    }

    fn rect(bounds: Rect, shade: f32) -> Instance {
        instance(Kind::Rect, bounds, shade)
    }

    /// The field's slot, a page, something that moves, a lid over its left half, and a far corner.
    fn frame(moving: f32) -> Vec<Instance> {
        vec![
            instance(Kind::Effect, [0.0, 0.0, 1000.0, 1000.0], 0.0),
            rect([0.0, 0.0, 1000.0, 900.0], 0.1),
            rect([100.0, 100.0, 200.0, 200.0], moving),
            rect([50.0, 50.0, 150.0, 300.0], 0.3),
            rect([800.0, 800.0, 900.0, 900.0], 0.4),
        ]
    }

    #[test]
    fn still_things_are_kept_and_what_covers_a_moving_one_is_drawn_after_it() {
        let mut keeper = Keeper::default();
        let plans: Vec<_> = (0..8).map(|i| keeper.plan(&frame(i as f32), 0, SIZE)).collect();
        assert!(plans[..STILL_FRAMES as usize].iter().all(Option::is_none), "nothing is known to be still yet");
        let built = plans[STILL_FRAMES as usize].as_ref().expect("kept by now");
        assert_eq!((built.below, &built.repaint, &built.over), (1, &vec![1..2, 4..5], &vec![2..4]));
        let after = plans[7].as_ref().expect("still kept");
        assert_eq!((&after.repaint, &after.over), (&vec![], &vec![2..4]), "the texture is painted once");
    }

    #[test]
    fn a_kept_thing_that_moves_is_drawn_live_from_then_on() {
        let mut keeper = Keeper::default();
        let with_label = |label: f32| {
            let mut frame = frame(0.2);
            frame.extend((0..4).map(|i| rect([i as f32 * 10.0, 950.0, i as f32 * 10.0 + 9.0, 960.0], 0.5)));
            frame.push(rect([500.0, 950.0, 520.0, 970.0], label));
            frame
        };
        (0..10).for_each(|_| drop(keeper.plan(&with_label(1.0), 0, SIZE)));
        let changed = keeper.plan(&with_label(2.0), 0, SIZE).expect("one label is no reason to start over");
        assert_eq!((changed.over, changed.repaint), (vec![9..10], vec![1..9]));
        for i in 0..REPAINT_FRAMES * 8 {
            let plan = keeper.plan(&with_label(2.0 + (i / 25) as f32), 0, SIZE).expect("kept");
            assert_eq!(plan.over, vec![9..10], "frame {i}");
        }
    }

    #[test]
    fn a_page_scrolls_under_what_stands_still() {
        let page = |scrolled: f32| {
            vec![
                frame(0.0)[0],
                rect([0.0, 0.0, 300.0, 1000.0], 0.1),
                rect([310.0, 100.0 - scrolled, 1000.0, 400.0 - scrolled], 0.2),
                rect([310.0, 500.0 - scrolled, 1000.0, 1000.0 - scrolled], 0.3),
                rect([300.0, 700.0, 1000.0, 1000.0], 0.4),
                rect([300.0, 700.0, 1000.0, 1000.0], 0.5),
                rect([400.0, 800.0, 410.0, 810.0], scrolled),
            ]
        };
        let mut keeper = Keeper::default();
        let settled = (0..9).filter_map(|_| keeper.plan(&page(0.0), 0, SIZE)).last().expect("kept");
        assert!(settled.under.is_empty() && settled.over.is_empty());
        let mut painted = 0;
        for i in 1..40 {
            let plan = keeper.plan(&page(i as f32), 0, SIZE).expect("the sidebar and the player are still there");
            assert_eq!((plan.under, plan.over), (vec![3..4], vec![2..3, 6..7]), "frame {i}");
            painted += usize::from(!plan.repaint.is_empty());
        }
        assert_eq!(painted, 2, "at the start, and once in a while");
        let stopped = (0..40).position(|_| keeper.plan(&page(39.0), 0, SIZE).is_some_and(|plan| plan.under.is_empty()));
        assert!(stopped.is_some_and(|frames| frames < 12), "{stopped:?}");
    }

    #[test]
    fn another_page_starts_over() {
        let mut keeper = Keeper::default();
        (0..10).for_each(|_| drop(keeper.plan(&frame(0.2), 0, SIZE)));
        let other = vec![frame(0.2)[0], rect([0.0, 0.0, 1000.0, 900.0], 0.7), rect([1.0, 1.0, 9.0, 9.0], 0.8)];
        assert_eq!(keeper.plan(&other, 0, SIZE), None);
        assert!((0..20).any(|_| keeper.plan(&other, 0, SIZE).is_some()), "and is kept in its turn");
    }

    #[test]
    fn layers_stay_whole_and_backdrops_are_never_kept() {
        let layer = |shade| {
            vec![
                frame(0.0)[0],
                instance(Kind::Layer, [0.0, 0.0, 900.0, 900.0], 0.0),
                rect([0.0, 0.0, 900.0, 900.0], 0.1),
                rect([10.0, 10.0, 20.0, 20.0], shade),
                instance(Kind::LayerEnd, [0.0; 4], 0.0),
                rect([0.0, 0.0, 1000.0, 1000.0], 0.2),
            ]
        };
        let mut units = Vec::new();
        assert!(split(&layer(0.5), 1, &mut units));
        assert_eq!(units.iter().map(|unit| unit.start..unit.end).collect::<Vec<_>>(), [1..5, 5..6]);
        let before = units[0].hash;
        assert!(split(&layer(0.6), 1, &mut units));
        assert_ne!(before, units[0].hash, "a change inside a layer is the layer's");
        assert!(!split(&layer(0.5), 2, &mut units), "the slot is inside a layer");
        let mut glass = layer(0.5);
        glass.push(instance(Kind::BackdropBlur, [0.0, 0.0, 10.0, 10.0], 0.0));
        assert!(!split(&glass, 1, &mut units), "glass needs what is under it");
    }

    #[test]
    fn the_texture_is_shown_only_where_it_holds_something() {
        let mut keeper = Keeper::default();
        let page = vec![frame(0.0)[0], rect([0.0, 0.0, 1000.0, 630.0], 0.1), rect([0.0, 900.0, 100.0, 950.0], 0.2)];
        let plan = (0..9).find_map(|_| keeper.plan(&page, 0, SIZE)).expect("kept");
        let shown: f32 = plan.cells.iter().map(|cell| area(*cell)).sum();
        assert!((640_000.0..680_000.0).contains(&shown), "{shown}: {:?}", plan.cells);
        assert!(plan.cells.iter().all(|[_, _, x1, y1]| *x1 <= SIZE[0] && *y1 <= SIZE[1]));
    }
}
