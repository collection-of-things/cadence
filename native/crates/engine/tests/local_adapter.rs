use std::sync::{Arc, Mutex};

use cadence_engine::{AudioEngine, EngineEvent, EngineOptions, StreamSpec};
use cadence_protocol::{
    AdapterEvent, AdapterSink, ArtistRef, Availability, BitDepth, EqBand, PlaybackLease, ProviderId, QueueItem, RouteId, TrackRef,
    TrackSource, Tri, now_ms,
};

fn write_wav(path: &std::path::Path, duration_ms: u64, freq: f64) {
    let rate = 44_100u32;
    let frames = (rate as u64 * duration_ms / 1000) as usize;
    let mut payload = Vec::with_capacity(frames * 4);
    for i in 0..frames {
        let t = i as f64 / rate as f64;
        let sample = (2.0 * std::f64::consts::PI * freq * t).sin() * 0.35;
        let v = (sample * i16::MAX as f64) as i16;
        payload.extend_from_slice(&v.to_le_bytes());
        payload.extend_from_slice(&v.to_le_bytes());
    }
    let mut wav = b"RIFF".to_vec();
    wav.extend_from_slice(&(36 + payload.len() as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * 4).to_le_bytes());
    wav.extend_from_slice(&4u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    wav.extend_from_slice(&payload);
    std::fs::write(path, wav).unwrap();
}

fn item(queue_id: &str, path: &std::path::Path) -> QueueItem {
    QueueItem {
        queue_id: Arc::from(queue_id),
        track: Arc::new(TrackRef {
            id: format!("local:{queue_id}"),
            route: RouteId::Local,
            provider: ProviderId::Local,
            title: queue_id.into(),
            artists: vec![ArtistRef { name: "test".into(), provider_id: None }],
            album: None,
            duration_ms: 600.0,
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

fn lease(generation_id: i64, queue_id: &str) -> PlaybackLease {
    PlaybackLease { generation_id, route: RouteId::Local, queue_id: Arc::from(queue_id), issued_at_ms: now_ms() }
}

fn null_engine() -> Arc<AudioEngine> {
    AudioEngine::new(EngineOptions { null_sink: true, null_rate: 44_100, null_fast: false, ..Default::default() })
}

fn event_recorder() -> (Arc<Mutex<Vec<AdapterEvent>>>, AdapterSink) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let out = Arc::clone(&events);
    let sink = Arc::new(move |event: AdapterEvent| {
        out.lock().unwrap_or_else(|p| p.into_inner()).push(event);
    }) as Arc<dyn Fn(AdapterEvent) + Send + Sync>;
    (events, sink)
}

async fn wait_for(duration: std::time::Duration, mut predicate: impl FnMut() -> bool) -> bool {
    let deadline = std::time::Instant::now() + duration;
    while std::time::Instant::now() < deadline {
        if predicate() {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    }
    predicate()
}

fn started<'a>(events: &'a [AdapterEvent], queue_id: &str) -> Option<&'a AdapterEvent> {
    events.iter().find(|event| matches!(event, AdapterEvent::Started { queue_id: Some(q), .. } if q.as_ref() == queue_id))
}

#[tokio::test]
async fn gapless_prefetch_promotes_with_adapter_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.wav");
    let b = dir.path().join("b.wav");
    write_wav(&a, 650, 440.0);
    write_wav(&b, 650, 550.0);
    let engine = null_engine();
    let adapter = engine.local_adapter();
    let (events, sink) = event_recorder();
    adapter.set_event_sink(sink);

    let qa = item("q-a", &a);
    let qb = item("q-b", &b);
    adapter.play(&qa, &lease(1, "q-a"), None).await.unwrap();
    assert!(adapter.prefetch(&qb).await.unwrap());
    let ok =
        wait_for(std::time::Duration::from_secs(3), || started(&events.lock().unwrap_or_else(|p| p.into_inner()), "q-b").is_some()).await;
    assert!(ok, "events: {:?}", events.lock().unwrap_or_else(|p| p.into_inner()));
    assert_eq!(adapter.capabilities().await.playback.gapless, Tri::Yes);
    let events = events.lock().unwrap_or_else(|p| p.into_inner());
    let promoted = started(&events, "q-b").unwrap();
    assert!(matches!(promoted, AdapterEvent::Started { promoted: Some(true), generation_id: 1, .. }));
    assert!(events.iter().any(|event| matches!(
        event,
        AdapterEvent::Ended { queue_id: Some(q), gapless: Some(true), continues: Some(true), .. } if q.as_ref() == "q-a"
    )));
    drop(events);
    engine.shutdown();
}

#[tokio::test]
async fn clear_prefetch_cancels_the_engine_promotion() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.wav");
    let b = dir.path().join("b.wav");
    write_wav(&a, 650, 440.0);
    write_wav(&b, 650, 550.0);
    let engine = null_engine();
    let adapter = engine.local_adapter();
    let (events, sink) = event_recorder();
    adapter.set_event_sink(sink);

    let qa = item("q-a", &a);
    let qb = item("q-b", &b);
    adapter.play(&qa, &lease(1, "q-a"), None).await.unwrap();
    assert!(adapter.prefetch(&qb).await.unwrap());
    adapter.clear_prefetch().await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
    let events = events.lock().unwrap_or_else(|p| p.into_inner());
    assert!(started(&events, "q-b").is_none(), "events: {events:?}");
    assert!(events.iter().any(|event| matches!(
        event,
        AdapterEvent::Ended { queue_id: Some(q), continues: Some(false), .. } if q.as_ref() == "q-a"
    )));
    drop(events);
    engine.shutdown();
}

#[tokio::test]
async fn position_events_stop_while_paused_and_fft_gate_suppresses_fft() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.wav");
    write_wav(&a, 2_000, 440.0);
    let engine = null_engine();
    let fft_count = Arc::new(Mutex::new(0usize));
    let fft_out = Arc::clone(&fft_count);
    engine.subscribe(Arc::new(move |event| {
        if matches!(event, EngineEvent::Fft { .. }) {
            *fft_out.lock().unwrap_or_else(|p| p.into_inner()) += 1;
        }
    }));
    let adapter = engine.local_adapter();
    let (events, sink) = event_recorder();
    adapter.set_event_sink(sink);
    let track = item("q-pos", &a);
    let lease = lease(1, "q-pos");
    adapter.play(&track, &lease, None).await.unwrap();

    assert!(
        wait_for(std::time::Duration::from_secs(1), || {
            events.lock().unwrap_or_else(|p| p.into_inner()).iter().any(|e| matches!(e, AdapterEvent::Position { .. }))
        })
        .await
    );
    adapter.pause(&lease).await.unwrap();
    let position_count =
        events.lock().unwrap_or_else(|p| p.into_inner()).iter().filter(|e| matches!(e, AdapterEvent::Position { .. })).count();
    tokio::time::sleep(std::time::Duration::from_millis(260)).await;
    let after_pause =
        events.lock().unwrap_or_else(|p| p.into_inner()).iter().filter(|e| matches!(e, AdapterEvent::Position { .. })).count();
    assert_eq!(after_pause, position_count, "position event emitted while paused");

    assert!(wait_for(std::time::Duration::from_secs(1), || { *fft_count.lock().unwrap_or_else(|p| p.into_inner()) > 0 }).await);
    engine.set_spectrum_enabled(false);
    *fft_count.lock().unwrap_or_else(|p| p.into_inner()) = 0;
    adapter.resume(&lease).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(260)).await;
    assert_eq!(*fft_count.lock().unwrap_or_else(|p| p.into_inner()), 0);
    adapter.stop(&lease).await.unwrap();
    engine.shutdown();
}

#[tokio::test]
async fn pcm_stream_feeds_the_shared_graph_and_closes() {
    let engine = AudioEngine::new(EngineOptions { null_sink: true, null_rate: 44_100, null_fast: true, ..Default::default() });
    let engine_events = Arc::new(Mutex::new(Vec::new()));
    let out = Arc::clone(&engine_events);
    engine.subscribe(Arc::new(move |event| {
        out.lock().unwrap_or_else(|p| p.into_inner()).push(event);
    }));
    let stream = engine
        .open_stream(StreamSpec {
            queue_id: "spotify-pcm".into(),
            generation_id: 7,
            sample_rate_hz: 44_100,
            channels: 2,
            bit_depth: BitDepth::Bits(16),
            position_ms: 0,
        })
        .await
        .unwrap();
    let frames = vec![0u8; 44_100 / 10 * 2 * 2];
    stream.write(&frames).unwrap();
    stream.end();
    assert!(stream.write(&frames).is_err());
    let ok = wait_for(std::time::Duration::from_secs(2), || {
        engine_events
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .any(|event| matches!(event, EngineEvent::TrackStarted { queue_id, .. } if queue_id == "spotify-pcm"))
    })
    .await;
    assert!(ok, "engine events: {:?}", engine_events.lock().unwrap_or_else(|p| p.into_inner()));
    engine.shutdown();
}

#[tokio::test]
async fn failed_load_rejects_once_without_an_unsolicited_error_event() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing.wav");
    let engine = null_engine();
    let adapter = engine.local_adapter();
    let (events, sink) = event_recorder();
    adapter.set_event_sink(sink);
    let track = item("q-missing", &missing);
    let err = adapter.play(&track, &lease(1, "q-missing"), None).await.expect_err("missing file must fail");
    assert!(!err.message.is_empty());
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    let events = events.lock().unwrap_or_else(|p| p.into_inner());
    assert!(!events.iter().any(|event| matches!(event, AdapterEvent::Error { .. })), "events: {events:?}");
    drop(events);
    engine.shutdown();
}

#[tokio::test]
async fn adapter_eq_and_volume_calls_reach_the_engine() {
    let engine = null_engine();
    let adapter = engine.local_adapter();
    adapter.set_eq(&[EqBand { freq_hz: 60.0, gain_db: 2.0 }]).await.unwrap();
    adapter.set_volume(0.5).await.unwrap();
    assert_eq!(adapter.capabilities().await.audio.eq, Tri::Yes);
    engine.shutdown();
}

type Events = Arc<Mutex<Vec<AdapterEvent>>>;

fn positions(events: &Events) -> Vec<f64> {
    events
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .iter()
        .filter_map(|event| match event {
            AdapterEvent::Position { position_ms, .. } => Some(*position_ms),
            _ => None,
        })
        .collect()
}

fn ended(events: &Events, queue_id: &str) -> bool {
    events
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .iter()
        .any(|event| matches!(event, AdapterEvent::Ended { queue_id: Some(q), .. } if q.as_ref() == queue_id))
}

fn recording_adapter(engine: &Arc<AudioEngine>) -> (Arc<dyn cadence_protocol::RouteAdapter>, Events) {
    let adapter = engine.local_adapter();
    let (events, sink) = event_recorder();
    adapter.set_event_sink(sink);
    (adapter, events)
}

/// Longer than the decode thread's and the output's idle thresholds, so the
/// resume has to wake both.
const PARKED: std::time::Duration = std::time::Duration::from_millis(700);

#[tokio::test]
async fn a_long_pause_with_a_seek_resumes_and_finishes() {
    let dir = tempfile::tempdir().unwrap();
    // Longer than the decode ring, so the producer is still mid-track when it parks.
    let a = dir.path().join("a.wav");
    write_wav(&a, 4_000, 440.0);
    let engine = null_engine();
    let (adapter, events) = recording_adapter(&engine);
    let lease = lease(1, "q-long");
    adapter.play(&item("q-long", &a), &lease, None).await.unwrap();
    assert!(wait_for(std::time::Duration::from_secs(1), || !positions(&events).is_empty()).await);
    adapter.pause(&lease).await.unwrap();
    tokio::time::sleep(PARKED).await;
    adapter.seek(&lease, 3_000.0).await.unwrap();
    tokio::time::sleep(PARKED).await;
    events.lock().unwrap_or_else(|p| p.into_inner()).clear();
    adapter.resume(&lease).await.unwrap();
    assert!(wait_for(std::time::Duration::from_secs(3), || ended(&events, "q-long")).await, "track never ended after the resume");
    let seen = positions(&events);
    assert!(seen.first().is_some_and(|p| (3_000.0..3_600.0).contains(p)), "positions after a seek to 3s: {seen:?}");
    engine.shutdown();
}

#[tokio::test]
async fn a_prefetched_track_whose_decoder_parked_still_plays_through() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.wav");
    let b = dir.path().join("b.wav");
    write_wav(&a, 900, 440.0);
    // Longer than the decode ring: b's producer fills it and parks while a plays.
    write_wav(&b, 2_500, 550.0);
    let engine = null_engine();
    let (adapter, events) = recording_adapter(&engine);
    adapter.play(&item("q-a", &a), &lease(1, "q-a"), None).await.unwrap();
    assert!(adapter.prefetch(&item("q-b", &b)).await.unwrap());
    assert!(wait_for(std::time::Duration::from_secs(8), || ended(&events, "q-b")).await, "the successor never finished");
    engine.shutdown();
}

#[tokio::test]
async fn playing_again_after_the_idle_output_closed_reopens_it() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.wav");
    write_wav(&a, 1_000, 440.0);
    let engine = null_engine();
    let (adapter, events) = recording_adapter(&engine);
    let first = lease(1, "q-a");
    adapter.play(&item("q-a", &a), &first, None).await.unwrap();
    adapter.stop(&first).await.unwrap();
    // The output closes two seconds after a stop.
    tokio::time::sleep(std::time::Duration::from_millis(2_400)).await;
    events.lock().unwrap_or_else(|p| p.into_inner()).clear();
    adapter.play(&item("q-b", &a), &lease(2, "q-b"), None).await.unwrap();
    assert!(wait_for(std::time::Duration::from_secs(3), || ended(&events, "q-b")).await, "nothing played after the reopen");
    assert!(!positions(&events).is_empty());
    engine.shutdown();
}

#[tokio::test]
async fn another_routes_pcm_stream_is_not_reported_as_a_local_track() {
    let engine = null_engine();
    let (adapter, events) = recording_adapter(&engine);
    let stream = engine
        .open_stream(StreamSpec {
            queue_id: "spotify-pcm".into(),
            generation_id: 3,
            sample_rate_hz: 44_100,
            channels: 2,
            bit_depth: BitDepth::Bits(16),
            position_ms: 0,
        })
        .await
        .unwrap();
    stream.write(&vec![0u8; 4_410 * 4]).unwrap();
    stream.end();
    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    let events = events.lock().unwrap_or_else(|p| p.into_inner());
    assert!(!events.iter().any(|event| matches!(event, AdapterEvent::Started { .. } | AdapterEvent::Ended { .. })), "events: {events:?}");
    drop((events, adapter));
    engine.shutdown();
}

#[tokio::test]
async fn a_provider_source_is_refused_and_capabilities_stay_honest() {
    let engine = null_engine();
    let adapter = engine.local_adapter();
    let before = adapter.capabilities().await;
    assert_eq!(before.playback.gapless, Tri::Unknown);
    assert_eq!(before.playback.exclusive_output, Tri::Unknown);
    let mut queued = item("q-provider", std::path::Path::new("unused"));
    let mut track = (*queued.track).clone();
    track.source = TrackSource::Provider { provider_item_id: "abc".into(), uri: None, catalog_id: None };
    queued.track = Arc::new(track);
    let error = adapter.play(&queued, &lease(1, "q-provider"), None).await.expect_err("a provider track is not a file");
    assert_eq!(error.message, "local route cannot play source kind \"provider\" for \"q-provider\"");
    assert!(!adapter.prefetch(&queued).await.unwrap());
    engine.shutdown();
}
