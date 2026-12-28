//! The one drag slider behind seek and volume.
//!
//! Build it with a [`Live`] position and store that value in the screen or player state. Pointer
//! movement writes only `Live` values and calls [`Tx::live_only`], so scrubbing never re-runs a
//! view. Keyboard and assistive-technology changes use the same commit path as pointer release.
//!
//! ```rust,ignore
//! DragSlider::new("volume", &volume_live)
//!     .kind(SliderKind::Volume)
//!     .width(76.0)
//!     .on_change(|ui, v, _| ui.set_volume(f64::from(v)))
//!     .build()
//! ```

use std::cell::Cell;
use std::rc::Rc;

use cadence_ui::{Ui, tokens};
use rune::{Color, Cursor, Drag, El, Live, LiveText, Phase, Shadow, Tx, el, row};

use crate::{ControlRing, motion};

/// Which visual variant to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SliderKind {
    /// Player seek: 4 px track, 6 px on hover/focus, white 11 px knob while hot.
    Seek,
    /// Knobless volume: 6 px at rest, 8 px on hover/focus and 12 px while held.
    Volume,
}

/// Keyboard step semantics.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SliderStep {
    /// Arrow key step, normally `0.05`.
    pub arrow: f32,
    /// Page Up/Page Down step, normally `0.10`.
    pub page: f32,
}

impl Default for SliderStep {
    fn default() -> Self {
        Self { arrow: 0.05, page: 0.10 }
    }
}

/// Clamp a unit interval.
pub fn clamp01(value: f32) -> f32 {
    value.clamp(0.0, 1.0)
}

/// Apple's rubber-band curve. `overshoot` is in points, `dimension` caps the stretch (10 px in
/// Cadence), and `constant` is iOS's usual 0.55.
pub fn rubber_band(overshoot: f32, dimension: f32, constant: f32) -> f32 {
    if overshoot == 0.0 || dimension <= 0.0 || constant <= 0.0 {
        return 0.0;
    }
    let o = overshoot.abs();
    (overshoot.signum() * o * dimension * constant) / (dimension + constant * o)
}

/// `x` inside a rail `width` points wide to a clamped unit value. Exported for tests and for
/// callers that draw a custom rail.
pub fn value_from_x(x: f32, width: f32) -> f32 {
    if width <= 0.0 || !width.is_finite() { 0.0 } else { clamp01(x / width) }
}

/// How far `x` is past an end of the rail. Reduce Motion keeps the bar in place.
fn past_end(x: f32, width: f32, ui: &Ui) -> f32 {
    if ui.moves() { x.min(0.0) + (x - width).max(0.0) } else { 0.0 }
}

fn format_default(value: f32) -> String {
    format!("{}", (value * 100.0).round() as u32)
}

/// How a volume bar pulled past an end takes the speaker, the bar and the readout along: pushed
/// outwards at the quiet end, swelling at the loud one, settling on the UI spring.
#[derive(Clone)]
pub struct Stretch {
    pub push: Live<[f32; 2]>,
    pub swell: Live<f32>,
    pub bar_offset: Live<[f32; 2]>,
    pub bar_w_frac: Live<f32>,
    pub bar_h_frac: Live<f32>,
}

impl Default for Stretch {
    fn default() -> Self {
        Self {
            push: Live::new([0.0, 0.0]),
            swell: Live::new(1.0),
            bar_offset: Live::new([0.0, 0.0]),
            bar_w_frac: Live::new(1.0),
            bar_h_frac: Live::new(1.0),
        }
    }
}

impl Stretch {
    fn write(&self, stretch: f32, width: f32, settle: bool) {
        let push = [stretch.min(0.0), 0.0];
        let swell = 1.0 + 0.12 * (stretch / STRETCH_MAX).clamp(0.0, 1.0);
        let k = (stretch.abs() / STRETCH_MAX).min(1.0);
        let bar_offset = [stretch.min(0.0), 0.0];
        let bar_w_frac = 1.0 + stretch.abs() / width.max(1.0);
        let bar_h_frac = 1.0 - 0.2 * k;
        if settle {
            self.push.set(push);
            self.swell.set(swell);
            self.bar_offset.set(bar_offset);
            self.bar_w_frac.set(bar_w_frac);
            self.bar_h_frac.set(bar_h_frac);
        } else {
            self.push.snap(push);
            self.swell.snap(swell);
            self.bar_offset.snap(bar_offset);
            self.bar_w_frac.snap(bar_w_frac);
            self.bar_h_frac.snap(bar_h_frac);
        }
    }
}

/// The furthest the volume bar stretches past an end, in points.
const STRETCH_MAX: f32 = 10.0;
/// The volume bar's full grabbed height, before the stretch scales it.
const BAR_H: f32 = 12.0;

type Change = Rc<dyn Fn(&mut Ui, f32, &mut Tx)>;
type ValueText = Rc<dyn Fn(f32) -> String>;

/// The slider's painted state. Volume keeps one of these in `PlayerUi` so a view rebuild (a
/// volume echo, a panel remount) cannot reset the bar's height, stretch or readout mid-drag.
#[derive(Clone)]
pub struct SliderVisuals {
    seek_bg: Live<[f32; 4]>,
    fill_rect: Live<[f32; 4]>,
    knob_rect: Live<[f32; 4]>,
    bar_rect: Live<[f32; 4]>,
    bar_fill: Live<Color>,
    fill_color: Live<Color>,
    fill_offset: Live<[f32; 2]>,
    tip_offset: Live<[f32; 2]>,
    tip_opacity: Live<f32>,
    tip_scale: Live<f32>,
    tip_y: Live<[f32; 2]>,
    tip_text: LiveText,
    value_text: Option<ValueText>,
    stretch: Stretch,
    hover: Rc<Cell<bool>>,
    focus: Rc<Cell<bool>>,
    held: Rc<Cell<bool>>,
    tip_focus: Rc<Cell<bool>>,
    tip_shown: Rc<Cell<bool>>,
    overshoot: Rc<Cell<f32>>,
    last_width: Rc<Cell<f32>>,
    last_hit_h: Rc<Cell<f32>>,
}

impl Default for SliderVisuals {
    fn default() -> Self {
        Self::new()
    }
}

impl SliderVisuals {
    pub fn new() -> Self {
        Self {
            seek_bg: Live::new([0.0, 0.0, 1.0, 1.0]),
            fill_rect: Live::new([0.0, 0.0, 0.0, 1.0]),
            knob_rect: Live::new([0.0, 0.0, 11.0, 11.0]),
            bar_rect: Live::new([0.0, 3.0, 1.0, 6.0]),
            bar_fill: Live::new(Color::WHITE.alpha(0.2)),
            fill_color: Live::new(Color::WHITE.alpha(0.82)),
            fill_offset: Live::new([0.0, 0.0]),
            tip_offset: Live::new([0.0, 0.0]),
            tip_opacity: Live::new(0.0),
            tip_scale: Live::new(0.92),
            tip_y: Live::new([0.0, 3.0]),
            tip_text: LiveText::new("0"),
            value_text: None,
            stretch: Stretch::default(),
            hover: Rc::new(Cell::new(false)),
            focus: Rc::new(Cell::new(false)),
            held: Rc::new(Cell::new(false)),
            tip_focus: Rc::new(Cell::new(false)),
            tip_shown: Rc::new(Cell::new(false)),
            overshoot: Rc::new(Cell::new(0.0)),
            last_width: Rc::new(Cell::new(0.0)),
            last_hit_h: Rc::new(Cell::new(0.0)),
        }
    }

    fn text(&self, value: f32) -> String {
        self.value_text.as_ref().map_or_else(|| format_default(value), |f| f(value))
    }

    fn write_tip(&self, value: f32) {
        self.tip_text.set_instant(self.text(value));
    }

    fn write_seek(&self, width: f32, hit_h: f32, track_h: f32, value: f32) {
        let y = (hit_h - track_h) / 2.0;
        self.seek_bg.snap([0.0, y, width, track_h]);
        self.fill_rect.snap([0.0, y, width * value, track_h]);
        self.knob_rect.snap([width * value - 5.5, (hit_h - 11.0) / 2.0, 11.0, 11.0]);
    }

    /// Volume bar geometry for a drag or a release. The bar's height eases on its bound tween;
    /// the stretch and readout snap under the pointer and settle on the UI spring on release.
    fn write_volume(&self, width: f32, base_h: f32, value: f32, overshoot: f32, settle: bool) {
        let stretch = rubber_band(overshoot, STRETCH_MAX, 0.55);
        let sx = 1.0 + stretch.abs() / width.max(1.0);
        self.bar_rect.set([0.0, (BAR_H - base_h) / 2.0, width, base_h]);
        let fill = [(value - 1.0) * width * sx, 0.0];
        if settle {
            self.fill_offset.set(fill);
        } else {
            self.fill_offset.snap(fill);
        }
        let tip = [width * value + stretch, 0.0];
        if settle {
            self.tip_offset.set(tip);
        } else {
            self.tip_offset.snap(tip);
        }
        self.stretch.write(stretch, width, settle);
        self.overshoot.set(overshoot);
        self.write_tip(value);
    }

    /// A rebuild while the bar is already drawn: keep any settle in flight, update what the
    /// current value and state ask for.
    fn write_volume_keep(&self, width: f32, base_h: f32, value: f32, overshoot: f32) {
        let stretch = rubber_band(overshoot, STRETCH_MAX, 0.55);
        let sx = 1.0 + stretch.abs() / width.max(1.0);
        self.bar_rect.set([0.0, (BAR_H - base_h) / 2.0, width, base_h]);
        self.fill_offset.set([(value - 1.0) * width * sx, 0.0]);
        self.tip_offset.set([width * value + stretch, 0.0]);
        self.stretch.write(stretch, width, true);
        self.write_tip(value);
    }

    fn write_volume_now(&self, width: f32, base_h: f32, value: f32, overshoot: f32) {
        let stretch = rubber_band(overshoot, STRETCH_MAX, 0.55);
        let sx = 1.0 + stretch.abs() / width.max(1.0);
        self.bar_rect.snap([0.0, (BAR_H - base_h) / 2.0, width, base_h]);
        self.fill_offset.snap([(value - 1.0) * width * sx, 0.0]);
        self.tip_offset.snap([width * value + stretch, 0.0]);
        self.stretch.write(stretch, width, false);
        self.overshoot.set(overshoot);
        self.write_tip(value);
    }

    fn sync_volume_chrome(&self, snap: bool) {
        let held = self.held.get();
        let fill = if held { Color::WHITE.alpha(0.24) } else { Color::WHITE.alpha(0.2) };
        let color = if held { Color::WHITE } else { Color::WHITE.alpha(0.82) };
        let shown = held || self.tip_focus.get() || self.tip_shown.get();
        let tip = if shown { 1.0 } else { 0.0 };
        let (scale, y) = if shown { (1.0, [0.0, 0.0]) } else { (0.92, [0.0, 3.0]) };
        if snap {
            self.bar_fill.snap(fill);
            self.fill_color.snap(color);
            self.tip_opacity.snap(tip);
            self.tip_scale.snap(scale);
            self.tip_y.snap(y);
        } else {
            self.bar_fill.set(fill);
            self.fill_color.set(color);
            self.tip_opacity.set(tip);
            self.tip_scale.set(scale);
            self.tip_y.set(y);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare(
        &mut self,
        kind: SliderKind,
        value: f32,
        width: f32,
        hit_h: f32,
        rest_h: f32,
        hover_h: f32,
        held_h: f32,
        value_text: Option<ValueText>,
        stretch: &Stretch,
    ) {
        self.value_text = value_text;
        self.stretch = stretch.clone();
        let geometry_changed = (self.last_width.get() - width).abs() > 0.01 || (self.last_hit_h.get() - hit_h).abs() > 0.01;
        self.last_width.set(width);
        self.last_hit_h.set(hit_h);
        if kind == SliderKind::Volume {
            let held = self.held.get();
            let hot = self.hover.get() || self.focus.get();
            let h = if held {
                held_h
            } else if hot {
                hover_h
            } else {
                rest_h
            };
            let overshoot = if held { self.overshoot.get() } else { 0.0 };
            if geometry_changed {
                self.write_volume_now(width, h, value, overshoot);
                self.sync_volume_chrome(true);
            } else {
                self.write_volume_keep(width, h, value, overshoot);
                self.sync_volume_chrome(false);
            }
        } else {
            let h = if self.hover.get() || self.focus.get() || self.held.get() { hover_h } else { rest_h };
            self.write_seek(width, hit_h, h, value);
            self.write_tip(value);
        }
    }
}

/// Builder for the drag slider. See the module example.
pub struct DragSlider {
    key: String,
    position: Live<f32>,
    kind: SliderKind,
    width: f32,
    label: String,
    disabled: bool,
    accent: Color,
    step: SliderStep,
    change: Option<Change>,
    commit: Option<Change>,
    value_text: Option<ValueText>,
    stretch: Stretch,
    visuals: Option<SliderVisuals>,
}

impl DragSlider {
    /// Start a slider bound to `position` (`0.0..=1.0`).
    pub fn new(key: impl Into<String>, position: &Live<f32>) -> Self {
        Self {
            key: key.into(),
            position: position.clone(),
            kind: SliderKind::Seek,
            width: 160.0,
            label: "Slider".into(),
            disabled: false,
            accent: cadence_ui::Theme::default().acc,
            step: SliderStep::default(),
            change: None,
            commit: None,
            value_text: None,
            stretch: Stretch::default(),
            visuals: None,
        }
    }

    /// Select seek or volume geometry.
    pub fn kind(mut self, kind: SliderKind) -> Self {
        self.kind = kind;
        self
    }
    /// Rail width in points. Volume is 76 in the React player.
    pub fn width(mut self, width: f32) -> Self {
        self.width = width.max(1.0);
        self
    }
    /// Accessible name.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }
    /// Dim and disable interaction.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Fill colour. Pass `ui.accent()` for seek; volume normally uses near-white.
    pub fn accent(mut self, color: Color) -> Self {
        self.accent = color;
        self
    }
    /// Keyboard step sizes.
    pub fn step(mut self, step: SliderStep) -> Self {
        self.step = step;
        self
    }
    /// Called continuously while dragging, and once for keyboard/AT changes.
    ///
    /// The handler should send the value onward; visual state belongs in the slider's `Live`
    /// values. Mutating `Ui` here defeats `Tx::live_only` and makes scrubbing rebuild the view.
    pub fn on_change(mut self, f: impl Fn(&mut Ui, f32, &mut Tx) + 'static) -> Self {
        self.change = Some(Rc::new(f));
        self
    }
    /// Called once when a drag ends. Cancellation restores the pre-drag value and does not commit.
    pub fn on_commit(mut self, f: impl Fn(&mut Ui, f32, &mut Tx) + 'static) -> Self {
        self.commit = Some(Rc::new(f));
        self
    }
    /// Formats the accessibility value and the small volume readout (`"62"` in React).
    pub fn value_text(mut self, f: impl Fn(f32) -> String + 'static) -> Self {
        self.value_text = Some(Rc::new(f));
        self
    }

    /// Where a volume bar says how far it is stretched, for the speaker beside it.
    pub fn stretch(mut self, stretch: &Stretch) -> Self {
        self.stretch = stretch.clone();
        self
    }

    /// Keep this slider's painted state across view rebuilds. Volume stores one in `PlayerUi`.
    pub fn visuals(mut self, visuals: &SliderVisuals) -> Self {
        self.visuals = Some(visuals.clone());
        self
    }

    /// Build the element. Keep the key stable across frames.
    pub fn build(self) -> El {
        let t = tokens();
        let width = self.width;
        let value = clamp01(self.position.get());
        let is_volume = self.kind == SliderKind::Volume;
        let hit_h = if is_volume { 24.0 } else { 20.0 };
        let rest_h = if is_volume { 6.0 } else { 4.0 };
        let hover_h = if is_volume { 8.0 } else { 6.0 };
        let held_h = if is_volume { 12.0 } else { 6.0 };
        let mut visuals = self.visuals.unwrap_or_default();
        visuals.prepare(self.kind, value, width, hit_h, rest_h, hover_h, held_h, self.value_text.clone(), &self.stretch);
        let pos = self.position.clone();
        let step = self.step;
        let label = self.label.clone();
        let disabled = self.disabled;
        let change = self.change.clone();
        let commit = self.commit.clone();
        let current_text = visuals.text(value);

        let track_fill = if is_volume { Color::WHITE.alpha(0.82) } else { self.accent };
        let track_bg = if is_volume { Color::WHITE.alpha(0.2) } else { Color::WHITE.alpha(0.13) };

        let write_current = {
            let visuals = visuals.clone();
            let pos = pos.clone();
            move |settle_visual: bool| {
                let v = clamp01(pos.get());
                if is_volume {
                    let held = visuals.held.get();
                    let h = if held {
                        held_h
                    } else if visuals.hover.get() || visuals.focus.get() {
                        hover_h
                    } else {
                        rest_h
                    };
                    let overshoot = if held { visuals.overshoot.get() } else { 0.0 };
                    visuals.write_volume(width, h, v, overshoot, settle_visual);
                    visuals.sync_volume_chrome(false);
                } else {
                    let h = if visuals.hover.get() || visuals.focus.get() || visuals.held.get() { hover_h } else { rest_h };
                    visuals.write_seek(width, hit_h, h, v);
                }
            }
        };

        let write_hover = write_current.clone();
        let write_focus = write_current.clone();
        let write_key = write_current.clone();
        let write_limit = write_current.clone();
        let write_set = write_current.clone();
        let pos_key = pos.clone();
        let pos_step = pos.clone();
        let pos_limit = pos.clone();
        let pos_set = pos.clone();
        let change_step = change.clone();
        let change_limit = change.clone();
        let change_set = change.clone();
        let change_drag = change.clone();

        let knob = if is_volume {
            el().key("knob").size(0.0, 0.0).opacity(0.0).a11y_hidden()
        } else {
            el().key("knob")
                .live_rect(&visuals.knob_rect)
                .radius(5.5)
                .fill(Color::WHITE)
                .shadow(1.0, 4.0, Color::BLACK.alpha(0.5))
                .group_opacity(0.0, 1.0)
                .a11y_hidden()
        };
        let tip = if is_volume {
            // Centred on the end of the fill, whatever the number's width.
            row()
                .key("tip-pos")
                .absolute(-30.0, -22.0)
                .w(60.0)
                .justify_center()
                .live_offset(visuals.tip_offset.smooth(motion::SPRING_UI))
                .child(
                    row()
                        .key("tip")
                        .min_w(30.0)
                        .px(7.0)
                        .h(20.0)
                        .radius(7.0)
                        .center()
                        .fill(rune::oklcha(0.27, 0.006, 285.0, 0.92))
                        .box_shadow(Shadow { x: 0.0, y: 0.0, blur: 0.0, spread: 1.0, color: Color::WHITE.alpha(0.08), inset: false })
                        .box_shadow(Shadow { x: 0.0, y: 6.0, blur: 16.0, spread: -6.0, color: Color::BLACK.alpha(0.6), inset: false })
                        .shadow_outside()
                        .child(
                            rune::text(current_text.clone())
                                .key("tip-text")
                                .live_text_reflow(&visuals.tip_text)
                                .font(cadence_ui::tokens::font::tabular(cadence_ui::tokens::font::caption(650.0)))
                                .color(t.t1)
                                .single_line(),
                        )
                        .origin(0.5, 1.0)
                        .live_offset(visuals.tip_y.smooth_with(rune::Anim::new(rune::Curve::tween(0.16, motion::EASE_OUT))))
                        .live_scale(visuals.tip_scale.smooth_with(rune::Anim::new(rune::Curve::tween(0.16, motion::EASE_OUT))))
                        .live_opacity(visuals.tip_opacity.smooth_with(motion::FADE)),
                )
        } else {
            el().key("tip-pos").size(0.0, 0.0).a11y_hidden()
        };

        let body = if is_volume {
            // `live_w_frac`/`live_h_frac` scale only their own element, never its descendants,
            // so the bar and the fill carry the same fractions and the fill offset scales with
            // them to keep the fill's right edge on the value.
            let bar = el()
                .key("vol-bar")
                .size(width, BAR_H)
                .absolute(0.0, 0.0)
                .origin(0.0, 0.5)
                .live_rect(visuals.bar_rect.smooth_with(rune::Anim::new(rune::Curve::tween(0.16, motion::EASE_OUT))))
                .live_w_frac(visuals.stretch.bar_w_frac.smooth(motion::SPRING_UI))
                .live_h_frac(visuals.stretch.bar_h_frac.smooth(motion::SPRING_UI))
                .radius(6.0)
                .clip_rounded(6.0)
                // A window that was covered for a while forgets bound colours; these lie below them.
                .fill(track_bg)
                .live_fill(&visuals.bar_fill)
                .a11y_hidden()
                .child(
                    el().key("vol-fill")
                        .size(width, BAR_H)
                        .origin(0.0, 0.5)
                        .live_offset(visuals.fill_offset.smooth(motion::SPRING_UI))
                        .live_w_frac(visuals.stretch.bar_w_frac.smooth(motion::SPRING_UI))
                        .live_h_frac(visuals.stretch.bar_h_frac.smooth(motion::SPRING_UI))
                        .fill(track_fill)
                        .live_fill(&visuals.fill_color),
                );
            el().key("vol-stretch")
                .size(width, BAR_H)
                .absolute(0.0, (hit_h - BAR_H) / 2.0)
                .origin(0.0, 0.5)
                .live_offset(visuals.stretch.bar_offset.smooth(motion::SPRING_UI))
                .child(bar)
        } else {
            el().key("seek-parts")
                .size(width, hit_h)
                .a11y_hidden()
                .child(el().key("track").live_rect(&visuals.seek_bg).radius(3.0).fill(track_bg))
                .child(el().key("fill").live_rect(&visuals.fill_rect).radius(3.0).fill(track_fill))
        };

        let hover = {
            let visuals = visuals.clone();
            move |inside: bool, tx: &mut Tx| {
                visuals.hover.set(inside);
                write_hover(true);
                tx.live_only();
            }
        };
        let focus = {
            let visuals = visuals.clone();
            move |focused: bool, tx: &mut Tx| {
                visuals.focus.set(focused);
                if is_volume {
                    visuals.tip_focus.set(focused && tx.focus_visible());
                    if !focused {
                        visuals.tip_shown.set(false);
                    }
                    write_focus(true);
                    if visuals.held.get() || visuals.tip_focus.get() || visuals.tip_shown.get() {
                        visuals.tip_opacity.snap(1.0);
                        visuals.tip_scale.snap(1.0);
                        visuals.tip_y.snap([0.0, 0.0]);
                    } else {
                        visuals.tip_opacity.set(0.0);
                    }
                } else {
                    write_focus(true);
                }
                tx.live_only();
            }
        };
        let step_ui = {
            let visuals = visuals.clone();
            move |ui: &mut Ui, steps: i32, tx: &mut Tx| {
                let amount = if steps.abs() >= 10 { step.page * steps.signum() as f32 } else { step.arrow * steps as f32 };
                let next = clamp01(pos_step.get() + amount);
                pos_step.snap(next);
                if is_volume {
                    visuals.tip_shown.set(true);
                }
                write_key(false);
                if is_volume {
                    visuals.tip_opacity.snap(1.0);
                    visuals.tip_scale.snap(1.0);
                    visuals.tip_y.snap([0.0, 0.0]);
                }
                if let Some(change) = &change_step {
                    change(ui, next, tx);
                }
                tx.live_only();
            }
        };
        let step_limit_ui = {
            let visuals = visuals.clone();
            move |ui: &mut Ui, end: bool, tx: &mut Tx| {
                let next = if end { 1.0 } else { 0.0 };
                pos_limit.snap(next);
                if is_volume {
                    visuals.tip_shown.set(true);
                }
                write_limit(false);
                if is_volume {
                    visuals.tip_opacity.snap(1.0);
                    visuals.tip_scale.snap(1.0);
                    visuals.tip_y.snap([0.0, 0.0]);
                }
                if let Some(change) = &change_limit {
                    change(ui, next, tx);
                }
                tx.live_only();
            }
        };
        let set_value_ui = move |ui: &mut Ui, next: f64, tx: &mut Tx| {
            let next = clamp01(next as f32);
            pos_set.snap(next);
            write_set(false);
            if let Some(change) = &change_set {
                change(ui, next, tx);
            }
            tx.live_only();
        };
        let drag_ui = {
            let visuals = visuals.clone();
            move |ui: &mut Ui, d: &mut Drag, tx: &mut Tx| {
                if disabled {
                    return;
                }
                match d.phase {
                    Phase::Down => {
                        d.data = pos_key.get();
                        visuals.held.set(true);
                        visuals.tip_focus.set(false);
                        visuals.tip_shown.set(false);
                        let raw = d.x;
                        let next = value_from_x(raw, width);
                        pos_key.snap(next);
                        if is_volume {
                            let overshoot = past_end(raw, width, ui);
                            visuals.overshoot.set(overshoot);
                            visuals.write_volume(width, held_h, next, overshoot, false);
                            visuals.sync_volume_chrome(false);
                        } else {
                            visuals.write_seek(width, hit_h, hover_h, next);
                        }
                        if let Some(change) = &change_drag {
                            change(ui, next, tx);
                        }
                        tx.live_only();
                    }
                    Phase::Move => {
                        let raw = d.x;
                        let next = value_from_x(raw, width);
                        pos_key.snap(next);
                        if is_volume {
                            let overshoot = past_end(raw, width, ui);
                            visuals.overshoot.set(overshoot);
                            visuals.write_volume(width, held_h, next, overshoot, false);
                            visuals.sync_volume_chrome(false);
                        } else {
                            visuals.write_seek(width, hit_h, hover_h, next);
                        }
                        if let Some(change) = &change_drag {
                            change(ui, next, tx);
                        }
                        tx.live_only();
                    }
                    Phase::Up => {
                        visuals.held.set(false);
                        visuals.overshoot.set(0.0);
                        let h = if visuals.hover.get() || visuals.focus.get() { hover_h } else { rest_h };
                        if d.cancelled() {
                            pos_key.snap(d.data);
                            let v = clamp01(d.data);
                            if is_volume {
                                visuals.write_volume(width, h, v, 0.0, true);
                            } else {
                                visuals.write_seek(width, hit_h, rest_h, v);
                            }
                        } else {
                            let next = value_from_x(d.x, width);
                            pos_key.snap(next);
                            if is_volume {
                                visuals.write_volume(width, h, next, 0.0, true);
                            } else {
                                visuals.write_seek(width, hit_h, rest_h, next);
                            }
                            if let Some(commit) = &commit {
                                commit(ui, next, tx);
                            }
                        }
                        if is_volume {
                            visuals.sync_volume_chrome(false);
                        }
                        tx.live_only();
                    }
                }
            }
        };

        el().key(self.key)
            .role("slider")
            .label(label)
            .range_value(f64::from(value), 0.0, 1.0)
            .live_range_value(&pos)
            .range_step(f64::from(step.arrow))
            .disabled(disabled)
            .focusable(!disabled)
            .cursor(if disabled { Cursor::Default } else { Cursor::Pointer })
            .hover_group()
            .size(width, hit_h)
            .control_ring(!disabled, 2.0, 2.0, t.focus_ring)
            .on_hover_change(move |_ui: &mut Ui, inside: bool, tx: &mut Tx| hover(inside, tx))
            .on_focus_change(move |_ui: &mut Ui, focused: bool, tx: &mut Tx| focus(focused, tx))
            .on_step(step_ui)
            .on_step_limit(step_limit_ui)
            .on_set_value(set_value_ui)
            .on_drag(drag_ui)
            .child(body)
            .child(knob)
            .child(tip)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_math_clamps() {
        assert_eq!(value_from_x(-1.0, 100.0), 0.0);
        assert_eq!(value_from_x(50.0, 100.0), 0.5);
        assert_eq!(value_from_x(101.0, 100.0), 1.0);
        assert_eq!(value_from_x(1.0, 0.0), 0.0);
    }

    #[test]
    fn rubber_band_caps_asymptotically() {
        assert_eq!(rubber_band(0.0, 10.0, 0.55), 0.0);
        assert!(rubber_band(1000.0, 10.0, 0.55) < 10.0);
        assert!(rubber_band(-5.0, 10.0, 0.55) < 0.0);
    }

    #[test]
    fn rubber_band_direction_and_small_input() {
        let one = rubber_band(1.0, 10.0, 0.55);
        assert!(one > 0.0 && one < 1.0);
        assert_eq!(rubber_band(-1.0, 10.0, 0.55), -one);
    }
}
