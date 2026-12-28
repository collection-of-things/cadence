//! Lyrics lookup and lyric timing for native Cadence.
//!
//! `service` finds lyrics across the route's provider, LRCLIB and NetEase. `timing` is the
//! renderer-independent half of the Electron app's lyric motion: parsing, clocks, word timing and
//! per-frame samples. Neither module reads a clock or touches the UI.

pub mod service;
pub mod timing;

pub use service::{LyricsDeps, LyricsHttp, LyricsService, ProviderLyrics, ProviderLyricsAnswer};
pub use timing::{LyricFrame, LyricTimeline, SampleParams};
