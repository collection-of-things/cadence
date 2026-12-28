use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use cadence_protocol::{
    ArtistRef, Availability, CoordinatorEvent, PlaybackCommand, PlaybackSnapshot, PlaybackStatus, ProviderId, QueueItem, QueueOwner,
    QueueState, RemotePairResponse, RemotePhoneCommand, RemoteServerState, RepeatMode, RouteId, TrackRef, TrackSource, now_ms,
};
use cadence_remote::{CommandFuture, RemoteConfig, RemoteDeps, RemoteHost, RemoteService};
use cadence_settings::SettingsStore;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::mpsc;
use tokio_tungstenite::{connect_async, tungstenite};

fn make_track(id: &str, source: TrackSource, route: RouteId) -> Arc<TrackRef> {
    Arc::new(TrackRef {
        id: id.into(),
        route,
        provider: if route == RouteId::Local { ProviderId::Local } else { ProviderId::Spotify },
        title: id.into(),
        artists: vec![ArtistRef { name: "Field Notes".into(), provider_id: None }],
        album: None,
        duration_ms: 200_000.0,
        track_number: None,
        disc_number: None,
        year: None,
        genre: None,
        artwork: None,
        source,
        replay_gain_db: None,
        lyrics: None,
        lyrics_offset_ms: None,
        availability: Availability::Available,
        availability_detail: None,
    })
}

fn local_items() -> Vec<QueueItem> {
    vec![
        QueueItem {
            queue_id: "q1".into(),
            track: make_track("local:a", TrackSource::File { path: "/a.flac".into(), format: None }, RouteId::Local),
            origin: None,
        },
        QueueItem {
            queue_id: "q2".into(),
            track: make_track("local:b", TrackSource::File { path: "/b.flac".into(), format: None }, RouteId::Local),
            origin: None,
        },
    ]
}

type EventListener = Arc<dyn Fn(CoordinatorEvent) + Send + Sync>;

struct HandoffHost {
    commands: Mutex<Vec<PlaybackCommand>>,
    status: Mutex<PlaybackStatus>,
    current_queue_id: Mutex<String>,
    items: Mutex<Vec<QueueItem>>,
    listeners: Mutex<Vec<EventListener>>,
}

impl HandoffHost {
    fn new() -> Self {
        Self {
            commands: Mutex::new(Vec::new()),
            status: Mutex::new(PlaybackStatus::Playing),
            current_queue_id: Mutex::new("q1".into()),
            items: Mutex::new(local_items()),
            listeners: Mutex::new(Vec::new()),
        }
    }

    fn subscribe(&self, listener: EventListener) {
        self.listeners.lock().unwrap().push(listener);
    }

    fn emit(&self, event: CoordinatorEvent) {
        for listener in self.listeners.lock().unwrap().iter() {
            listener(event.clone());
        }
    }

    fn set_status(&self, status: PlaybackStatus) {
        *self.status.lock().unwrap() = status;
        self.emit(CoordinatorEvent::Snapshot { snapshot: self.snapshot() });
    }

    fn set_items(&self, items: Vec<QueueItem>) {
        *self.items.lock().unwrap() = items;
    }

    fn status_value(&self) -> PlaybackStatus {
        *self.status.lock().unwrap()
    }

    fn commands(&self) -> Vec<PlaybackCommand> {
        self.commands.lock().unwrap().clone()
    }
}

impl RemoteHost for HandoffHost {
    fn snapshot(&self) -> PlaybackSnapshot {
        let current_id = self.current_queue_id.lock().unwrap().clone();
        let current = self.items.lock().unwrap().iter().find(|item| item.queue_id.as_ref() == current_id).cloned();
        PlaybackSnapshot {
            status: self.status_value(),
            lease: None,
            current,
            position_ms: 40_000.0,
            position_at_ms: now_ms(),
            duration_ms: 200_000.0,
            volume: 1.0,
            muted: false,
            fidelity_mode: None,
            replay_gain: None,
            output: None,
            last_error: None,
        }
    }

    fn queue(&self) -> Arc<QueueState> {
        Arc::new(QueueState {
            owner: QueueOwner::Coordinator,
            items: self.items.lock().unwrap().clone(),
            current_index: 0,
            shuffle: false,
            shuffle_order: None,
            repeat: RepeatMode::Off,
        })
    }

    fn media_file(&self, _track_id: &str) -> Option<std::path::PathBuf> {
        None
    }

    fn artwork_file(&self, _track_id: &str) -> Option<std::path::PathBuf> {
        None
    }

    fn handle_command(&self, command: PlaybackCommand) -> CommandFuture {
        self.commands.lock().unwrap().push(command.clone());
        match command {
            PlaybackCommand::Pause => self.set_status(PlaybackStatus::Paused),
            PlaybackCommand::Play { queue_id } => {
                if let Some(queue_id) = queue_id {
                    *self.current_queue_id.lock().unwrap() = queue_id.to_string();
                }
                self.set_status(PlaybackStatus::Playing);
            }
            PlaybackCommand::Resume => self.set_status(PlaybackStatus::Playing),
            _ => {}
        }
        Box::pin(async { Ok(()) })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct PlayerState {
    active: bool,
    playing: bool,
    position_ms: f64,
    duration_ms: f64,
}

struct PlayerInner {
    state: PlayerState,
    calls: Vec<String>,
    queue: Vec<QueueItem>,
    index: Option<usize>,
    volume: f64,
    fail_loads: bool,
}

struct FakePlayer {
    inner: Mutex<PlayerInner>,
    listeners: Mutex<Vec<Arc<dyn Fn() + Send + Sync>>>,
}

impl FakePlayer {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(PlayerInner {
                state: PlayerState::default(),
                calls: Vec::new(),
                queue: Vec::new(),
                index: None,
                volume: 1.0,
                fail_loads: false,
            }),
            listeners: Mutex::new(Vec::new()),
        })
    }

    fn subscribe(&self, listener: Arc<dyn Fn() + Send + Sync>) {
        self.listeners.lock().unwrap().push(listener);
    }

    fn notify(&self) {
        for listener in self.listeners.lock().unwrap().iter() {
            listener();
        }
    }

    fn state(&self) -> PlayerState {
        self.inner.lock().unwrap().state
    }

    fn calls(&self) -> Vec<String> {
        self.inner.lock().unwrap().calls.clone()
    }

    fn set_fail_loads(&self, fail: bool) {
        self.inner.lock().unwrap().fail_loads = fail;
    }

    fn current(&self) -> Option<QueueItem> {
        let inner = self.inner.lock().unwrap();
        inner.index.and_then(|index| inner.queue.get(index).cloned())
    }

    fn volume(&self) -> f64 {
        self.inner.lock().unwrap().volume
    }

    fn start(&self, items: Vec<QueueItem>, index: usize, position_ms: f64) {
        let queue_id = items.get(index).map(|item| item.queue_id.to_string()).unwrap_or_default();
        {
            let mut inner = self.inner.lock().unwrap();
            inner.calls.push(format!("start:{queue_id}@{}", position_ms.round() as u64));
            inner.queue = items;
            inner.index = Some(index);
            inner.state = PlayerState { active: true, playing: false, position_ms, duration_ms: 200_000.0 };
        }
        self.notify();
    }

    fn finish_loading(&self) {
        let changed = {
            let inner = self.inner.lock().unwrap();
            !inner.fail_loads && inner.state.active && !inner.state.playing
        };
        if changed {
            self.inner.lock().unwrap().state.playing = true;
            self.notify();
        }
    }

    fn tick(&self, position_ms: f64) {
        self.inner.lock().unwrap().state.position_ms = position_ms;
        self.notify();
    }

    fn resume(&self) {
        {
            let mut inner = self.inner.lock().unwrap();
            inner.calls.push("resume".into());
            inner.state.playing = true;
        }
        self.notify();
    }

    fn pause(&self) {
        {
            let mut inner = self.inner.lock().unwrap();
            inner.calls.push("pause".into());
            inner.state.playing = false;
        }
        self.notify();
    }

    fn next(&self) {
        {
            let mut inner = self.inner.lock().unwrap();
            inner.calls.push("next".into());
            if inner.index.is_some_and(|index| index + 1 < inner.queue.len()) {
                inner.index = inner.index.map(|index| index + 1);
                inner.state.position_ms = 0.0;
                inner.state.playing = true;
            }
        }
        self.notify();
    }

    fn previous(&self) {
        self.inner.lock().unwrap().calls.push("previous".into());
    }

    fn seek(&self, position_ms: f64) {
        {
            let mut inner = self.inner.lock().unwrap();
            inner.calls.push(format!("seek:{}", position_ms.round() as u64));
            inner.state.position_ms = position_ms;
        }
        self.notify();
    }

    fn set_volume(&self, volume: f64) {
        {
            let mut inner = self.inner.lock().unwrap();
            inner.calls.push(format!("volume:{volume}"));
            inner.volume = volume;
        }
        self.notify();
    }

    fn play_queue_id(&self, queue_id: &str) -> bool {
        let index = {
            let inner = self.inner.lock().unwrap();
            inner.queue.iter().position(|item| item.queue_id.as_ref() == queue_id)
        };
        let Some(index) = index else { return false };
        {
            let mut inner = self.inner.lock().unwrap();
            inner.calls.push(format!("play:{queue_id}"));
            inner.index = Some(index);
            inner.state.position_ms = 0.0;
            inner.state.playing = true;
        }
        self.notify();
        true
    }

    fn stop(&self) {
        {
            let mut inner = self.inner.lock().unwrap();
            inner.calls.push("stop".into());
            inner.queue.clear();
            inner.index = None;
            inner.state = PlayerState { active: false, playing: false, position_ms: 0.0, duration_ms: 0.0 };
        }
        self.notify();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Connection {
    Connecting,
    Online,
    Offline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TakeOverResult {
    Started,
    Unavailable,
    Unsupported,
    Busy,
    Cancelled,
}

enum Outgoing {
    Text(String),
    Close,
}

struct PendingTakeover {
    timer: tokio::task::JoinHandle<()>,
    cancelled: Arc<AtomicBool>,
}

struct PhoneLink {
    player: Arc<FakePlayer>,
    sent: Mutex<Vec<Value>>,
    received: Mutex<Vec<Value>>,
    notes: Mutex<Vec<String>>,
    token: Mutex<String>,
    defer_releases: AtomicBool,
    outgoing: Mutex<Option<mpsc::UnboundedSender<Outgoing>>>,
    snapshot: Mutex<Option<PlaybackSnapshot>>,
    queue: Mutex<Option<Arc<QueueState>>>,
    connection: Mutex<Connection>,
    device_id: Mutex<Option<String>>,
    session_owner: Mutex<Option<Option<String>>>,
    owning: Mutex<bool>,
    pending: Mutex<Option<PendingTakeover>>,
    last_key: Mutex<String>,
    last_report_at: Mutex<f64>,
    last_position_ms: Mutex<f64>,
    takeover_timeout_ms: u64,
}

impl PhoneLink {
    fn new(player: Arc<FakePlayer>, takeover_timeout_ms: u64) -> Arc<Self> {
        let link = Arc::new(Self {
            player,
            sent: Mutex::new(Vec::new()),
            received: Mutex::new(Vec::new()),
            notes: Mutex::new(Vec::new()),
            token: Mutex::new(String::new()),
            defer_releases: AtomicBool::new(false),
            outgoing: Mutex::new(None),
            snapshot: Mutex::new(None),
            queue: Mutex::new(None),
            connection: Mutex::new(Connection::Connecting),
            device_id: Mutex::new(None),
            session_owner: Mutex::new(None),
            owning: Mutex::new(false),
            pending: Mutex::new(None),
            last_key: Mutex::new(String::new()),
            last_report_at: Mutex::new(0.0),
            last_position_ms: Mutex::new(0.0),
            takeover_timeout_ms,
        });
        let weak = Arc::downgrade(&link);
        link.player.subscribe(Arc::new(move || {
            if let Some(link) = weak.upgrade() {
                link.on_player_change();
            }
        }));
        link
    }

    async fn connect(self: &Arc<Self>, base: &str, token: &str) {
        *self.token.lock().unwrap() = token.to_owned();
        let url = format!("{}/v1/live?t={token}", base.replacen("http", "ws", 1));
        let (ws, _) = connect_async(url).await.unwrap();
        let (mut write, mut read) = ws.split();
        let (tx, mut rx) = mpsc::unbounded_channel::<Outgoing>();
        tokio::spawn(async move {
            while let Some(outgoing) = rx.recv().await {
                match outgoing {
                    Outgoing::Text(text) => {
                        if write.send(tungstenite::Message::Text(text.into())).await.is_err() {
                            break;
                        }
                    }
                    Outgoing::Close => {
                        let _ = write.close().await;
                        break;
                    }
                }
            }
        });
        *self.outgoing.lock().unwrap() = Some(tx);
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            while let Some(message) = read.next().await {
                let Some(link) = weak.upgrade() else { break };
                match message {
                    Ok(tungstenite::Message::Text(text)) => {
                        if let Ok(value) = serde_json::from_str::<Value>(&text) {
                            link.mirror_and_handle(value).await;
                        }
                    }
                    Ok(tungstenite::Message::Close(_)) | Err(_) => {
                        *link.connection.lock().unwrap() = Connection::Offline;
                        break;
                    }
                    Ok(_) => {}
                }
            }
        });
        until(|| *self.connection.lock().unwrap() == Connection::Online && self.received_values().iter().any(|m| m["kind"] == "session"))
            .await;
    }

    async fn mirror_and_handle(self: &Arc<Self>, value: Value) {
        match value["kind"].as_str() {
            Some("hello") => {
                if let Ok(snapshot) = serde_json::from_value::<PlaybackSnapshot>(value["snapshot"].clone()) {
                    *self.snapshot.lock().unwrap() = Some(snapshot);
                }
                if let Ok(queue) = serde_json::from_value::<QueueState>(value["queue"].clone()) {
                    *self.queue.lock().unwrap() = Some(Arc::new(queue));
                }
                *self.connection.lock().unwrap() = Connection::Online;
            }
            Some("event") => {
                let event = &value["event"];
                match event["kind"].as_str() {
                    Some("snapshot") => {
                        if let Ok(snapshot) = serde_json::from_value::<PlaybackSnapshot>(event["snapshot"].clone()) {
                            *self.snapshot.lock().unwrap() = Some(snapshot);
                        }
                    }
                    Some("queue") => {
                        if let Ok(queue) = serde_json::from_value::<QueueState>(event["queue"].clone()) {
                            *self.queue.lock().unwrap() = Some(Arc::new(queue));
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        self.received.lock().unwrap().push(value.clone());
        self.handle_server_message(value).await;
    }

    async fn handle_server_message(self: &Arc<Self>, value: Value) {
        match value["kind"].as_str() {
            Some("hello") => {
                *self.device_id.lock().unwrap() = value["deviceId"].as_str().map(str::to_owned);
                *self.session_owner.lock().unwrap() = None;
            }
            Some("session") => {
                let active = value["activeDeviceId"].as_str().map(str::to_owned);
                let changed = {
                    let mut owner = self.session_owner.lock().unwrap();
                    let changed = owner.as_ref() != Some(&active);
                    if changed {
                        *owner = Some(active.clone());
                    }
                    changed
                };
                if changed {
                    self.on_session(active);
                }
            }
            Some("control") => {
                if let Ok(command) = serde_json::from_value::<RemotePhoneCommand>(value["command"].clone()) {
                    self.on_control(command);
                }
            }
            Some("handoff") => {
                let at = value["queueId"].as_str().map(|queue_id| (queue_id.to_owned(), value["positionMs"].as_f64().unwrap_or(0.0)));
                let result = self.take_over(at).await;
                match result {
                    TakeOverResult::Unsupported => {
                        self.note("The computer asked the phone to take over, but that song only plays in its own app.")
                    }
                    TakeOverResult::Unavailable => self.note("The computer asked the phone to take over, but it is not ready."),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn note(&self, message: &str) {
        self.notes.lock().unwrap().push(message.to_owned());
    }

    fn send_message(&self, value: Value) -> bool {
        if *self.connection.lock().unwrap() != Connection::Online {
            return false;
        }
        self.sent.lock().unwrap().push(value.clone());
        if value["kind"] == "release" && self.defer_releases.load(Ordering::Relaxed) {
            return true;
        }
        let Some(outgoing) = self.outgoing.lock().unwrap().clone() else { return false };
        outgoing.send(Outgoing::Text(value.to_string())).is_ok()
    }

    fn raw(&self, value: Value) {
        if let Some(outgoing) = self.outgoing.lock().unwrap().clone() {
            let _ = outgoing.send(Outgoing::Text(value.to_string()));
        }
    }

    fn drop_connection(&self) {
        if let Some(outgoing) = self.outgoing.lock().unwrap().clone() {
            let _ = outgoing.send(Outgoing::Close);
        }
    }

    fn sent_values(&self) -> Vec<Value> {
        self.sent.lock().unwrap().clone()
    }

    fn received_values(&self) -> Vec<Value> {
        self.received.lock().unwrap().clone()
    }

    fn notes_values(&self) -> Vec<String> {
        self.notes.lock().unwrap().clone()
    }

    async fn take_over(self: &Arc<Self>, at: Option<(String, f64)>) -> TakeOverResult {
        if *self.connection.lock().unwrap() != Connection::Online {
            return TakeOverResult::Unavailable;
        }
        let Some(queue) = self.queue.lock().unwrap().clone() else { return TakeOverResult::Unavailable };
        if self.pending.lock().unwrap().is_some() {
            return TakeOverResult::Busy;
        }
        let items = play_order(&queue);
        let queue_id = at.as_ref().map(|(queue_id, _)| queue_id.clone()).or_else(|| {
            self.snapshot.lock().unwrap().as_ref().and_then(|snapshot| snapshot.current.as_ref().map(|item| item.queue_id.to_string()))
        });
        let Some(index) = order_index_of(&queue, queue_id.as_deref()) else { return TakeOverResult::Unavailable };
        let Some(item) = items.get(index) else { return TakeOverResult::Unavailable };
        if !is_streamable(&item.track) {
            return TakeOverResult::Unsupported;
        }
        let position_ms = at
            .map(|(_, position)| position)
            .or_else(|| self.snapshot.lock().unwrap().as_ref().map(|snapshot| snapshot.position_ms))
            .unwrap_or(0.0);

        let cancelled = Arc::new(AtomicBool::new(false));
        let weak = Arc::downgrade(self);
        let timer_cancelled = cancelled.clone();
        let timeout = self.takeover_timeout_ms;
        let timer = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(timeout)).await;
            if timer_cancelled.load(Ordering::Relaxed) {
                return;
            }
            if let Some(link) = weak.upgrade() {
                link.fail_takeover(None);
            }
        });
        *self.pending.lock().unwrap() = Some(PendingTakeover { timer, cancelled: cancelled.clone() });
        self.player.start(items, index, position_ms);
        if cancelled.load(Ordering::Relaxed) {
            return TakeOverResult::Cancelled;
        }
        self.on_player_change();
        TakeOverResult::Started
    }

    fn on_session(self: &Arc<Self>, active_device_id: Option<String>) {
        let mine = self.device_id.lock().unwrap().as_ref().is_some_and(|id| Some(id.clone()) == active_device_id);
        if mine {
            return;
        }
        if self.pending.lock().unwrap().is_some() {
            return;
        }
        let state = self.player.state();
        if state.active {
            if self.snapshot.lock().unwrap().as_ref().is_some_and(|snapshot| snapshot.status == PlaybackStatus::Playing) {
                self.player.stop();
                self.note("The computer is playing, so the phone stopped.");
            } else {
                *self.owning.lock().unwrap() = false;
                self.report(true);
            }
        } else {
            let was_owning = *self.owning.lock().unwrap();
            let same_device = self.device_id.lock().unwrap().as_ref().is_some_and(|id| Some(id.clone()) == active_device_id);
            if was_owning || same_device {
                *self.owning.lock().unwrap() = false;
                self.send_message(json!({"kind":"release"}));
            }
        }
    }

    fn on_control(self: &Arc<Self>, command: RemotePhoneCommand) {
        let state = self.player.state();
        if command == RemotePhoneCommand::Stop {
            self.cancel_pending();
            *self.owning.lock().unwrap() = false;
            if state.active {
                self.player.stop();
            }
            self.send_message(json!({"kind":"release"}));
            return;
        }
        if !state.active {
            return;
        }
        match command {
            RemotePhoneCommand::Play { queue_id } => {
                if !self.player.play_queue_id(&queue_id) {
                    self.note("The computer asked for a song that is not in the phone queue.");
                }
            }
            RemotePhoneCommand::Pause => self.player.pause(),
            RemotePhoneCommand::Resume => self.player.resume(),
            RemotePhoneCommand::Next => self.player.next(),
            RemotePhoneCommand::Previous => self.player.previous(),
            RemotePhoneCommand::Seek { position_ms } => self.player.seek(position_ms),
            RemotePhoneCommand::SetVolume { volume } => {
                self.player.set_volume(volume);
                self.report(true);
            }
            RemotePhoneCommand::Stop => unreachable!(),
        }
    }

    fn on_player_change(self: &Arc<Self>) {
        let state = self.player.state();
        if !state.active {
            self.cancel_pending();
            if *self.owning.lock().unwrap() {
                *self.owning.lock().unwrap() = false;
                self.send_message(json!({"kind":"release"}));
            }
            return;
        }
        if self.pending.lock().unwrap().is_some() {
            if !state.playing {
                return;
            }
            self.clear_pending();
            *self.owning.lock().unwrap() = true;
            self.report(true);
            return;
        }
        if *self.owning.lock().unwrap() {
            self.report(false);
        }
    }

    fn fail_takeover(self: &Arc<Self>, reason: Option<String>) {
        self.cancel_pending();
        if self.player.state().active && !*self.owning.lock().unwrap() {
            self.player.stop();
        }
        self.note(&reason.unwrap_or_else(|| "The phone could not start that song, so the computer keeps playing.".into()));
    }

    fn cancel_pending(&self) {
        if let Some(pending) = self.pending.lock().unwrap().take() {
            pending.cancelled.store(true, Ordering::Relaxed);
            pending.timer.abort();
        }
    }

    fn clear_pending(&self) {
        self.cancel_pending();
    }

    fn report(&self, force: bool) {
        let Some(item) = self.player.current() else { return };
        let state = self.player.state();
        let key = format!("{}|{}", item.queue_id, state.playing);
        let at = now_ms();
        let due = if state.playing {
            at - *self.last_report_at.lock().unwrap() >= 1000.0
        } else {
            state.position_ms != *self.last_position_ms.lock().unwrap()
        };
        if !force && *self.last_key.lock().unwrap() == key && !due {
            return;
        }
        let sent = self.send_message(json!({
            "kind":"output",
            "output":{
                "queueId":item.queue_id,
                "playing":state.playing,
                "positionMs":state.position_ms,
                "durationMs":state.duration_ms,
                "volume":self.player.volume(),
            }
        }));
        if !sent {
            return;
        }
        *self.owning.lock().unwrap() = true;
        *self.last_key.lock().unwrap() = key;
        *self.last_report_at.lock().unwrap() = at;
        *self.last_position_ms.lock().unwrap() = state.position_ms;
    }
}

fn play_order(queue: &QueueState) -> Vec<QueueItem> {
    if queue.shuffle && queue.shuffle_order.as_ref().is_some_and(|order| order.len() == queue.items.len()) {
        return queue.shuffle_order.as_ref().unwrap().iter().filter_map(|index| queue.items.get(*index).cloned()).collect();
    }
    queue.items.clone()
}

fn order_index_of(queue: &QueueState, queue_id: Option<&str>) -> Option<usize> {
    let queue_id = queue_id?;
    play_order(queue).iter().position(|item| item.queue_id.as_ref() == queue_id)
}

fn is_streamable(track: &TrackRef) -> bool {
    track.route == RouteId::Local && matches!(track.source, TrackSource::File { .. })
}

struct ObserverState {
    snapshot: Option<PlaybackSnapshot>,
    active_phone_playing: Option<bool>,
}

struct ObserverLink {
    state: Mutex<ObserverState>,
    outgoing: Mutex<Option<mpsc::UnboundedSender<Outgoing>>>,
    connection: Mutex<Connection>,
}

impl ObserverLink {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(ObserverState { snapshot: None, active_phone_playing: None }),
            outgoing: Mutex::new(None),
            connection: Mutex::new(Connection::Connecting),
        })
    }

    async fn connect(self: &Arc<Self>, base: &str, token: &str) {
        let url = format!("{}/v1/live?t={token}", base.replacen("http", "ws", 1));
        let (ws, _) = connect_async(url).await.unwrap();
        let (mut write, mut read) = ws.split();
        let (tx, mut rx) = mpsc::unbounded_channel::<Outgoing>();
        tokio::spawn(async move {
            while let Some(outgoing) = rx.recv().await {
                match outgoing {
                    Outgoing::Text(text) => {
                        if write.send(tungstenite::Message::Text(text.into())).await.is_err() {
                            break;
                        }
                    }
                    Outgoing::Close => {
                        let _ = write.close().await;
                        break;
                    }
                }
            }
        });
        *self.outgoing.lock().unwrap() = Some(tx);
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            while let Some(message) = read.next().await {
                let Some(link) = weak.upgrade() else { break };
                let Ok(tungstenite::Message::Text(text)) = message else {
                    if message.is_err() {
                        *link.connection.lock().unwrap() = Connection::Offline;
                        break;
                    }
                    continue;
                };
                let Ok(value) = serde_json::from_str::<Value>(&text) else { continue };
                match value["kind"].as_str() {
                    Some("hello") => {
                        if let Ok(snapshot) = serde_json::from_value::<PlaybackSnapshot>(value["snapshot"].clone()) {
                            link.state.lock().unwrap().snapshot = Some(snapshot);
                        }
                        *link.connection.lock().unwrap() = Connection::Online;
                    }
                    Some("event") if value["event"]["kind"] == "snapshot" => {
                        if let Ok(snapshot) = serde_json::from_value::<PlaybackSnapshot>(value["event"]["snapshot"].clone()) {
                            link.state.lock().unwrap().snapshot = Some(snapshot);
                        }
                    }
                    Some("session") => {
                        let active = !value["activeDeviceId"].is_null() && value["activePhonePlaying"].is_boolean();
                        link.state.lock().unwrap().active_phone_playing =
                            active.then(|| value["activePhonePlaying"].as_bool().unwrap_or(false));
                    }
                    _ => {}
                }
            }
        });
        until(|| *self.connection.lock().unwrap() == Connection::Online).await;
    }

    fn snapshot(&self) -> Option<PlaybackSnapshot> {
        self.state.lock().unwrap().snapshot.clone()
    }

    fn active_phone_playing(&self) -> Option<bool> {
        self.state.lock().unwrap().active_phone_playing
    }

    fn playing(&self) -> bool {
        let state = self.state.lock().unwrap();
        state
            .active_phone_playing
            .unwrap_or_else(|| state.snapshot.as_ref().is_some_and(|snapshot| snapshot.status == PlaybackStatus::Playing))
    }

    fn send(&self, command: PlaybackCommand) -> bool {
        if *self.connection.lock().unwrap() != Connection::Online {
            return false;
        }
        let Some(outgoing) = self.outgoing.lock().unwrap().clone() else { return false };
        outgoing.send(Outgoing::Text(json!({"kind":"command","command":command}).to_string())).is_ok()
    }

    fn toggle_playback(&self) -> bool {
        if self.playing() { self.send(PlaybackCommand::Pause) } else { self.send(PlaybackCommand::Resume) }
    }

    fn stop(&self) {
        if let Some(outgoing) = self.outgoing.lock().unwrap().clone() {
            let _ = outgoing.send(Outgoing::Close);
        }
    }
}

struct HandoffContext {
    _dir: TempDir,
    host: Arc<HandoffHost>,
    service: Arc<RemoteService>,
    base: String,
}

impl HandoffContext {
    async fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(SettingsStore::new(dir.path()));
        store.save_section("remote", json!({"port":0})).unwrap();
        let host = Arc::new(HandoffHost::new());
        let service = RemoteService::new_with_config(
            RemoteDeps {
                host: host.clone(),
                store,
                runtime: tokio::runtime::Handle::current(),
                host_name: "test-host".into(),
                app_version: "0.0.0".into(),
            },
            RemoteConfig::loopback_for_tests(),
        );
        let weak: Weak<RemoteService> = Arc::downgrade(&service);
        host.subscribe(Arc::new(move |event| {
            if let Some(service) = weak.upgrade() {
                service.publish(&event);
            }
        }));
        let status = service.set_enabled(true).await.unwrap();
        let RemoteServerState::On { port, .. } = status.server else { panic!("server did not start") };
        Self { _dir: dir, host, service, base: format!("http://127.0.0.1:{port}") }
    }

    async fn paired_phone(&self, player: Arc<FakePlayer>, takeover_timeout_ms: u64) -> PairedPhone {
        let status = self.service.start_pairing().await.unwrap();
        let code = status.pairing.as_ref().unwrap().code.clone();
        let response = reqwest::Client::new()
            .post(format!("{}/v1/pair", self.base))
            .json(&json!({"code":code,"deviceName":"Test Phone"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let paired: RemotePairResponse = response.json().await.unwrap();
        let phone = PhoneLink::new(player, takeover_timeout_ms);
        phone.connect(&self.base, &paired.token).await;
        PairedPhone { phone, device_id: paired.device_id, token: paired.token }
    }
}

impl Drop for HandoffContext {
    fn drop(&mut self) {
        self.service.shutdown();
    }
}

struct PairedPhone {
    phone: Arc<PhoneLink>,
    device_id: String,
    token: String,
}

async fn until(mut check: impl FnMut() -> bool) {
    for _ in 0..200 {
        if check() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(check());
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(80)).await;
}

async fn default_phone(ctx: &HandoffContext) -> PairedPhone {
    ctx.paired_phone(FakePlayer::new(), 10_000).await
}

async fn owned(ctx: &HandoffContext) -> PairedPhone {
    let phone = default_phone(ctx).await;
    assert_eq!(phone.phone.take_over(None).await, TakeOverResult::Started);
    phone.phone.player.finish_loading();
    until(|| ctx.service.status().active_output.is_some() && ctx.host.status_value() == PlaybackStatus::Paused).await;
    phone
}

fn provider_item() -> QueueItem {
    QueueItem {
        queue_id: "q1".into(),
        track: make_track(
            "spotify:x",
            TrackSource::Provider { provider_item_id: "x".into(), uri: None, catalog_id: None },
            RouteId::SpotifyWeb,
        ),
        origin: None,
    }
}

#[tokio::test]
async fn hands_active_phone_current_song_and_position_to_another_phone() {
    let ctx = HandoffContext::start().await;
    let first = default_phone(&ctx).await;
    let second = default_phone(&ctx).await;
    ctx.service.handoff(&first.device_id).await.unwrap();
    until(|| first.phone.player.state().active).await;
    first.phone.player.finish_loading();
    until(|| ctx.service.status().active_output.as_ref().is_some_and(|active| active.device_id == first.device_id)).await;
    first.phone.player.next();
    first.phone.player.tick(12_000.0);
    first.phone.raw(json!({"kind":"output","output":{"queueId":"q2","playing":true,"positionMs":12000,"durationMs":200000,"volume":1}}));
    until(|| {
        ctx.service
            .status()
            .active_output
            .as_ref()
            .is_some_and(|active| active.report.queue_id.as_ref() == "q2" && active.report.position_ms == 12_000.0)
    })
    .await;
    ctx.service.handoff(&second.device_id).await.unwrap();
    until(|| second.phone.player.state().active).await;
    assert_eq!(second.phone.player.current().unwrap().queue_id.as_ref(), "q2");
    assert!(second.phone.player.state().position_ms >= 12_000.0);
    second.phone.player.finish_loading();
    until(|| ctx.service.status().active_output.as_ref().is_some_and(|active| active.device_id == second.device_id)).await;
    until(|| !first.phone.player.state().active).await;
}

#[tokio::test]
async fn phone_starts_at_desktop_item_and_position_and_computer_pauses_once_phone_really_plays() {
    let ctx = HandoffContext::start().await;
    let paired = default_phone(&ctx).await;
    ctx.service.handoff(&paired.device_id).await.unwrap();
    until(|| !paired.phone.player.calls().is_empty()).await;
    assert!(paired.phone.player.calls()[0].starts_with("start:q1@"));

    settle().await;
    assert_eq!(ctx.host.status_value(), PlaybackStatus::Playing);
    assert!(ctx.service.status().active_output.is_none());

    paired.phone.player.finish_loading();
    until(|| ctx.service.status().active_output.is_some()).await;
    let active = ctx.service.status().active_output.unwrap();
    assert_eq!(active.report.queue_id.as_ref(), "q1");
    assert!(active.report.playing);
    assert_eq!(active.device_id, paired.device_id);
    until(|| ctx.host.status_value() == PlaybackStatus::Paused).await;
    assert!(paired.phone.received_values().iter().any(|m| m["kind"] == "session" && m["activeDeviceId"] == paired.device_id));
}

#[tokio::test]
async fn handoff_for_song_phone_cannot_stream_leaves_computer_playing() {
    let ctx = HandoffContext::start().await;
    ctx.host.set_items(vec![provider_item()]);
    let paired = default_phone(&ctx).await;
    ctx.service.handoff(&paired.device_id).await.unwrap();
    until(|| !paired.phone.notes_values().is_empty()).await;
    assert!(paired.phone.player.calls().is_empty());
    assert_eq!(ctx.host.status_value(), PlaybackStatus::Playing);
    assert!(ctx.service.status().active_output.is_none());
}

#[tokio::test]
async fn desktop_stop_reaches_handoff_still_loading_on_phone() {
    let ctx = HandoffContext::start().await;
    let paired = default_phone(&ctx).await;
    ctx.service.handoff(&paired.device_id).await.unwrap();
    until(|| paired.phone.player.state().active).await;
    assert!(ctx.service.status().active_output.is_none());

    let stop = PlaybackCommand::Stop;
    if !ctx.service.route_command(&stop) {
        ctx.host.handle_command(stop.clone()).await.unwrap();
    }
    until(|| paired.phone.received_values().iter().any(|m| m["kind"] == "control" && m["command"]["kind"] == "stop")).await;
    paired.phone.player.finish_loading();

    assert_eq!(ctx.host.commands(), vec![stop]);
    assert!(!paired.phone.player.state().active);
    assert!(!paired.phone.sent_values().iter().any(|m| m["kind"] == "output"));
    assert!(ctx.service.status().active_output.is_none());
}

#[tokio::test]
async fn handoff_whose_track_never_loads_times_out_without_pausing_computer() {
    let ctx = HandoffContext::start().await;
    let player = FakePlayer::new();
    let paired = ctx.paired_phone(player.clone(), 60).await;
    player.set_fail_loads(true);
    ctx.service.handoff(&paired.device_id).await.unwrap();
    until(|| player.calls().iter().any(|call| call == "stop")).await;
    assert!(paired.phone.notes_values().last().unwrap().contains("could not start"));
    assert!(!paired.phone.sent_values().iter().any(|m| m["kind"] == "output"));
    assert_eq!(ctx.host.status_value(), PlaybackStatus::Playing);
    assert!(ctx.service.status().active_output.is_none());
}

#[tokio::test]
async fn takeover_pauses_computer_only_after_phone_reports_and_sends_no_desktop_pause_itself() {
    let ctx = HandoffContext::start().await;
    let paired = owned(&ctx).await;
    assert!(!paired.phone.sent_values().iter().any(|m| m["kind"] == "command"));
    assert_eq!(ctx.host.commands().iter().filter(|command| matches!(command, PlaybackCommand::Pause)).count(), 1);
}

#[tokio::test]
async fn desktop_transport_reaches_phone_owned_session_and_reports_come_back() {
    let ctx = HandoffContext::start().await;
    let paired = owned(&ctx).await;
    assert!(ctx.service.route_command(&PlaybackCommand::Pause));
    until(|| paired.phone.player.calls().iter().any(|call| call == "pause")).await;
    until(|| ctx.service.status().active_output.as_ref().is_some_and(|active| !active.report.playing)).await;

    assert!(ctx.service.route_command(&PlaybackCommand::Seek { position_ms: 90_000.0 }));
    until(|| paired.phone.player.calls().iter().any(|call| call == "seek:90000")).await;
    until(|| ctx.service.status().active_output.as_ref().is_some_and(|active| active.report.position_ms.round() == 90_000.0)).await;

    assert!(ctx.service.route_command(&PlaybackCommand::SetVolume { volume: 0.25 }));
    until(|| paired.phone.player.calls().iter().any(|call| call == "volume:0.25")).await;
    until(|| ctx.service.status().active_output.as_ref().is_some_and(|active| active.report.volume == 0.25)).await;

    assert!(ctx.service.route_command(&PlaybackCommand::Next));
    until(|| ctx.service.status().active_output.as_ref().is_some_and(|active| active.report.queue_id.as_ref() == "q2")).await;

    assert!(ctx.service.route_command(&PlaybackCommand::Play { queue_id: Some("q1".into()) }));
    until(|| ctx.service.status().active_output.as_ref().is_some_and(|active| active.report.queue_id.as_ref() == "q1")).await;
    assert!(!ctx.host.commands().iter().any(|command| matches!(command, PlaybackCommand::Next | PlaybackCommand::Seek { .. })));
}

#[tokio::test]
async fn routes_transport_from_second_phone_to_phone_playing_queue() {
    let ctx = HandoffContext::start().await;
    let paired = owned(&ctx).await;
    let other = default_phone(&ctx).await;
    let observer = ObserverLink::new();
    observer.connect(&ctx.base, &other.token).await;
    until(|| observer.active_phone_playing() == Some(true)).await;
    assert_eq!(observer.snapshot().unwrap().status, PlaybackStatus::Paused);
    assert!(observer.playing());
    assert!(observer.toggle_playback());
    until(|| paired.phone.player.calls().iter().any(|call| call == "pause") && !observer.playing()).await;
    assert!(observer.send(PlaybackCommand::Seek { position_ms: 90_000.0 }));
    until(|| paired.phone.player.calls().iter().any(|call| call == "seek:90000")).await;
    assert!(observer.toggle_playback());
    until(|| paired.phone.player.calls().iter().any(|call| call == "resume") && observer.playing()).await;
    assert!(observer.send(PlaybackCommand::Next));
    until(|| paired.phone.player.calls().iter().any(|call| call == "next")).await;
    observer.stop();
    assert_eq!(ctx.host.commands(), vec![PlaybackCommand::Pause]);
    assert!(other.phone.player.calls().is_empty());
    until(|| ctx.service.status().active_output.as_ref().is_some_and(|active| active.report.queue_id.as_ref() == "q2")).await;
}

#[tokio::test]
async fn control_for_song_missing_from_phone_queue_is_refused_not_guessed() {
    let ctx = HandoffContext::start().await;
    let paired = owned(&ctx).await;
    assert!(ctx.service.route_command(&PlaybackCommand::Play { queue_id: Some("gone".into()) }));
    until(|| !paired.phone.notes_values().is_empty()).await;
    assert_eq!(ctx.service.status().active_output.unwrap().report.queue_id.as_ref(), "q1");
}

#[tokio::test]
async fn second_phone_taking_over_stops_first() {
    let ctx = HandoffContext::start().await;
    let first = owned(&ctx).await;
    let second = default_phone(&ctx).await;
    assert_eq!(second.phone.take_over(None).await, TakeOverResult::Started);
    second.phone.player.finish_loading();
    until(|| ctx.service.status().active_output.as_ref().is_some_and(|active| active.device_id == second.device_id)).await;
    until(|| !first.phone.player.state().active).await;
    assert_eq!(first.phone.sent_values().last(), Some(&json!({"kind":"release"})));
    assert_eq!(ctx.service.status().active_output.unwrap().device_id, second.device_id);
}

#[tokio::test]
async fn phone_letting_go_releases_ownership_so_following_play_is_not_competing_owner() {
    let ctx = HandoffContext::start().await;
    let paired = owned(&ctx).await;
    paired.phone.player.stop();
    until(|| ctx.service.status().active_output.is_none()).await;
    paired.phone.raw(json!({"kind":"command","command":{"kind":"play","queueId":"q1"}}));
    until(|| ctx.host.status_value() == PlaybackStatus::Playing).await;
    settle().await;
    assert!(!paired.phone.received_values().iter().any(|m| m["kind"] == "control"));
    assert!(ctx.service.status().active_output.is_none());
}

#[tokio::test]
async fn pressing_play_on_computer_stops_phone_which_then_releases() {
    let ctx = HandoffContext::start().await;
    let paired = owned(&ctx).await;
    ctx.host.set_status(PlaybackStatus::Playing);
    until(|| !paired.phone.player.state().active).await;
    until(|| paired.phone.sent_values().iter().any(|m| m["kind"] == "release")).await;
    assert!(ctx.service.status().active_output.is_none());
}

#[tokio::test]
async fn reclaim_stops_phone_and_report_already_in_flight_does_not_take_ownership_back() {
    let ctx = HandoffContext::start().await;
    let paired = owned(&ctx).await;
    ctx.service.reclaim().await.unwrap();
    assert_eq!(ctx.host.status_value(), PlaybackStatus::Playing);
    paired.phone.raw(json!({"kind":"output","output":{"queueId":"q1","playing":true,"positionMs":41000,"durationMs":200000,"volume":1}}));
    settle().await;
    assert!(ctx.service.status().active_output.is_none());
    assert_eq!(ctx.host.status_value(), PlaybackStatus::Playing);
    until(|| !paired.phone.player.state().active).await;
    until(|| paired.phone.sent_values().iter().any(|m| m["kind"] == "release")).await;
}

#[tokio::test]
async fn old_release_cannot_hide_newer_pending_handoff_from_stop() {
    let ctx = HandoffContext::start().await;
    let paired = owned(&ctx).await;
    paired.phone.defer_releases.store(true, Ordering::Relaxed);
    ctx.service.reclaim().await.unwrap();
    until(|| paired.phone.sent_values().iter().any(|m| m["kind"] == "release")).await;
    ctx.service.handoff(&paired.device_id).await.unwrap();
    until(|| paired.phone.player.state().active).await;
    assert!(ctx.service.status().active_output.is_none());

    paired.phone.defer_releases.store(false, Ordering::Relaxed);
    paired.phone.raw(json!({"kind":"release"}));
    settle().await;
    assert!(!ctx.service.route_command(&PlaybackCommand::Stop));
    until(|| !paired.phone.player.state().active).await;
    paired.phone.player.finish_loading();

    assert!(ctx.service.status().active_output.is_none());
    assert_eq!(paired.phone.sent_values().iter().filter(|m| m["kind"] == "output").count(), 1);
}

#[tokio::test]
async fn phone_can_take_over_again_after_reclaim() {
    let ctx = HandoffContext::start().await;
    let paired = owned(&ctx).await;
    ctx.service.reclaim().await.unwrap();
    until(|| paired.phone.sent_values().iter().any(|m| m["kind"] == "release")).await;
    assert_eq!(paired.phone.take_over(None).await, TakeOverResult::Started);
    paired.phone.player.finish_loading();
    until(|| ctx.service.status().active_output.is_some()).await;
}

#[tokio::test]
async fn computer_drops_vanished_phone_and_phone_reannounces_when_computer_idle() {
    let ctx = HandoffContext::start().await;
    let paired = default_phone(&ctx).await;
    assert_eq!(paired.phone.take_over(None).await, TakeOverResult::Started);
    paired.phone.player.finish_loading();
    until(|| ctx.service.status().active_output.is_some()).await;
    paired.phone.drop_connection();
    until(|| ctx.service.status().active_output.is_none()).await;
    assert_eq!(ctx.host.status_value(), PlaybackStatus::Paused);

    let back = PhoneLink::new(paired.phone.player.clone(), 10_000);
    back.connect(&ctx.base, &paired.token).await;
    until(|| ctx.service.status().active_output.as_ref().is_some_and(|active| active.device_id == paired.device_id)).await;
    assert!(paired.phone.player.state().active);
}

#[tokio::test]
async fn phone_that_comes_back_while_computer_is_playing_steps_aside() {
    let ctx = HandoffContext::start().await;
    let paired = default_phone(&ctx).await;
    assert_eq!(paired.phone.take_over(None).await, TakeOverResult::Started);
    paired.phone.player.finish_loading();
    until(|| ctx.service.status().active_output.is_some()).await;
    paired.phone.drop_connection();
    until(|| ctx.service.status().active_output.is_none()).await;
    ctx.host.set_status(PlaybackStatus::Playing);

    let back = PhoneLink::new(paired.phone.player.clone(), 10_000);
    back.connect(&ctx.base, &paired.token).await;
    until(|| !paired.phone.player.state().active).await;
    assert!(ctx.service.status().active_output.is_none());
    assert_eq!(ctx.host.status_value(), PlaybackStatus::Playing);
}
