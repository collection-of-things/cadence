use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::{CoordinatorEvent, PlaybackCommand, PlaybackSnapshot, QueueState, RepeatMode};

pub const REMOTE_PROTOCOL_VERSION: u32 = 1;
pub const REMOTE_DEFAULT_PORT: u16 = 47820;

/// What `GET /v1/info` returns. Safe to show before pairing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteHostInfo {
    /// Always `cadence`.
    pub app: String,
    pub protocol: u32,
    pub host_id: String,
    pub name: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemotePairRequest {
    pub code: String,
    pub device_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemotePairResponse {
    pub token: String,
    pub device_id: String,
    pub host: RemoteHostInfo,
}

/// The commands a paired phone may send. Queue edits are absent on purpose: they carry file
/// paths, and a phone must never point the desktop engine at arbitrary files.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum RemoteCommand {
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
}

impl From<RemoteCommand> for PlaybackCommand {
    fn from(c: RemoteCommand) -> Self {
        match c {
            RemoteCommand::Play { queue_id } => Self::Play { queue_id },
            RemoteCommand::Pause => Self::Pause,
            RemoteCommand::Resume => Self::Resume,
            RemoteCommand::Stop => Self::Stop,
            RemoteCommand::Next => Self::Next,
            RemoteCommand::Previous => Self::Previous,
            RemoteCommand::Seek { position_ms } => Self::Seek { position_ms },
            RemoteCommand::SetVolume { volume } => Self::SetVolume { volume },
            RemoteCommand::SetMuted { muted } => Self::SetMuted { muted },
            RemoteCommand::SetRepeat { repeat } => Self::SetRepeat { repeat },
            RemoteCommand::SetShuffle { shuffle } => Self::SetShuffle { shuffle },
        }
    }
}

/// Server to phone. Every message carries the desktop clock.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum RemoteServerMessage {
    Hello {
        host: RemoteHostInfo,
        device_id: String,
        snapshot: PlaybackSnapshot,
        queue: Arc<QueueState>,
        server_now_ms: f64,
    },
    /// Never carries [`CoordinatorEvent::Fft`]: spectrum frames stay on the desktop.
    Event {
        event: CoordinatorEvent,
        server_now_ms: f64,
    },
    Error {
        message: String,
        server_now_ms: f64,
    },
    Session {
        active_device_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        active_phone_playing: Option<bool>,
        server_now_ms: f64,
    },
    Control {
        command: RemotePhoneCommand,
        server_now_ms: f64,
    },
    Handoff {
        queue_id: Arc<str>,
        position_ms: f64,
        server_now_ms: f64,
    },
}

/// Desktop to the phone that owns playback.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum RemotePhoneCommand {
    Play { queue_id: Arc<str> },
    Pause,
    Resume,
    Next,
    Previous,
    Seek { position_ms: f64 },
    SetVolume { volume: f64 },
    Stop,
}

/// What a phone that owns playback reports, about once a second and on every change.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteOutputReport {
    pub queue_id: Arc<str>,
    pub playing: bool,
    pub position_ms: f64,
    pub duration_ms: f64,
    pub volume: f64,
}

/// Phone to server.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum RemoteClientMessage {
    Command { command: RemoteCommand },
    Ping,
    Output { output: RemoteOutputReport },
    Release,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemotePairedDevice {
    pub id: String,
    pub name: String,
    pub paired_at_ms: f64,
    pub last_seen_at_ms: Option<f64>,
    pub online: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RemoteServerState {
    #[default]
    Off,
    Starting,
    On {
        port: u16,
        addresses: Vec<String>,
    },
    Error {
        message: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemotePairing {
    pub code: String,
    pub expires_at_ms: f64,
    /// `cadence://pair?...`, which the QR code encodes.
    pub link: String,
    /// The QR code as a standalone SVG document.
    pub qr_svg: String,
}

/// The phone that owns playback, as the desktop last heard from it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteActiveOutput {
    #[serde(flatten)]
    pub report: RemoteOutputReport,
    pub device_id: String,
    pub device_name: String,
    /// Desktop clock when the report arrived; project the position from here while playing.
    pub reported_at_ms: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteStatus {
    pub enabled: bool,
    pub server: RemoteServerState,
    pub devices: Vec<RemotePairedDevice>,
    pub pairing: Option<RemotePairing>,
    /// `None` when the computer owns playback.
    pub active_output: Option<RemoteActiveOutput>,
}
