mod support;

use cadence_protocol::{PlaybackCommand, RouteId};
use support::{fake_item, flush_microtasks, make_rig};

#[tokio::test(start_paused = true)]
async fn issues_clear_prefetch_when_the_prefetched_successor_leaves_the_queue() {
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
    let successor_id = rig.coordinator.queue().items[1].queue_id.clone();
    assert!(rig.local.calls().iter().any(|call| call == &format!("prefetch:{successor_id}")));

    rig.coordinator.handle_command(PlaybackCommand::Remove { queue_ids: vec![successor_id] }).await.unwrap();
    flush_microtasks().await;
    assert!(rig.local.calls().iter().any(|call| call == "clearPrefetch"), "calls: {:?}", rig.local.calls());
}

#[tokio::test(start_paused = true)]
async fn re_prefetches_no_clear_when_a_non_successor_leaves_the_queue() {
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
    let successor_id = rig.coordinator.queue().items[1].queue_id.clone();
    let prefetches_before = rig.local.calls().iter().filter(|call| call.starts_with("prefetch:")).count();
    assert!(prefetches_before > 0);

    let tail_id = rig.coordinator.queue().items[2].queue_id.clone();
    rig.coordinator.handle_command(PlaybackCommand::Remove { queue_ids: vec![tail_id] }).await.unwrap();
    flush_microtasks().await;
    let calls = rig.local.calls();
    assert!(!calls.iter().any(|call| call == "clearPrefetch"), "calls: {calls:?}");
    assert!(calls.iter().filter(|call| call.as_str() == format!("prefetch:{successor_id}").as_str()).count() > 0);
    assert!(calls.iter().filter(|call| call.starts_with("prefetch:")).count() > prefetches_before);
}
