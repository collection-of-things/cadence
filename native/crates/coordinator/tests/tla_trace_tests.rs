#![cfg(feature = "tla-trace")]

mod support;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cadence_coordinator::trace::{SpecKind, TraceRecorder};
use cadence_coordinator::{AdapterRegistry, Coordinator, CoordinatorDeps, PLAYBACK_SECTION};
use cadence_protocol::{AdapterEvent, PlaybackCommand, PlaybackStatus, RepeatMode, RouteId};
use cadence_settings::SettingsStore;
use parking_lot::Mutex;
use serde_json::json;
use support::{FakeAdapter, fake_item, flush_microtasks};

/// Real wall-clock timeout guard (independent of Tokio paused time) so deadlocks abort promptly.
struct WallTimeout {
    cancel: std::sync::mpsc::Sender<()>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl WallTimeout {
    fn arm(name: &'static str, secs: u64) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let handle = std::thread::spawn(move || {
            if matches!(rx.recv_timeout(Duration::from_secs(secs)), Err(std::sync::mpsc::RecvTimeoutError::Timeout)) {
                eprintln!("tla_trace_tests: `{name}` exceeded hard {secs}s wall-clock limit");
                std::process::abort();
            }
        });
        Self { cancel: tx, handle: Some(handle) }
    }
}

impl Drop for WallTimeout {
    fn drop(&mut self) {
        let _ = self.cancel.send(());
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

struct TracedRig {
    coordinator: Arc<Coordinator>,
    local: Arc<FakeAdapter>,
    yt: Arc<FakeAdapter>,
    recorder: Arc<TraceRecorder>,
    _dir: tempfile::TempDir,
}

fn make_traced_rig_with(
    spec: SpecKind,
    name: &str,
    settings_init: Option<serde_json::Value>,
    restore_view: Option<(Vec<&'static str>, i64)>,
    configure: impl FnOnce(&Arc<FakeAdapter>, &Arc<FakeAdapter>),
) -> TracedRig {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Arc::new(SettingsStore::new(dir.path()));
    if let Some(val) = settings_init {
        store.save_section(PLAYBACK_SECTION, val).expect("seed settings");
    }
    let registry = Arc::new(AdapterRegistry::new());
    let local = FakeAdapter::new(RouteId::Local);
    let yt = FakeAdapter::new(RouteId::YoutubeMusic);
    configure(&local, &yt);
    registry.register(local.clone());
    registry.register(yt.clone());

    let local_probe = local.clone();
    let yt_probe = yt.clone();
    let probe = Arc::new(move |route: RouteId| match route {
        RouteId::Local => local_probe.sounding_generation() != 0,
        RouteId::YoutubeMusic => yt_probe.sounding_generation() != 0,
        _ => false,
    });
    let recorder = TraceRecorder::new(spec, name, Some(probe));
    if let Some((items, idx)) = restore_view {
        recorder.init_restore(items, idx);
    }
    let coordinator =
        Coordinator::new_traced(CoordinatorDeps { registry, store, runtime: tokio::runtime::Handle::current() }, recorder.clone());
    TracedRig { coordinator, local, yt, recorder, _dir: dir }
}

fn maybe_export_trace(recorder: &TraceRecorder) {
    if let Ok(dir) = std::env::var("CADENCE_TLA_TRACE_DIR") {
        let path = recorder.write_to_dir(&PathBuf::from(dir)).expect("write trace");
        assert!(path.exists());
    }
}

fn handoff_queue() -> Vec<cadence_protocol::QueueItem> {
    vec![fake_item("h1", RouteId::Local), fake_item("h2", RouteId::Local), fake_item("h3", RouteId::YoutubeMusic)]
}

async fn setup_handoff_queue(rig: &TracedRig) -> [Arc<str>; 3] {
    rig.coordinator.handle_command(PlaybackCommand::InsertNext { items: handoff_queue() }).await.unwrap();
    flush_microtasks().await;
    let items = rig.coordinator.queue().items.clone();
    [items[0].queue_id.clone(), items[1].queue_id.clone(), items[2].queue_id.clone()]
}

#[tokio::test(start_paused = true)]
async fn handoff_cross_route_resilence_and_paired_promotion_traces() {
    let _timeout = WallTimeout::arm("handoff_cross_route_resilence_and_paired_promotion_traces", 15);
    // 1. Cross-route handoff with mid-stop self-promotion resurrection -> resilence clears outgoing.
    let rig = make_traced_rig_with(SpecKind::CoordinatorHandoff, "cross_route_resilence", None, None, |_, _| {});
    let [q1, _q2, q3] = setup_handoff_queue(&rig).await;
    rig.local.fail_once("prefetch", "skip prefetch");
    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(q1) }).await.unwrap();
    flush_microtasks().await;

    let resurrected = Arc::new(Mutex::new(false));
    let resurrected_stop = resurrected.clone();
    rig.local.set_stop_hook(Some(Arc::new(move |adapter, _lease| {
        let mut r = resurrected_stop.lock();
        if !*r {
            *r = true;
            adapter.set_sounding_generation(1);
            adapter.emit(AdapterEvent::Started {
                generation_id: 1,
                queue_id: Some(Arc::from("q-foreign")),
                duration_ms: None,
                promoted: Some(true),
            });
        }
    })));
    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(q3) }).await.unwrap();
    flush_microtasks().await;
    assert_eq!(rig.local.sounding_generation(), 0);
    assert_eq!(rig.yt.sounding_generation(), 2);
    maybe_export_trace(&rig.recorder);

    // 2. Paired native gapless promotion (1 -> 2).
    let rig2 = make_traced_rig_with(SpecKind::CoordinatorHandoff, "paired_promotion", None, None, |_, _| {});
    let [q1, q2, _q3] = setup_handoff_queue(&rig2).await;
    rig2.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(q1) }).await.unwrap();
    flush_microtasks().await;
    rig2.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: None, gapless: None, continues: Some(true) });
    rig2.local.set_sounding_generation(1);
    rig2.local.emit(AdapterEvent::Started { generation_id: 1, queue_id: Some(q2), duration_ms: None, promoted: Some(true) });
    flush_microtasks().await;
    maybe_export_trace(&rig2.recorder);
}

#[tokio::test(start_paused = true)]
async fn handoff_stale_play_and_prepare_fail_and_timer_traces() {
    let _timeout = WallTimeout::arm("handoff_stale_play_and_prepare_fail_and_timer_traces", 15);
    // 1. Stale play resolve + play failure lease release.
    let rig = make_traced_rig_with(SpecKind::CoordinatorHandoff, "play_fail_lease_release", None, None, |_, _| {});
    let [q1, q2, _q3] = setup_handoff_queue(&rig).await;
    rig.local.fail_once("prefetch", "no pf");
    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(q1) }).await.unwrap();
    flush_microtasks().await;
    rig.local.set_fail_play("play error");
    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(q2) }).await.unwrap();
    flush_microtasks().await;
    // Late started on failed gen 2 is gated out.
    rig.local.emit(AdapterEvent::Started { generation_id: 2, queue_id: None, duration_ms: None, promoted: None });
    flush_microtasks().await;
    maybe_export_trace(&rig.recorder);

    // 2. Prepare fail after self-promotion rollback: lease moves to promoted successor q3 (= succ[2]).
    let rig2 = make_traced_rig_with(SpecKind::CoordinatorHandoff, "prepare_fail_rollback", None, None, |_, _| {});
    let [q1, q2, q3] = setup_handoff_queue(&rig2).await;
    rig2.local.fail_once("prefetch", "no pf");
    rig2.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(q1) }).await.unwrap();
    flush_microtasks().await;
    rig2.local.set_prepare_hook(Some(Arc::new(move |adapter| {
        adapter.emit(AdapterEvent::Started { generation_id: 1, queue_id: Some(q3.clone()), duration_ms: None, promoted: Some(true) });
    })));
    rig2.local.set_fail_prepare("prepare refused");
    rig2.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(q2) }).await.unwrap();
    flush_microtasks().await;
    maybe_export_trace(&rig2.recorder);

    // 3. Unresolved ended with prefetch -> TimerFire -> advances to successor.
    let rig3 = make_traced_rig_with(SpecKind::CoordinatorHandoff, "legacy_ended_timer_fire", None, None, |_, _| {});
    let [q1, _q2, _q3] = setup_handoff_queue(&rig3).await;
    rig3.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(q1) }).await.unwrap();
    flush_microtasks().await;
    rig3.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: None, gapless: None, continues: None });
    tokio::time::sleep(Duration::from_millis(650)).await;
    flush_microtasks().await;
    maybe_export_trace(&rig3.recorder);

    // 4. Stale advance skipped when user preempts.
    let rig4 = make_traced_rig_with(SpecKind::CoordinatorHandoff, "stale_advance_skip", None, None, |_, _| {});
    let [q1, q2, _q3] = setup_handoff_queue(&rig4).await;
    rig4.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(q1) }).await.unwrap();
    flush_microtasks().await;
    let prep_gate = rig4.local.defer_next_prepare();
    let coord4 = rig4.coordinator.clone();
    let play_b = tokio::spawn(async move { coord4.handle_command(PlaybackCommand::Play { queue_id: Some(q2) }).await });
    flush_microtasks().await;
    rig4.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: None, gapless: None, continues: None });
    tokio::time::sleep(Duration::from_millis(650)).await;
    prep_gate.notify_one();
    play_b.await.unwrap().unwrap();
    flush_microtasks().await;
    maybe_export_trace(&rig4.recorder);

    // 5. CommitLease reasserts currentIndex after mid-prepare self-promotion (to succ[2]=q3).
    let rig5 = make_traced_rig_with(SpecKind::CoordinatorHandoff, "index_reassert_commit", None, None, |_, _| {});
    let [q1, q2, q3] = setup_handoff_queue(&rig5).await;
    rig5.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(q1) }).await.unwrap();
    flush_microtasks().await;
    let q3_for_hook = q3.clone();
    rig5.local.set_prepare_hook(Some(Arc::new(move |adapter| {
        adapter.emit(AdapterEvent::Started {
            generation_id: 1,
            queue_id: Some(q3_for_hook.clone()),
            duration_ms: None,
            promoted: Some(true),
        });
    })));
    rig5.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(q2) }).await.unwrap();
    flush_microtasks().await;
    maybe_export_trace(&rig5.recorder);

    // 6. Stale play resolve: ended on last track clears lease while play await is in flight.
    let rig6 = make_traced_rig_with(SpecKind::CoordinatorHandoff, "stale_play_resolve", None, None, |_, _| {});
    let [_q1, _q2, q3] = setup_handoff_queue(&rig6).await;
    let play_gate6 = rig6.yt.defer_next_play();
    let coord6 = rig6.coordinator.clone();
    let p6 = tokio::spawn(async move { coord6.handle_command(PlaybackCommand::Play { queue_id: Some(q3) }).await });
    flush_microtasks().await;
    rig6.yt.set_sounding_generation(1);
    rig6.yt.emit(AdapterEvent::Started { generation_id: 1, queue_id: None, duration_ms: None, promoted: None });
    rig6.yt.emit(AdapterEvent::Ended { generation_id: 1, queue_id: None, gapless: None, continues: None });
    play_gate6.notify_one();
    p6.await.unwrap().unwrap();
    flush_microtasks().await;
    maybe_export_trace(&rig6.recorder);
}

/// A newer command overtakes a start that never finishes, in either phase and on either route.
#[tokio::test(start_paused = true)]
async fn handoff_overtaken_start_traces() {
    let _timeout = WallTimeout::arm("handoff_overtaken_start_traces", 15);
    for (name, stuck_route, in_prepare) in [
        ("overtaken_play_same_route", RouteId::Local, false),
        ("overtaken_play_cross_route", RouteId::YoutubeMusic, false),
        ("overtaken_prepare_same_route", RouteId::Local, true),
        ("overtaken_prepare_cross_route", RouteId::YoutubeMusic, true),
    ] {
        let rig = make_traced_rig_with(SpecKind::CoordinatorHandoff, name, None, None, |_, _| {});
        let [q1, q2, q3] = setup_handoff_queue(&rig).await;
        let (stuck_item, other, adapter) = if stuck_route == RouteId::Local { (q2, q3, &rig.local) } else { (q3, q2, &rig.yt) };
        // Never released: the next command must not need it.
        let _gate = if in_prepare { adapter.defer_next_prepare() } else { adapter.defer_next_play() };
        let stuck = rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(stuck_item) });
        let stuck = tokio::spawn(stuck);
        flush_microtasks().await;
        assert_eq!(rig.coordinator.snapshot().status, PlaybackStatus::Loading);
        // Edits do not wait for the song that is loading.
        rig.coordinator.handle_command(PlaybackCommand::Remove { queue_ids: vec![other] }).await.unwrap();
        rig.coordinator.handle_command(PlaybackCommand::SetRepeat { repeat: RepeatMode::All }).await.unwrap();
        assert_eq!(rig.coordinator.snapshot().status, PlaybackStatus::Loading);
        rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(q1.clone()) }).await.unwrap();
        stuck.await.unwrap().unwrap();
        flush_microtasks().await;
        let snapshot = rig.coordinator.snapshot();
        assert_eq!((snapshot.status, snapshot.current.map(|item| item.queue_id)), (PlaybackStatus::Playing, Some(q1)), "{name}");
        maybe_export_trace(&rig.recorder);
    }
}

#[tokio::test(start_paused = true)]
async fn handoff_stale_prefetch_after_prepare_fail_trace() {
    let _timeout = WallTimeout::arm("handoff_stale_prefetch_after_prepare_fail_trace", 15);
    // Reproduces PendingPrefetchSound bug when spawn_prefetch_successor checks lease.gen instead of state.generation.
    let rig = make_traced_rig_with(SpecKind::CoordinatorHandoff, "stale_prefetch_prepare_fail", None, None, |_, _| {});
    let [q1, q2, _q3] = setup_handoff_queue(&rig).await;
    let pf_gate = rig.local.defer_next_prefetch();
    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(q1) }).await.unwrap();
    flush_microtasks().await;

    rig.local.set_fail_prepare("prepare fail");
    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(q2) }).await.unwrap();
    flush_microtasks().await;
    rig.local.clear_fail_prepare();

    pf_gate.notify_one();
    flush_microtasks().await;
    maybe_export_trace(&rig.recorder);
}

#[tokio::test(start_paused = true)]
async fn handoff_gen_only_staleness_trace() {
    let _timeout = WallTimeout::arm("handoff_gen_only_staleness_trace", 15);
    let rig = make_traced_rig_with(SpecKind::CoordinatorHandoff, "gen_only_staleness", None, None, |_, _| {});
    let [q1, q2, _q3] = setup_handoff_queue(&rig).await;
    rig.local.set_fail_prefetch("no pf");
    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(q1) }).await.unwrap();
    flush_microtasks().await;

    rig.local.delay_once("setVolume", 200);
    let coord = rig.coordinator.clone();
    let vol = tokio::spawn(async move { coord.handle_command(PlaybackCommand::SetVolume { volume: 0.5 }).await });
    flush_microtasks().await;

    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: None, gapless: Some(false), continues: None });
    rig.local.set_sounding_generation(1);
    rig.local.emit(AdapterEvent::Started { generation_id: 1, queue_id: Some(q2), duration_ms: None, promoted: Some(true) });
    flush_microtasks().await;

    tokio::time::sleep(Duration::from_millis(250)).await;
    vol.await.unwrap().unwrap();
    flush_microtasks().await;
    maybe_export_trace(&rig.recorder);
}

#[tokio::test(start_paused = true)]
async fn handoff_bounded_randomized_traces() {
    let _timeout = WallTimeout::arm("handoff_bounded_randomized_traces", 15);
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    for run in 0..16u64 {
        let name = format!("rand_{run}");
        let rig = make_traced_rig_with(SpecKind::CoordinatorHandoff, &name, None, None, |_, _| {});
        let q = setup_handoff_queue(&rig).await;
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15_u64.wrapping_add(run.wrapping_mul(0x517c_c1b7)));
        let mut user_starts = 0usize;

        for _step in 0..8 {
            if rig.recorder.steps_len() >= 13 {
                break;
            }
            let lease = rig.coordinator.snapshot().lease;
            let cur_gen = lease.as_ref().map_or(0, |l| l.generation_id);
            if cur_gen >= 3 {
                break;
            }
            match rng.below(5) {
                0 if user_starts < 2 => {
                    let target = rng.below(3);
                    let qc = q[target].clone();
                    let c = rig.coordinator.clone();
                    tokio::spawn(async move {
                        let _ = c.handle_command(PlaybackCommand::Play { queue_id: Some(qc) }).await;
                    });
                    user_starts += 1;
                }
                1 => {
                    if let Some(l) = lease {
                        let adapter = if l.route == RouteId::YoutubeMusic { &rig.yt } else { &rig.local };
                        if adapter.sounding_generation() == l.generation_id {
                            adapter.emit(AdapterEvent::Ended {
                                generation_id: l.generation_id,
                                queue_id: None,
                                gapless: None,
                                continues: None,
                            });
                        }
                    }
                }
                2 => {
                    if let Some(l) = lease {
                        let adapter = if l.route == RouteId::YoutubeMusic { &rig.yt } else { &rig.local };
                        if adapter.sounding_generation() == 0 && cur_gen > 0 {
                            adapter.set_sounding_generation(l.generation_id);
                            adapter.emit(AdapterEvent::Started {
                                generation_id: l.generation_id,
                                queue_id: Some(l.queue_id),
                                duration_ms: None,
                                promoted: None,
                            });
                        }
                    }
                }
                3 if user_starts < 2 => {
                    let target = rng.below(3);
                    if rng.below(2) == 0 {
                        rig.local.fail_once("prepare", "transient prepare fault");
                    } else {
                        rig.local.fail_once("stop", "transient stop fault");
                    }
                    let qc = q[target].clone();
                    let c = rig.coordinator.clone();
                    tokio::spawn(async move {
                        let _ = c.handle_command(PlaybackCommand::Play { queue_id: Some(qc) }).await;
                    });
                    user_starts += 1;
                }
                _ => {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            }
            flush_microtasks().await;
        }
        tokio::time::sleep(Duration::from_millis(700)).await;
        flush_microtasks().await;
        maybe_export_trace(&rig.recorder);
    }
}

#[tokio::test(start_paused = true)]
async fn lease_spec_trace() {
    let _timeout = WallTimeout::arm("lease_spec_trace", 15);
    let rig = make_traced_rig_with(SpecKind::CoordinatorLease, "stale_foreign_dedupe", None, None, |_, _| {});
    let i1 = fake_item("l1", RouteId::Local);
    let i2 = fake_item("l2", RouteId::Local);
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue { items: vec![i1, i2], start_index: None, autoplay: Some(false) })
        .await
        .unwrap();
    rig.coordinator.handle_command(PlaybackCommand::SetRepeat { repeat: RepeatMode::All }).await.unwrap();
    let q1 = rig.coordinator.queue().items[0].queue_id.clone();

    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(q1.clone()) }).await.unwrap();
    flush_microtasks().await;
    // Wrong gen 2 (while lease is gen 1) and foreign route yt must not affect posGen/advGen.
    rig.local.emit(AdapterEvent::Position { generation_id: 2, position_ms: 5000.0, at_ms: 5000.0 });
    rig.yt.emit(AdapterEvent::Position { generation_id: 1, position_ms: 5000.0, at_ms: 5000.0 });
    rig.local.emit(AdapterEvent::Position { generation_id: 1, position_ms: 1000.0, at_ms: 1000.0 });
    // Duplicate ended for (1, q1) only advances once.
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: Some(q1.clone()), gapless: None, continues: Some(false) });
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: Some(q1), gapless: None, continues: Some(false) });
    flush_microtasks().await;
    // Stale gen 1 position after gen 2 minted is also ignored.
    rig.local.emit(AdapterEvent::Position { generation_id: 1, position_ms: 9000.0, at_ms: 9000.0 });
    rig.coordinator.handle_command(PlaybackCommand::Stop).await.unwrap();
    maybe_export_trace(&rig.recorder);
}

#[tokio::test(start_paused = true)]
async fn restore_spec_traces() {
    let _timeout = WallTimeout::arm("restore_spec_traces", 15);
    let valid_item = fake_item("r1", RouteId::Local);
    let good_saved = json!({
        "version": 1,
        "queue": {
            "owner": "coordinator",
            "items": [{ "queueId": "q1", "track": valid_item.track }],
            "currentIndex": 0,
            "shuffle": false,
            "repeat": "off"
        },
        "positionMs": 12000,
        "volume": 1,
        "muted": false,
        "fidelityMode": false,
        "replayGain": false,
        "volumeByRoute": {}
    });
    let rig = make_traced_rig_with(
        SpecKind::CoordinatorRestore,
        "valid_restart_no_autoplay",
        Some(good_saved),
        Some((vec!["good"], 0)),
        |local, _| local.set_features(|f| f.restore_after_engine_restart = true),
    );
    assert_eq!(rig.coordinator.snapshot().status, PlaybackStatus::Paused);
    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: None }).await.unwrap();
    assert_eq!(rig.coordinator.snapshot().status, PlaybackStatus::Playing);
    rig.coordinator.notify_engine_unavailable(RouteId::Local);
    rig.coordinator.notify_engine_restarted(RouteId::Local).await;
    flush_microtasks().await;
    assert_eq!(rig.coordinator.snapshot().status, PlaybackStatus::Paused);
    rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: None }).await.unwrap();
    rig.coordinator.handle_command(PlaybackCommand::Pause).await.unwrap();
    maybe_export_trace(&rig.recorder);

    let corrupt_oob = json!({
        "version": 1,
        "queue": {
            "owner": "coordinator",
            "items": [{ "queueId": "q1", "track": valid_item.track }],
            "currentIndex": 3,
            "shuffle": false,
            "repeat": "off"
        },
        "positionMs": 12000,
    });
    let rig_bad =
        make_traced_rig_with(SpecKind::CoordinatorRestore, "reject_corrupt_oob", Some(corrupt_oob), Some((vec!["good"], 3)), |_, _| {});
    assert_eq!(rig_bad.coordinator.snapshot().status, PlaybackStatus::Stopped);
    assert!(rig_bad.coordinator.queue().items.is_empty());
    maybe_export_trace(&rig_bad.recorder);
}

#[tokio::test(start_paused = true)]
async fn chain_spec_trace() {
    let _timeout = WallTimeout::arm("chain_spec_trace", 15);
    let rig = make_traced_rig_with(SpecKind::CoordinatorChain, "chain_progress", None, None, |local, _| {
        local.set_fail_prepare("fail");
        local.set_fail_prefetch("no pf");
    });
    rig.coordinator.subscribe(Arc::new(|ev| {
        if matches!(ev, cadence_protocol::CoordinatorEvent::Error { .. }) {
            panic!("crashing listener");
        }
    }));
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("c1", RouteId::Local)],
            start_index: Some(0),
            autoplay: Some(true),
        })
        .await
        .unwrap();
    rig.local.hang_next_set_volume();
    let coord = rig.coordinator.clone();
    let v = tokio::spawn(async move { coord.handle_command(PlaybackCommand::SetVolume { volume: 0.5 }).await });
    flush_microtasks().await;
    tokio::time::sleep(Duration::from_millis(11_000)).await;
    v.await.unwrap().unwrap();
    rig.coordinator.handle_command(PlaybackCommand::SetMuted { muted: true }).await.unwrap();
    maybe_export_trace(&rig.recorder);

    // An edit behind a start that is waiting for its adapter runs before it.
    let rig = make_traced_rig_with(SpecKind::CoordinatorChain, "chain_meanwhile", None, None, |_, _| {});
    rig.coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: vec![fake_item("c1", RouteId::Local)],
            start_index: None,
            autoplay: Some(false),
        })
        .await
        .unwrap();
    let gate = rig.local.defer_next_prepare();
    let first = rig.coordinator.queue().items[0].queue_id.clone();
    let stuck = tokio::spawn(rig.coordinator.handle_command(PlaybackCommand::Play { queue_id: Some(first) }));
    flush_microtasks().await;
    rig.coordinator.handle_command(PlaybackCommand::SetRepeat { repeat: RepeatMode::One }).await.unwrap();
    gate.notify_one();
    stuck.await.unwrap().unwrap();
    maybe_export_trace(&rig.recorder);
}
