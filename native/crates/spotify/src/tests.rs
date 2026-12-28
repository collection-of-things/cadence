use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use async_trait::async_trait;
use cadence_protocol::{
    AdapterEvent, AdapterSink, Availability, BitDepth, CadenceError, CatalogCollection, CatalogEntry, CatalogEntryKind, CatalogRequest,
    PlaybackLease, PlaybackStatus, ProviderId, QueueItem, Result, RouteAdapter, RouteId, RouteState, TrackRef, TrackSource, Tri,
    VisualsKind,
};
use parking_lot::Mutex;
use tempfile::TempDir;

use crate::adapter::{SignInFlow, SpotifyAdapter};
use crate::backend::{
    AlbumMeta, ArtistMeta, AuthChoice, LibraryPlaylistPage, LyricsMeta, PlaylistMeta, SearchCatalogRequest, SearchMeta, SessionEvent,
    SessionListener, SharedPcmWriter, SpotifyBackendFactory, SpotifyPlayerControl, SpotifySession, TrackMeta, audio_key_refused_error,
    premium_required_error,
};
use crate::catalog_convert::track_ref;
use crate::credentials::{CredentialSource, SuppliedCredentials};
use crate::graph::{PcmEvent, PcmGraph, PcmSpec, PcmWriter};

#[derive(Default)]
struct FakeStreamState {
    writes: Mutex<Vec<usize>>,
    ended: AtomicBool,
    aborted: AtomicBool,
}

struct FakeWriter {
    state: Arc<FakeStreamState>,
}

impl PcmWriter for FakeWriter {
    fn write(&mut self, bytes: &[u8]) -> Result<()> {
        if self.state.ended.load(Ordering::SeqCst) || self.state.aborted.load(Ordering::SeqCst) {
            return Err(CadenceError::new("stream is closed"));
        }
        self.state.writes.lock().push(bytes.len());
        Ok(())
    }

    fn end(&mut self) {
        self.state.ended.store(true, Ordering::SeqCst);
    }

    fn abort(&mut self) {
        self.state.aborted.store(true, Ordering::SeqCst);
    }
}

type PcmSubscriber = Arc<dyn Fn(PcmEvent) + Send + Sync>;
type SearchCall = (String, bool, bool, bool, bool, u32, u32);

#[derive(Default)]
struct FakeGraph {
    subscribers: Mutex<Vec<PcmSubscriber>>,
    streams: Mutex<Vec<Arc<FakeStreamState>>>,
    specs: Mutex<Vec<PcmSpec>>,
    ops: Mutex<Vec<String>>,
}

impl FakeGraph {
    fn emit(&self, event: PcmEvent) {
        for subscriber in self.subscribers.lock().iter() {
            subscriber(event.clone());
        }
    }

    fn stream(&self, index: usize) -> Arc<FakeStreamState> {
        self.streams.lock()[index].clone()
    }

    fn ops(&self) -> Vec<String> {
        self.ops.lock().clone()
    }
}

#[async_trait]
impl PcmGraph for FakeGraph {
    async fn open_stream(&self, spec: PcmSpec) -> Result<Box<dyn PcmWriter>> {
        self.specs.lock().push(spec);
        let state = Arc::new(FakeStreamState::default());
        self.streams.lock().push(state.clone());
        Ok(Box::new(FakeWriter { state }))
    }

    async fn play(&self, generation_id: i64) -> Result<()> {
        self.ops.lock().push(format!("play:{generation_id}"));
        Ok(())
    }

    async fn pause(&self, generation_id: i64) -> Result<()> {
        self.ops.lock().push(format!("pause:{generation_id}"));
        Ok(())
    }

    async fn stop(&self, generation_id: i64) -> Result<()> {
        self.ops.lock().push(format!("stop:{generation_id}"));
        Ok(())
    }

    async fn set_volume(&self, volume: f64) -> Result<()> {
        self.ops.lock().push(format!("volume:{volume}"));
        Ok(())
    }

    fn subscribe(&self, f: Arc<dyn Fn(PcmEvent) + Send + Sync>) {
        self.subscribers.lock().push(f);
    }
}

#[derive(Default)]
struct FakePlayer {
    calls: Mutex<Vec<String>>,
}

impl FakePlayer {
    fn calls(&self) -> Vec<String> {
        self.calls.lock().clone()
    }
}

impl SpotifyPlayerControl for FakePlayer {
    fn load(&self, track_uri: &str, start_playing: bool, position_ms: u32) -> Result<()> {
        self.calls.lock().push(format!("load:{track_uri}:{start_playing}:{position_ms}"));
        Ok(())
    }

    fn preload(&self, track_uri: &str) -> Result<()> {
        self.calls.lock().push(format!("preload:{track_uri}"));
        Ok(())
    }

    fn play(&self) -> Result<()> {
        self.calls.lock().push("play".into());
        Ok(())
    }

    fn pause(&self) -> Result<()> {
        self.calls.lock().push("pause".into());
        Ok(())
    }

    fn stop(&self) -> Result<()> {
        self.calls.lock().push("stop".into());
        Ok(())
    }

    fn seek(&self, position_ms: u32) -> Result<()> {
        self.calls.lock().push(format!("seek:{position_ms}"));
        Ok(())
    }
}

struct FakeSession {
    instance: u64,
    invalid: AtomicBool,
    shutdowns: AtomicUsize,
    player: Arc<FakePlayer>,
    key_error: Mutex<Option<CadenceError>>,
    key_calls: Mutex<Vec<String>>,
    search_result: Mutex<SearchMeta>,
    search_calls: Mutex<Vec<SearchCall>>,
    tracks: Mutex<HashMap<String, TrackMeta>>,
    track_calls: Mutex<Vec<String>>,
    album_result: Mutex<AlbumMeta>,
    artist_result: Mutex<ArtistMeta>,
    playlist_result: Mutex<PlaylistMeta>,
    library_result: Mutex<LibraryPlaylistPage>,
    lyrics_result: Mutex<LyricsMeta>,
}

impl FakeSession {
    fn new(instance: u64) -> Self {
        Self {
            instance,
            invalid: AtomicBool::new(false),
            shutdowns: AtomicUsize::new(0),
            player: Arc::new(FakePlayer::default()),
            key_error: Mutex::new(None),
            key_calls: Mutex::new(Vec::new()),
            search_result: Mutex::new(SearchMeta::default()),
            search_calls: Mutex::new(Vec::new()),
            tracks: Mutex::new(HashMap::new()),
            track_calls: Mutex::new(Vec::new()),
            album_result: Mutex::new(AlbumMeta::default()),
            artist_result: Mutex::new(ArtistMeta::default()),
            playlist_result: Mutex::new(PlaylistMeta::default()),
            library_result: Mutex::new(LibraryPlaylistPage::default()),
            lyrics_result: Mutex::new(LyricsMeta::default()),
        }
    }
}

#[async_trait]
impl SpotifySession for FakeSession {
    fn instance_id(&self) -> u64 {
        self.instance
    }

    fn is_invalid(&self) -> bool {
        self.invalid.load(Ordering::SeqCst)
    }

    fn player(&self) -> Result<Arc<dyn SpotifyPlayerControl>> {
        Ok(self.player.clone())
    }

    async fn shutdown(&self) {
        self.invalid.store(true, Ordering::SeqCst);
        self.shutdowns.fetch_add(1, Ordering::SeqCst);
    }

    async fn check_track_key(&self, track_uri: &str) -> Result<()> {
        self.key_calls.lock().push(track_uri.into());
        match self.key_error.lock().clone() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    async fn search_catalog(&self, request: SearchCatalogRequest) -> Result<SearchMeta> {
        self.search_calls.lock().push((
            request.query,
            request.songs,
            request.albums,
            request.artists,
            request.playlists,
            request.limit,
            request.offset,
        ));
        Ok(self.search_result.lock().clone())
    }

    async fn track(&self, id_or_uri: &str) -> Result<TrackMeta> {
        self.track_calls.lock().push(id_or_uri.into());
        if let Some(track) = self.tracks.lock().get(id_or_uri) {
            return Ok(track.clone());
        }
        Ok(TrackMeta {
            id: id_or_uri.trim_start_matches("spotify:track:").into(),
            uri: if id_or_uri.starts_with("spotify:") { id_or_uri.into() } else { format!("spotify:track:{id_or_uri}") },
            title: format!("Track {id_or_uri}"),
            duration_ms: 180_000.0,
            ..TrackMeta::default()
        })
    }

    async fn album(&self, _id_or_uri: &str) -> Result<AlbumMeta> {
        Ok(self.album_result.lock().clone())
    }

    async fn artist(&self, _id_or_uri: &str) -> Result<ArtistMeta> {
        Ok(self.artist_result.lock().clone())
    }

    async fn playlist(&self, _id_or_uri: &str) -> Result<PlaylistMeta> {
        Ok(self.playlist_result.lock().clone())
    }

    async fn library_playlists(&self, _offset: u32, _limit: u32) -> Result<LibraryPlaylistPage> {
        Ok(self.library_result.lock().clone())
    }

    async fn lyrics(&self, _id_or_uri: &str) -> Result<LyricsMeta> {
        Ok(self.lyrics_result.lock().clone())
    }
}

struct FakeFactory {
    availability: Mutex<Option<String>>,
    connect_error: Mutex<Option<CadenceError>>,
    sessions: Mutex<Vec<Arc<FakeSession>>>,
    auths: Mutex<Vec<AuthChoice>>,
    listeners: Mutex<Vec<SessionListener>>,
    next_instance: AtomicU64,
}

impl Default for FakeFactory {
    fn default() -> Self {
        Self {
            availability: Mutex::new(None),
            connect_error: Mutex::new(None),
            sessions: Mutex::new(Vec::new()),
            auths: Mutex::new(Vec::new()),
            listeners: Mutex::new(Vec::new()),
            next_instance: AtomicU64::new(1),
        }
    }
}

impl FakeFactory {
    fn session(&self, index: usize) -> Arc<FakeSession> {
        self.sessions.lock()[index].clone()
    }

    fn connect_count(&self) -> usize {
        self.sessions.lock().len()
    }

    fn emit(&self, index: usize, event: SessionEvent) {
        let listener = self.listeners.lock()[index].clone();
        listener(event);
    }
}

#[async_trait]
impl SpotifyBackendFactory for FakeFactory {
    fn availability_detail(&self) -> Option<String> {
        self.availability.lock().clone()
    }

    async fn connect(&self, auth: AuthChoice, _pcm: SharedPcmWriter, listener: SessionListener) -> Result<Arc<dyn SpotifySession>> {
        if let Some(error) = self.connect_error.lock().clone() {
            return Err(error);
        }
        self.auths.lock().push(auth);
        let instance = self.next_instance.fetch_add(1, Ordering::SeqCst);
        let session = Arc::new(FakeSession::new(instance));
        self.sessions.lock().push(session.clone());
        self.listeners.lock().push(listener);
        Ok(session)
    }
}

struct FakeSignIn {
    token: Mutex<Result<String>>,
}

impl FakeSignIn {
    fn token(token: &str) -> Self {
        Self { token: Mutex::new(Ok(token.into())) }
    }
}

#[async_trait]
impl SignInFlow for FakeSignIn {
    async fn access_token(&self) -> Result<String> {
        self.token.lock().clone()
    }
}

struct Fixture {
    adapter: Arc<SpotifyAdapter>,
    graph: Arc<FakeGraph>,
    factory: Arc<FakeFactory>,
    events: Arc<Mutex<Vec<AdapterEvent>>>,
    _dir: TempDir,
}

fn fixture(credentials: CredentialSource) -> Fixture {
    fixture_with_sign_in(credentials, Arc::new(FakeSignIn::token("oauth-token")))
}

fn fixture_with_sign_in(credentials: CredentialSource, sign_in: Arc<dyn SignInFlow>) -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let graph = Arc::new(FakeGraph::default());
    let factory = Arc::new(FakeFactory::default());
    let adapter = SpotifyAdapter::with_parts(graph.clone(), dir.path().to_path_buf(), credentials, factory.clone(), sign_in);
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink_events = events.clone();
    let sink: AdapterSink = Arc::new(move |event| sink_events.lock().push(event));
    adapter.set_event_sink(sink);
    Fixture { adapter, graph, factory, events, _dir: dir }
}

fn credentials() -> CredentialSource {
    CredentialSource::Supplied(SuppliedCredentials::access_token("session-token"))
}

fn track(id: &str) -> Arc<TrackRef> {
    Arc::new(TrackRef {
        id: format!("spotify-librespot:{id}"),
        route: RouteId::SpotifyLibrespot,
        provider: ProviderId::Spotify,
        title: format!("Song {id}"),
        artists: Vec::new(),
        album: None,
        duration_ms: 200_000.0,
        track_number: None,
        disc_number: None,
        year: None,
        genre: None,
        artwork: None,
        source: TrackSource::Provider {
            provider_item_id: id.into(),
            uri: Some(format!("spotify:track:{id}")),
            catalog_id: Some(id.into()),
        },
        replay_gain_db: None,
        lyrics: None,
        lyrics_offset_ms: None,
        availability: Availability::Available,
        availability_detail: None,
    })
}

fn item(id: &str, queue_id: &str) -> QueueItem {
    QueueItem { queue_id: queue_id.into(), track: track(id), origin: None }
}

fn lease(generation_id: i64, queue_id: &str) -> PlaybackLease {
    PlaybackLease { generation_id, route: RouteId::SpotifyLibrespot, queue_id: queue_id.into(), issued_at_ms: 1.0 }
}

fn events_of<T>(events: &Arc<Mutex<Vec<AdapterEvent>>>, matches: T) -> Vec<AdapterEvent>
where
    T: Fn(&AdapterEvent) -> bool,
{
    events.lock().iter().filter(|event| matches(event)).cloned().collect()
}

#[tokio::test]
async fn capabilities_are_unauthenticated_with_pcm_and_fft_when_credentials_are_missing() {
    let fx = fixture(CredentialSource::None);
    let caps = fx.adapter.capabilities().await;
    assert_eq!(caps.route, RouteId::SpotifyLibrespot);
    assert_eq!(caps.state, RouteState::Unauthenticated);
    assert_eq!(caps.state_detail.as_deref(), Some("No Spotify credentials configured."));
    assert_eq!(caps.audio.pcm_access, Tri::Yes);
    assert_eq!(caps.audio.eq, Tri::Yes);
    assert_eq!(caps.visuals.kind, VisualsKind::PcmFft);
    assert_eq!(caps.playback.engine, cadence_protocol::PlaybackEngine::NativePcm);
    assert!(caps.notes.len() >= 3);
    assert_eq!(fx.factory.connect_count(), 0);
}

#[tokio::test]
async fn unavailable_backend_mirrors_the_missing_binary_capability_case() {
    let fx = fixture(credentials());
    *fx.factory.availability.lock() = Some("librespot binary not found (set CADENCE_LIBRESPOT_BIN or install librespot).".into());
    let caps = fx.adapter.capabilities().await;
    assert_eq!(caps.state, RouteState::Unavailable);
    assert_eq!(caps.playback.engine, cadence_protocol::PlaybackEngine::None);
    assert!(!caps.playback.can_play);
    assert_eq!(caps.visuals.kind, VisualsKind::Ambient);
}

#[tokio::test]
async fn construction_is_inert() {
    let fx = fixture(credentials());
    assert_eq!(fx.factory.connect_count(), 0);
    assert!(fx.graph.specs.lock().is_empty());
    assert!(!fx._dir.path().join("credentials.json").exists());
}

#[tokio::test]
async fn play_checks_the_key_opens_pcm_and_loads_the_track_directly() {
    let fx = fixture(credentials());
    let item = item("track1", "q1");
    fx.adapter.play(&item, &lease(11, "q1"), Some(12_345.0)).await.expect("play");

    assert_eq!(fx.factory.connect_count(), 1);
    assert!(matches!(fx.factory.auths.lock()[0], AuthChoice::AccessToken(_)));
    let session = fx.factory.session(0);
    assert_eq!(session.key_calls.lock().as_slice(), &["spotify:track:track1".to_string()]);
    assert_eq!(session.player.calls()[0], "load:spotify:track:track1:true:12345");
    assert_eq!(fx.graph.specs.lock().len(), 1);
    let spec = fx.graph.specs.lock()[0].clone();
    assert_eq!(spec.generation_id, 11);
    assert_eq!(spec.sample_rate_hz, 44_100);
    assert_eq!(spec.channels, 2);
    assert_eq!(spec.bit_depth, BitDepth::Bits(16));

    let started = events_of(&fx.events, |event| matches!(event, AdapterEvent::Started { .. }));
    assert_eq!(started.len(), 1);
    match &started[0] {
        AdapterEvent::Started { generation_id, duration_ms, queue_id, .. } => {
            assert_eq!(*generation_id, 11);
            assert_eq!(*duration_ms, Some(200_000.0));
            assert_eq!(*queue_id, None);
        }
        _ => unreachable!(),
    }
}

#[tokio::test]
async fn pause_resume_seek_and_volume_reach_player_and_graph_for_the_current_generation() {
    let fx = fixture(credentials());
    let item = item("track1", "q1");
    let lease = lease(3, "q1");
    fx.adapter.play(&item, &lease, None).await.expect("play");
    fx.adapter.pause(&lease).await.expect("pause");
    fx.adapter.resume(&lease).await.expect("resume");
    fx.adapter.seek(&lease, 44_400.2).await.expect("seek");
    fx.adapter.set_volume(0.4).await.expect("volume");

    assert_eq!(fx.factory.session(0).player.calls()[1..], ["pause", "play", "seek:44400"]);
    assert_eq!(fx.graph.ops(), ["pause:3", "play:3", "volume:0.4"]);
}

#[tokio::test]
async fn commands_for_a_stale_generation_are_noops() {
    let fx = fixture(credentials());
    let item = item("track1", "q1");
    fx.adapter.play(&item, &lease(3, "q1"), None).await.expect("play");
    let stale = lease(2, "q0");
    fx.adapter.pause(&stale).await.expect("pause");
    fx.adapter.resume(&stale).await.expect("resume");
    fx.adapter.seek(&stale, 1.0).await.expect("seek");
    assert_eq!(fx.factory.session(0).player.calls().len(), 1);
    assert!(fx.graph.ops().is_empty());
}

#[tokio::test]
async fn stop_ends_the_stream_stops_the_player_and_stops_the_graph() {
    let fx = fixture(credentials());
    let item = item("track1", "q1");
    let lease = lease(7, "q1");
    fx.adapter.play(&item, &lease, None).await.expect("play");
    fx.adapter.stop(&lease).await.expect("stop");

    assert!(fx.factory.session(0).player.calls().contains(&"stop".to_string()));
    assert!(fx.graph.ops().contains(&"stop:7".to_string()));
    let stream = fx.graph.stream(0);
    assert!(stream.ended.load(Ordering::SeqCst));
    assert!(!stream.aborted.load(Ordering::SeqCst));
}

#[tokio::test]
async fn player_end_of_track_finishes_the_stream_and_graph_end_is_forwarded() {
    let fx = fixture(credentials());
    let item = item("track1", "q1");
    fx.adapter.play(&item, &lease(9, "q1"), None).await.expect("play");
    fx.factory.emit(0, SessionEvent::EndOfTrack { instance: 1, track_uri: "spotify:track:track1".into() });
    assert!(fx.graph.stream(0).ended.load(Ordering::SeqCst));

    fx.graph.emit(PcmEvent::TrackEnded { generation_id: 9, queue_id: Some("q1".into()) });
    let ended = events_of(&fx.events, |event| matches!(event, AdapterEvent::Ended { .. }));
    assert_eq!(ended.len(), 1);
    match &ended[0] {
        AdapterEvent::Ended { generation_id, queue_id, .. } => {
            assert_eq!(*generation_id, 9);
            assert_eq!(queue_id.as_deref(), Some("q1"));
        }
        _ => unreachable!(),
    }
}

#[tokio::test]
async fn stale_player_and_graph_events_are_filtered_by_generation_and_session_instance() {
    let fx = fixture(credentials());
    let first = item("track1", "q1");
    fx.adapter.play(&first, &lease(1, "q1"), None).await.expect("first play");
    fx.factory.session(0).invalid.store(true, Ordering::SeqCst);
    let second = item("track2", "q2");
    fx.adapter.play(&second, &lease(2, "q2"), None).await.expect("second play");

    let before = fx.events.lock().len();
    fx.factory.emit(0, SessionEvent::Playing { instance: 1, track_uri: "spotify:track:track1".into(), position_ms: 0 });
    fx.factory.emit(1, SessionEvent::Playing { instance: 2, track_uri: "spotify:track:track1".into(), position_ms: 0 });
    fx.graph.emit(PcmEvent::Position { generation_id: 1, position_ms: 10.0, at_ms: 20.0 });
    assert_eq!(fx.events.lock().len(), before);

    fx.factory.emit(1, SessionEvent::Playing { instance: 2, track_uri: "spotify:track:track2".into(), position_ms: 0 });
    fx.graph.emit(PcmEvent::Position { generation_id: 2, position_ms: 10.0, at_ms: 20.0 });
    let events = fx.events.lock();
    assert!(events.iter().any(|event| matches!(event, AdapterEvent::State { status: PlaybackStatus::Playing, generation_id: 2, .. })));
    assert!(events.iter().any(|event| matches!(event, AdapterEvent::Position { generation_id: 2, .. })));
}

#[tokio::test]
async fn audio_key_refusal_is_a_distinct_awaited_failure_and_capability_state() {
    let fx = fixture(credentials());
    let item = item("track1", "q1");
    fx.adapter.prepare(Some(&item)).await.expect("prepare");
    *fx.factory.session(0).key_error.lock() = Some(audio_key_refused_error());
    let error = fx.adapter.play(&item, &lease(5, "q1"), None).await.expect_err("key refusal");
    assert_eq!(error.code.as_deref(), Some("audio-key-refused"));
    assert!(fx.graph.specs.lock().is_empty(), "the PCM stream opens only after the key is accepted");

    let caps = fx.adapter.capabilities().await;
    assert_eq!(caps.state, RouteState::Degraded);
    assert_eq!(caps.state_detail.as_deref(), Some("Spotify refused the audio key. The web route is offered as a fallback."));
    assert!(
        !events_of(&fx.events, |event| matches!(event, AdapterEvent::Error { .. }))
            .iter()
            .any(|event| { matches!(event, AdapterEvent::Error { code, .. } if code.as_deref() == Some("audio-key-refused")) })
    );
}

#[tokio::test]
async fn premium_required_is_distinct() {
    let fx = fixture(credentials());
    *fx.factory.connect_error.lock() = Some(premium_required_error());
    let item = item("track1", "q1");
    let error = fx.adapter.play(&item, &lease(5, "q1"), None).await.expect_err("premium");
    assert_eq!(error.code.as_deref(), Some("no-subscription"));
    let caps = fx.adapter.capabilities().await;
    assert_eq!(caps.state, RouteState::Degraded);
    assert_eq!(caps.state_detail.as_deref(), Some("Spotify Premium is required for this route."));
}

#[tokio::test]
async fn missing_credentials_are_the_distinct_unauthenticated_failure() {
    let fx = fixture(CredentialSource::None);
    let item = item("track1", "q1");
    let error = fx.adapter.play(&item, &lease(5, "q1"), None).await.expect_err("unauthenticated");
    assert_eq!(error.code.as_deref(), Some(CadenceError::UNAUTHENTICATED));
    assert_eq!(error.message, "No Spotify credentials configured.");
    assert_eq!(fx.factory.connect_count(), 0);
}

#[tokio::test]
async fn session_loss_is_reported_and_the_next_use_reconnects() {
    let fx = fixture(credentials());
    fx.adapter.prepare(None).await.expect("prepare");
    fx.factory.emit(0, SessionEvent::Lost { instance: 1 });
    let errors = events_of(&fx.events, |event| matches!(event, AdapterEvent::Error { .. }));
    assert_eq!(errors.len(), 1);
    assert!(matches!(&errors[0], AdapterEvent::Error { code, .. } if code.as_deref() == Some("session-lost")));
    let caps = fx.adapter.capabilities().await;
    assert_eq!(caps.state, RouteState::Error);

    fx.factory.session(0).invalid.store(true, Ordering::SeqCst);
    fx.adapter.prepare(None).await.expect("reconnect");
    assert_eq!(fx.factory.connect_count(), 2);
    assert_eq!(fx.factory.session(0).shutdowns.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn prefetch_uses_librespot_preload_but_reports_no_engine_handoff() {
    let fx = fixture(credentials());
    let next = item("next", "q2");
    assert!(!fx.adapter.prefetch(&next).await.expect("prefetch"));
    assert_eq!(fx.factory.session(0).player.calls(), ["preload:spotify:track:next"]);
    fx.adapter.clear_prefetch().await.expect("clear");
}

#[tokio::test]
async fn release_idle_closes_the_session_and_reconnects_on_next_use() {
    let fx = fixture(credentials());
    fx.adapter.prepare(None).await.expect("prepare");
    fx.adapter.release_idle().await.expect("release");
    assert_eq!(fx.factory.session(0).shutdowns.load(Ordering::SeqCst), 1);
    fx.adapter.prepare(None).await.expect("second prepare");
    assert_eq!(fx.factory.connect_count(), 2);
}

#[tokio::test]
async fn sign_in_uses_the_loopback_token_and_sign_out_deletes_the_cache() {
    let fx = fixture(CredentialSource::Cache);
    let path = fx._dir.path().join("credentials.json");
    std::fs::write(&path, "{}").expect("cache fixture");
    fx.adapter.sign_in().await.expect("sign in");
    assert!(matches!(fx.factory.auths.lock()[0], AuthChoice::AccessToken(_)));
    fx.adapter.sign_out().await.expect("sign out");
    assert!(!path.exists());
    let caps = fx.adapter.capabilities().await;
    assert_eq!(caps.state, RouteState::Unauthenticated);
}

#[cfg(unix)]
#[tokio::test]
async fn credential_cache_file_is_owner_only() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().expect("tempdir");
    crate::real::prepare_credentials_file(dir.path()).expect("prepare cache");
    let mode = std::fs::metadata(dir.path().join("credentials.json")).expect("metadata").permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}

#[tokio::test]
async fn blank_search_does_not_connect_and_search_maps_track_hits() {
    let fx = fixture(credentials());
    assert!(fx.adapter.search("  ").await.expect("blank").is_empty());
    assert_eq!(fx.factory.connect_count(), 0);

    fx.adapter.prepare(None).await.expect("prepare");
    let hit = TrackMeta {
        id: "hit".into(),
        uri: "spotify:track:hit".into(),
        title: "Hit".into(),
        artists: vec![crate::backend::NamedId { id: "artist".into(), name: "Artist".into() }],
        album: Some(crate::backend::NamedId { id: "album".into(), name: "Album".into() }),
        duration_ms: 123_000.0,
        available: Some(true),
        ..TrackMeta::default()
    };
    fx.factory.session(0).search_result.lock().tracks = vec![hit];
    let out = fx.adapter.search("  tessellate  ").await.expect("search");
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].title, "Hit");
    assert_eq!(
        out[0].source,
        TrackSource::Provider { provider_item_id: "hit".into(), uri: Some("spotify:track:hit".into()), catalog_id: Some("hit".into()) }
    );
    assert_eq!(fx.factory.session(0).search_calls.lock()[0].0, "tessellate");
}

#[tokio::test]
async fn catalog_search_returns_requested_sections() {
    let fx = fixture(credentials());
    fx.adapter.prepare(None).await.expect("prepare");
    let session = fx.factory.session(0);
    session.search_result.lock().tracks = vec![TrackMeta {
        id: "song".into(),
        uri: "spotify:track:song".into(),
        title: "Song".into(),
        duration_ms: 1.0,
        ..TrackMeta::default()
    }];
    session.search_result.lock().albums =
        vec![AlbumMeta { id: "album".into(), uri: "spotify:album:album".into(), title: "Album".into(), ..AlbumMeta::default() }];
    session.search_result.lock().artists =
        vec![ArtistMeta { id: "artist".into(), uri: "spotify:artist:artist".into(), name: "Artist".into(), ..ArtistMeta::default() }];
    session.search_result.lock().playlists = vec![PlaylistMeta {
        id: "playlist".into(),
        uri: "spotify:playlist:playlist".into(),
        title: "Playlist".into(),
        ..PlaylistMeta::default()
    }];
    session.search_result.lock().next_offset = Some(20);

    let page = fx
        .adapter
        .catalog(CatalogRequest::Search {
            text: "query".into(),
            types: Some(vec![CatalogEntryKind::Song, CatalogEntryKind::Album, CatalogEntryKind::Artist, CatalogEntryKind::Playlist]),
            limit: Some(20),
            offset: Some(0),
        })
        .await
        .expect("catalog search");
    assert_eq!(page.sections.len(), 4);
    assert_eq!(page.next_offset, Some(20));
    assert!(page.sections.iter().any(|section| matches!(section.entries.first(), Some(CatalogEntry::Song { .. }))));
    assert!(page.sections.iter().any(|section| matches!(section.entries.first(), Some(CatalogEntry::Album { .. }))));
    assert!(page.sections.iter().any(|section| matches!(section.entries.first(), Some(CatalogEntry::Artist { .. }))));
    assert!(page.sections.iter().any(|section| matches!(section.entries.first(), Some(CatalogEntry::Playlist { .. }))));
}

#[tokio::test]
async fn catalog_album_hydrates_track_uris_and_marks_truncation() {
    let fx = fixture(credentials());
    fx.adapter.prepare(None).await.expect("prepare");
    let track_uris = (0..=100).map(|index| format!("spotify:track:t{index}")).collect::<Vec<_>>();
    *fx.factory.session(0).album_result.lock() =
        AlbumMeta { id: "album".into(), uri: "spotify:album:album".into(), title: "Album".into(), track_uris, ..AlbumMeta::default() };
    let page = fx.adapter.catalog(CatalogRequest::Album { id: "album".into(), offset: None, limit: None }).await.expect("album");
    assert_eq!(page.title.as_deref(), Some("Album"));
    assert!(page.truncated);
    let songs = page.sections[0].entries.len();
    assert_eq!(songs, 100);
    assert_eq!(fx.factory.session(0).track_calls.lock().len(), 100);
}

#[tokio::test]
async fn catalog_library_playlists_are_library_items() {
    let fx = fixture(credentials());
    fx.adapter.prepare(None).await.expect("prepare");
    fx.factory.session(0).library_result.lock().playlists = vec![crate::backend::PlaylistSummary {
        id: "pl".into(),
        uri: "spotify:playlist:pl".into(),
        title: "Mine".into(),
        owner: Some("me".into()),
        artwork: None,
        item_count: Some(2.0),
    }];
    let page = fx
        .adapter
        .catalog(CatalogRequest::Library { collection: CatalogCollection::Playlists, offset: None, limit: None })
        .await
        .expect("library");
    let Some(CatalogEntry::Playlist { playlist }) = page.sections[0].entries.first() else {
        panic!("expected playlist");
    };
    assert!(playlist.is_library_item);
    assert_eq!(playlist.title, "Mine");
}

#[tokio::test]
async fn unsupported_catalog_surfaces_are_reported_unavailable() {
    let fx = fixture(credentials());
    let error = fx.adapter.catalog(CatalogRequest::Home { offset: None }).await.expect_err("home unavailable");
    assert!(!error.retriable);
    assert!(error.message.contains("not available"));
    let error = fx.adapter.catalog(CatalogRequest::AddToLibrary { ids: Default::default() }).await.expect_err("add unavailable");
    assert!(!error.retriable);
}

#[tokio::test]
async fn supplied_credentials_debug_redacts_every_secret() {
    let credentials = SuppliedCredentials {
        access_token: Some("access-secret".into()),
        username: Some("user".into()),
        password: Some("password-secret".into()),
        web_api_token: Some("web-secret".into()),
    };
    let rendered = format!("{credentials:?}");
    assert!(!rendered.contains("access-secret"));
    assert!(!rendered.contains("password-secret"));
    assert!(!rendered.contains("web-secret"));
}

#[test]
fn track_ref_uses_spotify_route_provider_and_uri() {
    let converted = track_ref(&TrackMeta {
        id: "abc".into(),
        uri: "spotify:track:abc".into(),
        title: "Title".into(),
        artists: vec![crate::backend::NamedId { id: "artist".into(), name: "Artist".into() }],
        duration_ms: 42.0,
        available: Some(false),
        availability_detail: Some("blacklist present and country on it".into()),
        ..TrackMeta::default()
    });
    assert_eq!(converted.id, "spotify-librespot:abc");
    assert_eq!(converted.route, RouteId::SpotifyLibrespot);
    assert_eq!(converted.provider, ProviderId::Spotify);
    assert_eq!(converted.availability, Availability::Unavailable);
}
