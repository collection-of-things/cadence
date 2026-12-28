mod support;

use std::sync::Arc;
use std::time::Duration;

use cadence_coordinator::{Coordinator, parse_persisted_playback};
use cadence_protocol::{AdapterEvent, CoordinatorEvent, PlaybackCommand, PlaybackStatus, RepeatMode, RouteId};
use parking_lot::Mutex;
use support::{fake_item, flush_microtasks, make_rig, make_rig_with};

fn subscribe_crashing_error_listener(coordinator: &Arc<Coordinator>) {
    coordinator.subscribe(Arc::new(|event| {
        if matches!(event, CoordinatorEvent::Error { .. }) {
            panic!("ui listener crash");
        }
    }));
}

#[tokio::test(start_paused = true)]
async fn a_rejection_in_the_ended_advance_link_must_not_eat_the_next_command() {
    let rig = make_rig_with(|local, _provider| local.set_fail_prefetch("no prefetch"));
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local), fake_item("b", RouteId::Local)],
            start_index: Some(0),
            autoplay: Some(true),
        })
        .await
        .unwrap();
    flush_microtasks().await;
    rig.local.set_fail_prepare("prepare exploded synchronously");
    subscribe_crashing_error_listener(&rig.coordinator);
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: None, gapless: None, continues: None });
    flush_microtasks().await;

    rig.coordinator.handle_command(PlaybackCommand::SetVolume { volume: 0.5 }).await.unwrap();
    assert_eq!(rig.coordinator.snapshot().volume, 0.5);
}

#[tokio::test(start_paused = true)]
async fn a_rejection_in_the_restart_link_must_not_eat_the_next_command() {
    let rig = make_rig_with(|local, _provider| {
        local.set_features(|features| features.restore_after_engine_restart = true);
        local.set_fail_restore("engine restore failed");
    });
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local)],
            start_index: Some(0),
            autoplay: Some(true),
        })
        .await
        .unwrap();
    subscribe_crashing_error_listener(&rig.coordinator);
    rig.coordinator.notify_engine_restarted(RouteId::Local).await;
    flush_microtasks().await;
    rig.coordinator.handle_command(PlaybackCommand::SetVolume { volume: 0.3 }).await.unwrap();
    assert_eq!(rig.coordinator.snapshot().volume, 0.3);
}

#[tokio::test(start_paused = true)]
async fn a_wedged_adapter_set_volume_cannot_freeze_the_command_chain() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local), fake_item("b", RouteId::Local)],
            start_index: Some(0),
            autoplay: Some(true),
        })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    rig.local.hang_next_set_volume();

    let coordinator = rig.coordinator.clone();
    let set_task = tokio::spawn(async move { coordinator.handle_command(PlaybackCommand::SetVolume { volume: 0.5 }).await });
    flush_microtasks().await;
    tokio::time::sleep(Duration::from_millis(11_000)).await;
    set_task.await.expect("setVolume task").unwrap();

    let coordinator = rig.coordinator.clone();
    let pause_task = tokio::spawn(async move { coordinator.handle_command(PlaybackCommand::Pause).await });
    tokio::time::sleep(Duration::from_millis(50)).await;
    pause_task.await.expect("pause task").unwrap();
    assert!(rig.local.calls().contains(&"pause:g1".to_string()));
}

#[tokio::test(start_paused = true)]
async fn a_prefetch_resolved_after_a_handoff_must_not_feed_promote_track_fallback() {
    let rig = make_rig();
    let stale_gate = rig.local.defer_next_prefetch();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local), fake_item("b", RouteId::Local), fake_item("c", RouteId::Local)],
            start_index: Some(0),
            autoplay: Some(true),
        })
        .await
        .unwrap();
    flush_microtasks().await;
    rig.local.set_fail_prefetch("prefetch unavailable");
    let qa = rig.coordinator.queue().items[0].queue_id.clone();
    let qb = rig.coordinator.queue().items[1].queue_id.clone();

    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(qa) }).await.unwrap();
    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(qb.clone()) }).await.unwrap();
    flush_microtasks().await;
    let live_gen = rig.coordinator.snapshot().lease.as_ref().expect("test invariant: lease").generation_id;
    stale_gate.notify_one();
    flush_microtasks().await;

    rig.local.emit(AdapterEvent::Ended { generation_id: live_gen, queue_id: Some(qb), gapless: None, continues: None });
    rig.local.emit(AdapterEvent::Started {
        generation_id: live_gen,
        queue_id: Some("q-foreign".into()),
        duration_ms: None,
        promoted: Some(true),
    });
    assert_eq!(rig.coordinator.snapshot().lease.as_ref().map(|lease| lease.queue_id.as_ref()), Some("q-foreign"));
}

#[tokio::test(start_paused = true)]
async fn an_advance_queued_before_a_user_start_must_not_run_after_it() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local), fake_item("b", RouteId::Local), fake_item("c", RouteId::Local)],
            start_index: Some(0),
            autoplay: Some(true),
        })
        .await
        .unwrap();
    flush_microtasks().await;
    let qb = rig.coordinator.queue().items[1].queue_id.clone();
    let prepare_gate = rig.local.defer_next_prepare();

    let coordinator = rig.coordinator.clone();
    let qb_for_play = qb.clone();
    let user_play = tokio::spawn(async move { coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(qb_for_play) }).await });
    flush_microtasks().await;
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: None, gapless: None, continues: None });
    prepare_gate.notify_one();
    user_play.await.expect("user play task").unwrap();
    flush_microtasks().await;
    tokio::time::sleep(Duration::from_millis(20)).await;
    flush_microtasks().await;

    assert_eq!(rig.local.played_items().last().map(|item| item.queue_id.clone()), Some(qb));
}

#[tokio::test(start_paused = true)]
async fn a_play_failure_releases_the_lease_so_a_late_started_stays_gated_out() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local), fake_item("b", RouteId::Local)],
            start_index: Some(0),
            autoplay: Some(true),
        })
        .await
        .unwrap();
    flush_microtasks().await;
    let qb = rig.coordinator.queue().items[1].queue_id.clone();
    rig.local.set_fail_play("play blew up");
    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(qb) }).await.unwrap();
    assert_eq!(rig.coordinator.snapshot().status, PlaybackStatus::Error);
    let failed_gen = 2;

    rig.local.emit(AdapterEvent::Started { generation_id: failed_gen, queue_id: None, duration_ms: None, promoted: None });
    flush_microtasks().await;
    assert_eq!(rig.coordinator.snapshot().status, PlaybackStatus::Error);
}

#[tokio::test(start_paused = true)]
async fn the_committed_item_keeps_current_index_even_if_promote_track_moved_it() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local), fake_item("b", RouteId::Local), fake_item("c", RouteId::Local)],
            start_index: Some(0),
            autoplay: Some(true),
        })
        .await
        .unwrap();
    flush_microtasks().await;
    let qa = rig.coordinator.queue().items[0].queue_id.clone();
    let qc = rig.coordinator.queue().items[2].queue_id.clone();
    let qc_for_hook = qc.clone();
    rig.local.set_prepare_hook(Some(Arc::new(move |adapter| {
        adapter.emit(AdapterEvent::Started {
            generation_id: 1,
            queue_id: Some(qc_for_hook.clone()),
            duration_ms: None,
            promoted: Some(true),
        });
    })));

    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(qa.clone()) }).await.unwrap();
    flush_microtasks().await;
    assert_eq!(rig.coordinator.queue().current_index, 0);
    assert_eq!(rig.coordinator.snapshot().current.as_ref().map(|item| item.queue_id.clone()), Some(qa));
}

#[tokio::test(start_paused = true)]
async fn a_failed_prepare_restores_the_index_the_lease_names_not_a_stale_one() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local), fake_item("b", RouteId::Local)],
            start_index: Some(0),
            autoplay: Some(true),
        })
        .await
        .unwrap();
    flush_microtasks().await;
    let qb = rig.coordinator.queue().items[1].queue_id.clone();
    let qb_for_hook = qb.clone();
    rig.local.set_prepare_hook(Some(Arc::new(move |adapter| {
        adapter.emit(AdapterEvent::Started {
            generation_id: 1,
            queue_id: Some(qb_for_hook.clone()),
            duration_ms: None,
            promoted: Some(true),
        });
    })));
    rig.local.set_fail_prepare("prepare refused");

    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(qb) }).await.unwrap();
    flush_microtasks().await;
    assert_eq!(rig.coordinator.queue().current_index, 1);
}

#[tokio::test(start_paused = true)]
async fn commit_re_silences_an_outgoing_engine_that_self_promoted_mid_handoff() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local), fake_item("b", RouteId::Local), fake_item("c", RouteId::YoutubeMusic)],
            start_index: Some(0),
            autoplay: Some(true),
        })
        .await
        .unwrap();
    flush_microtasks().await;
    let qb = rig.coordinator.queue().items[1].queue_id.clone();
    let qc = rig.coordinator.queue().items[2].queue_id.clone();
    let sounding = Arc::new(Mutex::new(true));
    let resurrected = Arc::new(Mutex::new(false));
    let sounding_play = sounding.clone();
    rig.local.set_play_hook(Some(Arc::new(move |_adapter, _item, _lease, _position| *sounding_play.lock() = true)));
    let sounding_stop = sounding.clone();
    let resurrected_stop = resurrected.clone();
    rig.local.set_stop_hook(Some(Arc::new(move |adapter, _lease| {
        *sounding_stop.lock() = false;
        let mut resurrected = resurrected_stop.lock();
        if !*resurrected {
            *resurrected = true;
            adapter.emit(AdapterEvent::Started { generation_id: 1, queue_id: Some(qb.clone()), duration_ms: None, promoted: Some(true) });
            *sounding_stop.lock() = true;
        }
    })));

    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(qc) }).await.unwrap();
    flush_microtasks().await;
    let stops = rig.local.calls().into_iter().filter(|call| call.starts_with("stop:")).count();
    assert!(stops >= 2, "stops: {stops}");
    assert!(!*sounding.lock());
}

#[test]
fn rejects_a_queue_whose_current_index_is_out_of_bounds() {
    let item = fake_item("a", RouteId::Local);
    let corrupt = serde_json::json!({
        "version": 1,
        "queue": {
            "owner": "coordinator",
            "items": [{ "queueId": "q1", "track": item.track }],
            "currentIndex": 5,
            "shuffle": false,
            "repeat": "off"
        },
        "positionMs": 0,
        "volume": 1,
        "muted": false,
        "fidelityMode": false,
        "volumeByRoute": {}
    });
    assert!(parse_persisted_playback(&corrupt).is_none());
}

#[test]
fn rejects_items_whose_track_lacks_required_fields() {
    let corrupt = serde_json::json!({
        "version": 1,
        "queue": {
            "owner": "coordinator",
            "items": [{ "queueId": "q1", "track": { "nope": true } }],
            "currentIndex": 0,
            "shuffle": false,
            "repeat": "off"
        }
    });
    assert!(parse_persisted_playback(&corrupt).is_none());
}

#[tokio::test(start_paused = true)]
async fn a_prepare_failure_does_not_let_a_stale_advance_skip_the_successor() {
    let rig = make_rig_with(|local, _provider| local.set_fail_prefetch("no prefetch"));
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local), fake_item("b", RouteId::Local), fake_item("c", RouteId::Local)],
            start_index: Some(0),
            autoplay: Some(true),
        })
        .await
        .unwrap();
    flush_microtasks().await;
    let qb = rig.coordinator.queue().items[1].queue_id.clone();
    rig.local.set_prepare_hook(Some(Arc::new(move |adapter| {
        adapter.emit(AdapterEvent::Ended { generation_id: 1, queue_id: None, gapless: None, continues: None });
    })));
    rig.local.set_fail_prepare("prepare refused");

    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(qb) }).await.unwrap();
    flush_microtasks().await;
    tokio::time::sleep(Duration::from_millis(30)).await;
    flush_microtasks().await;
    let qc = rig.coordinator.queue().items[2].queue_id.clone();
    assert!(rig.local.played_items().iter().all(|item| item.queue_id != qc));
}

#[tokio::test(start_paused = true)]
async fn restore_after_engine_restart_is_bounded_like_every_adapter_call() {
    let rig = make_rig_with(|local, _provider| {
        local.set_features(|features| features.restore_after_engine_restart = true);
        local.set_hang_restore(true);
    });
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local)],
            start_index: Some(0),
            autoplay: Some(true),
        })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    rig.coordinator.notify_engine_restarted(RouteId::Local).await;
    tokio::time::sleep(Duration::from_millis(20_000)).await;

    rig.coordinator.handle_command(PlaybackCommand::SetVolume { volume: 0.4 }).await.unwrap();
    assert_eq!(rig.coordinator.snapshot().volume, 0.4);
}

#[tokio::test(start_paused = true)]
async fn a_repeat_change_queued_behind_a_wedged_chain_affects_the_armed_advance() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local), fake_item("b", RouteId::Local)],
            start_index: Some(0),
            autoplay: Some(true),
        })
        .await
        .unwrap();
    flush_microtasks().await;
    let qa = rig.coordinator.queue().items[0].queue_id.clone();
    rig.local.hang_next_set_volume();

    let coordinator = rig.coordinator.clone();
    tokio::spawn(async move { coordinator.handle_command(PlaybackCommand::SetVolume { volume: 0.5 }).await });
    flush_microtasks().await;
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: Some(qa.clone()), gapless: None, continues: None });
    let coordinator = rig.coordinator.clone();
    tokio::spawn(async move { coordinator.handle_command(PlaybackCommand::SetRepeat { repeat: RepeatMode::One }).await });
    tokio::time::sleep(Duration::from_millis(700)).await;
    tokio::time::sleep(Duration::from_millis(10_500)).await;
    flush_microtasks().await;

    let plays = rig.local.calls().into_iter().filter(|call| call.starts_with("play:")).collect::<Vec<_>>();
    assert_eq!(plays.last().map(String::as_str), Some(format!("play:{qa}:g2").as_str()));
}

#[tokio::test(start_paused = true)]
async fn removing_the_queued_advance_target_stops_the_session() {
    let rig = make_rig_with(|local, _provider| local.set_fail_prefetch("no prefetch"));
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local), fake_item("b", RouteId::Local)],
            start_index: Some(0),
            autoplay: Some(true),
        })
        .await
        .unwrap();
    flush_microtasks().await;
    let qa = rig.coordinator.queue().items[0].queue_id.clone();
    let qb = rig.coordinator.queue().items[1].queue_id.clone();
    rig.local.hang_next_set_volume();

    let coordinator = rig.coordinator.clone();
    tokio::spawn(async move { coordinator.handle_command(PlaybackCommand::SetVolume { volume: 0.5 }).await });
    flush_microtasks().await;
    let coordinator = rig.coordinator.clone();
    tokio::spawn(async move { coordinator.handle_command(PlaybackCommand::Remove { queue_ids: vec![qb] }).await });
    flush_microtasks().await;
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: Some(qa), gapless: None, continues: None });
    flush_microtasks().await;
    tokio::time::sleep(Duration::from_millis(11_000)).await;
    flush_microtasks().await;

    let snap = rig.coordinator.snapshot();
    assert_eq!(snap.status, PlaybackStatus::Stopped);
    assert!(snap.lease.is_none());
    assert!(rig.local.calls().contains(&"stop:g1".to_string()));
}

#[tokio::test(start_paused = true)]
async fn a_stale_prefetch_resolving_after_failed_prepare_must_not_rearm_pending_prefetch() {
    let rig = make_rig();
    let stale_prefetch_gate = rig.local.defer_next_prefetch();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local), fake_item("b", RouteId::Local), fake_item("c", RouteId::Local)],
            start_index: Some(0),
            autoplay: Some(true),
        })
        .await
        .unwrap();
    flush_microtasks().await;
    let qa = rig.coordinator.queue().items[0].queue_id.clone();
    let qb = rig.coordinator.queue().items[1].queue_id.clone();

    // Starting qb advances state.generation to 2, then fails prepare and rolls current_index back
    // to qa while lease.generation_id remains 1. Resolving gen 1's prefetch must be rejected so
    // it does not poison pending_prefetch under generation 2.
    rig.local.set_fail_prepare("transient prepare error");
    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(qb.clone()) }).await.unwrap();
    flush_microtasks().await;
    rig.local.clear_fail_prepare();

    stale_prefetch_gate.notify_one();
    flush_microtasks().await;

    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: Some(qa), gapless: None, continues: None });
    flush_microtasks().await;
    assert_eq!(
        rig.local.played_items().into_iter().map(|item| item.queue_id).collect::<Vec<_>>(),
        vec![Arc::from("q1"), qb],
        "stale gen-1 prefetch must not arm the 600ms promotion window when ended arrives under gen 2",
    );
}

#[tokio::test(start_paused = true)]
async fn a_stale_advance_from_before_same_gen_promotion_must_be_skipped() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local), fake_item("b", RouteId::Local), fake_item("c", RouteId::Local)],
            start_index: Some(0),
            autoplay: Some(false),
        })
        .await
        .unwrap();
    let qa = rig.coordinator.queue().items[0].queue_id.clone();
    let qb = rig.coordinator.queue().items[1].queue_id.clone();

    rig.local.set_fail_prefetch("no pf");
    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(qa.clone()) }).await.unwrap();
    flush_microtasks().await;

    rig.local.delay_once("setVolume", 200);
    let coord = rig.coordinator.clone();
    let vol = tokio::spawn(async move { coord.handle_command(PlaybackCommand::SetVolume { volume: 0.4 }).await });
    flush_microtasks().await;

    // Ended(a) queues an advance link with expected = (gen=1, queue_id=qa) behind setVolume.
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: Some(qa), gapless: Some(false), continues: None });
    // Self-promotion advances the same generation lease to qb before the advance link runs.
    rig.local.emit(AdapterEvent::Started { generation_id: 1, queue_id: Some(qb.clone()), duration_ms: None, promoted: Some(true) });
    flush_microtasks().await;

    tokio::time::sleep(Duration::from_millis(250)).await;
    vol.await.unwrap().unwrap();
    flush_microtasks().await;

    let snap = rig.coordinator.snapshot();
    assert_eq!(snap.lease.as_ref().map(|l| (l.generation_id, l.queue_id.clone())), Some((1, qb)));
    assert_eq!(rig.coordinator.queue().current_index, 1, "promoted qb must not be overwritten by stale qa advance");
}

#[tokio::test(start_paused = true)]
async fn skipping_a_stale_advance_must_not_cancel_live_promotion_wait() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local), fake_item("b", RouteId::Local), fake_item("c", RouteId::Local)],
            start_index: Some(0),
            autoplay: Some(false),
        })
        .await
        .unwrap();
    let qa = rig.coordinator.queue().items[0].queue_id.clone();
    let qb = rig.coordinator.queue().items[1].queue_id.clone();
    let qc = rig.coordinator.queue().items[2].queue_id.clone();

    rig.local.set_fail_prefetch("no pf");
    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(qa.clone()) }).await.unwrap();
    flush_microtasks().await;
    rig.local.clear_fail_prefetch();

    rig.local.delay_once("setVolume", 200);
    let coord = rig.coordinator.clone();
    let vol = tokio::spawn(async move { coord.handle_command(PlaybackCommand::SetVolume { volume: 0.4 }).await });
    flush_microtasks().await;

    // Stale advance for (gen=1, qa) sits behind setVolume.
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: Some(qa), gapless: Some(false), continues: None });
    // qb promotes and prefetches qc, then ends, arming qb's 600ms promotion window while qa's advance is still queued.
    rig.local.emit(AdapterEvent::Started { generation_id: 1, queue_id: Some(qb.clone()), duration_ms: None, promoted: Some(true) });
    flush_microtasks().await;
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: Some(qb), gapless: None, continues: None });
    flush_microtasks().await;

    // setVolume finishes at 200ms and the stale (1, qa) advance skips; qb's promotion wait must survive and fire at 600ms.
    tokio::time::sleep(Duration::from_millis(250)).await;
    vol.await.unwrap().unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    flush_microtasks().await;

    let snap = rig.coordinator.snapshot();
    assert_eq!(
        snap.current.as_ref().map(|item| item.queue_id.clone()),
        Some(qc),
        "skipping the stale advance must leave qb's promotion wait intact to advance into qc"
    );
    assert_eq!(rig.coordinator.queue().current_index, 2);
}
