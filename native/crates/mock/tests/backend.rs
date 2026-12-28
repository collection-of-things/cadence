use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use cadence_mock::{MockBackend, MockKind, MockOptions};
use cadence_protocol::{
    Backend, BackendEvent, CatalogCollection, CatalogRequest, CoordinatorEvent, EqBand, LibraryQuery, PlaybackCommand, PlaybackStatus,
    ProviderId, QueueItem, QueueOrigin, RepeatMode, Result, RouteId, Task,
};

fn run<T: Send + 'static>(backend: &Arc<MockBackend>, task: Task<T>) -> Result<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    backend.spawn(Box::pin(async move {
        let result = task.await;
        let _ = tx.send(result);
    }));
    rx.recv_timeout(Duration::from_secs(5)).expect("spawned mock task did not complete")
}

fn backend(kind: MockKind) -> Arc<MockBackend> {
    MockBackend::new(MockOptions { kind, signed_in: false, platform: ProviderId::Local, start_playing: false, tracks: None })
}

fn events(backend: &Arc<MockBackend>) -> Arc<Mutex<Vec<CoordinatorEvent>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let written = seen.clone();
    backend.subscribe(Arc::new(move |event| {
        if let BackendEvent::Coordinator(event) = event {
            written.lock().expect("event log poisoned").push(event);
        }
    }));
    seen
}

fn queue_item(track: Arc<cadence_protocol::TrackRef>, id: &str) -> QueueItem {
    QueueItem { queue_id: id.into(), track, origin: Some(QueueOrigin { kind: cadence_protocol::OriginKind::Manual, id: None, name: None }) }
}

#[test]
fn serves_a_full_session_snapshot_queue_and_capabilities() {
    let api = backend(MockKind::Plain);
    let snapshot = api.snapshot();
    let queue = api.queue();
    let caps = api.capabilities();
    assert!(snapshot.current.is_some());
    assert!(queue.items.len() >= 8);
    let mut routes: Vec<String> = caps.iter().map(|c| c.route.as_str().to_string()).collect();
    routes.sort();
    assert_eq!(routes, ["apple-musickit", "local", "spotify-librespot", "spotify-web", "youtube-music"]);
    assert!(caps.iter().any(|c| c.state == cadence_protocol::RouteState::Unauthenticated));
}

#[test]
fn empty_mock_mode_starts_stopped_and_plays_first_added_track_on_next() {
    let api = MockBackend::from_query_value(Some("empty"));
    assert_eq!(api.queue().items.len(), 0);
    assert!(api.snapshot().current.is_none());
    assert_eq!(api.snapshot().status, PlaybackStatus::Stopped);
    assert_eq!(api.snapshot().duration_ms, 0.0);
    let tracks = run(&api, api.library_tracks(LibraryQuery::default())).expect("library tracks");
    run(&api, api.send_command(PlaybackCommand::Append { items: vec![queue_item(tracks[0].clone(), "first")], shuffled: false }))
        .expect("append");
    run(&api, api.send_command(PlaybackCommand::Next)).expect("next");
    assert_eq!(api.snapshot().current.as_ref().map(|item| item.queue_id.as_ref()), Some("first"));
}

#[test]
fn worst_case_fixture_keeps_extreme_and_missing_metadata_covered() {
    let api = backend(MockKind::Worst);
    let tracks = run(&api, api.library_tracks(LibraryQuery::default())).expect("library tracks");
    let albums = run(&api, api.library_albums(LibraryQuery::default())).expect("library albums");
    assert!(albums[0].title.len() > 60);
    assert_eq!(tracks[1].duration_ms, 4_000.0);
    assert!(tracks[1].artists.len() > 1);
    assert_eq!(tracks[2].duration_ms, 12_420_000.0);
    assert!(tracks[3].artists.is_empty());
    assert!(tracks[3].artwork.is_none());
}

#[test]
fn implements_transport_commands_and_emits_events() {
    let api = backend(MockKind::Plain);
    let seen = events(&api);
    for command in [
        PlaybackCommand::Play { queue_id: None },
        PlaybackCommand::Pause,
        PlaybackCommand::Resume,
        PlaybackCommand::Seek { position_ms: 60_000.0 },
        PlaybackCommand::SetVolume { volume: 0.4 },
        PlaybackCommand::SetRepeat { repeat: RepeatMode::All },
        PlaybackCommand::SetShuffle { shuffle: true },
    ] {
        run(&api, api.send_command(command)).expect("transport command");
    }
    let snapshot = api.snapshot();
    let queue = api.queue();
    assert_eq!(snapshot.volume, 0.4);
    assert_eq!(queue.repeat, RepeatMode::All);
    assert!(queue.shuffle);
    assert_eq!(queue.shuffle_order.as_ref().map(Vec::len), Some(queue.items.len()));
    let seen = seen.lock().expect("event log poisoned");
    assert!(seen.iter().any(|event| matches!(event, CoordinatorEvent::Snapshot { .. })));
    assert!(seen.iter().any(|event| matches!(event, CoordinatorEvent::Queue { .. })));
}

#[test]
fn advances_the_queue_on_next() {
    let api = backend(MockKind::Plain);
    let first_id = api.queue().items[0].queue_id.clone();
    run(&api, api.send_command(PlaybackCommand::Next)).expect("next");
    assert_eq!(api.queue().current_index, 1);
    assert_ne!(api.snapshot().current.as_ref().map(|item| item.queue_id.as_ref()), Some(first_id.as_ref()));
}

#[test]
fn remove_move_and_insert_next_mutate_queue_truth() {
    let api = backend(MockKind::Plain);
    let original = api.queue();
    let victim = original.items[2].queue_id.clone();
    let first_track = original.items[0].track.clone();
    run(&api, api.send_command(PlaybackCommand::Remove { queue_ids: vec![victim.clone()] })).expect("remove");
    run(&api, api.send_command(PlaybackCommand::Move { from_index: 0, to_index: 1 })).expect("move");
    run(&api, api.send_command(PlaybackCommand::InsertNext { items: vec![queue_item(first_track, "new-1")] })).expect("insert");
    let queue = api.queue();
    assert!(!queue.items.iter().any(|item| item.queue_id == victim));
    assert!(queue.items.iter().any(|item| item.queue_id.as_ref() == "new-1"));
}

#[test]
fn audio_surface_lists_devices_and_switches_output() {
    let api = backend(MockKind::Plain);
    let bands = vec![EqBand { freq_hz: 60.0, gain_db: 3.0 }, EqBand { freq_hz: 1000.0, gain_db: -2.5 }];
    run(&api, api.set_eq(bands.clone())).expect("set eq");
    assert_eq!(api.eq_bands(), bands);
    let devices = run(&api, api.list_devices()).expect("devices");
    assert!(devices.len() >= 2);
    assert!(devices.iter().any(|device| device.is_default));
    let seen = events(&api);
    run(&api, api.set_device(Some(devices[1].name.clone()))).expect("set device");
    assert_eq!(api.snapshot().output.as_ref().map(|o| o.device_name.as_str()), Some(devices[1].name.as_str()));
    assert!(
        seen.lock()
            .expect("event log poisoned")
            .iter()
            .any(|event| { matches!(event, CoordinatorEvent::Output { output } if output.device_name == devices[1].name) })
    );
    run(&api, api.set_device(None)).expect("reset device");
    let default = devices.iter().find(|device| device.is_default).expect("default device");
    assert_eq!(api.snapshot().output.as_ref().map(|o| o.device_name.as_str()), Some(default.name.as_str()));
}

#[test]
fn library_search_filters_by_text_and_returns_albums_and_artists() {
    let api = backend(MockKind::Plain);
    let all = run(&api, api.library_tracks(LibraryQuery::default())).expect("tracks");
    assert!(all.len() >= 35);
    let albums = run(&api, api.library_albums(LibraryQuery::default())).expect("albums");
    let artists = run(&api, api.library_artists(LibraryQuery::default())).expect("artists");
    assert_eq!(albums.len(), 10);
    assert!(artists.len() >= 5);
    let by_album =
        run(&api, api.library_tracks(LibraryQuery { album: Some(albums[0].title.clone()), ..Default::default() })).expect("album tracks");
    assert!(by_album.iter().all(|track| track.album.as_deref() == Some(albums[0].title.as_str())));
    let needle: String = all[0].title.chars().take(4).collect();
    let searched = run(&api, api.library_tracks(LibraryQuery { text: Some(needle), ..Default::default() })).expect("search tracks");
    assert!(!searched.is_empty());
}

#[test]
fn scan_progress_flows_through_scan_events() {
    let api = backend(MockKind::Plain);
    let progress = Arc::new(Mutex::new(Vec::new()));
    let written = progress.clone();
    api_subscribe_scan(&api, written);
    run(&api, api.library_add_roots(vec![])).expect("scan");
    let progress = progress.lock().expect("scan log poisoned");
    assert!(progress.contains(&cadence_protocol::ScanPhase::Scanning));
    assert_eq!(progress.last(), Some(&cadence_protocol::ScanPhase::Watching));
}

fn api_subscribe_scan(api: &Arc<MockBackend>, written: Arc<Mutex<Vec<cadence_protocol::ScanPhase>>>) {
    api.subscribe(Arc::new(move |event| {
        if let BackendEvent::Scan(scan) = event {
            written.lock().expect("scan log poisoned").push(scan.phase);
        }
    }));
}

#[test]
fn every_backend_method_returns_something_sensible_for_each_kind() {
    for kind in [MockKind::Plain, MockKind::Demo, MockKind::Worst] {
        let api = backend(kind);
        assert_eq!(api.platform(), ProviderId::Local);
        assert!(!api.capabilities().is_empty());
        assert!(!api.library_roots().is_empty());
        let tracks = run(&api, api.library_tracks(LibraryQuery::default())).expect("tracks");
        assert!(!tracks.is_empty(), "{kind:?} tracks");
        assert!(run(&api, api.library_track(tracks[0].id.clone())).expect("track").is_some());
        let counts = run(&api, api.library_counts()).expect("counts");
        assert_eq!(counts.tracks as usize, tracks.len());
        assert!(!run(&api, api.library_albums(LibraryQuery::default())).expect("albums").is_empty());
        assert!(!run(&api, api.library_artists(LibraryQuery::default())).expect("artists").is_empty());
        assert!(run(&api, api.list_devices()).expect("devices").len() >= 2);
        run(&api, api.set_platform(ProviderId::Apple)).expect("platform");
        assert_eq!(api.platform(), ProviderId::Apple);
        run(&api, api.sign_in(RouteId::SpotifyWeb)).expect("sign in");
        run(&api, api.sign_out(RouteId::SpotifyWeb)).expect("sign out");
        let home = run(&api, api.catalog(RouteId::AppleMusickit, CatalogRequest::Home { offset: None })).expect("home");
        assert!(!home.sections.is_empty());
        let browse = run(&api, api.catalog(RouteId::AppleMusickit, CatalogRequest::Browse { offset: None })).expect("browse");
        assert!(!browse.sections.is_empty());
        let library = run(
            &api,
            api.catalog(
                RouteId::AppleMusickit,
                CatalogRequest::Library { collection: CatalogCollection::Songs, offset: None, limit: Some(5) },
            ),
        )
        .expect("catalog library");
        assert!(!library.sections.is_empty());
        let search = run(
            &api,
            api.catalog(
                RouteId::AppleMusickit,
                CatalogRequest::Search { text: "taylor".into(), types: None, limit: Some(5), offset: None },
            ),
        )
        .expect("apple search");
        assert!(!search.sections.is_empty());
        assert_eq!(run(&api, api.search_provider(RouteId::YoutubeMusic, "signal".into())).expect("provider search").len(), 3);
        assert!(run(&api, api.search_provider(RouteId::Local, "signal".into())).is_err());
        let lyrics = run(
            &api,
            api.find_lyrics(cadence_protocol::LyricsRequest {
                route: RouteId::AppleMusickit,
                catalog_id: None,
                title: "Song".into(),
                artists: vec!["Artist".into()],
                album: None,
                duration_ms: 100_000.0,
            }),
        )
        .expect("lyrics");
        assert!(lyrics.is_some());
        assert!(!api.remote_status().devices.is_empty());
        let remote = run(&api, api.remote_set_enabled(true)).expect("remote enable");
        assert!(remote.enabled);
        let pairing = run(&api, api.remote_start_pairing()).expect("pairing");
        assert!(pairing.pairing.is_some());
        let canceled = run(&api, api.remote_cancel_pairing()).expect("cancel pairing");
        assert!(canceled.pairing.is_none());
        run(&api, api.remote_set_enabled(false)).expect("remote disable");
    }
}

#[test]
fn playback_ticks_position_and_spectrum_only_when_enabled() {
    let api = MockBackend::new(MockOptions {
        kind: MockKind::Plain,
        signed_in: false,
        platform: ProviderId::Local,
        start_playing: false,
        tracks: None,
    });
    let seen = events(&api);
    run(&api, api.send_command(PlaybackCommand::Play { queue_id: None })).expect("play");
    std::thread::sleep(Duration::from_millis(230));
    let positions_before =
        seen.lock().expect("event log poisoned").iter().filter(|event| matches!(event, CoordinatorEvent::Position { .. })).count();
    assert!(positions_before >= 1);
    assert!(!seen.lock().expect("event log poisoned").iter().any(|event| matches!(event, CoordinatorEvent::Fft(_))));
    api.set_spectrum_enabled(true);
    std::thread::sleep(Duration::from_millis(230));
    assert!(seen.lock().expect("event log poisoned").iter().any(|event| matches!(event, CoordinatorEvent::Fft(_))));
    run(&api, api.send_command(PlaybackCommand::Pause)).expect("pause");
    api.set_spectrum_enabled(false);
}

#[test]
fn large_track_list_builds_quickly_and_shares_pointers() {
    let start = Instant::now();
    let api = MockBackend::new(MockOptions {
        kind: MockKind::Plain,
        signed_in: false,
        platform: ProviderId::Local,
        start_playing: false,
        tracks: Some(20_000),
    });
    assert!(start.elapsed() < Duration::from_millis(100), "construction took {:?}", start.elapsed());
    let tracks = run(&api, api.library_tracks(LibraryQuery::default())).expect("tracks");
    assert_eq!(tracks.len(), 20_000);
    assert!(Arc::ptr_eq(&tracks[0], &tracks[79]));
}

#[test]
fn data_generation_is_deterministic() {
    let a = backend(MockKind::Plain);
    let b = backend(MockKind::Plain);
    let ta = run(&a, a.library_tracks(LibraryQuery::default())).expect("tracks a");
    let tb = run(&b, b.library_tracks(LibraryQuery::default())).expect("tracks b");
    assert_eq!(serde_json::to_value(&ta).expect("serialize a"), serde_json::to_value(&tb).expect("serialize b"));
    run(&a, a.send_command(PlaybackCommand::SetShuffle { shuffle: true })).expect("shuffle a");
    run(&b, b.send_command(PlaybackCommand::SetShuffle { shuffle: true })).expect("shuffle b");
    assert_eq!(a.queue().shuffle_order, b.queue().shuffle_order);
}

#[test]
fn remote_handoff_and_reclaim_move_playback_to_phone_status() {
    let idle = backend(MockKind::Plain);
    let unchanged = run(&idle, idle.remote_reclaim()).expect("idle reclaim");
    assert!(unchanged.active_output.is_none());

    let api = backend(MockKind::Plain);
    run(&api, api.remote_set_enabled(true)).expect("enable remote");
    run(&api, api.send_command(PlaybackCommand::Play { queue_id: None })).expect("play");
    let handed = run(&api, api.remote_handoff("mock-phone".into())).expect("handoff");
    assert!(handed.active_output.is_some());
    assert_eq!(api.snapshot().status, PlaybackStatus::Paused);
    let queue_id = handed.active_output.as_ref().expect("active output").report.queue_id.clone();
    run(&api, api.send_command(PlaybackCommand::Pause)).expect("phone pause");
    assert!(!api.remote_status().active_output.as_ref().expect("active").report.playing);
    let reclaimed = run(&api, api.remote_reclaim()).expect("reclaim");
    assert!(reclaimed.active_output.is_none());
    assert_eq!(api.snapshot().current.as_ref().map(|item| item.queue_id.as_ref()), Some(queue_id.as_ref()));
}

fn entry_key(entry: &cadence_protocol::CatalogEntry) -> String {
    match entry {
        cadence_protocol::CatalogEntry::Song { track } => format!("song:{}", track.id),
        cadence_protocol::CatalogEntry::Album { album } => format!("album:{}", album.id),
        cadence_protocol::CatalogEntry::Playlist { playlist } => format!("playlist:{}", playlist.id),
        cadence_protocol::CatalogEntry::Artist { artist } => format!("artist:{}", artist.id),
        cadence_protocol::CatalogEntry::Station { station } => format!("station:{}", station.id),
    }
}

fn apple_search(api: &Arc<MockBackend>, text: &str) -> cadence_protocol::CatalogPage {
    run(api, api.catalog(RouteId::AppleMusickit, CatalogRequest::Search { text: text.into(), types: None, limit: Some(5), offset: None }))
        .expect("apple search")
}

fn section_keys(page: &cadence_protocol::CatalogPage) -> Vec<(String, Vec<String>)> {
    page.sections.iter().map(|section| (section.id.clone(), section.entries.iter().map(entry_key).collect())).collect()
}

#[test]
fn apple_search_matches_react_ranking_for_representative_queries() {
    let plain = backend(MockKind::Plain);
    let taylor = apple_search(&plain, "taylor");
    assert_eq!(
        section_keys(&taylor),
        vec![
            (
                "search-top".into(),
                vec![
                    "artist:ar-Taylor Swift".into(),
                    "playlist:pl-Taylor Swift Essentials".into(),
                    "station:st-Taylor Swift Radio".into(),
                    "song:apple-musickit:al-ar-Taylor Swift-Midnights:0".into(),
                    "album:al-ar-Taylor Swift-Midnights".into(),
                    "song:apple-musickit:al-ar-Taylor Swift-Midnights:1".into(),
                ]
            ),
            ("search-albums".into(), vec!["album:al-ar-Taylor Swift-Midnights".into(), "album:al-ar-Taylor Swift-folklore".into()]),
            ("search-artists".into(), vec!["artist:ar-Taylor Swift".into()]),
            ("search-playlists".into(), vec!["playlist:pl-Taylor Swift Essentials".into()]),
            (
                "search-songs".into(),
                vec![
                    "song:apple-musickit:al-ar-Taylor Swift-Midnights:0".into(),
                    "song:apple-musickit:al-ar-Taylor Swift-Midnights:1".into(),
                    "song:apple-musickit:al-ar-Taylor Swift-folklore:0".into(),
                    "song:apple-musickit:al-ar-Taylor Swift-folklore:1".into(),
                    "song:apple-musickit:al-ar-Taylor Swift-Midnights:2".into(),
                ]
            ),
            ("search-stations".into(), vec!["station:st-Taylor Swift Radio".into()]),
        ]
    );
    assert!(apple_search(&plain, "bjork").sections.is_empty());

    let worst = backend(MockKind::Worst);
    let bjork = apple_search(&worst, "bjork");
    assert_eq!(section_keys(&bjork)[0].1[0], "artist:ar-Björk");
    let acdc = apple_search(&worst, "ac dc");
    assert_eq!(section_keys(&acdc)[0].1[0], "artist:ar-AC/DC");
    let beatles = apple_search(&worst, "beatels");
    assert_eq!(
        section_keys(&beatles)[0].1,
        vec![String::from("artist:ar-The Beatles"), String::from("album:al-ar-The Beatles-The Beatles (The White Album)")]
    );
    let unspaced = apple_search(&worst, "夜に駆ける");
    assert_eq!(section_keys(&unspaced)[0].1, vec![String::from("song:apple-musickit:al-ar-YOASOBI-THE BOOK:0")]);
    let brat = apple_search(&worst, "brat");
    assert_eq!(section_keys(&brat)[0].1[0], "album:al-ar-Charli xcx-BRAT");
}

#[test]
fn empty_and_offline_modes_keep_search_edge_cases() {
    let empty = MockBackend::from_query_value(Some("empty"));
    assert!(apple_search(&empty, "taylor").sections.is_empty());
    let offline = MockBackend::from_query_value(Some("offline"));
    let error = run(
        &offline,
        offline
            .catalog(RouteId::AppleMusickit, CatalogRequest::Search { text: "taylor".into(), types: None, limit: Some(5), offset: None }),
    )
    .expect_err("offline search fails");
    assert_eq!(error.message, "Apple Music API: The network connection was lost.");
}

#[test]
fn demo_art_is_an_absolute_file_url_that_exists() {
    let api = backend(MockKind::Demo);
    let tracks = run(&api, api.library_tracks(LibraryQuery::default())).expect("tracks");
    let url = &tracks[0].artwork.as_ref().expect("demo artwork").url;
    assert!(url.starts_with("file:///"), "{url}");
    let path = url.strip_prefix("file://").expect("file url");
    assert!(std::path::Path::new(path).exists(), "{path}");
    assert!(path.ends_with("/apps/web/public/demo-art/rumours.jpg"), "{path}");
}

#[test]
fn catalog_delay_is_optional_and_applies_without_blocking_spawn() {
    let api = MockBackend::with_catalog_delay_ms(MockOptions::default(), Some(35));
    let start = Instant::now();
    let (tx, rx) = mpsc::channel();
    let task_api = api.clone();
    api.spawn(Box::pin(async move {
        let result = task_api.catalog(RouteId::AppleMusickit, CatalogRequest::Home { offset: None }).await;
        let _ = tx.send(result);
    }));
    assert!(start.elapsed() < Duration::from_millis(35), "spawn itself blocked for the delayed catalog");
    assert!(rx.recv_timeout(Duration::from_millis(10)).is_err(), "delayed catalog completed early");
    rx.recv_timeout(Duration::from_secs(5)).expect("delayed catalog did not complete").expect("delayed catalog");
    assert!(start.elapsed() >= Duration::from_millis(35));

    let immediate = backend(MockKind::Plain);
    let start = Instant::now();
    run(&immediate, immediate.catalog(RouteId::AppleMusickit, CatalogRequest::Home { offset: None })).expect("immediate catalog");
    assert!(start.elapsed() < Duration::from_millis(35));
}

#[test]
fn startup_capabilities_match_react_modes_and_signed_in_option() {
    let plain = backend(MockKind::Plain);
    let apple = plain.capabilities().into_iter().find(|caps| caps.route == RouteId::AppleMusickit).expect("apple caps");
    assert_eq!(apple.state, cadence_protocol::RouteState::Degraded);
    let spotify = plain.capabilities().into_iter().find(|caps| caps.route == RouteId::SpotifyWeb).expect("spotify caps");
    assert_eq!(spotify.state, cadence_protocol::RouteState::Unauthenticated);

    let demo = MockBackend::from_query_value(Some("demo"));
    let apple = demo.capabilities().into_iter().find(|caps| caps.route == RouteId::AppleMusickit).expect("apple caps");
    assert_eq!(apple.state, cadence_protocol::RouteState::Ready);
    let spotify = demo.capabilities().into_iter().find(|caps| caps.route == RouteId::SpotifyWeb).expect("spotify caps");
    assert_eq!(spotify.state, cadence_protocol::RouteState::Unauthenticated);

    let signed = MockBackend::new(MockOptions {
        kind: MockKind::Plain,
        signed_in: true,
        platform: ProviderId::Local,
        start_playing: false,
        tracks: None,
    });
    let spotify = signed.capabilities().into_iter().find(|caps| caps.route == RouteId::SpotifyWeb).expect("spotify caps");
    assert_eq!(spotify.state, cadence_protocol::RouteState::Ready);
}

#[test]
fn spawn_polls_ready_tasks_to_completion_on_the_calling_thread() {
    let api = backend(MockKind::Plain);
    let caller = std::thread::current().id();
    let seen = Arc::new(Mutex::new(None));
    let written = seen.clone();
    api.spawn(Box::pin(async move {
        *written.lock().expect("thread slot poisoned") = Some(std::thread::current().id());
    }));
    assert_eq!(*seen.lock().expect("thread slot poisoned"), Some(caller));
}

#[test]
fn from_env_reads_the_mock_selector_and_options() {
    unsafe {
        std::env::set_var("CADENCE_MOCK", "worst");
        std::env::set_var("CADENCE_MOCK_SIGNED_IN", "true");
        std::env::set_var("CADENCE_PLATFORM", "apple");
        std::env::set_var("CADENCE_MOCK_START_PLAYING", "1");
        std::env::set_var("CADENCE_MOCK_TRACKS", "3");
    }
    let api = MockBackend::from_env();
    unsafe {
        for key in ["CADENCE_MOCK", "CADENCE_MOCK_SIGNED_IN", "CADENCE_PLATFORM", "CADENCE_MOCK_START_PLAYING", "CADENCE_MOCK_TRACKS"] {
            std::env::remove_var(key);
        }
    }
    assert_eq!(api.kind(), MockKind::Worst);
    assert_eq!(api.platform(), ProviderId::Apple);
    assert_eq!(api.snapshot().status, PlaybackStatus::Playing);
    let tracks = run(&api, api.library_tracks(LibraryQuery::default())).expect("env-sized tracks");
    assert_eq!(tracks.len(), 3);
    let spotify = api.capabilities().into_iter().find(|caps| caps.route == RouteId::SpotifyWeb).expect("spotify caps");
    assert_eq!(spotify.state, cadence_protocol::RouteState::Ready);
}
