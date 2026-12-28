//! The moving colour field behind Cadence's native shell.
//!
//! The expensive field shader runs into a small offscreen texture. Window-sized frames reuse
//! that texture through one linear-filtered quad, so shell motion and unrelated UI redraws never
//! rerun the noise shader at window resolution.

mod ahead;
mod beat;
mod guide;
mod hearing;
mod gpu;
mod kept;
mod liquid;
mod measure;
mod memory;
mod online;
mod page;
mod pulse;
#[cfg(test)]
mod reference;
mod shader;
mod state;

#[cfg(test)]
mod tests;

use cadence_glass::{Glazing, Moment};
use cadence_ui::Ui;
use rune::compose::{Compositor, DeviceKey, Frame};
use rune::render::{EffectPhase, EffectSite, Instance, Kind, Renderer};
use rune::{Color, Cx, El, WakeKey, el, wgpu};

use gpu::{Engine, FieldParams, page_size, small_size};
use kept::{Keeper, KeptTexture};
use liquid::{LiquidParams, liquid_size};
use pulse::Pulse;
use state::{AmbientState, field_colors, inputs, playback_active};

pub use ahead::prepare_beats;
pub use liquid::LiquidLook;
pub use measure::{GpuPassMeasurement, liquid_picture, measure_gpu_passes};
pub use page::PageLook;
pub use state::{AmbientStats, FieldColors, WEIGHTS};

/// The effect-slot mark reserved for the shell's colour field.
pub const FIELD_MARK: u32 = 0xCADE_0100;
const FIELD_WAKE: WakeKey = WakeKey::new(0xCADE_0100);
const FOCUSED_INTERVAL: f64 = 1.0 / 30.0;
/// How long the interface's texture waits for another use before its memory is given back: in
/// frames without one, and in seconds without a frame.
const UNKEPT_FRAMES: u32 = 120;
const UNKEPT_SECONDS: f64 = 2.0;
const REST_WAKE: WakeKey = WakeKey::new(0xCADE_0101);
const QUIET_INTERVAL: f64 = 1.0 / 10.0;
/// Behind the pages it drifts a few points a second, which needs no more than this.
const PAGE_INTERVAL: f64 = 1.0 / 15.0;
const QUIET_PAGE_INTERVAL: f64 = 1.0 / 5.0;
/// While the liquid surges. Its edges move fast enough then for thirty a second to show as steps. A
/// little under a sixtieth, so that a late frame does not skip one.
const SURGE_INTERVAL: f64 = 1.0 / 66.0;

/// Installs the field's state and its synchronization hook.
///
/// The hook only starts palette morphs and paces paint-only ticks. It returns `false` because
/// neither operation may rebuild the view tree.
pub fn install(ui: &mut Ui) {
    let state = AmbientState::new(&ui.theme);
    ui.install(state);
    ui.hooks.poll.push(|ui, now, tx| {
        let palette = field_colors(&ui.theme);
        let playing = playback_active(ui);
        let moving_background = ui.prefs.moving_background;
        let wall_ms = ui.wall_ms(now);
        let still = ui.feature::<AmbientState>().reduced_motion;
        // The welcome lies over all of it.
        let moving = playing && moving_background && !still && !ui.welcome && tx.window_visible();
        let on_page = !ui.now_playing_open();
        // What a phone plays is not heard here.
        let follows = moving && ui.now_playing_open() && !ui.player.phone_owns_playback();
        ahead::poll(ui, moving_background && !still && !ui.welcome && tx.window_visible());
        Pulse::listen(ui, moving && !ui.player.phone_owns_playback(), wall_ms);
        let state = ui.feature_mut::<AmbientState>();
        let idle = state.idle();
        state.sync_palette(palette);

        if moving {
            let interval = if on_page {
                if !idle && state.focused { PAGE_INTERVAL } else { QUIET_PAGE_INTERVAL }
            } else if follows && state.pulse.surging() {
                SURGE_INTERVAL
            } else if follows && state.pulse.hears() || !idle && state.focused {
                FOCUSED_INTERVAL
            } else {
                QUIET_INTERVAL
            };
            if state.wake_interval != Some(interval) {
                state.next_wake = Some(now + interval);
                state.wake_interval = Some(interval);
            }
            let due = state.next_wake.is_none_or(|due| now + 1e-9 >= due);
            if due {
                state.publish_tick();
                let base = state.next_wake.unwrap_or(now);
                let mut next = base + interval;
                if next <= now + 1e-9 {
                    next = now + interval;
                }
                state.next_wake = Some(next);
            }
            if let Some(deadline) = state.next_wake {
                tx.wake_at_key(FIELD_WAKE, deadline);
            }
        } else {
            state.next_wake = None;
            state.wake_interval = None;
            tx.cancel_wake(FIELD_WAKE);
            // Nothing draws a resting window, so the texture is asked back in one last frame. The
            // frame a poll belongs to is drawn after it, so one unseen frame is not a sign of life.
            let (drawn, due) = (state.stats.frames, now + 1e-9 >= state.rest_at);
            if state.stats.kept_texture_bytes == 0 {
                tx.cancel_wake(REST_WAKE);
            } else if drawn > state.seen_frames + 1 || drawn > state.seen_frames && !due {
                state.seen_frames = drawn;
                state.rest_at = now + UNKEPT_SECONDS;
                tx.wake_at_key(REST_WAKE, state.rest_at);
            } else if due {
                state.resting = true;
                state.publish_tick();
            }
        }
        false
    });
}

/// The field's slot: the shell places and clips it (the stage card, or the whole window in
/// Now Playing). The child keeps the window's size so those moving edges crop rather than
/// stretch the field. The veil over it is part of the same texture.
pub fn field(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let (width, height) = cx.window_size();
    let base = Color { r: rune::color::srgb_decode(0.014), g: rune::color::srgb_decode(0.014), b: rune::color::srgb_decode(0.016), a: 1.0 };
    let repaint = ui.feature::<AmbientState>().repaint.clone();
    el().w_full()
        .h_full()
        .clip_x()
        .clip_y()
        // A tick asks for a frame through this fill. On the field itself it would be painted
        // over the whole window; here it is one point, under the field.
        .child(el().key("ambient-tick").absolute(0.0, 0.0).size(1.0, 1.0).live_fill(&repaint).a11y_hidden())
        .child(rune::effect(FIELD_MARK).key("ambient-field").size(width, height).effect_fallback(base))
}

/// Say how the page that is open wants the liquid field, from its view. The field flows from one
/// look to the next, so this may change at any time.
pub fn pour(ui: &Ui, look: LiquidLook) {
    ui.feature::<AmbientState>().look_to.set(look);
}

/// Say where the light behind the open page stands. It glides there from the last page's place.
pub fn light(ui: &Ui, look: PageLook) {
    ui.feature::<AmbientState>().page.wanted.set(Some(look));
}

/// Read the counters the compositor writes into installed state.
pub fn stats(ui: &Ui) -> AmbientStats {
    ui.feature::<AmbientState>().stats
}

/// How the field follows the song that is on.
#[derive(Clone, Copy, Debug, Default)]
pub struct Rhythm {
    /// Beats a minute as they are felt, once a clear beat is found.
    pub tempo: Option<f32>,
    /// How fast the liquid drifts, 1 as without a song.
    pub pace: f32,
    /// Beats that pushed it since the app started.
    pub pushes: u64,
    /// When the last one was, on the wall clock in milliseconds, and how hard, 0 to 1.
    pub beat_ms: f64,
    pub strength: f32,
    /// How fast it surges for them now, 0 to about 1, and where on its way it was drawn last, in seconds.
    pub surge: f32,
    pub flown: f64,
    /// When the newest sound that is known of is heard.
    pub newest_ms: f64,
}

pub fn rhythm(ui: &Ui) -> Rhythm {
    let state = ui.feature::<AmbientState>();
    let (beat_ms, strength) = state.pulse.last().map_or_else(Default::default, |beat| (beat.at_ms, beat.strength));
    Rhythm {
        tempo: state.pulse.tempo(),
        pace: state.pace,
        pushes: state.pulse.pushes,
        beat_ms,
        strength,
        surge: state.pulse.surge(),
        flown: state.time,
        newest_ms: state.pulse.newest_ms,
    }
}

/// Draw every frame whole, or go back to keeping the parts that stand still. The picture is the
/// same either way; this is how a test says so.
pub fn draw_whole(ui: &mut Ui, whole: bool) {
    ui.feature_mut::<AmbientState>().whole = whole;
}

/// Keep whatever stands still, also where that is not worth it, so that a test sees every page drawn
/// from its parts.
pub fn keep_eagerly(ui: &mut Ui) {
    ui.feature_mut::<AmbientState>().eager = true;
}

/// Draws [`field`]. Attach once with `App::compositor`.
///
/// `animating()` is true only while a resting field is finishing a palette/gain/move morph. The
/// endless drift is paced by the keyed wake installed in [`install`], so other window motion can
/// continue at the display's rate.
pub struct AmbientCompositor {
    key: Option<DeviceKey>,
    engine: Option<Engine>,
    keeper: Keeper,
    kept: Option<KeptTexture>,
    /// Frames in a row that had no use for it.
    unkept: u32,
    /// The glass that floats over all this.
    glazing: Glazing,
    /// The interface as it is drawn while there is glass.
    painted: Vec<Instance>,
    animating: bool,
    stats: AmbientStats,
}

impl Default for AmbientCompositor {
    fn default() -> Self {
        // The first frame must paint even a resting field. Later resting frames report false.
        Self {
            key: None,
            engine: None,
            keeper: Keeper::default(),
            kept: None,
            unkept: 0,
            glazing: Glazing::default(),
            painted: Vec::new(),
            animating: true,
            stats: AmbientStats::default(),
        }
    }
}

impl AmbientCompositor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn stats(&self) -> AmbientStats {
        self.stats
    }

    /// Draw this frame in pieces if enough of the interface stands still from one to the next.
    fn pieces(&mut self, f: &mut Frame<'_, Ui>, resting: bool) -> Option<kept::Pieces> {
        // Subpixel text is blended for the pixels under it, so it cannot wait in a texture.
        // A backdrop blur inside a borrowed range cannot split the pass to copy what is behind
        // it, so a frame with any open popover glass is drawn whole instead.
        let has_backdrop_blur = f.rt.instances().iter().any(|instance| instance.kind() == Some(Kind::BackdropBlur));
        let possible = !resting
            && !has_backdrop_blur
            && self.glazing.settled()
            && KeptTexture::supports(f.format)
            && !f.rt.paint_buffers_mut().atlas.lcd;
        let size = [f.size.0 as f32, f.size.1 as f32];
        let pieces = possible
            .then(|| {
                let instances = f.rt.instances();
                let slot = instances.iter().rposition(|instance| instance.effect_mark() == Some(FIELD_MARK))?;
                if self.kept.as_ref().is_some_and(|kept| !kept.fits(f.size, f.format)) {
                    self.keeper.forget();
                }
                self.keeper.plan(instances, slot, size)
            })
            .flatten();
        self.unkept = if pieces.is_some() { 0 } else { self.unkept.saturating_add(1) };
        if !possible {
            self.keeper.forget();
            self.kept = None;
        } else if self.unkept > UNKEPT_FRAMES {
            self.kept = None;
        } else if pieces.is_some() && self.kept.as_ref().is_none_or(|kept| !kept.fits(f.size, f.format)) {
            self.kept = Some(KeptTexture::new(f.device, f.size, f.format));
        }
        pieces
    }

    /// Find this frame's glass, and hand the interface to Rune's renderer.
    fn look_for_glass(&mut self, f: &mut Frame<'_, Ui>, ticked: bool) {
        let scale = f.rt.env().scale;
        let moment = Moment {
            size: [f.size.0, f.size.1],
            dt: f.dt as f32,
            ticked,
            pointer: f.rt.pointer().map(|(x, y)| [x * scale, y * scale]),
            pressing: f.rt.pressing(),
            solid: f.rt.system_reduced_transparency(),
            still: f.rt.reduced_motion(),
            place: &|key| {
                let found = f.rt.elements().into_iter().find(|element| element.key.as_deref() == Some(key));
                found.map(|element| element.rect.map(|edge| edge * scale))
            },
        };
        self.glazing.read(f.rt.instances(), &moment);
        if self.glazing.is_empty() {
            return f.prepare_ui();
        }
        // Rune would copy the whole window for each piece. The glass looks at its own part.
        self.painted.clear();
        self.painted.extend_from_slice(f.rt.instances());
        self.painted.iter_mut().filter(|instance| Glazing::is_glass(instance)).for_each(|glass| glass.params[0] = 0.0);
        f.prepare_ui_lists(&[&self.painted]);
    }

    /// Draw the frame, stopping wherever glass has to look at what is painted so far. Returns how
    /// often the field was drawn.
    fn paint(&mut self, f: &mut Frame<'_, Ui>, clear: [f32; 4], pieces: Option<kept::Pieces>) -> u64 {
        let (device, queue, format) = (f.device, f.queue, f.format);
        let ui: &Renderer = f.ui;
        let stops = self.glazing.stops();
        let [r, g, b, a] = clear.map(f64::from);
        let ground = wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a });
        let mut quad_draws = 0_u64;
        // Everything the compositor draws itself.
        let slot = |engine: &mut Option<Engine>, glazing: &mut Glazing, pass: &mut wgpu::RenderPass<'_>, site: &EffectSite<'_>| {
            if site.mark == FIELD_MARK
                && let Some(engine) = engine.as_mut()
            {
                engine.draw_quad(device, queue, pass, site);
                return 1;
            }
            glazing.draw(device, queue, pass, site);
            0
        };
        let (engine, glazing) = (&mut self.engine, &mut self.glazing);
        match (pieces, &mut self.kept) {
            (Some(pieces), Some(kept)) => {
                ui.encode_layers_with(f.encoder, &mut |pass, site| quad_draws += slot(engine, glazing, pass, site));
                if !pieces.repaint.is_empty() {
                    kept.paint(queue, f.encoder, &pieces.cells, |pass| {
                        pieces.repaint.iter().for_each(|range| ui.draw_range(pass, format, range.clone()));
                    });
                }
                let first = stops.first().map_or(u32::MAX, |(at, _)| *at);
                ui.draw_target_range_with(f.encoder, f.target, format, ground, 0..pieces.below, &mut |phase, site| {
                    let EffectPhase::Draw(pass) = phase else { return };
                    quad_draws += slot(engine, glazing, pass, site);
                    // The rest of the window goes on top of the last slot, in the same pass.
                    if site.index + 1 == pieces.below {
                        // The slot left its own clip behind.
                        pass.set_scissor_rect(0, 0, f.size.0, f.size.1);
                        pieces.under.iter().for_each(|range| ui.draw_range(pass, format, range.clone()));
                        kept.show(pass);
                        for range in within(&pieces.over, 0, first) {
                            ui.draw_range_with(pass, format, range, &mut |pass, site| quad_draws += slot(engine, glazing, pass, site));
                        }
                    }
                });
                for (index, (at, layer)) in stops.iter().enumerate() {
                    glazing.look(device, queue, f.encoder, f.target, *layer);
                    let next = stops.get(index + 1).map_or(u32::MAX, |(at, _)| *at);
                    let mut pass = f.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("cadence, from the glass on"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: f.target,
                            resolve_target: None,
                            depth_slice: None,
                            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    for range in within(&pieces.over, *at, next) {
                        ui.draw_range_with(&mut pass, format, range, &mut |pass, site| quad_draws += slot(engine, glazing, pass, site));
                    }
                }
            }
            _ if stops.is_empty() => {
                ui.draw_with(f.encoder, f.target, clear, &mut |pass, site| quad_draws += slot(engine, glazing, pass, site));
            }
            _ => {
                ui.encode_layers_with(f.encoder, &mut |pass, site| quad_draws += slot(engine, glazing, pass, site));
                let end = f.rt.instances().len() as u32;
                let mut load = ground;
                let mut from = 0;
                for (to, layer) in stops.into_iter().map(|(at, layer)| (at, Some(layer))).chain([(end, None)]) {
                    ui.draw_target_range_with(f.encoder, f.target, format, load, from..to, &mut |phase, site| {
                        let EffectPhase::Draw(pass) = phase else { return };
                        quad_draws += slot(engine, glazing, pass, site);
                    });
                    if let Some(layer) = layer {
                        glazing.look(device, queue, f.encoder, f.target, layer);
                    }
                    (from, load) = (to, wgpu::LoadOp::Load);
                }
            }
        }
        quad_draws
    }
}

/// The parts of `ranges` from `start` up to `end`.
fn within(ranges: &[std::ops::Range<u32>], start: u32, end: u32) -> impl Iterator<Item = std::ops::Range<u32>> {
    ranges.iter().map(move |range| range.start.max(start)..range.end.min(end)).filter(|range| range.start < range.end)
}

impl Compositor<Ui> for AmbientCompositor {
    fn render(&mut self, f: &mut Frame<'_, Ui>) {
        let cpu_start = std::time::Instant::now();
        let focused = f.rt.window_focused();
        let reduced_motion = f.rt.reduced_motion();
        let slot = f.effect_slot(FIELD_MARK).map(|slot| (slot.rect, slot.scale));
        let idle = f.rt.state.feature::<AmbientState>().idle();
        let input = inputs(&f.rt.state, focused, reduced_motion, idle);

        let points = slot.map(|([_, _, width, height], scale)| {
            let scale = scale.max(0.0001);
            [width / scale, height / scale]
        });
        let liquid = input.immersive || f.rt.state.feature::<AmbientState>().liquid > 0.0;
        let lit = f.rt.state.feature::<AmbientState>().page.wanted.get().is_some();
        let wanted_size = points.map(|[width, height]| match (liquid, lit) {
            (true, _) => liquid_size(width, height),
            (false, true) => page_size(width, height),
            (false, false) => small_size(width, height),
        });

        let mut recreated = false;
        if self.key != Some(f.device_key()) {
            self.key = Some(f.device_key());
            self.engine = None;
            self.kept = None;
            self.glazing.release_gpu();
            recreated = true;
        }
        if self.engine.is_none()
            && let Some(size) = wanted_size
        {
            self.engine = Some(Engine::new(f.device, f.queue, size));
            recreated = true;
        }
        let mut resized = false;
        if let (Some(engine), Some(size)) = (self.engine.as_mut(), wanted_size)
            && engine.size != size
        {
            engine.resize(f.device, size);
            resized = true;
        }

        let dt = f.dt as f32;
        let (step, params, liquid, page, mut pass_due) = {
            let state = f.rt.state.feature_mut::<AmbientState>();
            state.focused = focused;
            state.reduced_motion = reduced_motion;
            state.page.fit(points.unwrap_or_default());
            let step = state.step(input, dt);
            let ticked = state.tick != state.rendered_tick;
            let mut due = !state.field_drawn || step.palette_changed || recreated || resized;
            if step.continuous {
                due |= ticked;
            } else if !step.settled && step.values_changed {
                due = true;
            }
            // The veil is in the texture too, and so is the liquid field with its page's look. Their
            // short tweens run at the display's rate.
            due |= state.veil != state.rendered_veil;
            due |= state.liquid != state.rendered_liquid || state.liquid > 0.0 && state.look != state.rendered_look;
            let params = FieldParams {
                time: state.time as f32,
                mix: state.mix,
                gain: state.gain,
                motion: state.motion,
                veil: state.veil,
                points: points.unwrap_or_default(),
                from: &state.from,
                to: &state.to,
            };
            let liquid = (state.liquid > 0.0).then(|| LiquidParams {
                size: wanted_size.unwrap_or_default(),
                time: state.time,
                opacity: state.liquid,
                look: state.look,
                tones: state.tones(),
                glow: state.pulse.glow(),
            });
            // Under Now Playing it only shows while that fades.
            due |= state.liquid < 1.0 && state.page.changed();
            let page = (state.liquid < 1.0).then(|| state.page.params(wanted_size.unwrap_or_default(), state.time)).flatten();
            (step, params, liquid, page, due)
        };
        pass_due |= recreated || resized;

        if pass_due
            && wanted_size.is_some()
            && let Some(engine) = self.engine.as_mut()
        {
            engine.write_field(f.queue, params);
            engine.write_liquid(f.device, f.queue, liquid);
            engine.write_page(f.device, f.queue, page);
            engine.draw_field(f.encoder);
            let state = f.rt.state.feature_mut::<AmbientState>();
            state.field_drawn = true;
            state.rendered_tick = state.tick;
            state.rendered_veil = state.veil;
            state.rendered_liquid = state.liquid;
            state.rendered_look = state.look;
            state.page.drawn();
            state.stats.field_passes += 1;
        }

        // A frame drawn for shell movement or unrelated UI reuses the texture above. The small
        // pass is the only field-shader work; the hook below is one textured triangle strip.
        let clear = f.rt.clear_color();
        self.look_for_glass(f, pass_due);
        let state = f.rt.state.feature_mut::<AmbientState>();
        let (whole, resting) = (state.whole, std::mem::take(&mut state.resting));
        self.keeper.eager = state.eager;
        let pieces = if whole { None } else { self.pieces(f, resting) };
        let in_pieces = pieces.is_some();
        // The poll hook has to see a new texture to ask for it back, and it runs before a frame.
        let kept_anew = self.kept.is_some() && f.rt.state.feature::<AmbientState>().stats.kept_texture_bytes == 0;
        let quad_draws = self.paint(f, clear, pieces);
        let state = f.rt.state.feature_mut::<AmbientState>();
        let flowing = wanted_size.is_some() && (!step.continuous && !step.settled || state.liquid < 1.0 && state.page.flowing());
        self.animating = flowing || kept_anew || self.glazing.animating();
        state.stats.frames += 1;
        state.stats.quad_draws += quad_draws;
        state.stats.field_texture_bytes = self.engine.as_ref().map_or(0, Engine::texture_memory);
        state.stats.kept_texture_bytes = self.kept.as_ref().map_or(0, KeptTexture::bytes);
        (state.stats.glass_looks, state.stats.glass_texture_bytes) = self.glazing.stats();
        state.stats.kept_frames += u64::from(in_pieces);
        state.stats.render_cpu_ms += cpu_start.elapsed().as_secs_f64() * 1000.0;
        self.stats = state.stats;
    }

    fn release_gpu(&mut self) {
        self.engine = None;
        self.kept = None;
        self.keeper.forget();
        self.glazing.release_gpu();
        self.key = None;
    }

    fn animating(&self) -> bool {
        self.animating
    }

    fn draws_own(&self) -> bool {
        true
    }

    fn summary(&mut self, _device: &rune::wgpu::Device) -> Option<String> {
        let stats = self.stats;
        Some(format!(
            "ambient: {} frames, {} field passes, {} quad draws, {:.3} ms render CPU",
            stats.frames, stats.field_passes, stats.quad_draws, stats.render_cpu_ms
        ))
    }
}
