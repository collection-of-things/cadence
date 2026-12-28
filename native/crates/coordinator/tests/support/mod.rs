#![allow(dead_code)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use async_trait::async_trait;
use cadence_coordinator::{AdapterRegistry, Coordinator, CoordinatorDeps};
use cadence_protocol::{
    AdapterEvent, AdapterFeatures, AdapterSink, ArtistRef, AudioCapabilities, Availability, CadenceError, PlaybackCapabilities,
    PlaybackEngine, PlaybackLease, PlaybackStatus, ProviderId, QueueItem, Result, RouteAdapter, RouteCapabilities, RouteId, RouteState,
    TrackRef, TrackSource, Tri, VisualsCapabilities, VisualsKind,
};
use cadence_settings::SettingsStore;
use parking_lot::Mutex;
use tokio::sync::Notify;

#[derive(Clone, Debug, PartialEq)]
pub struct PlayedItem {
    pub queue_id: Arc<str>,
    pub generation_id: i64,
    pub position_ms: Option<f64>,
}

type PrepareHook = Arc<dyn Fn(&FakeAdapter) + Send + Sync>;
type PlayHook = Arc<dyn Fn(&FakeAdapter, &QueueItem, &PlaybackLease, Option<f64>) + Send + Sync>;
type LeaseHook = Arc<dyn Fn(&FakeAdapter, &PlaybackLease) + Send + Sync>;
type PrefetchHook = Arc<dyn Fn(&FakeAdapter, &QueueItem) + Send + Sync>;

pub struct InFlightGuard {
    counter: Arc<AtomicUsize>,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct FakeInner {
    calls: Vec<String>,
    sink: Option<AdapterSink>,
    fail_play: Option<CadenceError>,
    fail_prepare: Option<CadenceError>,
    fail_prefetch: Option<CadenceError>,
    fail_restore: Option<CadenceError>,
    volumes: Vec<f64>,
    played_items: Vec<PlayedItem>,
    prepare_hook: Option<PrepareHook>,
    play_hook: Option<PlayHook>,
    stop_hook: Option<LeaseHook>,
    resume_hook: Option<LeaseHook>,
    prefetch_hook: Option<PrefetchHook>,
    prepare_gate: Option<Arc<Notify>>,
    prefetch_gate: Option<Arc<Notify>>,
    play_gate: Option<Arc<Notify>>,
    hang_set_volume: bool,
    hang_set_volume_once: bool,
    hang_prepare: bool,
    hang_restore: bool,
    features: Option<AdapterFeatures>,
    delays_ms: HashMap<&'static str, u64>,
    fail_once: HashMap<&'static str, String>,
}

/// Test adapter mirroring `apps/desktop/test/fake-adapter.ts`, with hooks for the interleavings
/// the TypeScript tests monkey-patched onto it.
pub struct FakeAdapter {
    route: RouteId,
    inner: Mutex<FakeInner>,
    in_flight: Arc<AtomicUsize>,
    stop_pending: Arc<AtomicUsize>,
    stop_failed: Arc<AtomicUsize>,
    sounding_generation: Arc<AtomicI64>,
}

impl FakeAdapter {
    pub fn new(route: RouteId) -> Arc<Self> {
        Arc::new(Self {
            route,
            inner: Mutex::new(FakeInner::default()),
            in_flight: Arc::new(AtomicUsize::new(0)),
            stop_pending: Arc::new(AtomicUsize::new(0)),
            stop_failed: Arc::new(AtomicUsize::new(0)),
            sounding_generation: Arc::new(AtomicI64::new(0)),
        })
    }

    pub fn calls(&self) -> Vec<String> {
        self.inner.lock().calls.clone()
    }

    pub fn in_flight(&self) -> usize {
        self.in_flight.load(Ordering::SeqCst)
    }

    pub fn stop_pending(&self) -> usize {
        self.stop_pending.load(Ordering::SeqCst)
    }

    pub fn stop_failed(&self) -> bool {
        self.stop_failed.load(Ordering::SeqCst) != 0
    }

    pub fn sounding_generation(&self) -> i64 {
        self.sounding_generation.load(Ordering::SeqCst)
    }

    pub fn set_sounding_generation(&self, generation: i64) {
        self.sounding_generation.store(generation, Ordering::SeqCst);
    }

    fn begin_call(&self) -> InFlightGuard {
        self.in_flight.fetch_add(1, Ordering::SeqCst);
        InFlightGuard { counter: self.in_flight.clone() }
    }

    pub fn volumes(&self) -> Vec<f64> {
        self.inner.lock().volumes.clone()
    }

    pub fn played_items(&self) -> Vec<PlayedItem> {
        self.inner.lock().played_items.clone()
    }

    pub fn set_fail_play(&self, message: &str) {
        self.inner.lock().fail_play = Some(CadenceError::new(message));
    }

    pub fn clear_fail_play(&self) {
        self.inner.lock().fail_play = None;
    }

    pub fn set_fail_play_coded(&self, message: &str, retriable: bool, code: &str) {
        self.inner.lock().fail_play = Some(CadenceError::fatal(message).with_code(code));
        if retriable {
            self.inner.lock().fail_play.as_mut().expect("invariant: fail_play was just set").retriable = true;
        }
    }

    pub fn set_fail_prepare(&self, message: &str) {
        self.inner.lock().fail_prepare = Some(CadenceError::new(message));
    }

    pub fn clear_fail_prepare(&self) {
        self.inner.lock().fail_prepare = None;
    }

    pub fn set_fail_prefetch(&self, message: &str) {
        self.inner.lock().fail_prefetch = Some(CadenceError::new(message));
    }

    pub fn clear_fail_prefetch(&self) {
        self.inner.lock().fail_prefetch = None;
    }

    pub fn set_hang_set_volume(&self, hang: bool) {
        self.inner.lock().hang_set_volume = hang;
    }

    pub fn hang_next_set_volume(&self) {
        self.inner.lock().hang_set_volume_once = true;
    }

    pub fn set_hang_prepare(&self, hang: bool) {
        self.inner.lock().hang_prepare = hang;
    }

    pub fn set_hang_restore(&self, hang: bool) {
        self.inner.lock().hang_restore = hang;
    }

    pub fn set_fail_restore(&self, message: &str) {
        self.inner.lock().fail_restore = Some(CadenceError::new(message));
    }

    pub fn set_prepare_hook(&self, hook: Option<PrepareHook>) {
        self.inner.lock().prepare_hook = hook;
    }

    pub fn set_play_hook(&self, hook: Option<PlayHook>) {
        self.inner.lock().play_hook = hook;
    }

    pub fn set_stop_hook(&self, hook: Option<LeaseHook>) {
        self.inner.lock().stop_hook = hook;
    }

    pub fn set_resume_hook(&self, hook: Option<LeaseHook>) {
        self.inner.lock().resume_hook = hook;
    }

    pub fn set_prefetch_hook(&self, hook: Option<PrefetchHook>) {
        self.inner.lock().prefetch_hook = hook;
    }

    pub fn defer_next_prepare(&self) -> Arc<Notify> {
        let gate = Arc::new(Notify::new());
        self.inner.lock().prepare_gate = Some(gate.clone());
        gate
    }

    pub fn defer_next_prefetch(&self) -> Arc<Notify> {
        let gate = Arc::new(Notify::new());
        self.inner.lock().prefetch_gate = Some(gate.clone());
        gate
    }

    pub fn defer_next_play(&self) -> Arc<Notify> {
        let gate = Arc::new(Notify::new());
        self.inner.lock().play_gate = Some(gate.clone());
        gate
    }

    pub fn delay_once(&self, method: &'static str, ms: u64) {
        self.inner.lock().delays_ms.insert(method, ms);
    }

    pub fn fail_once(&self, method: &'static str, message: &str) {
        self.inner.lock().fail_once.insert(method, message.into());
    }

    pub fn set_features(&self, update: impl FnOnce(&mut AdapterFeatures)) {
        let mut inner = self.inner.lock();
        let mut features = inner.features.unwrap_or_else(default_features);
        update(&mut features);
        inner.features = Some(features);
    }

    pub fn emit(&self, event: AdapterEvent) {
        if let AdapterEvent::Ended { generation_id, .. } = &event {
            let _ = self.sounding_generation.compare_exchange(*generation_id, 0, Ordering::SeqCst, Ordering::SeqCst);
        }
        let sink = self.inner.lock().sink.clone();
        if let Some(sink) = sink {
            sink(event);
        }
    }

    fn take_delay(&self, method: &'static str) -> Option<u64> {
        self.inner.lock().delays_ms.remove(method)
    }

    fn take_failure(&self, method: &'static str) -> Option<String> {
        self.inner.lock().fail_once.remove(method)
    }

    async fn apply_delay_and_failure(&self, method: &'static str) -> Result<()> {
        if let Some(ms) = self.take_delay(method) {
            tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
        }
        if let Some(message) = self.take_failure(method) {
            return Err(CadenceError::new(message));
        }
        Ok(())
    }
}

fn default_features() -> AdapterFeatures {
    AdapterFeatures { prefetch: true, ..AdapterFeatures::default() }
}

fn ready_capabilities(route: RouteId) -> RouteCapabilities {
    RouteCapabilities {
        route,
        state: RouteState::Ready,
        state_detail: None,
        playback: PlaybackCapabilities {
            engine: PlaybackEngine::NativePcm,
            can_play: true,
            can_pause: true,
            can_seek: true,
            can_next_previous: true,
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

#[async_trait]
impl RouteAdapter for FakeAdapter {
    fn route(&self) -> RouteId {
        self.route
    }

    fn features(&self) -> AdapterFeatures {
        self.inner.lock().features.unwrap_or_else(default_features)
    }

    fn set_event_sink(&self, sink: AdapterSink) {
        self.inner.lock().sink = Some(sink);
    }

    async fn capabilities(&self) -> RouteCapabilities {
        ready_capabilities(self.route)
    }

    async fn prepare(&self, _item: Option<&QueueItem>) -> Result<()> {
        let _in_flight = self.begin_call();
        self.inner.lock().calls.push("prepare".into());
        let (gate, hang, failure, hook) = {
            let mut inner = self.inner.lock();
            (inner.prepare_gate.take(), inner.hang_prepare, inner.fail_prepare.clone(), inner.prepare_hook.clone())
        };
        if let Some(gate) = gate {
            gate.notified().await;
        }
        if hang {
            std::future::pending::<()>().await;
        }
        if let Some(hook) = hook {
            hook(self);
        }
        self.apply_delay_and_failure("prepare").await?;
        if let Some(error) = failure { Err(error) } else { Ok(()) }
    }

    async fn play(&self, item: &QueueItem, lease: &PlaybackLease, position_ms: Option<f64>) -> Result<()> {
        let _in_flight = self.begin_call();
        let (failure, hook, gate) = {
            let mut inner = self.inner.lock();
            inner.calls.push(format!("play:{}:g{}", item.queue_id, lease.generation_id));
            inner.played_items.push(PlayedItem { queue_id: item.queue_id.clone(), generation_id: lease.generation_id, position_ms });
            (inner.fail_play.clone(), inner.play_hook.clone(), inner.play_gate.take())
        };
        if let Some(gate) = gate {
            gate.notified().await;
        }
        if let Some(hook) = hook {
            hook(self, item, lease, position_ms);
        }
        let delayed = self.apply_delay_and_failure("play").await;
        let result = match (delayed, failure) {
            (Err(error), _) => Err(error),
            (Ok(()), Some(error)) => Err(error),
            (Ok(()), None) => Ok(()),
        };
        if result.is_ok() {
            self.sounding_generation.store(lease.generation_id, Ordering::SeqCst);
        }
        result
    }

    async fn pause(&self, lease: &PlaybackLease) -> Result<()> {
        let _in_flight = self.begin_call();
        self.inner.lock().calls.push(format!("pause:g{}", lease.generation_id));
        self.apply_delay_and_failure("pause").await
    }

    async fn resume(&self, lease: &PlaybackLease) -> Result<()> {
        let _in_flight = self.begin_call();
        let hook = {
            let mut inner = self.inner.lock();
            inner.calls.push(format!("resume:g{}", lease.generation_id));
            inner.resume_hook.clone()
        };
        if let Some(hook) = hook {
            hook(self, lease);
        }
        self.apply_delay_and_failure("resume").await
    }

    async fn stop(&self, lease: &PlaybackLease) -> Result<()> {
        let _in_flight = self.begin_call();
        self.stop_pending.fetch_add(1, Ordering::SeqCst);
        let hook = {
            let mut inner = self.inner.lock();
            inner.calls.push(format!("stop:g{}", lease.generation_id));
            inner.stop_hook.clone()
        };
        if let Some(hook) = hook {
            hook(self, lease);
        }
        let result = self.apply_delay_and_failure("stop").await;
        self.stop_pending.fetch_sub(1, Ordering::SeqCst);
        if result.is_ok() {
            self.sounding_generation.store(0, Ordering::SeqCst);
            self.stop_failed.store(0, Ordering::SeqCst);
        } else {
            self.stop_failed.store(1, Ordering::SeqCst);
        }
        result
    }

    async fn seek(&self, lease: &PlaybackLease, position_ms: f64) -> Result<()> {
        let _in_flight = self.begin_call();
        self.inner.lock().calls.push(format!("seek:g{}:{position_ms}", lease.generation_id));
        self.apply_delay_and_failure("seek").await
    }

    async fn set_volume(&self, volume: f64) -> Result<()> {
        let _in_flight = self.begin_call();
        let hang = {
            let mut inner = self.inner.lock();
            inner.calls.push(format!("setVolume:{volume}"));
            inner.volumes.push(volume);
            inner.hang_set_volume || std::mem::take(&mut inner.hang_set_volume_once)
        };
        if hang {
            std::future::pending::<()>().await;
        }
        self.apply_delay_and_failure("setVolume").await
    }

    async fn prefetch(&self, item: &QueueItem) -> Result<bool> {
        let _in_flight = self.begin_call();
        let (failure, hook, gate) = {
            let mut inner = self.inner.lock();
            inner.calls.push(format!("prefetch:{}", item.queue_id));
            (inner.fail_prefetch.clone(), inner.prefetch_hook.clone(), inner.prefetch_gate.take())
        };
        if let Some(gate) = gate {
            gate.notified().await;
        }
        if let Some(hook) = hook {
            hook(self, item);
        }
        if let Some(error) = failure { Err(error) } else { Ok(true) }
    }

    async fn clear_prefetch(&self) -> Result<()> {
        let _in_flight = self.begin_call();
        self.inner.lock().calls.push("clearPrefetch".into());
        Ok(())
    }

    async fn set_fidelity_mode(&self, enabled: bool) -> Result<()> {
        let _in_flight = self.begin_call();
        self.inner.lock().calls.push(format!("setFidelityMode:{enabled}"));
        Ok(())
    }

    async fn set_replay_gain(&self, enabled: bool) -> Result<()> {
        let _in_flight = self.begin_call();
        self.inner.lock().calls.push(format!("setReplayGain:{enabled}"));
        Ok(())
    }

    async fn restore_after_engine_restart(&self, _item: &QueueItem, _position_ms: f64) -> Result<()> {
        let _in_flight = self.begin_call();
        let (hang, failure) = {
            let mut inner = self.inner.lock();
            inner.calls.push("restore".into());
            (inner.hang_restore, inner.fail_restore.clone())
        };
        if hang {
            std::future::pending::<()>().await;
        }
        if let Some(error) = failure { Err(error) } else { Ok(()) }
    }

    async fn dispose(&self) -> Result<()> {
        self.inner.lock().calls.push("dispose".into());
        Ok(())
    }
}

pub fn fake_track(id: &str, route: RouteId) -> Arc<TrackRef> {
    let provider = match route {
        RouteId::Local => ProviderId::Local,
        RouteId::AppleMusickit => ProviderId::Apple,
        RouteId::YoutubeMusic => ProviderId::Youtube,
        RouteId::SpotifyLibrespot | RouteId::SpotifyWeb => ProviderId::Spotify,
    };
    Arc::new(TrackRef {
        id: id.into(),
        route,
        provider,
        title: format!("Track {id}"),
        artists: vec![ArtistRef { name: "Test Artist".into(), provider_id: None }],
        album: None,
        duration_ms: 180_000.0,
        track_number: None,
        disc_number: None,
        year: None,
        genre: None,
        artwork: None,
        source: TrackSource::File { path: format!("/music/{id}.flac"), format: None },
        replay_gain_db: None,
        lyrics: None,
        lyrics_offset_ms: None,
        availability: Availability::Available,
        availability_detail: None,
    })
}

pub fn fake_item(id: &str, route: RouteId) -> QueueItem {
    QueueItem { queue_id: Arc::from(format!("in-{id}")), track: fake_track(id, route), origin: None }
}

pub fn provider_fake_item(id: &str, route: RouteId) -> QueueItem {
    let mut item = fake_item(id, route);
    item.track = Arc::new(TrackRef {
        source: TrackSource::Provider { provider_item_id: id.into(), uri: None, catalog_id: None },
        ..(*item.track).clone()
    });
    item
}

pub struct Rig {
    pub coordinator: Arc<Coordinator>,
    pub registry: Arc<AdapterRegistry>,
    pub local: Arc<FakeAdapter>,
    pub provider: Arc<FakeAdapter>,
    pub events: Arc<Mutex<Vec<cadence_protocol::CoordinatorEvent>>>,
    pub dir: tempfile::TempDir,
    pub store_path: PathBuf,
}

pub fn make_rig() -> Rig {
    make_rig_with(|_local, _provider| {})
}

pub fn make_rig_with(configure: impl FnOnce(&Arc<FakeAdapter>, &Arc<FakeAdapter>)) -> Rig {
    let dir = tempfile::tempdir().expect("tempdir");
    let store_path = dir.path().join(cadence_settings::SETTINGS_FILE);
    let store = Arc::new(SettingsStore::new(dir.path()));
    let registry = Arc::new(AdapterRegistry::new());
    let local = FakeAdapter::new(RouteId::Local);
    let provider = FakeAdapter::new(RouteId::YoutubeMusic);
    configure(&local, &provider);
    registry.register(local.clone());
    registry.register(provider.clone());
    let coordinator = Coordinator::new(CoordinatorDeps { registry: registry.clone(), store, runtime: tokio::runtime::Handle::current() });
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink_events = events.clone();
    coordinator.subscribe(Arc::new(move |event| sink_events.lock().push(event)));
    Rig { coordinator, registry, local, provider, events, dir, store_path }
}

pub async fn flush_microtasks() {
    for _ in 0..30 {
        tokio::task::yield_now().await;
    }
}

pub fn error_events(events: &[cadence_protocol::CoordinatorEvent]) -> Vec<cadence_protocol::CoordinatorEvent> {
    events.iter().filter(|event| matches!(event, cadence_protocol::CoordinatorEvent::Error { .. })).cloned().collect()
}

pub fn status_is(status: PlaybackStatus) -> impl Fn(&cadence_protocol::CoordinatorEvent) -> bool {
    move |event| matches!(event, cadence_protocol::CoordinatorEvent::Snapshot { snapshot } if snapshot.status == status)
}
