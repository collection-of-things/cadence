//! The engine's audio controls: fidelity mode, ReplayGain, the EQ and the output device.

use cadence_protocol::{EqBand, PlaybackCommand, PlaybackEngine, RouteId, Tri};
use cadence_ui::routes::{route_for_platform, route_label};
use cadence_ui::tokens::{font, radius};
use cadence_ui::{TimerKey, Ui, tokens};
use cadence_widgets::menu::menu_trigger;
use cadence_widgets::{Icon, MenuItem, MenuSpec, icon, motion, switch};
use rune::{Align, Color, Cursor, Drag, El, HasPopup, Live, LiveText, Orientation, Phase, Tx, col, el, row, text};

use crate::layout::{block, group, line, line_toned, setting, sub};
use crate::state::Settings;

const BANDS: usize = 8;
const FREQS: [f64; BANDS] = [60.0, 150.0, 400.0, 1000.0, 2400.0, 6000.0, 12_000.0, 15_000.0];
const MAX_DB: f32 = 12.0;
const STEP_DB: f32 = 0.5;
/// Page Up and Page Down, a tenth of the range to the nearest step.
const PAGE_STEPS: i32 = 5;
/// The engine rebuilds its filters for every change, so a drag sends its value once it rests.
const SEND: TimerKey = ("settings-eq", 0);
const SEND_AFTER: f64 = 0.15;

const RAIL_H: f32 = 104.0;
const RAIL_W: f32 = 5.0;
const HIT_W: f32 = 20.0;
const THUMB: f32 = 13.0;

/// A streaming service's own player bypasses these controls, and the first row says so.
pub fn audio(ui: &Ui) -> El {
    let provider = provider_engine_route(ui).map(|route| {
        setting("set-provider", route_label(route), Some(sub("Plays through its own player. These settings apply to local files.")), [])
    });
    group("Audio engine", provider.into_iter().chain(apple_lossless(ui)).chain([fidelity(ui), replay_gain(ui), eq(ui), device(ui)]))
}

/// The streaming route in use when it plays through its own player.
fn provider_engine_route(ui: &Ui) -> Option<RouteId> {
    let route = ui.player.active_route().or_else(|| route_for_platform(ui.player.platform))?;
    let engine = ui.player.capabilities_of(route).map(|c| c.playback.engine);
    (route != RouteId::Local && engine != Some(PlaybackEngine::NativePcm)).then_some(route)
}

/// Only on a Mac, where Apple's Music app can do the playing.
fn apple_lossless(ui: &Ui) -> Option<El> {
    let on = ui.backend().apple_lossless()?;
    let says = if on {
        "Plays through Apple's Music app, from the next song on. Music needs to be signed in, with Lossless on in its own settings."
    } else {
        "Off. Apple Music plays at up to 256 kbps AAC."
    };
    let control = switch(ui, "set-apple-lossless", on, "Apple Music lossless", move |ui, _| ui.set_apple_lossless(!on));
    Some(setting("set-row-apple-lossless", "Apple Music lossless", Some(sub(says)), [control]))
}

/// The switch shows the listener's choice and the line what the engine negotiated.
fn fidelity(ui: &Ui) -> El {
    let on = ui.player.snapshot.fidelity_mode.unwrap_or(false);
    let says = match (on, bypassed(ui)) {
        (false, _) => "Bypasses the EQ, ReplayGain and resampling where supported.",
        (true, true) => "At source rate with EQ and ReplayGain bypassed. System resampling may still apply.",
        (true, false) => "On: app processing bypass is unavailable for this output format.",
    };
    let control = switch(ui, "set-fidelity", on, "Fidelity mode", move |ui, _| {
        ui.send(PlaybackCommand::SetFidelityMode { enabled: !on });
    });
    setting("set-row-fidelity", "Fidelity mode", Some(sub(says)), [control])
}

fn replay_gain(ui: &Ui) -> El {
    let on = ui.player.snapshot.replay_gain.unwrap_or(false);
    let says = if on { "On. Applying per-track gain from file tags." } else { "Off. Tagged ReplayGain values are ignored." };
    let control = switch(ui, "set-replay-gain", on, "ReplayGain", move |ui, _| {
        ui.send(PlaybackCommand::SetReplayGain { enabled: !on });
    });
    setting("set-row-replay-gain", "ReplayGain", Some(sub(says)), [control])
}

fn bypassed(ui: &Ui) -> bool {
    ui.player.snapshot.output.as_ref().is_some_and(|o| o.fidelity_bypass)
}

// --- EQ -----------------------------------------------------------------------

/// One band on screen. A drag writes these and the view is left alone.
struct Band {
    gain: Live<f32>,
    fill: Live<[f32; 4]>,
    thumb: Live<[f32; 4]>,
    label: LiveText,
}

impl Band {
    fn new() -> Self {
        Self {
            gain: Live::new(0.0),
            fill: Live::new(fill_rect(0.0)),
            thumb: Live::new(thumb_rect(0.0)),
            label: LiveText::new(gain_label(0.0)),
        }
    }

    fn show(&self, db: f32) {
        self.gain.snap(db);
        self.fill.snap(fill_rect(db));
        self.thumb.snap(thumb_rect(db));
        self.label.set_instant(gain_label(db));
    }
}

pub struct Eq {
    bands: [Band; BANDS],
    /// A change waits to be sent.
    pending: bool,
}

impl Default for Eq {
    fn default() -> Self {
        Self { bands: std::array::from_fn(|_| Band::new()), pending: false }
    }
}

impl Eq {
    /// Show the bands last applied, unless newer ones are on their way.
    pub fn adopt(&self, applied: &[EqBand]) {
        if !self.pending {
            for (band, freq) in self.bands.iter().zip(FREQS) {
                band.show(applied.iter().find(|b| b.freq_hz == freq).map_or(0.0, |b| b.gain_db as f32));
            }
        }
    }

    #[cfg(test)]
    pub fn gain(&self, index: usize) -> f32 {
        self.bands[index].gain.get()
    }

    fn applied(&self) -> Vec<EqBand> {
        self.bands.iter().zip(FREQS).map(|(band, freq_hz)| EqBand { freq_hz, gain_db: f64::from(band.gain.get()) }).collect()
    }
}

/// How far up its rail a gain sits, 0 to 1.
fn level(db: f32) -> f32 {
    (db + MAX_DB) / (MAX_DB * 2.0)
}

/// From the 0 dB centre line to the gain.
fn fill_rect(db: f32) -> [f32; 4] {
    let (low, high) = (level(db).min(0.5), level(db).max(0.5));
    [(HIT_W - RAIL_W) / 2.0, (1.0 - high) * RAIL_H, RAIL_W, (high - low) * RAIL_H]
}

/// The thumb stays whole inside the rail's ends.
fn thumb_rect(db: f32) -> [f32; 4] {
    [(HIT_W - THUMB) / 2.0, (1.0 - level(db)) * (RAIL_H - THUMB), THUMB, THUMB]
}

/// The gain whose thumb is centred on `y`.
fn gain_at(y: f32) -> f32 {
    let level = 1.0 - (y - THUMB / 2.0) / (RAIL_H - THUMB);
    level * MAX_DB * 2.0 - MAX_DB
}

fn freq_label(hz: f64) -> String {
    if hz >= 1000.0 { format!("{}k", hz / 1000.0) } else { hz.to_string() }
}

fn gain_label(db: f32) -> String {
    if db > 0.0 { format!("+{db:.1}") } else { format!("{db:.1}") }
}

fn set_gain(ui: &mut Ui, index: usize, db: f32, tx: &mut Tx) {
    tx.live_only();
    let db = ((db / STEP_DB).round() * STEP_DB).clamp(-MAX_DB, MAX_DB);
    let eq = &mut ui.feature_mut::<Settings>().eq;
    if eq.bands[index].gain.get() == db {
        return;
    }
    eq.bands[index].show(db);
    eq.pending = true;
    ui.after(tx, SEND, SEND_AFTER, |ui, _| {
        let eq = &mut ui.feature_mut::<Settings>().eq;
        eq.pending = false;
        let bands = eq.applied();
        ui.set_eq(bands);
        false
    });
}

fn flatten(ui: &mut Ui) {
    ui.cancel(SEND);
    let eq = &mut ui.feature_mut::<Settings>().eq;
    eq.pending = false;
    eq.adopt(&[]);
    ui.set_eq(Vec::new());
}

fn eq(ui: &Ui) -> El {
    let t = tokens();
    let route = ui.player.active_route();
    let support = route.and_then(|r| ui.player.capabilities_of(r)).map_or(Tri::Unknown, |c| c.audio.eq);
    let bypass = bypassed(ui);
    let dimmed = bypass || (route.is_some() && support != Tri::Yes);
    let says = match (dimmed, bypass, support) {
        (false, ..) => "Parametric bands in the audio graph.",
        (_, true, _) => "Bypassed while fidelity mode is on.",
        (_, _, Tri::No) => "The active route cannot apply EQ.",
        _ => "The active route has not confirmed EQ support.",
    };
    let flat = el().key("set-eq-flat").role("button").label("Flat").h(24.0).px(10.0).radius(12.0).center().child(
        text("Flat")
            .key("label")
            .font(font::caption(650.0))
            .color(if dimmed { t.t3 } else { t.on_media_2 })
            .group_color(Color::WHITE)
            .single_line(),
    );
    let flat = if dimmed {
        flat.border(1.0, t.well_hi).disabled(true)
    } else {
        flat.fill(Color::WHITE.alpha(0.1))
            .hover_group()
            .hover_fill(Color::WHITE.alpha(0.18))
            .hover_motion(rune::Anim::INSTANT, rune::Anim::INSTANT)
            .focusable(true)
            .cursor(Cursor::Pointer)
            .press_scale(0.96)
            .press_motion(motion::PRESS, motion::PRESS)
            .focus_ring(2.0, 2.0, t.focus_ring)
            .on_press(|ui: &mut Ui, _: &mut Tx| flatten(ui))
    };
    let state = &ui.feature::<Settings>().eq;
    let bands = state.bands.iter().enumerate().map(|(i, band)| eq_band(i, band, ui.accent(), dimmed));
    block("set-row-eq")
        .role("group")
        .label("Engine EQ")
        .child(line_toned("Engine EQ", Some(sub(says)), [flat], if dimmed { t.t3 } else { t.t1 }))
        .child(row().key("bands").w_full().gap(4.0).mt(12.0).children(bands))
}

fn eq_band(index: usize, band: &Band, accent: Color, disabled: bool) -> El {
    let t = tokens();
    let name = freq_label(FREQS[index]);
    let micro = font::tabular(font::micro(400.0));
    let gain = band.gain.get();
    let rail = [(HIT_W - RAIL_W) / 2.0, 0.0];
    let slider = el()
        .key(format!("set-eq-{name}"))
        .role("slider")
        .label(format!("EQ {name} Hz"))
        .orientation(Orientation::Vertical)
        .range_value(f64::from(gain), f64::from(-MAX_DB), f64::from(MAX_DB))
        .range_step(f64::from(STEP_DB))
        .live_range_value(&band.gain)
        .size(HIT_W, RAIL_H)
        .child(
            el().key("rail")
                .size(RAIL_W, RAIL_H)
                .absolute(rail[0], rail[1])
                .radius(3.0)
                .fill(Color::WHITE.alpha(0.14))
                .opacity(if disabled { 0.4 } else { 1.0 })
                .a11y_hidden(),
        )
        .child(el().key("fill").live_rect(&band.fill).fill(accent).opacity(if disabled { 0.4 } else { 1.0 }).a11y_hidden())
        .child(
            el().key("thumb")
                .live_rect(&band.thumb)
                .radius(THUMB / 2.0)
                .fill(Color::WHITE)
                .shadow(1.0, 5.0, Color::BLACK.alpha(0.5))
                .a11y_hidden(),
        );
    let slider = if disabled {
        slider.opacity(0.45).disabled(true)
    } else {
        slider
            .focusable(true)
            .cursor(Cursor::Pointer)
            .radius(4.0)
            .focus_ring(2.0, 2.0, t.focus_ring)
            .on_drag(move |ui: &mut Ui, drag: &mut Drag, tx: &mut Tx| drag_band(ui, index, drag, tx))
            .on_step(move |ui: &mut Ui, steps, tx| {
                let steps = if steps.abs() >= 10 { steps.signum() * PAGE_STEPS } else { steps };
                let db = ui.feature::<Settings>().eq.bands[index].gain.get();
                set_gain(ui, index, db + steps as f32 * STEP_DB, tx);
            })
            .on_step_limit(move |ui: &mut Ui, top, tx| set_gain(ui, index, if top { MAX_DB } else { -MAX_DB }, tx))
            .on_set_value(move |ui: &mut Ui, db, tx| set_gain(ui, index, db as f32, tx))
    };
    col()
        .key(format!("band-{name}"))
        .grow(1.0)
        .min_w(0.0)
        .items_center()
        .gap(6.0)
        .child(
            text(gain_label(gain))
                .key("gain")
                .live_text(&band.label)
                .w(40.0)
                .align(Align::Center)
                .font(micro)
                .color(t.t3)
                .single_line()
                .a11y_hidden(),
        )
        .child(slider)
        .child(text(name).key("freq").font(micro).color(t.t3).single_line())
}

/// A press on the thumb keeps its grip on it; one on the rail brings the thumb there.
fn drag_band(ui: &mut Ui, index: usize, drag: &mut Drag, tx: &mut Tx) {
    let centre = {
        let [_, y, _, h] = ui.feature::<Settings>().eq.bands[index].thumb.get();
        y + h / 2.0
    };
    match drag.phase {
        Phase::Down => {
            let offset = drag.y - centre;
            drag.data = if offset.abs() <= THUMB / 2.0 { offset } else { 0.0 };
        }
        Phase::Move => {}
        Phase::Up => {
            tx.live_only();
            return;
        }
    }
    set_gain(ui, index, gain_at(drag.y - drag.data), tx);
}

// --- output device --------------------------------------------------------------

fn device(ui: &Ui) -> El {
    let t = tokens();
    let current = ui.player.snapshot.output.as_ref().map(|o| o.device_name.as_str()).filter(|name| !name.is_empty());
    let devices = &ui.feature::<Settings>().devices;
    let pick = |label: &str, name: Option<&str>, on: bool| {
        let name = name.map(str::to_owned);
        MenuItem::new(label).checked(on).on_select(move |ui, _| ui.set_device(name.clone()))
    };
    let mut menu = MenuSpec::new().item(pick("System default", None, current.is_none()));
    let mut shown = "System default".to_owned();
    if let Some(name) = current.filter(|name| devices.iter().all(|d| d.name != *name)) {
        menu.push(pick(name, Some(name), true));
        shown = name.to_owned();
    }
    for device in devices {
        let marked = device.is_default && !device.name.to_lowercase().contains("default");
        let label = if marked { format!("{} (default)", device.name) } else { device.name.clone() };
        let on = current == Some(device.name.as_str());
        menu.push(pick(&label, Some(&device.name), on));
        if on {
            shown = label;
        }
    }
    let trigger = row()
        .key("set-device")
        .role("combobox")
        .label("Output device")
        .a11y_value(shown.clone())
        .has_popup(HasPopup::Menu)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .w_full()
        .mt(10.0)
        .pl(12.0)
        .pr(10.0)
        .py(8.0)
        .gap(10.0)
        .center_y()
        .radius(radius::SM)
        .fill(t.well)
        .hover_fill(Color::WHITE.alpha(0.07))
        .hover_motion(rune::Anim::INSTANT, rune::Anim::INSTANT)
        .focus_ring(2.0, 2.0, t.focus_ring)
        .child(text(shown).key("name").font(font::small(400.0)).color(t.t1).grow(1.0).shrink().truncate())
        .child(icon(Icon::ChevronDown, 12.0, t.t3));
    let says = current.unwrap_or("No output reported yet.");
    block("set-row-device").child(line("Output device", Some(sub(says)), [])).child(menu_trigger("set-device", trigger, menu))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bands_are_named_as_before() {
        assert_eq!(FREQS.map(freq_label), ["60", "150", "400", "1k", "2.4k", "6k", "12k", "15k"]);
        assert_eq!([3.0, 0.0, -4.5].map(gain_label), ["+3.0", "0.0", "-4.5"]);
    }

    #[test]
    fn the_rail_maps_both_ways() {
        for db in [-12.0, -4.5, 0.0, 6.0, 12.0] {
            let [_, y, _, h] = thumb_rect(db);
            assert!((gain_at(y + h / 2.0) - db).abs() < 0.001);
            assert!(y >= 0.0 && y + h <= RAIL_H);
        }
        assert_eq!(fill_rect(0.0)[3], 0.0);
        assert_eq!(fill_rect(12.0), [7.5, 0.0, 5.0, 52.0]);
        assert_eq!(fill_rect(-12.0), [7.5, 52.0, 5.0, 52.0]);
    }
}
