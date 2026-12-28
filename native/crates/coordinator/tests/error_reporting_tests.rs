mod support;

use cadence_protocol::{AdapterEvent, CoordinatorEvent, PlaybackCommand, PlaybackStatus, RouteId};
use support::{error_events, fake_item, flush_microtasks, make_rig};

#[tokio::test(start_paused = true)]
async fn a_failed_play_is_reported_once_by_the_coordinator() {
    let rig = make_rig();
    rig.provider.set_fail_play("video unavailable");
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("v1", RouteId::YoutubeMusic)],
            start_index: Some(0),
            autoplay: None,
        })
        .await
        .unwrap();
    flush_microtasks().await;
    let errors = error_events(&rig.events.lock());
    assert_eq!(errors.len(), 1, "events: {:?}", rig.events.lock());
    assert!(
        matches!(&errors[0], CoordinatorEvent::Error { route: RouteId::YoutubeMusic, retriable: true, message, .. } if message.contains("video unavailable"))
    );
    assert_eq!(rig.coordinator.snapshot().status, PlaybackStatus::Error);
}

#[tokio::test(start_paused = true)]
async fn still_forwards_an_unsolicited_engine_error() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue { items: vec![fake_item("a", RouteId::Local)], start_index: Some(0), autoplay: None })
        .await
        .unwrap();
    rig.events.lock().clear();
    rig.local.emit(AdapterEvent::Error { message: "output device lost: unplugged".into(), retriable: false, code: None });
    flush_microtasks().await;
    let errors = error_events(&rig.events.lock());
    assert_eq!(errors.len(), 1);
    assert!(
        matches!(&errors[0], CoordinatorEvent::Error { route: RouteId::Local, retriable: false, message, .. } if message == "output device lost: unplugged")
    );
}

#[tokio::test(start_paused = true)]
async fn a_coded_unsolicited_error_reaches_the_snapshot_unchanged() {
    let rig = make_rig();
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue { items: vec![fake_item("a", RouteId::Local)], start_index: Some(0), autoplay: None })
        .await
        .unwrap();
    rig.events.lock().clear();
    rig.local.emit(AdapterEvent::Error { message: "license refused".into(), retriable: false, code: Some("drm-license".into()) });
    flush_microtasks().await;
    let errors = error_events(&rig.events.lock());
    assert_eq!(errors.len(), 1);
    assert!(matches!(&errors[0], CoordinatorEvent::Error { code: Some(code), .. } if code == "drm-license"));
    assert_eq!(rig.coordinator.snapshot().last_error.as_ref().and_then(|error| error.code.as_deref()), Some("drm-license"));
}

#[tokio::test(start_paused = true)]
async fn a_coded_play_failure_reaches_the_snapshot_unchanged() {
    let rig = make_rig();
    rig.provider.set_fail_play_coded("license refused", false, "drm-license");
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::YoutubeMusic)],
            start_index: Some(0),
            autoplay: None,
        })
        .await
        .unwrap();
    flush_microtasks().await;
    let errors = error_events(&rig.events.lock());
    assert_eq!(errors.len(), 1);
    assert!(matches!(&errors[0], CoordinatorEvent::Error { retriable: false, code: Some(code), .. } if code == "drm-license"));
    let last_error = rig.coordinator.snapshot().last_error.expect("coded play failure is in the snapshot");
    assert_eq!(last_error.code.as_deref(), Some("drm-license"));
    assert!(!last_error.retriable);
}
