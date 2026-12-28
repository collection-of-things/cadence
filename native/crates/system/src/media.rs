use cadence_protocol::PlaybackStatus;
use percent_encoding::percent_decode_str;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use url::Url;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "linux")]
mod mpris;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "macos")]
use macos::MacControls as PlatformControlsImpl;
#[cfg(target_os = "linux")]
use mpris::MprisControls as PlatformControlsImpl;
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
use unsupported::UnsupportedControls as PlatformControlsImpl;
#[cfg(target_os = "windows")]
use windows::WindowsControls as PlatformControlsImpl;

/// The OS counts on from what it was last told, and shows whole seconds.
const POSITION_JUMP_TOLERANCE_MS: f64 = 1_000.0;
const PAUSED_POSITION_TOLERANCE_MS: f64 = 1.0;
const MAX_PUBLISHED_MS: f64 = 9_000_000_000_000.0;

/// Artwork location for Now Playing metadata. URLs are passed through unchanged; paths are
/// converted to properly escaped `file:` URLs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaArtwork {
    /// An absolute local path. Relative paths cannot be represented as a portable file URL and are
    /// omitted by the platform backends.
    Path(PathBuf),
    Url(Url),
}

impl MediaArtwork {
    /// The cover of a track, from the URL its source gave. Inline images are left out: the OS takes
    /// a place to read from.
    pub fn from_cover_url(url: &str) -> Option<Self> {
        if let Some(path) = url.strip_prefix("cadence-art://artwork/") {
            return Some(Self::Path(PathBuf::from(percent_decode_str(path).decode_utf8().ok()?.as_ref())));
        }
        let url = Url::parse(url).ok()?;
        matches!(url.scheme(), "file" | "http" | "https").then_some(Self::Url(url))
    }

    fn url_string(&self) -> Option<String> {
        match self {
            Self::Path(path) => Url::from_file_path(path).ok().map(|url| url.into()),
            Self::Url(url) => Some(url.as_str().to_owned()),
        }
    }
}

/// Current media metadata and playback state. Positions and durations are milliseconds.
#[derive(Clone, Debug, PartialEq)]
pub struct MediaInfo {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub artwork: Option<MediaArtwork>,
    pub duration_ms: f64,
    pub position_ms: f64,
    pub status: PlaybackStatus,
}

/// A command requested through OS media keys or a Now Playing control.
///
/// `SeekBy` and `SetPosition` use milliseconds. A negative `SeekBy` seeks backwards.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MediaCommand {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    SeekBy(f64),
    SetPosition(f64),
    Stop,
}

type CommandCallback = Arc<dyn Fn(MediaCommand) + Send + Sync + 'static>;

#[derive(Clone, Debug, PartialEq)]
struct ControlMetadata {
    title: String,
    artist: String,
    album: Option<String>,
    cover_url: Option<String>,
    duration: Option<Duration>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ControlPlayback {
    Stopped,
    Paused { progress: Option<Duration> },
    Playing { progress: Option<Duration> },
}

trait PlatformControls: Sized {
    fn new(on_command: CommandCallback) -> Option<Self>;
    fn set_metadata(&mut self, metadata: ControlMetadata);
    fn set_playback(&mut self, playback: ControlPlayback);
    fn detach(&mut self);
}

/// OS Now Playing registration and media-key handling.
///
/// Construct this on the UI/main thread. On macOS the remote-command center is tied to that
/// thread's run loop; on Windows a hidden message window is created on the constructing thread.
/// This object deliberately has no timer: updates are made only when the app calls [`update`].
///
/// [`update`]: Self::update
pub struct MediaSession {
    controls: PlatformControlsImpl,
    policy: MediaPolicy,
}

impl MediaSession {
    /// Register media controls. Returns `None` when this platform cannot provide a session or OS
    /// registration fails. Construction is a handful of synchronous object registrations and does
    /// not perform network or disk I/O.
    pub fn new(on_command: impl Fn(MediaCommand) + Send + Sync + 'static) -> Option<Self> {
        let callback: CommandCallback = Arc::new(on_command);
        let controls = PlatformControlsImpl::new(callback)?;
        Some(Self { controls, policy: MediaPolicy::default() })
    }

    /// Publish new metadata/state, or clear Now Playing with `None`.
    ///
    /// Position is republished only for a metadata/track change, a playback transition, or a jump
    /// that cannot be explained by normal elapsed playback. OS errors are best-effort, matching
    /// Electron media-key registration.
    pub fn update(&mut self, info: Option<&MediaInfo>) {
        match self.policy.plan(info, monotonic_ms()) {
            MediaPlan::Nothing => {}
            MediaPlan::Clear => {
                self.controls.set_metadata(empty_metadata());
                self.controls.set_playback(ControlPlayback::Stopped);
            }
            MediaPlan::Publish { metadata, playback } => {
                if let Some(info) = info {
                    if metadata {
                        self.controls.set_metadata(control_metadata(info));
                    }
                    if playback {
                        self.controls.set_playback(control_playback(info));
                    }
                }
            }
        }
    }
}

impl Drop for MediaSession {
    fn drop(&mut self) {
        self.controls.detach();
    }
}

fn empty_metadata() -> ControlMetadata {
    ControlMetadata { title: String::new(), artist: String::new(), album: None, cover_url: None, duration: None }
}

fn control_metadata(info: &MediaInfo) -> ControlMetadata {
    ControlMetadata {
        title: info.title.clone(),
        artist: info.artist.clone(),
        album: info.album.clone(),
        cover_url: info.artwork.as_ref().and_then(MediaArtwork::url_string),
        duration: positive_duration(info.duration_ms),
    }
}

fn control_playback(info: &MediaInfo) -> ControlPlayback {
    let progress = if matches!(info.status, PlaybackStatus::Playing | PlaybackStatus::Paused | PlaybackStatus::Buffering) {
        Some(duration_ms(info.position_ms))
    } else {
        None
    };
    match info.status {
        PlaybackStatus::Playing | PlaybackStatus::Buffering => ControlPlayback::Playing { progress },
        PlaybackStatus::Paused => ControlPlayback::Paused { progress },
        PlaybackStatus::Stopped | PlaybackStatus::Loading | PlaybackStatus::Error => ControlPlayback::Stopped,
    }
}

fn positive_duration(ms: f64) -> Option<Duration> {
    let ms = finite_ms(ms);
    (ms > 0.0).then(|| duration_ms(ms))
}

fn duration_ms(ms: f64) -> Duration {
    Duration::from_secs_f64(finite_ms(ms) / 1000.0)
}

fn finite_ms(ms: f64) -> f64 {
    if ms == f64::INFINITY {
        MAX_PUBLISHED_MS
    } else if ms.is_finite() && ms > 0.0 {
        ms.min(MAX_PUBLISHED_MS)
    } else {
        0.0
    }
}

fn monotonic_ms() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
}

#[derive(Clone, Debug)]
struct ObservedInfo {
    title: String,
    artist: String,
    album: Option<String>,
    artwork: Option<MediaArtwork>,
    duration_ms_bits: u64,
    status: PlaybackStatus,
    /// The position the OS was last given, and when. Small steps add up against it.
    position_ms: f64,
    published_at_ms: f64,
}

impl ObservedInfo {
    fn new(info: &MediaInfo, at_ms: f64) -> Self {
        Self {
            title: info.title.clone(),
            artist: info.artist.clone(),
            album: info.album.clone(),
            artwork: info.artwork.clone(),
            duration_ms_bits: info.duration_ms.to_bits(),
            position_ms: info.position_ms,
            status: info.status,
            published_at_ms: at_ms,
        }
    }

    fn same_metadata(&self, info: &MediaInfo) -> bool {
        self.title == info.title
            && self.artist == info.artist
            && self.album == info.album
            && self.artwork == info.artwork
            && self.duration_ms_bits == info.duration_ms.to_bits()
    }
}

#[derive(Debug, PartialEq, Eq)]
enum MediaPlan {
    Nothing,
    Clear,
    Publish { metadata: bool, playback: bool },
}

#[derive(Default)]
struct MediaPolicy {
    observed: Option<ObservedInfo>,
    published: bool,
}

impl MediaPolicy {
    fn plan(&mut self, info: Option<&MediaInfo>, at_ms: f64) -> MediaPlan {
        let Some(info) = info else {
            self.observed = None;
            if std::mem::take(&mut self.published) {
                return MediaPlan::Clear;
            }
            return MediaPlan::Nothing;
        };

        let first_publish = !self.published;
        let previous = self.observed.take();
        let metadata_changed = previous.as_ref().is_none_or(|old| !old.same_metadata(info));
        let playback_changed = previous.as_ref().is_none_or(|old| old.status != info.status);
        let position_jump = match previous.as_ref() {
            None => true,
            Some(_) if metadata_changed || playback_changed => true,
            Some(old) => position_jumped(old, info, at_ms),
        };

        let metadata = first_publish || metadata_changed;
        let playback = first_publish || playback_changed || position_jump;
        let mut observed = ObservedInfo::new(info, at_ms);
        if let Some(old) = previous.filter(|_| !playback) {
            observed.position_ms = old.position_ms;
            observed.published_at_ms = old.published_at_ms;
        }
        self.observed = Some(observed);
        if metadata || playback {
            self.published = true;
            MediaPlan::Publish { metadata, playback }
        } else {
            MediaPlan::Nothing
        }
    }
}

fn position_jumped(old: &ObservedInfo, info: &MediaInfo, at_ms: f64) -> bool {
    if matches!(old.status, PlaybackStatus::Playing | PlaybackStatus::Buffering) {
        let expected = old.position_ms + (at_ms - old.published_at_ms).max(0.0);
        (info.position_ms - expected).abs() > POSITION_JUMP_TOLERANCE_MS
    } else {
        (info.position_ms - old.position_ms).abs() > PAUSED_POSITION_TOLERANCE_MS
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
mod unsupported {
    use super::{CommandCallback, ControlMetadata, ControlPlayback, PlatformControls};

    pub(super) struct UnsupportedControls;

    impl PlatformControls for UnsupportedControls {
        fn new(on_command: CommandCallback) -> Option<Self> {
            let _ = on_command;
            None
        }

        fn set_metadata(&mut self, metadata: ControlMetadata) {
            let _ = metadata;
        }
        fn set_playback(&mut self, playback: ControlPlayback) {
            let _ = playback;
        }
        fn detach(&mut self) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(status: PlaybackStatus, position_ms: f64) -> MediaInfo {
        MediaInfo {
            title: "track".into(),
            artist: "artist".into(),
            album: None,
            artwork: None,
            duration_ms: 100_000.0,
            position_ms,
            status,
        }
    }

    #[test]
    fn covers_the_os_can_read_keep_their_place() {
        let read = |url| MediaArtwork::from_cover_url(url).and_then(|art| art.url_string());
        assert_eq!(read("https://example.test/a.jpg").as_deref(), Some("https://example.test/a.jpg"));
        assert_eq!(read("data:image/png;base64,AAAA"), None);
        if cfg!(unix) {
            assert_eq!(read("cadence-art://artwork/%2Fart%2Fa%20b%25.png").as_deref(), Some("file:///art/a%20b%25.png"));
        }
    }

    #[test]
    fn initial_track_publishes_metadata_and_playback() {
        let mut policy = MediaPolicy::default();
        let current = info(PlaybackStatus::Playing, 1_000.0);
        assert_eq!(policy.plan(Some(&current), 0.0), MediaPlan::Publish { metadata: true, playback: true });
    }

    #[test]
    fn ordinary_playback_progress_does_not_republish_position() {
        let mut policy = MediaPolicy::default();
        let mut current = info(PlaybackStatus::Playing, 1_000.0);
        assert!(matches!(policy.plan(Some(&current), 0.0), MediaPlan::Publish { .. }));
        current.position_ms = 2_000.0;
        assert_eq!(policy.plan(Some(&current), 1_000.0), MediaPlan::Nothing);
    }

    #[test]
    fn a_stall_reported_in_small_steps_republishes_once_it_adds_up() {
        let mut policy = MediaPolicy::default();
        let current = info(PlaybackStatus::Playing, 1_000.0);
        assert!(matches!(policy.plan(Some(&current), 0.0), MediaPlan::Publish { .. }));
        for at_ms in [250.0, 500.0, 750.0, 1_000.0] {
            assert_eq!(policy.plan(Some(&current), at_ms), MediaPlan::Nothing);
        }
        assert_eq!(policy.plan(Some(&current), 1_250.0), MediaPlan::Publish { metadata: false, playback: true });
        assert_eq!(policy.plan(Some(&current), 1_500.0), MediaPlan::Nothing);
    }

    #[test]
    fn buffering_progress_is_projected_as_playing() {
        let mut policy = MediaPolicy::default();
        let mut current = info(PlaybackStatus::Buffering, 1_000.0);
        assert!(matches!(policy.plan(Some(&current), 0.0), MediaPlan::Publish { .. }));
        current.position_ms = 2_000.0;
        assert_eq!(policy.plan(Some(&current), 1_000.0), MediaPlan::Nothing);
    }

    #[test]
    fn seek_republish_position_but_not_metadata() {
        let mut policy = MediaPolicy::default();
        let mut current = info(PlaybackStatus::Playing, 1_000.0);
        assert!(matches!(policy.plan(Some(&current), 0.0), MediaPlan::Publish { .. }));
        current.position_ms = 30_000.0;
        assert_eq!(policy.plan(Some(&current), 1_000.0), MediaPlan::Publish { metadata: false, playback: true });
    }

    #[test]
    fn paused_position_jump_is_detected_without_clock_projection() {
        let mut policy = MediaPolicy::default();
        let mut current = info(PlaybackStatus::Paused, 1_000.0);
        assert!(matches!(policy.plan(Some(&current), 0.0), MediaPlan::Publish { .. }));
        current.position_ms = 1_050.0;
        assert_eq!(policy.plan(Some(&current), 10_000.0), MediaPlan::Publish { metadata: false, playback: true });
    }

    #[test]
    fn pause_and_track_changes_republish_position() {
        let mut policy = MediaPolicy::default();
        let mut current = info(PlaybackStatus::Playing, 1_000.0);
        assert!(matches!(policy.plan(Some(&current), 0.0), MediaPlan::Publish { .. }));
        current.status = PlaybackStatus::Paused;
        assert!(matches!(policy.plan(Some(&current), 1_000.0), MediaPlan::Publish { playback: true, .. }));
        current.status = PlaybackStatus::Playing;
        current.title = "next".into();
        current.position_ms = 0.0;
        assert_eq!(policy.plan(Some(&current), 2_000.0), MediaPlan::Publish { metadata: true, playback: true });
    }

    #[test]
    fn none_clears_once() {
        let mut policy = MediaPolicy::default();
        let current = info(PlaybackStatus::Playing, 1_000.0);
        assert!(matches!(policy.plan(Some(&current), 0.0), MediaPlan::Publish { .. }));
        assert_eq!(policy.plan(None, 1_000.0), MediaPlan::Clear);
        assert_eq!(policy.plan(None, 2_000.0), MediaPlan::Nothing);
    }

    #[test]
    fn nonfinite_and_negative_times_are_sanitized() {
        assert_eq!(duration_ms(f64::NAN), Duration::ZERO);
        assert_eq!(duration_ms(-10.0), Duration::ZERO);
        assert_eq!(positive_duration(f64::INFINITY), Some(duration_ms(MAX_PUBLISHED_MS)));
    }
}
