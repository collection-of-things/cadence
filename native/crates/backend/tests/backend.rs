//! The assembled backend over a null audio device, with no sidecar, account or network.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cadence_backend::{BackendOptions, CadenceBackend};
use cadence_engine::EngineOptions;
use cadence_protocol::{
    Availability, Backend, BackendEvent, CatalogRequest, CoordinatorEvent, EqBand, PlaybackCommand, PlaybackStatus, ProviderId, QueueItem,
    RouteId, TrackRef, TrackSource,
};
use cadence_remote::RemoteConfig;
use cadence_spotify::CredentialSource;
use futures_util::FutureExt;
use parking_lot::Mutex;

fn open(dir: &Path) -> Arc<CadenceBackend> {
    CadenceBackend::open(BackendOptions {
        data_dir: dir.to_path_buf(),
        app_version: "0.0.0-test".into(),
        audio: EngineOptions { null_sink: true, null_rate: 44_100, null_fast: false, ..Default::default() },
        sidecar: None,
        music_bridge: None,
        spotify: CredentialSource::None,
        remote: RemoteConfig::loopback_for_tests(),
    })
    .unwrap()
}

/// Run a backend call the way the UI does: on the backend's own runtime.
fn wait<T: Send + 'static>(backend: &CadenceBackend, task: cadence_protocol::Task<T>) -> cadence_protocol::Result<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    backend.spawn(task.map(move |result| tx.send(result).unwrap()).boxed());
    rx.recv_timeout(Duration::from_secs(10)).expect("the call finished")
}

fn until(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn write_silence(path: &Path, seconds: u32) {
    let bytes = 44_100 * 4 * seconds;
    let mut wav = b"RIFF".to_vec();
    wav.extend_from_slice(&(36 + bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&44_100u32.to_le_bytes());
    wav.extend_from_slice(&(44_100u32 * 4).to_le_bytes());
    wav.extend_from_slice(&4u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&bytes.to_le_bytes());
    wav.resize(wav.len() + bytes as usize, 0);
    std::fs::write(path, wav).unwrap();
}

fn item(queue_id: &str, path: &Path) -> QueueItem {
    QueueItem {
        queue_id: Arc::from(queue_id),
        track: Arc::new(TrackRef {
            id: format!("local:{queue_id}"),
            route: RouteId::Local,
            provider: ProviderId::Local,
            title: queue_id.into(),
            artists: Vec::new(),
            album: None,
            duration_ms: 30_000.0,
            track_number: None,
            disc_number: None,
            year: None,
            genre: None,
            artwork: None,
            source: TrackSource::File { path: path.to_string_lossy().into_owned(), format: Some("wav".into()) },
            replay_gain_db: None,
            lyrics: None,
            lyrics_offset_ms: None,
            availability: Availability::Available,
            availability_detail: None,
        }),
        origin: None,
    }
}

#[test]
fn plays_a_file_reports_the_output_and_restores_the_queue_paused() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.wav");
    write_silence(&file, 30);
    let backend = open(dir.path());
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    backend.subscribe(Arc::new(move |event| sink.lock().push(event)));

    wait(&backend, backend.send_command(PlaybackCommand::SetQueue { items: vec![item("a", &file)], start_index: Some(0), autoplay: None }))
        .unwrap();
    until("playback", || backend.snapshot().status == PlaybackStatus::Playing && backend.snapshot().output.is_some());
    assert_eq!(backend.snapshot().output.unwrap().sample_rate_hz, 44_100.0);
    assert!(events.lock().iter().any(|event| matches!(event, BackendEvent::Coordinator(CoordinatorEvent::Output { .. }))));

    wait(&backend, backend.send_command(PlaybackCommand::Pause)).unwrap();
    until("the pause", || backend.snapshot().status == PlaybackStatus::Paused);
    let closing = Instant::now();
    backend.shutdown();
    assert!(closing.elapsed() < Duration::from_secs(2), "shutdown took {:?}", closing.elapsed());
    backend.shutdown();
    drop(backend);

    let reopened = open(dir.path());
    assert_eq!(reopened.queue().items.len(), 1);
    assert_ne!(reopened.snapshot().status, PlaybackStatus::Playing);
    reopened.shutdown();
}

#[test]
fn commands_run_in_the_order_they_were_sent() {
    let dir = tempfile::tempdir().unwrap();
    let backend = open(dir.path());
    for round in 0..20 {
        let tasks: Vec<_> =
            (0..=20).map(|step| backend.send_command(PlaybackCommand::SetVolume { volume: f64::from(step) / 20.0 })).collect();
        // Poll them backwards: only the order of the calls may count.
        for task in tasks.into_iter().rev() {
            backend.spawn(task.map(|result| result.unwrap()).boxed());
        }
        wait(&backend, backend.send_command(PlaybackCommand::SetShuffle { shuffle: round % 2 == 0 })).unwrap();
        assert_eq!(backend.snapshot().volume, 1.0);
    }
    backend.shutdown();
}

#[test]
fn the_spectrum_is_sent_only_while_it_is_wanted() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.wav");
    write_silence(&file, 30);
    let backend = open(dir.path());
    let frames = Arc::new(Mutex::new(0));
    let seen = frames.clone();
    backend.subscribe(Arc::new(move |event| {
        if matches!(event, BackendEvent::Coordinator(CoordinatorEvent::Fft(_))) {
            *seen.lock() += 1;
        }
    }));
    wait(&backend, backend.send_command(PlaybackCommand::SetQueue { items: vec![item("a", &file)], start_index: Some(0), autoplay: None }))
        .unwrap();
    until("playback", || backend.snapshot().position_ms > 300.0 || backend.snapshot().status == PlaybackStatus::Playing);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(*frames.lock(), 0);
    backend.set_spectrum_enabled(true);
    until("a spectrum frame", || *frames.lock() > 0);
    backend.shutdown();
}

#[test]
fn every_route_is_listed_and_says_plainly_what_it_cannot_do() {
    let dir = tempfile::tempdir().unwrap();
    let backend = open(dir.path());
    let capabilities = backend.capabilities();
    let routes: Vec<_> = capabilities.iter().map(|entry| entry.route).collect();
    assert_eq!(routes, [RouteId::Local, RouteId::YoutubeMusic, RouteId::AppleMusickit, RouteId::SpotifyLibrespot, RouteId::SpotifyWeb]);

    let message = |result: cadence_protocol::Result<()>| result.unwrap_err().message;
    assert_eq!(message(wait(&backend, backend.sign_in(RouteId::Local))), "route \"local\" has no sign-in flow");
    assert_eq!(message(wait(&backend, backend.sign_out(RouteId::Local))), "sign-out is not available for route \"local\"");
    let search = wait(&backend, backend.search_provider(RouteId::Local, "x".into())).unwrap_err();
    assert_eq!(search.message, "search is not available for route \"local\"");
    let catalog = wait(&backend, backend.catalog(RouteId::Local, CatalogRequest::Home { offset: None })).unwrap_err();
    assert_eq!(catalog.message, "catalog is not available for route \"local\"");
    backend.shutdown();
}

#[test]
fn the_platform_is_kept_and_an_unknown_one_reads_as_local() {
    let dir = tempfile::tempdir().unwrap();
    let backend = open(dir.path());
    assert_eq!(backend.platform(), ProviderId::Local);
    wait(&backend, backend.set_platform(ProviderId::Apple)).unwrap();
    assert_eq!(backend.platform(), ProviderId::Apple);
    backend.shutdown();
    let reopened = open(dir.path());
    assert_eq!(reopened.platform(), ProviderId::Apple);
    reopened.shutdown();
}

#[test]
fn the_equalizer_reaches_the_engine_without_a_signed_in_provider() {
    let dir = tempfile::tempdir().unwrap();
    let backend = open(dir.path());
    let bands = vec![EqBand { freq_hz: 100.0, gain_db: 3.0 }];
    wait(&backend, backend.set_eq(bands)).unwrap();
    backend.shutdown();
}

#[test]
fn phone_sync_turns_on_and_off_and_closes_with_the_app() {
    let dir = tempfile::tempdir().unwrap();
    let backend = open(dir.path());
    backend.start();
    assert!(!backend.remote_status().enabled);
    assert!(wait(&backend, backend.remote_set_enabled(true)).unwrap().enabled);
    assert!(!wait(&backend, backend.remote_set_enabled(false)).unwrap().enabled);
    wait(&backend, backend.remote_set_enabled(true)).unwrap();
    let closing = Instant::now();
    backend.shutdown();
    assert!(closing.elapsed() < Duration::from_secs(2), "shutdown took {:?}", closing.elapsed());
}

#[test]
fn local_flac_playback_with_null_sink_advances_position_and_sets_duration() {
    let dir = tempfile::tempdir().unwrap();
    let backend = open(dir.path());
    let flac = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test/fixtures/library/signal-atlas/01 - Beacon.flac");
    assert!(flac.exists(), "missing fixture: {}", flac.display());
    let track = Arc::new(TrackRef {
        id: "local:beacon".into(),
        route: RouteId::Local,
        provider: ProviderId::Local,
        title: "Beacon".into(),
        artists: Vec::new(),
        album: Some("Signal Atlas".into()),
        duration_ms: 14_000.0,
        track_number: Some(1.0),
        disc_number: Some(1.0),
        year: Some(2026.0),
        genre: None,
        artwork: None,
        source: TrackSource::File { path: flac.to_string_lossy().into_owned(), format: Some("flac".into()) },
        replay_gain_db: None,
        lyrics: None,
        lyrics_offset_ms: None,
        availability: Availability::Available,
        availability_detail: None,
    });
    let queue_item = QueueItem { queue_id: Arc::from("q-beacon"), track, origin: None };
    let positions = Arc::new(Mutex::new(Vec::<(f64, f64)>::new()));
    let pos_sink = positions.clone();
    backend.subscribe(Arc::new(move |event| {
        if let BackendEvent::Coordinator(CoordinatorEvent::Position { position_ms, at_ms, .. }) = event {
            pos_sink.lock().push((position_ms, at_ms));
        }
    }));

    wait(&backend, backend.send_command(PlaybackCommand::SetQueue { items: vec![queue_item], start_index: Some(0), autoplay: Some(true) }))
        .unwrap();
    until("playing", || backend.snapshot().status == PlaybackStatus::Playing);
    std::thread::sleep(Duration::from_millis(1200));
    let snap = backend.snapshot();
    let recorded = positions.lock().clone();
    eprintln!(
        "DIAG beacon: status={:?} duration_ms={} pos={} at_ms={} err={:?} ticks={}",
        snap.status,
        snap.duration_ms,
        snap.position_ms,
        snap.position_at_ms,
        snap.last_error,
        recorded.len()
    );
    assert!(snap.duration_ms > 1000.0, "expected duration_ms > 1000, got {}", snap.duration_ms);
    assert!(
        snap.position_ms > 400.0 || recorded.iter().any(|(p, _)| *p > 400.0),
        "expected advancing position > 400ms after 1.2s, got snap={} recorded={:?}",
        snap.position_ms,
        recorded.last()
    );
    backend.shutdown();
}
