mod support;

use std::sync::Arc;
use std::time::Duration;

use cadence_coordinator::{AdapterRegistry, Coordinator, CoordinatorDeps};
use cadence_protocol::{AdapterEvent, CoordinatorEvent, PlaybackCommand, PlaybackStatus, QueueOwner, RouteId};
use cadence_settings::SettingsStore;
use parking_lot::Mutex;
use support::{FakeAdapter, fake_item, flush_microtasks, make_rig, make_rig_with};

fn queue_events(events: &[CoordinatorEvent]) -> usize {
    events.iter().filter(|event| matches!(event, CoordinatorEvent::Queue { .. })).count()
}

fn read_persisted_position(path: &std::path::Path) -> Option<f64> {
    let text = std::fs::read_to_string(path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    value.get("playback")?.get("positionMs")?.as_f64()
}

async fn wait_for_store(path: &std::path::Path) {
    for _ in 0..400 {
        if path.exists() {
            flush_microtasks().await;
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("settings file was not written");
}

fn reopen(data_dir: &std::path::Path) -> (Arc<Coordinator>, Arc<FakeAdapter>, Arc<Mutex<Vec<CoordinatorEvent>>>) {
    let store = Arc::new(SettingsStore::new(data_dir));
    let registry = Arc::new(AdapterRegistry::new());
    let local = FakeAdapter::new(RouteId::Local);
    registry.register(local.clone());
    registry.register(FakeAdapter::new(RouteId::YoutubeMusic));
    let coordinator = Coordinator::new(CoordinatorDeps { registry, store, runtime: tokio::runtime::Handle::current() });
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink_events = events.clone();
    coordinator.subscribe(Arc::new(move |event| sink_events.lock().push(event)));
    (coordinator, local, events)
}

#[tokio::test(start_paused = true)]
async fn set_queue_re_stamps_unique_queue_ids_and_autoplays_with_start_index() {
    let rig = make_rig();
    let items = vec![fake_item("a", RouteId::Local), fake_item("a", RouteId::Local)];
    rig.coordinator.handle_command(PlaybackCommand::SetQueue { items, start_index: Some(0), autoplay: None }).await.unwrap();
    let queue = rig.coordinator.queue();
    assert_eq!(queue.items.len(), 2);
    assert_ne!(queue.items[0].queue_id, queue.items[1].queue_id);
    assert_ne!(&*queue.items[0].queue_id, "in-a");
    assert_eq!(rig.local.played_items().len(), 1);
    assert_eq!(rig.coordinator.snapshot().status, PlaybackStatus::Playing);
    assert_eq!(rig.coordinator.snapshot().lease.as_ref().map(|lease| lease.generation_id), Some(1));
    assert_eq!(rig.coordinator.snapshot().lease.as_ref().map(|lease| lease.route), Some(RouteId::Local));
}

#[tokio::test(start_paused = true)]
async fn set_queue_without_start_index_does_not_autoplay() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue { items: vec![fake_item("a", RouteId::Local)], start_index: None, autoplay: None })
        .await
        .unwrap();
    assert!(rig.local.played_items().is_empty());
    assert_eq!(rig.coordinator.snapshot().status, PlaybackStatus::Stopped);
}

#[tokio::test(start_paused = true)]
async fn insert_next_append_remove_move_maintain_the_queue() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local), fake_item("b", RouteId::Local)],
            start_index: None,
            autoplay: None,
        })
        .await
        .unwrap();
    rig.coordinator.handle_command(PlaybackCommand::InsertNext { items: vec![fake_item("x", RouteId::Local)] }).await.unwrap();
    rig.coordinator.handle_command(PlaybackCommand::Append { items: vec![fake_item("z", RouteId::Local)], shuffled: false }).await.unwrap();
    let titles = || rig.coordinator.queue().items.iter().map(|item| item.track.title.clone()).collect::<Vec<_>>();
    assert_eq!(titles(), vec!["Track a", "Track x", "Track b", "Track z"]);
    rig.coordinator.handle_command(PlaybackCommand::Move { from_index: 3, to_index: 1 }).await.unwrap();
    assert_eq!(titles(), vec!["Track a", "Track z", "Track x", "Track b"]);
    let to_remove = rig.coordinator.queue().items[1].queue_id.clone();
    rig.coordinator.handle_command(PlaybackCommand::Remove { queue_ids: vec![to_remove] }).await.unwrap();
    assert_eq!(titles(), vec!["Track a", "Track x", "Track b"]);
    assert!(queue_events(&rig.events.lock()) > 0);
}

#[tokio::test(start_paused = true)]
async fn keeps_the_youtube_music_position_frozen_while_a_pre_roll_plays_or_resumes() {
    let rig = make_rig();
    let play_provider = rig.provider.clone();
    rig.provider.set_play_hook(Some(Arc::new(move |adapter, _item, lease, _position| {
        let _ = &play_provider;
        adapter.emit(AdapterEvent::Started { generation_id: lease.generation_id, duration_ms: None, queue_id: None, promoted: None });
        adapter.emit(AdapterEvent::State { status: PlaybackStatus::Buffering, generation_id: lease.generation_id, terminal: None });
    })));
    rig.provider.set_resume_hook(Some(Arc::new(move |adapter, lease| {
        adapter.emit(AdapterEvent::State { status: PlaybackStatus::Buffering, generation_id: lease.generation_id, terminal: None });
    })));

    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::YoutubeMusic)],
            start_index: Some(0),
            autoplay: None,
        })
        .await
        .unwrap();
    let start_status = rig.coordinator.snapshot().status;
    rig.coordinator.handle_command(PlaybackCommand::Pause).await.unwrap();
    assert_eq!(rig.coordinator.snapshot().status, PlaybackStatus::Paused);
    rig.coordinator.handle_command(PlaybackCommand::Resume).await.unwrap();
    assert_eq!(start_status, PlaybackStatus::Buffering);
    assert_eq!(rig.coordinator.snapshot().status, PlaybackStatus::Buffering);
    assert_eq!(rig.coordinator.snapshot().position_ms, 0.0);

    let generation_id = rig.coordinator.snapshot().lease.as_ref().expect("test invariant: active lease").generation_id;
    rig.provider.emit(AdapterEvent::State { status: PlaybackStatus::Playing, generation_id, terminal: None });
    assert_eq!(rig.coordinator.snapshot().status, PlaybackStatus::Playing);
}

#[tokio::test(start_paused = true)]
async fn runs_prepare_incoming_stop_outgoing_start_incoming_across_routes() {
    let rig = make_rig();
    let order = Arc::new(Mutex::new(Vec::<String>::new()));
    let order_prepare = order.clone();
    rig.provider.set_prepare_hook(Some(Arc::new(move |_adapter| order_prepare.lock().push("provider.prepare".into()))));
    let order_play = order.clone();
    rig.provider.set_play_hook(Some(Arc::new(move |_adapter, _item, _lease, _position| order_play.lock().push("provider.play".into()))));
    let order_stop = order.clone();
    rig.local.set_stop_hook(Some(Arc::new(move |_adapter, _lease| order_stop.lock().push("local.stop".into()))));

    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local), fake_item("b", RouteId::YoutubeMusic)],
            start_index: Some(0),
            autoplay: None,
        })
        .await
        .unwrap();
    order.lock().clear();
    let yt_id = rig.coordinator.queue().items[1].queue_id.clone();
    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(yt_id) }).await.unwrap();

    let order = order.lock().clone();
    assert_eq!(order.first().map(String::as_str), Some("provider.prepare"));
    assert_eq!(order.last().map(String::as_str), Some("provider.play"));
    assert!(order[1..order.len() - 1].iter().all(|call| call == "local.stop"), "middle calls were {order:?}");
    assert_eq!(rig.coordinator.snapshot().lease.as_ref().map(|lease| lease.route), Some(RouteId::YoutubeMusic));
    assert_eq!(rig.coordinator.queue().owner, QueueOwner::Provider);
}

#[tokio::test(start_paused = true)]
async fn preserves_the_queue_when_the_incoming_adapter_fails() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local), fake_item("b", RouteId::YoutubeMusic)],
            start_index: Some(0),
            autoplay: None,
        })
        .await
        .unwrap();
    rig.provider.set_fail_play("player rejected");
    let yt_id = rig.coordinator.queue().items[1].queue_id.clone();
    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(yt_id) }).await.unwrap();
    let snap = rig.coordinator.snapshot();
    assert_eq!(snap.status, PlaybackStatus::Error);
    assert_eq!(snap.last_error.as_ref().map(|error| error.route), Some(RouteId::YoutubeMusic));
    let titles = rig.coordinator.queue().items.iter().map(|item| item.track.title.clone()).collect::<Vec<_>>();
    assert_eq!(titles, vec!["Track a", "Track b"]);
    let events = rig.events.lock();
    let last_error = events.iter().rev().find(|event| matches!(event, CoordinatorEvent::Error { .. })).expect("error event");
    assert!(matches!(last_error, CoordinatorEvent::Error { route: RouteId::YoutubeMusic, retriable: true, .. }));
}

#[tokio::test(start_paused = true)]
async fn drops_stale_generation_events_from_a_dying_route() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local), fake_item("b", RouteId::Local)],
            start_index: Some(0),
            autoplay: None,
        })
        .await
        .unwrap();
    let second_id = rig.coordinator.queue().items[1].queue_id.clone();
    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(second_id) }).await.unwrap();
    let positions_before = rig.events.lock().iter().filter(|event| matches!(event, CoordinatorEvent::Position { .. })).count();
    rig.local.emit(AdapterEvent::Position { position_ms: 99_000.0, at_ms: 1.0, generation_id: 1 });
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: None, gapless: None, continues: None });
    assert_eq!(rig.events.lock().iter().filter(|event| matches!(event, CoordinatorEvent::Position { .. })).count(), positions_before);
    assert_eq!(rig.events.lock().iter().filter(|event| matches!(event, CoordinatorEvent::TrackEnded { .. })).count(), 0);
    assert_ne!(rig.coordinator.snapshot().position_ms, 99_000.0);
    rig.local.emit(AdapterEvent::Position { position_ms: 5_000.0, at_ms: 2.0, generation_id: 2 });
    assert_eq!(rig.coordinator.snapshot().position_ms, 5_000.0);
}

#[tokio::test(start_paused = true)]
async fn persists_position_at_most_every_15s_but_flushes_the_latest_on_dispose() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue { items: vec![fake_item("a", RouteId::Local)], start_index: None, autoplay: None })
        .await
        .unwrap();
    let id = rig.coordinator.queue().items[0].queue_id.clone();
    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(id) }).await.unwrap();
    assert_eq!(rig.coordinator.snapshot().lease.as_ref().map(|lease| lease.generation_id), Some(1));
    wait_for_store(&rig.store_path).await;
    rig.local.emit(AdapterEvent::Position { position_ms: 1_000.0, at_ms: 1.0, generation_id: 1 });
    flush_microtasks().await;
    let first = read_persisted_position(&rig.store_path).expect("persisted playback");
    rig.local.emit(AdapterEvent::Position { position_ms: 2_000.0, at_ms: 2.0, generation_id: 1 });
    rig.local.emit(AdapterEvent::Position { position_ms: 3_000.0, at_ms: 3.0, generation_id: 1 });
    flush_microtasks().await;
    assert_eq!(read_persisted_position(&rig.store_path), Some(first));
    rig.coordinator.flush();
    assert_eq!(read_persisted_position(&rig.store_path), Some(3_000.0));
}

#[tokio::test(start_paused = true)]
async fn advances_on_track_ended_and_honors_repeat_modes() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local), fake_item("b", RouteId::Local)],
            start_index: Some(0),
            autoplay: None,
        })
        .await
        .unwrap();
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: None, gapless: None, continues: None });
    tokio::time::sleep(Duration::from_millis(700)).await;
    flush_microtasks().await;
    assert_eq!(rig.local.played_items().last().map(|item| item.queue_id.clone()), Some(rig.coordinator.queue().items[1].queue_id.clone()));

    rig.local.emit(AdapterEvent::Ended { generation_id: 2, queue_id: None, gapless: None, continues: None });
    tokio::time::sleep(Duration::from_millis(50)).await;
    flush_microtasks().await;
    assert_eq!(rig.coordinator.snapshot().status, PlaybackStatus::Stopped);

    rig.coordinator.handle_command(PlaybackCommand::SetRepeat { repeat: cadence_protocol::RepeatMode::All }).await.unwrap();
    let first_id = rig.coordinator.queue().items[0].queue_id.clone();
    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(first_id) }).await.unwrap();
    let generation = rig.coordinator.snapshot().lease.as_ref().expect("test invariant: lease").generation_id;
    rig.local.emit(AdapterEvent::Ended { generation_id: generation, queue_id: None, gapless: None, continues: None });
    tokio::time::sleep(Duration::from_millis(700)).await;
    flush_microtasks().await;
    assert_eq!(rig.local.played_items().last().map(|item| item.queue_id.clone()), Some(rig.coordinator.queue().items[1].queue_id.clone()));
}

#[tokio::test(start_paused = true)]
async fn remembers_volume_per_route_and_applies_it_on_switch() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local), fake_item("b", RouteId::YoutubeMusic)],
            start_index: Some(0),
            autoplay: None,
        })
        .await
        .unwrap();
    rig.coordinator.handle_command(PlaybackCommand::SetVolume { volume: 0.4 }).await.unwrap();
    let yt_id = rig.coordinator.queue().items[1].queue_id.clone();
    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(yt_id) }).await.unwrap();
    assert!((rig.provider.volumes().last().copied().unwrap() - 0.4f64.powi(3)).abs() < 1e-9);
    rig.coordinator.handle_command(PlaybackCommand::SetVolume { volume: 0.8 }).await.unwrap();
    let local_id = rig.coordinator.queue().items[0].queue_id.clone();
    rig.coordinator.handle_command(PlaybackCommand::SwitchRoute { queue_id: local_id, route: RouteId::Local }).await.unwrap();
    assert!((rig.local.volumes().last().copied().unwrap() - 0.4f64.powi(3)).abs() < 1e-9);
    assert_eq!(rig.coordinator.snapshot().volume, 0.4);
}

#[tokio::test(start_paused = true)]
async fn sends_engines_the_tapered_gain_while_the_snapshot_keeps_the_slider_level() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue { items: vec![fake_item("a", RouteId::Local)], start_index: Some(0), autoplay: None })
        .await
        .unwrap();
    rig.coordinator.handle_command(PlaybackCommand::SetVolume { volume: 0.5 }).await.unwrap();
    assert!((rig.local.volumes().last().copied().unwrap() - 0.125).abs() < 1e-9);
    assert_eq!(rig.coordinator.snapshot().volume, 0.5);
    rig.coordinator.handle_command(PlaybackCommand::SetVolume { volume: 1.5 }).await.unwrap();
    assert_eq!(rig.local.volumes().last().copied().unwrap(), 1.5);
}

#[tokio::test(start_paused = true)]
async fn mutes_by_applying_volume_0_to_the_engine_keeping_the_stored_level() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue { items: vec![fake_item("a", RouteId::Local)], start_index: Some(0), autoplay: None })
        .await
        .unwrap();
    rig.coordinator.handle_command(PlaybackCommand::SetMuted { muted: true }).await.unwrap();
    assert_eq!(rig.local.volumes().last().copied().unwrap(), 0.0);
    assert!(rig.coordinator.snapshot().muted);
    assert_eq!(rig.coordinator.snapshot().volume, 1.0);
    rig.coordinator.handle_command(PlaybackCommand::SetMuted { muted: false }).await.unwrap();
    assert_eq!(rig.local.volumes().last().copied().unwrap(), 1.0);
}

#[tokio::test(start_paused = true)]
async fn persists_a_restart_of_the_current_track_while_paused() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue { items: vec![fake_item("a", RouteId::Local)], start_index: Some(0), autoplay: None })
        .await
        .unwrap();
    rig.coordinator.handle_command(PlaybackCommand::Seek { position_ms: 5_000.0 }).await.unwrap();
    rig.coordinator.handle_command(PlaybackCommand::Pause).await.unwrap();
    rig.coordinator.handle_command(PlaybackCommand::Previous).await.unwrap();
    rig.coordinator.flush();
    let (restored, _local, _events) = reopen(rig.dir.path());
    assert_eq!(restored.snapshot().position_ms, 0.0);
}

#[tokio::test(start_paused = true)]
async fn restores_queue_and_position_paused_without_autoplay() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local), fake_item("b", RouteId::Local)],
            start_index: None,
            autoplay: None,
        })
        .await
        .unwrap();
    rig.coordinator.handle_command(PlaybackCommand::Seek { position_ms: 42_000.0 }).await.unwrap();
    rig.coordinator.flush();

    let (restored, local2, _events) = reopen(rig.dir.path());
    let snap = restored.snapshot();
    assert_eq!(snap.status, PlaybackStatus::Paused);
    assert_eq!(snap.position_ms, 42_000.0);
    assert!(snap.lease.is_none());
    assert_eq!(restored.queue().items.len(), 2);
    assert!(local2.played_items().is_empty());
    restored.handle_command(PlaybackCommand::Resume).await.unwrap();
    assert_eq!(local2.played_items().len(), 1);
    assert_eq!(local2.played_items()[0].position_ms, Some(42_000.0));
}

#[tokio::test(start_paused = true)]
async fn play_after_a_restored_session_continues_the_current_item_at_its_position() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local), fake_item("b", RouteId::Local)],
            start_index: None,
            autoplay: None,
        })
        .await
        .unwrap();
    let second_id = rig.coordinator.queue().items[1].queue_id.clone();
    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(second_id) }).await.unwrap();
    rig.coordinator.handle_command(PlaybackCommand::Seek { position_ms: 42_000.0 }).await.unwrap();
    rig.coordinator.flush();

    let (restored, local2, _events) = reopen(rig.dir.path());
    restored.handle_command(PlaybackCommand::Play { queue_id: None }).await.unwrap();
    assert_eq!(local2.played_items().len(), 1);
    assert_eq!(local2.played_items()[0].queue_id, restored.queue().items[1].queue_id);
    assert_eq!(local2.played_items()[0].position_ms, Some(42_000.0));
    assert_eq!(restored.snapshot().status, PlaybackStatus::Playing);
}

#[tokio::test(start_paused = true)]
async fn play_after_pause_resumes_the_adapter_the_item_is_not_reloaded() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local), fake_item("b", RouteId::Local)],
            start_index: Some(1),
            autoplay: None,
        })
        .await
        .unwrap();
    rig.coordinator.handle_command(PlaybackCommand::Seek { position_ms: 42_000.0 }).await.unwrap();
    rig.coordinator.handle_command(PlaybackCommand::Pause).await.unwrap();
    assert_eq!(rig.coordinator.snapshot().status, PlaybackStatus::Paused);
    assert_eq!(rig.local.played_items().len(), 1);

    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: None }).await.unwrap();
    let snap = rig.coordinator.snapshot();
    assert_eq!(snap.status, PlaybackStatus::Playing);
    let generation = snap.lease.as_ref().expect("test invariant: lease").generation_id;
    assert!(rig.local.calls().contains(&format!("resume:g{generation}")));
    assert_eq!(rig.local.played_items().len(), 1);
    assert_eq!(snap.current.as_ref().map(|item| item.queue_id.clone()), Some(rig.coordinator.queue().items[1].queue_id.clone()));
    assert_eq!(snap.position_ms, 42_000.0);
}

#[tokio::test(start_paused = true)]
async fn restores_queue_intent_paused_after_a_service_restart() {
    let rig = make_rig_with(|local, _provider| {
        local.set_features(|features| features.restore_after_engine_restart = true);
    });
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue { items: vec![fake_item("a", RouteId::Local)], start_index: Some(0), autoplay: None })
        .await
        .unwrap();
    rig.coordinator.handle_command(PlaybackCommand::Seek { position_ms: 12_000.0 }).await.unwrap();
    rig.coordinator.notify_engine_restarted(RouteId::Local).await;
    flush_microtasks().await;
    assert!(rig.local.calls().contains(&"restore".to_string()));
    assert_eq!(rig.coordinator.snapshot().status, PlaybackStatus::Paused);
    assert_eq!(rig.coordinator.queue().items.len(), 1);
}
