use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use cadence_protocol::{ArtworkRef, CadenceError, LyricLine, Result};
use parking_lot::Mutex;

use crate::graph::PcmWriter;

pub(crate) const CODE_AUDIO_KEY_REFUSED: &str = "audio-key-refused";
pub(crate) const CODE_PREMIUM_REQUIRED: &str = "no-subscription";
pub(crate) const CODE_SESSION_LOST: &str = "session-lost";
pub(crate) const CODE_TRACK_UNAVAILABLE: &str = "track-unavailable";

pub(crate) fn premium_required_error() -> CadenceError {
    CadenceError::fatal("Spotify Premium is required for this route.").with_code(CODE_PREMIUM_REQUIRED)
}

pub(crate) fn audio_key_refused_error() -> CadenceError {
    CadenceError::fatal("Spotify refused the audio key (upstream refusal — login itself succeeded)").with_code(CODE_AUDIO_KEY_REFUSED)
}

pub(crate) fn session_lost_error() -> CadenceError {
    CadenceError::new("Spotify session lost; sign in again if it does not reconnect.").with_code(CODE_SESSION_LOST)
}

pub(crate) fn unauthenticated_error() -> CadenceError {
    CadenceError::unauthenticated("No Spotify credentials configured.")
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum AuthChoice {
    AccessToken(String),
    UsernamePassword { username: String, password: String },
    Cached,
}

impl fmt::Debug for AuthChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AccessToken(_) => f.write_str("AuthChoice::AccessToken(<redacted>)"),
            Self::UsernamePassword { username, .. } => {
                f.debug_struct("AuthChoice::UsernamePassword").field("username", username).field("password", &"<redacted>").finish()
            }
            Self::Cached => f.write_str("AuthChoice::Cached"),
        }
    }
}

/// Shared ownership of the stream currently fed by librespot's synchronous sink.
#[derive(Clone, Default)]
pub(crate) struct SharedPcmWriter {
    inner: Arc<Mutex<Option<Box<dyn PcmWriter>>>>,
}

impl SharedPcmWriter {
    pub(crate) fn install(&self, writer: Box<dyn PcmWriter>) -> Option<Box<dyn PcmWriter>> {
        self.inner.lock().replace(writer)
    }

    pub(crate) fn take(&self) -> Option<Box<dyn PcmWriter>> {
        self.inner.lock().take()
    }

    pub(crate) fn end_current(&self) {
        if let Some(mut writer) = self.take() {
            writer.end();
        }
    }

    pub(crate) fn abort_current(&self) {
        if let Some(mut writer) = self.take() {
            writer.abort();
        }
    }

    pub(crate) fn write(&self, bytes: &[u8]) -> Result<()> {
        let mut guard = self.inner.lock();
        let Some(writer) = guard.as_mut() else {
            return Err(CadenceError::new("Spotify PCM stream is not open"));
        };
        writer.write(bytes)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SessionEvent {
    Loading { instance: u64, track_uri: String, position_ms: u32 },
    Playing { instance: u64, track_uri: String, position_ms: u32 },
    Paused { instance: u64, track_uri: String, position_ms: u32 },
    EndOfTrack { instance: u64, track_uri: String },
    Stopped { instance: u64, track_uri: String },
    Unavailable { instance: u64, track_uri: String },
    Position { instance: u64, track_uri: String, position_ms: u32 },
    Lost { instance: u64 },
}

pub(crate) type SessionListener = Arc<dyn Fn(SessionEvent) + Send + Sync>;

pub(crate) trait SpotifyPlayerControl: Send + Sync {
    fn load(&self, track_uri: &str, start_playing: bool, position_ms: u32) -> Result<()>;
    fn preload(&self, track_uri: &str) -> Result<()>;
    fn play(&self) -> Result<()>;
    fn pause(&self) -> Result<()>;
    fn stop(&self) -> Result<()>;
    fn seek(&self, position_ms: u32) -> Result<()>;
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct NamedId {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TrackMeta {
    pub id: String,
    pub uri: String,
    pub title: String,
    pub artists: Vec<NamedId>,
    pub album: Option<NamedId>,
    pub duration_ms: f64,
    pub track_number: Option<f64>,
    pub disc_number: Option<f64>,
    pub year: Option<f64>,
    pub artwork: Option<ArtworkRef>,
    pub available: Option<bool>,
    pub availability_detail: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct AlbumMeta {
    pub id: String,
    pub uri: String,
    pub title: String,
    pub artists: Vec<NamedId>,
    pub artwork: Option<ArtworkRef>,
    pub year: Option<f64>,
    pub track_uris: Vec<String>,
    pub item_count: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ArtistMeta {
    pub id: String,
    pub uri: String,
    pub name: String,
    pub artwork: Option<ArtworkRef>,
    pub top_track_uris: Vec<String>,
    pub album_uris: Vec<String>,
    pub single_uris: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PlaylistMeta {
    pub id: String,
    pub uri: String,
    pub title: String,
    pub owner: Option<String>,
    pub description: Option<String>,
    pub artwork: Option<ArtworkRef>,
    pub track_uris: Vec<String>,
    pub item_count: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PlaylistSummary {
    pub id: String,
    pub uri: String,
    pub title: String,
    pub owner: Option<String>,
    pub artwork: Option<ArtworkRef>,
    pub item_count: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LibraryPlaylistPage {
    pub playlists: Vec<PlaylistSummary>,
    pub next_offset: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchCatalogRequest {
    pub query: String,
    pub songs: bool,
    pub albums: bool,
    pub artists: bool,
    pub playlists: bool,
    pub limit: u32,
    pub offset: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchMeta {
    pub tracks: Vec<TrackMeta>,
    pub albums: Vec<AlbumMeta>,
    pub artists: Vec<ArtistMeta>,
    pub playlists: Vec<PlaylistMeta>,
    pub next_offset: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LyricsMeta {
    pub text: String,
    pub lines: Option<Vec<LyricLine>>,
    pub instrumental: bool,
}

#[async_trait]
pub(crate) trait SpotifySession: Send + Sync {
    fn instance_id(&self) -> u64;
    fn is_invalid(&self) -> bool;
    fn player(&self) -> Result<Arc<dyn SpotifyPlayerControl>>;
    async fn shutdown(&self);

    /// Verify availability and the audio key before playback. librespot reports most
    /// load failures only as an unqualified Unavailable player event.
    async fn check_track_key(&self, track_uri: &str) -> Result<()>;

    async fn search_catalog(&self, request: SearchCatalogRequest) -> Result<SearchMeta>;
    async fn track(&self, id_or_uri: &str) -> Result<TrackMeta>;
    async fn album(&self, id_or_uri: &str) -> Result<AlbumMeta>;
    async fn artist(&self, id_or_uri: &str) -> Result<ArtistMeta>;
    async fn playlist(&self, id_or_uri: &str) -> Result<PlaylistMeta>;
    async fn library_playlists(&self, offset: u32, limit: u32) -> Result<LibraryPlaylistPage>;
    async fn lyrics(&self, id_or_uri: &str) -> Result<LyricsMeta>;
}

#[async_trait]
pub(crate) trait SpotifyBackendFactory: Send + Sync {
    fn availability_detail(&self) -> Option<String> {
        None
    }

    async fn connect(&self, auth: AuthChoice, pcm: SharedPcmWriter, listener: SessionListener) -> Result<Arc<dyn SpotifySession>>;
}
