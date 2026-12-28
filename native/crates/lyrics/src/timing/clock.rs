//! The lyrics playhead: projection and drift correction between provider position samples.

/// One frame of the lyrics playhead. Times are milliseconds: `position` is on the song timeline,
/// while `time`, `sampled_at` and the wall time passed to [`advance_lyrics_clock`] use the caller's
/// frame/epoch clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LyricsClock {
    pub position: f64,
    pub time: f64,
    pub revision: i64,
    pub playing: bool,
    pub jumped: bool,
    /// Last distinct provider sample and its offset from the display timeline.
    pub sampled_at: f64,
    pub reported: f64,
    pub offset: f64,
    /// Offset supported by consecutive reports.
    pub confirmed: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaybackClock {
    pub playing: bool,
    pub position_ms: f64,
    pub at_ms: f64,
    pub duration_ms: f64,
    pub seek_revision: i64,
}

const STALL_MS: f64 = 250.0;
const SNAP_MS: f64 = 1500.0;
const PAUSE_HOLD_MS: f64 = 400.0;
const MAX_CORRECTION: f64 = 0.04;
const JITTER_MS: f64 = 3.0;

/// Run at display time between provider samples. Project each new sample onto that same timeline
/// once, so a late callback or an IPC delay can't change the pace. A single bad report gets only
/// one vote, even at 120 Hz.
pub fn advance_lyrics_clock(previous: Option<LyricsClock>, sample: PlaybackClock, time: f64, wall_time: f64) -> LyricsClock {
    let playing = sample.playing;
    let revision = sample.seek_revision;
    let sampled_at = sample.at_ms;
    let duration_ms = sample.duration_ms;
    let elapsed = previous.map_or(0.0, |p| time - p.time);
    let new_report = previous.is_none_or(|p| sampled_at != p.sampled_at || sample.position_ms != p.reported);
    let explicit = previous.is_some_and(|p| revision != p.revision);
    let stalled = elapsed > STALL_MS;
    let reset = previous.is_none() || explicit || stalled || previous.is_some_and(|p| playing != p.playing);
    let offset = if !playing || reset || new_report {
        sample.position_ms + if playing { wall_time - sampled_at } else { 0.0 } - time
    } else {
        previous.map_or(0.0, |p| p.offset)
    };
    let clamp = |ms: f64| {
        if duration_ms > 0.0 { ms.clamp(0.0, duration_ms) } else { ms.max(0.0) }
    };
    let target = clamp(time + offset);
    let expected = previous.map_or(target, |p| p.position + elapsed.max(0.0));
    let mut jumped = explicit || (playing && (stalled || (target - expected).abs() > SNAP_MS));
    let mut confirmed = offset;
    let mut position = target;

    if let Some(previous) = previous {
        if !playing && !explicit {
            let ahead = previous.position - target;
            if ahead > 0.0 && ahead < PAUSE_HOLD_MS {
                position = previous.position;
            }
        } else if !reset && !jumped {
            // Median of the last two observations and the accepted offset. Reject a one-off
            // excursion in either direction without averaging in its error.
            let lo = previous.offset.min(offset);
            let hi = previous.offset.max(offset);
            confirmed = if new_report { previous.confirmed.clamp(lo, hi) } else { previous.confirmed };
            let error = time + confirmed - expected;
            // A confirmed forward skip should land immediately, never race through missed words.
            // Late samples mustn't replay an already sung syllable.
            if error > 180.0 && new_report && (offset - previous.offset).abs() < 40.0 {
                jumped = true;
                position = target;
                confirmed = offset;
            } else {
                let limit = elapsed.max(0.0) * MAX_CORRECTION;
                let correction = if error.abs() <= JITTER_MS { 0.0 } else { error * (1.0 - (-elapsed / 350.0).exp()) };
                position = clamp(expected + correction.clamp(-limit, limit));
            }
        }
    }
    LyricsClock { position, time, revision, playing, jumped, sampled_at, reported: sample.position_ms, offset, confirmed }
}
