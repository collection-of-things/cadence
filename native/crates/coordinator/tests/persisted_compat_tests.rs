mod support;

use std::sync::Arc;

use cadence_coordinator::{AdapterRegistry, Coordinator, CoordinatorDeps, parse_persisted_playback};
use cadence_protocol::{AdapterEvent, PlaybackCommand, PlaybackStatus, RouteId, now_ms};
use cadence_settings::SettingsStore;
use support::FakeAdapter;

#[test]
fn accepts_a_playback_section_written_by_the_electron_coordinator() {
    let value: serde_json::Value = serde_json::from_str(include_str!("fixtures/electron-playback-section.json")).unwrap();
    let parsed = parse_persisted_playback(&value).expect("electron-written playback section");
    assert_eq!(parsed.version, 1);
    assert_eq!(parsed.queue.items.len(), 2);
    assert_eq!(parsed.queue.current_index, 1);
    assert_eq!(parsed.position_ms, 42_000.0);
    assert_eq!(parsed.volume, 0.6);
    assert!(!parsed.muted);
    assert!(!parsed.fidelity_mode);
    assert!(parsed.replay_gain);
    assert_eq!(parsed.volume_by_route.get(&RouteId::Local), Some(&0.6));
}

#[tokio::test(start_paused = true)]
async fn restores_a_settings_file_written_by_the_electron_coordinator_without_autoplay() {
    let dir = tempfile::tempdir().unwrap();
    let section: serde_json::Value = serde_json::from_str(include_str!("fixtures/electron-playback-section.json")).unwrap();
    let store = Arc::new(SettingsStore::new(dir.path()));
    store.save_section("playback", section).unwrap();

    let registry = Arc::new(AdapterRegistry::new());
    let local = FakeAdapter::new(RouteId::Local);
    registry.register(local.clone());
    let coordinator = Coordinator::new(CoordinatorDeps { registry, store, runtime: tokio::runtime::Handle::current() });
    let snapshot = coordinator.snapshot();
    assert_eq!(snapshot.status, PlaybackStatus::Paused);
    assert_eq!(snapshot.position_ms, 42_000.0);
    assert_eq!(coordinator.queue().items.len(), 2);
    assert_eq!(coordinator.queue().current_index, 1);
    assert!(local.played_items().is_empty());
}

/// The clock adds the time since `position_at_ms` while a song plays, so time spent paused must not
/// be in it: a song resumed an hour later would show an hour more until the engine's first report.
#[tokio::test(start_paused = true)]
async fn a_song_that_starts_playing_counts_from_then_on() {
    const WAIT: std::time::Duration = std::time::Duration::from_millis(400);
    let dir = tempfile::tempdir().unwrap();
    let section: serde_json::Value = serde_json::from_str(include_str!("fixtures/electron-playback-section.json")).unwrap();
    let store = Arc::new(SettingsStore::new(dir.path()));
    store.save_section("playback", section).unwrap();
    let registry = Arc::new(AdapterRegistry::new());
    let local = FakeAdapter::new(RouteId::Local);
    registry.register(local.clone());
    let coordinator = Coordinator::new(CoordinatorDeps { registry, store, runtime: tokio::runtime::Handle::current() });

    std::thread::sleep(WAIT);
    coordinator.handle_command(PlaybackCommand::Play { queue_id: None }).await.unwrap();
    let restored = coordinator.snapshot();
    assert_eq!((restored.status, restored.position_ms), (PlaybackStatus::Playing, 42_000.0));
    assert!(now_ms() - restored.position_at_ms < 200.0, "the restored song counts the wait before it");

    let generation_id = restored.lease.expect("a playing song has a lease").generation_id;
    let state = |status| AdapterEvent::State { generation_id, status, terminal: None };
    local.emit(state(PlaybackStatus::Paused));
    std::thread::sleep(WAIT);
    local.emit(state(PlaybackStatus::Playing));
    let resumed = coordinator.snapshot();
    assert_eq!(resumed.status, PlaybackStatus::Playing);
    assert!(now_ms() - resumed.position_at_ms < 200.0, "the resumed song counts the pause");
}
