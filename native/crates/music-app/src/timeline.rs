//! Which place in which song a frame of the captured stream belongs to.

use std::collections::VecDeque;

/// From `frame` on, the stream runs on from `position_ms` of its song.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    pub frame: f64,
    pub rate: f64,
    pub position_ms: f64,
    /// Music stands still in here: what came through is no part of the song.
    pub still: bool,
    /// Another song begins here, without a gap.
    pub begins: bool,
}

/// A stream holds one song, or several that Music played without a gap. A new stretch begins where Music stood
/// still or a capture was lost. That is known before it is heard, so each one counts from its own frame only.
#[derive(Debug, Default)]
pub struct Timeline {
    /// In the order of their frames; the first one is heard now.
    stretches: VecDeque<Stretch>,
    start_ms: f64,
}

impl Timeline {
    /// A stream that begins at `position_ms` of its song.
    pub fn starting_at(position_ms: f64) -> Self {
        Self { stretches: VecDeque::new(), start_ms: position_ms }
    }

    pub fn push(&mut self, stretch: Stretch) {
        if stretch.rate <= 0.0 {
            return;
        }
        // Later news about the same frames is better news. That a song began there stays true.
        while self.stretches.back().is_some_and(|last| last.frame >= stretch.frame && !last.begins) {
            self.stretches.pop_back();
        }
        self.stretches.push_back(stretch);
    }

    /// The place in the song at `frame`, and whether that song has just begun.
    pub fn heard(&mut self, frame: f64, rate: f64) -> (f64, bool) {
        if self.stretches.is_empty() {
            self.stretches.push_back(Stretch { frame, rate, position_ms: self.start_ms, still: false, begins: false });
        }
        let mut began = false;
        while self.stretches.get(1).is_some_and(|next| next.frame <= frame) {
            self.stretches.pop_front();
            began |= self.stretches[0].begins;
        }
        let now = self.stretches[0];
        let since_ms = if now.still { 0.0 } else { (frame - now.frame) * 1000.0 / now.rate };
        ((now.position_ms + since_ms).max(0.0), began)
    }

    pub fn is_still(&self) -> bool {
        self.stretches.front().is_some_and(|now| now.still)
    }

    /// How long after `frame` the next stretch begins.
    pub fn next_in_ms(&self, frame: f64, rate: f64) -> Option<f64> {
        self.stretches.get(1).map(|next| (next.frame - frame) * 1000.0 / rate)
    }
}
