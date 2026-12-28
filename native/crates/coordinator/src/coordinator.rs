use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use cadence_protocol::{
    ActiveOutput, AdapterEvent, CadenceError, CoordinatorEvent, PlaybackCommand, PlaybackLease, PlaybackSnapshot, PlaybackStatus,
    QueueItem, QueueOwner, QueueState, Result, RouteAdapter, RouteCapabilities, RouteId, now_ms, volume_level_to_gain,
};
use parking_lot::Mutex;
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::persisted_state::{
    PLAYBACK_SECTION, PersistedPlayback, parse_persisted_playback, parse_provider_queue_items, persisted_to_value,
};
use crate::queue_ops as qops;
use crate::registry::{AdapterRegistry, error_capabilities};
use cadence_settings::SettingsStore;

const POSITION_PERSIST_INTERVAL: Duration = Duration::from_secs(15);
const PROMOTION_WINDOW: Duration = Duration::from_millis(600);
const PREPARE_TIMEOUT: Duration = Duration::from_secs(15);
const STOP_TIMEOUT: Duration = Duration::from_secs(8);
const ADAPTER_CALL_TIMEOUT: Duration = Duration::from_secs(10);
const PLAY_TIMEOUT: Duration = Duration::from_secs(20);
const CAPABILITIES_TIMEOUT: Duration = Duration::from_secs(10);
const PERSIST_DEBOUNCE: Duration = Duration::from_secs(1);
const CHAIN_CAPACITY: usize = 1024;

/// Constructor dependencies for the coordinator.
pub struct CoordinatorDeps {
    pub registry: Arc<AdapterRegistry>,
    pub store: Arc<SettingsStore>,
    pub runtime: tokio::runtime::Handle,
}

#[derive(Clone, Copy, Debug, Default)]
struct StartOpts {
    position_ms: Option<f64>,
    route_override: Option<RouteId>,
}

#[derive(Clone, Debug)]
struct ExpectedLease {
    generation_id: i64,
    queue_id: Arc<str>,
}

/// What a command does when it arrives while another one is waiting for an adapter.
enum Meanwhile {
    /// It picks what plays from here on, so the one that is waiting gives way.
    Overtakes,
    /// It edits the queue or the volume. That needs nothing from the song that is loading, so it
    /// happens at once.
    Applies,
    /// It is about the song that is loading, so it waits for it.
    Waits,
}

/// Commands that have not run yet. The worker takes them one by one; while one waits for an adapter,
/// [`Inner::overtaken`] looks at those behind it.
struct Line {
    rx: mpsc::Receiver<ChainMessage>,
    /// Looked at and still to run, oldest first.
    held: VecDeque<ChainMessage>,
}

enum ChainMessage {
    Command {
        command: PlaybackCommand,
        done: oneshot::Sender<Result<()>>,
        #[cfg(feature = "tla-trace")]
        trace_cmd_id: i64,
    },
    Start {
        index: usize,
        opts: StartOpts,
        expected: Option<ExpectedLease>,
    },
    Restart {
        route: RouteId,
    },
}

impl ChainMessage {
    fn is_seek(&self) -> bool {
        matches!(self, Self::Command { command: PlaybackCommand::Seek { .. }, .. })
    }
}

struct PromotionWait {
    id: u64,
    abort: tokio::task::AbortHandle,
    #[cfg(feature = "tla-trace")]
    ended_gen: i64,
    #[cfg(feature = "tla-trace")]
    ended_qid: Arc<str>,
}

type Listener = Arc<dyn Fn(CoordinatorEvent) + Send + Sync>;

struct State {
    queue: Arc<QueueState>,
    lease: Option<PlaybackLease>,
    generation: i64,
    queue_id_seq: u64,
    active_adapter: Option<Arc<dyn RouteAdapter>>,
    active_route: Option<RouteId>,
    status: PlaybackStatus,
    position_ms: f64,
    position_at_ms: f64,
    duration_ms: f64,
    volume: f64,
    muted: bool,
    fidelity_mode: bool,
    replay_gain: bool,
    volume_by_route: BTreeMap<RouteId, f64>,
    output: Option<ActiveOutput>,
    last_error: Option<cadence_protocol::PlaybackError>,
    pending_prefetch: Option<Arc<str>>,
    #[cfg(feature = "tla-trace")]
    pending_prefetch_meta: Option<(i64, RouteId)>,
    lease_start_position_ms: f64,
    promotion_wait: Option<PromotionWait>,
    promotion_wait_seq: u64,
    handled_ended: HashSet<String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            queue: Arc::new(QueueState::default()),
            lease: None,
            generation: 0,
            queue_id_seq: 0,
            active_adapter: None,
            active_route: None,
            status: PlaybackStatus::Stopped,
            position_ms: 0.0,
            position_at_ms: 0.0,
            duration_ms: 0.0,
            volume: 1.0,
            muted: false,
            fidelity_mode: false,
            replay_gain: false,
            volume_by_route: BTreeMap::new(),
            output: None,
            last_error: None,
            pending_prefetch: None,
            #[cfg(feature = "tla-trace")]
            pending_prefetch_meta: None,
            lease_start_position_ms: 0.0,
            promotion_wait: None,
            promotion_wait_seq: 0,
            handled_ended: HashSet::new(),
        }
    }
}

impl State {
    /// Take the status an engine reports. A position counts on from `position_at_ms` only while
    /// playing, so playback that begins now counts from now, not from before a pause.
    fn report_status(&mut self, status: PlaybackStatus) {
        if status == PlaybackStatus::Playing && self.status != PlaybackStatus::Playing {
            self.position_at_ms = now_ms();
        }
        self.status = status;
    }
}

struct Persistence {
    revision: u64,
    active: bool,
    last_write_at: Option<Instant>,
    highest_written_revision: u64,
}

struct Inner {
    registry: Arc<AdapterRegistry>,
    store: Arc<SettingsStore>,
    runtime: tokio::runtime::Handle,
    state: Mutex<State>,
    listeners: Mutex<Vec<Listener>>,
    capabilities: Mutex<HashMap<RouteId, RouteCapabilities>>,
    persistence: Mutex<Persistence>,
    /// The wanted volume's revision, and whether a task is already sending it.
    volume_sync: Mutex<(u64, bool)>,
    write_lock: Mutex<()>,
    rng: Mutex<u64>,
    chain_tx: mpsc::Sender<ChainMessage>,
    line: tokio::sync::Mutex<Line>,
    shutdown: AtomicBool,
    shutdown_notify: Notify,
    #[cfg(feature = "tla-trace")]
    tracer: Mutex<Option<Arc<crate::trace::TraceRecorder>>>,
}

impl Inner {
    #[cfg(feature = "tla-trace")]
    fn trace(&self, f: impl FnOnce(&crate::trace::TraceRecorder)) {
        let tracer = self.tracer.lock().clone();
        if let Some(tracer) = tracer {
            f(&tracer);
        }
    }

    #[cfg(feature = "tla-trace")]
    fn state_view(&self) -> crate::trace::StateView {
        let state = self.state.lock();
        let handled_ended = state
            .handled_ended
            .iter()
            .filter_map(|entry| {
                let (g, q) = entry.split_once(':')?;
                Some((g.parse::<i64>().ok()?, Arc::from(q)))
            })
            .collect();
        crate::trace::StateView {
            generation: state.generation,
            lease: state.lease.clone(),
            status: state.status,
            queue: state.queue.clone(),
            active_route: state.active_route,
            has_active_adapter: state.active_adapter.is_some(),
            pending_prefetch: state.pending_prefetch.clone(),
            pending_prefetch_meta: state.pending_prefetch_meta,
            armed_gen: state.promotion_wait.as_ref().map_or(0, |w| w.ended_gen),
            armed_qid: state.promotion_wait.as_ref().map(|w| w.ended_qid.clone()),
            handled_ended,
            position_ms: state.position_ms,
        }
    }

    fn emit(&self, event: CoordinatorEvent) {
        let listeners = self.listeners.lock().clone();
        for listener in listeners {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| listener(event.clone())));
        }
    }

    fn snapshot(&self) -> PlaybackSnapshot {
        let state = self.state.lock();
        PlaybackSnapshot {
            status: state.status,
            lease: state.lease.clone(),
            current: state.queue.current().cloned(),
            position_ms: state.position_ms,
            position_at_ms: state.position_at_ms,
            duration_ms: state.duration_ms,
            volume: state.volume,
            muted: state.muted,
            fidelity_mode: Some(state.fidelity_mode),
            replay_gain: Some(state.replay_gain),
            output: state.output.clone(),
            last_error: state.last_error.clone(),
        }
    }

    async fn next_in_line(&self) -> Option<ChainMessage> {
        let mut line = self.line.lock().await;
        match line.held.pop_front() {
            Some(message) => Some(message),
            None => line.rx.recv().await,
        }
    }

    /// Looks after the line while a command waits for an adapter, so a song that is slow to load
    /// holds up nothing that does not depend on it. Resolves once a command arrives that the waiting
    /// one must give way to. `loading` is the song being started, if one is; `seeking` says that a
    /// seek waits, which a newer one makes pointless.
    async fn overtaken(self: &Arc<Self>, loading: Option<&PlaybackLease>, seeking: bool) {
        let mut line = self.line.lock().await;
        let mut at = 0;
        loop {
            if at == line.held.len() {
                if at >= CHAIN_CAPACITY {
                    return std::future::pending().await;
                }
                let Some(message) = line.rx.recv().await else { return std::future::pending().await };
                line.held.push_back(message);
            }
            match self.meanwhile(&line.held[at], loading) {
                Meanwhile::Overtakes => return,
                Meanwhile::Waits if seeking && line.held[at].is_seek() => return,
                Meanwhile::Waits => at += 1,
                Meanwhile::Applies => {
                    let message = line.held.remove(at);
                    if let Some(ChainMessage::Command {
                        command,
                        done,
                        #[cfg(feature = "tla-trace")]
                        trace_cmd_id,
                    }) = message
                    {
                        let sound = matches!(command, PlaybackCommand::SetVolume { .. } | PlaybackCommand::SetMuted { .. });
                        apply_edit(self, command, loading);
                        #[cfg(feature = "tla-trace")]
                        self.trace(|t| t.on_chain_run_link(Some(trace_cmd_id), false, false, false));
                        let _ = done.send(Ok(()));
                        if sound {
                            // The song before may still be heard. Serialized off `overtaken` so
                            // `select!` finishing does not cancel `set_volume` or block later commands.
                            self.sync_volume_soon();
                        } else if loading.is_none() {
                            refresh_prefetch(self);
                        }
                    }
                }
            }
        }
    }

    fn meanwhile(&self, message: &ChainMessage, loading: Option<&PlaybackLease>) -> Meanwhile {
        let ChainMessage::Command { command, .. } = message else { return Meanwhile::Waits };
        match command {
            PlaybackCommand::SetQueue { .. } | PlaybackCommand::Next | PlaybackCommand::Stop => Meanwhile::Overtakes,
            PlaybackCommand::Play { queue_id: Some(id) } => {
                if self.state.lock().queue.items.iter().any(|item| item.queue_id == *id) {
                    Meanwhile::Overtakes
                } else {
                    Meanwhile::Applies
                }
            }
            // With nothing before the song that is loading, it does nothing.
            PlaybackCommand::Previous => {
                if loading.is_none() || qops::previous_index_manual(&self.state.lock().queue).is_some() {
                    Meanwhile::Overtakes
                } else {
                    Meanwhile::Applies
                }
            }
            PlaybackCommand::Remove { queue_ids } => {
                let state = self.state.lock();
                let wanted = loading.map(|lease| &lease.queue_id).or_else(|| state.queue.current().map(|item| &item.queue_id));
                if wanted.is_some_and(|id| queue_ids.contains(id)) { Meanwhile::Overtakes } else { Meanwhile::Applies }
            }
            PlaybackCommand::InsertNext { .. }
            | PlaybackCommand::Append { .. }
            | PlaybackCommand::Move { .. }
            | PlaybackCommand::SetRepeat { .. }
            | PlaybackCommand::SetShuffle { .. }
            | PlaybackCommand::SetVolume { .. }
            | PlaybackCommand::SetMuted { .. } => Meanwhile::Applies,
            PlaybackCommand::Play { queue_id: None }
            | PlaybackCommand::Pause
            | PlaybackCommand::Resume
            | PlaybackCommand::Seek { .. }
            | PlaybackCommand::SwitchRoute { .. }
            | PlaybackCommand::SetFidelityMode { .. }
            | PlaybackCommand::SetReplayGain { .. } => Meanwhile::Waits,
        }
    }

    fn emit_snapshot(&self) {
        let snapshot = self.snapshot();
        self.emit(CoordinatorEvent::Snapshot { snapshot });
    }

    fn emit_queue(&self) {
        let queue = self.state.lock().queue.clone();
        self.emit(CoordinatorEvent::Queue { queue });
    }

    fn emit_error(&self, route: RouteId, queue_id: Option<Arc<str>>, message: String, retriable: bool, code: Option<String>) {
        self.emit(CoordinatorEvent::Error { route, queue_id, message, retriable, code });
    }

    fn replace_queue(&self, queue: QueueState) {
        self.state.lock().queue = Arc::new(queue);
    }

    fn update_queue(&self, update: impl FnOnce(&QueueState) -> QueueState) {
        let mut state = self.state.lock();
        let next = update(&state.queue);
        state.queue = Arc::new(next);
    }

    fn stamp_queue_ids(&self, items: Vec<QueueItem>) -> Vec<QueueItem> {
        let mut state = self.state.lock();
        items
            .into_iter()
            .map(|mut item| {
                state.queue_id_seq += 1;
                item.queue_id = Arc::from(format!("q{}", state.queue_id_seq));
                item
            })
            .collect()
    }

    fn stamp_one(&self, item: QueueItem) -> QueueItem {
        let mut state = self.state.lock();
        state.queue_id_seq += 1;
        QueueItem { queue_id: Arc::from(format!("q{}", state.queue_id_seq)), ..item }
    }

    fn next_random(&self) -> f64 {
        let mut seed = self.rng.lock();
        let mut x = *seed;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *seed = x;
        // 53 random bits in [0,1), the same shape as Math.random.
        ((x >> 11) as f64) / ((1u64 << 53) as f64)
    }

    fn clear_promotion_wait(&self) {
        let wait = self.state.lock().promotion_wait.take();
        if let Some(wait) = wait {
            wait.abort.abort();
        }
    }

    fn persisted_playback(&self) -> PersistedPlayback {
        let state = self.state.lock();
        PersistedPlayback {
            version: 1,
            queue: state.queue.clone(),
            position_ms: state.position_ms,
            volume: state.volume,
            muted: state.muted,
            fidelity_mode: state.fidelity_mode,
            replay_gain: state.replay_gain,
            volume_by_route: state.volume_by_route.clone(),
        }
    }

    fn sync_volume_soon(self: &Arc<Self>) {
        if self.shutdown.load(Ordering::SeqCst) {
            return;
        }
        let spawn = {
            let mut sync = self.volume_sync.lock();
            sync.0 += 1;
            if sync.1 {
                false
            } else {
                sync.1 = true;
                true
            }
        };
        if spawn {
            let weak = Arc::downgrade(self);
            self.runtime.spawn(async move {
                let Some(inner) = weak.upgrade() else { return };
                loop {
                    let rev = inner.volume_sync.lock().0;
                    apply_effective_volume(&inner).await;
                    let mut sync = inner.volume_sync.lock();
                    if sync.0 == rev || inner.shutdown.load(Ordering::SeqCst) {
                        sync.1 = false;
                        return;
                    }
                }
            });
        }
    }

    fn persist_soon(self: &Arc<Self>) {
        if self.shutdown.load(Ordering::SeqCst) {
            return;
        }
        let spawn = {
            let mut persistence = self.persistence.lock();
            persistence.revision += 1;
            if persistence.active {
                false
            } else {
                persistence.active = true;
                true
            }
        };
        if spawn {
            let weak = Arc::downgrade(self);
            self.runtime.spawn(async move {
                let Some(inner) = weak.upgrade() else { return };
                inner.persistence_loop().await;
            });
        }
    }

    async fn persistence_loop(self: &Arc<Self>) {
        loop {
            tokio::time::sleep(PERSIST_DEBOUNCE).await;
            if self.shutdown.load(Ordering::SeqCst) {
                self.persistence.lock().active = false;
                return;
            }
            let (revision, persisted) = {
                let revision = self.persistence.lock().revision;
                (revision, self.persisted_playback())
            };
            self.persistence.lock().last_write_at = Some(Instant::now());
            let writer = self.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let value = persisted_to_value(&persisted)?;
                let _write_guard = writer.write_lock.lock();
                if revision < writer.persistence.lock().highest_written_revision {
                    return Ok(());
                }
                let result = writer.store.save_section(PLAYBACK_SECTION, value);
                if result.is_ok() {
                    let mut persistence = writer.persistence.lock();
                    persistence.highest_written_revision = persistence.highest_written_revision.max(revision);
                }
                result
            })
            .await;
            let again = {
                let mut persistence = self.persistence.lock();
                if persistence.revision > revision {
                    true
                } else {
                    persistence.active = false;
                    false
                }
            };
            if !again {
                return;
            }
        }
    }

    fn flush_persisted(&self) {
        let revision = {
            let mut persistence = self.persistence.lock();
            persistence.revision += 1;
            persistence.last_write_at = Some(Instant::now());
            persistence.revision
        };
        let persisted = self.persisted_playback();
        if let Ok(value) = persisted_to_value(&persisted) {
            let _write_guard = self.write_lock.lock();
            if self.store.save_section(PLAYBACK_SECTION, value).is_ok() {
                let mut persistence = self.persistence.lock();
                persistence.highest_written_revision = persistence.highest_written_revision.max(revision);
            }
        }
    }

    fn enqueue_start(&self, index: usize, opts: StartOpts, expected: Option<ExpectedLease>) {
        if self.shutdown.load(Ordering::SeqCst) {
            return;
        }
        #[cfg(feature = "tla-trace")]
        {
            if let Some(exp) = &expected {
                self.trace(|t| t.on_enqueue_advance_link(exp.generation_id, &exp.queue_id));
            }
            self.trace(|t| t.on_chain_enqueue_internal());
        }
        let _ = self.chain_tx.try_send(ChainMessage::Start { index, opts, expected });
    }

    fn owner_for(route: RouteId) -> QueueOwner {
        match route {
            RouteId::Local | RouteId::SpotifyLibrespot => QueueOwner::Coordinator,
            _ => QueueOwner::Provider,
        }
    }

    fn set_queue_owner(&self, owner: QueueOwner) {
        let changed = {
            let mut state = self.state.lock();
            if state.queue.owner == owner {
                false
            } else {
                let queue = QueueState { owner, ..(*state.queue).clone() };
                state.queue = Arc::new(queue);
                true
            }
        };
        if changed {
            self.emit_queue();
        }
    }

    fn output_gain(&self) -> f64 {
        let state = self.state.lock();
        if state.muted { 0.0 } else { volume_level_to_gain(state.volume) }
    }

    fn apply_playing_default(&self, lease: &PlaybackLease) {
        let mut state = self.state.lock();
        if state.lease.as_ref().is_none_or(|live| live.generation_id != lease.generation_id) {
            return;
        }
        if lease.route == RouteId::YoutubeMusic && state.status == PlaybackStatus::Buffering {
            return;
        }
        state.report_status(PlaybackStatus::Playing);
    }
}

#[derive(Debug)]
enum CallFailure {
    Adapter(CadenceError),
    /// It did not answer in time. Names what it was asked to do.
    TooSlow {
        to: &'static str,
    },
}

impl CallFailure {
    /// For the listener, who sees it in a notice. `what` introduces an adapter's own words.
    fn message(&self, what: &str) -> String {
        match self {
            Self::Adapter(error) => format!("{what}: {}", error.message),
            Self::TooSlow { to } => format!("It took too long to {to}."),
        }
    }
}

async fn with_timeout<T>(
    future: impl std::future::Future<Output = Result<T>>,
    timeout: Duration,
    to: &'static str,
) -> std::result::Result<T, CallFailure> {
    match tokio::time::timeout(timeout, future).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(CallFailure::Adapter(error)),
        Err(_) => Err(CallFailure::TooSlow { to }),
    }
}

struct Failure {
    message: String,
    retriable: bool,
    code: Option<String>,
}

fn failure(cause: CallFailure) -> Failure {
    match cause {
        CallFailure::Adapter(error) => Failure { message: error.message, retriable: error.retriable, code: error.code },
        CallFailure::TooSlow { .. } => Failure { message: cause.message(""), retriable: true, code: None },
    }
}

/// The coordinator owns queue intent, playback leases, route handoff and per-route volume memory.
pub struct Coordinator {
    inner: Arc<Inner>,
}

impl Coordinator {
    /// Restore saved state without touching adapters, then start the command worker.
    pub fn new(deps: CoordinatorDeps) -> Arc<Self> {
        Self::new_inner(
            deps,
            #[cfg(feature = "tla-trace")]
            None,
        )
    }

    /// Variant accepting a TLA+ [`TraceRecorder`] before startup restore runs.
    #[cfg(feature = "tla-trace")]
    pub fn new_traced(deps: CoordinatorDeps, tracer: Arc<crate::trace::TraceRecorder>) -> Arc<Self> {
        Self::new_inner(deps, Some(tracer))
    }

    fn new_inner(deps: CoordinatorDeps, #[cfg(feature = "tla-trace")] tracer: Option<Arc<crate::trace::TraceRecorder>>) -> Arc<Self> {
        let (chain_tx, chain_rx) = mpsc::channel(CHAIN_CAPACITY);
        let seed = (now_ms() as u64) ^ ((std::process::id() as u64) << 32) | 1;
        let inner = Arc::new(Inner {
            registry: deps.registry.clone(),
            store: deps.store,
            runtime: deps.runtime,
            state: Mutex::new(State::default()),
            listeners: Mutex::new(Vec::new()),
            capabilities: Mutex::new(HashMap::new()),
            persistence: Mutex::new(Persistence { revision: 0, active: false, last_write_at: None, highest_written_revision: 0 }),
            volume_sync: Mutex::new((0, false)),
            write_lock: Mutex::new(()),
            rng: Mutex::new(seed),
            chain_tx,
            line: tokio::sync::Mutex::new(Line { rx: chain_rx, held: VecDeque::new() }),
            shutdown: AtomicBool::new(false),
            shutdown_notify: Notify::new(),
            #[cfg(feature = "tla-trace")]
            tracer: Mutex::new(tracer),
        });
        restore_from_settings(&inner);
        #[cfg(feature = "tla-trace")]
        inner.trace(|t| t.on_restore_finished(&inner.state_view()));
        seed_capabilities(&inner);

        let weak = Arc::downgrade(&inner);
        inner.registry.subscribe_events(Arc::new(move |route, event| {
            if let Some(inner) = weak.upgrade() {
                on_adapter_event(&inner, route, event);
            }
        }));

        let worker_inner = inner.clone();
        inner.runtime.spawn(chain_worker(worker_inner));
        spawn_initial_capabilities(&inner);
        Arc::new(Self { inner })
    }

    /// Handle one UI command. The command takes its place in line before this returns, so commands
    /// run in the order of the calls. A song that is slow to load does not hold them up: picking
    /// another one gives up that start, and edits to the queue or the volume happen meanwhile. Engine
    /// failures are reported through events and do not reject here.
    pub fn handle_command(&self, command: PlaybackCommand) -> impl Future<Output = Result<()>> + Send + 'static {
        let (done, wait) = oneshot::channel();
        #[cfg(feature = "tla-trace")]
        let trace_cmd_id = {
            if let PlaybackCommand::Play { queue_id: Some(qid) } = &command {
                self.inner.trace(|t| t.on_handoff_user_start(qid, &self.inner.state_view()));
            }
            let mut cid = 0;
            self.inner.trace(|t| cid = t.on_chain_enqueue_user());
            cid
        };
        let queued = self.inner.chain_tx.try_send(ChainMessage::Command {
            command,
            done,
            #[cfg(feature = "tla-trace")]
            trace_cmd_id,
        });
        async move {
            queued.map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => CadenceError::new("Too many playback commands are waiting"),
                mpsc::error::TrySendError::Closed(_) => CadenceError::fatal("coordinator is shut down"),
            })?;
            wait.await.map_err(|_| CadenceError::fatal("coordinator command worker stopped"))?
        }
    }

    pub fn snapshot(&self) -> PlaybackSnapshot {
        self.inner.snapshot()
    }

    pub fn queue(&self) -> Arc<QueueState> {
        self.inner.state.lock().queue.clone()
    }

    /// Last known capability fan-in. Never blocks on an adapter.
    pub fn capabilities(&self) -> Vec<RouteCapabilities> {
        let order: Vec<RouteId> = self.inner.registry.all().iter().map(|adapter| adapter.route()).collect();
        let capabilities = self.inner.capabilities.lock();
        order
            .into_iter()
            .map(|route| {
                capabilities.get(&route).cloned().unwrap_or_else(|| RouteCapabilities::unavailable(route, "capabilities not yet reported"))
            })
            .collect()
    }

    pub fn subscribe(&self, f: Listener) {
        self.inner.listeners.lock().push(f);
    }

    pub fn active_route(&self) -> Option<RouteId> {
        self.inner.state.lock().active_route
    }

    /// The shared audio engine restarted underneath `route`. Restore paused intent through the chain.
    pub async fn notify_engine_restarted(&self, route: RouteId) {
        if !matches!(route, RouteId::Local | RouteId::SpotifyLibrespot) || self.inner.shutdown.load(Ordering::SeqCst) {
            return;
        }
        #[cfg(feature = "tla-trace")]
        self.inner.trace(|t| t.on_chain_enqueue_internal());
        let _ = self.inner.chain_tx.send(ChainMessage::Restart { route }).await;
    }

    /// The shared audio engine is unavailable; never report phantom playback over it.
    pub fn notify_engine_unavailable(&self, route: RouteId) {
        if !matches!(route, RouteId::Local | RouteId::SpotifyLibrespot) {
            return;
        }
        let queue_id = {
            let mut state = self.inner.state.lock();
            if state.active_route != Some(route) {
                return;
            }
            let queue_id = state.lease.as_ref().map(|lease| lease.queue_id.clone());
            state.last_error = Some(cadence_protocol::PlaybackError {
                route,
                queue_id: queue_id.clone().unwrap_or_else(|| Arc::from("")),
                message: "audio engine unavailable (service down)".into(),
                retriable: true,
                code: None,
            });
            state.status = PlaybackStatus::Error;
            queue_id
        };
        #[cfg(feature = "tla-trace")]
        self.inner.trace(|t| t.on_restore_engine_dies(&self.inner.state_view()));
        self.inner.emit_error(route, queue_id, "audio engine unavailable (service down)".into(), true, None);
        self.inner.emit_snapshot();
    }

    /// The shared audio engine opened an output stream. Ignored while nothing holds the lease.
    pub fn notify_output(&self, output: ActiveOutput) {
        {
            let mut state = self.inner.state.lock();
            if state.lease.is_none() || self.inner.shutdown.load(Ordering::SeqCst) {
                return;
            }
            state.output = Some(output.clone());
        }
        self.inner.emit(CoordinatorEvent::Output { output });
        self.inner.emit_snapshot();
    }

    /// Persist immediately (application quit). Regular debounced writes use blocking workers;
    /// this quit path mirrors the Electron app's synchronous final flush.
    pub fn flush(&self) {
        self.inner.shutdown.store(true, Ordering::SeqCst);
        self.inner.clear_promotion_wait();
        self.inner.flush_persisted();
        self.inner.shutdown_notify.notify_waiters();
    }
}

impl Drop for Coordinator {
    fn drop(&mut self) {
        self.inner.shutdown.store(true, Ordering::SeqCst);
        self.inner.shutdown_notify.notify_waiters();
    }
}

fn restore_from_settings(inner: &Arc<Inner>) {
    let Some(value) = inner.store.load_section(PLAYBACK_SECTION) else { return };
    let Some(parsed) = parse_persisted_playback(&value) else { return };
    let mut state = inner.state.lock();
    let mut queue = (*parsed.queue).clone();
    queue.owner = QueueOwner::Coordinator;
    state.queue = Arc::new(queue);
    state.position_ms = parsed.position_ms;
    state.position_at_ms = now_ms();
    state.volume = parsed.volume;
    state.muted = parsed.muted;
    state.fidelity_mode = parsed.fidelity_mode;
    state.replay_gain = parsed.replay_gain;
    state.volume_by_route = parsed.volume_by_route;
    state.status = if state.queue.current().is_none() { PlaybackStatus::Stopped } else { PlaybackStatus::Paused };
    state.duration_ms = state.queue.current().map_or(0.0, |item| item.track.duration_ms);
    let mut highest = 0u64;
    for item in &state.queue.items {
        let digits = item.queue_id.strip_prefix('q').unwrap_or(&item.queue_id);
        let digits: String = digits.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(seq) = digits.parse::<u64>() {
            highest = highest.max(seq);
        }
    }
    state.queue_id_seq = highest;
}

fn seed_capabilities(inner: &Arc<Inner>) {
    let routes = inner.registry.all().into_iter().map(|adapter| adapter.route()).collect::<Vec<_>>();
    let mut capabilities = inner.capabilities.lock();
    for route in routes {
        capabilities.insert(route, RouteCapabilities::unavailable(route, "capabilities not yet reported"));
    }
}

fn spawn_initial_capabilities(inner: &Arc<Inner>) {
    for adapter in inner.registry.all() {
        spawn_capability_refresh(inner, adapter, true);
    }
}

fn spawn_capability_refresh(inner: &Arc<Inner>, adapter: Arc<dyn RouteAdapter>, emit: bool) {
    let weak = Arc::downgrade(inner);
    inner.runtime.spawn(async move {
        let route = adapter.route();
        let result = match tokio::time::timeout(CAPABILITIES_TIMEOUT, adapter.capabilities()).await {
            Ok(capabilities) => capabilities,
            Err(_) => error_capabilities(route, "capabilities() timed out"),
        };
        let Some(inner) = weak.upgrade() else { return };
        inner.capabilities.lock().insert(route, result.clone());
        if emit {
            inner.emit(CoordinatorEvent::Capabilities { route, capabilities: result });
        }
    });
}

#[cfg(feature = "tla-trace")]
struct ChainRunGuard {
    inner: Arc<Inner>,
    cmd_id: i64,
    armed: bool,
}

#[cfg(feature = "tla-trace")]
impl Drop for ChainRunGuard {
    fn drop(&mut self) {
        if self.armed {
            let inner = self.inner.clone();
            let cid = self.cmd_id;
            inner.trace(|t| {
                t.on_chain_run_link(if cid > 0 { Some(cid) } else { None }, false, true, false);
            });
        }
    }
}

async fn chain_worker(inner: Arc<Inner>) {
    loop {
        let message = tokio::select! {
            message = inner.next_in_line() => message,
            _ = inner.shutdown_notify.notified() => None,
        };
        if inner.shutdown.load(Ordering::SeqCst) {
            return;
        }
        let Some(message) = message else { return };
        match message {
            ChainMessage::Command {
                command,
                done,
                #[cfg(feature = "tla-trace")]
                trace_cmd_id,
            } => {
                #[cfg(feature = "tla-trace")]
                let mut guard = ChainRunGuard { inner: inner.clone(), cmd_id: trace_cmd_id, armed: true };
                let result = dispatch(&inner, command).await;
                #[cfg(feature = "tla-trace")]
                {
                    guard.armed = false;
                    inner.trace(|t| t.on_chain_run_link(Some(trace_cmd_id), false, false, false));
                }
                let _ = done.send(result);
            }
            ChainMessage::Start { index, opts, expected } => {
                #[cfg(feature = "tla-trace")]
                let mut guard = ChainRunGuard { inner: inner.clone(), cmd_id: 0, armed: true };
                run_queued_start(&inner, index, opts, expected).await;
                #[cfg(feature = "tla-trace")]
                {
                    guard.armed = false;
                    inner.trace(|t| t.on_chain_run_link(Some(0), false, false, false));
                }
            }
            ChainMessage::Restart { route } => {
                #[cfg(feature = "tla-trace")]
                let mut guard = ChainRunGuard { inner: inner.clone(), cmd_id: 0, armed: true };
                restore_after_restart(&inner, route).await;
                #[cfg(feature = "tla-trace")]
                {
                    guard.armed = false;
                    inner.trace(|t| t.on_chain_run_link(Some(0), false, false, false));
                }
            }
        }
    }
}

async fn run_queued_start(inner: &Arc<Inner>, index: usize, opts: StartOpts, expected: Option<ExpectedLease>) {
    let decision = {
        let state = inner.state.lock();
        match expected.as_ref() {
            None => {
                if index < state.queue.items.len() {
                    Some(Some(index))
                } else {
                    None
                }
            }
            Some(expected) => {
                if state
                    .lease
                    .as_ref()
                    .is_none_or(|lease| lease.generation_id != expected.generation_id || lease.queue_id != expected.queue_id)
                {
                    drop(state);
                    #[cfg(feature = "tla-trace")]
                    inner.trace(|t| t.on_handoff_begin_start(true, None, &inner.state_view()));
                    return;
                }
                state
                    .queue
                    .items
                    .iter()
                    .position(|item| item.queue_id == expected.queue_id)
                    .map(|ended_idx| qops::next_index_after_end_from(&state.queue, ended_idx))
            }
        }
    };
    let Some(next) = decision else {
        // The ended item itself is gone: nothing can legitimately advance.
        #[cfg(feature = "tla-trace")]
        inner.trace(|t| t.on_handoff_begin_start(true, None, &inner.state_view()));
        return;
    };
    let Some(index) = next else {
        // No successor exists now: stop the session and silence the ended engine.
        let (adapter, lease) = {
            let mut state = inner.state.lock();
            let adapter = state.active_adapter.clone();
            let lease = state.lease.clone();
            state.status = PlaybackStatus::Stopped;
            state.lease = None;
            state.active_adapter = None;
            state.position_ms = 0.0;
            (adapter, lease)
        };
        inner.emit_snapshot();
        inner.persist_soon();
        if let (Some(adapter), Some(lease)) = (adapter, lease) {
            let _ = with_timeout(adapter.stop(&lease), STOP_TIMEOUT, "stop").await;
        }
        #[cfg(feature = "tla-trace")]
        inner.trace(|t| t.on_handoff_begin_start(true, None, &inner.state_view()));
        return;
    };
    start_item_with_origin(inner, index, opts, true, expected).await;
}

async fn dispatch(inner: &Arc<Inner>, command: PlaybackCommand) -> Result<()> {
    match command {
        PlaybackCommand::SetQueue { items, start_index, autoplay } => {
            let items = inner.stamp_queue_ids(items);
            inner.replace_queue(qops::replace_queue(items, start_index.unwrap_or(0)));
            inner.emit_queue();
            inner.persist_soon();
            let current_index = inner.state.lock().queue.current_index;
            let autoplay = autoplay.unwrap_or(start_index.is_some());
            #[cfg(feature = "tla-trace")]
            if !(autoplay && current_index >= 0) {
                inner.trace(|t| t.on_set_queue(&inner.state_view()));
            } else {
                inner.trace(|t| t.on_set_queue(&inner.state_view()));
            }
            if autoplay && current_index >= 0 {
                start_item(inner, current_index as usize, StartOpts::default()).await;
            } else {
                teardown_active(inner).await;
                {
                    let mut state = inner.state.lock();
                    state.status = PlaybackStatus::Stopped;
                    state.lease = None;
                    state.active_route = None;
                    state.position_ms = 0.0;
                }
                inner.emit_snapshot();
            }
        }
        PlaybackCommand::InsertNext { .. }
        | PlaybackCommand::Append { .. }
        | PlaybackCommand::Move { .. }
        | PlaybackCommand::SetRepeat { .. }
        | PlaybackCommand::SetShuffle { .. } => {
            apply_edit(inner, command, None);
            refresh_prefetch(inner);
        }
        PlaybackCommand::SetVolume { .. } | PlaybackCommand::SetMuted { .. } => {
            apply_edit(inner, command, None);
            // An older level may still be on its way from `sync_volume_soon` and land after this
            // one. The new revision makes it send the level again.
            inner.volume_sync.lock().0 += 1;
            apply_effective_volume(inner).await;
        }
        PlaybackCommand::Remove { ref queue_ids } => {
            let ends_playback = {
                let state = inner.state.lock();
                // Loading without a lease: the start under way gave up its song for this command.
                state.queue.current().is_some_and(|item| queue_ids.contains(&item.queue_id))
                    || (state.status == PlaybackStatus::Loading && state.lease.is_none())
            };
            apply_edit(inner, command, None);
            refresh_prefetch(inner);
            if ends_playback {
                teardown_active(inner).await;
                {
                    let mut state = inner.state.lock();
                    state.status = PlaybackStatus::Stopped;
                    state.lease = None;
                    state.position_ms = 0.0;
                }
                inner.emit_snapshot();
            }
        }
        PlaybackCommand::Play { queue_id } => {
            if let Some(queue_id) = queue_id {
                let index = inner.state.lock().queue.items.iter().position(|item| item.queue_id == queue_id);
                if let Some(index) = index {
                    start_item_with_origin(inner, index, StartOpts::default(), true, None).await;
                } else {
                    // The item left the queue meanwhile: do nothing, unless a start was just given
                    // up for this command and left status=Loading with no lease.
                    let stuck = {
                        let mut state = inner.state.lock();
                        if state.status == PlaybackStatus::Loading && state.lease.is_none() {
                            state.status = PlaybackStatus::Stopped;
                            true
                        } else {
                            false
                        }
                    };
                    if stuck {
                        inner.emit_snapshot();
                    }
                }
            } else {
                let action = {
                    let state = inner.state.lock();
                    if state.lease.is_some() && state.active_adapter.is_some() && state.status == PlaybackStatus::Paused {
                        Some(0usize)
                    } else if state.queue.current_index >= 0 {
                        Some(1usize)
                    } else {
                        qops::next_index_manual(&state.queue).map(|_| 2usize)
                    }
                };
                match action {
                    Some(0) => {
                        resume_adapter(inner).await;
                        #[cfg(feature = "tla-trace")]
                        inner.trace(|t| t.on_restore_user_play(&inner.state_view()));
                    }
                    Some(1) => {
                        let (index, position) = {
                            let state = inner.state.lock();
                            (state.queue.current_index as usize, state.position_ms)
                        };
                        start_item(inner, index, StartOpts { position_ms: Some(position), route_override: None }).await;
                        #[cfg(feature = "tla-trace")]
                        inner.trace(|t| t.on_restore_user_play(&inner.state_view()));
                    }
                    Some(2) => {
                        let index =
                            qops::next_index_manual(&inner.state.lock().queue).expect("invariant: action 2 means a manual next exists");
                        start_item(inner, index, StartOpts::default()).await;
                        #[cfg(feature = "tla-trace")]
                        inner.trace(|t| t.on_restore_user_play(&inner.state_view()));
                    }
                    _ => {}
                }
            }
        }
        PlaybackCommand::Pause => {
            pause_adapter(inner).await;
            #[cfg(feature = "tla-trace")]
            inner.trace(|t| t.on_restore_user_pause(&inner.state_view()));
        }
        PlaybackCommand::Resume => {
            let has_adapter = {
                let state = inner.state.lock();
                state.lease.is_some() && state.active_adapter.is_some()
            };
            if has_adapter {
                resume_adapter(inner).await;
            } else {
                let current = {
                    let state = inner.state.lock();
                    (state.queue.current_index, state.position_ms)
                };
                if current.0 >= 0 {
                    start_item(inner, current.0 as usize, StartOpts { position_ms: Some(current.1), route_override: None }).await;
                }
            }
        }
        PlaybackCommand::Stop => {
            teardown_active(inner).await;
            {
                let mut state = inner.state.lock();
                state.status = PlaybackStatus::Stopped;
                state.lease = None;
                state.position_ms = 0.0;
            }
            inner.emit_snapshot();
            inner.persist_soon();
            #[cfg(feature = "tla-trace")]
            inner.trace(|t| t.on_lease_stop(&inner.state_view()));
        }
        PlaybackCommand::Next => {
            let index = qops::next_index_manual(&inner.state.lock().queue);
            if let Some(index) = index {
                start_item(inner, index, StartOpts::default()).await;
            } else {
                teardown_active(inner).await;
                {
                    let mut state = inner.state.lock();
                    state.status = PlaybackStatus::Stopped;
                    state.lease = None;
                    state.position_ms = 0.0;
                }
                inner.emit_snapshot();
            }
        }
        PlaybackCommand::Previous => {
            let restart = {
                let state = inner.state.lock();
                if state.position_ms > 3_000.0 && state.lease.is_some() && state.active_adapter.is_some() {
                    Some((
                        state.active_adapter.clone().expect("invariant: checked is_some"),
                        state.lease.clone().expect("invariant: checked is_some"),
                    ))
                } else {
                    None
                }
            };
            if let Some((adapter, lease)) = restart {
                inner.state.lock().position_ms = 0.0;
                seek(inner, &adapter, &lease, 0.0).await;
                inner.emit_snapshot();
                inner.persist_soon();
            } else {
                let previous = {
                    let state = inner.state.lock();
                    qops::previous_index_manual(&state.queue)
                };
                if let Some(index) = previous {
                    start_item(inner, index, StartOpts::default()).await;
                }
            }
        }
        PlaybackCommand::Seek { position_ms } => {
            let position_ms = position_ms.max(0.0);
            let asked_at = now_ms();
            let target = {
                let mut state = inner.state.lock();
                state.position_ms = position_ms;
                state.position_at_ms = asked_at;
                state.lease_start_position_ms = position_ms;
                state.lease.clone().zip(state.active_adapter.clone())
            };
            if let Some((lease, adapter)) = target {
                seek(inner, &adapter, &lease, position_ms).await;
                let mut state = inner.state.lock();
                // A place the adapter has reported since has its own time.
                let reported = state.position_at_ms != asked_at;
                if !reported && state.lease.as_ref().is_some_and(|live| live.generation_id == lease.generation_id) {
                    state.position_at_ms = now_ms();
                }
            }
            inner.emit_snapshot();
            inner.persist_soon();
        }
        PlaybackCommand::SwitchRoute { queue_id, route } => {
            let found = {
                let state = inner.state.lock();
                state.queue.items.iter().position(|item| item.queue_id == queue_id).map(|index| (index, state.position_ms))
            };
            if let Some((index, position)) = found {
                start_item(inner, index, StartOpts { position_ms: Some(position), route_override: Some(route) }).await;
            } else {
                inner.emit_error(route, Some(queue_id), "switchRoute: queueId not in queue".into(), false, None);
            }
        }
        PlaybackCommand::SetFidelityMode { enabled } => {
            let adapter = {
                let mut state = inner.state.lock();
                state.fidelity_mode = enabled;
                state.active_adapter.clone()
            };
            if let Some(adapter) = adapter.filter(|adapter| adapter.features().fidelity_mode) {
                let _ = guarded(inner, adapter.set_fidelity_mode(enabled), "change how it plays").await;
            }
            inner.emit_snapshot();
            inner.persist_soon();
        }
        PlaybackCommand::SetReplayGain { enabled } => {
            let adapter = {
                let mut state = inner.state.lock();
                state.replay_gain = enabled;
                state.active_adapter.clone()
            };
            if let Some(adapter) = adapter.filter(|adapter| adapter.features().replay_gain) {
                let _ = guarded(inner, adapter.set_replay_gain(enabled), "change the loudness").await;
            }
            inner.emit_snapshot();
            inner.persist_soon();
        }
    }
    Ok(())
}

/// Applies a command that changes only what the coordinator itself holds. `loading` is the song on
/// its way, if this happens while one is.
fn apply_edit(inner: &Arc<Inner>, command: PlaybackCommand, loading: Option<&PlaybackLease>) {
    match command {
        PlaybackCommand::InsertNext { items } => {
            let items = inner.stamp_queue_ids(items);
            inner.update_queue(|queue| qops::insert_next(queue, items));
            #[cfg(feature = "tla-trace")]
            inner.trace(|t| t.on_set_queue(&inner.state_view()));
        }
        PlaybackCommand::Append { items, shuffled } => {
            let items = inner.stamp_queue_ids(items);
            inner.update_queue(|queue| {
                if shuffled {
                    qops::append_shuffled(queue, items, &mut || inner.next_random())
                } else {
                    qops::append_with_rand(queue, items, &mut || inner.next_random())
                }
            });
        }
        PlaybackCommand::Remove { queue_ids } => {
            inner.update_queue(|queue| qops::remove_by_queue_ids(queue, &queue_ids));
            #[cfg(feature = "tla-trace")]
            inner.trace(|t| t.on_handoff_queue_remove(&queue_ids, &inner.state_view()));
        }
        PlaybackCommand::Move { from_index, to_index } => {
            inner.update_queue(|queue| qops::move_item(queue, from_index, to_index));
        }
        PlaybackCommand::SetRepeat { repeat } => {
            inner.update_queue(|queue| QueueState { repeat, ..queue.clone() });
        }
        PlaybackCommand::SetShuffle { shuffle } => {
            inner.update_queue(|queue| qops::set_shuffle(queue, shuffle, &mut || inner.next_random()));
        }
        PlaybackCommand::SetVolume { volume } => {
            let mut state = inner.state.lock();
            let volume = volume.clamp(0.0, 1.5);
            state.volume = volume;
            // Setting a level asks to hear it, as the slider already shows.
            state.muted = false;
            // Each route keeps its own level, and the song on its way may be on another one.
            for route in state.active_route.into_iter().chain(loading.map(|lease| lease.route)) {
                state.volume_by_route.insert(route, volume);
            }
            drop(state);
            inner.emit_snapshot();
            inner.persist_soon();
            return;
        }
        PlaybackCommand::SetMuted { muted } => {
            inner.state.lock().muted = muted;
            inner.emit_snapshot();
            inner.persist_soon();
            return;
        }
        _ => return,
    }
    inner.emit_queue();
    inner.persist_soon();
}

async fn restore_after_restart(inner: &Arc<Inner>, route: RouteId) {
    let (item, adapter) = {
        let mut state = inner.state.lock();
        let Some(item) = state.queue.current().cloned() else { return };
        if state.active_route != Some(route) {
            return;
        }
        state.generation += 1;
        state.lease = None;
        state.active_adapter = None;
        state.pending_prefetch = None;
        #[cfg(feature = "tla-trace")]
        {
            state.pending_prefetch_meta = None;
        }
        (item, inner.registry.get(route))
    };
    if let Some(adapter) = adapter.filter(|adapter| adapter.features().restore_after_engine_restart) {
        let position_ms = inner.state.lock().position_ms;
        if let Err(cause) = with_timeout(
            adapter.restore_after_engine_restart(&item, position_ms),
            PREPARE_TIMEOUT,
            "come back after the sound output restarted",
        )
        .await
        {
            inner.emit_error(route, Some(item.queue_id.clone()), cause.message("restore after engine restart failed"), true, None);
        }
    }
    inner.state.lock().status = PlaybackStatus::Paused;
    #[cfg(feature = "tla-trace")]
    inner.trace(|t| t.on_restore_engine_restarted(&inner.state_view()));
    inner.emit_snapshot();
    inner.persist_soon();
}

async fn start_item(inner: &Arc<Inner>, index: usize, opts: StartOpts) {
    start_item_with_origin(inner, index, opts, false, None).await;
}

async fn start_item_with_origin(
    inner: &Arc<Inner>,
    index: usize,
    opts: StartOpts,
    #[cfg_attr(not(feature = "tla-trace"), allow(unused_variables))] pop_start_queue: bool,
    #[cfg_attr(not(feature = "tla-trace"), allow(unused_variables))] expected_origin: Option<ExpectedLease>,
) {
    inner.clear_promotion_wait();
    {
        let mut state = inner.state.lock();
        state.pending_prefetch = None;
        #[cfg(feature = "tla-trace")]
        {
            state.pending_prefetch_meta = None;
        }
    }
    let Some(item) = inner.state.lock().queue.items.get(index).cloned() else { return };
    let route = opts.route_override.unwrap_or(item.track.route);
    let adapter = inner.registry.get(route);

    let (generation, lease) = {
        let mut state = inner.state.lock();
        state.generation += 1;
        let lease = PlaybackLease { generation_id: state.generation, route, queue_id: item.queue_id.clone(), issued_at_ms: now_ms() };
        (state.generation, lease)
    };
    let _ = generation;

    let Some(adapter) = adapter else {
        {
            let mut state = inner.state.lock();
            state.lease = Some(lease.clone());
            state.lease_start_position_ms = opts.position_ms.unwrap_or(0.0);
            state.status = PlaybackStatus::Error;
            state.last_error = Some(cadence_protocol::PlaybackError {
                route,
                queue_id: item.queue_id.clone(),
                message: format!("no adapter registered for route \"{route}\""),
                retriable: false,
                code: None,
            });
        }
        inner.emit_error(route, Some(item.queue_id.clone()), format!("no adapter registered for route \"{route}\""), false, None);
        inner.emit_snapshot();
        return;
    };

    let (outgoing, outgoing_lease, previous_index, previous_id, previous_duration, previous_position) = {
        let state = inner.state.lock();
        let outgoing = state.active_adapter.clone().filter(|active| !Arc::ptr_eq(active, &adapter));
        let previous_id = state.queue.current().map(|item| item.queue_id.clone());
        (outgoing, state.lease.clone(), state.queue.current_index, previous_id, state.duration_ms, state.position_ms)
    };

    {
        let mut state = inner.state.lock();
        if previous_index != index as i64 {
            let queue = QueueState { current_index: index as i64, ..(*state.queue).clone() };
            state.queue = Arc::new(queue);
        }
    }
    if previous_index != index as i64 {
        inner.emit_queue();
    }
    {
        let mut state = inner.state.lock();
        state.status = PlaybackStatus::Loading;
        state.duration_ms = item.track.duration_ms;
        state.position_ms = opts.position_ms.unwrap_or(0.0);
        state.position_at_ms = now_ms();
    }
    #[cfg(feature = "tla-trace")]
    inner.trace(|t| {
        let is_adv = expected_origin.is_some();
        let issue_gen = expected_origin.as_ref().map_or(0, |e| e.generation_id);
        let ended_qid = expected_origin.as_ref().map(|e| &e.queue_id);
        t.on_handoff_begin_start(
            pop_start_queue,
            Some((is_adv, issue_gen, &item.queue_id, route, previous_index, ended_qid)),
            &inner.state_view(),
        );
    });
    inner.emit_snapshot();

    let prepared = tokio::select! {
        biased;
        () = inner.overtaken(Some(&lease), false) => return give_up_start(inner, None).await,
        prepared = with_timeout(adapter.prepare(Some(&item)), PREPARE_TIMEOUT, "get ready") => prepared,
    };
    if let Err(cause) = prepared {
        {
            let mut state = inner.state.lock();
            // The queue may have been edited meanwhile, so songs are looked up again.
            let lease_idx = state.lease.as_ref().and_then(|lease| qops::position_of(&state.queue, &lease.queue_id));
            let previous_idx = previous_id.as_ref().and_then(|id| qops::position_of(&state.queue, id));
            let restore_idx = match lease_idx.or(previous_idx) {
                Some(idx) => idx as i64,
                None if previous_id.is_none() => previous_index,
                None => state.queue.current_index,
            };
            let queue = QueueState { current_index: restore_idx, ..(*state.queue).clone() };
            state.queue = Arc::new(queue);
            if let Some(lease_idx) = lease_idx.filter(|idx| Some(*idx) != previous_idx) {
                state.duration_ms = state.queue.items.get(lease_idx).map_or(state.duration_ms, |item| item.track.duration_ms);
                state.position_ms = 0.0;
            } else {
                state.duration_ms = previous_duration;
                state.position_ms = previous_position;
            }
        }
        inner.emit_queue();
        fail_start(inner, route, item.queue_id.clone(), failure(cause));
        #[cfg(feature = "tla-trace")]
        {
            inner.trace(|t| t.on_handoff_prepare_resolve(None, true, &inner.state_view()));
            inner.trace(|t| t.on_handoff_fail_settle(&inner.state_view()));
        }
        return;
    }

    #[cfg(feature = "tla-trace")]
    {
        let out_route = outgoing.as_ref().filter(|_| outgoing_lease.is_some()).map(|a| a.route());
        inner.trace(|t| t.on_handoff_prepare_resolve(out_route, false, &inner.state_view()));
    }

    if let (Some(outgoing), Some(outgoing_lease)) = (outgoing.clone(), outgoing_lease.clone()) {
        match with_timeout(outgoing.stop(&outgoing_lease), STOP_TIMEOUT, "stop").await {
            Ok(()) => {
                let mut state = inner.state.lock();
                if state.active_adapter.as_ref().is_some_and(|active| Arc::ptr_eq(active, &outgoing)) {
                    state.active_adapter = None;
                }
            }
            Err(cause) => {
                inner.emit_error(
                    outgoing.route(),
                    Some(outgoing_lease.queue_id.clone()),
                    cause.message("outgoing route failed to go silent"),
                    true,
                    None,
                );
            }
        }
        #[cfg(feature = "tla-trace")]
        inner.trace(|t| t.on_handoff_stopout_resolve(&inner.state_view()));
    }

    let replaced;
    let reasserted_index = {
        let mut state = inner.state.lock();
        state.handled_ended.clear();
        replaced = state.lease.replace(lease.clone());
        state.last_error = None;
        state.lease_start_position_ms = opts.position_ms.unwrap_or(0.0);
        if route == RouteId::YoutubeMusic {
            state.status = PlaybackStatus::Loading;
        }
        let index = qops::position_of(&state.queue, &item.queue_id).unwrap_or(index) as i64;
        if state.queue.current_index != index {
            let queue = QueueState { current_index: index, ..(*state.queue).clone() };
            state.queue = Arc::new(queue);
            true
        } else {
            false
        }
    };
    #[cfg(feature = "tla-trace")]
    {
        let has_outgoing = outgoing.is_some() && outgoing_lease.is_some();
        inner.trace(|t| t.on_handoff_commit_lease(has_outgoing, &inner.state_view()));
    }
    if reasserted_index {
        inner.emit_queue();
    }

    if let (Some(outgoing), Some(outgoing_lease)) = (outgoing, outgoing_lease) {
        if let Err(cause) = with_timeout(outgoing.stop(&outgoing_lease), STOP_TIMEOUT, "stop").await {
            inner.emit_error(
                outgoing.route(),
                Some(outgoing_lease.queue_id.clone()),
                cause.message("resilencing outgoing engine failed"),
                true,
                None,
            );
        }
        #[cfg(feature = "tla-trace")]
        inner.trace(|t| t.on_handoff_resile_resolve(&inner.state_view()));
    }

    let play = async {
        if adapter.features().fidelity_mode {
            let enabled = inner.state.lock().fidelity_mode;
            with_timeout(adapter.set_fidelity_mode(enabled), ADAPTER_CALL_TIMEOUT, "change how it plays").await?;
        }
        if adapter.features().replay_gain {
            let enabled = inner.state.lock().replay_gain;
            with_timeout(adapter.set_replay_gain(enabled), ADAPTER_CALL_TIMEOUT, "change the loudness").await?;
        }
        let volume = {
            let mut state = inner.state.lock();
            state.volume = state.volume_by_route.get(&route).copied().unwrap_or(state.volume);
            state.volume
        };
        let gain = {
            let state = inner.state.lock();
            if state.muted { 0.0 } else { volume_level_to_gain(volume) }
        };
        with_timeout(adapter.set_volume(gain), ADAPTER_CALL_TIMEOUT, "change the volume").await?;
        with_timeout(adapter.play(&item, &lease, opts.position_ms), PLAY_TIMEOUT, "start the song").await
    };
    let play_result = tokio::select! {
        biased;
        () = inner.overtaken(Some(&lease), false) => return give_up_start(inner, Some((&adapter, &lease, replaced.as_ref()))).await,
        play_result = play => play_result,
    };

    if let Err(cause) = play_result {
        let _ = with_timeout(adapter.stop(&lease), STOP_TIMEOUT, "stop").await;
        {
            let mut state = inner.state.lock();
            state.lease = None;
            state.active_adapter = None;
        }
        fail_start(inner, route, item.queue_id.clone(), failure(cause));
        #[cfg(feature = "tla-trace")]
        inner.trace(|t| t.on_handoff_play_resolve(None, &inner.state_view()));
        return;
    }

    let stale = {
        let state = inner.state.lock();
        state.lease.as_ref().is_none_or(|live| live.generation_id != lease.generation_id)
    };
    if stale {
        let _ = with_timeout(adapter.stop(&lease), STOP_TIMEOUT, "stop").await;
        #[cfg(feature = "tla-trace")]
        inner.trace(|t| t.on_handoff_play_resolve(None, &inner.state_view()));
        return;
    }

    {
        let mut state = inner.state.lock();
        state.active_adapter = Some(adapter.clone());
        state.active_route = Some(route);
        state.volume = state.volume_by_route.get(&route).copied().unwrap_or(state.volume);
    }
    inner.apply_playing_default(&lease);
    inner.set_queue_owner(Inner::owner_for(route));
    apply_effective_volume(inner).await;
    inner.emit_snapshot();
    inner.persist_soon();
    let _issued_pf = spawn_prefetch_successor(inner, adapter);
    #[cfg(feature = "tla-trace")]
    inner.trace(|t| {
        let pf_ref = _issued_pf.as_ref().map(|(q, g, r)| (q, *g, *r));
        t.on_handoff_play_resolve(pf_ref, &inner.state_view());
    });
}

/// End a start that a newer command overtook, and leave nothing playing: that command starts its own
/// song or stops. `playing` is the adapter that was asked to play, its new lease, and the lease it
/// held before.
async fn give_up_start(inner: &Arc<Inner>, playing: Option<(&Arc<dyn RouteAdapter>, &PlaybackLease, Option<&PlaybackLease>)>) {
    if let Some((adapter, lease, replaced)) = playing {
        {
            let mut state = inner.state.lock();
            state.lease = None;
            state.active_adapter = None;
        }
        // The adapter may not have got as far as dropping its previous song, so that goes first.
        for lease in replaced.filter(|old| old.route == lease.route).into_iter().chain([lease]) {
            if let Err(cause) = with_timeout(adapter.stop(lease), STOP_TIMEOUT, "stop").await {
                inner.emit_error(lease.route, Some(lease.queue_id.clone()), cause.message("stop failed"), true, None);
            }
        }
    }
    teardown_active(inner).await;
    {
        let mut state = inner.state.lock();
        state.lease = None;
        state.status = PlaybackStatus::Loading;
    }
    #[cfg(feature = "tla-trace")]
    inner.trace(|t| t.on_handoff_overtaken(&inner.state_view()));
}

async fn teardown_active(inner: &Arc<Inner>) {
    let (adapter, lease) = {
        let mut state = inner.state.lock();
        let adapter = state.active_adapter.take();
        let lease = state.lease.take();
        state.pending_prefetch = None;
        #[cfg(feature = "tla-trace")]
        {
            state.pending_prefetch_meta = None;
        }
        let wait = state.promotion_wait.take();
        if let Some(wait) = wait {
            wait.abort.abort();
        }
        (adapter, lease)
    };
    if let (Some(adapter), Some(lease)) = (adapter, lease)
        && let Err(cause) = with_timeout(adapter.stop(&lease), STOP_TIMEOUT, "stop").await
    {
        inner.emit_error(lease.route, Some(lease.queue_id.clone()), cause.message("stop failed"), true, None);
    }
    inner.persist_soon();
}

fn fail_start(inner: &Arc<Inner>, route: RouteId, queue_id: Arc<str>, failure: Failure) {
    {
        let mut state = inner.state.lock();
        state.status = PlaybackStatus::Error;
        state.last_error = Some(cadence_protocol::PlaybackError {
            route,
            queue_id: queue_id.clone(),
            message: failure.message.clone(),
            retriable: failure.retriable,
            code: failure.code.clone(),
        });
    }
    inner.emit_error(route, Some(queue_id), failure.message, failure.retriable, failure.code);
    inner.emit_snapshot();
    inner.persist_soon();
}

fn refresh_prefetch(inner: &Arc<Inner>) {
    let adapter_route = {
        let state = inner.state.lock();
        if state.lease.is_none() {
            return;
        }
        state.active_adapter.clone().map(|adapter| {
            let route = adapter.route();
            (adapter, route)
        })
    };
    let Some((adapter, adapter_route)) = adapter_route else { return };
    if !adapter.features().prefetch {
        return;
    }
    let next = {
        let mut state = inner.state.lock();
        state.pending_prefetch = None;
        #[cfg(feature = "tla-trace")]
        {
            state.pending_prefetch_meta = None;
        }
        let next_idx = qops::next_index_after_end(&state.queue);
        next_idx.and_then(|idx| state.queue.items.get(idx).cloned())
    };
    let valid = next.as_ref().is_some_and(|item| item.track.route == adapter_route);
    if !valid {
        let runtime = inner.runtime.clone();
        runtime.spawn(async move {
            let _ = adapter.clear_prefetch().await;
        });
        return;
    }
    let Some(_next) = next else { return };
    let _ = spawn_prefetch_successor(inner, adapter);
}

fn spawn_prefetch_successor(inner: &Arc<Inner>, adapter: Arc<dyn RouteAdapter>) -> Option<(Arc<str>, i64, RouteId)> {
    if !adapter.features().prefetch {
        return None;
    }
    let adapter_route = adapter.route();
    let (next, issued_gen) = ({
        let state = inner.state.lock();
        let next_idx = qops::next_index_after_end(&state.queue);
        if next_idx.is_none_or(|idx| idx as i64 == state.queue.current_index) {
            return None;
        }
        let next = next_idx.and_then(|idx| state.queue.items.get(idx).cloned());
        match next.filter(|item| item.track.route == adapter_route) {
            Some(next) => state.lease.as_ref().map(|lease| (next, lease.generation_id)),
            None => None,
        }
    })?;
    let scheduled = (next.queue_id.clone(), issued_gen, adapter_route);
    let weak = Arc::downgrade(inner);
    inner.runtime.spawn(async move {
        let result = adapter.prefetch(&next).await;
        if result != Ok(true) {
            return;
        }
        let Some(inner) = weak.upgrade() else { return };
        {
            let mut state = inner.state.lock();
            // Reject prefetches whose issued generation has been superseded (including an in-flight
            // or failed prepare that incremented state.generation without replacing lease).
            let still_successor = state.generation == issued_gen
                && state.lease.as_ref().is_some_and(|lease| lease.generation_id == issued_gen)
                && state.active_adapter.as_ref().is_some_and(|active| Arc::ptr_eq(active, &adapter))
                && qops::next_index_after_end(&state.queue)
                    .and_then(|idx| state.queue.items.get(idx))
                    .is_some_and(|item| item.queue_id == next.queue_id);
            if still_successor {
                state.pending_prefetch = Some(next.queue_id.clone());
                #[cfg(feature = "tla-trace")]
                {
                    state.pending_prefetch_meta = Some((issued_gen, adapter_route));
                }
            }
        }
        #[cfg(feature = "tla-trace")]
        inner.trace(|t| t.on_handoff_prefetch_resolve(&next.queue_id, issued_gen, adapter_route, &inner.state_view()));
    });
    Some(scheduled)
}

async fn pause_adapter(inner: &Arc<Inner>) {
    let target = {
        let state = inner.state.lock();
        state.active_adapter.clone().zip(state.lease.clone())
    };
    if let Some((adapter, lease)) = target
        && guarded(inner, adapter.pause(&lease), "pause").await
    {
        inner.state.lock().status = PlaybackStatus::Paused;
    }
    inner.emit_snapshot();
    inner.persist_soon();
}

async fn resume_adapter(inner: &Arc<Inner>) {
    let target = {
        let state = inner.state.lock();
        state.active_adapter.clone().zip(state.lease.clone())
    };
    if let Some((adapter, lease)) = target
        && guarded(inner, adapter.resume(&lease), "play on").await
    {
        inner.apply_playing_default(&lease);
    }
    inner.emit_snapshot();
    inner.persist_soon();
}

async fn guarded(inner: &Arc<Inner>, future: impl std::future::Future<Output = Result<()>>, to: &'static str) -> bool {
    let lease = inner.state.lock().lease.clone();
    let done = tokio::select! {
        biased;
        // It was about a song that is on its way out.
        () = inner.overtaken(None, false) => return false,
        done = with_timeout(future, ADAPTER_CALL_TIMEOUT, to) => done,
    };
    done.map_err(|cause| report(inner, lease, cause)).is_ok()
}

async fn seek(inner: &Arc<Inner>, adapter: &Arc<dyn RouteAdapter>, lease: &PlaybackLease, position_ms: f64) {
    let done = tokio::select! {
        biased;
        () = inner.overtaken(None, true) => return,
        done = with_timeout(adapter.seek(lease, position_ms), ADAPTER_CALL_TIMEOUT, "get to that part of the song") => done,
    };
    if let Err(cause) = done {
        report(inner, Some(lease.clone()), cause);
    }
}

/// Tells the listener that the song that plays did not do as asked.
fn report(inner: &Inner, lease: Option<PlaybackLease>, cause: CallFailure) {
    let route = lease.as_ref().map(|lease| lease.route).or_else(|| inner.state.lock().active_route).unwrap_or(RouteId::Local);
    let failure = failure(cause);
    inner.emit_error(route, lease.map(|lease| lease.queue_id), failure.message, failure.retriable, failure.code);
}

async fn apply_effective_volume(inner: &Arc<Inner>) {
    let Some(adapter) = inner.state.lock().active_adapter.clone() else { return };
    let gain = inner.output_gain();
    if let Err(cause) = with_timeout(adapter.set_volume(gain), ADAPTER_CALL_TIMEOUT, "change the volume").await {
        let route = adapter.route();
        let queue_id = inner.state.lock().lease.as_ref().map(|lease| lease.queue_id.clone());
        inner.emit_error(route, queue_id, cause.message("setVolume failed"), true, None);
    }
}

fn on_adapter_event(inner: &Arc<Inner>, route: RouteId, event: AdapterEvent) {
    if inner.shutdown.load(Ordering::SeqCst) {
        return;
    }
    match event {
        AdapterEvent::Error { message, retriable, code } => {
            let (active, queue_id) = {
                let mut state = inner.state.lock();
                let active = state.active_route == Some(route);
                let queue_id = state.lease.as_ref().map(|lease| lease.queue_id.clone());
                if active && state.lease.is_some() {
                    state.last_error = Some(cadence_protocol::PlaybackError {
                        route,
                        queue_id: queue_id.clone().unwrap_or_else(|| Arc::from("")),
                        message: message.clone(),
                        retriable,
                        code: code.clone(),
                    });
                }
                (active, queue_id)
            };
            inner.emit_error(route, queue_id, message, retriable, code);
            if active {
                inner.emit_snapshot();
            }
        }
        AdapterEvent::CapabilitiesChanged => {
            if let Some(adapter) = inner.registry.get(route) {
                spawn_capability_refresh(inner, adapter, true);
            }
        }
        event => on_generation_event(inner, route, event),
    }
}

fn event_generation(event: &AdapterEvent) -> Option<i64> {
    match event {
        AdapterEvent::Fft(frame) => Some(frame.generation_id),
        AdapterEvent::Started { generation_id, .. }
        | AdapterEvent::Position { generation_id, .. }
        | AdapterEvent::State { generation_id, .. }
        | AdapterEvent::Ended { generation_id, .. }
        | AdapterEvent::QueueChanged { generation_id, .. }
        | AdapterEvent::Stopped { generation_id } => Some(*generation_id),
        AdapterEvent::Error { .. } | AdapterEvent::CapabilitiesChanged => None,
    }
}

fn on_generation_event(inner: &Arc<Inner>, route: RouteId, event: AdapterEvent) {
    let Some(generation) = event_generation(&event) else { return };
    let gate = {
        let state = inner.state.lock();
        // Spotify's audio runs through the shared engine, and so does lossless Apple Music. The engine's
        // spectrum arrives as the local route's; it has none while Apple's page plays by itself.
        let shared_spectrum = |lease: &PlaybackLease| {
            matches!(event, AdapterEvent::Fft(_)) && route == RouteId::Local
                && matches!(lease.route, RouteId::SpotifyLibrespot | RouteId::AppleMusickit)
        };
        state.lease.as_ref().is_some_and(|lease| lease.generation_id == generation && (lease.route == route || shared_spectrum(lease)))
    };
    if !gate {
        #[cfg(feature = "tla-trace")]
        match event {
            AdapterEvent::Position { generation_id, .. } => {
                inner.trace(|t| t.on_lease_position_event(generation_id, route, false, &inner.state_view()));
            }
            AdapterEvent::Ended { generation_id, queue_id, .. } => {
                inner.trace(|t| t.on_lease_ended_event(generation_id, route, queue_id.as_ref(), false, &inner.state_view()));
            }
            _ => {}
        }
        return;
    }
    match event {
        AdapterEvent::Fft(frame) => inner.emit(CoordinatorEvent::Fft(frame)),
        AdapterEvent::Started { generation_id: _, duration_ms, queue_id, promoted } => {
            let self_promoted = {
                let state = inner.state.lock();
                promoted == Some(true)
                    || queue_id.as_ref().is_some_and(|qid| Some(qid) != state.lease.as_ref().map(|lease| &lease.queue_id))
            };
            if self_promoted {
                promote_track(inner, queue_id, duration_ms);
            } else {
                {
                    let mut state = inner.state.lock();
                    state.report_status(PlaybackStatus::Playing);
                    if let Some(duration) = duration_ms.filter(|duration| *duration > 0.0) {
                        state.duration_ms = duration;
                    }
                }
                inner.emit_snapshot();
                #[cfg(feature = "tla-trace")]
                inner.trace(|t| t.on_handoff_engine_started(None, &inner.state_view()));
            }
        }
        AdapterEvent::Position { position_ms, at_ms, generation_id } => {
            let emit_position = {
                let mut state = inner.state.lock();
                state.position_ms = position_ms;
                state.position_at_ms = at_ms;
                position_ms <= state.duration_ms || state.duration_ms == 0.0
            };
            #[cfg(feature = "tla-trace")]
            inner.trace(|t| t.on_lease_position_event(generation_id, route, true, &inner.state_view()));
            if emit_position {
                inner.emit(CoordinatorEvent::Position { position_ms, at_ms, generation_id });
            }
            let should_persist = {
                let persistence = inner.persistence.lock();
                persistence.last_write_at.is_none_or(|at| at.elapsed() >= POSITION_PERSIST_INTERVAL)
            };
            if should_persist {
                inner.persist_soon();
            }
        }
        AdapterEvent::State { status, terminal, .. } => {
            let changed = {
                let mut state = inner.state.lock();
                if status == PlaybackStatus::Error && terminal == Some(true) {
                    let wait = state.promotion_wait.take();
                    if let Some(wait) = wait {
                        wait.abort.abort();
                    }
                    state.pending_prefetch = None;
                    #[cfg(feature = "tla-trace")]
                    {
                        state.pending_prefetch_meta = None;
                    }
                    state.lease = None;
                    state.active_adapter = None;
                }
                if status != state.status {
                    state.report_status(status);
                    true
                } else {
                    false
                }
            };
            if changed {
                inner.emit_snapshot();
                inner.persist_soon();
            }
        }
        AdapterEvent::Ended { generation_id, queue_id, continues, .. } => on_ended(inner, route, generation_id, queue_id, continues),
        AdapterEvent::Stopped { .. } => {
            {
                let mut state = inner.state.lock();
                let wait = state.promotion_wait.take();
                if let Some(wait) = wait {
                    wait.abort.abort();
                }
                state.pending_prefetch = None;
                #[cfg(feature = "tla-trace")]
                {
                    state.pending_prefetch_meta = None;
                }
                state.status = PlaybackStatus::Stopped;
                state.lease = None;
                state.active_adapter = None;
            }
            inner.emit_snapshot();
            inner.persist_soon();
        }
        AdapterEvent::QueueChanged { provider_queue, .. } => {
            let (current_index, repeat) = {
                let state = inner.state.lock();
                (state.queue.current_index, state.queue.repeat)
            };
            let items = parse_provider_queue_items(provider_queue.as_ref(), |item| inner.stamp_one(item));
            inner.replace_queue(QueueState {
                owner: QueueOwner::Provider,
                current_index: if items.is_empty() { -1 } else { current_index.min(items.len() as i64 - 1) },
                shuffle: false,
                shuffle_order: None,
                repeat,
                items,
            });
            inner.emit_queue();
            inner.persist_soon();
        }
        AdapterEvent::Error { .. } | AdapterEvent::CapabilitiesChanged => {}
    }
}

fn on_ended(inner: &Arc<Inner>, route: RouteId, generation_id: i64, event_queue_id: Option<Arc<str>>, continues: Option<bool>) {
    if route == RouteId::SpotifyLibrespot {
        let ignore = {
            let state = inner.state.lock();
            if let Some(lease) = state.lease.as_ref() {
                let lease_age = now_ms() - lease.issued_at_ms;
                let duration =
                    state.queue.items.iter().find(|item| item.queue_id == lease.queue_id).map_or(0.0, |item| item.track.duration_ms);
                let qid = event_queue_id.clone().unwrap_or_else(|| lease.queue_id.clone());
                qid == lease.queue_id
                    && duration > 0.0
                    && (0.0..10_000.0).contains(&lease_age)
                    && state.lease_start_position_ms + lease_age < duration - 5_000.0
            } else {
                false
            }
        };
        if ignore {
            return;
        }
    }

    let queue_id = {
        let mut state = inner.state.lock();
        let Some(lease) = state.lease.as_ref() else { return };
        let queue_id = event_queue_id.clone().unwrap_or_else(|| lease.queue_id.clone());
        let key = format!("{generation_id}:{queue_id}");
        if !state.handled_ended.insert(key) {
            #[cfg(feature = "tla-trace")]
            {
                let view = crate::trace::StateView {
                    generation: state.generation,
                    lease: state.lease.clone(),
                    status: state.status,
                    queue: state.queue.clone(),
                    active_route: state.active_route,
                    has_active_adapter: state.active_adapter.is_some(),
                    pending_prefetch: state.pending_prefetch.clone(),
                    pending_prefetch_meta: state.pending_prefetch_meta,
                    armed_gen: state.promotion_wait.as_ref().map_or(0, |w| w.ended_gen),
                    armed_qid: state.promotion_wait.as_ref().map(|w| w.ended_qid.clone()),
                    handled_ended: state
                        .handled_ended
                        .iter()
                        .filter_map(|e| e.split_once(':').and_then(|(g, q)| Some((g.parse().ok()?, Arc::from(q)))))
                        .collect(),
                    position_ms: state.position_ms,
                };
                drop(state);
                inner.trace(|t| t.on_lease_ended_event(generation_id, route, Some(&queue_id), false, &view));
            }
            return;
        }
        queue_id
    };
    inner.emit(CoordinatorEvent::TrackEnded { queue_id: queue_id.clone(), generation_id });
    if continues == Some(true) {
        #[cfg(feature = "tla-trace")]
        inner.trace(|t| t.on_handoff_engine_ended(true, true, &inner.state_view()));
        return;
    }

    let (ended_qid, next_idx) = {
        let state = inner.state.lock();
        let Some(lease) = state.lease.as_ref() else { return };
        let ended_qid = if queue_id == lease.queue_id || state.queue.items.iter().any(|item| item.queue_id == queue_id) {
            queue_id.clone()
        } else {
            lease.queue_id.clone()
        };
        let next_idx = state
            .queue
            .items
            .iter()
            .position(|item| item.queue_id == ended_qid)
            .and_then(|ended_idx| qops::next_index_after_end_from(&state.queue, ended_idx));
        (ended_qid, next_idx)
    };

    if next_idx.is_none() {
        {
            let mut state = inner.state.lock();
            state.status = PlaybackStatus::Stopped;
            state.lease = None;
            state.active_adapter = None;
            state.position_ms = 0.0;
        }
        #[cfg(feature = "tla-trace")]
        {
            inner.trace(|t| t.on_handoff_engine_ended(continues.is_some(), false, &inner.state_view()));
            inner.trace(|t| t.on_lease_ended_event(generation_id, route, Some(&ended_qid), true, &inner.state_view()));
        }
        inner.emit_snapshot();
        inner.persist_soon();
        return;
    }

    let (has_prefetch, already_waiting) = {
        let state = inner.state.lock();
        (state.pending_prefetch.is_some(), state.promotion_wait.is_some())
    };
    if continues.is_none() && has_prefetch {
        if already_waiting {
            return;
        }
        let wait_id = {
            let mut state = inner.state.lock();
            state.promotion_wait_seq += 1;
            state.promotion_wait_seq
        };
        let weak = Arc::downgrade(inner);
        let expected = ExpectedLease { generation_id, queue_id: ended_qid.clone() };
        let expected_for_timer = expected.clone();
        #[cfg(feature = "tla-trace")]
        let ended_qid_for_wait = ended_qid.clone();
        let ended_qid_for_task = ended_qid.clone();
        let runtime = inner.runtime.clone();
        let task: JoinHandle<()> = runtime.spawn(async move {
            tokio::time::sleep(PROMOTION_WINDOW).await;
            let Some(inner) = weak.upgrade() else { return };
            let valid = {
                let mut state = inner.state.lock();
                if !state.promotion_wait.as_ref().is_some_and(|wait| wait.id == wait_id) {
                    return;
                }
                state.promotion_wait = None;
                state.pending_prefetch = None;
                #[cfg(feature = "tla-trace")]
                {
                    state.pending_prefetch_meta = None;
                }
                state.lease.as_ref().is_some_and(|lease| lease.generation_id == generation_id && lease.queue_id == ended_qid_for_task)
            };
            if valid {
                inner.enqueue_start(0, StartOpts::default(), Some(expected_for_timer));
            }
            #[cfg(feature = "tla-trace")]
            inner.trace(|t| t.on_handoff_timer_fire(&inner.state_view()));
        });
        let abort = task.abort_handle();
        let mut state = inner.state.lock();
        if let Some(old) = state.promotion_wait.replace(PromotionWait {
            id: wait_id,
            abort,
            #[cfg(feature = "tla-trace")]
            ended_gen: generation_id,
            #[cfg(feature = "tla-trace")]
            ended_qid: ended_qid_for_wait,
        }) {
            old.abort.abort();
        }
        #[cfg(feature = "tla-trace")]
        {
            drop(state);
            inner.trace(|t| t.on_handoff_engine_ended(false, false, &inner.state_view()));
            inner.trace(|t| t.on_lease_ended_event(generation_id, route, Some(&ended_qid), true, &inner.state_view()));
        }
    } else {
        inner.enqueue_start(0, StartOpts::default(), Some(ExpectedLease { generation_id, queue_id: ended_qid.clone() }));
        #[cfg(feature = "tla-trace")]
        {
            inner.trace(|t| t.on_handoff_engine_ended(continues.is_some(), false, &inner.state_view()));
            inner.trace(|t| t.on_lease_ended_event(generation_id, route, Some(&ended_qid), true, &inner.state_view()));
        }
    }
}

fn promote_track(inner: &Arc<Inner>, queue_id: Option<Arc<str>>, duration_ms: Option<f64>) {
    inner.clear_promotion_wait();
    enum Outcome {
        None,
        Foreign { route: RouteId, old_queue_id: Arc<str>, foreign_qid: Arc<str> },
        Promoted { queue_changed: bool, promoted_qid: Arc<str> },
    }
    let outcome = {
        let mut state = inner.state.lock();
        let mut idx = queue_id.as_ref().and_then(|qid| state.queue.items.iter().position(|item| item.queue_id == *qid));
        if idx.is_none()
            && let Some(pending) = state.pending_prefetch.clone()
        {
            idx = state.queue.items.iter().position(|item| item.queue_id == pending);
        }
        if queue_id.is_some() && idx.is_none() {
            state.pending_prefetch = None;
            #[cfg(feature = "tla-trace")]
            {
                state.pending_prefetch_meta = None;
            }
            match state.lease.as_mut() {
                Some(lease) => {
                    let foreign_qid = queue_id.clone().expect("invariant: queue_id is some in this branch");
                    let route = lease.route;
                    let old_queue_id = lease.queue_id.clone();
                    lease.queue_id = foreign_qid.clone();
                    Outcome::Foreign { route, old_queue_id, foreign_qid }
                }
                None => Outcome::None,
            }
        } else {
            if idx.is_none() {
                idx = qops::next_index_after_end(&state.queue);
            }
            state.pending_prefetch = None;
            #[cfg(feature = "tla-trace")]
            {
                state.pending_prefetch_meta = None;
            }
            let Some(idx) = idx else { return };
            let Some(item) = state.queue.items.get(idx).cloned() else { return };
            if state.lease.is_none() {
                return;
            }
            if let Some(lease) = state.lease.as_mut() {
                lease.queue_id = item.queue_id.clone();
                lease.issued_at_ms = now_ms();
            }
            state.lease_start_position_ms = 0.0;
            let queue_changed = state.queue.current_index != idx as i64;
            if queue_changed {
                let queue = QueueState { current_index: idx as i64, ..(*state.queue).clone() };
                state.queue = Arc::new(queue);
            }
            state.status = PlaybackStatus::Playing;
            state.position_ms = 0.0;
            state.position_at_ms = now_ms();
            state.duration_ms = duration_ms.filter(|duration| *duration > 0.0).unwrap_or(item.track.duration_ms);
            Outcome::Promoted { queue_changed, promoted_qid: item.queue_id.clone() }
        }
    };
    match outcome {
        Outcome::None => {}
        Outcome::Foreign { route, old_queue_id, foreign_qid } => {
            inner.emit_error(
                route,
                Some(old_queue_id),
                "engine promoted a track that left the queue — playback continues, queue intent resumes at next boundary".into(),
                true,
                None,
            );
            #[cfg(feature = "tla-trace")]
            inner.trace(|t| t.on_handoff_engine_started(Some((&foreign_qid, None)), &inner.state_view()));
            let _ = foreign_qid;
        }
        Outcome::Promoted { queue_changed, promoted_qid } => {
            if queue_changed {
                inner.emit_queue();
            }
            inner.emit_snapshot();
            inner.persist_soon();
            let adapter = inner.state.lock().active_adapter.clone();
            let _issued_pf = adapter.and_then(|adapter| spawn_prefetch_successor(inner, adapter));
            #[cfg(feature = "tla-trace")]
            inner.trace(|t| {
                let pf_ref = _issued_pf.as_ref().map(|(q, g, r)| (q, *g, *r));
                t.on_handoff_engine_started(Some((&promoted_qid, pf_ref)), &inner.state_view());
            });
            let _ = promoted_qid;
        }
    }
}
