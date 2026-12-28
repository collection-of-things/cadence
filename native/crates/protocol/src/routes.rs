use serde::{Deserialize, Serialize};

/// A (provider, engine) pair, not just a provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RouteId {
    /// Local files through the Rust audio graph.
    Local,
    /// librespot into the Rust audio graph.
    SpotifyLibrespot,
    /// Spotify's web player in the DRM sidecar.
    SpotifyWeb,
    /// MusicKit JS in the DRM sidecar.
    AppleMusickit,
    /// music.youtube.com in the DRM sidecar.
    YoutubeMusic,
}

impl RouteId {
    pub const ALL: [RouteId; 5] = [Self::Local, Self::SpotifyLibrespot, Self::SpotifyWeb, Self::AppleMusickit, Self::YoutubeMusic];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::SpotifyLibrespot => "spotify-librespot",
            Self::SpotifyWeb => "spotify-web",
            Self::AppleMusickit => "apple-musickit",
            Self::YoutubeMusic => "youtube-music",
        }
    }

    pub fn provider(self) -> ProviderId {
        match self {
            Self::Local => ProviderId::Local,
            Self::SpotifyLibrespot | Self::SpotifyWeb => ProviderId::Spotify,
            Self::AppleMusickit => ProviderId::Apple,
            Self::YoutubeMusic => ProviderId::Youtube,
        }
    }
}

impl std::fmt::Display for RouteId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderId {
    #[default]
    Local,
    Spotify,
    Apple,
    Youtube,
}

/// The active streaming platform. `Local` means none.
pub type PlatformId = ProviderId;

/// Never flatten `Unknown` (not established) into `No` (established not to work).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tri {
    Yes,
    No,
    #[default]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RouteState {
    Ready,
    Unauthenticated,
    Unavailable,
    Degraded,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PlaybackEngine {
    NativePcm,
    ProviderEngine,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VisualsKind {
    /// A real spectrum from our graph.
    PcmFft,
    /// Driven by the artwork only.
    Ambient,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackCapabilities {
    pub engine: PlaybackEngine,
    pub can_play: bool,
    pub can_pause: bool,
    pub can_seek: bool,
    pub can_next_previous: bool,
    pub gapless: Tri,
    pub exclusive_output: Tri,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioCapabilities {
    /// Decoded PCM reaches our graph, so EQ and true reactive visuals are possible.
    pub pcm_access: Tri,
    pub eq: Tri,
    pub replay_gain: Tri,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality_ceiling: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VisualsCapabilities {
    pub kind: VisualsKind,
}

/// What a route can actually do right now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteCapabilities {
    pub route: RouteId,
    pub state: RouteState,
    /// Why the route is not ready, in words for the listener.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_detail: Option<String>,
    pub playback: PlaybackCapabilities,
    pub audio: AudioCapabilities,
    pub visuals: VisualsCapabilities,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_sign_out: bool,
    /// Opaque non-reversible fingerprint of the signed-in account, for cache isolation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    /// A sign-in window is open and waiting for the listener.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub signing_in: bool,
    /// The service is playing an advertisement in place of the current song.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ad_playing: bool,
    #[serde(default)]
    pub notes: Vec<String>,
}

impl RouteCapabilities {
    /// The honest record for a route with no working adapter.
    pub fn unavailable(route: RouteId, detail: impl Into<String>) -> Self {
        Self {
            route,
            state: RouteState::Unavailable,
            state_detail: Some(detail.into()),
            playback: PlaybackCapabilities {
                engine: PlaybackEngine::None,
                can_play: false,
                can_pause: false,
                can_seek: false,
                can_next_previous: false,
                gapless: Tri::Unknown,
                exclusive_output: Tri::Unknown,
            },
            audio: AudioCapabilities { pcm_access: Tri::Unknown, eq: Tri::Unknown, replay_gain: Tri::Unknown, quality_ceiling: None },
            visuals: VisualsCapabilities { kind: VisualsKind::Ambient },
            can_sign_out: false,
            account_id: None,
            signing_in: false,
            ad_playing: false,
            notes: Vec::new(),
        }
    }
}
