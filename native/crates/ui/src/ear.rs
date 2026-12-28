//! The one place that listens to what is playing.
//!
//! Analysing the sound costs something, so it is only asked for while someone wants it, and more
//! than one can: turning one listener off must not make the other deaf.

use std::collections::VecDeque;
use std::sync::Arc;

use cadence_protocol::FftFrame;
use parking_lot::Mutex;

/// Who listens to the spectrum of what is playing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Listener {
    /// The glow of the words that are sung.
    Words,
    /// The liquid of Now Playing, which moves with the beat.
    Field,
    /// A check that compares the lyrics with the sound.
    Check,
}

const LISTENERS: usize = 3;
/// Frames nobody took. Local audio gives one every 23 ms, and a window that is not in front looks
/// ten times a second.
const KEPT: usize = 64;

#[derive(Debug, Default)]
struct Heard {
    /// Numbered, so that each listener knows where it was.
    frames: VecDeque<(u64, FftFrame)>,
    count: u64,
}

/// Where the audio thread leaves its frames.
#[derive(Clone, Debug, Default)]
pub struct Ear(Arc<Mutex<Heard>>);

impl Ear {
    pub fn hear(&self, frame: FftFrame) {
        let mut heard = self.0.lock();
        heard.count += 1;
        let number = heard.count;
        if heard.frames.len() == KEPT {
            heard.frames.pop_front();
        }
        heard.frames.push_back((number, frame));
    }
}

#[derive(Debug, Default)]
pub(crate) struct Listening {
    pub(crate) ear: Ear,
    on: [bool; LISTENERS],
    /// The number of the last frame each listener took or was given up on.
    taken: [u64; LISTENERS],
}

impl Listening {
    pub(crate) fn any(&self) -> bool {
        self.on.contains(&true)
    }

    /// Whether that changed anything.
    pub(crate) fn turn(&mut self, listener: Listener, on: bool) -> bool {
        if std::mem::replace(&mut self.on[listener as usize], on) == on {
            return false;
        }
        self.skip(listener);
        if !self.any() {
            self.ear.0.lock().frames.clear();
        }
        true
    }

    pub(crate) fn skip(&mut self, listener: Listener) {
        self.taken[listener as usize] = self.ear.0.lock().count;
    }

    pub(crate) fn next(&mut self, listener: Listener, generation: Option<i64>, due: impl Fn(&FftFrame) -> bool) -> Option<FftFrame> {
        if !self.on[listener as usize] {
            return None;
        }
        let taken = &mut self.taken[listener as usize];
        let heard = self.ear.0.lock();
        for (number, frame) in &heard.frames {
            if *number <= *taken {
                continue;
            }
            let ours = Some(frame.generation_id) == generation;
            // The next song is heard of before the news that it plays, and its first drum is not missed.
            let early = generation.is_some_and(|now| frame.generation_id > now);
            if early || ours && !due(frame) {
                return None;
            }
            *taken = *number;
            if ours {
                return Some(frame.clone());
            }
        }
        None
    }
}
