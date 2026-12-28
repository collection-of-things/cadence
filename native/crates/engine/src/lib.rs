//! In-process audio engine and the local-file route adapter.
//!
//! This crate embeds `cadence-audio` directly: there is no JSON-RPC process
//! boundary in the native app. Public engine calls that can touch a device or
//! decode pipeline are pushed onto blocking threads so async workers stay
//! responsive.

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use cadence_audio::decode::PcmKind;
use cadence_audio::engine::{EngineConfig, LoadParams, SourceSpec};
use cadence_audio::sink::{self, DeviceCaps, DeviceDesc, Negotiated};
use cadence_protocol::{
    ActiveOutput, AdapterEvent, AdapterFeatures, AdapterSink, AudioCapabilities, AudioDevice, BitDepth as ProtocolBitDepth, CadenceError,
    EqBand, FftFrame, PlaybackCapabilities, PlaybackLease, PlaybackStatus, QueueItem, Result, RouteAdapter, RouteCapabilities, RouteId,
    RouteState, Tri, VisualsCapabilities, VisualsKind,
};

pub use cadence_audio::events::EngineEvent;

type ServiceEngine = cadence_audio::engine::Engine;
type ServiceBitDepth = cadence_audio::decode::BitDepth;

/// The output stream an engine event says was opened.
pub fn active_output(event: EngineEvent) -> Option<ActiveOutput> {
    let EngineEvent::Output { device_name, sample_rate_hz, channels, bit_depth, exclusive, fidelity_bypass } = event else { return None };
    Some(ActiveOutput {
        device_name,
        sample_rate_hz: f64::from(sample_rate_hz),
        channels: u16::try_from(channels).unwrap_or(u16::MAX),
        bit_depth: match bit_depth {
            ServiceBitDepth::Int(bits) => ProtocolBitDepth::Bits(u16::try_from(bits).unwrap_or(u16::MAX)),
            ServiceBitDepth::Float => ProtocolBitDepth::Float,
        },
        fidelity_bypass,
        exclusive,
    })
}

fn lock<'a, T>(mutex: &'a Mutex<T>) -> MutexGuard<'a, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

fn cadence_error(error: anyhow::Error) -> CadenceError {
    CadenceError::new(format!("{error:#}"))
}

fn join_error(error: tokio::task::JoinError) -> CadenceError {
    CadenceError::fatal(format!("blocking audio task failed: {error}"))
}

fn generation_u64(generation_id: i64) -> Result<u64> {
    u64::try_from(generation_id).map_err(|_| CadenceError::fatal(format!("invalid negative generation id {generation_id}")))
}

/// Construction options for the shared audio engine.
#[derive(Clone, Debug)]
pub struct EngineOptions {
    /// Use the virtual clocked output. Tests must set this; it never opens a
    /// real device or produces audible sound.
    pub null_sink: bool,
    /// Initially selected real-device name. `None` is the system default.
    pub device: Option<String>,
    /// Null-device rate; ignored for real devices.
    pub null_rate: u32,
    /// Test-only unpaced null output.
    pub null_fast: bool,
    /// Null output that stages its sound like a real device, for whole runs without sound.
    pub null_staged: bool,
}

impl Default for EngineOptions {
    fn default() -> Self {
        Self { null_sink: false, device: None, null_rate: 48_000, null_fast: false, null_staged: false }
    }
}

/// The output closes this long after a stop, and reopens on the next play.
const IDLE_CLOSE_AFTER: Duration = Duration::from_secs(2);

/// How long a seek waits for the engine to finish a song change or a stream rebuild.
const SEEK_PATIENCE: Duration = Duration::from_secs(1);

fn engine_config(options: &EngineOptions) -> EngineConfig {
    EngineConfig {
        null_sink: options.null_sink,
        null_rate: options.null_rate,
        null_kind: PcmKind::F32,
        null_fast: options.null_fast,
        null_staged: options.null_staged,
        idle_close_after: Some(IDLE_CLOSE_AFTER),
        ..Default::default()
    }
}

/// Capabilities are resolved lazily because even querying CPAL can block and
/// `AudioEngine::new` is required to be cheap. The first actual use happens
/// inside an engine/device call that has already been moved off async workers.
struct LazyCaps {
    cfg: EngineConfig,
    device: Option<String>,
    inner: Mutex<Option<Arc<dyn DeviceCaps>>>,
}

impl LazyCaps {
    fn resolve(&self) -> Arc<dyn DeviceCaps> {
        let mut cached = lock(&self.inner);
        if let Some(caps) = cached.as_ref() {
            return Arc::clone(caps);
        }
        let resolved = if self.cfg.null_sink { sink::initial_caps(&self.cfg) } else { sink::device_caps(self.device.as_deref()) };
        match resolved {
            Ok(caps) => {
                *cached = Some(Arc::clone(&caps));
                caps
            }
            // Not cached: a device plugged in later must be found by the next play.
            Err(error) => Arc::new(sink::UnavailableCaps { reason: format!("{error:#}") }),
        }
    }
}

impl DeviceCaps for LazyCaps {
    fn name(&self) -> String {
        self.resolve().name()
    }
    fn default_rate(&self) -> u32 {
        self.resolve().default_rate()
    }
    fn default_channels(&self) -> u32 {
        self.resolve().default_channels()
    }
    fn max_channels(&self) -> u32 {
        self.resolve().max_channels()
    }
    fn default_kind(&self) -> PcmKind {
        self.resolve().default_kind()
    }
    fn accepts(&self, rate: u32, channels: u32, depth: ServiceBitDepth) -> Option<PcmKind> {
        self.resolve().accepts(rate, channels, depth)
    }
    fn list(&self) -> Vec<DeviceDesc> {
        self.resolve().list()
    }
    fn device_error(&self) -> Option<String> {
        self.resolve().device_error()
    }
    fn open_stream(&self, neg: &Negotiated, core: Arc<Mutex<cadence_audio::engine::OutputCore>>) -> anyhow::Result<Box<dyn sink::Sink>> {
        self.resolve().open_stream(neg, core)
    }
    fn is_pipewire(&self) -> bool {
        self.resolve().is_pipewire()
    }
    fn error_cell(&self) -> Option<Arc<Mutex<Option<String>>>> {
        self.resolve().error_cell()
    }
    fn has_explicit_target(&self) -> bool {
        self.resolve().has_explicit_target()
    }
}

/// Shared in-process audio engine.
pub struct AudioEngine {
    inner: Arc<ServiceEngine>,
    monitor_started: AtomicBool,
    shutdown: AtomicBool,
}

impl AudioEngine {
    /// Cheap constructor: no device caps query, no output stream, no decoder,
    /// and no monitor thread. Those are all started by the first use that
    /// needs them.
    pub fn new(options: EngineOptions) -> Arc<Self> {
        let cfg = engine_config(&options);
        let device_name = if options.null_sink { "null-sink" } else { "default" };
        let caps: Arc<dyn DeviceCaps> =
            Arc::new(LazyCaps { cfg: engine_config(&options), device: options.device, inner: Mutex::new(None) });
        // Placeholder only: the sink is unhealthy, so the first load performs
        // the real negotiation/open. The values therefore need not come from
        // hardware here.
        let initial = Negotiated {
            rate: options.null_rate,
            channels: 2,
            kind: PcmKind::F32,
            device_name: device_name.into(),
            positions: sink::resolve_positions(None, 2),
        };
        let (core, _tap, fft_cons) = ServiceEngine::make_core(initial, None);
        let inner = ServiceEngine::new(cfg, Arc::new(|_| {}), Box::new(sink::DeadSink), caps, fft_cons, core);
        // Native consumers use subscribe(). Keeping the compatibility JSON
        // sink disabled is what removes serde work from position/FFT ticks.
        inner.set_json_events_enabled(false);
        inner.set_spectrum_dense(true);
        Arc::new(Self { inner, monitor_started: AtomicBool::new(false), shutdown: AtomicBool::new(false) })
    }

    fn ensure_monitor(&self) {
        if !self.monitor_started.swap(true, Ordering::AcqRel) {
            self.inner.start_monitor();
        }
    }

    async fn blocking<T, F>(&self, f: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(Arc<ServiceEngine>) -> anyhow::Result<T> + Send + 'static,
    {
        let inner = Arc::clone(&self.inner);
        tokio::task::spawn_blocking(move || f(inner)).await.map_err(join_error)?.map_err(cadence_error)
    }

    /// Adapter for local library files.
    pub fn local_adapter(self: &Arc<Self>) -> Arc<dyn RouteAdapter> {
        Arc::new(LocalRouteAdapter::new(Arc::clone(self)))
    }

    /// Toggle spectrum analysis. Off means no render-thread FFT copy, no FFT
    /// math, and no FFT events.
    pub fn set_spectrum_enabled(&self, enabled: bool) {
        self.inner.set_spectrum_enabled(enabled);
    }

    /// Set parametric EQ gains without blocking the caller's async worker.
    pub async fn set_eq(&self, bands: Vec<EqBand>) -> Result<()> {
        let bands: Vec<(f64, f64)> = bands.into_iter().map(|b| (b.freq_hz, b.gain_db)).collect();
        self.blocking(move |engine| engine.set_eq(&bands).map(|_| ())).await
    }

    /// Enumerate output devices. This is the only public call that may touch
    /// real-device enumeration, and it runs on a blocking thread.
    pub async fn list_devices(&self) -> Result<Vec<AudioDevice>> {
        self.blocking(move |engine| {
            Ok(engine.list_device_descs().into_iter().map(|d| AudioDevice { name: d.name, is_default: d.is_default }).collect())
        })
        .await
    }

    /// Select an output device (`None` means default). While idle this only
    /// commits the target; the device itself opens on the next play.
    pub async fn set_device(&self, name: Option<String>) -> Result<()> {
        self.blocking(move |engine| engine.set_device(name.as_deref()).map(|_| ())).await
    }

    /// Open a pushed-PCM source in the same graph (for librespot and similar
    /// external decoders).
    pub async fn open_stream(&self, spec: StreamSpec) -> Result<PcmStream> {
        self.open(spec, false).await
    }

    /// The same, silent until [`Self::play`]: for a source that is only just beginning to come in.
    pub async fn open_stream_paused(&self, spec: StreamSpec) -> Result<PcmStream> {
        self.open(spec, true).await
    }

    async fn open(&self, spec: StreamSpec, start_paused: bool) -> Result<PcmStream> {
        self.ensure_monitor();
        let generation = generation_u64(spec.generation_id)?;
        let bit_depth = match spec.bit_depth {
            ProtocolBitDepth::Bits(bits) => ServiceBitDepth::Int(u32::from(bits)),
            ProtocolBitDepth::Float => ServiceBitDepth::Float,
        };
        let queue_id = spec.queue_id.clone();
        self.blocking(move |engine| {
            engine
                .load(LoadParams {
                    queue_id: spec.queue_id.clone(),
                    generation_id: generation,
                    source: SourceSpec::PcmStream { sample_rate_hz: spec.sample_rate_hz, channels: spec.channels, bit_depth },
                    start_paused,
                    position_ms: spec.position_ms,
                    replay_gain_db: None,
                })
                .map(|_| ())
        })
        .await?;
        Ok(PcmStream { engine: Arc::clone(&self.inner), queue_id, open: AtomicBool::new(true) })
    }

    pub async fn play(&self, generation_id: i64) -> Result<()> {
        let generation = generation_u64(generation_id)?;
        self.blocking(move |engine| engine.play(generation).map(|_| ())).await
    }

    pub async fn pause(&self, generation_id: i64) -> Result<()> {
        let generation = generation_u64(generation_id)?;
        self.blocking(move |engine| engine.pause(generation).map(|_| ())).await
    }

    pub async fn stop(&self, generation_id: i64) -> Result<()> {
        let generation = generation_u64(generation_id)?;
        self.blocking(move |engine| engine.stop(generation).map(|_| ())).await
    }

    /// Stop `generation_id` and everything before it, even while it is still loading.
    pub async fn cancel(&self, generation_id: i64) -> Result<()> {
        let generation = generation_u64(generation_id)?;
        self.blocking(move |engine| engine.cancel(generation).map(|_| ())).await
    }

    /// Set the output gain. The coordinator has already turned the listener's level into a gain.
    pub async fn set_volume_gain(&self, gain: f64) -> Result<()> {
        self.blocking(move |engine| engine.set_volume(gain).map(|_| ())).await
    }

    /// The place in the loaded source that is heard now.
    pub fn heard_ms(&self) -> f64 {
        self.inner.audible_position_ms() as f64
    }

    /// How long the device takes to play what it was given; Bluetooth takes long.
    pub fn output_delay_ms(&self) -> f64 {
        self.inner.device_delay_ms() as f64
    }

    /// Subscribe to typed service events. Position and FFT never pass through
    /// JSON in this process.
    pub fn subscribe(&self, f: Arc<dyn Fn(EngineEvent) + Send + Sync>) {
        self.inner.subscribe_typed(f);
    }

    /// Stop output and the monitor. The engine object is not reusable after
    /// this; backend shutdown owns the process lifetime.
    pub fn shutdown(&self) {
        if !self.shutdown.swap(true, Ordering::AcqRel) {
            self.inner.shutdown();
        }
    }
}

/// Format of a provider-decoded PCM stream.
#[derive(Clone, Debug, PartialEq)]
pub struct StreamSpec {
    pub queue_id: String,
    pub generation_id: i64,
    pub sample_rate_hz: u32,
    pub channels: u32,
    pub bit_depth: ProtocolBitDepth,
    pub position_ms: u64,
}

/// Blocking push channel for provider PCM. `write` waits for room, through a
/// pause too, and fails only once the stream is closed (ended, stopped or
/// replaced). Call it from a thread of its own, never an async worker.
pub struct PcmStream {
    engine: Arc<ServiceEngine>,
    queue_id: String,
    open: AtomicBool,
}

impl PcmStream {
    pub fn write(&self, frames: &[u8]) -> Result<()> {
        if !self.open.load(Ordering::Acquire) {
            return Err(CadenceError::fatal("pcm stream is closed"));
        }
        self.engine.feed_blocking(&self.queue_id, frames).map_err(cadence_error)
    }

    pub fn end(&self) {
        if self.open.swap(false, Ordering::AcqRel) {
            let _ = self.engine.feed(&self.queue_id, &[], true, false);
        }
    }

    pub fn abort(&self) {
        if self.open.swap(false, Ordering::AcqRel) {
            let _ = self.engine.feed(&self.queue_id, &[], false, true);
        }
    }
}

#[derive(Default)]
struct AdapterState {
    last_load_generation: i64,
    last_loaded_queue_id: Option<String>,
    known_queue_ids: HashSet<String>,
    known_order: VecDeque<String>,
    fidelity_mode: bool,
    replay_gain: bool,
    observed_gapless: bool,
    observed_exclusive: Option<bool>,
    loading_queue_id: Option<String>,
}

impl AdapterState {
    fn remember_queue_id(&mut self, queue_id: &str) {
        if self.known_queue_ids.insert(queue_id.to_owned()) {
            self.known_order.push_back(queue_id.to_owned());
        }
        while self.known_order.len() > 512 {
            if let Some(old) = self.known_order.pop_front() {
                self.known_queue_ids.remove(&old);
            }
        }
    }
}

/// Rust port of `apps/desktop/src/adapters/local-route-adapter.ts`.
struct LocalRouteAdapter {
    engine: Arc<AudioEngine>,
    state: Arc<Mutex<AdapterState>>,
    sink: Arc<Mutex<Option<AdapterSink>>>,
}

impl LocalRouteAdapter {
    fn new(engine: Arc<AudioEngine>) -> Self {
        let state = Arc::new(Mutex::new(AdapterState::default()));
        let sink = Arc::new(Mutex::new(None));
        let adapter = Self { engine, state: Arc::clone(&state), sink: Arc::clone(&sink) };
        // The engine outlives the route object, so the subscription captures
        // only the event state/sink needed for translation — never the
        // adapter itself, which would cycle through the engine.
        let event_state = Arc::downgrade(&state);
        let event_sink = Arc::downgrade(&sink);
        adapter.engine.subscribe(Arc::new(move |event| {
            if let (Some(state), Some(sink)) = (event_state.upgrade(), event_sink.upgrade()) {
                translate_adapter_event(&state, &sink, event);
            }
        }));
        adapter
    }
}

struct AdapterEventTranslator {
    state: Arc<Mutex<AdapterState>>,
    sink: Arc<Mutex<Option<AdapterSink>>>,
}

impl AdapterEventTranslator {
    fn emit(&self, event: AdapterEvent) {
        let sink = lock(&self.sink).clone();
        if let Some(sink) = sink {
            sink(event);
        }
    }

    fn translate_event(&self, event: EngineEvent) {
        match event {
            EngineEvent::TrackStarted { generation_id, queue_id, duration_ms, gapless } => {
                let Ok(generation_id) = i64::try_from(generation_id) else { return };
                let promoted = {
                    let mut state = lock(&self.state);
                    if !state.known_queue_ids.contains(&queue_id) {
                        return;
                    }
                    if gapless {
                        state.observed_gapless = true;
                    }
                    let promoted = state.last_loaded_queue_id.as_deref() != Some(queue_id.as_str());
                    if promoted {
                        state.last_loaded_queue_id = Some(queue_id.clone());
                    }
                    promoted
                };
                self.emit(AdapterEvent::Started {
                    generation_id,
                    duration_ms: (duration_ms > 0).then_some(duration_ms as f64),
                    queue_id: Some(Arc::from(queue_id.as_str())),
                    promoted: Some(promoted),
                });
            }
            EngineEvent::Position { generation_id, position_ms, at_ms, .. } => {
                let Ok(generation_id) = i64::try_from(generation_id) else { return };
                self.emit(AdapterEvent::Position { position_ms: position_ms as f64, at_ms: at_ms as f64, generation_id });
            }
            EngineEvent::State { generation_id, state, .. } => {
                let Ok(generation_id) = i64::try_from(generation_id) else { return };
                {
                    let adapter_state = lock(&self.state);
                    if state == "error" && adapter_state.loading_queue_id.is_some() && adapter_state.last_load_generation == generation_id {
                        return;
                    }
                }
                self.emit(AdapterEvent::State { status: map_engine_state(state), generation_id, terminal: None });
            }
            EngineEvent::TrackEnded { generation_id, queue_id, gapless, continues } => {
                let Ok(generation_id) = i64::try_from(generation_id) else { return };
                {
                    let mut state = lock(&self.state);
                    if !state.known_queue_ids.contains(&queue_id) {
                        return;
                    }
                    if gapless {
                        state.observed_gapless = true;
                    }
                }
                self.emit(AdapterEvent::Ended {
                    generation_id,
                    queue_id: Some(Arc::from(queue_id.as_str())),
                    gapless: Some(gapless),
                    continues: Some(continues),
                });
            }
            EngineEvent::Buffering { generation_id, .. } => {
                let Ok(generation_id) = i64::try_from(generation_id) else { return };
                self.emit(AdapterEvent::State { status: PlaybackStatus::Buffering, generation_id, terminal: None });
            }
            EngineEvent::Output { exclusive, .. } => {
                lock(&self.state).observed_exclusive = Some(exclusive);
                self.emit(AdapterEvent::CapabilitiesChanged);
            }
            EngineEvent::Error { generation_id, queue_id, message, retriable, terminal } => {
                let Ok(generation_id) = i64::try_from(generation_id) else { return };
                {
                    let state = lock(&self.state);
                    if generation_id != state.last_load_generation {
                        return;
                    }
                    if !terminal && queue_id.is_some() && queue_id.as_deref() == state.loading_queue_id.as_deref() {
                        return;
                    }
                }
                self.emit(AdapterEvent::Error { message, retriable, code: None });
                if terminal {
                    self.emit(AdapterEvent::State { status: PlaybackStatus::Error, generation_id, terminal: Some(true) });
                }
            }
            EngineEvent::PrefetchReady { .. } => {}
            EngineEvent::Fft { generation_id, bands, peak, at_ms } => {
                // The adapter contract has a typed FFT event even though the
                // Electron local adapter fans spectrum out beside the adapter.
                // Native subscribers to AudioEngine also receive it directly.
                if let Ok(generation_id) = i64::try_from(generation_id) {
                    self.emit(AdapterEvent::Fft(FftFrame { bands, peak, at_ms: at_ms as f64, generation_id }));
                }
            }
        }
    }
}

fn translate_adapter_event(state: &Arc<Mutex<AdapterState>>, sink: &Arc<Mutex<Option<AdapterSink>>>, event: EngineEvent) {
    AdapterEventTranslator { state: Arc::clone(state), sink: Arc::clone(sink) }.translate_event(event);
}

fn map_engine_state(state: &str) -> PlaybackStatus {
    match state {
        "loading" => PlaybackStatus::Loading,
        "playing" => PlaybackStatus::Playing,
        "paused" => PlaybackStatus::Paused,
        "error" => PlaybackStatus::Error,
        _ => PlaybackStatus::Stopped,
    }
}

fn is_boundary_retry(error: &CadenceError) -> bool {
    error.message.contains("boundary")
        || error.message.contains("rebuild in flight")
        || error.message.contains("mid-spawn")
        || error.message.contains("during prefetch")
        || error.message.contains("during spawn")
        || error.message.contains("mid-rebuild")
}

fn file_source_of(item: &QueueItem) -> Result<PathBuf> {
    match &item.track.source {
        cadence_protocol::TrackSource::File { path, .. } => Ok(PathBuf::from(path)),
        cadence_protocol::TrackSource::Provider { .. } => {
            Err(CadenceError::fatal(format!("local route cannot play source kind \"provider\" for \"{}\"", item.track.title)))
        }
    }
}

#[async_trait]
impl RouteAdapter for LocalRouteAdapter {
    fn route(&self) -> RouteId {
        RouteId::Local
    }

    fn features(&self) -> AdapterFeatures {
        AdapterFeatures {
            prefetch: true,
            fidelity_mode: true,
            replay_gain: true,
            eq: true,
            restore_after_engine_restart: true,
            ..Default::default()
        }
    }

    fn set_event_sink(&self, sink: AdapterSink) {
        *lock(&self.sink) = Some(sink);
    }

    async fn capabilities(&self) -> RouteCapabilities {
        let (observed_gapless, observed_exclusive) = {
            let state = lock(&self.state);
            (state.observed_gapless, state.observed_exclusive)
        };
        RouteCapabilities {
            route: RouteId::Local,
            state: RouteState::Ready,
            state_detail: None,
            playback: PlaybackCapabilities {
                engine: cadence_protocol::PlaybackEngine::NativePcm,
                can_play: true,
                can_pause: true,
                can_seek: true,
                can_next_previous: true,
                gapless: if observed_gapless { Tri::Yes } else { Tri::Unknown },
                exclusive_output: match observed_exclusive {
                    Some(true) => Tri::Yes,
                    Some(false) => Tri::No,
                    None => Tri::Unknown,
                },
            },
            audio: AudioCapabilities {
                pcm_access: Tri::Yes,
                eq: Tri::Yes,
                replay_gain: Tri::Yes,
                quality_ceiling: Some(
                    "Source-native bit depth and rate; fidelity mode bypasses EQ/resample when the device accepts the source format."
                        .into(),
                ),
            },
            visuals: VisualsCapabilities { kind: VisualsKind::PcmFft },
            can_sign_out: false,
            account_id: None,
            signing_in: false,
            ad_playing: false,
            notes: vec![
                "FLAC, WAV, MP3, M4A/ALAC, AAC, OGG and Opus decode inside the Cadence PCM graph.".into(),
                "Prefetched tracks can play continuously on the same output stream. Format changes in fidelity mode may require reopening the stream.".into(),
            ],
        }
    }

    async fn prepare(&self, _item: Option<&QueueItem>) -> Result<()> {
        Ok(())
    }

    async fn play(&self, item: &QueueItem, lease: &PlaybackLease, position_ms: Option<f64>) -> Result<()> {
        let path = file_source_of(item)?;
        let queue_id = item.queue_id.to_string();
        let generation = generation_u64(lease.generation_id)?;
        let fidelity = {
            let mut state = lock(&self.state);
            state.last_load_generation = lease.generation_id;
            state.last_loaded_queue_id = Some(queue_id.clone());
            state.remember_queue_id(&queue_id);
            state.fidelity_mode
        };
        if fidelity {
            self.engine.blocking(move |engine| engine.set_fidelity_mode(true).map(|_| ())).await?;
        }
        {
            lock(&self.state).loading_queue_id = Some(queue_id.clone());
        }
        let replay_gain_db = item.track.replay_gain_db;
        let position_ms = position_ms.map(|v| v.max(0.0).round() as u64).unwrap_or(0);
        let load = {
            let queue_id = queue_id.clone();
            let path = path.clone();
            move |engine: Arc<ServiceEngine>| {
                engine
                    .load(LoadParams {
                        queue_id,
                        generation_id: generation,
                        source: SourceSpec::File { path },
                        start_paused: false,
                        position_ms,
                        replay_gain_db,
                    })
                    .map(|_| ())
            }
        };
        self.engine.ensure_monitor();
        let result = match self.engine.blocking(load).await {
            Ok(()) => Ok(()),
            Err(error) if is_boundary_retry(&error) => {
                tokio::time::sleep(Duration::from_millis(50)).await;
                let queue_id = queue_id.clone();
                self.engine
                    .blocking(move |engine| {
                        engine
                            .load(LoadParams {
                                queue_id,
                                generation_id: generation,
                                source: SourceSpec::File { path },
                                start_paused: false,
                                position_ms,
                                replay_gain_db,
                            })
                            .map(|_| ())
                    })
                    .await
            }
            Err(error) => Err(error),
        };
        {
            let mut state = lock(&self.state);
            if state.loading_queue_id.as_deref() == Some(queue_id.as_str()) {
                state.loading_queue_id = None;
            }
        }
        result
    }

    async fn pause(&self, lease: &PlaybackLease) -> Result<()> {
        self.engine.pause(lease.generation_id).await
    }

    async fn resume(&self, lease: &PlaybackLease) -> Result<()> {
        self.engine.play(lease.generation_id).await
    }

    async fn stop(&self, lease: &PlaybackLease) -> Result<()> {
        let last = lock(&self.state).last_load_generation;
        self.engine.cancel(lease.generation_id.max(last)).await
    }

    async fn seek(&self, lease: &PlaybackLease, position_ms: f64) -> Result<()> {
        let generation = generation_u64(lease.generation_id)?;
        let position_ms = position_ms.max(0.0).round() as u64;
        let deadline = Instant::now() + SEEK_PATIENCE;
        loop {
            let queue_id = Arc::clone(&lease.queue_id);
            let sought = self
                .engine
                .blocking(move |engine| {
                    // The song ended under the seek. What follows starts from its own beginning.
                    if engine.current_queue_id().as_deref() != Some(&*queue_id) {
                        return Ok(());
                    }
                    engine.seek(generation, position_ms).map(|_| ())
                })
                .await;
            match sought {
                Err(error) if is_boundary_retry(&error) && Instant::now() < deadline => tokio::time::sleep(Duration::from_millis(20)).await,
                done => return done,
            }
        }
    }

    async fn set_volume(&self, volume: f64) -> Result<()> {
        // RouteAdapter receives the coordinator's already-tapered output gain.
        self.engine.set_volume_gain(volume).await
    }

    async fn prefetch(&self, item: &QueueItem) -> Result<bool> {
        let cadence_protocol::TrackSource::File { path, .. } = &item.track.source else {
            return Ok(false);
        };
        let queue_id = item.queue_id.to_string();
        lock(&self.state).remember_queue_id(&queue_id);
        let generation = generation_u64(lock(&self.state).last_load_generation)?;
        let replay_gain_db = item.track.replay_gain_db;
        let path = path.clone();
        let first = self
            .engine
            .blocking({
                let queue_id = queue_id.clone();
                let path = path.clone();
                move |engine| engine.prefetch(&queue_id, &path, generation, replay_gain_db).map(|_| ())
            })
            .await;
        match first {
            Err(error) if is_boundary_retry(&error) => {
                tokio::time::sleep(Duration::from_millis(50)).await;
                self.engine.blocking(move |engine| engine.prefetch(&queue_id, &path, generation, replay_gain_db).map(|_| ())).await?;
            }
            Err(error) => return Err(error),
            Ok(()) => {}
        }
        Ok(true)
    }

    async fn clear_prefetch(&self) -> Result<()> {
        let generation = lock(&self.state).last_load_generation;
        if let Ok(generation) = generation_u64(generation) {
            let _ = self.engine.blocking(move |engine| engine.clear_prefetch(generation).map(|_| ())).await;
        }
        Ok(())
    }

    async fn release_idle(&self) -> Result<()> {
        let generation = lock(&self.state).last_load_generation;
        if generation != 0 {
            let _ = self.engine.stop(generation).await;
        }
        Ok(())
    }

    async fn set_fidelity_mode(&self, enabled: bool) -> Result<()> {
        lock(&self.state).fidelity_mode = enabled;
        self.engine.blocking(move |engine| engine.set_fidelity_mode(enabled).map(|_| ())).await
    }

    async fn set_replay_gain(&self, enabled: bool) -> Result<()> {
        lock(&self.state).replay_gain = enabled;
        self.engine.blocking(move |engine| engine.set_replay_gain(enabled).map(|_| ())).await
    }

    async fn set_eq(&self, bands: &[EqBand]) -> Result<()> {
        self.engine.set_eq(bands.to_vec()).await
    }

    async fn restore_after_engine_restart(&self, item: &QueueItem, position_ms: f64) -> Result<()> {
        let path = file_source_of(item)?;
        let queue_id = item.queue_id.to_string();
        let (generation, fidelity, replay_gain) = {
            let mut state = lock(&self.state);
            state.remember_queue_id(&queue_id);
            (generation_u64(state.last_load_generation)?, state.fidelity_mode, state.replay_gain)
        };
        self.engine.blocking(move |engine| engine.set_fidelity_mode(fidelity).map(|_| ())).await?;
        self.engine.blocking(move |engine| engine.set_replay_gain(replay_gain).map(|_| ())).await?;
        let position_ms = position_ms.max(0.0).round() as u64;
        let replay_gain_db = item.track.replay_gain_db;
        self.engine.ensure_monitor();
        self.engine
            .blocking(move |engine| {
                engine
                    .load(LoadParams {
                        queue_id,
                        generation_id: generation,
                        source: SourceSpec::File { path },
                        start_paused: true,
                        position_ms,
                        replay_gain_db,
                    })
                    .map(|_| ())
            })
            .await
    }

    async fn dispose(&self) -> Result<()> {
        // The engine is shared with pushed-PCM routes; backend shutdown owns
        // its lifetime. Disposing only the local route must not silence them.
        Ok(())
    }
}
