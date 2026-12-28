//! CPU-side field state: the same targets and exponential easing as the Electron canvas.

use cadence_protocol::PlaybackStatus;
use cadence_ui::color::{TONES, Tone};
use cadence_ui::{Theme, Ui};
use rune::{Color, Live};

use std::cell::Cell;

use crate::liquid::LiquidLook;
use crate::page::PageLight;
use crate::pulse::Pulse;

pub const WEIGHTS: [f32; 4] = [0.92, 0.82, 0.55, 0.68];
const IDLE_SECONDS: u64 = 40;
/// How long a new cover's tones take to pour in, and how much later each lighter tone starts.
const TONE_S: f32 = 1.5;
const TONE_STAGGER_S: f32 = 0.16;
const TONES_S: f32 = TONE_S + 5.0 * TONE_STAGGER_S;
const SETTLE_EPSILON: f32 = 0.0005;

pub type Vec3 = [f32; 3];
pub type FieldColors = [Vec3; 4];

/// CPU-side counters for the offscreen measurement binary.
#[derive(Clone, Copy, Debug, Default)]
pub struct AmbientStats {
    /// Frames the compositor drew for any reason.
    pub frames: u64,
    /// Frames that also rerendered the small field texture.
    pub field_passes: u64,
    /// Covering quad draws.
    pub quad_draws: u64,
    /// Bytes in the small field texture.
    pub field_texture_bytes: u64,
    /// Bytes in the texture that keeps the interface while the field moves.
    pub kept_texture_bytes: u64,
    /// Frames that reused it.
    pub kept_frames: u64,
    /// Times the picture behind some glass was copied and blurred, and the bytes that takes.
    pub glass_looks: u64,
    pub glass_texture_bytes: u64,
    /// CPU milliseconds spent inside `Compositor::render`, summed.
    pub render_cpu_ms: f64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Inputs {
    pub(crate) playing: bool,
    pub(crate) immersive: bool,
    pub(crate) moving_background: bool,
    pub(crate) reduced_motion: bool,
    pub(crate) focused: bool,
    pub(crate) idle: bool,
    /// How fast the song lets the liquid drift, 1 as without one, and whether its beat is followed.
    pub(crate) pace: f32,
    pub(crate) on_beat: bool,
    /// Whether changes of the page show as motion, or land at once.
    pub(crate) moves: bool,
    pub(crate) field: FieldColors,
    pub(crate) tones: [Tone; TONES],
    /// The light behind the pages, and how far the open one is scrolled.
    pub(crate) page_light: cadence_ui::Light,
    pub(crate) scrolled: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Step {
    pub(crate) continuous: bool,
    pub(crate) settled: bool,
    pub(crate) palette_changed: bool,
    pub(crate) values_changed: bool,
}

/// The mixed field state. The compositor owns every visual write after installation, so these
/// updates never mark the view tree dirty.
pub(crate) struct AmbientState {
    pub(crate) speed: f32,
    /// How fast the song lets the liquid drift, 1 as without one.
    pub(crate) pace: f32,
    pub(crate) pulse: Pulse,
    pub(crate) gain: f32,
    pub(crate) motion: f32,
    pub(crate) mix: f32,
    /// Seconds of drift since the app started. Surges make it run faster for a moment.
    pub(crate) time: f64,
    pub(crate) veil: f32,
    pub(crate) rendered_veil: f32,
    veil_from: f32,
    veil_target: Option<f32>,
    veil_t: f32,
    pub(crate) from: FieldColors,
    pub(crate) to: FieldColors,
    target: FieldColors,
    pub(crate) field_drawn: bool,
    /// Colour bound to the custom slot's otherwise unused fill. Each publication is a paint-only
    /// frame request; the number is what the compositor consumes.
    pub(crate) repaint: Live<Color>,
    pub(crate) tick: u64,
    pub(crate) rendered_tick: u64,
    pub(crate) next_wake: Option<f64>,
    pub(crate) wake_interval: Option<f64>,
    pub(crate) focused: bool,
    pub(crate) reduced_motion: bool,
    /// Whether every frame draws the whole interface instead of keeping what stands still.
    pub(crate) whole: bool,
    /// Whether to keep what stands still even where that saves next to nothing.
    pub(crate) eager: bool,
    /// Frames drawn when the window was last seen to be busy, and when it counts as resting.
    pub(crate) seen_frames: u64,
    pub(crate) rest_at: f64,
    /// Whether the next frame is the last for a while and gives the interface's texture back.
    pub(crate) resting: bool,
    /// Opacity of Now Playing's liquid field over the calm one.
    pub(crate) liquid: f32,
    pub(crate) rendered_liquid: f32,
    /// The look the open page asked for last, and where the field is on its way there.
    pub(crate) look_to: Cell<LiquidLook>,
    pub(crate) look: LiquidLook,
    pub(crate) rendered_look: LiquidLook,
    /// The light behind the other pages.
    pub(crate) page: PageLight,
    tones_from: [Tone; TONES],
    tones_to: [Tone; TONES],
    /// Seconds into the change from one cover's tones to the next.
    tones_t: f32,
    started_at: std::time::Instant,
    pub stats: AmbientStats,
}

impl AmbientState {
    pub(crate) fn new(theme: &Theme) -> Self {
        let field = field_colors(theme);
        // A fixed phase keeps programmatic and CLI headless renders repeatable. The Electron
        // field's random phase is only a starting offset in the same endless noise.
        let time = 0.0;
        Self {
            speed: 0.0,
            pace: 1.0,
            pulse: Pulse::default(),
            gain: 0.0,
            motion: 0.85,
            mix: 1.0,
            time,
            veil: 1.0,
            rendered_veil: 1.0,
            veil_from: 1.0,
            veil_target: None,
            veil_t: 1.0,
            from: field,
            to: field,
            target: field,
            field_drawn: false,
            repaint: Live::new(Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }),
            tick: 0,
            rendered_tick: 0,
            next_wake: None,
            wake_interval: None,
            focused: true,
            reduced_motion: false,
            whole: false,
            eager: false,
            seen_frames: 0,
            rest_at: 0.0,
            resting: false,
            liquid: 0.0,
            rendered_liquid: 0.0,
            look_to: Cell::default(),
            look: LiquidLook::default(),
            rendered_look: LiquidLook::default(),
            page: PageLight::new(),
            tones_from: theme.tones,
            tones_to: theme.tones,
            tones_t: TONES_S,
            started_at: std::time::Instant::now(),
            stats: AmbientStats::default(),
        }
    }

    pub(crate) fn idle(&self) -> bool {
        idle_since(self.started_at)
    }

    /// Starts a 2.8 s morph from the currently mixed colours, like the React canvas.
    pub(crate) fn sync_palette(&mut self, field: FieldColors) -> bool {
        if self.target == field {
            return false;
        }
        for i in 0..4 {
            self.from[i] = lerp(self.from[i], self.to[i], self.mix);
        }
        self.to = field;
        self.target = field;
        self.mix = 0.0;
        true
    }

    /// The tones between the last cover and this one. Each has its own way to go, so a change can
    /// start from the middle of another without a jump.
    pub(crate) fn tones(&self) -> [Tone; TONES] {
        std::array::from_fn(|i| {
            let t = ((self.tones_t - i as f32 * TONE_STAGGER_S) / TONE_S).clamp(0.0, 1.0);
            lerp(self.tones_from[i], self.tones_to[i], t * t * (3.0 - 2.0 * t))
        })
    }

    pub(crate) fn publish_tick(&mut self) {
        self.tick = self.tick.wrapping_add(1);
        let on = (self.tick & 1) as f32;
        self.repaint.set(Color { r: on, g: on, b: on, a: 1.0 });
    }

    pub(crate) fn step(&mut self, inputs: Inputs, dt: f32) -> Step {
        let palette_changed = self.sync_palette(inputs.field);
        if self.tones_to != inputs.tones {
            self.tones_from = self.tones();
            self.tones_to = inputs.tones;
            self.tones_t = 0.0;
        }
        let moving = inputs.moving_background && !inputs.reduced_motion;
        let mut target_speed = if inputs.playing && moving { 1.0 } else { 0.0 };
        // Someone who listens has not left, and a beat that is followed in slow motion is not one.
        if target_speed != 0.0 && !inputs.on_beat {
            if inputs.idle {
                target_speed *= 0.45;
            }
            if !inputs.focused {
                target_speed *= 0.22;
            }
        }
        let target_gain = if inputs.immersive {
            1.0
        } else if inputs.playing {
            0.78
        } else {
            0.5
        };
        let target_move = if inputs.immersive { 1.3 } else { 0.85 };
        // Only the immersive rule gives the veil a transition in CSS. Entering Now Playing
        // tweens to 0.3 over 200 ms; leaving it snaps back to 1.
        let target_veil = if inputs.immersive { 0.3 } else { 1.0 };
        if self.veil_target != Some(target_veil) {
            if self.veil_target.is_none() || target_veil == 1.0 {
                self.veil = target_veil;
                self.veil_from = target_veil;
                self.veil_t = 1.0;
            } else {
                self.veil_from = self.veil;
                self.veil_t = 0.0;
            }
            self.veil_target = Some(target_veil);
        }
        let before = (self.speed, self.gain, self.motion, self.mix, self.time, self.veil, self.liquid, self.look, self.tones_t);
        let dt = dt.clamp(0.0, 0.1);
        let target_liquid = if inputs.immersive { 1.0 } else { 0.0 };
        let look = self.look_to.get();
        if self.liquid == 0.0 || !inputs.moves || inputs.reduced_motion {
            self.look = look;
        } else {
            self.look.toward(&look, 1.0 - (-dt * 4.5).exp());
        }
        if inputs.moves {
            self.liquid += (target_liquid - self.liquid) * (1.0 - (-dt * 11.0).exp());
        }
        if !inputs.moves || (self.liquid - target_liquid).abs() < 0.004 {
            self.liquid = target_liquid;
        }
        self.tones_t = (self.tones_t + dt).min(TONES_S);
        self.page.step(inputs.page_light, inputs.scrolled, inputs.moves && !inputs.reduced_motion, dt);
        if self.veil_t < 1.0 {
            self.veil_t = (self.veil_t + dt / 0.2).min(1.0);
            let eased = rune::Easing::EASE_OUT.eval(self.veil_t);
            self.veil = self.veil_from + (target_veil - self.veil_from) * eased;
            if self.veil_t == 1.0 {
                self.veil = target_veil;
            }
        }
        // Slower than the start and stop of the song, so that no change of tempo shows as a jump.
        self.pace += (inputs.pace - self.pace) * (1.0 - (-dt * 0.7).exp());
        self.speed += (target_speed - self.speed) * (dt * 1.4).min(1.0);
        self.gain += (target_gain - self.gain) * (dt * 2.2).min(1.0);
        self.motion += (target_move - self.motion) * (dt * 1.6).min(1.0);
        if self.mix < 1.0 {
            self.mix = (self.mix + dt / 2.8).min(1.0);
        }
        // A surge only hurries the liquid along its way, so nothing in the picture ever jumps. It is as
        // strong in a window that is not in front, where the drift alone is slowed down.
        self.time += f64::from(dt * self.pace * 1.15 * self.speed + self.pulse.take_carried());

        let continuous = target_speed > 0.0;
        let mut settled = false;
        if !continuous {
            let speed_done = self.speed.abs() <= SETTLE_EPSILON;
            let gain_done = (self.gain - target_gain).abs() <= SETTLE_EPSILON;
            let move_done = (self.motion - target_move).abs() <= SETTLE_EPSILON;
            let liquid_done = self.liquid == target_liquid && self.look == look && self.tones_t >= TONES_S;
            if speed_done && gain_done && move_done && liquid_done && self.mix >= 1.0 && self.veil_t >= 1.0 && self.pulse.settled() {
                self.speed = 0.0;
                self.gain = target_gain;
                self.motion = target_move;
                self.mix = 1.0;
                settled = true;
            }
        }
        let after = (self.speed, self.gain, self.motion, self.mix, self.time, self.veil, self.liquid, self.look, self.tones_t);
        Step { continuous, settled, palette_changed, values_changed: before != after || palette_changed }
    }
}

pub(crate) fn inputs(ui: &Ui, focused: bool, reduced_motion: bool, idle: bool) -> Inputs {
    let playing = ui.player.snapshot.status == PlaybackStatus::Playing;
    let immersive = ui.now_playing_open();
    let pulse = &ui.feature::<AmbientState>().pulse;
    Inputs {
        playing,
        immersive,
        moving_background: ui.prefs.moving_background,
        reduced_motion,
        focused,
        idle,
        pace: if immersive { pulse.pace() } else { 1.0 },
        on_beat: immersive && pulse.on_beat(),
        moves: ui.moves(),
        field: field_colors(&ui.theme),
        tones: ui.theme.tones,
        page_light: ui.field_light(),
        scrolled: ui.scrolled.get(),
    }
}

pub(crate) fn playback_active(ui: &Ui) -> bool {
    ui.player.snapshot.status == PlaybackStatus::Playing
}

pub(crate) fn idle_since(started_at: std::time::Instant) -> bool {
    let idle_for = rune::last_input().map_or_else(|| started_at.elapsed(), |at| at.elapsed());
    idle_for >= std::time::Duration::from_secs(IDLE_SECONDS)
}

pub(crate) fn field_colors(theme: &Theme) -> FieldColors {
    theme.field.map(unit)
}

/// The field mixes encoded sRGB, as the WebGL shader does.
fn unit(c: Color) -> Vec3 {
    [c.r, c.g, c.b].map(rune::color::extended_srgb_encode)
}

fn lerp<const N: usize>(a: [f32; N], b: [f32; N], t: f32) -> [f32; N] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}
