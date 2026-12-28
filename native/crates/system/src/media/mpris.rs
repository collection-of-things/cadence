use super::{CommandCallback, ControlMetadata, ControlPlayback, MediaCommand, PlatformControls};
use std::collections::HashMap;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use zbus::object_server::SignalEmitter;
use zbus::{ObjectPath, Variant, connection, interface};

const CONTROL_QUEUE_LEN: usize = 16;
const MPRIS_PATH: &str = "/org/mpris/MediaPlayer2";

/// Event-driven MPRIS service. Unlike souvlaki's Linux backend this never uses a timed receive:
/// the control task sleeps in `recv` until `update` or drop sends work, while zbus's runtime waits
/// on the D-Bus socket for method calls.
pub(super) struct MprisControls {
    sender: async_channel::Sender<InternalEvent>,
    service_thread: Option<JoinHandle<()>>,
}

impl PlatformControls for MprisControls {
    fn new(on_command: CommandCallback) -> Option<Self> {
        let (sender, receiver) = async_channel::bounded(CONTROL_QUEUE_LEN);
        let service_thread = thread::Builder::new()
            .name("cadence-mpris".into())
            .spawn(move || {
                let _ = zbus::block_on(run_service(on_command, receiver));
            })
            .ok()?;
        Some(Self { sender, service_thread: Some(service_thread) })
    }

    fn set_metadata(&mut self, metadata: ControlMetadata) {
        self.send(InternalEvent::ChangeMetadata(metadata));
    }

    fn set_playback(&mut self, playback: ControlPlayback) {
        self.send(InternalEvent::ChangePlayback(playback));
    }

    fn detach(&mut self) {
        if let Some(thread) = self.service_thread.take() {
            self.send(InternalEvent::Kill);
            let _ = thread.join();
        }
    }
}

impl MprisControls {
    fn send(&self, event: InternalEvent) {
        // If a stalled service ever fills the small queue, the oldest update is the correct one to
        // lose: media state is last-write-wins. `force_send` itself never waits.
        let _ = self.sender.force_send(event);
    }
}

#[derive(Clone, Debug, PartialEq)]
enum InternalEvent {
    ChangeMetadata(ControlMetadata),
    ChangePlayback(ControlPlayback),
    Kill,
}

#[derive(Clone, Debug)]
struct ServiceState {
    metadata: ControlMetadata,
    playback: ControlPlayback,
    playback_updated_at: Instant,
}

struct AppInterface;

#[interface(name = "org.mpris.MediaPlayer2")]
impl AppInterface {
    fn raise(&self) {}
    fn quit(&self) {}

    #[zbus(property)]
    fn can_quit(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_raise(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn has_tracklist(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn identity(&self) -> &'static str {
        "Cadence"
    }

    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<&'static str> {
        Vec::new()
    }

    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<&'static str> {
        Vec::new()
    }
}

struct PlayerInterface {
    state: ServiceState,
    event_handler: CommandCallback,
}

impl PlayerInterface {
    fn send_event(&self, event: MediaCommand) {
        (self.event_handler)(event);
    }

    fn current_position(&self) -> Option<Duration> {
        match self.state.playback {
            ControlPlayback::Playing { progress: Some(position) } => Some(position + self.state.playback_updated_at.elapsed()),
            ControlPlayback::Paused { progress: Some(position) } => Some(position),
            _ => None,
        }
    }
}

#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl PlayerInterface {
    fn next(&self) {
        self.send_event(MediaCommand::Next);
    }
    fn previous(&self) {
        self.send_event(MediaCommand::Previous);
    }
    fn pause(&self) {
        self.send_event(MediaCommand::Pause);
    }
    fn play_pause(&self) {
        self.send_event(MediaCommand::Toggle);
    }
    fn stop(&self) {
        self.send_event(MediaCommand::Stop);
    }
    fn play(&self) {
        self.send_event(MediaCommand::Play);
    }

    fn seek(&self, offset_microseconds: i64) {
        self.send_event(MediaCommand::SeekBy(offset_microseconds as f64 / 1000.0));
    }

    fn set_position(&self, _track_id: ObjectPath<'_>, position_microseconds: i64) {
        if position_microseconds < 0 {
            return;
        }
        if self.state.metadata.duration.and_then(duration_micros).is_some_and(|duration| position_microseconds > duration) {
            return;
        }
        self.send_event(MediaCommand::SetPosition(position_microseconds as f64 / 1000.0));
    }

    #[zbus(signal)]
    async fn seeked(emitter: &SignalEmitter<'_>, position_microseconds: i64) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> &'static str {
        match self.state.playback {
            ControlPlayback::Playing { .. } => "Playing",
            ControlPlayback::Paused { .. } => "Paused",
            ControlPlayback::Stopped => "Stopped",
        }
    }

    #[zbus(property)]
    fn rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<&'static str, Variant<'static>> {
        let mut dict = HashMap::new();
        let metadata = &self.state.metadata;
        // MPRIS requires a track object path for SetPosition. Cadence has no D-Bus object per
        // track, so the valid root path is the stable placeholder used here.
        dict.insert("mpris:trackid", Variant::new(ObjectPath::from_static_str_unchecked("/")));
        if let Some(length) = metadata.duration.and_then(duration_micros) {
            dict.insert("mpris:length", Variant::new(length));
        }
        if let Some(cover_url) = &metadata.cover_url {
            dict.insert("mpris:artUrl", Variant::new(cover_url.clone()));
        }
        if !metadata.title.is_empty() {
            dict.insert("xesam:title", Variant::new(metadata.title.clone()));
        }
        if !metadata.artist.is_empty() {
            dict.insert("xesam:artist", Variant::new(vec![metadata.artist.clone()]));
        }
        if let Some(album) = &metadata.album {
            dict.insert("xesam:album", Variant::new(album.clone()));
        }
        dict
    }

    #[zbus(property)]
    fn volume(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn position(&self) -> i64 {
        self.current_position().and_then(duration_micros).unwrap_or(0)
    }

    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_seek(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_control(&self) -> bool {
        true
    }
}

fn duration_micros(duration: Duration) -> Option<i64> {
    i64::try_from(duration.as_micros()).ok()
}

async fn run_service(event_handler: CommandCallback, control_events: async_channel::Receiver<InternalEvent>) -> zbus::Result<()> {
    let app = AppInterface;
    let player = PlayerInterface {
        state: ServiceState {
            metadata: ControlMetadata { title: String::new(), artist: String::new(), album: None, cover_url: None, duration: None },
            playback: ControlPlayback::Stopped,
            playback_updated_at: Instant::now(),
        },
        event_handler,
    };
    let connection = connection::Builder::session()
        .serve_at(MPRIS_PATH, app)
        .serve_at(MPRIS_PATH, player)
        .name("org.mpris.MediaPlayer2.cadence")
        .build()
        .await?;

    loop {
        let event = match control_events.recv().await {
            Ok(event) => event,
            Err(_) => break,
        };
        if event == InternalEvent::Kill {
            break;
        }

        let interface_ref = connection.object_server().interface::<_, PlayerInterface>(MPRIS_PATH).await?;
        let emitter = interface_ref.signal_emitter();
        let mut interface = interface_ref.get_mut().await;
        match event {
            InternalEvent::ChangeMetadata(metadata) => {
                interface.state.metadata = metadata;
                interface.metadata_changed(emitter).await?;
            }
            InternalEvent::ChangePlayback(playback) => {
                interface.state.playback = playback;
                interface.state.playback_updated_at = Instant::now();
                interface.playback_status_changed(emitter).await?;
                let progress = match playback {
                    ControlPlayback::Playing { progress } | ControlPlayback::Paused { progress } => progress,
                    ControlPlayback::Stopped => None,
                };
                if let Some(position) = progress.and_then(duration_micros) {
                    PlayerInterface::seeked(emitter, position).await?;
                }
            }
            InternalEvent::Kill => break,
        }
    }

    Ok(())
}
