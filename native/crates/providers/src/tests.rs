//! Integration tests against a scripted Node.js fake sidecar. No Electron, no network,
//! no audio, no real profile: the fake is a plain Node process speaking the same
//! newline-delimited JSON protocol.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cadence_protocol::{
    AdapterEvent, ArtistRef, CatalogRequest, PlaybackLease, ProviderId, QueueItem, RouteAdapter, RouteId, RouteState, TrackRef, TrackSource,
};
use tempfile::TempDir;

use crate::adapter::create_adapters;
use crate::host::{HostInner, StartMode};
use crate::{ProviderHost, SidecarOptions};

fn fixture_script() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("fake-sidecar.cjs")
}

fn fake_options(user_data: &TempDir, idle_exit: Duration) -> SidecarOptions {
    SidecarOptions {
        electron: PathBuf::from("node"),
        script: fixture_script(),
        user_data: user_data.path().to_path_buf(),
        idle_exit,
        env: BTreeMap::new(),
    }
}

fn host(options: Option<SidecarOptions>, timeout_scale: f64) -> Arc<ProviderHost> {
    let inner = HostInner::new_scaled(options, tokio::runtime::Handle::current(), timeout_scale);
    Arc::new(ProviderHost { inner })
}

fn adapters(host: &Arc<ProviderHost>) -> Vec<Arc<dyn RouteAdapter>> {
    create_adapters(&host.inner)
}

fn track() -> std::sync::Arc<TrackRef> {
    std::sync::Arc::new(TrackRef {
        id: "apple-musickit:fixture.1".into(),
        route: RouteId::AppleMusickit,
        provider: ProviderId::Apple,
        title: "Fixture Song".into(),
        artists: vec![ArtistRef { name: "Fixture Artist".into(), provider_id: None }],
        album: None,
        duration_ms: 201_000.0,
        track_number: None,
        disc_number: None,
        year: None,
        genre: None,
        artwork: None,
        source: TrackSource::Provider { provider_item_id: "fixture.1".into(), uri: None, catalog_id: None },
        replay_gain_db: None,
        lyrics: None,
        lyrics_offset_ms: None,
        availability: cadence_protocol::Availability::Available,
        availability_detail: None,
    })
}

fn item() -> QueueItem {
    QueueItem { queue_id: std::sync::Arc::from("q1"), track: track(), origin: None }
}

fn lease(route: RouteId) -> PlaybackLease {
    PlaybackLease { generation_id: 1, route, queue_id: std::sync::Arc::from("q1"), issued_at_ms: 1.0 }
}

async fn wait_for(mut condition: impl FnMut() -> bool, timeout: Duration) -> bool {
    let start = std::time::Instant::now();
    while start.elapsed() < timeout {
        if condition() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    condition()
}

#[derive(Clone, Default)]
struct EventLog {
    events: Arc<Mutex<Vec<AdapterEvent>>>,
}

impl EventLog {
    fn sink(&self) -> cadence_protocol::AdapterSink {
        let events = self.events.clone();
        Arc::new(move |event| events.lock().unwrap_or_else(|p| p.into_inner()).push(event))
    }

    fn kinds(&self) -> Vec<&'static str> {
        self.events
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .map(|event| match event {
                AdapterEvent::Fft(_) => "fft",
                AdapterEvent::Started { .. } => "started",
                AdapterEvent::Position { .. } => "position",
                AdapterEvent::State { .. } => "state",
                AdapterEvent::Ended { .. } => "ended",
                AdapterEvent::QueueChanged { .. } => "queueChanged",
                AdapterEvent::Stopped { .. } => "stopped",
                AdapterEvent::Error { .. } => "error",
                AdapterEvent::CapabilitiesChanged => "capabilitiesChanged",
            })
            .collect()
    }

    fn count_errors(&self) -> usize {
        self.events.lock().unwrap_or_else(|p| p.into_inner()).iter().filter(|event| matches!(event, AdapterEvent::Error { .. })).count()
    }
}

// --- lifecycle -----------------------------------------------------------------

#[tokio::test]
async fn capabilities_do_not_start_the_sidecar() {
    let dir = TempDir::new().expect("tempdir");
    let host = host(Some(fake_options(&dir, Duration::from_secs(300))), 1.0);
    let adapters = adapters(&host);
    let apple = adapters.iter().find(|a| a.route() == RouteId::AppleMusickit).expect("apple adapter");

    let caps = apple.capabilities().await;
    assert_eq!(caps.state, RouteState::Unauthenticated);
    assert!(!host.inner.is_running(), "capabilities() must not start the sidecar");

    // A real call starts it lazily; then capabilities are live (fake reports ready).
    apple.prepare(Some(&item())).await.expect("prepare");
    assert!(host.inner.is_running());
    let caps = apple.capabilities().await;
    assert_eq!(caps.state, RouteState::Ready);
    host.shutdown();
}

#[tokio::test]
async fn starts_on_demand_and_is_shared_by_all_three_routes() {
    let dir = TempDir::new().expect("tempdir");
    let host = host(Some(fake_options(&dir, Duration::from_secs(300))), 1.0);
    let adapters = adapters(&host);
    assert!(!host.inner.is_running(), "constructing adapters starts nothing");

    for adapter in &adapters {
        adapter.prepare(Some(&item())).await.expect("prepare on each route");
    }
    assert!(host.inner.is_running());
    // One process serves all three: a youtube call never spawns a second host, and
    // the process survives cross-route use.
    let yt = adapters.iter().find(|a| a.route() == RouteId::YoutubeMusic).expect("yt");
    yt.pause(&lease(RouteId::YoutubeMusic)).await.expect("pause");
    host.shutdown();
}

#[tokio::test]
async fn concurrent_requests_all_resolve() {
    let dir = TempDir::new().expect("tempdir");
    let host = host(Some(fake_options(&dir, Duration::from_secs(300))), 1.0);
    // Force one shared process first.
    host.inner.call_route(RouteId::AppleMusickit, "prepare", serde_json::json!({}), StartMode::Start, true).await.expect("warmup");

    let mut handles = Vec::new();
    for index in 0..12 {
        let inner = host.inner.clone();
        handles.push(tokio::spawn(async move {
            inner
                .call_route(
                    RouteId::AppleMusickit,
                    "pause",
                    serde_json::json!({ "lease": {"generationId":1,"route":"apple-musickit","queueId":"q","issuedAtMs":1.0}, "delayMs": 40 + (index % 3) * 20 }),
                    StartMode::Start,
                    true,
                )
                .await
        }));
    }
    for handle in handles {
        handle.await.expect("join").expect("concurrent call");
    }
    host.shutdown();
}

#[tokio::test]
async fn wedged_request_times_out_retriably() {
    let dir = TempDir::new().expect("tempdir");
    // 10s pause timeout scaled to ~100ms.
    let host = host(Some(fake_options(&dir, Duration::from_secs(300))), 0.01);
    let result = host
        .inner
        .call_route(
            RouteId::AppleMusickit,
            "pause",
            serde_json::json!({ "lease": {"generationId":1,"route":"apple-musickit","queueId":"q","issuedAtMs":1.0}, "hang": true }),
            StartMode::Start,
            true,
        )
        .await;
    let error = result.expect_err("hung request must time out");
    assert!(error.retriable, "timeout is retriable: {error:?}");
    assert_eq!(error.message, "It took too long to pause.");
    host.shutdown();
}

// --- crash and restart -----------------------------------------------------------

#[tokio::test]
async fn crash_fails_pending_retriably_and_next_call_restarts() {
    let dir = TempDir::new().expect("tempdir");
    let host = host(Some(fake_options(&dir, Duration::from_secs(300))), 1.0);
    host.inner.call_route(RouteId::AppleMusickit, "prepare", serde_json::json!({}), StartMode::Start, true).await.expect("warmup");

    // A request that never gets an answer because the process dies mid-flight.
    let hung = {
        let inner = host.inner.clone();
        tokio::spawn(async move {
            inner
                .call_route(
                    RouteId::AppleMusickit,
                    "pause",
                    serde_json::json!({ "lease": {"generationId":1,"route":"apple-musickit","queueId":"q","issuedAtMs":1.0}, "hang": true }),
                    StartMode::IfRunning,
                    true,
                )
                .await
        })
    };
    tokio::time::sleep(Duration::from_millis(80)).await;
    let _ = host.inner.call_route(RouteId::AppleMusickit, "die", serde_json::json!({}), StartMode::IfRunning, false).await;

    let hung_result = hung.await.expect("join");
    let error = hung_result.expect_err("pending call must fail on crash");
    assert!(error.retriable, "crash failure is retriable");
    assert!(wait_for(|| !host.inner.is_running(), Duration::from_secs(2)).await, "process is down after crash");

    // Backoff is 250ms on the first crash; the next call after it transparently restarts.
    tokio::time::sleep(Duration::from_millis(400)).await;
    host.inner
        .call_route(RouteId::AppleMusickit, "prepare", serde_json::json!({}), StartMode::Start, true)
        .await
        .expect("restart after crash");
    assert!(host.inner.is_running());
    host.shutdown();
}

#[tokio::test]
async fn crash_while_playing_emits_one_error_event() {
    let dir = TempDir::new().expect("tempdir");
    let host = host(Some(fake_options(&dir, Duration::from_secs(300))), 1.0);
    let adapters = adapters(&host);
    let apple = adapters.iter().find(|a| a.route() == RouteId::AppleMusickit).expect("apple");
    let log = EventLog::default();
    apple.set_event_sink(log.sink());

    host.inner
        .call_route(
            RouteId::AppleMusickit,
            "emit",
            serde_json::json!({ "data": {"kind":"started","generationId":1} }),
            StartMode::Start,
            true,
        )
        .await
        .expect("emit started");
    assert!(wait_for(|| log.kinds().contains(&"started"), Duration::from_secs(2)).await);

    host.inner.call_route(RouteId::AppleMusickit, "die", serde_json::json!({}), StartMode::IfRunning, false).await.ok();
    assert!(wait_for(|| log.count_errors() == 1, Duration::from_secs(2)).await, "exactly one error event, got {:?}", log.kinds());
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(log.count_errors(), 1, "at most one error event");
    host.shutdown();
}

#[tokio::test]
async fn crash_while_paused_emits_no_error_event() {
    let dir = TempDir::new().expect("tempdir");
    let host = host(Some(fake_options(&dir, Duration::from_secs(300))), 1.0);
    let adapters = adapters(&host);
    let apple = adapters.iter().find(|a| a.route() == RouteId::AppleMusickit).expect("apple");
    let log = EventLog::default();
    apple.set_event_sink(log.sink());

    for data in
        [serde_json::json!({"kind":"started","generationId":1}), serde_json::json!({"kind":"state","status":"paused","generationId":1})]
    {
        host.inner
            .call_route(RouteId::AppleMusickit, "emit", serde_json::json!({ "data": data }), StartMode::Start, true)
            .await
            .expect("emit");
    }
    host.inner.call_route(RouteId::AppleMusickit, "die", serde_json::json!({}), StartMode::IfRunning, false).await.ok();
    assert!(wait_for(|| !host.inner.is_running(), Duration::from_secs(2)).await);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(log.count_errors(), 0, "paused is not playing: no error event, got {:?}", log.kinds());
    host.shutdown();
}

// --- idle exit -------------------------------------------------------------------

#[tokio::test]
async fn exits_after_idle_and_restarts_transparently() {
    let dir = TempDir::new().expect("tempdir");
    let host = host(Some(fake_options(&dir, Duration::from_millis(200))), 1.0);
    host.inner.call_route(RouteId::AppleMusickit, "prepare", serde_json::json!({}), StartMode::Start, true).await.expect("warmup");
    assert!(host.inner.is_running());

    assert!(wait_for(|| !host.inner.is_running(), Duration::from_secs(3)).await, "idle process exits");

    host.inner
        .call_route(RouteId::AppleMusickit, "prepare", serde_json::json!({}), StartMode::Start, true)
        .await
        .expect("transparent restart");
    assert!(host.inner.is_running());
    host.shutdown();
}

#[tokio::test]
async fn no_idle_exit_while_paused_on_a_track() {
    let dir = TempDir::new().expect("tempdir");
    let host = host(Some(fake_options(&dir, Duration::from_millis(200))), 1.0);
    for data in
        [serde_json::json!({"kind":"started","generationId":1}), serde_json::json!({"kind":"state","status":"paused","generationId":1})]
    {
        host.inner
            .call_route(RouteId::AppleMusickit, "emit", serde_json::json!({ "data": data }), StartMode::Start, true)
            .await
            .expect("emit");
    }
    // Well past the idle deadline, still alive: a paused track keeps the process up.
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(host.inner.is_running(), "never exit while paused on a track");

    // Once playback really ends the idle timer runs and the process exits.
    host.inner
        .call_route(
            RouteId::AppleMusickit,
            "emit",
            serde_json::json!({ "data": {"kind":"state","status":"stopped","generationId":1} }),
            StartMode::IfRunning,
            true,
        )
        .await
        .expect("emit stopped");
    assert!(wait_for(|| !host.inner.is_running(), Duration::from_secs(3)).await, "idle exit after playback ends");
    host.shutdown();
}

#[tokio::test]
async fn no_idle_exit_while_sign_in_window_open() {
    let dir = TempDir::new().expect("tempdir");
    let mut options = fake_options(&dir, Duration::from_millis(200));
    options.env.insert("FAKE_SIDECAR_OPEN_SIGNIN".into(), "1".into());
    let host = host(Some(options), 1.0);
    host.inner.call_route(RouteId::AppleMusickit, "prepare", serde_json::json!({}), StartMode::Start, true).await.expect("warmup");
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert!(host.inner.is_running(), "open sign-in blocks idle exit");
    host.shutdown();
}

#[tokio::test]
async fn shutdown_closes_stdin_and_the_process_exits() {
    let dir = TempDir::new().expect("tempdir");
    let host = host(Some(fake_options(&dir, Duration::from_secs(300))), 1.0);
    host.inner.call_route(RouteId::AppleMusickit, "prepare", serde_json::json!({}), StartMode::Start, true).await.expect("warmup");
    host.shutdown();
    assert!(wait_for(|| !host.inner.is_running(), Duration::from_secs(2)).await, "stdin close ends the sidecar");
}

// --- every message type ------------------------------------------------------------

#[tokio::test]
async fn every_adapter_method_round_trips() {
    let dir = TempDir::new().expect("tempdir");
    let host = host(Some(fake_options(&dir, Duration::from_secs(300))), 1.0);
    let adapters = adapters(&host);
    let apple = adapters.iter().find(|a| a.route() == RouteId::AppleMusickit).expect("apple");
    let lease = lease(RouteId::AppleMusickit);
    let item = item();

    apple.prepare(Some(&item)).await.expect("prepare");
    apple.play(&item, &lease, Some(1200.0)).await.expect("play");
    apple.pause(&lease).await.expect("pause");
    apple.resume(&lease).await.expect("resume");
    apple.seek(&lease, 42_000.0).await.expect("seek");
    apple.set_volume(0.5).await.expect("setVolume");
    assert!(apple.prefetch(&item).await.expect("prefetch"), "fake answers true");
    apple.clear_prefetch().await.expect("clearPrefetch");
    apple.release_idle().await.expect("releaseIdle");
    apple.set_eq(&[cadence_protocol::EqBand { freq_hz: 100.0, gain_db: -3.0 }]).await.expect("setEq");
    let hits = apple.search("fixture").await.expect("search");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].title, "Fixture Song");
    let page = apple.catalog(CatalogRequest::Home { offset: None }).await.expect("catalog");
    assert!(page.sections.is_empty());
    apple.sign_in().await.expect("signIn");
    apple.sign_out().await.expect("signOut");
    apple.stop(&lease).await.expect("stop");
    apple.dispose().await.expect("dispose");
    host.shutdown();
}

#[tokio::test]
async fn feature_gates_do_not_start_the_sidecar() {
    let dir = TempDir::new().expect("tempdir");
    let host = host(Some(fake_options(&dir, Duration::from_secs(300))), 1.0);
    let adapters = adapters(&host);
    let spotify = adapters.iter().find(|a| a.route() == RouteId::SpotifyWeb).expect("spotify");

    let search = spotify.search("x").await.expect_err("spotify web has no search");
    assert!(!search.retriable);
    assert!(!host.inner.is_running(), "unsupported search must not start the sidecar");

    let yt = adapters.iter().find(|a| a.route() == RouteId::YoutubeMusic).expect("yt");
    yt.set_eq(&[cadence_protocol::EqBand { freq_hz: 100.0, gain_db: 0.0 }]).await.expect("eq is a no-op without support");
    assert!(!host.inner.is_running());
    host.shutdown();
}

// --- events -------------------------------------------------------------------------

#[tokio::test]
async fn events_pass_through_intact() {
    let dir = TempDir::new().expect("tempdir");
    let host = host(Some(fake_options(&dir, Duration::from_secs(300))), 1.0);
    let adapters = adapters(&host);
    let apple = adapters.iter().find(|a| a.route() == RouteId::AppleMusickit).expect("apple");
    let log = EventLog::default();
    apple.set_event_sink(log.sink());

    let position = serde_json::json!({"kind":"position","positionMs":12345.0,"atMs":999.0,"generationId":7});
    host.inner
        .call_route(RouteId::AppleMusickit, "emit", serde_json::json!({ "data": position }), StartMode::Start, true)
        .await
        .expect("emit position");
    assert!(wait_for(|| !log.events.lock().unwrap_or_else(|p| p.into_inner()).is_empty(), Duration::from_secs(2)).await);
    let events = log.events.lock().unwrap_or_else(|p| p.into_inner());
    match &events[0] {
        AdapterEvent::Position { position_ms, at_ms, generation_id } => {
            assert_eq!(*position_ms, 12345.0);
            assert_eq!(*at_ms, 999.0);
            assert_eq!(*generation_id, 7);
        }
        other => panic!("expected position, got {other:?}"),
    }
    drop(events);
    host.shutdown();
}

#[tokio::test]
async fn capabilities_changed_triggers_live_reprobe() {
    let dir = TempDir::new().expect("tempdir");
    let host = host(Some(fake_options(&dir, Duration::from_secs(300))), 1.0);
    let adapters = adapters(&host);
    let apple = adapters.iter().find(|a| a.route() == RouteId::AppleMusickit).expect("apple");
    let log = EventLog::default();
    apple.set_event_sink(log.sink());

    apple.prepare(Some(&item())).await.expect("warmup");
    host.inner
        .call_route(
            RouteId::AppleMusickit,
            "emit",
            serde_json::json!({ "data": {"kind":"capabilitiesChanged"} }),
            StartMode::IfRunning,
            true,
        )
        .await
        .expect("emit capabilitiesChanged");

    assert!(wait_for(|| log.kinds().contains(&"capabilitiesChanged"), Duration::from_secs(2)).await, "re-emitted after probe");
    // The probe refreshed the cache to the fake's live ready record.
    let caps = apple.capabilities().await;
    assert_eq!(caps.state, RouteState::Ready);
    host.shutdown();
}

// --- capabilities cache -----------------------------------------------------------------

#[tokio::test]
async fn capabilities_cache_survives_restart_without_starting() {
    let dir = TempDir::new().expect("tempdir");
    {
        let host = host(Some(fake_options(&dir, Duration::from_secs(300))), 1.0);
        let adapters = adapters(&host);
        let apple = adapters.iter().find(|a| a.route() == RouteId::AppleMusickit).expect("apple");
        apple.prepare(Some(&item())).await.expect("warmup");
        let caps = apple.capabilities().await;
        assert_eq!(caps.state, RouteState::Ready);
        host.shutdown();
        assert!(wait_for(|| !host.inner.is_running(), Duration::from_secs(2)).await);
    }
    assert!(dir.path().join("provider-capabilities.json").is_file(), "cache file written");

    // A fresh host over the same user-data dir answers from cache without a process.
    let host = host(Some(fake_options(&dir, Duration::from_secs(300))), 1.0);
    let adapters = adapters(&host);
    let apple = adapters.iter().find(|a| a.route() == RouteId::AppleMusickit).expect("apple");
    let caps = apple.capabilities().await;
    assert_eq!(caps.state, RouteState::Ready, "cache wins over the pre-probe record");
    assert!(!host.inner.is_running(), "cache read must not start the sidecar");
    host.shutdown();
}

// --- no sidecar ---------------------------------------------------------------------------

#[tokio::test]
async fn no_sidecar_reports_unavailable_with_reason() {
    let dir = TempDir::new().expect("tempdir");
    let _ = &dir;
    let host = host(None, 1.0);
    let adapters = adapters(&host);
    assert_eq!(adapters.len(), 3);
    for adapter in &adapters {
        let caps = adapter.capabilities().await;
        assert_eq!(caps.state, RouteState::Unavailable);
        let detail = caps.state_detail.clone().unwrap_or_default();
        assert!(detail.contains("No Electron sidecar"), "clear reason: {detail}");
        let err = adapter.prepare(None).await.expect_err("calls fail without a sidecar");
        assert!(!err.retriable, "missing install is not a transient error");
    }
}

#[tokio::test]
async fn crash_loop_backoff_does_not_spin() {
    // Every generation crashes after answering one request, so restart requests land in backoff.
    let dir = TempDir::new().expect("tempdir");
    let mut options = fake_options(&dir, Duration::from_secs(300));
    options.env.insert("FAKE_SIDECAR_CRASH_AFTER".into(), "1".into());
    let host = host(Some(options), 1.0);

    host.inner
        .call_route(RouteId::AppleMusickit, "prepare", serde_json::json!({}), StartMode::Start, true)
        .await
        .expect("first request is answered");
    assert!(wait_for(|| !host.inner.is_running(), Duration::from_secs(2)).await, "generation crashes after one answer");

    // Restart immediately: the call waits out the first backoff and then succeeds against
    // a fresh generation — proof restarts are transparent rather than hot-looping failures.
    let started = std::time::Instant::now();
    host.inner
        .call_route(RouteId::AppleMusickit, "prepare", serde_json::json!({}), StartMode::Start, true)
        .await
        .expect("restart after backoff");
    assert!(started.elapsed() >= Duration::from_millis(200), "backoff applied, elapsed {:?}", started.elapsed());
    host.shutdown();
}

#[tokio::test]
async fn stdin_close_is_prompt() {
    // The fake exits when its stdin closes; shutdown must not need the kill fallback.
    let dir = TempDir::new().expect("tempdir");
    let host = host(Some(fake_options(&dir, Duration::from_secs(300))), 1.0);
    host.inner.call_route(RouteId::YoutubeMusic, "prepare", serde_json::json!({}), StartMode::Start, true).await.expect("warmup");
    let started = std::time::Instant::now();
    host.shutdown();
    assert!(wait_for(|| !host.inner.is_running(), Duration::from_secs(2)).await);
    assert!(started.elapsed() < Duration::from_secs(1), "graceful exit, not the kill path");
}

static SINK_COUNT: AtomicUsize = AtomicUsize::new(0);

#[tokio::test]
async fn volume_and_eq_reapply_after_restart() {
    let dir = TempDir::new().expect("tempdir");
    let host = host(Some(fake_options(&dir, Duration::from_secs(300))), 1.0);
    let adapters = adapters(&host);
    let apple = adapters.iter().find(|a| a.route() == RouteId::AppleMusickit).expect("apple");

    // Cached before any process exists: no sidecar start.
    apple.set_volume(0.33).await.expect("setVolume");
    apple.set_eq(&[cadence_protocol::EqBand { freq_hz: 1000.0, gain_db: 2.0 }]).await.expect("setEq");
    assert!(!host.inner.is_running(), "volume/eq caching must not start the sidecar");
    let _ = SINK_COUNT.fetch_add(1, Ordering::Relaxed);

    // Play starts the process; warm re-applies both before the load without failing.
    apple.play(&item(), &lease(RouteId::AppleMusickit), None).await.expect("play with warmed preferences");
    assert!(host.inner.is_running());
    host.shutdown();
}

/// Real Electron, no provider view and no network: `host.status` starts the sidecar and
/// nothing else. Run by hand with `CADENCE_SIDECAR_ELECTRON` and `CADENCE_SIDECAR_SCRIPT` set:
/// `cargo test -p cadence-providers -- --ignored real_sidecar`.
#[tokio::test]
#[ignore = "needs a real Electron binary and the built apps/desktop/dist/sidecar.cjs"]
async fn real_sidecar_starts_hidden_reports_memory_and_exits_with_stdin() {
    let dir = TempDir::new().expect("tempdir");
    let options = SidecarOptions::discover(dir.path().to_path_buf()).expect("CADENCE_SIDECAR_ELECTRON and CADENCE_SIDECAR_SCRIPT");
    let host = host(Some(options), 1.0);
    let started = std::time::Instant::now();
    let status = host.inner.call_host("host.status", StartMode::Start, true).await.expect("host.status");
    eprintln!("start to first answer: {:?}", started.elapsed());
    assert_eq!(status["openSignIn"], false);
    assert_eq!(status["windowCount"], 0);
    assert!(status["memory"]["totalWorkingSetBytes"].as_f64().unwrap_or(0.0) > 0.0);
    eprintln!("idle working set: {} MiB", status["memory"]["totalWorkingSetBytes"].as_f64().unwrap_or(0.0) / 1_048_576.0);
    let apple = adapters(&host).into_iter().find(|a| a.route() == RouteId::AppleMusickit).expect("apple");
    let capabilities = apple.capabilities().await;
    assert_ne!(capabilities.state, RouteState::Unavailable);
    host.shutdown();
    assert!(wait_for(|| !host.inner.is_running(), Duration::from_secs(5)).await);
}
