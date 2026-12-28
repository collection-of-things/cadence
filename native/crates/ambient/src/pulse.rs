//! How the liquid follows a song: it drifts at the song's tempo, and every beat of that tempo pushes it on
//! along its way.
//!
//! The pushes come from a steady clock, [`BeatFinder`], and not from the sounds: as evenly as someone
//! nods, whether or not something was struck, and all about equally hard. While there is no clear
//! rhythm, or none yet, it only drifts.

use std::sync::Arc;

use cadence_ui::{Listener, Ui};

use crate::beat::{BeatFinder, Grid};
use crate::guide::{Guide, Known};
use crate::memory::Memory;

/// How fast the hardest beat makes the liquid flow at its height, on top of its drift and in the
/// same measure, in which a drift without a tempo is a little above one.
const FASTEST: f32 = 4.2;
/// Seconds in which a push takes hold, and in which it wears off again.
const ATTACK_S: f32 = 0.066;
const LASTING_S: f32 = 0.12;
/// Seconds in which the light that opened with a surge settles again. Longer, or it would flicker.
const SETTLE_S: f32 = 0.26;
/// What a beat gives for the surge to be 1 at its height.
const PUSH: f32 = 2.13;
/// Where the clock is set right, the next push still keeps this share of a beat from the last one.
const ROOM: f64 = 0.6;
/// A beat that is only known this long after it was due does not push any more.
const LATE_MS: f64 = 45.0;
/// A frame takes this long from here to the screen.
const LEAD_MS: f64 = 25.0;
/// How long before a push the field is drawn at its full rate, so that the push is seen at once.
const READY_MS: f64 = 45.0;
/// Beats are heard this much after where they are said to lie, until it is known better, and at most.
const HEARD_LATE_MS: f64 = 50.0;
const HEARD_LATE_MOST_MS: f64 = 120.0;
/// Quieter than this in every band is no sound yet, in dB.
const SILENT_DB: f32 = -70.0;
/// The steps that the motion is worked out in, in seconds.
const STEP_S: f32 = 0.004;

/// A beat that pushes, or has pushed.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Push {
    pub(crate) at_ms: f64,
    pub(crate) strength: f32,
    period_ms: f64,
}

#[derive(Default)]
pub(crate) struct Pulse {
    finder: BeatFinder,
    pub(crate) memory: Memory,
    pub(crate) ahead: Option<crate::ahead::Ahead>,
    /// What pushes while something was looked up about the song.
    guide: Guide,
    known: Option<Arc<Known>>,
    /// How much later than [`HEARD_LATE_MS`] beats are heard here.
    later_ms: f64,
    /// How often the finder had changed its mind when it was last asked.
    changes: u32,
    /// The song that is listened to, and the last jump in it.
    song: Option<Arc<str>>,
    seek_revision: u64,
    collecting: bool,
    listening: bool,
    generation: Option<i64>,
    wall_ms: f64,
    last: Option<Push>,
    /// What drives the liquid, and how fast it flows for it, from 0 to about 1.
    push: f32,
    surge: f32,
    /// How far the light has opened for it, 0 to about 1.
    glow: f32,
    /// How far the surges have carried it since it was drawn.
    carried: f32,
    pub(crate) pushes: u64,
    /// When the newest sound that is known of is heard.
    pub(crate) newest_ms: f64,
}

impl Pulse {
    /// Take in what was heard since the last time, and move on to now.
    pub(crate) fn listen(ui: &mut Ui, active: bool, wall_ms: f64) {
        let wanted = active && ui.now_playing_open();
        let generation = ui.player.snapshot.lease.as_ref().map(|lease| lease.generation_id);
        let song = ui.player.snapshot.current.as_ref().map(|item| item.queue_id.clone());
        // After Next, the end of the last song is still heard for a moment under the new one's name.
        let own = ui.player.snapshot.lease.as_ref().is_some_and(|lease| Some(&*lease.queue_id) == song.as_deref());
        let ahead = ui.feature::<crate::AmbientState>().pulse.ahead.as_ref();
        let track = ui.player.snapshot.current.as_ref().and_then(|item| {
            if let Some(ahead) = ahead
                && matches!(item.track.source, cadence_protocol::TrackSource::File { .. })
            {
                ahead.file_key.clone()
            } else {
                crate::ahead::key(&item.track, ui.player.snapshot.duration_ms)
            }
        });
        let known = ui
            .player
            .snapshot
            .current
            .as_ref()
            .and_then(|item| ahead?.online.known(&item.track, ui.player.snapshot.duration_ms, &ui.prefs));
        // A preview starts somewhere in the song.
        let whole =
            !ui.player.snapshot.current.as_ref().is_some_and(|item| crate::ahead::preview(&item.track, ui.player.snapshot.duration_ms));
        let clock = ui.player.clock;
        let seek_revision = clock.seek_revision;

        // On a stream the first available sound is the live tap. Learn its opening
        // even on the album page, but only move the field in Now Playing.
        // Some Apple intros take 18 s to lock. Allow another 14 s of stable
        // anchors for Memory to project the grid back, then stop listening.
        let opening = active
            && clock.position_at(wall_ms) < 36_000.0
            && ui
                .player
                .snapshot
                .current
                .as_ref()
                .is_some_and(|item| matches!(item.track.source, cadence_protocol::TrackSource::Provider { .. }))
            && track.as_ref().is_some_and(|id| ui.feature::<crate::AmbientState>().pulse.memory.beats(id, 0.0).is_none());
        let collect = wanted || opening;
        ui.listen(Listener::Field, collect);
        let pulse = &mut ui.feature_mut::<crate::AmbientState>().pulse;
        let resumed = collect && !pulse.collecting;
        pulse.collecting = collect;
        pulse.listening = wanted;
        if collect {
            let another = pulse.song != song || pulse.generation != generation;
            pulse.generation = generation;
            let jumped = pulse.seek_revision != seek_revision;
            if another {
                pulse.finder = BeatFinder::default();
                pulse.guide.forget();
                pulse.song = song;
            } else if jumped {
                pulse.finder.moved();
                pulse.guide.cut();
            } else if resumed {
                pulse.finder.cut();
                pulse.guide.cut();
            }
            pulse.finder.hint_ms = known.as_ref().map(|known| known.period_ms());
            pulse.known = known.filter(|_| own);
            if another || resumed || jumped {
                pulse.last = None;
            }
            pulse.seek_revision = seek_revision;
            if jumped && !another {
                ui.skip_frames(Listener::Field);
            }
            while let Some(frame) = ui.next_frame(Listener::Field, |_| true) {
                ui.feature_mut::<crate::AmbientState>().pulse.hear(frame.at_ms, &frame.bands);
            }
            if let Some(track) = track {
                // What is heard at a moment is at this place in the song then.
                ui.feature_mut::<crate::AmbientState>().pulse.remember(&track, wall_ms, clock.position_at(wall_ms));
            }
            ui.feature_mut::<crate::AmbientState>().pulse.follow(wall_ms - clock.position_at(wall_ms), whole);
        }
        ui.feature_mut::<crate::AmbientState>().pulse.advance(wall_ms);
    }

    fn hear(&mut self, at_ms: f64, bands: &[f32]) {
        self.newest_ms = at_ms;
        self.finder.hear(at_ms, bands);
        if bands.iter().any(|band| *band > SILENT_DB) {
            self.guide.sounds(at_ms);
        }
    }

    /// Go by what was looked up. The song's start is `origin_ms` on the wall clock.
    fn follow(&mut self, origin_ms: f64, whole: bool) {
        let late_ms = HEARD_LATE_MS + self.later_ms;
        if let Some(later_ms) = self.guide.follow(&self.finder, self.known.as_deref(), whole, origin_ms, late_ms) {
            // Slow, because the listening wavers too.
            self.later_ms = (self.later_ms + 0.0005 * later_ms).clamp(-HEARD_LATE_MS, HEARD_LATE_MOST_MS - HEARD_LATE_MS);
        }
    }

    /// Go by what is known of the song, and learn more of it. The song is at `place_ms` now.
    fn remember(&mut self, track: &Arc<str>, wall_ms: f64, place_ms: f64) {
        let changes = self.finder.changes();
        if std::mem::replace(&mut self.changes, changes) < changes {
            self.memory.forget(track);
        }
        let beats = self.memory.beats(track, place_ms).map(|grid| Grid { at_ms: grid.at_ms - place_ms + wall_ms, ..grid });
        self.finder.double = self.finder.double.or_else(|| self.memory.double(track));
        self.finder.remember(beats, self.memory.period_ms(track));
        if let (Some(known), Some(period_ms), Some(double)) = (&self.known, self.memory.period_ms(track), self.memory.double(track)) {
            self.guide.recall(known, if double { 0.5 * period_ms } else { period_ms });
        }
        if let Some(beat) = self.finder.sure() {
            let new = self.memory.period_ms(track).is_none();
            let learning = !self.listening && self.memory.beats(track, 0.0).is_none();
            self.memory.keep(track, Grid { at_ms: beat.at_ms - wall_ms + place_ms, ..beat }, self.finder.double.unwrap_or(false));
            if let Some(ahead) = &mut self.ahead {
                // The next poll closes the background tap once the opening is
                // known, so persist that evidence before the periodic save.
                ahead.save(&self.memory, new || learning && self.memory.beats(track, 0.0).is_some());
            }
        }
    }

    /// The tempo of the song that is on.
    pub(crate) fn tempo(&self) -> Option<f32> {
        self.guide.period_ms().map(|period_ms| (60_000.0 / period_ms) as f32).or_else(|| self.finder.tempo())
    }

    /// Whether there is a beat to follow.
    pub(crate) fn on_beat(&self) -> bool {
        self.tempo().is_some()
    }

    /// How fast the liquid drifts, 1 as without a song. A ballad drifts and a fast song visibly moves,
    /// and a tempo that is heard as twice what it is does not make it rush. Where there is no beat it
    /// goes a little with how loud the music is.
    pub(crate) fn pace(&self) -> f32 {
        // Fast pushes do not speed up the drift under them.
        let slower = if self.guide.quick() { 2.0 } else { 1.0 };
        let known = self.guide.period_ms().map(|period_ms| (60_000.0 / period_ms / slower) as f32);
        match self.finder.drift_tempo().or(known) {
            Some(bpm) => (0.88 * (bpm / 108.0).powf(0.55)).clamp(0.62, 1.22),
            None if self.listening => 1.0 + 0.35 * (self.finder.swell() / 8.0).clamp(-1.0, 1.0),
            None => 1.0,
        }
    }

    /// How fast the liquid flows for the beat, from 0 to about 1.
    pub(crate) fn surge(&self) -> f32 {
        self.surge
    }

    /// How far the light has opened for the beat, from 0 to about 1. It opens with the surge and takes
    /// longer to settle.
    pub(crate) fn glow(&self) -> f32 {
        self.glow
    }

    /// Whether sound arrives, in which the next beat may be.
    pub(crate) fn hears(&self) -> bool {
        self.wall_ms - self.newest_ms < 500.0
    }

    /// Whether nothing of the last beat is seen any more.
    pub(crate) fn settled(&self) -> bool {
        self.push.max(self.surge).max(self.glow) < 0.004
    }

    /// Whether it is seen to surge, or about to.
    pub(crate) fn surging(&self) -> bool {
        self.push.max(self.surge) > 0.04
            || self.listening && self.push_after(self.wall_ms + LEAD_MS).is_some_and(|push| push.at_ms < self.wall_ms + LEAD_MS + READY_MS)
    }

    /// The last beat that pushed.
    pub(crate) fn last(&self) -> Option<Push> {
        self.last
    }

    /// How far the surges carried the liquid since the last call, as seconds of its drift.
    pub(crate) fn take_carried(&mut self) -> f32 {
        std::mem::take(&mut self.carried)
    }

    fn advance(&mut self, wall_ms: f64) {
        let shown_ms = wall_ms + LEAD_MS;
        let mut at_ms = (std::mem::replace(&mut self.wall_ms, wall_ms) + LEAD_MS).clamp(shown_ms - 100.0, shown_ms);
        if self.listening {
            while let Some(push) = self.push_after(at_ms).filter(|push| push.at_ms <= shown_ms) {
                self.flow(push.at_ms - at_ms);
                self.pushed(push);
                at_ms = at_ms.max(push.at_ms);
            }
        }
        self.flow(shown_ms - at_ms);
    }

    /// The beat that pushes next.
    fn push_after(&self, at_ms: f64) -> Option<Push> {
        let from_ms = self.last.map_or(at_ms - LATE_MS, |last| (at_ms - LATE_MS).max(last.at_ms + ROOM * last.period_ms));
        let beat = if self.guide.runs() { self.guide.next(from_ms, self.finder.heard_ms()) } else { self.finder.next(from_ms) }?;
        Some(Push { at_ms: beat.at_ms, strength: self.finder.loudness(), period_ms: beat.period_ms })
    }

    fn pushed(&mut self, push: Push) {
        // Faster beats carry less distance each, so quick songs do not whip the fluid around.
        let give = (push.period_ms as f32 / 800.0).max(0.0).powf(0.55).clamp(0.58, 1.05);
        // Two pushes share the distance one used to carry.
        let doubled = self.finder.double == Some(true);
        let quick = if self.guide.runs() { self.guide.quick() || doubled && push.period_ms < 500.0 } else { doubled };
        let give = if quick { 0.5 * (push.period_ms as f32 / 400.0).powf(0.55).clamp(0.58, 1.05) } else { give };
        self.push += PUSH * push.strength * give;
        self.pushes += 1;
        self.guide.pushed(Grid { at_ms: push.at_ms, period_ms: push.period_ms });
        self.last = Some(push);
    }

    fn flow(&mut self, ms: f64) {
        let mut left_s = ms as f32 / 1000.0;
        while left_s > 0.0 && self.push + self.surge + self.glow > 0.0 {
            let step_s = left_s.min(STEP_S);
            self.push *= (-step_s / LASTING_S).exp();
            self.surge += (self.push - self.surge) * (1.0 - (-step_s / ATTACK_S).exp());
            self.glow = self.surge.max(self.glow * (-step_s / SETTLE_S).exp());
            self.carried += self.surge * FASTEST * step_s;
            left_s -= step_s;
            if self.push + self.surge + self.glow < 1e-3 {
                (self.push, self.surge, self.glow) = (0.0, 0.0, 0.0);
            }
        }
    }
}
