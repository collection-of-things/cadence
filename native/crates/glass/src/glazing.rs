//! All the glass of a window: which pieces there are, when to look behind them again, and where
//! each one is while it flows.

use std::collections::HashMap;

use rune::render::{EffectSite, Instance, Kind};
use rune::wgpu;

use crate::motion::{Shape, origin};
use crate::{Engine, GLASS_MARK, Glass, MOST, Pane, Site};

/// The picture behind is looked at again this often even when nothing painted there has changed,
/// should an image have arrived. In frames.
const LOOK_AGAIN: u32 = 30;
/// How many steps of the moving field one look is good for. What shows of it is soft and slow.
const TICKS_A_LOOK: u32 = 2;
const PRESS_IN: f32 = 14.0;
const PRESS_OUT: f32 = 5.0;

/// What the window is doing in this frame.
pub struct Moment<'a> {
    pub size: [u32; 2],
    pub dt: f32,
    /// The colour field moved.
    pub ticked: bool,
    /// The pointer in pixels, and whether it presses.
    pub pointer: Option<[f32; 2]>,
    pub pressing: bool,
    /// Reduce Transparency.
    pub solid: bool,
    /// Reduce Motion.
    pub still: bool,
    /// Where the element of a key is, in pixels.
    pub place: &'a dyn Fn(&str) -> Option<[f32; 4]>,
}

/// One piece in this frame.
struct Piece {
    at: u32,
    /// What it shows is painted before this instance: itself, or the group it fades in with.
    below: u32,
    id: u32,
    pane: Pane,
    scale: f32,
    layer: usize,
    slot: usize,
}

struct Known {
    shape: Shape,
    form: u32,
    layer: usize,
    seen: bool,
    /// It has lain in the window itself, so it has a picture to keep while it fades.
    looked: bool,
}

/// Pieces that look at the same picture: nothing is painted on one that another one lies over.
struct Layer {
    /// The picture is what is painted before this instance.
    below: u32,
    hash: u64,
    frames: u32,
    ticks: u32,
    stale: bool,
}

#[derive(Default)]
pub struct Glazing {
    engine: Option<Engine>,
    pieces: Vec<Piece>,
    known: HashMap<u32, Known>,
    layers: Vec<Layer>,
    /// The layers still in use by glass that fades inside something else.
    held: usize,
    press: f32,
    pressed: (u32, [f32; 2]),
    solid: f32,
    window: [u32; 2],
    animating: bool,
    looks: u64,
}

impl Glazing {
    /// Whether `instance` is glass.
    pub fn is_glass(instance: &Instance) -> bool {
        instance.kind() == Some(Kind::Effect) && instance.effect_mark() == Some(GLASS_MARK)
    }

    /// Find the glass among `instances`, and move it on by a frame.
    pub fn read(&mut self, instances: &[Instance], moment: &Moment<'_>) {
        self.pieces.clear();
        self.animating = false;
        self.solid = if moment.solid { 1.0 } else { 0.0 };
        if self.window != moment.size {
            self.window = moment.size;
            self.layers.iter_mut().for_each(|layer| layer.stale = true);
        }
        let (mut depth, mut group) = (0, 0);
        let mut inside = Vec::new();
        for (at, instance) in instances.iter().enumerate() {
            match instance.kind() {
                Some(Kind::Layer) => {
                    if depth == 0 {
                        group = at as u32;
                    }
                    depth += 1;
                }
                Some(Kind::LayerEnd) => depth -= 1,
                Some(Kind::Effect) if instance.effect_mark() == Some(GLASS_MARK) => {
                    let (mut piece, looked) = self.piece(at as u32, depth == 0, instance, moment);
                    if depth > 0 && looked {
                        inside.push(piece);
                    } else {
                        if depth > 0 {
                            piece.below = group;
                        }
                        self.pieces.push(piece);
                    }
                }
                _ => {}
            }
        }
        self.known.retain(|_, known| std::mem::take(&mut known.seen));
        self.light(moment);
        // Glass that fades within something else has no window behind it. It keeps the last
        // picture it had, so no other glass may look through the same copy meanwhile. Glass that
        // arrives that way has none yet, and shows what its group will lie on.
        self.held = inside.iter().map(|piece| piece.layer + 1).max().unwrap_or(0).min(self.layers.len());
        let mut slots = vec![0; self.held];
        for piece in &mut inside {
            if piece.layer < self.held {
                piece.slot = slots[piece.layer];
                slots[piece.layer] += 1;
            } else {
                piece.slot = MOST;
            }
        }
        self.layer(instances, moment);
        self.pieces.extend(inside);
        if self.layers.len() > self.held.max(1) && self.pieces.is_empty() {
            self.layers.truncate(1);
            if let Some(engine) = self.engine.as_mut() {
                engine.keep_layers(1);
            }
        }
    }

    fn piece(&mut self, at: u32, bare: bool, instance: &Instance, moment: &Moment<'_>) -> (Piece, bool) {
        let [thickness, id, form, _] = instance.uv;
        let (id, form) = (id as u32, form as u32);
        let scale = instance.params[3].max(0.1);
        let radius = instance.radii.iter().fold(0.0_f32, |most, radius| most.max(radius.abs()));
        let known = self.known.entry(id).or_insert_with(|| {
            // Something new grows out of what opened it.
            let from = (!moment.still).then(|| origin(id)).flatten().and_then(|key| (moment.place)(&key));
            let mut shape = Shape::at(instance.rect, radius);
            if let Some(from) = from {
                shape = Shape::at(from, from[2].min(from[3]) / 2.0);
                shape.go(instance.rect, radius);
            }
            Known { shape, form, layer: 0, seen: true, looked: false }
        });
        known.seen = true;
        known.looked |= bare;
        if known.form != form && !moment.still {
            known.form = form;
            known.shape.go(instance.rect, radius);
        } else if known.shape.settled() || moment.still {
            known.form = form;
            known.shape.jump(instance.rect, radius);
        } else {
            known.shape.go(instance.rect, radius);
        }
        known.shape.step(moment.dt.min(1.0 / 20.0), scale);
        self.animating |= !known.shape.settled();
        let settled = known.shape.settled();
        let pane = Pane {
            glass: Glass { thickness },
            rect: known.shape.rect(),
            radii: if settled { instance.radii } else { [-known.shape.radius(); 4] },
            clip: instance.clip,
            fade: instance.fade,
            fade_stops: [0.0; 2],
            opacity: instance.fill[3],
            press: ([0.0; 2], 0.0),
        };
        (Piece { at, below: at, id, pane, scale, layer: known.layer, slot: 0 }, known.looked)
    }

    /// The light of a press gathers where the finger is, follows it, and fades when it lets go.
    fn light(&mut self, moment: &Moment<'_>) {
        let under = moment.pointer.filter(|_| moment.pressing && !moment.solid).and_then(|at| {
            let on = |piece: &&Piece| {
                let [x, y, w, h] = piece.pane.rect;
                (x..x + w).contains(&at[0]) && (y..y + h).contains(&at[1])
            };
            self.pieces.iter().rfind(on).map(|piece| (piece.id, at))
        });
        if let Some(under) = under {
            self.pressed = under;
        }
        let (to, pace) = if under.is_some() { (1.0, PRESS_IN) } else { (0.0, PRESS_OUT) };
        self.press += (to - self.press) * (1.0 - (-pace * moment.dt.min(1.0 / 20.0)).exp());
        if (self.press - to).abs() < 0.004 {
            self.press = to;
        }
        self.animating |= self.press != to;
        for piece in self.pieces.iter_mut().filter(|piece| piece.id == self.pressed.0) {
            piece.pane.press = (self.pressed.1, self.press);
        }
    }

    /// Put the pieces that lie in the window itself in layers, and find out which of those have
    /// to be looked behind.
    fn layer(&mut self, instances: &[Instance], moment: &Moment<'_>) {
        let mut layer = self.held;
        let mut first = 0;
        while first < self.pieces.len() {
            let below = self.pieces[first].below;
            let mut last = first + 1;
            while last < self.pieces.len() && last - first < MOST {
                // Neighbours may share a picture. It lacks the glow of one in the other.
                let [x, y, w, h] = self.pieces[last].pane.rect;
                let own = [x, y, x + w, y + h];
                let between = &instances[below as usize..self.pieces[last].below as usize];
                if between.iter().any(|instance| overlap(painted(instance), own)) {
                    break;
                }
                last += 1;
            }
            let regions: Vec<[f32; 4]> = self.pieces[first..last].iter().map(reach).collect();
            // A copy covers each piece with nothing to spare, so a piece that moved needs another.
            let mut hash = SEED;
            for region in &regions {
                region.iter().for_each(|edge| hash = mix(hash, u64::from(edge.to_bits())));
            }
            // The part of each region in which the moving field still shows.
            let mut field: Vec<Option<[f32; 4]>> = vec![None; regions.len()];
            if !moment.solid {
                let mut depth = 0;
                for instance in &instances[..below as usize] {
                    let bounds = bounds(instance);
                    if regions.iter().any(|region| overlap(bounds, *region)) {
                        hash = hash_of(instance, hash);
                    }
                    match instance.kind() {
                        Some(Kind::Layer) => depth += 1,
                        Some(Kind::LayerEnd) => depth -= 1,
                        Some(Kind::Effect) if !Self::is_glass(instance) => {
                            for (field, region) in field.iter_mut().zip(&regions).filter(|(_, region)| overlap(bounds, **region)) {
                                let part = shared(bounds, *region);
                                *field = Some(field.map_or(part, |field| joined(field, part)));
                            }
                        }
                        Some(Kind::Rect) if depth == 0 => {
                            let cover = covers(instance);
                            field.iter_mut().for_each(|field| *field = field.filter(|field| !holds(cover, *field)));
                        }
                        _ => {}
                    }
                }
                // Glass further down moves on its own.
                for piece in self.pieces[..first].iter().filter(|piece| regions.iter().any(|region| overlap(reach(piece), *region))) {
                    let ([x, y], press) = piece.pane.press;
                    for value in piece.pane.rect.into_iter().chain([x, y, press]) {
                        hash = mix(hash, u64::from(value.to_bits()));
                    }
                }
            }
            if self.layers.len() <= layer {
                self.layers.push(Layer { below, hash: 0, frames: 0, ticks: 0, stale: true });
            }
            let held = &mut self.layers[layer];
            held.below = below;
            held.frames += 1;
            held.ticks += u32::from(moment.ticked && field.iter().any(Option::is_some));
            held.stale |= held.hash != hash || held.frames >= LOOK_AGAIN || held.ticks >= TICKS_A_LOOK;
            held.hash = hash;
            for (slot, piece) in self.pieces[first..last].iter_mut().enumerate() {
                (piece.layer, piece.slot) = (layer, slot);
                if let Some(known) = self.known.get_mut(&piece.id) {
                    known.layer = layer;
                }
            }
            layer += 1;
            first = last;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    /// Whether every piece is exactly where its element is.
    pub fn settled(&self) -> bool {
        self.known.values().all(|known| known.shape.settled())
    }

    /// Whether the next frame is different though nothing else changes.
    pub fn animating(&self) -> bool {
        self.animating
    }

    /// Where to stop painting and call [`Self::look`]: the instance that comes next, and its layer.
    pub fn stops(&self) -> Vec<(u32, usize)> {
        if self.solid > 0.0 {
            return Vec::new();
        }
        let mut stops: Vec<(u32, usize)> = Vec::new();
        for piece in &self.pieces {
            let layer = piece.layer;
            let new = layer >= self.held && stops.last().is_none_or(|(_, last)| *last != layer);
            if new && self.layers.get(layer).is_some_and(|layer| layer.stale) {
                stops.push((self.layers[layer].below, layer));
            }
        }
        stops
    }

    /// Look at what `target` holds behind the glass of `layer`. No pass may be open.
    pub fn look(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        layer: usize,
    ) {
        let panes: Vec<Pane> = self.pieces.iter().filter(|piece| piece.layer == layer).map(|piece| piece.pane).collect();
        let scale = self.pieces.iter().find(|piece| piece.layer == layer).map_or(1.0, |piece| piece.scale);
        let engine = self.engine.get_or_insert_with(|| Engine::new(device));
        engine.look_behind(device, queue, encoder, target, scale, layer, &panes);
        if let Some(layer) = self.layers.get_mut(layer) {
            (layer.stale, layer.frames, layer.ticks) = (false, 0, 0);
        }
        self.looks += 1;
    }

    /// Draw the piece at `site`, if it is one.
    pub fn draw(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, pass: &mut wgpu::RenderPass<'_>, site: &EffectSite<'_>) -> bool {
        if site.mark != GLASS_MARK {
            return false;
        }
        let Some(piece) = self.pieces.iter().find(|piece| piece.at == site.index) else { return true };
        let mut pane = piece.pane;
        (pane.opacity, pane.fade_stops) = (site.opacity, site.fade_stops);
        let place = Site { origin: site.origin, size: site.size, scale: piece.scale, srgb_blend: site.srgb_blend };
        // While it flows it may be outside its element.
        if !site.in_layer {
            pass.set_scissor_rect(0, 0, site.size[0], site.size[1]);
        }
        let engine = self.engine.get_or_insert_with(|| Engine::new(device));
        engine.draw(device, queue, pass, site.format, place, piece.layer, piece.slot, &pane, self.window, self.solid);
        true
    }

    /// How often it has looked behind glass, and the bytes of texture it holds.
    pub fn stats(&self) -> (u64, u64) {
        (self.looks, self.engine.as_ref().map_or(0, Engine::bytes))
    }

    pub fn release_gpu(&mut self) {
        self.engine = None;
        self.layers.clear();
    }
}

/// The window's rectangle that shows in a piece, blurred, as edges.
fn reach(piece: &Piece) -> [f32; 4] {
    let [x, y, w, h] = piece.pane.rect;
    let room = 36.0 * piece.scale;
    [x - room, y - room, x + w + room, y + h + room]
}

/// Where an instance paints, as edges. A layer's own record says where all of it is.
fn bounds(instance: &Instance) -> [f32; 4] {
    match instance.kind() {
        Some(Kind::Layer) => {
            let [x, y, w, h] = instance.rect;
            [x, y, x + w, y + h]
        }
        Some(Kind::LayerEnd) | None => [0.0; 4],
        _ => instance.layer_bounds(),
    }
}

/// The same, without the shadow of a piece of glass.
fn painted(instance: &Instance) -> [f32; 4] {
    let [x, y, w, h] = instance.rect;
    if Glazing::is_glass(instance) { [x, y, x + w, y + h] } else { bounds(instance) }
}

fn overlap(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

fn shared(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]
}

fn joined(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

fn holds(outer: [f32; 4], inner: [f32; 4]) -> bool {
    outer[0] <= inner[0] && outer[1] <= inner[1] && outer[2] >= inner[2] && outer[3] >= inner[3]
}

/// Where nothing below a rectangle shows, as edges. Empty when it is anywhere see-through.
fn covers(instance: &Instance) -> [f32; 4] {
    if instance.fill[3] < 0.999 || instance.fade != [0; 4] {
        return [0.0; 4];
    }
    let [x, y, w, h] = instance.rect;
    let corner = instance.radii.iter().fold(0.0_f32, |most, radius| most.max(radius.abs())) * 0.3;
    shared([x + corner, y + corner, x + w - corner, y + h - corner], instance.layer_bounds())
}

const SEED: u64 = 0x9E37_79B9_7F4A_7C15;

fn mix(hash: u64, word: u64) -> u64 {
    (hash.rotate_left(23) ^ word).wrapping_mul(SEED)
}

fn hash_of(instance: &Instance, hash: u64) -> u64 {
    let rows = [
        instance.rect,
        instance.radii,
        instance.fill,
        instance.border,
        instance.params,
        instance.uv,
        instance.clip,
        instance.fade.map(f32::from_bits),
    ];
    rows.iter().fold(hash, |hash, [a, b, c, d]| {
        let hash = mix(hash, u64::from(a.to_bits()) << 32 | u64::from(b.to_bits()));
        mix(hash, u64::from(c.to_bits()) << 32 | u64::from(d.to_bits()))
    })
}
