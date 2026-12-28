mod support;

use std::sync::Arc;

use cadence_protocol::{ActiveOutput, AdapterEvent, BitDepth, CoordinatorEvent, FftFrame, PlaybackCommand, RouteId};
use support::{FakeAdapter, fake_item, flush_microtasks, make_rig};

fn output() -> ActiveOutput {
    ActiveOutput {
        device_name: "Speakers".into(),
        sample_rate_hz: 48_000.0,
        channels: 2,
        bit_depth: BitDepth::Float,
        fidelity_bypass: false,
        exclusive: false,
    }
}

fn spectrum(generation_id: i64) -> AdapterEvent {
    AdapterEvent::Fft(FftFrame { bands: Arc::from([0.5_f32]), peak: 0.5, at_ms: 0.0, generation_id })
}

#[tokio::test(start_paused = true)]
async fn the_negotiated_output_reaches_the_snapshot_only_while_something_is_leased() {
    let rig = make_rig();
    rig.coordinator.notify_output(output());
    assert_eq!(rig.coordinator.snapshot().output, None);

    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue { items: vec![fake_item("a", RouteId::Local)], start_index: Some(0), autoplay: None })
        .await
        .unwrap();
    flush_microtasks().await;
    rig.coordinator.notify_output(output());
    assert_eq!(rig.coordinator.snapshot().output, Some(output()));
}

#[tokio::test(start_paused = true)]
async fn the_shared_engine_spectrum_follows_the_live_generation() {
    let rig = make_rig();
    rig.registry.register(FakeAdapter::new(RouteId::SpotifyLibrespot));
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("a", RouteId::SpotifyLibrespot)],
            start_index: Some(0),
            autoplay: None,
        })
        .await
        .unwrap();
    flush_microtasks().await;
    let generation = rig.coordinator.snapshot().lease.expect("a lease").generation_id;
    let frames = || rig.events.lock().iter().filter(|event| matches!(event, CoordinatorEvent::Fft(_))).count();
    rig.local.emit(spectrum(generation - 1));
    assert_eq!(frames(), 0);
    rig.local.emit(spectrum(generation));
    assert_eq!(frames(), 1);
}
