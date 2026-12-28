//! Live lyrics in the side panel, and Now Playing over the whole window.
//!
//! [`load`] finds the playing track's lyrics, [`layout`] shapes them once per width, [`stage`] moves
//! them from one clock, and [`view`] draws them. Lyrics are looked up, laid out and moved only
//! while one of the two places shows them.

mod layout;
mod load;
mod now_playing;
mod stage;
#[cfg(test)]
mod tests;
mod view;

use std::time::Duration;

use cadence_lyrics::timing::LyricEnergy;
use cadence_protocol::{FftFrame, PlaybackStatus};
use cadence_ui::prefs::NowPlayingStyle;
use cadence_ui::{Listener, PanelTab, Ui};
use rune::{Cx, El, Live, Tx, WakeKey};

use crate::load::TrackLyrics;
pub use crate::now_playing::now_playing;

/// One laid-out line's motion state, for the frame-exact parity harness.
#[doc(hidden)]
pub struct ParityLine {
    pub index: usize,
    pub em: f32,
    pub scale: f32,
    pub active: bool,
    pub sung: bool,
    /// Which word unit each glyph belongs to, in the timeline's target order.
    pub word_of_glyph: Vec<usize>,
}

/// The lyric playhead position (song ms, after the user's offset), for the parity harness.
#[doc(hidden)]
pub fn parity_position(ui: &Ui, now_playing: bool) -> Option<f64> {
    let skin = if now_playing { Skin::NowPlaying } else { Skin::Panel };
    let lyrics = ui.feature::<Lyrics>();
    let stage = lyrics.place(skin).stage.borrow();
    stage.as_ref().and_then(Stage::position)
}

/// The lines currently laid out in one place, with their active/sung state, for the parity
/// harness. Returns nothing while nothing has been laid out yet.
#[doc(hidden)]
pub fn parity_lines(ui: &Ui, now_playing: bool) -> Vec<ParityLine> {
    let skin = if now_playing { Skin::NowPlaying } else { Skin::Panel };
    let lyrics = ui.feature::<Lyrics>();
    let place = lyrics.place(skin);
    let stage = place.stage.borrow();
    let Some(stage) = stage.as_ref() else { return Vec::new() };
    stage
        .layouts
        .iter()
        .enumerate()
        .map(|(index, layout)| ParityLine {
            index,
            em: stage.key.size,
            scale: stage.lives[index].scale.get(),
            active: index as isize == stage.active,
            sung: stage.sung_line(index).is_some(),
            word_of_glyph: (0..layout.glyphs.len()).map(|glyph| layout.word_of_glyph(glyph)).collect(),
        })
        .collect()
}
use crate::stage::{Scroll, Skin, Stage};
use crate::view::Place;

const LYRICS_WAKE: WakeKey = WakeKey::new(0x6c79_7269_6373_0001);

struct Lyrics {
    track: TrackLyrics,
    hide: bool,
    capture: bool,
    matte: bool,
    electron_place: bool,
    panel: Place,
    now_playing: Place,
    energy: LyricEnergy,
    /// Delayed FFT frames waiting for their audible speaker timestamp (`frame.at_ms <= wall_ms`).
    /// When the last spectrum frame used was heard.
    heard_at: f64,
    /// The seek revision and lyrics revision the energy was last reset for.
    last_seek: u64,
    last_revision: u64,
    /// The menu of Now Playing's styles is open.
    pub(crate) styles_open: bool,
    pub(crate) melting: now_playing::melt::Melting,
    /// The style the lyrics were last set in.
    style: NowPlayingStyle,
    /// When the current lyric lookup started, for the 350 ms delay before "Finding lyrics…".
    loading_since: Option<f64>,
    loading_opacity: Live<f32>,
}

impl Lyrics {
    fn place(&self, skin: Skin) -> &Place {
        match skin {
            Skin::Panel => &self.panel,
            Skin::NowPlaying => &self.now_playing,
        }
    }

    fn place_mut(&mut self, skin: Skin) -> &mut Place {
        match skin {
            Skin::Panel => &mut self.panel,
            Skin::NowPlaying => &mut self.now_playing,
        }
    }
}

#[doc(hidden)]
pub fn parity_hide(ui: &mut Ui, hide: bool) {
    let lyrics = ui.feature_mut::<Lyrics>();
    lyrics.hide = hide;
    lyrics.matte = std::env::var("PARITY_MATTE").as_deref() == Ok("1");
}

/// Set the lyrics of Now Playing where the Electron app has them, and as large. The checks that
/// compare the two frame by frame are about how a line moves and lights up, not where it stands.
#[doc(hidden)]
pub fn parity_place(ui: &mut Ui) {
    ui.feature_mut::<Lyrics>().electron_place = true;
}

#[doc(hidden)]
pub fn parity_reset(ui: &mut Ui) {
    let lyrics = ui.feature_mut::<Lyrics>();
    lyrics.capture = true;
    lyrics.track = TrackLyrics::default();
    lyrics.loading_since = None;
    lyrics.loading_opacity.snap(0.0);
    lyrics.place_mut(Skin::Panel).restart();
    lyrics.place_mut(Skin::NowPlaying).restart();
}

pub fn install(ui: &mut Ui) {
    ui.install(Lyrics {
        track: TrackLyrics::default(),
        hide: false,
        capture: false,
        matte: false,
        electron_place: false,
        panel: Place::new(Skin::Panel),
        now_playing: Place::new(Skin::NowPlaying),
        energy: LyricEnergy::new(),
        heard_at: f64::NEG_INFINITY,
        last_seek: 0,
        last_revision: 0,
        styles_open: false,
        melting: Default::default(),
        style: NowPlayingStyle::default(),
        loading_since: None,
        loading_opacity: Live::new(0.0),
    });
    ui.hooks.poll.push(poll);
    ui.hooks.key.push(now_playing::key);
    ui.hooks.overlays.push(now_playing::overlay);
}

/// Lyrics, filling the side panel under its tabs.
pub fn lyrics_panel(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    view::lyrics_view(ui, cx, Skin::Panel)
}

/// Where lyrics are on screen, if anywhere. Never in both places.
fn shown(ui: &Ui) -> Option<Skin> {
    if ui.now_playing_open() {
        (ui.panel() != Some(PanelTab::Queue) && ui.now_playing_lyrics()).then_some(Skin::NowPlaying)
    } else {
        (ui.panel() == Some(PanelTab::Lyrics)).then_some(Skin::Panel)
    }
}

/// One frame of lyrics, or none: everything rests while they are hidden or the song is paused.
fn poll(ui: &mut Ui, now: f64, tx: &mut Tx) -> bool {
    let (open, style) = (ui.now_playing_open(), ui.prefs.now_playing_style);
    now_playing::melt::follow(ui, tx);
    {
        let lyrics = ui.feature_mut::<Lyrics>();
        lyrics.styles_open &= open;
        if std::mem::replace(&mut lyrics.style, style) != style {
            // Another style sets the lines anew, already at the one being sung.
            lyrics.now_playing.restart();
            lyrics.now_playing.stage.get_mut().take();
        }
    }
    let skin = shown(ui);
    for other in [Skin::Panel, Skin::NowPlaying] {
        let place = ui.feature_mut::<Lyrics>().place_mut(other);
        let open = skin == Some(other);
        if open && !place.open {
            place.restart();
        }
        place.open = open;
    }
    let Some(skin) = skin.filter(|_| tx.window_visible()) else {
        tx.cancel_wake(LYRICS_WAKE);
        ui.listen(Listener::Words, false);
        return false;
    };
    let mut redraw = load::follow_track(ui);
    if redraw && ui.moves() {
        // Nobody pressed anything, so say that the new cover and the waiting label may fade in.
        tx.animated();
    }
    let loading_wake = {
        let lyrics = ui.feature_mut::<Lyrics>();
        if lyrics.track.is_empty() && lyrics.track.loading {
            let since = *lyrics.loading_since.get_or_insert(now);
            let elapsed = (now - since).max(0.0);
            let (opacity, next) = if elapsed < 0.35 {
                (0.0, Some(0.35 - elapsed))
            } else if elapsed >= 0.51 {
                (1.0, None)
            } else {
                // CSS `ease-out`: cubic-bezier(0, 0, 0.58, 1) over 160 ms.
                let t = ((elapsed - 0.35) / 0.16).clamp(0.0, 1.0);
                (css_ease_out(t) as f32, Some(0.0))
            };
            lyrics.loading_opacity.snap(opacity);
            next
        } else {
            lyrics.loading_since = None;
            lyrics.loading_opacity.snap(0.0);
            None
        }
    };

    let clock = ui.player.clock;
    let (accent, moves, wall_ms) = (ui.theme.acc, ui.moves(), ui.wall_ms(now));
    {
        let lyrics = ui.feature_mut::<Lyrics>();
        let revision = lyrics.track.revision;
        if !clock.playing || lyrics.last_seek != clock.seek_revision || lyrics.last_revision != revision {
            lyrics.energy.reset();
            lyrics.heard_at = f64::NEG_INFINITY;
            lyrics.last_seek = clock.seek_revision;
            lyrics.last_revision = revision;
            ui.skip_frames(Listener::Words);
        }
    }
    let wants_energy = clock.playing && listening(ui) && {
        let lyrics = ui.feature::<Lyrics>();
        lyrics.track.word_timed && lyrics.place(skin).stage.borrow().as_ref().is_some_and(|stage| !stage.key.reduced)
    };
    ui.listen(Listener::Words, wants_energy);
    let energy = if wants_energy { hear(ui, now * 1000.0, wall_ms) } else { 0.0 };

    let (wake, seeked, gliding) = {
        let lyrics = ui.feature_mut::<Lyrics>();
        let (revision, offset_ms, synced) = (lyrics.track.revision, lyrics.track.offset_ms, !lyrics.track.lines.is_empty());
        let place = lyrics.place_mut(skin);
        redraw |= std::mem::take(&mut place.let_go);
        // The view has the font context and window size. Its first layout samples
        // this poll's clock and mounts the reading anchor for the same commit.
        place.now = now;
        let step = match place.stage.get_mut() {
            Some(stage) if stage.key.revision == revision => stage.advance(now, wall_ms, &clock, offset_ms, energy, accent),
            _ => {
                if place.stage.get_mut().take().is_some() {
                    place.restart();
                }
                if synced {
                    tx.scroll_key_to(view::READING_START, 0.0);
                    tx.wake_after_key(LYRICS_WAKE, Duration::ZERO);
                    return true;
                } else if let Some(delay) = loading_wake {
                    tx.wake_after_key(LYRICS_WAKE, Duration::from_secs_f64(delay));
                }
                return redraw;
            }
        };
        redraw |= step.redraw || step.relight;
        if let Some(how) = step.scroll {
            redraw |= place.follow(tx, now, if moves { how } else { Scroll::Jump });
        }
        let browsing = !place.following;
        if let Some(stage) = place.stage.get_mut() {
            stage.set_browsing(browsing, now, accent);
        }
        place.recenter(tx);
        let gliding = place.tick(now);
        (step.wake, step.seeked, gliding)
    };
    if seeked {
        ui.feature_mut::<Lyrics>().energy.reset();
        ui.skip_frames(Listener::Words);
    }
    match if gliding { Some(0.0) } else { wake } {
        Some(seconds) => tx.wake_after_key(LYRICS_WAKE, Duration::from_secs_f64(seconds)),
        None => tx.cancel_wake(LYRICS_WAKE),
    }
    redraw
}

/// CSS `ease-out`: `cubic-bezier(0, 0, 0.58, 1)`.
fn css_ease_out(x: f64) -> f64 {
    let mut t = x;
    for _ in 0..6 {
        let u = 1.0 - t;
        let bx = 3.0 * u * t * t * 0.58 + t * t * t;
        let dx = 3.0 * u * u * 0.0 + 6.0 * u * t * 0.58 + 3.0 * t * t * (1.0 - 0.58);
        if dx.abs() < 1e-6 {
            break;
        }
        t = (t - (bx - x) / dx).clamp(0.0, 1.0);
    }
    let u = 1.0 - t;
    3.0 * u * t * t + t * t * t
}

/// The spectrum is this device's own, so it says nothing about a song a phone is playing.
fn listening(ui: &Ui) -> bool {
    ui.player.snapshot.status == PlaybackStatus::Playing && !ui.player.phone_owns_playback()
}

/// Local audio is analysed more often than the glow needs, and it is tuned to frames this far apart.
const WORD_FRAMES_MS: f64 = 44.0;

/// How loud the voice is at `time_ms`, 0 to 1. Takes frames right as they become audible, so vocal
/// glow aligns with speaker output even on Bluetooth.
fn hear(ui: &mut Ui, time_ms: f64, wall_ms: f64) -> f64 {
    // A timestamp far from `wall_ms` is on another clock, so there is nothing to wait for.
    let due = |frame: &FftFrame| {
        let ahead_ms = frame.at_ms - wall_ms;
        ahead_ms <= 0.0 || ahead_ms > 1500.0
    };
    while let Some(frame) = ui.next_frame(Listener::Words, due) {
        let lyrics = ui.feature_mut::<Lyrics>();
        if (0.0..WORD_FRAMES_MS).contains(&(frame.at_ms - lyrics.heard_at)) {
            continue;
        }
        lyrics.heard_at = frame.at_ms;
        lyrics.energy.sample(&frame.bands, time_ms);
    }
    ui.feature::<Lyrics>().energy.read(time_ms)
}
