use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::{QueueItem, QueueState, RepeatMode, RouteCapabilities, RouteId};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlaybackStatus {
    #[default]
    Stopped,
    Loading,
    Playing,
    Paused,
    Buffering,
    Error,
}

/// Which generation of coordinator intent owns playback. Events stamped with an older
/// generation are ignored, so a dying route cannot reclaim playback after a handoff.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackLease {
    pub generation_id: i64,
    pub route: RouteId,
    pub queue_id: Arc<str>,
    pub issued_at_ms: f64,
}

/// A bit depth: a number of bits, or the string `"float"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BitDepth {
    Bits(u16),
    Float,
}

impl Serialize for BitDepth {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Bits(n) => s.serialize_u16(*n),
            Self::Float => s.serialize_str("float"),
        }
    }
}

impl<'de> Deserialize<'de> for BitDepth {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Bits(u16),
            Name(String),
        }
        match Raw::deserialize(d)? {
            Raw::Bits(n) => Ok(Self::Bits(n)),
            Raw::Name(n) if n == "float" => Ok(Self::Float),
            Raw::Name(n) => Err(serde::de::Error::custom(format!("unknown bit depth {n:?}"))),
        }
    }
}

/// The stream format actually negotiated, reported rather than assumed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveOutput {
    pub device_name: String,
    pub sample_rate_hz: f64,
    pub channels: u16,
    pub bit_depth: BitDepth,
    /// True when fidelity mode bypasses Cadence's EQ, ReplayGain and resampler.
    pub fidelity_bypass: bool,
    pub exclusive: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackError {
    pub route: RouteId,
    pub queue_id: Arc<str>,
    pub message: String,
    pub retriable: bool,
    /// `unauthenticated`, `no-subscription`, or a route's own code such as `drm-unsigned`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackSnapshot {
    pub status: PlaybackStatus,
    pub lease: Option<PlaybackLease>,
    pub current: Option<QueueItem>,
    pub position_ms: f64,
    /// When `position_ms` was true; providers may report coarsely.
    pub position_at_ms: f64,
    pub duration_ms: f64,
    /// 0..1.5 (the UI presents 0..1).
    pub volume: f64,
    pub muted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fidelity_mode: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay_gain: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<ActiveOutput>,
    /// Kept local to its route; never takes the others down.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<PlaybackError>,
}

impl Default for PlaybackSnapshot {
    fn default() -> Self {
        Self {
            status: PlaybackStatus::Stopped,
            lease: None,
            current: None,
            position_ms: 0.0,
            position_at_ms: 0.0,
            duration_ms: 0.0,
            volume: 0.8,
            muted: false,
            fidelity_mode: None,
            replay_gain: None,
            output: None,
            last_error: None,
        }
    }
}

/// UI to coordinator.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum PlaybackCommand {
    SetQueue {
        items: Vec<QueueItem>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_index: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        autoplay: Option<bool>,
    },
    InsertNext {
        items: Vec<QueueItem>,
    },
    Append {
        items: Vec<QueueItem>,
        /// Interleave into the remaining unplayed queue (used when streaming a shuffled list).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        shuffled: bool,
    },
    Remove {
        queue_ids: Vec<Arc<str>>,
    },
    Move {
        from_index: usize,
        to_index: usize,
    },
    Play {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        queue_id: Option<Arc<str>>,
    },
    Pause,
    Resume,
    Stop,
    Next,
    Previous,
    Seek {
        position_ms: f64,
    },
    SetVolume {
        volume: f64,
    },
    SetMuted {
        muted: bool,
    },
    SetRepeat {
        repeat: RepeatMode,
    },
    SetShuffle {
        shuffle: bool,
    },
    /// Deliberate fallback on a route failure.
    SwitchRoute {
        queue_id: Arc<str>,
        route: RouteId,
    },
    SetFidelityMode {
        enabled: bool,
    },
    SetReplayGain {
        enabled: bool,
    },
}

/// One spectrum frame: log-spaced bands from 20 Hz to 20 kHz.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FftFrame {
    pub bands: Arc<[f32]>,
    pub peak: f32,
    pub at_ms: f64,
    pub generation_id: i64,
}

/// Coordinator to UI (and, without `Fft`, to phones).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum CoordinatorEvent {
    Snapshot {
        snapshot: PlaybackSnapshot,
    },
    Queue {
        queue: Arc<QueueState>,
    },
    Capabilities {
        route: RouteId,
        capabilities: RouteCapabilities,
    },
    Position {
        position_ms: f64,
        at_ms: f64,
        generation_id: i64,
    },
    TrackEnded {
        queue_id: Arc<str>,
        generation_id: i64,
    },
    Error {
        route: RouteId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        queue_id: Option<Arc<str>>,
        message: String,
        retriable: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<String>,
    },
    Fft(FftFrame),
    Output {
        output: ActiveOutput,
    },
}
