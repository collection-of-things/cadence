use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, OnceLock, Weak};
use std::task::{Context, Poll, Wake, Waker};
use std::thread;
use std::time::Duration;

use cadence_protocol::{
    ActiveOutput, AudioDevice, Backend, BackendEvent, BitDepth, CadenceError, CatalogContainer, CatalogEntry, CatalogPage, CatalogRequest,
    ContainerKind, CoordinatorEvent, EqBand, EventSink, FftFrame, LibraryAlbum, LibraryArtist, LibraryCounts, LibraryQuery, LyricLine,
    LyricWord, LyricsRequest, LyricsResult, LyricsSource, PlatformId, PlaybackCommand, PlaybackError, PlaybackLease, PlaybackSnapshot,
    PlaybackStatus, ProviderId, QueueItem, QueueOrigin, QueueState, RemoteActiveOutput, RemotePairedDevice, RemoteServerState,
    RemoteStatus, RepeatMode, Result, RouteCapabilities, RouteId, ScanPhase, ScanProgress, Task, TrackRef, now_ms,
};
use parking_lot::{Condvar, Mutex};

use crate::data::{LibraryData, make_capabilities, make_demo_library, make_library, svg_artwork};
use crate::search::{SearchCatalogs, SearchMode, mock_apple_search};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MockKind {
    #[default]
    Plain,
    Demo,
    Worst,
}

#[derive(Clone, Copy, Debug)]
pub struct MockOptions {
    pub kind: MockKind,
    pub signed_in: bool,
    pub platform: PlatformId,
    pub start_playing: bool,
    /// Exact library size for list benchmarks. Entries repeat the same shared track pointers.
    pub tracks: Option<usize>,
}

impl Default for MockOptions {
    fn default() -> Self {
        Self { kind: MockKind::Plain, signed_in: false, platform: ProviderId::Local, start_playing: false, tracks: None }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum QueueFixture {
    #[default]
    Standard,
    Empty,
    One,
    Many,
}

#[derive(Clone, Copy, Debug, Default)]
struct ExtraMode {
    queue: QueueFixture,
    search: SearchMode,
}

struct Inner {
    snapshot: PlaybackSnapshot,
    queue: Arc<QueueState>,
    capabilities: Vec<RouteCapabilities>,
    tracks: Vec<Arc<TrackRef>>,
    albums: Vec<Arc<LibraryAlbum>>,
    catalog_tracks: Vec<Arc<TrackRef>>,
    catalog_albums: Vec<Arc<LibraryAlbum>>,
    sink: Option<EventSink>,
    generation: i64,
    platform: PlatformId,
    eq_bands: Vec<EqBand>,
    devices: Vec<AudioDevice>,
    remote: RemoteStatus,
    spectrum_enabled: bool,
    tick_count: u64,
    queue_revision: u64,
}

struct TimingState {
    active: bool,
    shutdown: bool,
}

struct TimingControl {
    state: Mutex<TimingState>,
    condvar: Condvar,
}

/// A frame-driven clock for deterministic tests: spawned tasks are polled synchronously as it
/// advances instead of on their own threads.
pub struct VirtualClock {
    now_ms: Mutex<f64>,
    deferred: Mutex<Vec<Pin<Box<dyn Future<Output = ()> + Send>>>>,
}

impl VirtualClock {
    /// Move the clock to `now_ms` and poll every waiting task whose timer is due.
    pub fn advance_to(&self, now_ms: f64) {
        *self.now_ms.lock() = now_ms;
        let mut deferred = self.deferred.lock();
        let mut still_waiting = Vec::new();
        let waker = Waker::from(Arc::new(NoopWake));
        let mut cx = Context::from_waker(&waker);
        for mut task in deferred.drain(..) {
            if task.as_mut().poll(&mut cx).is_pending() {
                still_waiting.push(task);
            }
        }
        *deferred = still_waiting;
    }
}

struct NoopWake;

#[allow(clippy::manual_noop_waker)]
impl Wake for NoopWake {
    fn wake(self: Arc<Self>) {}
    fn wake_by_ref(self: &Arc<Self>) {}
}

struct VirtualDelay {
    clock: Arc<VirtualClock>,
    due_ms: f64,
}

impl VirtualDelay {
    fn new(clock: Arc<VirtualClock>, delay_ms: f64) -> Self {
        let due_ms = *clock.now_ms.lock() + delay_ms;
        Self { clock, due_ms }
    }
}

impl Future for VirtualDelay {
    type Output = ();

    fn poll(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<()> {
        if *self.clock.now_ms.lock() >= self.due_ms { Poll::Ready(()) } else { Poll::Pending }
    }
}

pub struct MockBackend {
    inner: Mutex<Inner>,
    timing: Arc<TimingControl>,
    kind: MockKind,
    mode: ExtraMode,
    search_catalogs: SearchCatalogs,
    catalog_delay: Option<Duration>,
    virtual_clock: OnceLock<Arc<VirtualClock>>,
    me: OnceLock<Weak<Self>>,
}

struct ThreadWake {
    thread: thread::Thread,
}

impl Wake for ThreadWake {
    fn wake(self: Arc<Self>) {
        self.thread.unpark();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.thread.unpark();
    }
}

struct DelayState {
    complete: bool,
    waker: Option<Waker>,
}

struct CatalogDelay {
    duration: Duration,
    state: Arc<Mutex<DelayState>>,
    started: bool,
}

impl CatalogDelay {
    fn new(duration: Duration) -> Self {
        Self { duration, state: Arc::new(Mutex::new(DelayState { complete: duration.is_zero(), waker: None })), started: false }
    }
}

impl Future for CatalogDelay {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.state.lock().complete {
            return Poll::Ready(());
        }
        if !self.started {
            self.started = true;
            let state = self.state.clone();
            let duration = self.duration;
            let spawned = thread::Builder::new().name("cadence-mock-catalog-delay".into()).spawn(move || {
                thread::sleep(duration);
                let waker = {
                    let mut state = state.lock();
                    state.complete = true;
                    state.waker.take()
                };
                if let Some(waker) = waker {
                    waker.wake();
                }
            });
            if spawned.is_err() {
                self.state.lock().complete = true;
                return Poll::Ready(());
            }
        }
        self.state.lock().waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

fn block_on(mut future: Pin<Box<dyn Future<Output = ()> + Send + 'static>>) {
    let waker = Arc::new(ThreadWake { thread: thread::current() }).into();
    let mut cx = Context::from_waker(&waker);
    loop {
        match future.as_mut().poll(&mut cx) {
            Poll::Ready(()) => return,
            Poll::Pending => thread::park(),
        }
    }
}

fn parse_platform(text: &str) -> PlatformId {
    match text {
        "apple" => ProviderId::Apple,
        "spotify" => ProviderId::Spotify,
        "youtube" => ProviderId::Youtube,
        _ => ProviderId::Local,
    }
}

fn parse_bool(text: &str) -> bool {
    matches!(text, "1" | "true" | "yes" | "on")
}

fn mode_for(value: Option<&str>) -> (MockKind, ExtraMode) {
    let mut mode = ExtraMode::default();
    let kind = match value.unwrap_or("1") {
        "demo" => MockKind::Demo,
        "worst" => MockKind::Worst,
        "empty" => {
            mode.queue = QueueFixture::Empty;
            mode.search = SearchMode::Empty;
            MockKind::Plain
        }
        "offline" => {
            mode.search = SearchMode::Offline;
            MockKind::Plain
        }
        "one" => {
            mode.queue = QueueFixture::One;
            MockKind::Plain
        }
        "many" => {
            mode.queue = QueueFixture::Many;
            MockKind::Plain
        }
        _ => MockKind::Plain,
    };
    (kind, mode)
}

impl MockBackend {
    pub fn new(options: MockOptions) -> Arc<Self> {
        Self::with_catalog_delay_ms(options, None)
    }

    /// Construct with a deliberate catalog delay in milliseconds. The default is no delay, so a
    /// headless UI has every answer before its first frame.
    pub fn with_catalog_delay_ms(options: MockOptions, catalog_delay_ms: Option<u64>) -> Arc<Self> {
        Self::construct(options, ExtraMode::default(), catalog_delay_ms)
    }

    /// Make this backend run its delayed tasks on `clock`, polled synchronously by `advance_to`.
    pub fn enable_virtual_clock(&self) -> Arc<VirtualClock> {
        let clock = Arc::new(VirtualClock { now_ms: Mutex::new(0.0), deferred: Mutex::new(Vec::new()) });
        let _ = self.virtual_clock.set(clock.clone());
        clock
    }

    /// Mirror the React app's `?cadence_mock=` selector, including its development edge-case modes.
    pub fn from_query_value(value: Option<&str>) -> Arc<Self> {
        let (kind, mode) = mode_for(value);
        let options = MockOptions { kind, signed_in: false, platform: ProviderId::Local, start_playing: false, tracks: None };
        Self::construct(options, mode, None)
    }

    pub fn from_env() -> Arc<Self> {
        let value = std::env::var("CADENCE_MOCK").ok().or_else(|| std::env::var("cadence_mock").ok());
        let (kind, mode) = mode_for(value.as_deref());
        let signed_in = std::env::var("CADENCE_MOCK_SIGNED_IN").map(|v| parse_bool(&v)).unwrap_or(false);
        let platform = std::env::var("CADENCE_PLATFORM")
            .or_else(|_| std::env::var("CADENCE_MOCK_PLATFORM"))
            .map(|v| parse_platform(&v))
            .unwrap_or(ProviderId::Local);
        let start_playing = std::env::var("CADENCE_MOCK_START_PLAYING").map(|v| parse_bool(&v)).unwrap_or(false);
        let tracks = std::env::var("CADENCE_MOCK_TRACKS").ok().and_then(|v| v.parse::<usize>().ok());
        let delay = std::env::var("CADENCE_MOCK_CATALOG_DELAY_MS").ok().and_then(|v| v.parse::<u64>().ok());
        Self::construct(MockOptions { kind, signed_in, platform, start_playing, tracks }, mode, delay)
    }

    fn construct(options: MockOptions, mode: ExtraMode, catalog_delay_ms: Option<u64>) -> Arc<Self> {
        let (local, apple) = if options.kind == MockKind::Demo {
            make_demo_library()
        } else {
            let library = make_library(options.kind == MockKind::Worst, options.tracks);
            let catalog_tracks: Vec<Arc<TrackRef>> = library.tracks.iter().filter(|t| t.route == RouteId::AppleMusickit).cloned().collect();
            let catalog_albums: Vec<Arc<LibraryAlbum>> = library
                .albums
                .iter()
                .filter(|album| catalog_tracks.iter().any(|track| track.album.as_deref() == Some(album.title.as_str())))
                .cloned()
                .collect();
            (library, LibraryData { tracks: catalog_tracks, albums: catalog_albums })
        };
        let mut capabilities = make_capabilities();
        for caps in &mut capabilities {
            let sign_in = options.signed_in && caps.state == cadence_protocol::RouteState::Unauthenticated;
            let demo_apple = options.kind == MockKind::Demo && caps.route == RouteId::AppleMusickit;
            if sign_in || demo_apple {
                caps.state = cadence_protocol::RouteState::Ready;
                caps.state_detail = None;
                caps.playback.can_play = true;
                caps.playback.can_pause = true;
                caps.playback.can_seek = true;
                caps.playback.can_next_previous = true;
            }
        }

        let mut initial: Vec<Arc<TrackRef>> = match mode.queue {
            QueueFixture::Empty => Vec::new(),
            QueueFixture::One => local.tracks.first().cloned().into_iter().collect(),
            QueueFixture::Many => {
                if local.tracks.is_empty() {
                    Vec::new()
                } else {
                    (0..1000).map(|i| local.tracks[i % local.tracks.len()].clone()).collect()
                }
            }
            QueueFixture::Standard if options.kind == MockKind::Demo => demo_queue(&local.tracks, &apple.tracks),
            QueueFixture::Standard if options.kind == MockKind::Worst => {
                [0usize, 1, 2, 3, 4, 5, 6, 8].into_iter().filter_map(|i| local.tracks.get(i).cloned()).collect()
            }
            QueueFixture::Standard => [0usize, 8, 9, 17, 24, 31, 32, 5].into_iter().filter_map(|i| local.tracks.get(i).cloned()).collect(),
        };
        if options.tracks == Some(0) {
            initial.clear();
        }
        let items: Vec<QueueItem> = initial
            .iter()
            .enumerate()
            .map(|(i, track)| QueueItem {
                queue_id: format!("q-{i}-{}", track.id).into(),
                track: track.clone(),
                origin: Some(QueueOrigin { kind: cadence_protocol::OriginKind::Manual, id: None, name: None }),
            })
            .collect();
        let current_index = if items.is_empty() { -1 } else { 0 };
        let queue = Arc::new(QueueState {
            owner: cadence_protocol::QueueOwner::Coordinator,
            items,
            current_index,
            shuffle: false,
            shuffle_order: None,
            repeat: RepeatMode::Off,
        });
        let current = queue.items.first().cloned();
        let output = ActiveOutput {
            device_name: "Default Output (PipeWire)".into(),
            sample_rate_hz: 44_100.0,
            channels: 2,
            bit_depth: BitDepth::Bits(16),
            fidelity_bypass: false,
            exclusive: false,
        };
        let snapshot = PlaybackSnapshot {
            status: if current.is_some() {
                if options.start_playing { PlaybackStatus::Playing } else { PlaybackStatus::Paused }
            } else {
                PlaybackStatus::Stopped
            },
            lease: current.as_ref().map(|item| PlaybackLease {
                generation_id: 1,
                route: item.track.route,
                queue_id: item.queue_id.clone(),
                issued_at_ms: now_ms(),
            }),
            current,
            position_ms: if queue.items.is_empty() { 0.0 } else { 47_000.0 },
            position_at_ms: now_ms(),
            duration_ms: queue.items.first().map_or(0.0, |item| item.track.duration_ms),
            volume: 0.8,
            muted: false,
            fidelity_mode: None,
            replay_gain: None,
            output: Some(output),
            last_error: None,
        };
        let remote = RemoteStatus {
            enabled: false,
            server: RemoteServerState::Off,
            devices: vec![
                RemotePairedDevice {
                    id: "mock-phone".into(),
                    name: "Pixel 9".into(),
                    paired_at_ms: now_ms() - 86_400_000.0,
                    last_seen_at_ms: Some(now_ms() - 3_600_000.0),
                    online: false,
                },
                RemotePairedDevice {
                    id: "mock-ipad".into(),
                    name: "Kitchen iPad".into(),
                    paired_at_ms: now_ms() - 7.0 * 86_400_000.0,
                    last_seen_at_ms: Some(now_ms() - 3.0 * 86_400_000.0),
                    online: false,
                },
            ],
            pairing: None,
            active_output: None,
        };
        let playing = snapshot.status == PlaybackStatus::Playing;
        let backend = Arc::new(Self {
            inner: Mutex::new(Inner {
                snapshot,
                queue,
                capabilities,
                tracks: local.tracks,
                albums: local.albums,
                catalog_tracks: apple.tracks,
                catalog_albums: apple.albums,
                sink: None,
                generation: 1,
                platform: options.platform,
                eq_bands: Vec::new(),
                devices: vec![
                    AudioDevice { name: "Default Output (PipeWire)".into(), is_default: true },
                    AudioDevice { name: "SMSL M500 USB DAC".into(), is_default: false },
                    AudioDevice { name: "HDMI Audio Output".into(), is_default: false },
                ],
                remote,
                spectrum_enabled: false,
                tick_count: 0,
                queue_revision: 0,
            }),
            timing: Arc::new(TimingControl {
                state: Mutex::new(TimingState { active: playing, shutdown: false }),
                condvar: Condvar::new(),
            }),
            kind: options.kind,
            mode,
            search_catalogs: SearchCatalogs::new(),
            catalog_delay: catalog_delay_ms.map(Duration::from_millis),
            virtual_clock: OnceLock::new(),
            me: OnceLock::new(),
        });
        let _ = backend.me.set(Arc::downgrade(&backend));
        Self::start_clock(&backend);
        backend
    }

    fn start_clock(backend: &Arc<Self>) {
        let weak = Arc::downgrade(backend);
        let timing = backend.timing.clone();
        thread::Builder::new()
            .name("cadence-mock-clock".into())
            .spawn(move || {
                let mut guard = timing.state.lock();
                loop {
                    while !guard.active && !guard.shutdown {
                        timing.condvar.wait(&mut guard);
                    }
                    if guard.shutdown {
                        return;
                    }
                    let _ = timing.condvar.wait_for(&mut guard, Duration::from_millis(100));
                    if guard.shutdown {
                        return;
                    }
                    if guard.active {
                        drop(guard);
                        let Some(backend) = weak.upgrade() else { return };
                        backend.tick();
                        backend.update_timing();
                        guard = timing.state.lock();
                    }
                }
            })
            .ok();
    }

    fn weak(&self) -> Weak<Self> {
        self.me.get().cloned().unwrap_or_else(Weak::new)
    }

    fn update_timing(&self) {
        let playing = self.inner.lock().snapshot.status == PlaybackStatus::Playing;
        let mut state = self.timing.state.lock();
        if state.active != playing {
            state.active = playing;
            if playing {
                self.timing.condvar.notify_one();
            }
        } else if playing {
            self.timing.condvar.notify_one();
        }
    }

    fn emit(&self, events: Vec<BackendEvent>) {
        if events.is_empty() {
            return;
        }
        let sink = self.inner.lock().sink.clone();
        if let Some(sink) = sink {
            for event in events {
                sink(event);
            }
        }
    }

    fn tick(&self) {
        let events = {
            let mut inner = self.inner.lock();
            if inner.snapshot.status != PlaybackStatus::Playing {
                return;
            }
            inner.tick_count += 1;
            let now = now_ms();
            inner.snapshot.position_ms += (now - inner.snapshot.position_at_ms).max(0.0);
            inner.snapshot.position_at_ms = now;
            let mut events = Vec::new();
            if let Some(lease) = &inner.snapshot.lease {
                events.push(BackendEvent::Coordinator(CoordinatorEvent::Position {
                    position_ms: inner.snapshot.position_ms,
                    at_ms: inner.snapshot.position_at_ms,
                    generation_id: lease.generation_id,
                }));
            }
            if inner.spectrum_enabled {
                events.push(BackendEvent::Coordinator(CoordinatorEvent::Fft(spectrum_frame(&inner))));
            }
            if inner.snapshot.position_ms >= inner.snapshot.duration_ms && inner.snapshot.current.is_some() {
                let queue_id = inner.snapshot.current.as_ref().map(|c| c.queue_id.clone());
                let generation = inner.snapshot.lease.as_ref().map(|l| l.generation_id).unwrap_or(inner.generation);
                if let Some(queue_id) = queue_id {
                    events.push(BackendEvent::Coordinator(CoordinatorEvent::TrackEnded { queue_id, generation_id: generation }));
                }
                advance(&mut inner, &mut events);
            }
            events
        };
        self.emit(events);
    }

    fn run_task<T, F>(&self, f: F) -> Task<T>
    where
        T: Send + 'static,
        F: FnOnce(&MockBackend) -> Result<T> + Send + 'static,
    {
        let weak = self.weak();
        Box::pin(async move {
            let Some(backend) = weak.upgrade() else {
                return Err(CadenceError::fatal("The mock backend is no longer running."));
            };
            f(&backend)
        })
    }

    pub fn kind(&self) -> MockKind {
        self.kind
    }

    pub fn eq_bands(&self) -> Vec<EqBand> {
        self.inner.lock().eq_bands.clone()
    }
}

impl Drop for MockBackend {
    fn drop(&mut self) {
        let mut state = self.timing.state.lock();
        state.shutdown = true;
        self.timing.condvar.notify_all();
    }
}

fn demo_queue(local: &[Arc<TrackRef>], apple: &[Arc<TrackRef>]) -> Vec<Arc<TrackRef>> {
    let find = |list: &[Arc<TrackRef>], title: &str| list.iter().find(|track| track.title == title).cloned();
    [
        find(local, "Dreams"),
        find(apple, "Blinding Lights"),
        find(local, "Weird Fishes/Arpeggi"),
        find(apple, "Birds of a Feather"),
        find(local, "The Less I Know the Better"),
        find(local, "Get Lucky"),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn route_caps(inner: &Inner, route: RouteId) -> Option<&RouteCapabilities> {
    inner.capabilities.iter().find(|caps| caps.route == route)
}

fn queue_mut(inner: &mut Inner) -> &mut QueueState {
    Arc::make_mut(&mut inner.queue)
}

fn queue_event_inner(inner: &Inner, events: &mut Vec<BackendEvent>) {
    events.push(BackendEvent::Coordinator(CoordinatorEvent::Queue { queue: inner.queue.clone() }));
}

fn snapshot_event_inner(inner: &Inner, events: &mut Vec<BackendEvent>) {
    events.push(BackendEvent::Coordinator(CoordinatorEvent::Snapshot { snapshot: inner.snapshot.clone() }));
}

fn default_output() -> ActiveOutput {
    ActiveOutput {
        device_name: "Default Output (PipeWire)".into(),
        sample_rate_hz: 44_100.0,
        channels: 2,
        bit_depth: BitDepth::Bits(16),
        fidelity_bypass: false,
        exclusive: false,
    }
}

fn output_for(inner: &Inner, route: RouteId) -> ActiveOutput {
    let mut base = inner.snapshot.output.clone().unwrap_or_else(default_output);
    if route == RouteId::Local {
        base.sample_rate_hz = 48_000.0;
        base.bit_depth = BitDepth::Float;
    } else if route == RouteId::SpotifyLibrespot {
        base.sample_rate_hz = 44_100.0;
        base.bit_depth = BitDepth::Float;
    }
    base
}

fn load_current(inner: &mut Inner, autoplay: bool, events: &mut Vec<BackendEvent>) {
    let Some(item) = inner.queue.current().cloned() else { return };
    let caps = route_caps(inner, item.track.route).cloned();
    inner.generation += 1;
    let generation = inner.generation;
    let route_error = caps.as_ref().is_some_and(|caps| caps.state != cadence_protocol::RouteState::Ready && !caps.playback.can_play);
    inner.snapshot.status = if route_error { PlaybackStatus::Error } else { PlaybackStatus::Loading };
    inner.snapshot.lease =
        Some(PlaybackLease { generation_id: generation, route: item.track.route, queue_id: item.queue_id.clone(), issued_at_ms: now_ms() });
    inner.snapshot.current = Some(item.clone());
    inner.snapshot.position_ms = 0.0;
    inner.snapshot.position_at_ms = now_ms();
    inner.snapshot.duration_ms = item.track.duration_ms;
    if route_error {
        let message = caps.as_ref().and_then(|caps| caps.state_detail.clone()).unwrap_or_else(|| "Route is not ready.".into());
        inner.snapshot.last_error = Some(PlaybackError {
            route: item.track.route,
            queue_id: item.queue_id.clone(),
            message: message.clone(),
            retriable: false,
            code: None,
        });
        snapshot_event_inner(inner, events);
        events.push(BackendEvent::Coordinator(CoordinatorEvent::Error {
            route: item.track.route,
            queue_id: Some(item.queue_id.clone()),
            message,
            retriable: false,
            code: None,
        }));
        return;
    }
    snapshot_event_inner(inner, events);
    inner.snapshot.status = if autoplay { PlaybackStatus::Playing } else { PlaybackStatus::Paused };
    inner.snapshot.position_at_ms = now_ms();
    snapshot_event_inner(inner, events);
    let output = output_for(inner, item.track.route);
    inner.snapshot.output = Some(output.clone());
    events.push(BackendEvent::Coordinator(CoordinatorEvent::Output { output }));
}

fn next_index(queue: &QueueState) -> Option<usize> {
    if queue.items.is_empty() {
        return None;
    }
    if queue.repeat == RepeatMode::One {
        return usize::try_from(queue.current_index).ok();
    }
    if queue.shuffle
        && let Some(order) = queue.shuffle_order.as_deref()
        && order.len() == queue.items.len()
    {
        let pos = order.iter().position(|&i| i as i64 == queue.current_index);
        let next_pos = pos.map_or(0, |p| p + 1);
        if let Some(next) = order.get(next_pos) {
            return Some(*next);
        }
        return (queue.repeat == RepeatMode::All).then_some(order[0]);
    }
    let next = usize::try_from(queue.current_index + 1).ok()?;
    if next < queue.items.len() { Some(next) } else { (queue.repeat == RepeatMode::All).then_some(0) }
}

fn advance(inner: &mut Inner, events: &mut Vec<BackendEvent>) {
    let Some(next) = next_index(&inner.queue) else {
        inner.snapshot.status = PlaybackStatus::Stopped;
        inner.snapshot.position_ms = 0.0;
        snapshot_event_inner(inner, events);
        return;
    };
    queue_mut(inner).current_index = next as i64;
    queue_event_inner(inner, events);
    load_current(inner, true, events);
}

fn fix_shuffle(inner: &mut Inner) {
    let len = inner.queue.items.len();
    let queue = queue_mut(inner);
    if let Some(order) = &mut queue.shuffle_order {
        order.retain(|i| *i < len);
    }
}

fn deterministic_shuffle(inner: &mut Inner) {
    let len = inner.queue.items.len();
    let current = usize::try_from(inner.queue.current_index).ok().filter(|&i| i < len);
    let mut order: Vec<usize> = (0..len).filter(|&i| Some(i) != current).collect();
    let mut rng = crate::data::Mulberry32::new(9_973 + len as i32 * 131 + inner.queue_revision as i32 * 17);
    for i in (1..order.len()).rev() {
        let j = (rng.next() * (i + 1) as f64).floor() as usize;
        order.swap(i, j);
    }
    let queue = queue_mut(inner);
    queue.shuffle_order = Some(if let Some(current) = current {
        let mut full = vec![current];
        full.extend(order);
        full
    } else {
        order
    });
}

fn stable_hash(text: &str) -> u64 {
    let mut hash = 14_695_981_039_346_656_037u64;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1_099_511_628_211);
    }
    hash
}

fn spectrum_frame(inner: &Inner) -> FftFrame {
    let seed = inner.snapshot.current.as_ref().map_or(0, |item| stable_hash(&item.track.id));
    let generation = inner.snapshot.lease.as_ref().map_or(0, |lease| lease.generation_id);
    let mut bands = Vec::with_capacity(48);
    let phase = inner.snapshot.position_ms / 1000.0;
    let mut peak = 0.0f32;
    for i in 0..48 {
        let a = ((seed % 997) as f64 + 1.0) * 0.013 * (i + 1) as f64;
        let wave = (phase * (1.7 + i as f64 * 0.09) + a).sin() * 0.5 + 0.5;
        let band_shape = 1.0 - (i as f64 - 18.0).abs() / 42.0;
        let value = (wave * band_shape.max(0.2)) as f32;
        peak = peak.max(value);
        bands.push(value);
    }
    FftFrame { bands: bands.into(), peak, at_ms: now_ms(), generation_id: generation }
}

fn remote_event(inner: &Inner) -> BackendEvent {
    BackendEvent::Remote(inner.remote.clone())
}

fn set_remote(inner: &mut Inner, next: RemoteStatus, events: &mut Vec<BackendEvent>) {
    inner.remote = next;
    events.push(remote_event(inner));
}

fn route_to_mock_phone(inner: &mut Inner, command: &PlaybackCommand, events: &mut Vec<BackendEvent>) -> bool {
    let Some(out) = inner.remote.active_output.clone() else { return false };
    let now = now_ms();
    let pos = out.report.position_ms + if out.report.playing { now - out.reported_at_ms } else { 0.0 };
    match command {
        PlaybackCommand::Pause | PlaybackCommand::Resume => {
            let mut remote = inner.remote.clone();
            if let Some(active) = &mut remote.active_output {
                active.report.playing = matches!(command, PlaybackCommand::Resume);
                active.report.position_ms = pos;
                active.reported_at_ms = now;
            }
            set_remote(inner, remote, events);
            true
        }
        PlaybackCommand::Play { queue_id } => {
            let mut remote = inner.remote.clone();
            if let Some(active) = &mut remote.active_output {
                active.report.playing = true;
                active.report.queue_id = queue_id.clone().unwrap_or_else(|| active.report.queue_id.clone());
                active.report.position_ms = if queue_id.is_some() { 0.0 } else { pos };
                active.reported_at_ms = now;
            }
            set_remote(inner, remote, events);
            true
        }
        PlaybackCommand::Seek { position_ms } => {
            let mut remote = inner.remote.clone();
            if let Some(active) = &mut remote.active_output {
                active.report.position_ms = *position_ms;
                active.reported_at_ms = now;
            }
            set_remote(inner, remote, events);
            true
        }
        PlaybackCommand::SetVolume { volume } => {
            let mut remote = inner.remote.clone();
            if let Some(active) = &mut remote.active_output {
                active.report.volume = *volume;
            }
            set_remote(inner, remote, events);
            true
        }
        PlaybackCommand::Next | PlaybackCommand::Previous => {
            let current = inner.queue.items.iter().position(|item| item.queue_id == out.report.queue_id).unwrap_or(0) as isize;
            let delta = if matches!(command, PlaybackCommand::Next) { 1 } else { -1 };
            let index = (current + delta).clamp(0, inner.queue.items.len().saturating_sub(1) as isize) as usize;
            if let Some(item) = inner.queue.items.get(index) {
                let mut remote = inner.remote.clone();
                if let Some(active) = &mut remote.active_output {
                    active.report.queue_id = item.queue_id.clone();
                    active.report.position_ms = 0.0;
                    active.report.duration_ms = item.track.duration_ms;
                    active.reported_at_ms = now;
                }
                set_remote(inner, remote, events);
            }
            true
        }
        PlaybackCommand::Stop => {
            let mut remote = inner.remote.clone();
            remote.active_output = None;
            set_remote(inner, remote, events);
            true
        }
        _ => false,
    }
}

impl MockBackend {
    fn apply_command(&self, command: PlaybackCommand) -> Result<()> {
        let events = {
            let mut inner = self.inner.lock();
            let mut events = Vec::new();
            if route_to_mock_phone(&mut inner, &command, &mut events) {
                events
            } else {
                match command {
                    PlaybackCommand::SetQueue { items, start_index, autoplay } => {
                        let len = items.len();
                        {
                            let queue = queue_mut(&mut inner);
                            queue.items = items;
                            queue.current_index = if len == 0 { -1 } else { start_index.unwrap_or(0).min(len - 1) as i64 };
                            queue.shuffle_order = None;
                        }
                        inner.queue_revision += 1;
                        queue_event_inner(&inner, &mut events);
                        load_current(&mut inner, autoplay != Some(false), &mut events);
                    }
                    PlaybackCommand::InsertNext { items } => {
                        let at = if inner.queue.current_index >= 0 { inner.queue.current_index as usize + 1 } else { 0 };
                        {
                            let queue = queue_mut(&mut inner);
                            let at = at.min(queue.items.len());
                            for (offset, item) in items.into_iter().enumerate() {
                                queue.items.insert(at + offset, item);
                            }
                        }
                        inner.queue_revision += 1;
                        fix_shuffle(&mut inner);
                        queue_event_inner(&inner, &mut events);
                    }
                    PlaybackCommand::Append { items, .. } => {
                        queue_mut(&mut inner).items.extend(items);
                        inner.queue_revision += 1;
                        fix_shuffle(&mut inner);
                        queue_event_inner(&inner, &mut events);
                    }
                    PlaybackCommand::Remove { queue_ids } => {
                        let current_id = inner.queue.current().map(|item| item.queue_id.clone());
                        {
                            let queue = queue_mut(&mut inner);
                            queue.items.retain(|item| !queue_ids.contains(&item.queue_id));
                            queue.current_index = current_id
                                .as_ref()
                                .and_then(|id| queue.items.iter().position(|item| item.queue_id == *id))
                                .map_or(-1, |i| i as i64);
                        }
                        inner.queue_revision += 1;
                        fix_shuffle(&mut inner);
                        queue_event_inner(&inner, &mut events);
                    }
                    PlaybackCommand::Move { from_index, to_index } => {
                        let current_id = inner.snapshot.current.as_ref().map(|item| item.queue_id.clone());
                        {
                            let queue = queue_mut(&mut inner);
                            if from_index < queue.items.len() {
                                let item = queue.items.remove(from_index);
                                queue.items.insert(to_index.min(queue.items.len()), item);
                            }
                            if let Some(current_id) = current_id
                                && let Some(index) = queue.items.iter().position(|item| item.queue_id == current_id)
                            {
                                queue.current_index = index as i64;
                            }
                        }
                        inner.queue_revision += 1;
                        fix_shuffle(&mut inner);
                        queue_event_inner(&inner, &mut events);
                    }
                    PlaybackCommand::Play { queue_id } => {
                        if let Some(queue_id) = queue_id {
                            if let Some(index) = inner.queue.items.iter().position(|item| item.queue_id == queue_id) {
                                queue_mut(&mut inner).current_index = index as i64;
                                queue_event_inner(&inner, &mut events);
                                load_current(&mut inner, true, &mut events);
                            }
                        } else {
                            load_current(&mut inner, true, &mut events);
                        }
                    }
                    PlaybackCommand::Pause => {
                        if inner.snapshot.status == PlaybackStatus::Playing {
                            inner.snapshot.status = PlaybackStatus::Paused;
                            inner.snapshot.position_at_ms = now_ms();
                            snapshot_event_inner(&inner, &mut events);
                        }
                    }
                    PlaybackCommand::Resume => {
                        if inner.snapshot.status == PlaybackStatus::Paused {
                            inner.snapshot.status = PlaybackStatus::Playing;
                            inner.snapshot.position_at_ms = now_ms();
                            snapshot_event_inner(&inner, &mut events);
                        }
                    }
                    PlaybackCommand::Stop => {
                        inner.snapshot.status = PlaybackStatus::Stopped;
                        inner.snapshot.position_ms = 0.0;
                        snapshot_event_inner(&inner, &mut events);
                    }
                    PlaybackCommand::Next => advance(&mut inner, &mut events),
                    PlaybackCommand::Previous => {
                        if inner.snapshot.position_ms > 3000.0 {
                            inner.snapshot.position_ms = 0.0;
                            inner.snapshot.position_at_ms = now_ms();
                            snapshot_event_inner(&inner, &mut events);
                        } else {
                            let previous = inner.queue.current_index - 1;
                            if previous >= 0 {
                                queue_mut(&mut inner).current_index = previous;
                                queue_event_inner(&inner, &mut events);
                                load_current(&mut inner, true, &mut events);
                            }
                        }
                    }
                    PlaybackCommand::Seek { position_ms } => {
                        inner.snapshot.position_ms = position_ms.clamp(0.0, inner.snapshot.duration_ms);
                        inner.snapshot.position_at_ms = now_ms();
                        if let Some(lease) = &inner.snapshot.lease {
                            events.push(BackendEvent::Coordinator(CoordinatorEvent::Position {
                                position_ms: inner.snapshot.position_ms,
                                at_ms: inner.snapshot.position_at_ms,
                                generation_id: lease.generation_id,
                            }));
                        }
                    }
                    PlaybackCommand::SetVolume { volume } => {
                        inner.snapshot.volume = volume.clamp(0.0, 1.0);
                        snapshot_event_inner(&inner, &mut events);
                    }
                    PlaybackCommand::SetMuted { muted } => {
                        inner.snapshot.muted = muted;
                        snapshot_event_inner(&inner, &mut events);
                    }
                    PlaybackCommand::SetRepeat { repeat } => {
                        queue_mut(&mut inner).repeat = repeat;
                        queue_event_inner(&inner, &mut events);
                    }
                    PlaybackCommand::SetShuffle { shuffle } => {
                        queue_mut(&mut inner).shuffle = shuffle;
                        if shuffle {
                            deterministic_shuffle(&mut inner);
                        } else {
                            queue_mut(&mut inner).shuffle_order = None;
                        }
                        queue_event_inner(&inner, &mut events);
                    }
                    PlaybackCommand::SwitchRoute { queue_id, route } => {
                        if inner.queue.items.iter().any(|item| item.queue_id == queue_id)
                            && let Some(lease) = &mut inner.snapshot.lease
                        {
                            lease.route = route;
                            snapshot_event_inner(&inner, &mut events);
                        }
                    }
                    PlaybackCommand::SetFidelityMode { enabled } => {
                        inner.snapshot.fidelity_mode = Some(enabled);
                        snapshot_event_inner(&inner, &mut events);
                        if let Some(output) = &mut inner.snapshot.output {
                            output.fidelity_bypass = enabled;
                            let output = output.clone();
                            events.push(BackendEvent::Coordinator(CoordinatorEvent::Output { output }));
                        }
                    }
                    PlaybackCommand::SetReplayGain { enabled } => {
                        inner.snapshot.replay_gain = Some(enabled);
                        snapshot_event_inner(&inner, &mut events);
                    }
                }
                events
            }
        };
        self.emit(events);
        self.update_timing();
        Ok(())
    }
}

fn artist_slug(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

fn song_entries(tracks: &[Arc<TrackRef>]) -> Vec<CatalogEntry> {
    tracks.iter().map(|track| CatalogEntry::Song { track: track.clone() }).collect()
}

fn artist_names(tracks: &[Arc<TrackRef>]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for track in tracks {
        let name = track.artists.first().map(|a| a.name.as_str()).unwrap_or("Unknown Artist");
        if !out.iter().any(|n| n == name) {
            out.push(name.into());
        }
    }
    out
}

fn artist_entry(route: RouteId, name: &str) -> CatalogEntry {
    CatalogEntry::Artist {
        artist: Arc::new(cadence_protocol::CatalogArtist {
            id: format!("mock-artist-{}", artist_slug(name)),
            route,
            provider: ProviderId::Apple,
            name: name.into(),
            artwork: None,
            genre: None,
        }),
    }
}

fn scan_events() -> Vec<BackendEvent> {
    vec![
        BackendEvent::Scan(ScanProgress {
            phase: ScanPhase::Scanning,
            scanned: 64,
            total: Some(214),
            current_path: Some("/music/0123.flac".into()),
        }),
        BackendEvent::Scan(ScanProgress { phase: ScanPhase::Watching, scanned: 214, total: Some(214), current_path: None }),
    ]
}

fn lyric_lines() -> Vec<LyricLine> {
    fn word(text: &str, start_ms: f64, end_ms: f64) -> LyricWord {
        LyricWord { text: text.into(), start_ms, end_ms }
    }
    vec![
        LyricLine {
            start_ms: 500.0,
            end_ms: 3400.0,
            words: vec![
                word("Signal ", 500.0, 1300.0),
                word("on ", 1300.0, 1700.0),
                word("the ", 1700.0, 2100.0),
                word("wire", 2100.0, 3400.0),
            ],
            background: None,
        },
        LyricLine {
            start_ms: 4000.0,
            end_ms: 7600.0,
            words: vec![
                word("Numbers ", 4000.0, 5000.0),
                word("in ", 5000.0, 5300.0),
                word("the ", 5300.0, 5700.0),
                word("rain", 5700.0, 7000.0),
            ],
            background: Some(vec![word("(the ", 6600.0, 7000.0), word("rain)", 7000.0, 7600.0)]),
        },
    ]
}

impl MockBackend {
    fn query_library_tracks(&self, query: LibraryQuery) -> Result<Vec<Arc<TrackRef>>> {
        let inner = self.inner.lock();
        let mut out: Vec<Arc<TrackRef>> = inner.tracks.clone();
        if let Some(text) = query.text.filter(|text| !text.is_empty()) {
            let needle = text.to_lowercase();
            out.retain(|track| {
                track.title.to_lowercase().contains(&needle)
                    || track.album.as_ref().is_some_and(|album| album.to_lowercase().contains(&needle))
                    || track.artists.iter().any(|artist| artist.name.to_lowercase().contains(&needle))
            });
        }
        if let Some(artist) = query.artist {
            out.retain(|track| track.artists.iter().any(|a| a.name == artist));
        }
        if let Some(album) = query.album {
            out.retain(|track| track.album.as_deref() == Some(album.as_str()));
        }
        let offset = query.offset.unwrap_or(0) as usize;
        let end = query.limit.map(|limit| offset.saturating_add(limit as usize).min(out.len())).unwrap_or(out.len());
        Ok(out.get(offset.min(out.len())..end).unwrap_or(&[]).to_vec())
    }

    fn query_library_albums(&self, query: LibraryQuery) -> Result<Vec<Arc<LibraryAlbum>>> {
        let inner = self.inner.lock();
        let mut out = inner.albums.clone();
        if let Some(text) = query.text.filter(|text| !text.is_empty()) {
            let needle = text.to_lowercase();
            out.retain(|album| album.title.to_lowercase().contains(&needle) || album.artist.to_lowercase().contains(&needle));
        }
        if let Some(artist) = query.artist {
            out.retain(|album| album.artist == artist);
        }
        Ok(out)
    }

    fn query_library_artists(&self) -> Result<Vec<LibraryArtist>> {
        let inner = self.inner.lock();
        let mut artists: Vec<LibraryArtist> = Vec::new();
        let mut positions: HashMap<String, usize> = HashMap::new();
        for track in &inner.tracks {
            let name = track.artists.first().map(|a| a.name.as_str()).unwrap_or("Unknown Artist").to_string();
            let index = *positions.entry(name.clone()).or_insert_with(|| {
                artists.push(LibraryArtist { name, album_count: 0, track_count: 0 });
                artists.len() - 1
            });
            artists[index].track_count += 1;
        }
        for album in &inner.albums {
            if let Some(index) = positions.get(&album.artist) {
                artists[*index].album_count += 1;
            }
        }
        Ok(artists)
    }

    fn library_track_by_id(&self, id: String) -> Result<Option<Arc<TrackRef>>> {
        Ok(self.inner.lock().tracks.iter().find(|track| track.id == id).cloned())
    }

    fn mutate_track(&self, track_id: &str, mutate: impl FnOnce(&mut TrackRef)) -> Result<Arc<TrackRef>> {
        let mut inner = self.inner.lock();
        let Some(index) = inner.tracks.iter().position(|track| track.id == track_id) else {
            return Err(CadenceError::fatal("Track not found."));
        };
        let mut track = (*inner.tracks[index]).clone();
        mutate(&mut track);
        let track = Arc::new(track);
        inner.tracks[index] = track.clone();
        Ok(track)
    }

    fn scan(&self) -> Result<()> {
        self.emit(scan_events());
        Ok(())
    }

    fn set_eq_apply(&self, bands: Vec<EqBand>) -> Result<()> {
        self.inner.lock().eq_bands = bands;
        Ok(())
    }

    fn set_device_apply(&self, name: Option<String>) -> Result<()> {
        let events = {
            let mut inner = self.inner.lock();
            let mut events = Vec::new();
            let device =
                name.as_ref().and_then(|name| inner.devices.iter().find(|device| device.name == *name)).or_else(|| inner.devices.first());
            if let (Some(device), Some(output)) = (device.cloned(), inner.snapshot.output.as_mut()) {
                output.device_name = device.name.clone();
                events.push(BackendEvent::Coordinator(CoordinatorEvent::Output { output: output.clone() }));
            }
            events
        };
        self.emit(events);
        Ok(())
    }

    fn sign_in_apply(&self, route: RouteId) -> Result<()> {
        let event = {
            let mut inner = self.inner.lock();
            inner.capabilities.iter_mut().find(|caps| caps.route == route).map(|caps| {
                caps.state = cadence_protocol::RouteState::Ready;
                caps.state_detail = None;
                caps.playback.can_play = true;
                caps.playback.can_pause = true;
                caps.playback.can_seek = true;
                caps.playback.can_next_previous = true;
                BackendEvent::Coordinator(CoordinatorEvent::Capabilities { route, capabilities: caps.clone() })
            })
        };
        if let Some(event) = event {
            self.emit(vec![event]);
        }
        Ok(())
    }

    fn sign_out_apply(&self, route: RouteId) -> Result<()> {
        let event = {
            let mut inner = self.inner.lock();
            inner.capabilities.iter_mut().find(|caps| caps.route == route).map(|caps| {
                caps.state = cadence_protocol::RouteState::Unauthenticated;
                caps.state_detail = Some("Signed out.".into());
                // Only YouTube Music plays without an account.
                caps.playback.can_play = route == RouteId::YoutubeMusic;
                BackendEvent::Coordinator(CoordinatorEvent::Capabilities { route, capabilities: caps.clone() })
            })
        };
        if let Some(event) = event {
            self.emit(vec![event]);
        }
        Ok(())
    }

    fn provider_search(&self, route: RouteId, text: String) -> Result<Vec<Arc<TrackRef>>> {
        if route != RouteId::YoutubeMusic {
            return Err(CadenceError::fatal(format!("search is not available for route \"{route}\"")));
        }
        {
            let inner = self.inner.lock();
            if route_caps(&inner, RouteId::YoutubeMusic).is_some_and(|caps| caps.state == cadence_protocol::RouteState::Unauthenticated) {
                return Err(CadenceError::unauthenticated("YouTube Music is not signed in — sign in to search the catalog."));
            }
        }
        let query = text.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let seed: u32 = query.encode_utf16().map(u32::from).sum();
        let slug = query.to_lowercase().split_whitespace().collect::<Vec<_>>().join("-");
        let suffixes = ["(Official Audio)", "— Live Session", "— Remastered"];
        Ok(suffixes
            .iter()
            .enumerate()
            .map(|(i, suffix)| {
                let duration = (150 + ((seed + i as u32 * 67) % 180)) * 1000;
                Arc::new(TrackRef {
                    id: format!("youtube-music:mock-{slug}-{i}"),
                    route: RouteId::YoutubeMusic,
                    provider: ProviderId::Youtube,
                    title: format!("{query} {suffix}"),
                    artists: vec![cadence_protocol::ArtistRef { name: "Tessellate".into(), provider_id: None }],
                    album: Some("Slow Machines".into()),
                    duration_ms: duration as f64,
                    track_number: None,
                    disc_number: None,
                    year: None,
                    genre: None,
                    artwork: Some(cadence_protocol::ArtworkRef {
                        url: svg_artwork(seed as i32 * 31 + i as i32 * 97 + 3, None, None),
                        width: Some(600.0),
                        height: Some(600.0),
                    }),
                    source: cadence_protocol::TrackSource::Provider {
                        provider_item_id: format!("mock-ytm-{seed}-{i}"),
                        uri: None,
                        catalog_id: None,
                    },
                    replay_gain_db: None,
                    lyrics: None,
                    lyrics_offset_ms: None,
                    availability: cadence_protocol::Availability::Available,
                    availability_detail: None,
                })
            })
            .collect())
    }

    fn find_lyrics_apply(&self, request: LyricsRequest) -> Result<Option<LyricsResult>> {
        if request.route == RouteId::Local {
            return Ok(None);
        }
        Ok(Some(LyricsResult {
            text: "[00:00.50]Signal on the wire\n[00:04.00]Numbers in the rain".into(),
            synced: true,
            lines: Some(lyric_lines()),
            instrumental: false,
            source: if request.route == RouteId::AppleMusickit { LyricsSource::AppleMusic } else { LyricsSource::Lrclib },
        }))
    }
}

impl MockBackend {
    fn catalog_apply(&self, route: RouteId, request: CatalogRequest) -> Result<CatalogPage> {
        if route == RouteId::YoutubeMusic {
            let (tracks, signed_in) = {
                let inner = self.inner.lock();
                let ready = route_caps(&inner, route).is_some_and(|caps| caps.state == cadence_protocol::RouteState::Ready);
                (inner.catalog_tracks.clone(), ready)
            };
            if !signed_in && matches!(request, CatalogRequest::Library { .. } | CatalogRequest::LibraryDetail { .. }) {
                return Err(CadenceError::unauthenticated("Sign in to YouTube Music to see your library."));
            }
            let apple = self.apple_page(RouteId::AppleMusickit, request.clone())?;
            return Ok(crate::youtube::page(&request, apple, &tracks));
        }
        if route != RouteId::AppleMusickit {
            return Err(CadenceError::fatal(format!("catalog is not available for route \"{route}\"")));
        }
        let signed_out =
            route_caps(&self.inner.lock(), route).is_some_and(|caps| caps.state == cadence_protocol::RouteState::Unauthenticated);
        if signed_out {
            return Err(CadenceError::unauthenticated("Apple Music is not signed in — sign in to browse the catalog."));
        }
        self.apple_page(route, request)
    }

    fn apple_page(&self, route: RouteId, request: CatalogRequest) -> Result<CatalogPage> {
        let inner = self.inner.lock();
        let apple_tracks = inner.catalog_tracks.clone();
        let apple_albums: Vec<Arc<CatalogContainer>> = inner
            .catalog_albums
            .iter()
            .map(|album| {
                Arc::new(CatalogContainer {
                    kind: ContainerKind::Album,
                    id: format!("mock-album-{}", album.id),
                    route,
                    provider: ProviderId::Apple,
                    title: album.title.clone(),
                    subtitle: (!album.artist.is_empty()).then(|| album.artist.clone()),
                    artwork: album.artwork.clone(),
                    item_count: Some(f64::from(album.track_count)),
                    year: album.year,
                    release_date: None,
                    is_library_item: false,
                })
            })
            .collect();
        let album_entries: Vec<CatalogEntry> = apple_albums.iter().map(|album| CatalogEntry::Album { album: album.clone() }).collect();
        let names = artist_names(&apple_tracks);
        let album_by_id = |id: &str| inner.catalog_albums.iter().find(|album| format!("mock-album-{}", album.id) == id).cloned();
        let artist_name_by_id = |id: &str| names.iter().find(|name| format!("mock-artist-{}", artist_slug(name)) == id).cloned();
        let track_by_song_id = |song_id: &str| {
            apple_tracks
                .iter()
                .find(|track| match &track.source {
                    cadence_protocol::TrackSource::Provider { provider_item_id, catalog_id, .. } => {
                        catalog_id.as_deref() == Some(song_id) || provider_item_id == song_id
                    }
                    cadence_protocol::TrackSource::File { .. } => false,
                })
                .cloned()
        };

        match request {
            CatalogRequest::Search { text, limit, .. } => mock_apple_search(
                &text,
                self.mode.search,
                self.kind == MockKind::Worst,
                &self.search_catalogs,
                limit.unwrap_or(10) as usize,
            ),
            CatalogRequest::Home { .. } => {
                let mut made_for_you = album_entries.clone();
                made_for_you.reverse();
                Ok(CatalogPage {
                    title: Some("Listen Now".into()),
                    sections: vec![
                        cadence_protocol::CatalogSection {
                            id: "recently-played".into(),
                            title: "Recently Played".into(),
                            subtitle: None,
                            entries: album_entries,
                        },
                        cadence_protocol::CatalogSection {
                            id: "for-you".into(),
                            title: "Made For You".into(),
                            subtitle: None,
                            entries: made_for_you,
                        },
                        cadence_protocol::CatalogSection {
                            id: "top-songs".into(),
                            title: "Your Top Songs".into(),
                            subtitle: None,
                            entries: song_entries(&apple_tracks.iter().take(8).cloned().collect::<Vec<_>>()),
                        },
                    ],
                    ..Default::default()
                })
            }
            CatalogRequest::Browse { .. } => Ok(CatalogPage {
                title: Some("Browse".into()),
                sections: vec![
                    cadence_protocol::CatalogSection {
                        id: "new-music".into(),
                        title: "New Music".into(),
                        subtitle: None,
                        entries: album_entries,
                    },
                    cadence_protocol::CatalogSection {
                        id: "chart-songs".into(),
                        title: "Top Songs".into(),
                        subtitle: None,
                        entries: song_entries(&apple_tracks.iter().take(10).cloned().collect::<Vec<_>>()),
                    },
                    cadence_protocol::CatalogSection {
                        id: "stations".into(),
                        title: "Radio".into(),
                        subtitle: None,
                        entries: vec![CatalogEntry::Station {
                            station: Arc::new(cadence_protocol::CatalogStation {
                                id: "ra.985484166".into(),
                                route,
                                provider: ProviderId::Apple,
                                name: "Apple Music 1".into(),
                                subtitle: None,
                                artwork: None,
                            }),
                        }],
                    },
                ],
                ..Default::default()
            }),
            CatalogRequest::Radio => Ok(CatalogPage {
                title: Some("Radio".into()),
                sections: vec![cadence_protocol::CatalogSection {
                    id: "stations".into(),
                    title: "Stations".into(),
                    subtitle: None,
                    entries: vec![
                        CatalogEntry::Station {
                            station: Arc::new(cadence_protocol::CatalogStation {
                                id: "ra.985484166".into(),
                                route,
                                provider: ProviderId::Apple,
                                name: "Apple Music 1".into(),
                                subtitle: None,
                                artwork: None,
                            }),
                        },
                        CatalogEntry::Station {
                            station: Arc::new(cadence_protocol::CatalogStation {
                                id: "ra.mock-hits".into(),
                                route,
                                provider: ProviderId::Apple,
                                name: "Cadence Radio".into(),
                                subtitle: None,
                                artwork: None,
                            }),
                        },
                    ],
                }],
                ..Default::default()
            }),
            CatalogRequest::Album { id, .. } | CatalogRequest::Playlist { id, .. } | CatalogRequest::LibraryDetail { id, .. } => {
                let album = album_by_id(&id).or_else(|| inner.catalog_albums.first().cloned());
                let title = album.as_ref().map(|album| album.title.clone()).unwrap_or_else(|| "Mock Album".into());
                let tracks: Vec<Arc<TrackRef>> =
                    apple_tracks.iter().filter(|track| track.album.as_deref() == Some(title.as_str())).cloned().collect();
                let tracks = if tracks.is_empty() { apple_tracks.clone() } else { tracks };
                Ok(CatalogPage {
                    title: Some(title),
                    subtitle: album.as_ref().and_then(|album| (!album.artist.is_empty()).then(|| album.artist.clone())),
                    artwork: album.as_ref().and_then(|album| album.artwork.clone()),
                    sections: vec![cadence_protocol::CatalogSection {
                        id: "tracks".into(),
                        title: "Tracks".into(),
                        subtitle: None,
                        entries: song_entries(&tracks),
                    }],
                    ..Default::default()
                })
            }
            CatalogRequest::Artist { id } => {
                // A page saved from a real provider, to see the design with real pictures.
                if let Some(saved) = std::env::var_os("CADENCE_MOCK_ARTIST_PAGE") {
                    let json = std::fs::read(&saved).map_err(|error| CadenceError::fatal(error.to_string()))?;
                    return serde_json::from_slice(&json).map_err(|error| CadenceError::fatal(error.to_string()));
                }
                let name = artist_name_by_id(&id).or_else(|| names.first().cloned()).unwrap_or_else(|| "Mock Artist".into());
                let others: Vec<CatalogEntry> = names.iter().map(|name| artist_entry(route, name)).collect();
                let CatalogEntry::Artist { artist } = artist_entry(route, &name) else {
                    return Err(CadenceError::fatal("artist_entry made another kind of entry"));
                };
                Ok(crate::artist::page(&artist, &apple_tracks, &apple_albums, &others))
            }
            CatalogRequest::Library { collection, offset, limit } => {
                let offset = offset.unwrap_or(0) as usize;
                match collection {
                    cadence_protocol::CatalogCollection::Songs => {
                        let limit = limit.unwrap_or(25) as usize;
                        let end = offset.saturating_add(limit).min(apple_tracks.len());
                        let slice = apple_tracks.get(offset.min(apple_tracks.len())..end).unwrap_or(&[]).to_vec();
                        let next_offset = (offset + slice.len() < apple_tracks.len()).then_some((offset + slice.len()) as u32);
                        Ok(CatalogPage {
                            title: Some("Library — Songs".into()),
                            sections: vec![cadence_protocol::CatalogSection {
                                id: "library-songs".into(),
                                title: "Songs".into(),
                                subtitle: None,
                                entries: song_entries(&slice),
                            }],
                            next_offset,
                            ..Default::default()
                        })
                    }
                    cadence_protocol::CatalogCollection::Albums => Ok(CatalogPage {
                        title: Some("Library — Albums".into()),
                        sections: vec![cadence_protocol::CatalogSection {
                            id: "library-albums".into(),
                            title: "Albums".into(),
                            subtitle: None,
                            entries: album_entries,
                        }],
                        ..Default::default()
                    }),
                    cadence_protocol::CatalogCollection::Artists => Ok(CatalogPage {
                        title: Some("Library — Artists".into()),
                        sections: vec![cadence_protocol::CatalogSection {
                            id: "library-artists".into(),
                            title: "Artists".into(),
                            subtitle: None,
                            entries: names.iter().map(|name| artist_entry(route, name)).collect(),
                        }],
                        ..Default::default()
                    }),
                    cadence_protocol::CatalogCollection::Playlists => {
                        let all = library_playlists(route, &apple_tracks);
                        let end = offset.saturating_add(limit.unwrap_or(50) as usize).min(all.len());
                        Ok(CatalogPage {
                            title: Some("Library — Playlists".into()),
                            sections: vec![cadence_protocol::CatalogSection {
                                id: "library-playlists".into(),
                                title: "Playlists".into(),
                                subtitle: None,
                                entries: all.get(offset.min(end)..end).unwrap_or(&[]).to_vec(),
                            }],
                            next_offset: (end < all.len()).then_some(end as u32),
                            ..Default::default()
                        })
                    }
                }
            }
            CatalogRequest::Lyrics { song_id } => {
                let lyrics = track_by_song_id(&song_id).and_then(|track| track.lyrics.clone()).unwrap_or_default();
                Ok(CatalogPage { sections: Vec::new(), lyrics: Some(lyrics), ..Default::default() })
            }
            CatalogRequest::SongLinks { song_id } => {
                let track = track_by_song_id(&song_id);
                let album = track.as_ref().and_then(|track| {
                    inner.catalog_albums.iter().find(|album| Some(album.title.as_str()) == track.album.as_deref()).cloned()
                });
                let artist_name = track.as_ref().and_then(|track| track.artists.first().map(|artist| artist.name.clone()));
                let mut entries = Vec::new();
                if let Some(album) = album {
                    entries.push(CatalogEntry::Album {
                        album: Arc::new(CatalogContainer {
                            kind: ContainerKind::Album,
                            id: format!("mock-album-{}", album.id),
                            route,
                            provider: ProviderId::Apple,
                            title: album.title.clone(),
                            subtitle: (!album.artist.is_empty()).then(|| album.artist.clone()),
                            artwork: album.artwork.clone(),
                            item_count: Some(f64::from(album.track_count)),
                            year: album.year,
                            release_date: None,
                            is_library_item: false,
                        }),
                    });
                }
                if let Some(name) = artist_name {
                    entries.push(artist_entry(route, &name));
                }
                Ok(CatalogPage {
                    sections: vec![cadence_protocol::CatalogSection {
                        id: "song-links".into(),
                        title: String::new(),
                        subtitle: None,
                        entries,
                    }],
                    ..Default::default()
                })
            }
            CatalogRequest::AddToLibrary { .. } | CatalogRequest::Beats { .. } => Ok(CatalogPage::default()),
        }
    }
}

impl MockBackend {
    fn remote_set_enabled_apply(&self, enabled: bool) -> Result<RemoteStatus> {
        let (status, events) = {
            let mut inner = self.inner.lock();
            let mut next = inner.remote.clone();
            next.enabled = enabled;
            next.pairing = if enabled { next.pairing } else { None };
            next.server = if enabled {
                RemoteServerState::On { port: cadence_protocol::REMOTE_DEFAULT_PORT, addresses: vec!["192.168.1.20".into()] }
            } else {
                RemoteServerState::Off
            };
            next.devices = next
                .devices
                .iter()
                .map(|device| RemotePairedDevice { online: enabled && device.id == "mock-phone", ..device.clone() })
                .collect();
            if !enabled {
                next.active_output = None;
            }
            let mut events = Vec::new();
            set_remote(&mut inner, next, &mut events);
            (inner.remote.clone(), events)
        };
        self.emit(events);
        Ok(status)
    }

    fn remote_start_pairing_apply(&self) -> Result<RemoteStatus> {
        let (status, events) = {
            let mut inner = self.inner.lock();
            let code = "482913";
            let link = format!("cadence://pair?h=192.168.1.20&p=47820&c={code}&n=mock");
            let qr_svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\"><rect width=\"10\" height=\"10\" fill=\"#fff\"/><path d=\"M1 1h3v3H1zM6 1h3v3H6zM1 6h3v3H1zM6 6h1v1H6zM8 7h1v2H8z\" fill=\"#000\"/></svg>";
            let mut next = inner.remote.clone();
            next.pairing = Some(cadence_protocol::RemotePairing {
                code: code.into(),
                expires_at_ms: now_ms() + 300_000.0,
                link,
                qr_svg: qr_svg.into(),
            });
            let mut events = Vec::new();
            set_remote(&mut inner, next, &mut events);
            (inner.remote.clone(), events)
        };
        self.emit(events);
        Ok(status)
    }

    fn remote_cancel_pairing_apply(&self) -> Result<RemoteStatus> {
        let (status, events) = {
            let mut inner = self.inner.lock();
            let mut next = inner.remote.clone();
            next.pairing = None;
            let mut events = Vec::new();
            set_remote(&mut inner, next, &mut events);
            (inner.remote.clone(), events)
        };
        self.emit(events);
        Ok(status)
    }

    fn remote_revoke_apply(&self, device_id: String) -> Result<RemoteStatus> {
        let (status, events) = {
            let mut inner = self.inner.lock();
            let mut next = inner.remote.clone();
            next.devices.retain(|device| device.id != device_id);
            let mut events = Vec::new();
            set_remote(&mut inner, next, &mut events);
            (inner.remote.clone(), events)
        };
        self.emit(events);
        Ok(status)
    }

    fn remote_handoff_apply(&self, device_id: String) -> Result<RemoteStatus> {
        let result = {
            let mut inner = self.inner.lock();
            let device = inner.remote.devices.iter().find(|device| device.id == device_id).cloned();
            let Some(device) = device.filter(|device| device.online) else {
                return Err(CadenceError::fatal("That phone is not connected. Open Cadence on it first."));
            };
            let Some(current) = inner.snapshot.current.clone() else {
                return Err(CadenceError::fatal("Nothing is playing to move to the phone."));
            };
            let mut events = Vec::new();
            let position_ms = inner.snapshot.position_ms
                + if inner.snapshot.status == PlaybackStatus::Playing { now_ms() - inner.snapshot.position_at_ms } else { 0.0 };
            if inner.snapshot.status == PlaybackStatus::Playing {
                inner.snapshot.status = PlaybackStatus::Paused;
                inner.snapshot.position_at_ms = now_ms();
                snapshot_event_inner(&inner, &mut events);
            }
            let mut next = inner.remote.clone();
            next.active_output = Some(RemoteActiveOutput {
                report: cadence_protocol::RemoteOutputReport {
                    queue_id: current.queue_id,
                    playing: true,
                    position_ms,
                    duration_ms: inner.snapshot.duration_ms,
                    volume: 0.7,
                },
                device_id,
                device_name: device.name,
                reported_at_ms: now_ms(),
            });
            set_remote(&mut inner, next, &mut events);
            (inner.remote.clone(), events)
        };
        self.emit(result.1);
        self.update_timing();
        Ok(result.0)
    }

    fn remote_reclaim_apply(&self) -> Result<RemoteStatus> {
        let active = { self.inner.lock().remote.active_output.clone() };
        let Some(out) = active else {
            return Ok(self.inner.lock().remote.clone());
        };
        let position_ms = out.report.position_ms + if out.report.playing { now_ms() - out.reported_at_ms } else { 0.0 };
        let (status, events) = {
            let mut inner = self.inner.lock();
            let mut events = Vec::new();
            let mut next = inner.remote.clone();
            next.active_output = None;
            set_remote(&mut inner, next, &mut events);
            if let Some(index) = inner.queue.items.iter().position(|item| item.queue_id == out.report.queue_id) {
                queue_mut(&mut inner).current_index = index as i64;
                queue_event_inner(&inner, &mut events);
                load_current(&mut inner, true, &mut events);
                inner.snapshot.position_ms = position_ms.clamp(0.0, inner.snapshot.duration_ms);
                inner.snapshot.position_at_ms = now_ms();
                if let Some(lease) = &inner.snapshot.lease {
                    events.push(BackendEvent::Coordinator(CoordinatorEvent::Position {
                        position_ms: inner.snapshot.position_ms,
                        at_ms: inner.snapshot.position_at_ms,
                        generation_id: lease.generation_id,
                    }));
                }
            }
            (inner.remote.clone(), events)
        };
        self.emit(events);
        self.update_timing();
        Ok(status)
    }
}

impl Backend for MockBackend {
    fn spawn(&self, task: Pin<Box<dyn Future<Output = ()> + Send + 'static>>) {
        let mut task = task;
        if let Some(clock) = self.virtual_clock.get() {
            let waker = Waker::from(Arc::new(NoopWake));
            let mut cx = Context::from_waker(&waker);
            if task.as_mut().poll(&mut cx).is_pending() {
                clock.deferred.lock().push(task);
            }
            return;
        }
        let waker = Arc::new(ThreadWake { thread: thread::current() }).into();
        let mut cx = Context::from_waker(&waker);
        match task.as_mut().poll(&mut cx) {
            Poll::Ready(()) => {}
            Poll::Pending => {
                let _ = thread::Builder::new().name("cadence-mock-task".into()).spawn(move || block_on(task));
            }
        }
    }

    fn subscribe(&self, sink: EventSink) {
        let mut inner = self.inner.lock();
        if inner.sink.is_none() {
            inner.sink = Some(sink);
        }
    }

    fn set_spectrum_enabled(&self, enabled: bool) {
        self.inner.lock().spectrum_enabled = enabled;
    }

    fn send_command(&self, command: PlaybackCommand) -> Task<()> {
        self.run_task(move |backend| backend.apply_command(command))
    }

    fn snapshot(&self) -> PlaybackSnapshot {
        self.inner.lock().snapshot.clone()
    }

    fn queue(&self) -> Arc<QueueState> {
        self.inner.lock().queue.clone()
    }

    fn capabilities(&self) -> Vec<RouteCapabilities> {
        self.inner.lock().capabilities.clone()
    }

    fn library_tracks(&self, query: LibraryQuery) -> Task<Vec<Arc<TrackRef>>> {
        self.run_task(move |backend| backend.query_library_tracks(query))
    }

    fn library_albums(&self, query: LibraryQuery) -> Task<Vec<Arc<LibraryAlbum>>> {
        self.run_task(move |backend| backend.query_library_albums(query))
    }

    fn library_artists(&self, _query: LibraryQuery) -> Task<Vec<LibraryArtist>> {
        self.run_task(|backend| backend.query_library_artists())
    }

    fn library_track(&self, id: String) -> Task<Option<Arc<TrackRef>>> {
        self.run_task(move |backend| backend.library_track_by_id(id))
    }

    fn library_counts(&self) -> Task<LibraryCounts> {
        self.run_task(|backend| {
            let inner = backend.inner.lock();
            Ok(LibraryCounts { albums: inner.albums.len() as u32, tracks: inner.tracks.len() as u32 })
        })
    }

    fn library_roots(&self) -> Vec<PathBuf> {
        vec![PathBuf::from("/music"), PathBuf::from("/music/flac")]
    }

    fn library_add_roots(&self, _paths: Vec<PathBuf>) -> Task<()> {
        self.run_task(|backend| backend.scan())
    }

    fn library_rescan(&self) -> Task<()> {
        self.run_task(|backend| backend.scan())
    }

    fn library_remove_roots(&self, _paths: Vec<PathBuf>) -> Task<()> {
        self.run_task(|_| Ok(()))
    }

    fn library_import_lyrics(&self, track_id: String, _file: PathBuf) -> Task<Arc<TrackRef>> {
        self.run_task(move |backend| {
            backend.mutate_track(&track_id, |track| {
                track.lyrics = Some("[00:00.50]Signal on the wire\n[00:04.00]Numbers in the rain".into());
            })
        })
    }

    fn library_set_lyrics_offset(&self, track_id: String, offset_ms: f64) -> Task<Arc<TrackRef>> {
        self.run_task(move |backend| backend.mutate_track(&track_id, |track| track.lyrics_offset_ms = Some(offset_ms)))
    }

    fn set_eq(&self, bands: Vec<EqBand>) -> Task<()> {
        self.run_task(move |backend| backend.set_eq_apply(bands))
    }

    fn list_devices(&self) -> Task<Vec<AudioDevice>> {
        self.run_task(|backend| Ok(backend.inner.lock().devices.clone()))
    }

    fn set_device(&self, name: Option<String>) -> Task<()> {
        self.run_task(move |backend| backend.set_device_apply(name))
    }

    fn sign_in(&self, route: RouteId) -> Task<()> {
        self.run_task(move |backend| backend.sign_in_apply(route))
    }

    fn sign_out(&self, route: RouteId) -> Task<()> {
        self.run_task(move |backend| backend.sign_out_apply(route))
    }

    fn platform(&self) -> PlatformId {
        self.inner.lock().platform
    }

    fn set_platform(&self, platform: PlatformId) -> Task<()> {
        self.run_task(move |backend| {
            backend.inner.lock().platform = platform;
            Ok(())
        })
    }

    fn catalog(&self, route: RouteId, request: CatalogRequest) -> Task<CatalogPage> {
        let weak = self.weak();
        Box::pin(async move {
            let Some(backend) = weak.upgrade() else {
                return Err(CadenceError::fatal("The mock backend is no longer running."));
            };
            if let Some(delay) = backend.catalog_delay {
                CatalogDelay::new(delay).await;
            }
            backend.catalog_apply(route, request)
        })
    }

    fn search_provider(&self, route: RouteId, text: String) -> Task<Vec<Arc<TrackRef>>> {
        self.run_task(move |backend| backend.provider_search(route, text))
    }

    fn find_lyrics(&self, request: LyricsRequest) -> Task<Option<LyricsResult>> {
        let clock = self.virtual_clock.get().cloned();
        let weak = self.weak();
        Box::pin(async move {
            // The React mock answers lookups after 120 ms.
            match clock {
                Some(clock) => VirtualDelay::new(clock, 120.0).await,
                None => CatalogDelay::new(Duration::from_millis(120)).await,
            }
            let Some(backend) = weak.upgrade() else {
                return Err(CadenceError::fatal("The mock backend is no longer running."));
            };
            backend.find_lyrics_apply(request)
        })
    }

    fn remote_status(&self) -> RemoteStatus {
        self.inner.lock().remote.clone()
    }

    fn remote_set_enabled(&self, enabled: bool) -> Task<RemoteStatus> {
        self.run_task(move |backend| backend.remote_set_enabled_apply(enabled))
    }

    fn remote_start_pairing(&self) -> Task<RemoteStatus> {
        self.run_task(|backend| backend.remote_start_pairing_apply())
    }

    fn remote_cancel_pairing(&self) -> Task<RemoteStatus> {
        self.run_task(|backend| backend.remote_cancel_pairing_apply())
    }

    fn remote_revoke(&self, device_id: String) -> Task<RemoteStatus> {
        self.run_task(move |backend| backend.remote_revoke_apply(device_id))
    }

    fn remote_handoff(&self, device_id: String) -> Task<RemoteStatus> {
        self.run_task(move |backend| backend.remote_handoff_apply(device_id))
    }

    fn remote_reclaim(&self) -> Task<RemoteStatus> {
        self.run_task(|backend| backend.remote_reclaim_apply())
    }

    fn shutdown(&self) {
        {
            let mut inner = self.inner.lock();
            inner.snapshot.status = PlaybackStatus::Stopped;
            inner.snapshot.position_ms = 0.0;
        }
        let mut state = self.timing.state.lock();
        state.shutdown = true;
        self.timing.condvar.notify_all();
    }
}

/// One playlist, or as many as `CADENCE_MOCK_PLAYLISTS` says: some with covers, some with long names.
fn library_playlists(route: RouteId, tracks: &[Arc<TrackRef>]) -> Vec<CatalogEntry> {
    const NAMES: [&str; 8] = [
        "Late Night Rotation",
        "Sunday Kitchen",
        "Deep focus for long train journeys, rainy mornings and everything after",
        "Gym",
        "Summer 2024",
        "Songs my brother sent me",
        "Driving",
        "Piano",
    ];
    let count = std::env::var("CADENCE_MOCK_PLAYLISTS").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(1);
    (0..count)
        .map(|at| CatalogEntry::Playlist {
            playlist: Arc::new(CatalogContainer {
                kind: ContainerKind::Playlist,
                id: format!("pl.mock-{}", at + 1),
                route,
                provider: ProviderId::Apple,
                title: if at < NAMES.len() { NAMES[at].into() } else { format!("{} {}", NAMES[at % NAMES.len()], at / NAMES.len() + 1) },
                subtitle: None,
                artwork: if count > 1 && at % 3 != 0 {
                    tracks.get(at * 5 % tracks.len().max(1)).and_then(|t| t.artwork.clone())
                } else {
                    None
                },
                item_count: (count > 1).then_some([24.0, 60.0, 130.0, 12.0][at % 4]),
                year: None,
                release_date: None,
                is_library_item: true,
            }),
        })
        .collect()
}
