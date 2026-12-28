use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::{
    CatalogPage, CatalogRequest, CoordinatorEvent, LibraryAlbum, LibraryArtist, LibraryCounts, LibraryQuery, LyricsRequest, LyricsResult,
    PlatformId, PlaybackCommand, PlaybackSnapshot, QueueState, RemoteStatus, Result, RouteCapabilities, RouteId, ScanProgress, TrackRef,
};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EqBand {
    pub freq_hz: f64,
    pub gain_db: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDevice {
    pub name: String,
    pub is_default: bool,
}

/// Everything the backend pushes to the UI.
#[derive(Clone, Debug)]
pub enum BackendEvent {
    Coordinator(CoordinatorEvent),
    Scan(ScanProgress),
    Remote(RemoteStatus),
}

pub type EventSink = Arc<dyn Fn(BackendEvent) + Send + Sync>;
pub type Task<T> = Pin<Box<dyn Future<Output = Result<T>> + Send + 'static>>;

/// The whole surface the UI sees: the native counterpart of `window.cadence`.
///
/// `cadence-backend` implements it for real and `cadence-mock` with canned data. Calls that return
/// a [`Task`] do nothing until the task is polled; the UI hands them to [`Backend::spawn`]. The
/// exception is [`Backend::send_command`]: commands take their place in line in the order of the
/// calls. The rest must return at once and never touch disk or network.
pub trait Backend: Send + Sync + 'static {
    /// Run a future on the backend's runtime.
    fn spawn(&self, task: Pin<Box<dyn Future<Output = ()> + Send + 'static>>);
    /// One sink, set once at startup before the first event. Called from backend threads.
    fn subscribe(&self, sink: EventSink);
    /// Ask for spectrum frames. While false, the engine does no FFT work at all.
    fn set_spectrum_enabled(&self, enabled: bool);

    fn send_command(&self, command: PlaybackCommand) -> Task<()>;
    fn snapshot(&self) -> PlaybackSnapshot;
    fn queue(&self) -> Arc<QueueState>;
    fn capabilities(&self) -> Vec<RouteCapabilities>;

    fn library_tracks(&self, query: LibraryQuery) -> Task<Vec<Arc<TrackRef>>>;
    fn library_albums(&self, query: LibraryQuery) -> Task<Vec<Arc<LibraryAlbum>>>;
    fn library_artists(&self, query: LibraryQuery) -> Task<Vec<LibraryArtist>>;
    fn library_track(&self, id: String) -> Task<Option<Arc<TrackRef>>>;
    fn library_counts(&self) -> Task<LibraryCounts>;
    fn library_roots(&self) -> Vec<PathBuf>;
    /// Remember these folders and scan them. The UI owns the folder dialog.
    fn library_add_roots(&self, paths: Vec<PathBuf>) -> Task<()>;
    fn library_rescan(&self) -> Task<()>;
    fn library_remove_roots(&self, paths: Vec<PathBuf>) -> Task<()>;
    /// Attach a `.lrc` or `.txt` file to a local track and return the updated track.
    fn library_import_lyrics(&self, track_id: String, file: PathBuf) -> Task<Arc<TrackRef>>;
    /// Shift a local track's lyric timing; positive shows lines later.
    fn library_set_lyrics_offset(&self, track_id: String, offset_ms: f64) -> Task<Arc<TrackRef>>;

    fn set_eq(&self, bands: Vec<EqBand>) -> Task<()>;
    fn list_devices(&self) -> Task<Vec<AudioDevice>>;
    /// `None` is the system default.
    fn set_device(&self, name: Option<String>) -> Task<()>;

    /// Whether Apple Music plays losslessly, through Apple's Music app. `None` where that is not possible.
    fn apple_lossless(&self) -> Option<bool> {
        None
    }
    /// Takes effect with the next song.
    fn set_apple_lossless(&self, _enabled: bool) -> Task<()> {
        Box::pin(async { Ok(()) })
    }

    fn sign_in(&self, route: RouteId) -> Task<()>;
    fn sign_out(&self, route: RouteId) -> Task<()>;

    fn platform(&self) -> PlatformId;
    fn set_platform(&self, platform: PlatformId) -> Task<()>;

    fn catalog(&self, route: RouteId, request: CatalogRequest) -> Task<CatalogPage>;
    fn search_provider(&self, route: RouteId, text: String) -> Task<Vec<Arc<TrackRef>>>;
    /// The best lyrics across sources; `None` when no source has any.
    fn find_lyrics(&self, request: LyricsRequest) -> Task<Option<LyricsResult>>;

    fn remote_status(&self) -> RemoteStatus;
    fn remote_set_enabled(&self, enabled: bool) -> Task<RemoteStatus>;
    fn remote_start_pairing(&self) -> Task<RemoteStatus>;
    fn remote_cancel_pairing(&self) -> Task<RemoteStatus>;
    fn remote_revoke(&self, device_id: String) -> Task<RemoteStatus>;
    fn remote_handoff(&self, device_id: String) -> Task<RemoteStatus>;
    fn remote_reclaim(&self) -> Task<RemoteStatus>;

    /// Flush state, stop playback and end child processes. Returns within about a second.
    fn shutdown(&self);
}
