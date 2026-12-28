//! Keeps the time of the song that is playing, as someone who nods along does.
//!
//! [`Hearing`] says for every moment how likely a beat falls there, and how likely a head nods on it. This lays
//! an even grid over the last seconds of that, at every likely tempo and every place, with a nod on every
//! beat, every second or every third, and takes up the one that explains them best.
//! From then on it is a clock: it runs on by itself through fills, breakdowns and held notes, and what
//! is heard only moves it a little. No single sound can make it beat. Music that nobody would nod to gives
//! no grid.
//!
//! Everything is in milliseconds on one clock, the one of [`cadence_protocol::FftFrame::at_ms`].

use std::collections::VecDeque;

#[path = "feel.rs"]
mod feel;

use crate::hearing::{BANDS, Hearing, LATE_MS, STEP_MS};

/// How much is remembered, in steps, and how fast it counts less.
const SPAN: usize = 800;
const FADE_MS: f64 = 7000.0;
/// The same when only small corrections are looked for, so that a band that speeds up is followed.
const NEAR_FADE_MS: f64 = 4000.0;
/// How much of what it is off by is put right at once.
const FOLLOW: f64 = 0.25;
/// The same where other beats close by are taken up.
const GLIDE: f64 = 0.15;
/// The grid is compared with what was heard this often.
const LOOK_MS: f64 = 240.0;
/// Beats a minute that are looked for, and how many tempos are tried between them.
const SLOWEST: f64 = 47.0;
const FASTEST: f64 = 215.0;
const TEMPOS: usize = 190;
/// A fast song is nodded to on every second beat, and one in three on every first. Every beat of a tempo
/// below the first number is nodded on, and none of one above the second; the same for each third beat.
const EVERY: (f64, f64) = (132.0, 152.0);
const THIRDS: (f64, f64) = (175.0, 140.0);
/// What a count costs that its tempo speaks against.
const UNLIKELY: f32 = 5.0;
/// What the starts of bars count beside the beats.
const BARS: f32 = 1.0;
/// What the network adds to the odds, because it was taught to rather say one too many.
const EAGER: f32 = 0.5;
/// One moment does not say more than this for or against a beat.
const MOST: f32 = 3.0;
/// A grid is taken up when it explains what was heard this much better than no beat at all, and than any
/// other grid.
const CLEAR: f32 = 9.0;
const BETTER: f32 = 3.0;
/// What a grid still has to explain to be put right by what is heard.
const NEAR: f32 = 4.0;
/// Another grid takes over only when it has been this much better for this many looks.
const FAR_BETTER: f32 = 9.0;
const PATIENCE: u32 = 8;
/// The same for the same beats counted twice or half as fast, which happens once in a song at most.
const RECOUNT: u32 = 12;
/// How long it runs on without being heard, for each point its grid once was clear, and at most.
const TRUST_MS: f64 = 900.0;
const LONGEST_MS: f64 = 30_000.0;
/// For so many steps a song is only looked through for the tempo it is known to have.
const KNOWN_STEPS: usize = 450;
/// The clock runs on when the sound was missed for less than this.
const MISSED_MS: f64 = 2500.0;
/// How clear a grid has to be to be remembered.
const SURE: f32 = 8.0;
/// How clear a remembered grid counts, and how long after a start it may still be taken up.
const REMEMBERED: f32 = 8.0;
const NEW_STEPS: usize = 40;
/// What it takes to lean towards a place for the beats of a tempo that is known otherwise.
const LEAN_STEPS: usize = 60;
const LEAN: f32 = 3.0;
const LEAN_BETTER: f32 = 1.5;
/// How far beyond what was heard beats are foretold.
const UNHEARD_MS: f64 = 300.0;

/// Beats at even distances.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Grid {
    /// Any one beat.
    pub at_ms: f64,
    pub period_ms: f64,
}

impl Grid {
    /// The grid with so many beats for each of these.
    fn split(&self, count: u8) -> Self {
        Self { period_ms: self.period_ms / f64::from(count), ..*self }
    }

    /// How far a moment is from the nearest beat, in milliseconds.
    pub(crate) fn off(&self, at_ms: f64) -> f64 {
        let beats = (at_ms - self.at_ms) / self.period_ms;
        (beats - beats.round()) * self.period_ms
    }

    fn after(&self, at_ms: f64) -> f64 {
        self.at_ms + (((at_ms - self.at_ms) / self.period_ms).floor() + 1.0) * self.period_ms
    }

    /// The same beats, counted from the one nearest to a moment.
    pub(crate) fn near(&self, at_ms: f64) -> Self {
        Self { at_ms: at_ms - self.off(at_ms), ..*self }
    }

    fn same(&self, other: &Self, at_ms: f64) -> bool {
        (self.period_ms / other.period_ms).ln().abs() < 0.04 && other.off(self.near(at_ms).at_ms).abs() < 0.13 * self.period_ms
    }
}

/// What may be the beat.
#[derive(Clone, Copy, Debug)]
struct Guess {
    grid: Grid,
    count: u8,
    fit: f32,
}

/// What it costs to nod on every so many beats of a tempo. `None` when nobody does.
fn cost(bpm: f64, count: u8) -> Option<f32> {
    let past = |(from, to): (f64, f64)| ((bpm - from) / (to - from)).clamp(0.0, 1.0) as f32;
    match count {
        1 => (bpm < EVERY.1).then(|| UNLIKELY * past(EVERY)),
        2 => (bpm > 94.0).then(|| UNLIKELY * (1.0 - past(EVERY))),
        _ => (bpm > THIRDS.1).then(|| UNLIKELY * (0.4 + 0.6 * past(THIRDS))),
    }
}

#[derive(Debug)]
pub struct BeatFinder {
    hearing: Hearing,
    feel: feel::Feel,
    pub(crate) double: Option<bool>,
    bands: [f32; BANDS],
    heard_ms: f64,
    /// The next step of the network, and what it said so far, oldest first.
    step_ms: f64,
    nods: VecDeque<f32>,
    beats: VecDeque<f32>,
    bars: VecDeque<f32>,
    looked_ms: f64,
    grid: Option<Grid>,
    /// How far the beats that push are still from it, after it was put right.
    owed_ms: f64,
    /// How many beats there are to a nod.
    count: u8,
    /// Whether that is only remembered and was not heard yet since, and how far apart the beats of this song are
    /// known to be.
    remembered: bool,
    known_ms: Option<f64>,
    /// The same as someone else says, who may count it twice or half as fast.
    pub(crate) hint_ms: Option<f64>,
    /// How often a grid that was heard turned out to be wrong.
    changes: u32,
    /// Whether it was once counted twice or half as fast as at first.
    recounted: bool,
    /// How clear the grid was at its best, and when it was heard last.
    clear: f32,
    backed_ms: f64,
    /// Another grid that may be the right one, and for how many looks it has been.
    rival: Option<Grid>,
    rivalled: u32,
    /// How loud it is, over some seconds, how loud this song usually is, and for how much of it that is known.
    level: f32,
    usual_level: f32,
    levelled_ms: f64,
}

impl Default for BeatFinder {
    fn default() -> Self {
        Self {
            hearing: Hearing::default(),
            feel: feel::Feel::default(),
            double: None,
            bands: [-100.0; BANDS],
            heard_ms: f64::NEG_INFINITY,
            step_ms: 0.0,
            nods: VecDeque::with_capacity(SPAN),
            beats: VecDeque::with_capacity(SPAN),
            bars: VecDeque::with_capacity(SPAN),
            looked_ms: 0.0,
            grid: None,
            owed_ms: 0.0,
            count: 1,
            remembered: false,
            known_ms: None,
            hint_ms: None,
            changes: 0,
            recounted: false,
            clear: 0.0,
            backed_ms: 0.0,
            rival: None,
            rivalled: 0,
            level: -100.0,
            usual_level: -100.0,
            levelled_ms: 0.0,
        }
    }
}

impl BeatFinder {
    /// Take in one frame of 48 bands in dB. Frames come in order.
    pub fn hear(&mut self, at_ms: f64, bands: &[f32]) {
        let gap = at_ms - self.heard_ms;
        let Ok(bands) = <&[f32; BANDS]>::try_from(bands) else { return };
        if gap <= 0.0 || bands.iter().any(|band| !band.is_finite()) {
            return;
        }
        if gap > 600.0 && gap < MISSED_MS && self.grid.is_some() {
            // The song went on meanwhile and the clock with it. Nothing speaks for or against a beat there.
            while self.step_ms <= at_ms {
                self.say([0.0; 3]);
            }
            self.bands = *bands;
        } else if gap > 600.0 {
            // Nothing is known yet, or no more.
            self.cut();
            (self.bands, self.heard_ms) = (*bands, at_ms);
            (self.step_ms, self.looked_ms, self.backed_ms) = (at_ms, at_ms, at_ms);
            return;
        }
        while self.step_ms <= at_ms {
            let share = (1.0 - (at_ms - self.step_ms) / gap) as f32;
            let between = std::array::from_fn(|band| self.bands[band] + (bands[band] - self.bands[band]) * share);
            if self.double.is_none() {
                self.feel.hear(&between);
            }
            let said = self.hearing.hear(&between);
            self.say(said.map(|said| (said - EAGER).clamp(-MOST, MOST)));
        }
        self.weigh(bands, gap);
        (self.bands, self.heard_ms) = (*bands, at_ms);
        if at_ms - self.looked_ms >= LOOK_MS {
            self.looked_ms = at_ms;
            self.look();
        }
    }

    /// Keep what one step says for a nod, a beat and the start of a bar.
    fn say(&mut self, said: [f32; 3]) {
        for (kept, said) in [&mut self.nods, &mut self.beats, &mut self.bars].into_iter().zip(said) {
            if kept.len() == SPAN {
                kept.pop_front();
            }
            kept.push_back(said);
        }
        self.step_ms += STEP_MS;
    }

    fn weigh(&mut self, bands: &[f32; BANDS], gap: f64) {
        let level = 10.0 * (bands.iter().map(|band| 10.0_f32.powf(band / 10.0)).sum::<f32>() / BANDS as f32).max(1e-10).log10();
        // Slow, so that no beat is stronger than the one before.
        self.level = if self.levelled_ms == 0.0 { level } else { self.level + (level - self.level) * (gap / 2500.0).min(1.0) as f32 };
        // Long enough for a verse and a chorus to be told apart, and it forgets a quiet start.
        self.levelled_ms = (self.levelled_ms + gap).min(45_000.0);
        self.usual_level += (self.level - self.usual_level) * (gap / self.levelled_ms) as f32;
    }

    /// The moment that the newest nod speaks of.
    fn newest_ms(&self) -> f64 {
        self.step_ms - STEP_MS - LATE_MS
    }

    /// How much better a grid of nods explains what was heard than no beat at all.
    fn fit(&self, grid: &Grid, count: u8, fade_ms: f64) -> f32 {
        self.lie(&self.nods, grid, fade_ms) + self.lie(&self.beats, &grid.split(count), fade_ms)
    }

    /// How well the bars go with that: some of the nods start one, and always the same ones.
    fn bars(&self, grid: &Grid, count: u8) -> f32 {
        let start = |nods: u8| {
            let bar =
                move |nod: u8| Grid { at_ms: grid.at_ms + f64::from(nod) * grid.period_ms, period_ms: f64::from(nods) * grid.period_ms };
            (0..nods).map(move |nod| self.lie(&self.bars, &bar(nod), FADE_MS))
        };
        // Bars of three and four beats, and of six in two halves.
        let bars: &[u8] = if count == 1 { &[4, 3] } else { &[2, 1] };
        BARS * bars.iter().flat_map(|nods| start(*nods)).fold(0.0, f32::max)
    }

    /// All that speaks for a grid.
    fn worth(&self, grid: &Grid, count: u8) -> Option<f32> {
        let cost = cost(60_000.0 / grid.split(count).period_ms, count)?;
        Some(self.fit(grid, count, FADE_MS) + self.bars(grid, count) - cost)
    }

    /// How well a grid lies on what the network said.
    fn lie(&self, said: &VecDeque<f32>, grid: &Grid, fade_ms: f64) -> f32 {
        let newest_ms = self.newest_ms();
        let mut back = (newest_ms - grid.at_ms).rem_euclid(grid.period_ms) / STEP_MS;
        let period = grid.period_ms / STEP_MS;
        let last = said.len() as f64 - 2.0;
        let fade = (-grid.period_ms / fade_ms).exp() as f32;
        let mut counts = (-back * STEP_MS / fade_ms).exp() as f32;
        let mut sum = 0.0;
        while back <= last {
            let newer = said.len() - 1 - back as usize;
            let part = back.fract() as f32;
            sum += counts * (said[newer] * (1.0 - part) + said[newer - 1] * part);
            back += period;
            counts *= fade;
        }
        sum
    }

    /// The best nods for a tempo of beats, for each way to count them, and how good they are.
    fn place(&self, beat_ms: f64) -> impl Iterator<Item = Guess> {
        let newest_ms = self.newest_ms();
        let places = (beat_ms / STEP_MS) as usize;
        let place = |place: usize| newest_ms - place as f64 * beat_ms / places as f64;
        let fits: Vec<f32> = (0..places).map(|i| self.lie(&self.beats, &Grid { at_ms: place(i), period_ms: beat_ms }, FADE_MS)).collect();
        let best = (0..places).max_by(|a, b| fits[*a].total_cmp(&fits[*b])).unwrap_or(0);
        // What falls between the beats may be mistaken for them.
        let between = (best + places / 2) % places;
        let at = [best, between].map(place);
        let heard = fits[best] > 0.0;
        (1..=3_u8).filter(move |_| heard).filter_map(move |count| {
            let period_ms = beat_ms * f64::from(count);
            let grids =
                at.into_iter().flat_map(|at_ms| (0..count).map(move |beat| Grid { at_ms: at_ms - f64::from(beat) * beat_ms, period_ms }));
            let guesses = grids.filter_map(|grid| Some(Guess { grid, count, fit: self.worth(&grid, count)? }));
            guesses.max_by(|a, b| a.fit.total_cmp(&b.fit))
        })
    }

    /// The best grid close to one.
    fn refine(&self, grid: Grid, count: u8, wide: f64, fade_ms: f64) -> (Grid, f32) {
        // Turned about the middle of what counts, so that tempo and place do not pull at each other.
        let middle_ms = self.newest_ms() - (self.nods.len() as f64 * STEP_MS / 2.0).min(fade_ms * 0.7);
        let mut best = (grid.near(middle_ms), 0.0);
        best.1 = self.fit(&best.0, count, fade_ms);
        let (mut turn, mut shift) = (0.012 * wide, 0.05 * wide * grid.period_ms / f64::from(count));
        for _ in 0..6 {
            let from = best.0;
            for (turns, shifts) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0), (-1.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (1.0, -1.0)] {
                let tried = Grid { at_ms: from.at_ms + shifts * shift, period_ms: from.period_ms * (1.0 + turns * turn) };
                let fit = self.fit(&tried, count, fade_ms);
                if fit > best.1 {
                    best = (tried, fit);
                }
            }
            (turn, shift) = (turn * 0.6, shift * 0.6);
        }
        best
    }

    fn look(&mut self) {
        let now_ms = self.newest_ms();
        self.owed_ms *= 1.0 - GLIDE;
        // A song does not change how it is counted, so for a while only the known tempo is looked for.
        let known_ms = self.known_ms.filter(|_| self.nods.len() < KNOWN_STEPS);
        let tempos = (0..TEMPOS).map(|i| 60_000.0 / (SLOWEST * (FASTEST / SLOWEST).powf(i as f64 / (TEMPOS - 1) as f64)));
        let hint_ms = self.hint_ms.filter(|_| known_ms.is_none() && self.nods.len() < KNOWN_STEPS);
        let known = |guess: &Guess| {
            let goes = |period_ms: f64| (guess.grid.period_ms / period_ms).ln().abs() < 0.02;
            known_ms.is_none_or(goes) && hint_ms.is_none_or(|hint_ms| [0.5, 1.0, 2.0].iter().any(|times| goes(hint_ms * times)))
        };
        let tried: Vec<Guess> = tempos.flat_map(|beat_ms| self.place(beat_ms)).filter(known).collect();
        let Some(&Guess { grid: best, count, fit }) = tried.iter().max_by(|a, b| a.fit.total_cmp(&b.fit)) else { return };
        let best = self.refine(best, count, 1.0, FADE_MS).0;
        let fit = self.worth(&best, count).unwrap_or(fit);
        let next = tried.iter().filter(|other| !other.grid.same(&best, now_ms)).map(|other| other.fit).fold(0.0, f32::max);
        let clear = fit > if known_ms.or(hint_ms).is_some() { 0.6 * CLEAR } else { CLEAR } && fit - next > BETTER;
        let again = self.rival.is_some_and(|rival| rival.same(&best, now_ms));
        let Some(grid) = self.grid else {
            self.rivalled = if clear && again { self.rivalled + 1 } else { 0 };
            self.rival = clear.then_some(best);
            if self.rivalled >= 1 {
                self.take(best, count, fit);
            }
            return;
        };
        let (near, near_fit) = self.refine(grid, self.count, 0.6, NEAR_FADE_MS);
        if near_fit > NEAR && near.same(&grid, now_ms) {
            // Small steps, or it would be seen to stumble.
            let from = grid.near(now_ms);
            let period_ms = from.period_ms + FOLLOW * (near.period_ms - from.period_ms);
            self.grid = Some(Grid { at_ms: from.at_ms - FOLLOW * near.off(from.at_ms), period_ms });
            self.clear = self.clear.max(near_fit);
            self.backed_ms = now_ms;
            self.remembered = false;
        }
        // Twice or half as fast is the same song counted differently.
        let recounted = [0.5, 2.0].iter().any(|times| (best.period_ms * times / grid.period_ms).ln().abs() < 0.05);
        let other = (!recounted || !self.recounted)
            && clear
            && fit - self.worth(&grid, self.count).unwrap_or(0.0).max(0.0) > if self.remembered { BETTER } else { FAR_BETTER };
        if other && !best.same(&grid, now_ms) {
            self.rivalled = if again { self.rivalled + 1 } else { 0 };
            self.rival = Some(best);
            let patience = if recounted {
                RECOUNT
            } else if self.remembered {
                1
            } else {
                PATIENCE
            };
            if self.rivalled >= patience {
                self.recounted |= recounted;
                self.changes += 1;
                self.take(best, count, fit);
            }
        } else {
            self.rivalled = 0;
        }
        if now_ms - self.backed_ms > (f64::from(self.clear) * TRUST_MS).min(LONGEST_MS) {
            self.grid = None;
            self.clear = 0.0;
        }
    }

    fn take(&mut self, grid: Grid, count: u8, fit: f32) {
        // Nearly the same beats are gone over to in small steps, or it would be seen to stumble.
        let from = self.grid.filter(|from| (from.period_ms / grid.period_ms).ln().abs() < 0.04);
        let owed_ms = from.map_or(0.0, |from| self.owed_ms + grid.off(from.near(self.newest_ms()).at_ms));
        self.owed_ms = if owed_ms.abs() < 0.3 * grid.period_ms { owed_ms } else { 0.0 };
        if self.double == Some(true) && grid.period_ms < 620.0 {
            self.double = Some(false);
        }
        if self.double.is_none() {
            self.double = Some(count != 3 && self.feel.double(grid.period_ms));
            self.feel = feel::Feel::default();
        }
        self.count = count;
        self.grid = Some(grid);
        self.known_ms = Some(grid.period_ms);
        self.remembered = false;
        self.clear = fit;
        self.backed_ms = self.newest_ms();
        (self.rival, self.rivalled) = (None, 0);
    }

    /// Go by the beats as they are remembered, until they are heard.
    pub(crate) fn remember(&mut self, grid: Option<Grid>, period_ms: Option<f64>) {
        self.known_ms = self.known_ms.or(period_ms);
        if grid.is_some() && (self.grid.is_none() && self.nods.len() < NEW_STEPS || self.remembered) {
            self.remembered = true;
            self.grid = grid;
            self.clear = REMEMBERED;
        }
    }

    /// Where the nods most likely lie at a tempo that is known otherwise, before that is sure enough to go by
    /// alone.
    pub(crate) fn leaning(&self, period_ms: f64) -> Option<Grid> {
        if self.nods.len() < LEAN_STEPS {
            return None;
        }
        let newest_ms = self.newest_ms();
        let places = (period_ms / 15.0) as usize;
        let tried: Vec<(Grid, f32)> = (0..places)
            .map(|place| Grid { at_ms: newest_ms - place as f64 * period_ms / places as f64, period_ms })
            .map(|grid| (grid, self.fit(&grid, 1, FADE_MS)))
            .collect();
        let &(best, fit) = tried.iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
        let next = tried.iter().filter(|(grid, _)| best.off(grid.at_ms).abs() > 0.15 * period_ms).map(|(_, fit)| *fit).fold(0.0, f32::max);
        (fit > LEAN && fit - next > LEAN_BETTER).then_some(best)
    }

    /// When the newest sound is heard.
    pub(crate) fn heard_ms(&self) -> f64 {
        self.heard_ms
    }

    /// The beats as they are felt, when there are any to go by.
    pub(crate) fn grid(&self) -> Option<Grid> {
        let grid = self.felt(self.grid?);
        Some(Grid { at_ms: grid.at_ms + self.owed_ms, ..grid })
    }

    /// The beats, when they are clearly heard right now.
    pub(crate) fn sure(&self) -> Option<Grid> {
        let grid = self.grid.filter(|_| !self.remembered && self.newest_ms() - self.backed_ms < LOOK_MS && self.clear > SURE)?;
        Some(grid.near(self.backed_ms))
    }

    pub(crate) fn changes(&self) -> u32 {
        self.changes
    }

    fn felt(&self, grid: Grid) -> Grid {
        if self.double == Some(true) { grid.split(2) } else { grid }
    }

    /// The next beat after a moment, and how far apart they are. `None` while there is none to nod to.
    pub fn next(&self, after_ms: f64) -> Option<Grid> {
        // Nothing is foretold into a silence.
        let grid = self.felt(self.grid.filter(|_| after_ms < self.heard_ms + UNHEARD_MS)?);
        Some(Grid { at_ms: grid.after(after_ms - self.owed_ms) + self.owed_ms, ..grid })
    }

    /// How loud it is against the song on the whole, in dB, over some seconds.
    pub fn swell(&self) -> f32 {
        self.level - self.usual_level
    }

    /// What a beat of now counts beside one of the song on the whole.
    pub fn loudness(&self) -> f32 {
        (0.85 + self.swell() / 20.0).clamp(0.5, 1.0)
    }

    /// Splitting a push need not speed up the underlying drift.
    pub(crate) fn drift_tempo(&self) -> Option<f32> {
        self.grid.map(|grid| (60_000.0 / grid.period_ms) as f32)
    }

    /// The tempo as it is felt, in beats a minute.
    pub fn tempo(&self) -> Option<f32> {
        self.grid.map(|grid| (60_000.0 / self.felt(grid).period_ms) as f32)
    }

    /// What comes next does not follow on what was heard: the song was paused or moved to another place.
    pub fn cut(&mut self) {
        let known_ms = self.grid.map(|grid| grid.period_ms).or(self.known_ms);
        *self = Self {
            known_ms,
            hint_ms: self.hint_ms,
            recounted: self.recounted,
            double: self.double,
            level: self.level,
            usual_level: self.usual_level,
            levelled_ms: self.levelled_ms,
            ..Self::default()
        };
    }

    /// The song plays on from another place, which may be far quieter.
    pub fn moved(&mut self) {
        self.cut();
        self.levelled_ms = 0.0;
    }
}
