//! Pulses from a song's first sound, by what was looked up about it, and slides onto the beat that is heard.
//!
//! What was looked up says how fast a song goes, and for Apple Music's songs where its beats lie. The
//! listening in [`crate::beat`] judges it: where only the tempo was known, the beats come nearer to the ones
//! that are heard, each by so small a part of the time between two that no step is seen.

use crate::beat::{BeatFinder, Grid};

/// How much longer or shorter than the others one beat may be, to get onto the beat.
const SLIDE: f64 = 0.07;
/// Beats that were looked up still hold this far beyond where they were steady.
const REACH_MS: f64 = 12_000.0;
/// The places of one stretch lie on one grid this closely, and it has at least so many.
const CLOSE_MS: f64 = 28.0;
const STRETCH: usize = 8;
/// How far their tempo may be from the song's.
const STEADY: f64 = 0.025;
/// Nobody nods faster than this, and in three-four time only to every third beat of a fast song.
const HALVED: f64 = 190.0;
/// From the first tempo on a song may as well be felt at half of it, and below the second at twice.
const FAST: f64 = 128.0;
const SLOW: f64 = 92.0;
/// Apple counts "Mask Off" slowly and "Blinding Lights" fast, and is followed in that, but for calm songs that it
/// counts faster than this.
const RUSHED: f64 = 142.0;
const LIVELY: f64 = 0.5;
/// ReccoBeats counts nearly all of them fast. Those with this much energy are.
const DRIVING: f64 = 0.75;
/// Pushes closer together than this share what one would carry.
const QUICK_MS: f64 = 440.0;
/// Calmer or less danceable than this, a tempo is a guess about music that nobody nods to.
const CALM: (f64, f64) = (0.12, 0.12);
/// How long the listening has to say otherwise before it is believed over beats that were looked up.
const OVERRULE_MS: f64 = 12_000.0;
/// Nothing is foretold further than this beyond the newest sound. A page that is busy sends some of it late.
const UNHEARD_MS: f64 = 900.0;

/// One steady stretch of a song.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Stretch {
    grid: Grid,
    end_ms: f64,
}

/// What was looked up about a song.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Known {
    /// How far the nods are apart, and how many beats there are to one.
    period_ms: f64,
    count: u8,
    /// Whether that is how fast a head nods. If not, the listening has to say before it pulses.
    #[serde(default)]
    settled: bool,
    /// Where they lie, by their place in the song. Empty when only the tempo is known.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    stretches: Vec<Stretch>,
}

impl Known {
    /// `energy` and `dance` go from 0 to 1. `None` for music without a pulse to speak of.
    pub(crate) fn new(bpm: f64, beats: &[f64], bars: &[f64], energy: Option<f64>, dance: Option<f64>) -> Option<Self> {
        let measured = energy.zip(dance);
        if measured.is_some_and(|(energy, dance)| energy < CALM.0 || dance < CALM.1) {
            return None;
        }
        let mut gaps: Vec<f64> = beats.windows(2).map(|pair| pair[1] - pair[0]).collect();
        gaps.sort_by(f64::total_cmp);
        // The tempo that comes with beats is cut to a whole number.
        let beat_ms = gaps.get(gaps.len() / 2).copied().filter(|gap| *gap > 0.0).unwrap_or(60_000.0 / bpm);
        let bpm = 60_000.0 / beat_ms;
        if !(40.0..=260.0).contains(&bpm) {
            return None;
        }
        // Which beat of the ones each bar has starts it.
        let index = |at_ms: f64| beats.partition_point(|beat| *beat < at_ms - 5.0);
        let starts: Vec<usize> = bars.iter().map(|bar| index(*bar)).collect();
        let threes = starts.windows(2).filter(|pair| (pair[1] - pair[0]) % 3 == 0 && pair[1] > pair[0]).count();
        let three = starts.len() > 4 && threes * 2 > starts.len();
        let count = if three && bpm >= 140.0 {
            3
        } else if bpm >= HALVED || !beats.is_empty() && bpm >= RUSHED && energy.is_some_and(|energy| energy < LIVELY) {
            2
        } else {
            1
        };
        let mut nods = Vec::with_capacity(beats.len());
        let mut start = 0;
        for (i, beat) in beats.iter().enumerate() {
            while start + 1 < starts.len() && starts[start + 1] <= i {
                start += 1;
            }
            let from = starts.get(start).copied().unwrap_or(0) as isize;
            if (i as isize - from).rem_euclid(count as isize) == 0 {
                nods.push(*beat);
            }
        }
        let period_ms = beat_ms * f64::from(count);
        let clear = (SLOW..FAST).contains(&bpm) || bpm >= FAST && energy.is_some_and(|energy| energy >= DRIVING);
        Some(Self { period_ms, count, settled: !beats.is_empty() || clear, stretches: stretches(&nods, period_ms) })
    }

    pub(crate) fn period_ms(&self) -> f64 {
        self.period_ms
    }

    pub(crate) fn valid(&self) -> bool {
        let fine = |period_ms: f64| (200.0..=1600.0).contains(&period_ms);
        fine(self.period_ms)
            && (1..=3).contains(&self.count)
            && self.stretches.len() <= 200
            && self.stretches.iter().all(|stretch| fine(stretch.grid.period_ms) && stretch.grid.at_ms.abs() < 1e8)
    }

    /// The nods around a place in the song.
    fn at(&self, place_ms: f64) -> Option<Grid> {
        let away = |stretch: &Stretch| (stretch.grid.at_ms - place_ms).max(place_ms - stretch.end_ms).max(0.0);
        let near = self.stretches.iter().min_by(|a, b| away(a).total_cmp(&away(b)))?;
        (away(near) < REACH_MS).then_some(near.grid)
    }
}

/// How many times as fast as one period another is.
fn counted(period_ms: f64, other_ms: f64) -> Option<f64> {
    [0.5, 1.0, 2.0].into_iter().find(|times| (other_ms * times / period_ms - 1.0).abs() < 0.05)
}

/// The steady stretches among these places.
fn stretches(nods: &[f64], period_ms: f64) -> Vec<Stretch> {
    let mut found = Vec::new();
    let mut from = 0;
    while from + STRETCH <= nods.len() {
        let line = |to: usize| Grid { at_ms: nods[from], period_ms: (nods[to] - nods[from]) / (to - from) as f64 };
        let holds = |to: usize| {
            let grid = line(to);
            (grid.period_ms / period_ms).ln().abs() < STEADY
                && nods[from..=to].iter().enumerate().all(|(i, nod)| (nod - grid.at_ms - i as f64 * grid.period_ms).abs() < CLOSE_MS)
        };
        let to = (from + STRETCH - 1..nods.len()).take_while(|to| holds(*to)).last();
        if let Some(to) = to {
            let grid = line(to);
            let round = |ms: f64| (ms * 100.0).round() / 100.0;
            found.push(Stretch { grid: Grid { at_ms: grid.at_ms.round(), period_ms: round(grid.period_ms) }, end_ms: nods[to].round() });
            from = to;
        } else {
            from += 1;
        }
    }
    found
}

/// The clock that pushes while something was looked up.
#[derive(Debug, Default)]
pub(crate) struct Guide {
    /// When the song's first sound since the start, a pause or a jump was heard.
    began_ms: Option<f64>,
    /// The last beat, or the first one to come.
    beat: Option<Grid>,
    /// Whether it has pushed. Until then it may still be put anywhere: a page tells a song's place only
    /// some 100 ms after its start.
    going: bool,
    /// Where the beats should be, as far as that is known.
    target: Option<Grid>,
    /// How many times as fast as what was looked up it goes. Settled before the first push, and kept.
    speed: Option<f64>,
    /// Whether the song pulsed by listening alone before anything was known. Then it goes on so.
    listened: bool,
    /// For how long it has said something else altogether, since when that is known, and whether it is believed.
    against_ms: f64,
    judged_ms: f64,
    overruled: bool,
}

impl Guide {
    /// Another song.
    pub(crate) fn forget(&mut self) {
        *self = Self::default();
    }

    /// The same song goes on after a pause or from another place.
    pub(crate) fn cut(&mut self) {
        // It goes on at the speed it had, whatever was learned meanwhile.
        let speed = self.speed.or(self.going.then_some(1.0));
        *self = Self { speed, listened: self.listened, overruled: self.overruled, ..Self::default() };
    }

    /// Something was heard.
    pub(crate) fn sounds(&mut self, at_ms: f64) {
        self.began_ms.get_or_insert(at_ms);
    }

    pub(crate) fn period_ms(&self) -> Option<f64> {
        self.beat.map(|beat| beat.period_ms)
    }

    /// Whether two pushes share what one would carry.
    pub(crate) fn quick(&self) -> bool {
        self.beat.is_some_and(|beat| beat.period_ms < QUICK_MS)
    }

    /// Go twice as fast as what was looked up if an earlier listening nodded so. Its "fast" can be relied on, but it
    /// often takes a fast song for a slow one, so it never halves. Once a song pulses its speed stays.
    pub(crate) fn recall(&mut self, known: &Known, heard_ms: f64) {
        if !self.going && self.speed.is_none() && known.settled && counted(known.period_ms, heard_ms) == Some(2.0) {
            self.speed = Some(2.0);
        }
    }

    /// The beats that are heard, at the speed this song pulses at. `None` when they go at another tempo.
    fn paced(&self, heard: Grid, period_ms: f64) -> Option<Grid> {
        counted(period_ms, heard.period_ms)?;
        // Of beats that are too many, those stay that pushed last.
        let on = self.beat.filter(|_| self.going && heard.period_ms < 0.75 * period_ms).map_or(heard, |beat| heard.near(beat.at_ms));
        Some(Grid { period_ms, ..on })
    }

    /// Go by what is `known`, and by its places if the `whole` song plays. The song's start is `origin_ms` on
    /// the clock of the sound, and beats are heard `late_ms` after where they were said to be. Returns how much later still, when that was just heard.
    pub(crate) fn follow(&mut self, finder: &BeatFinder, known: Option<&Known>, whole: bool, origin_ms: f64, late_ms: f64) -> Option<f64> {
        let Some(known) = known else {
            (self.beat, self.going, self.target, self.against_ms) = (None, false, None, 0.0);
            return None;
        };
        if self.listened {
            return None;
        }
        let began_ms = self.began_ms?;
        // What an earlier listening knows needs no guide.
        if !known.settled && self.speed.is_none() {
            let heard = finder.grid()?;
            self.speed = Some(counted(known.period_ms, heard.period_ms)?);
        }
        let speed = self.speed.unwrap_or(1.0);
        let period_ms = known.period_ms / speed;
        if self.beat.is_none()
            && !known.stretches.is_empty()
            && finder.grid().is_some_and(|heard| !matches!(counted(period_ms, heard.period_ms), Some(0.5 | 2.0)))
        {
            return None;
        }
        let now_ms = finder.heard_ms();
        let shift_ms = origin_ms + late_ms;
        let mut later = None;
        let placed = known.at(now_ms - shift_ms).filter(|_| whole).map(|grid| Grid { at_ms: grid.at_ms + shift_ms, ..grid });
        self.target = match placed.filter(|_| !self.overruled) {
            Some(nods) => {
                let since_ms = now_ms - std::mem::replace(&mut self.judged_ms, now_ms);
                if finder.sure().is_some()
                    && let Some(heard) = finder.grid()
                {
                    let beats = Grid { period_ms: nods.period_ms / f64::from(known.count), ..nods };
                    let times = heard.period_ms / beats.period_ms;
                    let whole = if times < 0.75 { 0.5 } else { times.round() };
                    let off_ms = beats.off(heard.near(now_ms).at_ms);
                    let agrees = (times / whole - 1.0).abs() < 0.03 && off_ms.abs() < 0.22 * beats.period_ms;
                    self.against_ms = if agrees { 0.0 } else { self.against_ms + since_ms.clamp(0.0, 100.0) };
                    self.overruled = self.against_ms > OVERRULE_MS;
                    if agrees {
                        later = Some(off_ms);
                    }
                }
                Some(Grid { period_ms: nods.period_ms / speed, ..nods })
            }
            None => finder.grid().and_then(|heard| self.paced(heard, period_ms)).or_else(|| finder.leaning(period_ms)).or(self.target),
        };
        if self.target.is_none() && !self.going {
            return None;
        }
        if !self.going {
            // The first of the beats, or else the first sound itself.
            let first = self.target.map(|target| target.near(began_ms));
            self.beat = Some(first.unwrap_or(Grid { at_ms: began_ms, period_ms }));
        }
        later
    }

    fn after(&self, beat: Grid) -> Grid {
        let Some(target) = self.target else { return Grid { at_ms: beat.at_ms + beat.period_ms, ..beat } };
        // From twice the speed it slows down on a beat that is one of the slower ones too.
        if target.period_ms > 1.5 * beat.period_ms {
            let next_ms = beat.at_ms + beat.period_ms;
            let on = target.off(next_ms).abs() <= 0.5 * beat.period_ms;
            return Grid { at_ms: next_ms, period_ms: if on { target.period_ms } else { beat.period_ms } };
        }
        let next_ms = beat.at_ms + target.period_ms;
        let most_ms = SLIDE * target.period_ms;
        Grid { at_ms: next_ms - target.off(next_ms).clamp(-most_ms, most_ms), period_ms: target.period_ms }
    }

    /// The next beat after a moment, when the newest sound is heard at `heard_ms`. `None` while nothing guides.
    pub(crate) fn next(&self, after_ms: f64, heard_ms: f64) -> Option<Grid> {
        let mut beat = self.beat.filter(|_| after_ms < heard_ms + UNHEARD_MS)?;
        while beat.at_ms <= after_ms {
            beat = self.after(beat);
        }
        Some(beat)
    }

    pub(crate) fn runs(&self) -> bool {
        self.beat.is_some()
    }

    pub(crate) fn pushed(&mut self, beat: Grid) {
        if self.runs() {
            self.going = true;
            self.beat = Some(beat);
        } else {
            self.listened = true;
        }
    }
}
