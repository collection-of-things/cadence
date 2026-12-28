mod support;

use std::sync::Arc;
use std::time::Duration;

use cadence_coordinator::Coordinator;
use cadence_protocol::{AdapterEvent, PlaybackCommand, PlaybackStatus, RouteAdapter, RouteId};
use support::{FakeAdapter, fake_item, flush_microtasks, make_rig};
use tokio::task::JoinHandle;

struct XorShift(u64);

impl XorShift {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, upper: usize) -> usize {
        (self.next() % upper as u64) as usize
    }

    fn bool(&mut self) -> bool {
        self.next() & 1 == 1
    }
}

struct Real {
    coordinator: Arc<Coordinator>,
    local: Arc<FakeAdapter>,
    yt: Arc<FakeAdapter>,
    pending: Vec<JoinHandle<()>>,
}

impl Real {
    fn commands_in_flight(&self) -> usize {
        self.pending.iter().filter(|handle| !handle.is_finished()).count()
    }

    fn adapter_in_flight(&self) -> usize {
        self.local.in_flight() + self.yt.in_flight()
    }

    fn track(&mut self, command: PlaybackCommand) {
        let coordinator = self.coordinator.clone();
        self.pending.push(tokio::spawn(async move {
            let _ = coordinator.handle_command(command).await;
        }));
    }

    fn adapters(&self) -> [&FakeAdapter; 2] {
        [&self.local, &self.yt]
    }
}

fn check_invariants(real: &Real) {
    let snap = real.coordinator.snapshot();
    let sounding = real
        .adapters()
        .into_iter()
        .filter(|adapter| adapter.sounding_generation() != 0 && adapter.stop_pending() == 0 && !adapter.stop_failed())
        .map(|adapter| (adapter.route(), adapter.sounding_generation()))
        .collect::<Vec<_>>();
    assert!(
        sounding.len() <= 1,
        "dual audible engines: {sounding:?}; status={:?}; lease={:?}; index={}; local={:?}; yt={:?}; adapter_in_flight={}; commands_in_flight={}",
        snap.status,
        snap.lease,
        real.coordinator.queue().current_index,
        real.local.calls(),
        real.yt.calls(),
        real.adapter_in_flight(),
        real.commands_in_flight(),
    );

    let settled = real.adapter_in_flight() == 0 && real.commands_in_flight() == 0 && snap.status != PlaybackStatus::Loading;
    if settled && snap.status == PlaybackStatus::Playing {
        assert!(snap.lease.is_some(), "playing without a lease");
        let lease_qid = snap.lease.as_ref().map(|lease| lease.queue_id.clone());
        let known = lease_qid.as_ref().is_some_and(|qid| real.coordinator.queue().items.iter().any(|item| item.queue_id == *qid));
        if known {
            assert_eq!(snap.current.as_ref().map(|item| item.queue_id.clone()), lease_qid, "playing lease does not name the current item");
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum AdapterMethod {
    Prepare,
    Play,
    Stop,
    SetVolume,
}

impl AdapterMethod {
    fn as_str(self) -> &'static str {
        match self {
            Self::Prepare => "prepare",
            Self::Play => "play",
            Self::Stop => "stop",
            Self::SetVolume => "setVolume",
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum StartedMode {
    Plain,
    Promoted,
    Foreign,
}

#[derive(Clone, Debug)]
enum Action {
    SetQueue { items: usize, autoplay: bool, cross_route: bool },
    PlayIndex { index: usize },
    EmitEnded { gen_delta: i64, with_queue_id: bool },
    EmitStarted { gen_delta: i64, mode: StartedMode, pick: usize },
    WaitPromotion,
    InjectFault { which: usize, method: AdapterMethod, fail: bool },
    MiscPause,
    MiscResume,
    MiscMuted { muted: bool },
    MiscStop,
}

fn generate_actions(seed: u64, count: usize) -> Vec<Action> {
    let mut rng = XorShift(seed.max(1));
    (0..count)
        .map(|_| match rng.below(12) {
            0 => Action::SetQueue { items: rng.below(4) + 1, autoplay: rng.bool(), cross_route: rng.bool() },
            1 | 2 => Action::PlayIndex { index: rng.below(4) },
            3 | 4 => Action::EmitEnded { gen_delta: rng.below(2) as i64, with_queue_id: rng.bool() },
            5 | 6 => Action::EmitStarted {
                gen_delta: rng.below(2) as i64,
                mode: match rng.below(3) {
                    0 => StartedMode::Plain,
                    1 => StartedMode::Promoted,
                    _ => StartedMode::Foreign,
                },
                pick: rng.below(4),
            },
            7 => Action::WaitPromotion,
            8 => Action::InjectFault {
                which: rng.below(2),
                method: match rng.below(4) {
                    0 => AdapterMethod::Prepare,
                    1 => AdapterMethod::Play,
                    2 => AdapterMethod::Stop,
                    _ => AdapterMethod::SetVolume,
                },
                fail: rng.bool(),
            },
            9 => Action::MiscPause,
            10 => Action::MiscResume,
            11 if rng.bool() => Action::MiscMuted { muted: rng.bool() },
            _ => Action::MiscStop,
        })
        .collect()
}

async fn run_trace(actions: Vec<Action>) {
    let rig = make_rig();
    let mut real = Real { coordinator: rig.coordinator.clone(), local: rig.local.clone(), yt: rig.provider.clone(), pending: Vec::new() };
    let mut queue_len = 0usize;

    for action in actions {
        match action {
            Action::SetQueue { items, autoplay, cross_route } => {
                let items_vec = (0..items)
                    .map(|i| fake_item(&format!("f{i}"), if cross_route && i % 3 == 2 { RouteId::YoutubeMusic } else { RouteId::Local }))
                    .collect();
                real.track(PlaybackCommand::SetQueue { items: items_vec, start_index: Some(0), autoplay: Some(autoplay) });
                queue_len = items;
            }
            Action::PlayIndex { index } => {
                if queue_len > 0 {
                    let item = real.coordinator.queue().items.get(index % queue_len).cloned();
                    if let Some(item) = item {
                        real.track(PlaybackCommand::Play { queue_id: Some(item.queue_id) });
                    }
                }
            }
            Action::EmitEnded { gen_delta, with_queue_id } => {
                let lease = real.coordinator.snapshot().lease;
                if let Some(lease) = lease {
                    let engine = if lease.route == RouteId::YoutubeMusic { &real.yt } else { &real.local };
                    engine.emit(AdapterEvent::Ended {
                        generation_id: lease.generation_id + gen_delta,
                        queue_id: if with_queue_id { Some(lease.queue_id) } else { None },
                        gapless: None,
                        continues: None,
                    });
                }
            }
            Action::EmitStarted { gen_delta, mode, pick } => {
                let lease = real.coordinator.snapshot().lease;
                if let Some(lease) = lease {
                    let engine = if lease.route == RouteId::YoutubeMusic { &real.yt } else { &real.local };
                    if gen_delta != 0 || engine.played_items().iter().any(|play| play.generation_id == lease.generation_id) {
                        let queue = real.coordinator.queue();
                        let items = &queue.items;
                        let queue_id = match mode {
                            StartedMode::Foreign => Arc::from("q-foreign"),
                            _ => items.get(pick % items.len().max(1)).map_or_else(|| Arc::from("q-foreign"), |item| item.queue_id.clone()),
                        };
                        let generation = lease.generation_id + gen_delta;
                        if gen_delta == 0 && lease.route == engine.route() {
                            engine.set_sounding_generation(generation);
                        }
                        engine.emit(AdapterEvent::Started {
                            generation_id: generation,
                            queue_id: Some(queue_id),
                            duration_ms: None,
                            promoted: Some(!matches!(mode, StartedMode::Plain)),
                        });
                    }
                }
            }
            Action::WaitPromotion => {
                tokio::time::sleep(Duration::from_millis(700)).await;
            }
            Action::InjectFault { which, method, fail } => {
                let engine = if which == 0 { &real.local } else { &real.yt };
                if fail {
                    engine.fail_once(method.as_str(), &format!("injected {} failure", method.as_str()));
                } else {
                    engine.delay_once(method.as_str(), 25);
                }
            }
            Action::MiscPause => real.track(PlaybackCommand::Pause),
            Action::MiscResume => real.track(PlaybackCommand::Resume),
            Action::MiscMuted { muted } => real.track(PlaybackCommand::SetMuted { muted }),
            Action::MiscStop => real.track(PlaybackCommand::Stop),
        }
        flush_microtasks().await;
        check_invariants(&real);
    }

    for _ in 0..6 {
        tokio::time::sleep(Duration::from_millis(750)).await;
        flush_microtasks().await;
    }
    let pending = std::mem::take(&mut real.pending);
    for handle in pending {
        let _ = handle.await;
    }
    flush_microtasks().await;
    check_invariants(&real);
}

#[tokio::test(start_paused = true)]
async fn holds_the_spec_invariants_across_random_traces() {
    // Deterministic seed stream: the same coverage class as the fast-check test,
    // reproducible without a network-fetched property-test dependency.
    for run in 0..40u64 {
        let mut seed_rng = XorShift(0x5eed_5eed_5eed_u64 + run * 0x9e37_79b9);
        let count = 8 + seed_rng.below(33);
        let seed = seed_rng.next();
        run_trace(generate_actions(seed, count)).await;
    }
}
