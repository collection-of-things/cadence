use std::sync::{Arc, Mutex, Weak};

use cadence_protocol::{
    ArtistRef, ArtworkRef, Availability, CoordinatorEvent, PlaybackCommand, PlaybackSnapshot, PlaybackStatus, ProviderId, QueueItem,
    QueueOwner, QueueState, RemotePairResponse, RemoteServerState, RepeatMode, RouteId, TrackRef, TrackSource,
};
use cadence_remote::{
    AdvertiseMode, ByteRange, PAIRING_MAX_ATTEMPTS, RangeParse, RemoteConfig, RemoteDeps, RemoteDevices, RemoteHost, RemoteService,
    ServerLimits, parse_range,
};
use cadence_settings::SettingsStore;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::task::JoinHandle;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async, tungstenite};

const REPORT: &str = r#"{"queueId":"q1","playing":true,"positionMs":30000,"durationMs":1000000,"volume":1}"#;

fn track() -> Arc<TrackRef> {
    Arc::new(TrackRef {
        id: "local:abc".into(),
        route: RouteId::Local,
        provider: ProviderId::Local,
        title: "North Field".into(),
        artists: vec![ArtistRef { name: "Field Notes".into(), provider_id: None }],
        album: None,
        duration_ms: 1000.0,
        track_number: None,
        disc_number: None,
        year: None,
        genre: None,
        artwork: Some(ArtworkRef { url: "cadence-art://artwork/%2Fthumbs%2Fabc.png".into(), width: None, height: None }),
        source: TrackSource::File { path: String::new(), format: None },
        replay_gain_db: None,
        lyrics: None,
        lyrics_offset_ms: None,
        availability: Availability::Available,
        availability_detail: None,
    })
}

fn queue_item(track: Arc<TrackRef>) -> QueueItem {
    QueueItem { queue_id: "q1".into(), track, origin: None }
}

type EventListener = Arc<dyn Fn(CoordinatorEvent) + Send + Sync>;

struct FakeHost {
    track: Arc<TrackRef>,
    status: Mutex<PlaybackStatus>,
    commands: Mutex<Vec<PlaybackCommand>>,
    listeners: Mutex<Vec<EventListener>>,
    media_path: Option<std::path::PathBuf>,
    artwork_path: Option<std::path::PathBuf>,
}

impl FakeHost {
    fn new(media_path: Option<std::path::PathBuf>, artwork_path: Option<std::path::PathBuf>) -> Self {
        Self {
            track: track(),
            status: Mutex::new(PlaybackStatus::Playing),
            commands: Mutex::new(Vec::new()),
            listeners: Mutex::new(Vec::new()),
            media_path,
            artwork_path,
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

    fn commands(&self) -> Vec<PlaybackCommand> {
        self.commands.lock().unwrap().clone()
    }

    fn clear_commands(&self) {
        self.commands.lock().unwrap().clear();
    }

    fn status_value(&self) -> PlaybackStatus {
        *self.status.lock().unwrap()
    }
}

impl RemoteHost for FakeHost {
    fn snapshot(&self) -> PlaybackSnapshot {
        PlaybackSnapshot {
            status: self.status_value(),
            lease: None,
            current: Some(queue_item(self.track.clone())),
            position_ms: 400.0,
            position_at_ms: 1.0,
            duration_ms: 1000.0,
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
            items: vec![queue_item(self.track.clone())],
            current_index: 0,
            shuffle: false,
            shuffle_order: None,
            repeat: RepeatMode::Off,
        })
    }

    fn media_file(&self, track_id: &str) -> Option<std::path::PathBuf> {
        (track_id == self.track.id).then(|| self.media_path.clone()).flatten()
    }

    fn artwork_file(&self, track_id: &str) -> Option<std::path::PathBuf> {
        (track_id == self.track.id).then(|| self.artwork_path.clone()).flatten()
    }

    fn handle_command(&self, command: PlaybackCommand) -> cadence_remote::CommandFuture {
        self.commands.lock().unwrap().push(command.clone());
        if matches!(command, PlaybackCommand::Pause) {
            self.set_status(PlaybackStatus::Paused);
        }
        if matches!(command, PlaybackCommand::Play { .. } | PlaybackCommand::Resume) {
            self.set_status(PlaybackStatus::Playing);
        }
        Box::pin(async { Ok(()) })
    }
}

struct TestSocket {
    writer: futures_util::stream::SplitSink<WebSocketStream<MaybeTlsStream<TcpStream>>, tungstenite::Message>,
    inbox: Arc<Mutex<Vec<Value>>>,
    close_code: Arc<Mutex<Option<u16>>>,
    reader: JoinHandle<()>,
}

impl TestSocket {
    async fn connect(base: &str, token: &str) -> Result<Self, String> {
        let url = format!("{}/v1/live?t={token}", base.replacen("http", "ws", 1));
        let (ws, _) = connect_async(url).await.map_err(|e| e.to_string())?;
        let (writer, mut read) = ws.split();
        let inbox = Arc::new(Mutex::new(Vec::new()));
        let close_code: Arc<Mutex<Option<u16>>> = Arc::new(Mutex::new(None));
        let reader = {
            let inbox = inbox.clone();
            let close_code = close_code.clone();
            tokio::spawn(async move {
                while let Some(msg) = read.next().await {
                    match msg {
                        Ok(tungstenite::Message::Text(text)) => {
                            if let Ok(value) = serde_json::from_str::<Value>(&text) {
                                inbox.lock().unwrap().push(value);
                            }
                        }
                        Ok(tungstenite::Message::Close(frame)) => {
                            *close_code.lock().unwrap() = Some(frame.map_or(1005, |f| f.code.into()));
                            break;
                        }
                        Ok(_) => {}
                        Err(_) => break,
                    }
                }
            })
        };
        Ok(Self { writer, inbox, close_code, reader })
    }

    async fn send(&mut self, value: Value) {
        self.writer.send(tungstenite::Message::Text(value.to_string().into())).await.unwrap();
    }

    fn messages(&self) -> Vec<Value> {
        self.inbox.lock().unwrap().clone()
    }

    fn close_code(&self) -> Option<u16> {
        *self.close_code.lock().unwrap()
    }

    async fn close(mut self) {
        let _ = self.writer.close().await;
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        self.reader.abort();
    }
}

async fn until(mut check: impl FnMut() -> bool) {
    for _ in 0..200 {
        if check() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(check());
}

struct Context {
    _dir: TempDir,
    store: Arc<SettingsStore>,
    host: Arc<FakeHost>,
    service: Arc<RemoteService>,
    base: String,
}

impl Context {
    fn new(config: RemoteConfig) -> Self {
        Self::with_files(config, true)
    }

    fn with_files(config: RemoteConfig, files: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let audio_path = dir.path().join("song.flac");
        let artwork_path = dir.path().join("cover.png");
        if files {
            std::fs::write(&audio_path, b"0123456789").unwrap();
            std::fs::write(&artwork_path, b"png").unwrap();
        }
        let store = Arc::new(SettingsStore::new(dir.path()));
        store.save_section("remote", json!({"port": 0})).unwrap();
        let host = Arc::new(FakeHost::new(files.then_some(audio_path), files.then_some(artwork_path)));
        let service = RemoteService::new_with_config(
            RemoteDeps {
                host: host.clone(),
                store: store.clone(),
                runtime: tokio::runtime::Handle::current(),
                host_name: "test-host".into(),
                app_version: "0.0.0".into(),
            },
            config,
        );
        let weak: Weak<RemoteService> = Arc::downgrade(&service);
        host.subscribe(Arc::new(move |event| {
            if let Some(service) = weak.upgrade() {
                service.publish(&event);
            }
        }));
        Self { _dir: dir, store, host, service, base: String::new() }
    }

    async fn start(mut self) -> Self {
        let status = self.service.set_enabled(true).await.unwrap();
        let RemoteServerState::On { port, .. } = status.server else {
            panic!("server did not start: {:?}", status.server);
        };
        self.base = format!("http://127.0.0.1:{port}");
        self
    }

    async fn pair(&self) -> RemotePairResponse {
        let status = self.service.start_pairing().await.unwrap();
        let code = status.pairing.as_ref().unwrap().code.clone();
        let response = reqwest::Client::new()
            .post(format!("{}/v1/pair", self.base))
            .json(&json!({"code": code, "deviceName": "Test\u{7} Phone"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        response.json().await.unwrap()
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        self.service.shutdown();
    }
}

fn report(playing: bool) -> Value {
    json!({"kind":"output","output":{"queueId":"q1","playing":playing,"positionMs":30000,"durationMs":1000000,"volume":1}})
}

#[test]
fn parse_range_cases() {
    assert_eq!(parse_range(None, 10), RangeParse::None);
    assert_eq!(parse_range(Some("bytes=2-"), 10), RangeParse::Range(ByteRange { start: 2, end: 9 }));
    assert_eq!(parse_range(Some("bytes=2-4"), 10), RangeParse::Range(ByteRange { start: 2, end: 4 }));
    assert_eq!(parse_range(Some("bytes=-3"), 10), RangeParse::Range(ByteRange { start: 7, end: 9 }));
    assert_eq!(parse_range(Some("bytes=5-99"), 10), RangeParse::Range(ByteRange { start: 5, end: 9 }));
    assert_eq!(parse_range(Some("bytes=10-"), 10), RangeParse::Unsatisfiable);
}

#[tokio::test]
async fn serves_host_info_without_auth_and_stays_off_until_enabled() {
    let ctx = Context::new(RemoteConfig::loopback_for_tests());
    assert_eq!(ctx.service.status().server, RemoteServerState::Off);
    let ctx = ctx.start().await;
    let info: Value = reqwest::get(format!("{}/v1/info", ctx.base)).await.unwrap().json().await.unwrap();
    assert_eq!(info["app"], "cadence");
    assert_eq!(info["name"], "test-host");
}

#[tokio::test]
async fn pairs_with_shown_code_then_refuses_second_use() {
    let ctx = Context::new(RemoteConfig::loopback_for_tests()).start().await;
    let status = ctx.service.start_pairing().await.unwrap();
    assert!(status.pairing.as_ref().unwrap().link.starts_with("cadence://pair?"));
    let code = status.pairing.as_ref().unwrap().code.clone();
    let client = reqwest::Client::new();
    let response = client.post(format!("{}/v1/pair", ctx.base)).json(&json!({"code": code, "deviceName":"Phone"})).send().await.unwrap();
    assert_eq!(response.status(), 200);
    assert!(ctx.service.status().pairing.is_none());
    let again = client.post(format!("{}/v1/pair", ctx.base)).json(&json!({"code": code, "deviceName":"Phone"})).send().await.unwrap();
    assert_eq!(again.status(), 403);
}

#[tokio::test]
async fn closes_pairing_after_too_many_wrong_codes() {
    let ctx = Context::new(RemoteConfig::loopback_for_tests()).start().await;
    let status = ctx.service.start_pairing().await.unwrap();
    let wrong = if status.pairing.as_ref().unwrap().code == "000000" { "111111" } else { "000000" };
    let client = reqwest::Client::new();
    for _ in 0..PAIRING_MAX_ATTEMPTS {
        let response =
            client.post(format!("{}/v1/pair", ctx.base)).json(&json!({"code": wrong, "deviceName":"Phone"})).send().await.unwrap();
        assert_eq!(response.status(), 403);
    }
    assert!(ctx.service.status().pairing.is_none());
}

#[tokio::test]
async fn streams_library_files_with_range_and_rejects_unpaired_requests() {
    let ctx = Context::new(RemoteConfig::loopback_for_tests()).start().await;
    let paired = ctx.pair().await;
    let client = reqwest::Client::new();
    let unpaired = client.get(format!("{}/v1/media/local%3Aabc", ctx.base)).send().await.unwrap();
    assert_eq!(unpaired.status(), 401);
    let response = client
        .get(format!("{}/v1/media/local%3Aabc", ctx.base))
        .header("authorization", format!("Bearer {}", paired.token))
        .header("range", "bytes=2-4")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 206);
    assert_eq!(response.headers().get("content-range").unwrap(), "bytes 2-4/10");
    assert_eq!(response.headers().get("content-type").unwrap(), "audio/flac");
    assert_eq!(response.text().await.unwrap(), "234");
    let missing = client.get(format!("{}/v1/media/local%3Aother?t={}", ctx.base, paired.token)).send().await.unwrap();
    assert_eq!(missing.status(), 404);
    let art = client.get(format!("{}/v1/artwork/local%3Aabc?t={}", ctx.base, paired.token)).send().await.unwrap();
    assert_eq!(art.text().await.unwrap(), "png");
}

#[tokio::test]
async fn sends_hello_with_lan_artwork_forwards_events_but_not_fft_and_filters_commands() {
    let ctx = Context::new(RemoteConfig::loopback_for_tests()).start().await;
    let paired = ctx.pair().await;
    assert_eq!(ctx.service.status().devices[0].name, "Test Phone");
    let mut socket = TestSocket::connect(&ctx.base, &paired.token).await.unwrap();
    until(|| socket.messages().iter().any(|m| m["kind"] == "hello")).await;
    let messages = socket.messages();
    assert_eq!(messages[0]["kind"], "hello");
    assert_eq!(messages[0]["deviceId"], paired.device_id);
    assert_eq!(messages[0]["snapshot"]["current"]["track"]["artwork"]["url"], "/v1/artwork/local%3Aabc");
    assert!(ctx.service.status().devices[0].online);

    ctx.host.emit(CoordinatorEvent::Fft(cadence_protocol::FftFrame { bands: Arc::from([]), peak: 0.0, at_ms: 0.0, generation_id: 1 }));
    ctx.host.emit(CoordinatorEvent::Position { position_ms: 500.0, at_ms: 2.0, generation_id: 1 });
    until(|| socket.messages().iter().any(|m| m["kind"] == "event")).await;
    let messages = socket.messages();
    assert_eq!(messages[1]["kind"], "session");
    let events = messages.iter().filter(|m| m["kind"] == "event").collect::<Vec<_>>();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["event"]["kind"], "position");
    assert_eq!(events[0]["event"]["positionMs"], 500.0);

    socket.send(json!({"kind":"command","command":{"kind":"pause"}})).await;
    socket.send(json!({"kind":"command","command":{"kind":"setQueue","items":[]}})).await;
    until(|| ctx.host.commands().len() == 1 && socket.messages().iter().any(|m| m["kind"] == "error")).await;
    assert_eq!(ctx.host.commands(), vec![PlaybackCommand::Pause]);
    socket.close().await;
}

#[tokio::test]
async fn revoking_a_device_drops_its_socket_and_token() {
    let ctx = Context::new(RemoteConfig::loopback_for_tests()).start().await;
    let paired = ctx.pair().await;
    let socket = TestSocket::connect(&ctx.base, &paired.token).await.unwrap();
    until(|| socket.messages().iter().any(|m| m["kind"] == "hello")).await;
    ctx.service.revoke(&paired.device_id).await.unwrap();
    until(|| socket.close_code().is_some()).await;
    assert_eq!(socket.close_code(), Some(4001));
    assert!(TestSocket::connect(&ctx.base, &paired.token).await.is_err());
}

#[tokio::test]
async fn keeps_paired_devices_across_a_restart() {
    let ctx = Context::new(RemoteConfig::loopback_for_tests()).start().await;
    let paired = ctx.pair().await;
    let status = ctx.service.set_enabled(false).await.unwrap();
    assert_eq!(status.server, RemoteServerState::Off);
    let reloaded = RemoteDevices::new(ctx.store.clone());
    assert_eq!(reloaded.authenticate(&paired.token).unwrap().name, "Test Phone");
    assert!(reloaded.authenticate("nope").is_none());
}

#[tokio::test]
async fn phone_report_takes_ownership_pauses_computer_and_routes_transport() {
    let ctx = Context::new(RemoteConfig::loopback_for_tests()).start().await;
    let paired = ctx.pair().await;
    let mut socket = TestSocket::connect(&ctx.base, &paired.token).await.unwrap();
    until(|| socket.messages().iter().any(|m| m["kind"] == "session")).await;
    socket.send(serde_json::from_str::<Value>(REPORT).map(|output| json!({"kind":"output","output":output})).unwrap()).await;
    until(|| ctx.service.status().active_output.is_some()).await;
    let active = ctx.service.status().active_output.unwrap();
    assert_eq!(active.report.queue_id.as_ref(), "q1");
    assert_eq!(active.device_name, "Test Phone");
    assert!(active.report.playing);
    assert!(ctx.host.commands().contains(&PlaybackCommand::Pause));
    assert!(socket.messages().iter().any(|m| m["kind"] == "session" && !m["activeDeviceId"].is_null()));

    assert!(ctx.service.route_command(&PlaybackCommand::Pause));
    assert!(!ctx.service.status().active_output.as_ref().unwrap().report.playing);
    assert!(!ctx.service.route_command(&PlaybackCommand::SetShuffle { shuffle: true }));
    until(|| socket.messages().iter().any(|m| m["kind"] == "control" && m["command"]["kind"] == "pause")).await;

    socket.send(json!({"kind":"release"})).await;
    until(|| ctx.service.status().active_output.is_none()).await;
    assert!(!ctx.service.route_command(&PlaybackCommand::Pause));
    socket.close().await;
}

#[tokio::test]
async fn pressing_play_on_computer_stops_phone() {
    let ctx = Context::new(RemoteConfig::loopback_for_tests()).start().await;
    let paired = ctx.pair().await;
    let mut socket = TestSocket::connect(&ctx.base, &paired.token).await.unwrap();
    socket.send(serde_json::from_str::<Value>(REPORT).map(|output| json!({"kind":"output","output":output})).unwrap()).await;
    until(|| ctx.service.status().active_output.is_some() && ctx.host.status_value() == PlaybackStatus::Paused).await;
    ctx.host.set_status(PlaybackStatus::Playing);
    until(|| ctx.service.status().active_output.is_none()).await;
    until(|| socket.messages().iter().any(|m| m["kind"] == "control" && m["command"]["kind"] == "stop")).await;
    socket.close().await;
}

#[tokio::test]
async fn reclaim_stops_phone_and_resumes_computer_at_phone_position() {
    let ctx = Context::new(RemoteConfig::loopback_for_tests()).start().await;
    let paired = ctx.pair().await;
    let mut socket = TestSocket::connect(&ctx.base, &paired.token).await.unwrap();
    socket.send(report(false)).await;
    until(|| ctx.service.status().active_output.is_some()).await;
    ctx.host.clear_commands();
    ctx.service.reclaim().await.unwrap();
    assert_eq!(
        ctx.host.commands(),
        vec![PlaybackCommand::Play { queue_id: Some("q1".into()) }, PlaybackCommand::Seek { position_ms: 30_000.0 }]
    );
    assert!(ctx.service.status().active_output.is_none());
    until(|| socket.messages().iter().any(|m| m["kind"] == "control" && m["command"]["kind"] == "stop")).await;
    socket.close().await;
}

#[tokio::test]
async fn handoff_asks_online_phone_to_take_over_at_current_item() {
    let ctx = Context::new(RemoteConfig::loopback_for_tests()).start().await;
    let paired = ctx.pair().await;
    assert!(ctx.service.handoff(&paired.device_id).await.unwrap_err().message.contains("not connected"));
    let socket = TestSocket::connect(&ctx.base, &paired.token).await.unwrap();
    until(|| ctx.service.status().devices.first().is_some_and(|d| d.online)).await;
    ctx.service.handoff(&paired.device_id).await.unwrap();
    until(|| socket.messages().iter().any(|m| m["kind"] == "handoff")).await;
    let handoff = socket.messages().into_iter().find(|m| m["kind"] == "handoff").unwrap();
    assert_eq!(handoff["queueId"], "q1");
    socket.close().await;
}

#[tokio::test]
async fn rejects_malformed_reports_and_drops_ownership_when_phone_disconnects() {
    let ctx = Context::new(RemoteConfig::loopback_for_tests()).start().await;
    let paired = ctx.pair().await;
    let mut socket = TestSocket::connect(&ctx.base, &paired.token).await.unwrap();
    socket.send(json!({"kind":"output","output":{"queueId":"q1"}})).await;
    until(|| socket.messages().iter().any(|m| m["kind"] == "error")).await;
    socket.send(serde_json::from_str::<Value>(REPORT).map(|output| json!({"kind":"output","output":output})).unwrap()).await;
    until(|| ctx.service.status().active_output.is_some()).await;
    socket.close().await;
    until(|| ctx.service.status().active_output.is_none()).await;
}

#[tokio::test]
async fn announces_on_mdns_while_on_and_stops_when_off() {
    let announced = Arc::new(Mutex::new(Vec::new()));
    let stopped = Arc::new(Mutex::new(0usize));
    let hook = {
        let announced = announced.clone();
        let stopped = stopped.clone();
        Arc::new(move |request: cadence_remote::AdvertiseRequest| {
            announced.lock().unwrap().push(request.port);
            let stopped = stopped.clone();
            Box::new(move || {
                *stopped.lock().unwrap() += 1;
            }) as cadence_remote::AdvertiseStop
        }) as cadence_remote::AdvertiseHook
    };
    let config = RemoteConfig { advertise: AdvertiseMode::Hook(hook), ..RemoteConfig::loopback_for_tests() };
    let ctx = Context::new(config).start().await;
    assert_eq!(announced.lock().unwrap().len(), 1);
    ctx.service.set_enabled(false).await.unwrap();
    assert_eq!(*stopped.lock().unwrap(), 1);
}

// --- Hardening beyond the Electron suite --------------------------------------------------------

fn limited(limits: ServerLimits) -> RemoteConfig {
    RemoteConfig { limits, ..RemoteConfig::loopback_for_tests() }
}

fn address(ctx: &Context) -> String {
    ctx.base.trim_start_matches("http://").to_owned()
}

/// Send raw bytes and read until the server closes or `wait` passes; returns what came back.
async fn raw_exchange(addr: &str, request: &[u8], wait: std::time::Duration) -> String {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let _ = stream.write_all(request).await;
    let mut out = Vec::new();
    let _ = tokio::time::timeout(wait, stream.read_to_end(&mut out)).await;
    String::from_utf8_lossy(&out).into_owned()
}

const INFO_REQUEST: &[u8] = b"GET /v1/info HTTP/1.1\r\nHost: cadence\r\n\r\n";

#[test]
fn parse_range_accepts_digits_only_and_saturates_huge_numbers() {
    assert_eq!(parse_range(Some("bytes=+1-2"), 10), RangeParse::None);
    assert_eq!(parse_range(Some("bytes=1-+2"), 10), RangeParse::None);
    assert_eq!(parse_range(Some("bytes= 1-2"), 10), RangeParse::None);
    assert_eq!(parse_range(Some("bytes=0-1,4-5"), 10), RangeParse::None);
    assert_eq!(parse_range(Some("items=0-1"), 10), RangeParse::None);
    assert_eq!(parse_range(Some("bytes=-"), 10), RangeParse::None);
    assert_eq!(parse_range(Some("bytes=-0"), 10), RangeParse::Unsatisfiable);
    assert_eq!(parse_range(Some("bytes=5-2"), 10), RangeParse::Unsatisfiable);
    assert_eq!(parse_range(Some("bytes=99999999999999999999999-"), 10), RangeParse::Unsatisfiable);
    assert_eq!(parse_range(Some("bytes=2-99999999999999999999999"), 10), RangeParse::Range(ByteRange { start: 2, end: 9 }));
    assert_eq!(parse_range(Some("bytes=-99999999999999999999999"), 10), RangeParse::Range(ByteRange { start: 0, end: 9 }));
    assert_eq!(parse_range(Some("bytes=0-"), 0), RangeParse::Unsatisfiable);
}

#[tokio::test]
async fn nothing_listens_until_enabled_and_the_port_closes_when_disabled() {
    let ctx = Context::new(RemoteConfig::loopback_for_tests());
    assert_eq!(ctx.service.status().server, RemoteServerState::Off);
    ctx.service.start_if_enabled().await;
    assert_eq!(ctx.service.status().server, RemoteServerState::Off);
    assert!(ctx.service.start_pairing().await.is_err());
    let ctx = ctx.start().await;
    let addr = address(&ctx);
    assert!(TcpStream::connect(&addr).await.is_ok());
    let held = TcpStream::connect(&addr).await.unwrap();
    ctx.service.set_enabled(false).await.unwrap();
    assert_eq!(ctx.service.status().server, RemoteServerState::Off);
    until_refused(&addr).await;
    drop(held);
}

async fn until_refused(addr: &str) {
    for _ in 0..200 {
        if TcpStream::connect(addr).await.is_err() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("{addr} still accepts connections");
}

#[tokio::test]
async fn caps_connections_per_client_and_frees_the_slot_on_close() {
    let limits = ServerLimits { max_connections: 8, max_connections_per_ip: 2, ..ServerLimits::default() };
    let ctx = Context::new(limited(limits)).start().await;
    let addr = address(&ctx);
    let mut open = Vec::new();
    for _ in 0..2 {
        let mut stream = TcpStream::connect(&addr).await.unwrap();
        stream.write_all(INFO_REQUEST).await.unwrap();
        let mut buf = [0u8; 12];
        stream.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"HTTP/1.1 200");
        open.push(stream);
    }
    let refused = raw_exchange(&addr, INFO_REQUEST, std::time::Duration::from_secs(2)).await;
    assert!(refused.is_empty(), "a third connection from one address must be closed unanswered, got {refused:?}");
    drop(open.pop());
    for _ in 0..200 {
        let answered =
            raw_exchange(&addr, b"GET /v1/info HTTP/1.1\r\nHost: cadence\r\nConnection: close\r\n\r\n", std::time::Duration::from_secs(2))
                .await;
        if answered.starts_with("HTTP/1.1 200") {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the slot was never freed");
}

#[tokio::test]
async fn caps_total_connections() {
    let limits = ServerLimits { max_connections: 2, max_connections_per_ip: 2, ..ServerLimits::default() };
    let ctx = Context::new(limited(limits)).start().await;
    let addr = address(&ctx);
    let first = TcpStream::connect(&addr).await.unwrap();
    let second = TcpStream::connect(&addr).await.unwrap();
    let mut stream = TcpStream::connect(&addr).await.unwrap();
    let _ = stream.write_all(INFO_REQUEST).await;
    let mut out = Vec::new();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), stream.read_to_end(&mut out)).await;
    assert!(out.is_empty());
    drop((first, second));
}

#[tokio::test]
async fn closes_connections_that_send_headers_too_slowly() {
    let limits = ServerLimits { header_read_timeout: std::time::Duration::from_millis(200), ..ServerLimits::default() };
    let ctx = Context::new(limited(limits)).start().await;
    let started = std::time::Instant::now();
    let mut stream = TcpStream::connect(address(&ctx)).await.unwrap();
    stream.write_all(b"GET /v1/info HTTP/1.1\r\nHost: cadence\r\n").await.unwrap();
    let mut out = Vec::new();
    let closed = tokio::time::timeout(std::time::Duration::from_secs(5), stream.read_to_end(&mut out)).await;
    assert!(closed.is_ok(), "the server kept a half-sent request open");
    assert!(started.elapsed() < std::time::Duration::from_secs(4));
    assert!(!String::from_utf8_lossy(&out).starts_with("HTTP/1.1 200"));
}

#[tokio::test]
async fn refuses_oversized_request_heads() {
    let ctx = Context::new(RemoteConfig::loopback_for_tests()).start().await;
    let request = format!("GET /v1/info HTTP/1.1\r\nHost: cadence\r\nX-Pad: {}\r\n\r\n", "a".repeat(40 * 1024));
    let answer = raw_exchange(&address(&ctx), request.as_bytes(), std::time::Duration::from_secs(3)).await;
    assert!(!answer.starts_with("HTTP/1.1 200"), "{answer:?}");
}

#[tokio::test]
async fn pair_endpoint_limits_and_errors_match_electron() {
    let limits = ServerLimits { body_read_timeout: std::time::Duration::from_millis(300), ..ServerLimits::default() };
    let ctx = Context::new(limited(limits)).start().await;
    let client = reqwest::Client::new();
    let url = format!("{}/v1/pair", ctx.base);
    let closed = client.post(&url).json(&json!({"code":"123456","deviceName":"Phone"})).send().await.unwrap();
    assert_eq!(closed.status(), 403);
    assert_eq!(closed.json::<Value>().await.unwrap()["error"], "Pairing is not open. Click Pair a phone on the computer.");

    let status = ctx.service.start_pairing().await.unwrap();
    let code = status.pairing.unwrap().code;
    let not_json = client.post(&url).body("nope").send().await.unwrap();
    assert_eq!(not_json.status(), 400);
    assert_eq!(not_json.json::<Value>().await.unwrap()["error"], "expected a JSON body");
    let missing = client.post(&url).json(&json!({"code": code})).send().await.unwrap();
    assert_eq!(missing.status(), 400);
    assert_eq!(missing.json::<Value>().await.unwrap()["error"], "code and deviceName are required");
    let wrong_type = client.post(&url).json(&json!({"code": 123456, "deviceName":"Phone"})).send().await.unwrap();
    assert_eq!(wrong_type.status(), 400);
    let big = client.post(&url).body(format!("{{\"code\":\"{code}\",\"deviceName\":\"{}\"}}", "x".repeat(5000))).send().await.unwrap();
    assert_eq!(big.status(), 400);
    // None of those spent an attempt, and the right code still works, with surrounding space trimmed.
    let wrong = if code == "000000" { "111111" } else { "000000" };
    let miss = client.post(&url).json(&json!({"code": wrong, "deviceName":"Phone"})).send().await.unwrap();
    assert_eq!(miss.status(), 403);
    assert_eq!(miss.json::<Value>().await.unwrap()["error"], "Wrong code. 4 tries left.");
    let ok = client.post(&url).json(&json!({"code": format!(" {code} "), "deviceName":"Phone"})).send().await.unwrap();
    assert_eq!(ok.status(), 200);

    let status = ctx.service.start_pairing().await.unwrap();
    let code = status.pairing.unwrap().code;
    let request = format!(
        "POST /v1/pair HTTP/1.1\r\nHost: cadence\r\nContent-Type: application/json\r\nContent-Length: 60\r\n\r\n{{\"code\":\"{code}"
    );
    let answer = raw_exchange(&address(&ctx), request.as_bytes(), std::time::Duration::from_secs(3)).await;
    assert!(answer.starts_with("HTTP/1.1 400"), "a body that never finishes must be refused: {answer:?}");
    assert!(ctx.service.status().pairing.is_some());
}

#[tokio::test]
async fn closes_pairing_after_too_many_wrong_codes_even_with_the_right_code_after() {
    let ctx = Context::new(RemoteConfig::loopback_for_tests()).start().await;
    let status = ctx.service.start_pairing().await.unwrap();
    let code = status.pairing.unwrap().code;
    let wrong = if code == "000000" { "111111" } else { "000000" };
    let client = reqwest::Client::new();
    let url = format!("{}/v1/pair", ctx.base);
    let mut last = Value::Null;
    for _ in 0..PAIRING_MAX_ATTEMPTS {
        last = client.post(&url).json(&json!({"code": wrong, "deviceName":"Phone"})).send().await.unwrap().json().await.unwrap();
    }
    assert_eq!(last["error"], "Too many wrong codes. Start pairing again on the computer.");
    let late = client.post(&url).json(&json!({"code": code, "deviceName":"Phone"})).send().await.unwrap();
    assert_eq!(late.status(), 403);
    assert!(ctx.service.status().devices.is_empty());
}

#[tokio::test]
async fn authenticates_every_protected_route_and_forgets_revoked_tokens() {
    let ctx = Context::new(RemoteConfig::loopback_for_tests()).start().await;
    let paired = ctx.pair().await;
    let client = reqwest::Client::new();
    let base = &ctx.base;

    // The phone app probes with HEAD and a token in the query: 401 means removed, 404 means a good token.
    assert_eq!(client.head(format!("{base}/v1/media/probe")).send().await.unwrap().status(), 401);
    assert_eq!(client.head(format!("{base}/v1/media/probe?t=wrong")).send().await.unwrap().status(), 401);
    assert_eq!(client.head(format!("{base}/v1/media/probe?t={}", paired.token)).send().await.unwrap().status(), 404);
    assert_eq!(client.get(format!("{base}/v1/media/local%3Aabc?t=")).send().await.unwrap().status(), 401);
    assert_eq!(client.get(format!("{base}/v1/artwork/local%3Aabc")).send().await.unwrap().status(), 401);
    let bad_bearer = client.get(format!("{base}/v1/media/local%3Aabc")).header("authorization", "Bearer nope").send().await.unwrap();
    assert_eq!(bad_bearer.status(), 401);
    let basic =
        client.get(format!("{base}/v1/media/local%3Aabc")).header("authorization", format!("Basic {}", paired.token)).send().await.unwrap();
    assert_eq!(basic.status(), 401);
    let head = client.head(format!("{base}/v1/media/local%3Aabc?t={}", paired.token)).send().await.unwrap();
    assert_eq!(head.status(), 200);
    assert_eq!(head.headers().get("content-length").unwrap(), "10");

    // Ids are only looked up, never used as paths.
    for id in ["..%2F..%2Fetc%2Fpasswd", "%2Fetc%2Fpasswd", "local%3Aabc%2F..", "local%3Aabc%00"] {
        let response = client.get(format!("{base}/v1/media/{id}?t={}", paired.token)).send().await.unwrap();
        assert_eq!(response.status(), 404, "{id}");
    }
    for (method, path, status) in
        [("POST", "/v1/info", 404), ("GET", "/v1/pair", 404), ("GET", "/nope", 404), ("DELETE", "/v1/media/x", 404)]
    {
        let response = client.request(method.parse().unwrap(), format!("{base}{path}")).send().await.unwrap();
        assert_eq!(response.status(), status, "{method} {path}");
    }

    // Only a real WebSocket upgrade reaches /v1/live; a plain request is an unknown route.
    assert_eq!(client.get(format!("{base}/v1/live?t={}", paired.token)).send().await.unwrap().status(), 404);
    assert!(TestSocket::connect(base, "wrong").await.is_err());
    assert!(TestSocket::connect(base, "").await.is_err());
    let socket = TestSocket::connect(base, &paired.token).await.unwrap();
    until(|| socket.messages().iter().any(|m| m["kind"] == "hello")).await;

    ctx.service.revoke(&paired.device_id).await.unwrap();
    assert_eq!(client.head(format!("{base}/v1/media/probe?t={}", paired.token)).send().await.unwrap().status(), 401);
    assert_eq!(client.get(format!("{base}/v1/media/local%3Aabc?t={}", paired.token)).send().await.unwrap().status(), 401);
}

#[tokio::test]
async fn refuses_oversized_websocket_messages() {
    let ctx = Context::new(RemoteConfig::loopback_for_tests()).start().await;
    let paired = ctx.pair().await;
    let mut socket = TestSocket::connect(&ctx.base, &paired.token).await.unwrap();
    until(|| socket.messages().iter().any(|m| m["kind"] == "hello")).await;
    let big = "x".repeat(70 * 1024);
    let _ = socket.writer.send(tungstenite::Message::Text(json!({"kind":"ping","pad":big}).to_string().into())).await;
    until(|| !ctx.service.status().devices[0].online).await;
    assert!(ctx.host.commands().is_empty());
}

#[tokio::test]
async fn drops_a_phone_that_stops_reading_instead_of_buffering_for_it() {
    let limits = ServerLimits { write_timeout: std::time::Duration::from_millis(300), ..ServerLimits::default() };
    let ctx = Context::new(limited(limits)).start().await;
    let paired = ctx.pair().await;
    let url = format!("{}/v1/live?t={}", ctx.base.replacen("http", "ws", 1), paired.token);
    // Connected and never polled: its TCP buffers fill and stay full.
    let (stalled, _) = connect_async(url).await.unwrap();
    until(|| ctx.service.status().devices[0].online).await;
    let items = vec![queue_item(ctx.host.track.clone()); 600];
    let queue = Arc::new(QueueState {
        owner: cadence_protocol::QueueOwner::Coordinator,
        items,
        current_index: 0,
        shuffle: false,
        shuffle_order: None,
        repeat: RepeatMode::Off,
    });
    for _ in 0..200 {
        ctx.host.emit(CoordinatorEvent::Queue { queue: queue.clone() });
        if !ctx.service.status().devices[0].online {
            break;
        }
        tokio::task::yield_now().await;
    }
    for _ in 0..300 {
        if !ctx.service.status().devices[0].online {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(!ctx.service.status().devices[0].online, "a phone that stopped reading was kept");
    drop(stalled);
    // The server is still serving everyone else.
    let info = reqwest::get(format!("{}/v1/info", ctx.base)).await.unwrap();
    assert_eq!(info.status(), 200);
}

fn pattern(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i.wrapping_mul(31) % 251) as u8).collect()
}

#[tokio::test]
async fn streams_large_files_in_chunks_and_survives_phones_that_leave_mid_stream() {
    let ctx = Context::new(RemoteConfig::loopback_for_tests()).start().await;
    let paired = ctx.pair().await;
    let data = pattern(3 * 1024 * 1024 + 17);
    std::fs::write(ctx._dir.path().join("song.flac"), &data).unwrap();
    let client = reqwest::Client::new();
    let url = format!("{}/v1/media/local%3Aabc?t={}", ctx.base, paired.token);

    let whole = client.get(&url).send().await.unwrap();
    assert_eq!(whole.status(), 200);
    assert_eq!(whole.headers().get("accept-ranges").unwrap(), "bytes");
    assert_eq!(whole.bytes().await.unwrap().as_ref(), data.as_slice());

    let middle = client.get(&url).header("range", "bytes=1000000-2000000").send().await.unwrap();
    assert_eq!(middle.status(), 206);
    assert_eq!(middle.headers().get("content-range").unwrap().to_str().unwrap(), format!("bytes 1000000-2000000/{}", data.len()));
    assert_eq!(middle.bytes().await.unwrap().as_ref(), &data[1_000_000..=2_000_000]);

    let tail = client.get(&url).header("range", "bytes=-100").send().await.unwrap();
    assert_eq!(tail.status(), 206);
    assert_eq!(tail.bytes().await.unwrap().as_ref(), &data[data.len() - 100..]);

    let past = client.get(&url).header("range", format!("bytes={}-", data.len())).send().await.unwrap();
    assert_eq!(past.status(), 416);
    assert_eq!(past.headers().get("content-range").unwrap().to_str().unwrap(), format!("bytes */{}", data.len()));

    // Read a little and walk away, as a phone skipping tracks does.
    for _ in 0..5 {
        let mut stream = TcpStream::connect(address(&ctx)).await.unwrap();
        let request = format!("GET /v1/media/local%3Aabc?t={} HTTP/1.1\r\nHost: cadence\r\n\r\n", paired.token);
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut buf = [0u8; 4096];
        let _ = stream.read(&mut buf).await.unwrap();
    }
    assert_eq!(client.get(format!("{}/v1/info", ctx.base)).send().await.unwrap().status(), 200);

    // A stalled download must not hold the server up when sync is turned off.
    let mut stalled = TcpStream::connect(address(&ctx)).await.unwrap();
    let request = format!("GET /v1/media/local%3Aabc?t={} HTTP/1.1\r\nHost: cadence\r\n\r\n", paired.token);
    stalled.write_all(request.as_bytes()).await.unwrap();
    let mut first = [0u8; 16];
    stalled.read_exact(&mut first).await.unwrap();
    let off = tokio::time::timeout(std::time::Duration::from_secs(3), ctx.service.set_enabled(false)).await;
    assert!(off.is_ok(), "turning sync off waited on a stalled download");
    until_refused(&address(&ctx)).await;
}

fn sha256_hex(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

#[tokio::test]
async fn reads_and_writes_the_remote_section_the_electron_app_uses() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(SettingsStore::new(dir.path()));
    let token = "phone-token-from-electron";
    let hash = sha256_hex(token);
    store
        .save_section(
            "remote",
            json!({
                "enabled": true, "port": 47820, "hostId": "3f0c2a44-7a0e-4c3a-9a64-0c5b6a1f9d10", "future": "kept out",
                "devices": [
                    {"id":"d1","name":"Pixel","tokenHash":hash,"pairedAtMs":1700000000000i64,"lastSeenAtMs":null},
                    {"id":"d2","name":"Upper","tokenHash":hash.to_uppercase(),"pairedAtMs":1,"lastSeenAtMs":2},
                    {"id":"d3","name":"Short","tokenHash":"abcd","pairedAtMs":1,"lastSeenAtMs":2},
                    {"id":"d4","name":"No seen","tokenHash":hash,"pairedAtMs":1},
                    "junk"
                ]
            }),
        )
        .unwrap();
    let devices = RemoteDevices::new(store.clone());
    assert!(devices.enabled());
    assert_eq!(devices.port(), 47820);
    assert_eq!(devices.host_id(), "3f0c2a44-7a0e-4c3a-9a64-0c5b6a1f9d10");
    assert_eq!(devices.authenticate(token).unwrap().id, "d1");
    assert!(devices.authenticate("").is_none());
    assert!(devices.authenticate(&hash).is_none(), "the stored hash must not work as a token");
    assert!(devices.authenticate(&format!("{token} ")).is_none());

    let saved = store.load_section("remote").unwrap();
    let mut keys = saved.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    keys.sort();
    assert_eq!(keys, ["devices", "enabled", "hostId", "port"]);
    let stored = saved["devices"].as_array().unwrap();
    assert_eq!(stored.len(), 1);
    let mut keys = stored[0].as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    keys.sort();
    assert_eq!(keys, ["id", "lastSeenAtMs", "name", "pairedAtMs", "tokenHash"]);
    assert!(stored[0]["lastSeenAtMs"].is_null());
    assert_eq!(stored[0]["pairedAtMs"].as_f64(), Some(1_700_000_000_000.0));

    // A blank profile mints a stable host id and starts disabled on the default port.
    let blank = tempfile::tempdir().unwrap();
    let blank_store = Arc::new(SettingsStore::new(blank.path()));
    let first = RemoteDevices::new(blank_store.clone());
    assert!(!first.enabled());
    assert_eq!(first.port(), cadence_protocol::REMOTE_DEFAULT_PORT);
    assert_eq!(first.host_id().len(), 36);
    assert_eq!(RemoteDevices::new(blank_store).host_id(), first.host_id());
}

#[tokio::test]
async fn stores_only_the_hash_of_a_new_token() {
    let ctx = Context::new(RemoteConfig::loopback_for_tests()).start().await;
    let paired = ctx.pair().await;
    let saved = ctx.store.load_section("remote").unwrap();
    assert_eq!(saved["devices"][0]["tokenHash"], sha256_hex(&paired.token));
    assert!(!saved.to_string().contains(&paired.token));
    assert_eq!(paired.token.len(), 43, "32 random bytes as unpadded base64url");
    assert!(paired.token.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
    let other = ctx.pair().await;
    assert_ne!(other.token, paired.token);
    assert_ne!(other.device_id, paired.device_id);
}

#[tokio::test]
async fn overlapping_enable_calls_start_one_listener() {
    let ctx = Context::new(RemoteConfig::loopback_for_tests());
    let (a, b, c) = tokio::join!(ctx.service.set_enabled(true), ctx.service.set_enabled(true), ctx.service.set_enabled(true));
    let ports = [a, b, c].map(|status| match status.unwrap().server {
        RemoteServerState::On { port, .. } => port,
        other => panic!("not on: {other:?}"),
    });
    assert!(ports.iter().all(|port| *port == ports[0]));
    let addr = format!("127.0.0.1:{}", ports[0]);
    assert!(TcpStream::connect(&addr).await.is_ok());
    ctx.service.set_enabled(false).await.unwrap();
    until_refused(&addr).await;
}
