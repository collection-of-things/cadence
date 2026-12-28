mod support;

use std::time::Duration;

use cadence_protocol::{AdapterEvent, PlaybackCommand, PlaybackStatus, RepeatMode, RouteId};
use support::{fake_item, flush_microtasks, make_rig};

#[tokio::test(start_paused = true)]
async fn advances_the_queue_without_re_playing_the_promoted_track() {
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
    let q1 = rig.coordinator.queue().items[0].queue_id.clone();
    let q2 = rig.coordinator.queue().items[1].queue_id.clone();
    assert!(rig.local.calls().contains(&format!("play:{q1}:g1")));
    assert!(rig.local.calls().contains(&format!("prefetch:{q2}")));

    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: None, gapless: Some(true), continues: Some(true) });
    rig.local.emit(AdapterEvent::Started { generation_id: 1, queue_id: Some(q2.clone()), duration_ms: None, promoted: Some(true) });
    flush_microtasks().await;

    assert_eq!(rig.local.played_items().len(), 1);
    assert_eq!(rig.local.played_items()[0].queue_id, q1);
    assert_eq!(rig.coordinator.queue().current_index, 1);
    assert_eq!(rig.coordinator.snapshot().current.as_ref().map(|item| item.queue_id.clone()), Some(q2));
}

#[tokio::test(start_paused = true)]
async fn drives_the_advance_itself_when_no_promotion_arrives() {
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
    let q2 = rig.coordinator.queue().items[1].queue_id.clone();
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: None, gapless: Some(false), continues: None });
    tokio::time::sleep(Duration::from_millis(700)).await;
    flush_microtasks().await;
    assert_eq!(rig.local.played_items().len(), 2);
    assert_eq!(rig.local.played_items()[1].queue_id, q2);
}

#[tokio::test(start_paused = true)]
async fn starts_the_successor_immediately_when_the_engine_ends_without_one() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local), fake_item("b", RouteId::Local)],
            start_index: Some(0),
            autoplay: None,
        })
        .await
        .unwrap();
    let first = rig.coordinator.queue().items[0].queue_id.clone();
    let next = rig.coordinator.queue().items[1].queue_id.clone();
    assert!(rig.local.calls().contains(&format!("prefetch:{next}")));
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: Some(first.clone()), gapless: None, continues: Some(false) });
    rig.coordinator.handle_command(PlaybackCommand::SetVolume { volume: 0.5 }).await.unwrap();
    let played = rig.local.played_items().into_iter().map(|item| item.queue_id).collect::<Vec<_>>();
    assert_eq!(played, vec![first, next]);
}

#[tokio::test(start_paused = true)]
async fn reopens_the_current_track_after_a_decoder_error() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::Local), fake_item("b", RouteId::Local)],
            start_index: Some(0),
            autoplay: None,
        })
        .await
        .unwrap();
    let queue_id = rig.coordinator.snapshot().current.as_ref().expect("test invariant: current").queue_id.clone();
    rig.local.emit(AdapterEvent::Position { generation_id: 1, position_ms: 2_500.0, at_ms: 1.0 });
    rig.local.emit(AdapterEvent::State { generation_id: 1, status: PlaybackStatus::Error, terminal: Some(true) });
    let snap = rig.coordinator.snapshot();
    assert_eq!(snap.status, PlaybackStatus::Error);
    assert!(snap.lease.is_none());
    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: None }).await.unwrap();
    let played = rig.local.played_items();
    assert_eq!(played[1].queue_id, queue_id);
    assert_eq!(played[1].generation_id, 2);
    assert_eq!(played[1].position_ms, Some(2_500.0));
}

#[tokio::test(start_paused = true)]
async fn repeat_one_replays_a_promoted_track_with_a_real_play_no_desync() {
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
    let q2 = rig.coordinator.queue().items[1].queue_id.clone();
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: Some("a".into()), gapless: Some(true), continues: None });
    rig.local.emit(AdapterEvent::Started { generation_id: 1, queue_id: Some(q2.clone()), duration_ms: None, promoted: Some(true) });
    flush_microtasks().await;
    rig.coordinator.handle_command(PlaybackCommand::SetRepeat { repeat: RepeatMode::One }).await.unwrap();
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: Some(q2.clone()), gapless: Some(false), continues: None });
    tokio::time::sleep(Duration::from_millis(50)).await;
    flush_microtasks().await;
    let played = rig.local.played_items();
    assert_eq!(played.len(), 2);
    assert_eq!(played[1].queue_id, q2);
    assert_eq!(played[1].generation_id, 2);
}

#[tokio::test(start_paused = true)]
async fn promotes_after_a_format_mismatch_reopen_started_gapless_flag_false() {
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
    let q2 = rig.coordinator.queue().items[1].queue_id.clone();
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: None, gapless: Some(false), continues: Some(true) });
    rig.local.emit(AdapterEvent::Started { generation_id: 1, queue_id: Some(q2), duration_ms: None, promoted: Some(true) });
    flush_microtasks().await;
    assert_eq!(rig.local.played_items().len(), 1);
    assert_eq!(rig.coordinator.queue().current_index, 1);
}
