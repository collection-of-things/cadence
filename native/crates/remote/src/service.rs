use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use cadence_protocol::{
    CadenceError, CoordinatorEvent, PlaybackCommand, PlaybackSnapshot, PlaybackStatus, QueueItem, QueueState, RemoteActiveOutput,
    RemoteOutputReport, RemotePairing, RemotePhoneCommand, RemoteServerMessage, RemoteServerState, RemoteStatus, Result, now_ms,
};
use parking_lot::Mutex;
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use crate::devices::RemoteDevices;
use crate::mdns::MdnsAdvertisement;
use crate::util::{build_pair_link, project_output_position, qr_svg, remote_artwork_path, to_phone_command};
use crate::{AdvertiseMode, AdvertiseRequest, REMOTE_PROTOCOL_VERSION, RemoteConfig, RemoteHost};

const HEARTBEAT_MS: u64 = 15_000;
const ADDRESS_REFRESH_MS: u64 = 10_000;
const RECLAIM_START_TIMEOUT_MS: u64 = 8_000;
const STOPPING_GRACE_MS: f64 = 5_000.0;
pub(crate) const OUTBOUND_QUEUE_MESSAGES: usize = 64;

#[derive(Debug)]
pub(crate) enum Outbound {
    Text(String),
    Close { code: u16, reason: String },
}

pub(crate) struct Client {
    pub device_id: String,
    pub tx: mpsc::Sender<Outbound>,
    pub close: watch::Sender<bool>,
}

pub(crate) struct ClientParts {
    pub id: u64,
    pub outbound: mpsc::Receiver<Outbound>,
    pub close: watch::Receiver<bool>,
}

enum ActiveAdvertisement {
    Mdns(MdnsAdvertisement),
    Hook(Option<Box<dyn FnOnce() + Send + 'static>>),
}

impl ActiveAdvertisement {
    fn stop_blocking(self) {
        match self {
            Self::Mdns(advertisement) => advertisement.stop_blocking(),
            Self::Hook(mut stop) => {
                if let Some(stop) = stop.take() {
                    stop();
                }
            }
        }
    }
}

struct Running {
    shutdown: oneshot::Sender<()>,
    stop_watch: watch::Sender<bool>,
    server_task: JoinHandle<()>,
    address_task: JoinHandle<()>,
    advertisement: Option<ActiveAdvertisement>,
}

struct ReclaimWaiter {
    queue_id: Arc<str>,
    tx: oneshot::Sender<bool>,
}

type StatusListener = Arc<dyn Fn(RemoteStatus) + Send + Sync>;

pub(crate) struct ServiceState {
    server: RemoteServerState,
    pairing: Option<RemotePairing>,
    pairing_task: Option<JoinHandle<()>>,
    clients: HashMap<u64, Client>,
    active_output: Option<RemoteActiveOutput>,
    pending_handoffs: HashSet<String>,
    stopping: HashMap<String, f64>,
    reclaiming: bool,
    last_local_status: Option<PlaybackStatus>,
    running: Option<Running>,
    listeners: Vec<StatusListener>,
    reclaim_waiters: Vec<ReclaimWaiter>,
}

impl Default for ServiceState {
    fn default() -> Self {
        Self {
            server: RemoteServerState::Off,
            pairing: None,
            pairing_task: None,
            clients: HashMap::new(),
            active_output: None,
            pending_handoffs: HashSet::new(),
            stopping: HashMap::new(),
            reclaiming: false,
            last_local_status: None,
            running: None,
            listeners: Vec::new(),
            reclaim_waiters: Vec::new(),
        }
    }
}

pub(crate) struct ServiceInner {
    pub host: Arc<dyn RemoteHost>,
    pub devices: Arc<RemoteDevices>,
    pub runtime: tokio::runtime::Handle,
    pub host_name: String,
    pub app_version: String,
    pub config: RemoteConfig,
    pub state: Mutex<ServiceState>,
    /// Serialises start and stop, so two quick toggles cannot bind two listeners.
    lifecycle: tokio::sync::Mutex<()>,
    next_client: AtomicU64,
}

impl ServiceInner {
    pub(crate) fn new(
        host: Arc<dyn RemoteHost>,
        devices: Arc<RemoteDevices>,
        runtime: tokio::runtime::Handle,
        host_name: String,
        app_version: String,
        config: RemoteConfig,
    ) -> Self {
        Self {
            host,
            devices,
            runtime,
            host_name,
            app_version,
            config,
            state: Mutex::new(ServiceState::default()),
            lifecycle: tokio::sync::Mutex::new(()),
            next_client: AtomicU64::new(1),
        }
    }

    pub(crate) fn host_info(&self) -> cadence_protocol::RemoteHostInfo {
        cadence_protocol::RemoteHostInfo {
            app: "cadence".into(),
            protocol: REMOTE_PROTOCOL_VERSION,
            host_id: self.devices.host_id(),
            name: self.host_name.clone(),
            version: self.app_version.clone(),
        }
    }

    pub(crate) fn status(&self) -> RemoteStatus {
        let (server, pairing, active_output, online) = {
            let state = self.state.lock();
            (
                state.server.clone(),
                state.pairing.clone(),
                state.active_output.clone(),
                state.clients.values().map(|c| c.device_id.clone()).collect::<HashSet<_>>(),
            )
        };
        RemoteStatus { enabled: self.devices.enabled(), server, devices: self.devices.list(&online), pairing, active_output }
    }

    pub(crate) fn subscribe(&self, listener: StatusListener) {
        self.state.lock().listeners.push(listener);
    }

    pub(crate) fn emit_status(&self) {
        let status = self.status();
        let listeners = self.state.lock().listeners.clone();
        for listener in listeners {
            listener(status.clone());
        }
    }

    // --- lifecycle -----------------------------------------------------------------

    pub(crate) async fn start(self: &Arc<Self>) {
        let _lifecycle = self.lifecycle.lock().await;
        if self.state.lock().running.is_some() {
            return;
        }
        self.set_server_state(RemoteServerState::Starting);

        let wanted_port = self.devices.port();
        let bind = SocketAddr::new(self.config.bind_host, wanted_port);
        let listener = match TcpListener::bind(bind).await {
            Ok(listener) => listener,
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => match TcpListener::bind(SocketAddr::new(self.config.bind_host, 0)).await
            {
                Ok(listener) => listener,
                Err(fallback) => {
                    self.set_server_state(RemoteServerState::Error { message: fallback.to_string() });
                    return;
                }
            },
            Err(e) => {
                self.set_server_state(RemoteServerState::Error { message: e.to_string() });
                return;
            }
        };
        let port = match listener.local_addr() {
            Ok(addr) => addr.port(),
            Err(e) => {
                self.set_server_state(RemoteServerState::Error { message: e.to_string() });
                return;
            }
        };
        if port != wanted_port {
            let _ = self.devices.set_port(port);
        }

        let (shutdown, shutdown_rx) = oneshot::channel::<()>();
        let (stop_watch, stop_rx) = watch::channel(false);
        let app = crate::http::router(crate::http::AppState { service: self.clone(), stop: stop_rx.clone() });
        let limits = self.config.limits;
        let server_runtime = self.runtime.clone();
        let server_task = server_runtime.spawn(async move {
            crate::serve::serve(listener, app, limits, shutdown_rx).await;
        });

        let address_task = {
            let inner = self.clone();
            let mut stop = stop_rx.clone();
            self.runtime.spawn(async move {
                let start = tokio::time::Instant::now() + Duration::from_millis(ADDRESS_REFRESH_MS);
                let mut interval = tokio::time::interval_at(start, Duration::from_millis(ADDRESS_REFRESH_MS));
                loop {
                    tokio::select! {
                        _ = interval.tick() => inner.refresh_addresses().await,
                        _ = stop.changed() => break,
                    }
                }
            })
        };

        let advertisement = match &self.config.advertise {
            AdvertiseMode::Disabled => None,
            AdvertiseMode::Mdns => MdnsAdvertisement::start(port, &self.devices.host_id(), &self.host_name).map(ActiveAdvertisement::Mdns),
            AdvertiseMode::Hook(hook) => {
                let stop = hook(AdvertiseRequest { port, host_id: self.devices.host_id(), name: self.host_name.clone() });
                Some(ActiveAdvertisement::Hook(Some(stop)))
            }
        };

        {
            let mut state = self.state.lock();
            state.running = Some(Running { shutdown, stop_watch, server_task, address_task, advertisement });
            state.server = RemoteServerState::On { port, addresses: self.list_addresses() };
            state.last_local_status = Some(self.host.snapshot().status);
        }
        self.emit_status();
    }

    fn set_server_state(&self, server: RemoteServerState) {
        self.state.lock().server = server;
        self.emit_status();
    }

    fn list_addresses(&self) -> Vec<String> {
        self.config.list_addresses.as_ref().map_or_else(crate::util::lan_addresses, |list| list())
    }

    async fn refresh_addresses(self: &Arc<Self>) {
        let (port, old, pairing_code) = {
            let state = self.state.lock();
            let RemoteServerState::On { port, addresses } = &state.server else { return };
            (*port, addresses.clone(), state.pairing.as_ref().map(|p| p.code.clone()))
        };
        let addresses = self.list_addresses();
        if addresses == old {
            return;
        }
        let pairing = pairing_code.map(|code| {
            let link = build_pair_link(&addresses, port, &code, &self.host_name);
            qr_svg(&link).map(|qr_svg| (code, link, qr_svg))
        });
        {
            let mut state = self.state.lock();
            let RemoteServerState::On { addresses: current, .. } = &mut state.server else { return };
            *current = addresses.clone();
            if let Some(Ok((code, link, qr))) = pairing
                && state.pairing.as_ref().is_some_and(|p| p.code == code)
                && let Some(existing) = state.pairing.as_mut()
            {
                existing.link = link;
                existing.qr_svg = qr;
            }
        }
        self.emit_status();
    }

    fn begin_stop(&self) -> (Option<Running>, Vec<Client>) {
        let (running, clients, waiters) = {
            let mut state = self.state.lock();
            self.devices.close_pairing();
            clear_pairing_locked(&mut state);
            state.active_output = None;
            state.pending_handoffs.clear();
            state.stopping.clear();
            state.reclaiming = false;
            state.last_local_status = None;
            let waiters = state.reclaim_waiters.drain(..).map(|w| w.tx).collect::<Vec<_>>();
            let clients = state.clients.drain().map(|(_, c)| c).collect::<Vec<_>>();
            let running = state.running.take();
            state.server = RemoteServerState::Off;
            (running, clients, waiters)
        };
        for client in &clients {
            let _ = client.close.send(true);
        }
        for waiter in waiters {
            let _ = waiter.send(false);
        }
        if let Some(running) = &running {
            let _ = running.stop_watch.send(true);
        }
        (running, clients)
    }

    pub(crate) async fn stop(self: &Arc<Self>) {
        let _lifecycle = self.lifecycle.lock().await;
        let (running, ..) = self.begin_stop();
        if let Some(running) = running {
            running.address_task.abort();
            let _ = running.shutdown.send(());
            if let Some(advertisement) = running.advertisement {
                let _ = self.runtime.spawn_blocking(move || advertisement.stop_blocking()).await;
            }
            let mut server_task = running.server_task;
            if tokio::time::timeout(Duration::from_secs(1), &mut server_task).await.is_err() {
                // A stuck keep-alive connection must not keep the accept task or listener alive.
                server_task.abort();
            }
        }
        self.emit_status();
    }

    pub(crate) fn shutdown(&self) {
        let (running, ..) = self.begin_stop();
        self.state.lock().listeners.clear();
        if let Some(running) = running {
            running.address_task.abort();
            running.server_task.abort();
            let _ = running.shutdown.send(());
            if let Some(advertisement) = running.advertisement {
                advertisement.stop_blocking();
            }
        }
        self.emit_status();
    }

    // --- pairing -------------------------------------------------------------------

    pub(crate) fn start_pairing(self: &Arc<Self>) -> Result<RemoteStatus> {
        let (port, addresses) = {
            let state = self.state.lock();
            match &state.server {
                RemoteServerState::On { port, addresses } => (*port, addresses.clone()),
                _ => return Err(CadenceError::new("Turn on phone sync before pairing.")),
            }
        };
        let (code, expires_at_ms) = self.devices.open_pairing().map_err(|e| CadenceError::new(e.to_string()))?;
        let link = build_pair_link(&addresses, port, &code, &self.host_name);
        let qr = qr_svg(&link).map_err(CadenceError::new)?;
        let pairing = RemotePairing { code: code.clone(), expires_at_ms, link, qr_svg: qr };
        let delay = Duration::from_millis((expires_at_ms - now_ms()).max(0.0) as u64);
        let inner = self.clone();
        let expiry_code = code;
        let task = self.runtime.spawn(async move {
            tokio::time::sleep(delay).await;
            inner.expire_pairing(&expiry_code);
        });
        {
            let mut state = self.state.lock();
            clear_pairing_locked(&mut state);
            state.pairing = Some(pairing);
            state.pairing_task = Some(task);
        }
        self.emit_status();
        Ok(self.status())
    }

    fn expire_pairing(&self, code: &str) {
        let expired = {
            let mut state = self.state.lock();
            if state.pairing.as_ref().is_some_and(|p| p.code == code) {
                state.pairing = None;
                state.pairing_task = None;
                true
            } else {
                false
            }
        };
        if expired {
            self.devices.close_pairing();
            self.emit_status();
        }
    }

    pub(crate) fn cancel_pairing(&self) -> RemoteStatus {
        self.devices.close_pairing();
        self.clear_pairing();
        self.emit_status();
        self.status()
    }

    pub(crate) fn clear_pairing(&self) {
        clear_pairing_locked(&mut self.state.lock());
    }

    pub(crate) fn pairing_closed(&self) {
        self.clear_pairing();
        self.emit_status();
    }

    // --- sockets -------------------------------------------------------------------

    pub(crate) fn register_client(&self, device_id: String) -> ClientParts {
        let id = self.next_client.fetch_add(1, Ordering::Relaxed);
        let (tx, outbound) = mpsc::channel(OUTBOUND_QUEUE_MESSAGES);
        let (close_tx, close) = watch::channel(false);
        let client = Client { device_id: device_id.clone(), tx: tx.clone(), close: close_tx };
        self.state.lock().clients.insert(id, client);
        let _ = self.devices.touch(&device_id);

        let hello = RemoteServerMessage::Hello {
            host: self.host_info(),
            device_id: device_id.clone(),
            snapshot: share_snapshot(&self.host.snapshot()),
            queue: share_queue_arc(&self.host.queue()),
            server_now_ms: now_ms(),
        };
        self.queue_message_to_client_id(id, &hello, true);
        let session = self.session_message();
        self.queue_message_to_client_id(id, &session, true);
        self.emit_status();
        ClientParts { id, outbound, close }
    }

    pub(crate) fn finish_client(&self, id: u64, device_id: &str) {
        let removed = {
            let mut state = self.state.lock();
            let removed = state.clients.remove(&id);
            if removed.is_some() && !state.clients.values().any(|c| c.device_id == device_id) {
                state.stopping.remove(device_id);
                state.pending_handoffs.remove(device_id);
                if state.active_output.as_ref().is_some_and(|active| active.device_id == device_id) {
                    set_active_output_locked(&mut state, None);
                }
            }
            removed
        };
        if let Some(removed) = removed {
            let _ = removed.close.send(true);
            let _ = self.devices.touch(device_id);
            self.emit_status();
        }
    }

    pub(crate) fn queue_message_to_client_id(&self, id: u64, msg: &RemoteServerMessage, reliable: bool) -> bool {
        let client = self.state.lock().clients.get(&id).map(|c| (c.tx.clone(), c.close.clone()));
        let Some((tx, close)) = client else { return false };
        queue_serialized(&tx, &close, msg, reliable)
    }

    fn session_message(&self) -> RemoteServerMessage {
        let state = self.state.lock();
        RemoteServerMessage::Session {
            active_device_id: state.active_output.as_ref().map(|o| o.device_id.clone()),
            active_phone_playing: state.active_output.as_ref().map(|o| o.report.playing),
            server_now_ms: now_ms(),
        }
    }

    // --- playback ownership ---------------------------------------------------------

    pub(crate) fn route_command(&self, cmd: &PlaybackCommand) -> bool {
        let mut state = self.state.lock();
        if matches!(cmd, PlaybackCommand::Stop) {
            let active_id = state.active_output.as_ref().map(|o| o.device_id.clone());
            let pending = state.pending_handoffs.iter().cloned().collect::<Vec<_>>();
            for device_id in pending {
                if Some(&device_id) != active_id.as_ref() {
                    stop_phone_locked(&mut state, &device_id);
                }
            }
            state.pending_handoffs.clear();
            return active_id.is_some_and(|device_id| stop_phone_locked(&mut state, &device_id));
        }
        let Some(active) = state.active_output.clone() else { return false };
        if !matches!(
            cmd,
            PlaybackCommand::Play { .. }
                | PlaybackCommand::Pause
                | PlaybackCommand::Resume
                | PlaybackCommand::Stop
                | PlaybackCommand::Next
                | PlaybackCommand::Previous
                | PlaybackCommand::Seek { .. }
                | PlaybackCommand::SetVolume { .. }
        ) {
            return false;
        }
        let Some(phone_cmd) = to_phone_command(cmd) else { return false };
        let msg = RemoteServerMessage::Control { command: phone_cmd.clone(), server_now_ms: now_ms() };
        if !send_to_device_locked(&mut state, &active.device_id, &msg) {
            return false;
        }
        let now = now_ms();
        let optimistic = match &phone_cmd {
            RemotePhoneCommand::Pause | RemotePhoneCommand::Resume => {
                let mut next = active.clone();
                next.report.playing = matches!(&phone_cmd, RemotePhoneCommand::Resume);
                next.report.position_ms = project_output_position(&active, now);
                next.reported_at_ms = now;
                set_active_output_locked(&mut state, Some(next));
                true
            }
            RemotePhoneCommand::Seek { position_ms } => {
                let mut next = active;
                next.report.position_ms = *position_ms;
                next.reported_at_ms = now;
                state.active_output = Some(next);
                true
            }
            _ => false,
        };
        drop(state);
        if optimistic {
            self.emit_status();
        }
        true
    }

    pub(crate) fn handoff(&self, device_id: &str) -> Result<RemoteStatus> {
        if !self.state.lock().clients.values().any(|c| c.device_id == device_id) {
            return Err(CadenceError::new("That phone is not connected. Open Cadence on it first."));
        }
        let active = self.state.lock().active_output.clone();
        let (queue_id, position_ms) = if let Some(active) = active {
            (active.report.queue_id.clone(), project_output_position(&active, now_ms()))
        } else {
            let snap = self.host.snapshot();
            let Some(current) = snap.current else {
                return Err(CadenceError::new("Nothing is playing to move to the phone."));
            };
            let elapsed = if snap.status == PlaybackStatus::Playing { (now_ms() - snap.position_at_ms).max(0.0) } else { 0.0 };
            let position = snap.position_ms + elapsed;
            let position = if snap.duration_ms > 0.0 { position.min(snap.duration_ms) } else { position };
            (current.queue_id, position)
        };
        self.send_handoff(device_id, queue_id, position_ms);
        Ok(self.status())
    }

    fn send_handoff(&self, device_id: &str, queue_id: Arc<str>, position_ms: f64) {
        let msg = RemoteServerMessage::Handoff { queue_id, position_ms, server_now_ms: now_ms() };
        let mut state = self.state.lock();
        if send_to_device_locked(&mut state, device_id, &msg) {
            state.stopping.remove(device_id);
            state.pending_handoffs.insert(device_id.to_owned());
        }
    }

    pub(crate) async fn reclaim(self: &Arc<Self>) -> Result<RemoteStatus> {
        let active = self.state.lock().active_output.clone();
        let Some(active) = active else { return Ok(self.status()) };
        let position_ms = project_output_position(&active, now_ms());
        {
            let mut state = self.state.lock();
            state.reclaiming = true;
            stop_phone_locked(&mut state, &active.device_id);
            set_active_output_locked(&mut state, None);
        }
        self.emit_status();
        let waiter = self.register_reclaim_waiter(active.report.queue_id.clone());
        let outcome = async {
            self.host.handle_command(PlaybackCommand::Play { queue_id: Some(active.report.queue_id.clone()) }).await?;
            let started = matches!(tokio::time::timeout(Duration::from_millis(RECLAIM_START_TIMEOUT_MS), waiter).await, Ok(Ok(true)));
            if started && position_ms > 1000.0 {
                self.host.handle_command(PlaybackCommand::Seek { position_ms }).await?;
            }
            Ok::<(), CadenceError>(())
        }
        .await;
        self.state.lock().reclaiming = false;
        outcome?;
        Ok(self.status())
    }

    fn register_reclaim_waiter(&self, queue_id: Arc<str>) -> oneshot::Receiver<bool> {
        let (tx, rx) = oneshot::channel();
        self.state.lock().reclaim_waiters.push(ReclaimWaiter { queue_id, tx });
        rx
    }

    pub(crate) fn output_report(self: &Arc<Self>, device_id: &str, report: RemoteOutputReport) {
        let had_no_previous = {
            let mut state = self.state.lock();
            if is_stopping_locked(&mut state, device_id) {
                return;
            }
            state.pending_handoffs.remove(device_id);
            let previous = state.active_output.clone();
            if let Some(previous) = &previous
                && previous.device_id != device_id
            {
                stop_phone_locked(&mut state, &previous.device_id);
            }
            let device_name = self.devices.device_name(device_id).unwrap_or_else(|| "Phone".into());
            let had_no_previous = previous.is_none();
            set_active_output_locked(
                &mut state,
                Some(RemoteActiveOutput { report, device_id: device_id.to_owned(), device_name, reported_at_ms: now_ms() }),
            );
            had_no_previous
        };
        self.emit_status();
        let should_pause_computer = had_no_previous && self.host.snapshot().status == PlaybackStatus::Playing;
        if should_pause_computer {
            let host = self.host.clone();
            self.runtime.spawn(async move {
                let _ = host.handle_command(PlaybackCommand::Pause).await;
            });
        }
    }

    pub(crate) fn release(&self, device_id: &str) {
        {
            let mut state = self.state.lock();
            state.stopping.remove(device_id);
            if state.active_output.as_ref().is_some_and(|active| active.device_id == device_id) {
                set_active_output_locked(&mut state, None);
            }
        }
        self.emit_status();
    }

    pub(crate) fn publish(&self, event: &CoordinatorEvent) {
        if matches!(event, CoordinatorEvent::Fft(_)) {
            return;
        }
        let (clients, waiter_results, ownership_changed) = {
            let mut state = self.state.lock();
            let mut waiter_results = Vec::new();
            let mut ownership_changed = false;
            if let CoordinatorEvent::Snapshot { snapshot } = event {
                let was_status = state.last_local_status;
                state.last_local_status = Some(snapshot.status);
                if snapshot.status == PlaybackStatus::Playing
                    && let Some(current) = &snapshot.current
                {
                    let waiters = std::mem::take(&mut state.reclaim_waiters);
                    let mut keep = Vec::with_capacity(waiters.len());
                    for waiter in waiters {
                        if waiter.queue_id == current.queue_id {
                            waiter_results.push(waiter.tx);
                        } else {
                            keep.push(waiter);
                        }
                    }
                    state.reclaim_waiters = keep;
                }
                if snapshot.status == PlaybackStatus::Playing
                    && was_status != Some(PlaybackStatus::Playing)
                    && state.active_output.is_some()
                    && !state.reclaiming
                {
                    let device_id = state.active_output.as_ref().map(|o| o.device_id.clone());
                    if let Some(device_id) = device_id {
                        stop_phone_locked(&mut state, &device_id);
                    }
                    set_active_output_locked(&mut state, None);
                    ownership_changed = true;
                }
            }
            (state.clients.values().map(|c| (c.tx.clone(), c.close.clone())).collect::<Vec<_>>(), waiter_results, ownership_changed)
        };
        if ownership_changed {
            self.emit_status();
        }
        for waiter in waiter_results {
            let _ = waiter.send(true);
        }
        if clients.is_empty() {
            return;
        }

        let shared = share_event(event);
        let msg = RemoteServerMessage::Event { event: shared, server_now_ms: now_ms() };
        let Ok(text) = serde_json::to_string(&msg) else { return };
        for (tx, _) in clients {
            // Coordinator events are lossy under backpressure. The next snapshot/queue event
            // catches the phone up, and memory stays bounded no matter how slow the TCP peer is.
            let _ = tx.try_send(Outbound::Text(text.clone()));
        }
    }

    pub(crate) fn revoke(&self, device_id: &str) -> Result<RemoteStatus> {
        self.devices.revoke(device_id).map_err(|e| CadenceError::new(e.to_string()))?;
        let clients = {
            let state = self.state.lock();
            state.clients.values().filter(|c| c.device_id == device_id).map(|c| (c.tx.clone(), c.close.clone())).collect::<Vec<_>>()
        };
        for (tx, close) in clients {
            if tx.try_send(Outbound::Close { code: 4001, reason: "device removed".into() }).is_err() {
                let _ = close.send(true);
            }
        }
        self.emit_status();
        Ok(self.status())
    }
}

fn clear_pairing_locked(state: &mut ServiceState) {
    if let Some(task) = state.pairing_task.take() {
        task.abort();
    }
    state.pairing = None;
}

fn queue_serialized(tx: &mpsc::Sender<Outbound>, close: &watch::Sender<bool>, msg: &RemoteServerMessage, reliable: bool) -> bool {
    let Ok(text) = serde_json::to_string(msg) else { return false };
    match tx.try_send(Outbound::Text(text)) {
        Ok(()) => true,
        Err(_) if reliable => {
            let _ = close.send(true);
            false
        }
        Err(_) => false,
    }
}

fn send_to_device_locked(state: &mut ServiceState, device_id: &str, msg: &RemoteServerMessage) -> bool {
    let Ok(text) = serde_json::to_string(msg) else { return false };
    let mut sent = false;
    for client in state.clients.values().filter(|c| c.device_id == device_id) {
        match client.tx.try_send(Outbound::Text(text.clone())) {
            Ok(()) => sent = true,
            Err(_) => {
                let _ = client.close.send(true);
            }
        }
    }
    sent
}

fn broadcast_locked(state: &mut ServiceState, msg: &RemoteServerMessage) {
    let Ok(text) = serde_json::to_string(msg) else { return };
    for client in state.clients.values() {
        if client.tx.try_send(Outbound::Text(text.clone())).is_err() {
            let _ = client.close.send(true);
        }
    }
}

fn stop_phone_locked(state: &mut ServiceState, device_id: &str) -> bool {
    state.pending_handoffs.remove(device_id);
    state.stopping.insert(device_id.to_owned(), now_ms() + STOPPING_GRACE_MS);
    send_to_device_locked(state, device_id, &RemoteServerMessage::Control { command: RemotePhoneCommand::Stop, server_now_ms: now_ms() })
}

fn is_stopping_locked(state: &mut ServiceState, device_id: &str) -> bool {
    let Some(until) = state.stopping.get(device_id).copied() else { return false };
    if now_ms() < until {
        return true;
    }
    state.stopping.remove(device_id);
    false
}

fn set_active_output_locked(state: &mut ServiceState, next: Option<RemoteActiveOutput>) {
    let session_changed = state.active_output.as_ref().map(|o| o.device_id.as_str()) != next.as_ref().map(|o| o.device_id.as_str())
        || state.active_output.as_ref().map(|o| o.report.playing) != next.as_ref().map(|o| o.report.playing);
    state.active_output = next;
    if session_changed {
        let msg = RemoteServerMessage::Session {
            active_device_id: state.active_output.as_ref().map(|o| o.device_id.clone()),
            active_phone_playing: state.active_output.as_ref().map(|o| o.report.playing),
            server_now_ms: now_ms(),
        };
        broadcast_locked(state, &msg);
    }
}

fn share_item(item: &QueueItem) -> QueueItem {
    let Some(artwork) = &item.track.artwork else { return item.clone() };
    if !artwork.url.starts_with("cadence-art:") {
        return item.clone();
    }
    let mut track = (*item.track).clone();
    let mut artwork = artwork.clone();
    artwork.url = remote_artwork_path(&track.id);
    track.artwork = Some(artwork);
    let mut shared = item.clone();
    shared.track = Arc::new(track);
    shared
}

fn share_snapshot(snapshot: &PlaybackSnapshot) -> PlaybackSnapshot {
    let mut shared = snapshot.clone();
    if let Some(current) = &mut shared.current {
        *current = share_item(current);
    }
    shared
}

fn share_queue(queue: &QueueState) -> QueueState {
    let mut shared = queue.clone();
    shared.items = shared.items.iter().map(share_item).collect();
    shared
}

fn share_queue_arc(queue: &Arc<QueueState>) -> Arc<QueueState> {
    Arc::new(share_queue(queue))
}

fn share_event(event: &CoordinatorEvent) -> CoordinatorEvent {
    match event {
        CoordinatorEvent::Snapshot { snapshot } => CoordinatorEvent::Snapshot { snapshot: share_snapshot(snapshot) },
        CoordinatorEvent::Queue { queue } => CoordinatorEvent::Queue { queue: share_queue_arc(queue) },
        other => other.clone(),
    }
}

pub(crate) fn heartbeat_interval() -> Duration {
    Duration::from_millis(HEARTBEAT_MS)
}
