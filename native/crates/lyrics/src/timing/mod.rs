//! Lyric timing and renderer-independent word motion.
//!
//! All times in this module are milliseconds. The module never reads a clock: callers pass the
//! playhead position or frame time they want evaluated.

pub mod audio;
pub mod clock;
pub mod delivery;
pub mod kern;
pub mod lines;
pub mod phonetics;
pub mod sync;
mod timeline;
pub mod word;

pub use audio::{LyricEnergy, VocalFeatures, vocal_features};
pub use clock::{LyricsClock, PlaybackClock, advance_lyrics_clock};
pub use delivery::{Delivery, DeliveryMap, Voice, WordKey, lyric_delivery};
pub use kern::pair_kern;
pub use lines::{Line, Word, from_timed, line_at, parse_lyrics, step_line, word_weight};
pub use sync::AudioSyncTracker;
pub use timeline::{
    LineRelation, LyricFrame, LyricLineSample, LyricSampleBuffer, LyricTargetSample, LyricTimeline, Measure, SampleParams, TargetVisual,
    TimelineOptions, UnitMeasure,
};
pub use word::{
    Easing, LetterBox, LetterSweep, MaskKeyframe, PoseKeyframe, REST_Y_EM, Sound, SungUnit, Sustain, SweepInput, SwellPoses, hold_weight,
    is_rtl, is_vowel, letter_sweeps, looks_english, lyric_duration_ms, opens_phrase, ordered, silent_e_word, sound_of, spring, sung_groups,
    sway, swell_poses,
};
