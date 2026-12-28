mod support;

use std::sync::Arc;

use cadence_coordinator::{AdapterRegistry, Coordinator, CoordinatorDeps};
use cadence_protocol::{AdapterEvent, CoordinatorEvent, PlaybackCommand, PlaybackStatus, RouteId};
use cadence_settings::SettingsStore;
use parking_lot::Mutex;
use support::{FakeAdapter, error_events, fake_item, flush_microtasks, provider_fake_item};

fn apple_item(id: &str) -> cadence_protocol::QueueItem {
    provider_fake_item(id, RouteId::AppleMusickit)
}

fn apple_rig() -> support::Rig {
    let dir = tempfile::tempdir().expect("tempdir");
    let store_path = dir.path().join(cadence_settings::SETTINGS_FILE);
    let store = Arc::new(SettingsStore::new(dir.path()));
    let registry = Arc::new(AdapterRegistry::new());
    let local = FakeAdapter::new(RouteId::Local);
    let provider = FakeAdapter::new(RouteId::AppleMusickit);
    registry.register(local.clone());
    registry.register(provider.clone());
    let coordinator = Coordinator::new(CoordinatorDeps { registry: registry.clone(), store, runtime: tokio::runtime::Handle::current() });
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink_events = events.clone();
    coordinator.subscribe(Arc::new(move |event| sink_events.lock().push(event)));
    support::Rig { coordinator, registry, local, provider, events, dir, store_path }
}

fn reopen_with_apple(data_dir: &std::path::Path) -> (Arc<Coordinator>, Arc<FakeAdapter>) {
    let store = Arc::new(SettingsStore::new(data_dir));
    let registry = Arc::new(AdapterRegistry::new());
    let apple = FakeAdapter::new(RouteId::AppleMusickit);
    registry.register(apple.clone());
    let coordinator = Coordinator::new(CoordinatorDeps { registry, store, runtime: tokio::runtime::Handle::current() });
    (coordinator, apple)
}

#[tokio::test(start_paused = true)]
async fn preserves_an_unplayed_apple_play_next_queue_across_quit_restart() {
    let rig = apple_rig();
    rig.coordinator.handle_command(PlaybackCommand::InsertNext { items: vec![apple_item("a"), apple_item("b")] }).await.unwrap();
    assert_eq!(rig.coordinator.queue().items.len(), 2);
    rig.coordinator.flush();
    let (restored, apple) = reopen_with_apple(rig.dir.path());
    assert_eq!(restored.queue().items.len(), 2);
    assert!(apple.played_items().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_restored_play_next_queue_starts_at_its_first_item_on_play() {
    let rig = apple_rig();
    rig.coordinator.handle_command(PlaybackCommand::InsertNext { items: vec![apple_item("a"), apple_item("b")] }).await.unwrap();
    rig.coordinator.flush();
    let (restored, apple) = reopen_with_apple(rig.dir.path());
    assert!(restored.snapshot().current.is_none());
    restored.handle_command(PlaybackCommand::Play { queue_id: None }).await.unwrap();
    assert_eq!(restored.snapshot().current.as_ref().map(|item| item.track.id.as_ref()), Some("a"));
    assert_eq!(restored.snapshot().status, PlaybackStatus::Playing);
    assert_eq!(apple.played_items().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn advances_an_apple_item_on_confirmed_completion_after_incoming_prepare_fails() {
    let rig = apple_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![apple_item("a"), fake_item("b", RouteId::Local)],
            start_index: Some(0),
            autoplay: None,
        })
        .await
        .unwrap();
    rig.local.set_fail_prepare("output unavailable");
    rig.coordinator.handle_command(PlaybackCommand::Next).await.unwrap();
    rig.local.clear_fail_prepare();
    let generation = rig.coordinator.snapshot().lease.as_ref().expect("test invariant: apple lease survives").generation_id;
    let apple_qid = rig.coordinator.queue().items[0].queue_id.clone();
    rig.provider.emit(AdapterEvent::Ended { generation_id: generation, queue_id: Some(apple_qid), gapless: None, continues: Some(false) });
    flush_microtasks().await;
    rig.coordinator.handle_command(PlaybackCommand::SetVolume { volume: 0.5 }).await.unwrap();
    assert_eq!(rig.events.lock().iter().filter(|event| matches!(event, CoordinatorEvent::TrackEnded { .. })).count(), 1);
    assert_eq!(rig.coordinator.snapshot().current.as_ref().map(|item| item.track.id.as_ref()), Some("b"));
    assert_eq!(rig.coordinator.snapshot().status, PlaybackStatus::Playing);
}

#[tokio::test(start_paused = true)]
async fn adopts_apples_synchronous_promotion_without_replaying_the_item() {
    let rig = apple_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue { items: vec![apple_item("a"), apple_item("b")], start_index: Some(0), autoplay: None })
        .await
        .unwrap();
    flush_microtasks().await;
    let qb = rig.coordinator.queue().items[1].queue_id.clone();
    rig.provider.emit(AdapterEvent::Started { generation_id: 1, queue_id: Some(qb), duration_ms: Some(180_000.0), promoted: Some(true) });
    flush_microtasks().await;
    assert_eq!(rig.coordinator.snapshot().current.as_ref().map(|item| item.track.id.as_ref()), Some("b"));
    assert_eq!(rig.provider.played_items().len(), 1);
    assert_eq!(rig.coordinator.snapshot().lease.as_ref().map(|lease| lease.generation_id), Some(1));
}

#[tokio::test(start_paused = true)]
async fn sign_out_during_an_in_flight_play_cannot_resurrect_the_lease() {
    let rig = apple_rig();
    let play_gate = rig.provider.defer_next_play();
    let coordinator = rig.coordinator.clone();
    let start = tokio::spawn(async move {
        coordinator.handle_command(PlaybackCommand::SetQueue { items: vec![apple_item("a")], start_index: Some(0), autoplay: None }).await
    });
    flush_microtasks().await;
    let generation = 1;
    rig.provider.emit(AdapterEvent::Stopped { generation_id: generation });
    play_gate.notify_one();
    start.await.expect("start task").unwrap();
    flush_microtasks().await;
    assert!(rig.coordinator.snapshot().lease.is_none());
    assert_eq!(rig.coordinator.snapshot().status, PlaybackStatus::Stopped);
}

#[tokio::test(start_paused = true)]
async fn a_normal_persisted_apple_position_resumes_on_its_second_item() {
    let rig = apple_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue { items: vec![apple_item("a"), apple_item("b")], start_index: Some(1), autoplay: None })
        .await
        .unwrap();
    rig.coordinator.handle_command(PlaybackCommand::Seek { position_ms: 42_000.0 }).await.unwrap();
    rig.coordinator.flush();
    let (restored, apple) = reopen_with_apple(rig.dir.path());
    assert_eq!(restored.snapshot().status, PlaybackStatus::Paused);
    assert!(apple.played_items().is_empty());
    restored.handle_command(PlaybackCommand::Play { queue_id: None }).await.unwrap();
    assert_eq!(apple.played_items()[0].position_ms, Some(42_000.0));
    assert_eq!(restored.snapshot().current.as_ref().map(|item| item.track.id.as_ref()), Some("b"));
}

#[tokio::test(start_paused = true)]
async fn quit_restart_during_provider_sign_in_restores_the_queue_without_autoplay() {
    let rig = apple_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue { items: vec![apple_item("a"), apple_item("b")], start_index: Some(0), autoplay: None })
        .await
        .unwrap();
    rig.coordinator.flush();
    let plays_before = rig.provider.played_items().len();
    let (restored, apple) = reopen_with_apple(rig.dir.path());
    assert_eq!(restored.queue().items.len(), 2);
    assert_eq!(restored.snapshot().status, PlaybackStatus::Paused);
    assert!(apple.played_items().is_empty());
    assert_eq!(rig.provider.played_items().len(), plays_before);
}

#[tokio::test(start_paused = true)]
async fn native_audio_service_restart_leaves_provider_playback_owned_and_playing() {
    let rig = apple_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("local-a", RouteId::Local), apple_item("a")],
            start_index: Some(0),
            autoplay: None,
        })
        .await
        .unwrap();
    rig.coordinator.handle_command(PlaybackCommand::Next).await.unwrap();
    let lease = rig.coordinator.snapshot().lease.expect("test invariant: provider lease");
    assert_eq!(lease.route, RouteId::AppleMusickit);
    let plays_before = rig.provider.played_items().len();
    rig.coordinator.notify_engine_restarted(RouteId::Local).await;
    flush_microtasks().await;
    assert_eq!(rig.coordinator.snapshot().status, PlaybackStatus::Playing);
    assert_eq!(rig.coordinator.snapshot().lease, Some(lease));
    assert_eq!(rig.provider.played_items().len(), plays_before);
}

#[tokio::test(start_paused = true)]
async fn keeps_the_outgoing_lease_when_an_apple_station_requires_sign_in() {
    let rig = apple_rig();
    rig.provider.set_fail_prepare("Sign in to Apple Music to play full songs.");
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("l1", RouteId::Local), apple_item("radio")],
            start_index: Some(0),
            autoplay: None,
        })
        .await
        .unwrap();
    let lease = rig.coordinator.snapshot().lease.expect("test invariant: local lease");
    assert_eq!(lease.route, RouteId::Local);
    rig.coordinator.handle_command(PlaybackCommand::Next).await.unwrap();
    assert!(!rig.local.calls().iter().any(|call| call.starts_with("stop:")));
    assert_eq!(rig.coordinator.snapshot().lease, Some(lease.clone()));
    assert_eq!(rig.coordinator.queue().current_index, 0);
    let errors = error_events(&rig.events.lock());
    assert_eq!(errors.len(), 1);
    rig.coordinator.handle_command(PlaybackCommand::Pause).await.unwrap();
    assert!(rig.local.calls().contains(&format!("pause:g{}", lease.generation_id)));
}
