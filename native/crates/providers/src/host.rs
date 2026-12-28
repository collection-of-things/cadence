use std::collections::HashMap;
use std::io;
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use cadence_protocol::{
    AdapterEvent, AdapterSink, CadenceError, EqBand, PlaybackCapabilities, PlaybackEngine, PlaybackStatus, Result, RouteCapabilities,
    RouteId, RouteState, Tri, VisualsCapabilities, VisualsKind,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{Notify, OnceCell, mpsc, oneshot};
use tokio::time::timeout;

use crate::SidecarOptions;

const CAPABILITIES_FILE: &str = "provider-capabilities.json";
/// The browser's temporary files, in the profile. It leaves what it was downloading (Widevine, 13 MB)
/// when it is stopped, so the folder is emptied before each start and after each exit.
const BROWSER_TMP: &str = "sidecar-tmp";
const WRITE_TIMEOUT: Duration = Duration::from_secs(2);
const STATUS_TIMEOUT: Duration = Duration::from_secs(2);
const SHUTDOWN_GRACE: Duration = Duration::from_millis(1200);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StartMode {
    Start,
    IfRunning,
}

#[derive(Clone)]
pub(crate) struct RunningHandle {
    generation: u64,
    stdin: Arc<tokio::sync::Mutex<ChildStdin>>,
    control: mpsc::UnboundedSender<Control>,
}

enum Lifecycle {
    Down,
    Starting,
    Running(RunningHandle),
    Stopping { generation: u64, intentional: bool },
}

#[derive(Clone, Copy, Debug, Default)]
struct PlaybackPresence {
    active: bool,
    playing: bool,
}

#[derive(Clone, Default)]
pub(crate) struct RouteLocal {
    pub volume: Option<f64>,
    pub eq_bands: Option<Vec<EqBand>>,
    /// Whether the page is to analyse what it plays, for the routes that only do so when asked.
    pub spectrum: bool,
}

struct HostState {
    lifecycle: Lifecycle,
    next_request_id: u64,
    next_generation: u64,
    pending: HashMap<u64, oneshot::Sender<Result<Value>>>,
    playback: HashMap<RouteId, PlaybackPresence>,
    user_in_flight: usize,
    last_activity: Instant,
    consecutive_failures: u32,
    backoff_until: Option<Instant>,
    spawned_at: Option<Instant>,
    shutting_down: bool,
    capabilities: HashMap<RouteId, RouteCapabilities>,
    route_local: HashMap<RouteId, RouteLocal>,
}

impl Default for HostState {
    fn default() -> Self {
        Self {
            lifecycle: Lifecycle::Down,
            next_request_id: 1,
            next_generation: 0,
            pending: HashMap::new(),
            playback: HashMap::new(),
            user_in_flight: 0,
            last_activity: Instant::now(),
            consecutive_failures: 0,
            backoff_until: None,
            spawned_at: None,
            shutting_down: false,
            capabilities: HashMap::new(),
            route_local: HashMap::new(),
        }
    }
}

enum Control {
    Shutdown,
}

pub(crate) struct HostInner {
    options: Option<SidecarOptions>,
    runtime: tokio::runtime::Handle,
    timeout_scale: f64,
    state: Mutex<HostState>,
    state_notify: Arc<Notify>,
    activity_notify: Arc<Notify>,
    capabilities_load: OnceCell<()>,
    capabilities_write: tokio::sync::Mutex<()>,
    sinks: Mutex<HashMap<RouteId, AdapterSink>>,
}

impl HostInner {
    pub fn new(options: Option<SidecarOptions>, runtime: tokio::runtime::Handle) -> Arc<Self> {
        Self::new_scaled(options, runtime, 1.0)
    }

    /// Scales every request timeout so wedged-sidecar tests don't take real
    /// coordinator-length timeouts. Production hosts always use 1.0.
    pub(crate) fn new_scaled(options: Option<SidecarOptions>, runtime: tokio::runtime::Handle, timeout_scale: f64) -> Arc<Self> {
        Arc::new(Self {
            options,
            runtime,
            timeout_scale,
            state: Mutex::new(HostState::default()),
            state_notify: Arc::new(Notify::new()),
            activity_notify: Arc::new(Notify::new()),
            capabilities_load: OnceCell::new(),
            capabilities_write: tokio::sync::Mutex::new(()),
            sinks: Mutex::new(HashMap::new()),
        })
    }

    pub fn has_sidecar(&self) -> bool {
        self.options.is_some()
    }

    pub fn set_sink(&self, route: RouteId, sink: AdapterSink) {
        lock(&self.sinks).insert(route, sink);
    }

    pub fn route_local(&self, route: RouteId) -> RouteLocal {
        lock(&self.state).route_local.get(&route).cloned().unwrap_or_default()
    }

    pub fn set_route_volume(&self, route: RouteId, volume: f64) {
        lock(&self.state).route_local.entry(route).or_default().volume = Some(volume);
    }

    pub fn runtime(&self) -> &tokio::runtime::Handle {
        &self.runtime
    }

    pub fn set_route_spectrum(&self, route: RouteId, enabled: bool) {
        lock(&self.state).route_local.entry(route).or_default().spectrum = enabled;
    }

    pub fn set_route_eq(&self, route: RouteId, bands: Vec<EqBand>) {
        lock(&self.state).route_local.entry(route).or_default().eq_bands = Some(bands);
    }

    fn running_handle(&self) -> Option<RunningHandle> {
        match &lock(&self.state).lifecycle {
            Lifecycle::Running(handle) => Some(handle.clone()),
            _ => None,
        }
    }

    pub fn is_running(&self) -> bool {
        self.running_handle().is_some()
    }

    fn generation_running(&self, generation: u64) -> bool {
        matches!(&lock(&self.state).lifecycle, Lifecycle::Running(handle) if handle.generation == generation)
    }

    pub async fn call_route(
        self: &Arc<Self>,
        route: RouteId,
        method: &'static str,
        params: Value,
        start: StartMode,
        user_request: bool,
    ) -> Result<Value> {
        self.call_wire(Some(route), method, params, start, user_request).await
    }

    pub async fn call_host(self: &Arc<Self>, method: &'static str, start: StartMode, user_request: bool) -> Result<Value> {
        self.call_wire(None, method, Value::Object(serde_json::Map::new()), start, user_request).await
    }

    async fn call_wire(
        self: &Arc<Self>,
        route: Option<RouteId>,
        method: &'static str,
        params: Value,
        start: StartMode,
        user_request: bool,
    ) -> Result<Value> {
        // Ends with the call, also when the caller gives up on it.
        struct Activity<'a>(&'a HostInner);
        impl Drop for Activity<'_> {
            fn drop(&mut self) {
                self.0.end_user_activity();
            }
        }
        let _activity = user_request.then(|| {
            self.begin_user_activity();
            Activity(self)
        });
        self.call_wire_inner(route, method, params, start).await
    }

    async fn call_wire_inner(
        self: &Arc<Self>,
        route: Option<RouteId>,
        method: &'static str,
        params: Value,
        start: StartMode,
    ) -> Result<Value> {
        let handle = match start {
            StartMode::Start => self.ensure_running().await?,
            StartMode::IfRunning => match self.running_handle() {
                Some(handle) => handle,
                None => return Err(CadenceError::new("DRM provider sidecar is not running")),
            },
        };
        let generation = handle.generation;
        let (id, receiver) = {
            let mut state = lock(&self.state);
            if state.shutting_down {
                return Err(CadenceError::fatal("DRM provider host is shut down"));
            }
            let id = state.next_request_id;
            state.next_request_id += 1;
            let (tx, rx) = oneshot::channel();
            state.pending.insert(id, tx);
            (id, rx)
        };

        let mut request = serde_json::json!({
            "id": id,
            "method": method,
            "params": params,
        });
        if let Some(route) = route {
            request["route"] = serde_json::to_value(route).map_err(|e| CadenceError::fatal(e.to_string()))?;
        }
        let mut line = serde_json::to_string(&request).map_err(|e| CadenceError::fatal(e.to_string()))?;
        line.push('\n');

        // Once it starts, a line is written whole, also when the caller gives up on the call: half a
        // line would garble the next one.
        let stdin = handle.stdin.clone();
        let write = timeout(WRITE_TIMEOUT, async move {
            let mut stdin = stdin.lock_owned().await;
            tokio::spawn(async move { stdin.write_all(line.as_bytes()).await }).await
        })
        .await;
        if !matches!(write, Ok(Ok(Ok(())))) {
            self.remove_pending(id);
            self.note_transport_failure(generation);
            return Err(CadenceError::new("DRM provider sidecar is not accepting requests"));
        }

        // Stdin closes when the last handle goes, so a waiting request must not hold one: the
        // sidecar would miss a shutdown until it is killed.
        drop(handle);
        let wait = timeout(scaled_timeout(self.timeout_scale, method, route), receiver).await;
        match wait {
            Ok(Ok(result)) => result,
            Ok(Err(_closed)) => Err(CadenceError::new("DRM provider sidecar exited before answering")),
            Err(_elapsed) => {
                self.remove_pending(id);
                Err(CadenceError::new(too_slow(method)))
            }
        }
    }

    fn remove_pending(&self, id: u64) {
        lock(&self.state).pending.remove(&id);
    }

    fn begin_user_activity(&self) {
        let mut state = lock(&self.state);
        state.user_in_flight += 1;
        state.last_activity = Instant::now();
        self.activity_notify.notify_waiters();
    }

    fn end_user_activity(&self) {
        let mut state = lock(&self.state);
        state.user_in_flight = state.user_in_flight.saturating_sub(1);
        state.last_activity = Instant::now();
        self.activity_notify.notify_waiters();
    }

    pub(crate) async fn ensure_running(self: &Arc<Self>) -> Result<RunningHandle> {
        loop {
            enum Action {
                Wait,
                Backoff(Duration),
                Spawn(u64),
            }
            // Registered before the state check: notify_waiters stores no permit, so a
            // transition landing between the check and registration must still wake us.
            let notified = self.state_notify.notified();
            let action = {
                let mut state = lock(&self.state);
                if state.shutting_down {
                    return Err(CadenceError::fatal("DRM provider host is shut down"));
                }
                match &state.lifecycle {
                    Lifecycle::Running(handle) => return Ok(handle.clone()),
                    Lifecycle::Starting | Lifecycle::Stopping { .. } => Action::Wait,
                    Lifecycle::Down => {
                        if self.options.is_none() {
                            return Err(CadenceError::fatal("No Electron sidecar is available for DRM providers"));
                        }
                        if let Some(until) = state.backoff_until {
                            let remaining = until.saturating_duration_since(Instant::now());
                            if !remaining.is_zero() {
                                Action::Backoff(remaining)
                            } else {
                                state.next_generation += 1;
                                state.lifecycle = Lifecycle::Starting;
                                Action::Spawn(state.next_generation)
                            }
                        } else {
                            state.next_generation += 1;
                            state.lifecycle = Lifecycle::Starting;
                            Action::Spawn(state.next_generation)
                        }
                    }
                }
            };
            match action {
                Action::Wait => {
                    notified.await;
                }
                Action::Backoff(remaining) => {
                    tokio::time::sleep(remaining).await;
                }
                // In its own task: other callers wait for this start, so it must finish even when
                // this caller gives up.
                Action::Spawn(generation) => {
                    let host = self.clone();
                    return tokio::spawn(async move { host.spawn(generation).await })
                        .await
                        .unwrap_or_else(|_| Err(CadenceError::new("DRM provider sidecar failed to start")));
                }
            }
        }
    }

    async fn spawn(self: &Arc<Self>, generation: u64) -> Result<RunningHandle> {
        let options = match &self.options {
            Some(options) => options.clone(),
            None => return Err(CadenceError::fatal("No Electron sidecar is available for DRM providers")),
        };
        let spawned = spawn_process(&options);
        let spawned = match spawned {
            Ok(parts) => parts,
            Err(error) => {
                self.finish_start_failure(generation, &error);
                return Err(CadenceError::new(format!("could not start DRM provider sidecar: {error}")));
            }
        };
        let SpawnedProcess { child, stdin, stdout, stderr, control, control_receiver } = spawned;
        let handle = RunningHandle { generation, stdin, control };
        let shutting_down = {
            let mut state = lock(&self.state);
            state.spawned_at = Some(Instant::now());
            state.last_activity = Instant::now();
            if state.shutting_down {
                state.lifecycle = Lifecycle::Stopping { generation, intentional: true };
                true
            } else {
                state.lifecycle = Lifecycle::Running(handle.clone());
                false
            }
        };
        self.state_notify.notify_waiters();
        self.activity_notify.notify_waiters();
        self.runtime.spawn(supervise_process(self_weak(self), generation, child, control_receiver));
        self.runtime.spawn(read_stdout(self_weak(self), generation, stdout));
        self.runtime.spawn(drain_stderr(stderr));
        if shutting_down {
            let closing = handle.clone();
            self.runtime.spawn(async move {
                close_handle(closing).await;
            });
        } else {
            self.spawn_idle_monitor(generation);
        }
        Ok(handle)
    }

    fn finish_start_failure(&self, generation: u64, error: &io::Error) {
        let mut state = lock(&self.state);
        if matches!(state.lifecycle, Lifecycle::Starting) {
            state.lifecycle = Lifecycle::Down;
        }
        state.consecutive_failures = state.consecutive_failures.saturating_add(1);
        state.backoff_until = Some(Instant::now() + backoff_for(state.consecutive_failures));
        log::debug!("sidecar generation {generation} failed to spawn: {error}");
        self.state_notify.notify_waiters();
    }

    fn note_transport_failure(self: &Arc<Self>, generation: u64) {
        let handle = {
            let mut state = lock(&self.state);
            match &state.lifecycle {
                Lifecycle::Running(handle) if handle.generation == generation => {
                    let handle = handle.clone();
                    state.lifecycle = Lifecycle::Stopping { generation, intentional: false };
                    Some(handle)
                }
                _ => None,
            }
        };
        if let Some(handle) = handle {
            self.state_notify.notify_waiters();
            let inner = self_weak(self);
            self.runtime.spawn(async move {
                close_handle(handle).await;
                drop(inner);
            });
        }
    }

    fn handle_line(self: &Arc<Self>, generation: u64, line: String) {
        if !self.generation_current(generation) {
            return;
        }
        let value = match serde_json::from_str::<Value>(&line) {
            Ok(value) => value,
            Err(error) => {
                log::debug!("discarding malformed sidecar line: {error}");
                return;
            }
        };
        if value.get("event").is_some() {
            match serde_json::from_value::<EventEnvelope>(value) {
                Ok(envelope) => self.handle_adapter_event(envelope.event.route, envelope.event.data),
                Err(error) => log::debug!("discarding malformed sidecar event: {error}"),
            }
            return;
        }
        match serde_json::from_value::<ResponseWire>(value) {
            Ok(response) => {
                let sender = lock(&self.state).pending.remove(&response.id);
                if let Some(sender) = sender {
                    let result = match response.error {
                        Some(error) => Err(CadenceError { message: error.message, code: error.code, retriable: error.retriable }),
                        None => Ok(response.value.unwrap_or(Value::Null)),
                    };
                    let _ = sender.send(result);
                }
            }
            Err(error) => log::debug!("discarding malformed sidecar response: {error}"),
        }
    }

    fn generation_current(&self, generation: u64) -> bool {
        match &lock(&self.state).lifecycle {
            Lifecycle::Running(handle) => handle.generation == generation,
            Lifecycle::Stopping { generation: current, .. } => *current == generation,
            _ => false,
        }
    }

    fn handle_adapter_event(self: &Arc<Self>, route: RouteId, event: AdapterEvent) {
        self.note_playback_event(route, &event);
        if matches!(event, AdapterEvent::CapabilitiesChanged) {
            let inner = self_weak(self);
            self.runtime.spawn(async move {
                let Some(inner) = inner.upgrade() else { return };
                let refreshed = inner
                    .call_route(route, "capabilities", Value::Object(serde_json::Map::new()), StartMode::IfRunning, false)
                    .await
                    .and_then(|value| serde_json::from_value::<RouteCapabilities>(value).map_err(|e| invalid_response("capabilities", e)));
                if let Ok(capabilities) = refreshed {
                    inner.store_capabilities(route, capabilities).await;
                    inner.emit(route, AdapterEvent::CapabilitiesChanged);
                }
            });
            return;
        }
        self.emit(route, event);
    }

    fn emit(&self, route: RouteId, event: AdapterEvent) {
        let sink = lock(&self.sinks).get(&route).cloned();
        if let Some(sink) = sink {
            sink(event);
        }
    }

    fn note_playback_event(&self, route: RouteId, event: &AdapterEvent) {
        let mut state = lock(&self.state);
        let presence = state.playback.entry(route).or_default();
        match event {
            AdapterEvent::Started { .. } => {
                presence.active = true;
                presence.playing = true;
            }
            AdapterEvent::Position { .. } => {
                presence.active = true;
            }
            AdapterEvent::State { status, .. } => match status {
                PlaybackStatus::Playing | PlaybackStatus::Buffering | PlaybackStatus::Loading => {
                    presence.active = true;
                    presence.playing = true;
                }
                PlaybackStatus::Paused => {
                    presence.active = true;
                    presence.playing = false;
                }
                PlaybackStatus::Stopped | PlaybackStatus::Error => {
                    presence.active = false;
                    presence.playing = false;
                }
            },
            AdapterEvent::Ended { continues, gapless, .. } => {
                let seamless = continues.unwrap_or(false) || gapless.unwrap_or(false);
                presence.active = seamless;
                presence.playing = seamless;
            }
            AdapterEvent::Stopped { .. } => {
                presence.active = false;
                presence.playing = false;
            }
            AdapterEvent::Fft(_) | AdapterEvent::QueueChanged { .. } | AdapterEvent::Error { .. } | AdapterEvent::CapabilitiesChanged => {}
        }
        if !presence.active && !presence.playing {
            state.playback.remove(&route);
        }
        self.activity_notify.notify_waiters();
    }

    fn handle_exit(&self, generation: u64, status: String) {
        let (pending, playing_routes, changed, intentional) = {
            let mut state = lock(&self.state);
            let intentional = match &state.lifecycle {
                Lifecycle::Stopping { generation: current, intentional } if *current == generation => *intentional,
                Lifecycle::Running(handle) if handle.generation == generation => false,
                _ => return,
            };
            let playing_routes =
                state.playback.iter().filter_map(|(route, presence)| presence.playing.then_some(*route)).collect::<Vec<_>>();
            state.playback.clear();
            state.lifecycle = Lifecycle::Down;
            if intentional {
                state.consecutive_failures = 0;
                state.backoff_until = None;
            } else {
                // A process that survived a while is a healthy generation that eventually died;
                // its replacement starts fast. Only rapid crash loops escalate the backoff.
                let long_lived = state.spawned_at.is_some_and(|at| at.elapsed() > Duration::from_secs(60));
                state.consecutive_failures = if long_lived { 1 } else { state.consecutive_failures.saturating_add(1) };
                state.backoff_until = Some(Instant::now() + backoff_for(state.consecutive_failures));
            }
            state.spawned_at = None;
            let pending = std::mem::take(&mut state.pending);
            // A sign-in window and an ad go with the process.
            let mut changed = Vec::new();
            for (route, capabilities) in state.capabilities.iter_mut() {
                let signing_in = std::mem::take(&mut capabilities.signing_in);
                if std::mem::take(&mut capabilities.ad_playing) || signing_in {
                    changed.push(*route);
                }
            }
            (pending, playing_routes, changed, intentional)
        };
        self.state_notify.notify_waiters();
        self.activity_notify.notify_waiters();
        let error = CadenceError::new(if intentional { "DRM provider sidecar exited" } else { "DRM provider sidecar exited unexpectedly" });
        for (_, sender) in pending {
            let _ = sender.send(Err(error.clone()));
        }
        for route in changed {
            self.emit(route, AdapterEvent::CapabilitiesChanged);
        }
        if !intentional {
            log::debug!("sidecar generation {generation} exited unexpectedly: {status}");
            for route in playing_routes {
                self.emit(
                    route,
                    AdapterEvent::Error { message: "DRM provider sidecar exited unexpectedly".into(), retriable: true, code: None },
                );
            }
        }
    }

    pub async fn capabilities(self: &Arc<Self>, route: RouteId) -> RouteCapabilities {
        self.load_capabilities().await;
        if !self.has_sidecar() {
            return RouteCapabilities::unavailable(
                route,
                "No Electron sidecar is available: set CADENCE_SIDECAR_ELECTRON and CADENCE_SIDECAR_SCRIPT, or package the DRM sidecar.",
            );
        }
        if self.is_running() {
            let live = self
                .call_route(route, "capabilities", Value::Object(serde_json::Map::new()), StartMode::IfRunning, true)
                .await
                .and_then(|value| serde_json::from_value::<RouteCapabilities>(value).map_err(|e| invalid_response("capabilities", e)));
            if let Ok(capabilities) = live {
                self.store_capabilities(route, capabilities.clone()).await;
                return capabilities;
            }
        }
        lock(&self.state).capabilities.get(&route).cloned().unwrap_or_else(|| initial_capabilities(route))
    }

    async fn load_capabilities(&self) {
        self.capabilities_load
            .get_or_init(|| async {
                let Some(options) = &self.options else { return };
                let path = options.user_data.join(CAPABILITIES_FILE);
                let Ok(bytes) = tokio::fs::read(path).await else { return };
                let Ok(file) = serde_json::from_slice::<CapabilitiesFile>(&bytes) else { return };
                if file.version != 1 {
                    return;
                }
                let mut state = lock(&self.state);
                for (route, mut capabilities) in file.routes {
                    // Its window and its ad went with the process that had them.
                    capabilities.signing_in = false;
                    capabilities.ad_playing = false;
                    state.capabilities.entry(route).or_insert(capabilities);
                }
            })
            .await;
    }

    async fn store_capabilities(&self, route: RouteId, capabilities: RouteCapabilities) {
        let user_data = {
            let mut state = lock(&self.state);
            state.capabilities.insert(route, capabilities);
            self.options.as_ref().map(|o| o.user_data.clone())
        };
        let Some(user_data) = user_data else { return };
        let _write_guard = self.capabilities_write.lock().await;
        let snapshot = lock(&self.state).capabilities.clone();
        let file = CapabilitiesFile { version: 1, routes: snapshot };
        let Ok(bytes) = serde_json::to_vec_pretty(&file) else { return };
        let final_path = user_data.join(CAPABILITIES_FILE);
        let temp_path = user_data.join(format!("{CAPABILITIES_FILE}.tmp"));
        if tokio::fs::create_dir_all(&user_data).await.is_err() {
            return;
        }
        if tokio::fs::write(&temp_path, bytes).await.is_err() {
            return;
        }
        let _ = tokio::fs::rename(temp_path, final_path).await;
    }

    pub async fn host_status(self: &Arc<Self>) -> Result<Value> {
        timeout(STATUS_TIMEOUT, self.call_host("host.status", StartMode::IfRunning, false))
            .await
            .map_err(|_| CadenceError::new("sidecar status timed out"))?
    }

    fn idle_candidate(&self, generation: u64) -> Option<Duration> {
        let state = lock(&self.state);
        match &state.lifecycle {
            Lifecycle::Running(handle) if handle.generation == generation => {}
            _ => return None,
        }
        if state.user_in_flight != 0 || state.playback.values().any(|presence| presence.active) {
            return None;
        }
        Some(state.last_activity.elapsed())
    }

    fn begin_idle_stop(&self, generation: u64) -> Option<RunningHandle> {
        let mut state = lock(&self.state);
        if state.user_in_flight != 0 || state.playback.values().any(|presence| presence.active) {
            return None;
        }
        match &state.lifecycle {
            Lifecycle::Running(handle) if handle.generation == generation => {
                let handle = handle.clone();
                state.lifecycle = Lifecycle::Stopping { generation, intentional: true };
                Some(handle)
            }
            _ => None,
        }
    }

    fn spawn_idle_monitor(self: &Arc<Self>, generation: u64) {
        let idle_exit = self.options.as_ref().map(|o| o.idle_exit).unwrap_or(Duration::from_secs(300));
        let inner = self_weak(self);
        self.runtime.spawn(async move {
            loop {
                let Some(host) = inner.upgrade() else { return };
                if !host.generation_running(generation) {
                    return;
                }
                // Registered before the eligibility check for the same lost-wake reason as
                // ensure_running; every playback/activity transition notifies after mutating.
                let notify = host.activity_notify.clone();
                let notified = notify.notified();
                match host.idle_candidate(generation) {
                    None => {
                        drop(host);
                        notified.await;
                    }
                    Some(elapsed) if elapsed < idle_exit => {
                        let remaining = idle_exit - elapsed;
                        drop(host);
                        tokio::select! {
                            _ = notified => {}
                            _ = tokio::time::sleep(remaining) => {}
                        }
                    }
                    Some(_) => {
                        let open_sign_in = match host.host_status().await {
                            Ok(status) => status.get("openSignIn").and_then(Value::as_bool).unwrap_or(false),
                            Err(_) => false,
                        };
                        if open_sign_in {
                            host.note_idle_blocked();
                            continue;
                        }
                        let handle = host.begin_idle_stop(generation);
                        if let Some(handle) = handle {
                            host.state_notify.notify_waiters();
                            close_handle(handle).await;
                        }
                        return;
                    }
                }
            }
        });
    }

    fn note_idle_blocked(&self) {
        lock(&self.state).last_activity = Instant::now();
        self.activity_notify.notify_waiters();
    }

    pub fn shutdown(self: &Arc<Self>) {
        let handle = {
            let mut state = lock(&self.state);
            if state.shutting_down {
                return;
            }
            state.shutting_down = true;
            match &state.lifecycle {
                Lifecycle::Running(handle) => {
                    let handle = handle.clone();
                    state.lifecycle = Lifecycle::Stopping { generation: handle.generation, intentional: true };
                    Some(handle)
                }
                _ => None,
            }
        };
        self.state_notify.notify_waiters();
        self.activity_notify.notify_waiters();
        if let Some(handle) = handle {
            self.runtime.spawn(async move {
                close_handle(handle).await;
            });
        }
    }
}

fn self_weak(inner: &Arc<HostInner>) -> Weak<HostInner> {
    Arc::downgrade(inner)
}

fn backoff_for(failures: u32) -> Duration {
    let shift = failures.saturating_sub(1).min(4);
    Duration::from_millis(250 * (1_u64 << shift)).min(Duration::from_secs(5))
}

fn invalid_response(method: &str, error: serde_json::Error) -> CadenceError {
    CadenceError::new(format!("sidecar returned an invalid {method} response: {error}"))
}

pub(crate) fn timeout_for(method: &str, route: Option<RouteId>) -> Duration {
    match method {
        "capabilities" => Duration::from_secs(10),
        "prepare" => Duration::from_secs(15),
        "play" => Duration::from_secs(20),
        "stop" => Duration::from_secs(8),
        "search" | "catalog" => Duration::from_secs(30),
        "host.status" | "host.memory" => STATUS_TIMEOUT,
        _ if route.is_some() => Duration::from_secs(10),
        _ => Duration::from_secs(10),
    }
}

fn scaled_timeout(scale: f64, method: &str, route: Option<RouteId>) -> Duration {
    timeout_for(method, route).mul_f64(scale)
}

/// For the listener, who sees it in a notice that names the service.
fn too_slow(method: &str) -> String {
    let to = match method {
        "prepare" => "get ready",
        "play" => "start the song",
        "pause" => "pause",
        "resume" => "play on",
        "stop" => "stop",
        "seek" => "get to that part of the song",
        "setVolume" => "change the volume",
        "setEq" => "change the equalizer",
        "signIn" => "sign in",
        "signOut" => "sign out",
        "search" => "search",
        _ => "answer",
    };
    format!("It took too long to {to}.")
}

#[derive(Deserialize)]
struct ResponseWire {
    id: u64,
    value: Option<Value>,
    error: Option<ErrorWire>,
}

#[derive(Deserialize)]
struct ErrorWire {
    message: String,
    code: Option<String>,
    retriable: bool,
}

#[derive(Deserialize)]
struct EventEnvelope {
    event: EventWire,
}

#[derive(Deserialize)]
struct EventWire {
    route: RouteId,
    data: AdapterEvent,
}

#[derive(Serialize, Deserialize)]
struct CapabilitiesFile {
    version: u32,
    routes: HashMap<RouteId, RouteCapabilities>,
}

struct SpawnedProcess {
    child: Child,
    stdin: Arc<tokio::sync::Mutex<ChildStdin>>,
    stdout: tokio::process::ChildStdout,
    stderr: tokio::process::ChildStderr,
    control: mpsc::UnboundedSender<Control>,
    control_receiver: mpsc::UnboundedReceiver<Control>,
}

fn spawn_process(options: &SidecarOptions) -> io::Result<SpawnedProcess> {
    let mut command = Command::new(&options.electron);
    if cfg!(target_os = "macos") {
        let tmp = options.user_data.join(BROWSER_TMP);
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp)?;
        // Chromium ignores TMPDIR on macOS and reads this instead.
        command.env("MAC_CHROMIUM_TMPDIR", tmp);
    }
    command
        .arg(&options.script)
        .arg(format!("--cadence-user-data={}", options.user_data.display()))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_remove("ELECTRON_RUN_AS_NODE")
        .kill_on_drop(true);
    for (key, value) in &options.env {
        command.env(key, value);
    }
    let mut child = command.spawn()?;
    let Some(stdin) = child.stdin.take() else {
        let _ = child.start_kill();
        return Err(io::Error::new(io::ErrorKind::BrokenPipe, "sidecar stdin could not be opened"));
    };
    let Some(stdout) = child.stdout.take() else {
        let _ = child.start_kill();
        return Err(io::Error::new(io::ErrorKind::BrokenPipe, "sidecar stdout could not be opened"));
    };
    let Some(stderr) = child.stderr.take() else {
        let _ = child.start_kill();
        return Err(io::Error::new(io::ErrorKind::BrokenPipe, "sidecar stderr could not be opened"));
    };
    let (control, control_receiver) = mpsc::unbounded_channel();
    Ok(SpawnedProcess { child, stdin: Arc::new(tokio::sync::Mutex::new(stdin)), stdout, stderr, control, control_receiver })
}

async fn supervise_process(inner: Weak<HostInner>, generation: u64, mut child: Child, mut control: mpsc::UnboundedReceiver<Control>) {
    let status = tokio::select! {
        status = child.wait() => status.map(|s| s.to_string()).unwrap_or_else(|e| e.to_string()),
        command = control.recv() => {
            match command {
                Some(Control::Shutdown) => {
                    tokio::select! {
                        status = child.wait() => status.map(|s| s.to_string()).unwrap_or_else(|e| e.to_string()),
                        _ = tokio::time::sleep(SHUTDOWN_GRACE) => {
                            let _ = child.start_kill();
                            child.wait().await.map(|s| s.to_string()).unwrap_or_else(|e| e.to_string())
                        }
                    }
                }
                None => {
                    let _ = child.start_kill();
                    child.wait().await.map(|s| s.to_string()).unwrap_or_else(|e| e.to_string())
                }
            }
        }
    };
    if let Some(inner) = inner.upgrade() {
        if let Some(options) = &inner.options {
            let _ = std::fs::remove_dir_all(options.user_data.join(BROWSER_TMP));
        }
        inner.handle_exit(generation, status);
    }
}

async fn read_stdout(inner: Weak<HostInner>, generation: u64, stdout: tokio::process::ChildStdout) {
    let mut lines = BufReader::new(stdout).lines();
    loop {
        match lines.next_line().await {
            Ok(Some(line)) => {
                let Some(host) = inner.upgrade() else { return };
                host.handle_line(generation, line);
            }
            Ok(None) | Err(_) => return,
        }
    }
}

async fn drain_stderr(stderr: tokio::process::ChildStderr) {
    let mut lines = BufReader::new(stderr).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        log::debug!("[cadence-sidecar] {line}");
    }
}

async fn close_handle(handle: RunningHandle) {
    {
        let mut stdin = handle.stdin.lock().await;
        let _ = stdin.shutdown().await;
    }
    let _ = handle.control.send(Control::Shutdown);
}

fn base_capabilities(route: RouteId, state: RouteState, state_detail: Option<&str>) -> RouteCapabilities {
    RouteCapabilities {
        route,
        state,
        state_detail: state_detail.map(str::to_string),
        playback: PlaybackCapabilities {
            engine: PlaybackEngine::ProviderEngine,
            can_play: true,
            can_pause: true,
            can_seek: true,
            can_next_previous: true,
            gapless: Tri::Unknown,
            exclusive_output: Tri::No,
        },
        audio: cadence_protocol::AudioCapabilities {
            pcm_access: Tri::Unknown,
            eq: Tri::Unknown,
            replay_gain: Tri::No,
            quality_ceiling: None,
        },
        visuals: VisualsCapabilities { kind: VisualsKind::Ambient },
        can_sign_out: false,
        account_id: None,
        signing_in: false,
        ad_playing: false,
        notes: Vec::new(),
    }
}

fn initial_capabilities(route: RouteId) -> RouteCapabilities {
    match route {
        RouteId::AppleMusickit => {
            base_capabilities(route, RouteState::Unauthenticated, Some("Session not loaded yet — it activates on first use."))
        }
        RouteId::YoutubeMusic => {
            let mut caps = base_capabilities(
                route,
                RouteState::Unauthenticated,
                Some("Search and play without an account, or sign in for your library."),
            );
            caps.audio.quality_ceiling = Some("provider-selected opus (~256kbps typical)".into());
            caps.notes = vec![
                "Playback runs the real music.youtube.com player in a hidden view.".into(),
                "Per-track navigation prefers the correct song and accepts a gap.".into(),
                "PCM/EQ access varies by media and runtime — not established.".into(),
            ];
            caps
        }
        RouteId::SpotifyWeb => {
            let mut caps = base_capabilities(
                route,
                RouteState::Unavailable,
                Some("The Spotify web player is not available in this version of Cadence. Spotify Connect plays Spotify instead."),
            );
            caps.playback.can_play = false;
            caps.audio.pcm_access = Tri::No;
            caps.audio.eq = Tri::No;
            caps.audio.quality_ceiling = Some("AAC 128/256kbps".into());
            caps.notes = vec![
                "Fallback for when librespot cannot obtain an audio key.".into(),
                "Needs a signed build of Cadence to play protected songs.".into(),
            ];
            caps
        }
        _ => RouteCapabilities::unavailable(route, "Route is not hosted by the DRM sidecar"),
    }
}
