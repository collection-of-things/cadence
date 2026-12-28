mod support;

use std::sync::Arc;
use std::time::Duration;

use cadence_coordinator::{AdapterRegistry, Coordinator, CoordinatorDeps};
use cadence_protocol::{AdapterEvent, CoordinatorEvent, PlaybackCommand, PlaybackStatus, RouteId};
use cadence_settings::SettingsStore;
use parking_lot::Mutex;
use support::{FakeAdapter, fake_item, flush_microtasks};

const WINDOW: Duration = Duration::from_millis(600);

struct Playing {
    coordinator: Arc<Coordinator>,
    local: Arc<FakeAdapter>,
    qids: Vec<Arc<str>>,
    events: Arc<Mutex<Vec<CoordinatorEvent>>>,
    _dir: tempfile::TempDir,
}

impl Playing {
    fn qid(&self, index: usize) -> Arc<str> {
        self.qids[index].clone()
    }

    fn ended_events(&self) -> Vec<Arc<str>> {
        self.events
            .lock()
            .iter()
            .filter_map(|event| match event {
                CoordinatorEvent::TrackEnded { queue_id, .. } => Some(queue_id.clone()),
                _ => None,
            })
            .collect()
    }

    fn played(&self) -> Vec<Arc<str>> {
        self.local.played_items().into_iter().map(|item| item.queue_id).collect()
    }
}

async fn playing(ids: &[&str], prefetch: bool) -> Playing {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Arc::new(SettingsStore::new(dir.path()));
    let registry = Arc::new(AdapterRegistry::new());
    let local = FakeAdapter::new(RouteId::Local);
    if !prefetch {
        local.set_fail_prefetch("no prefetch");
    }
    registry.register(local.clone());
    let coordinator = Coordinator::new(CoordinatorDeps { registry, store, runtime: tokio::runtime::Handle::current() });
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink_events = events.clone();
    coordinator.subscribe(Arc::new(move |event| sink_events.lock().push(event)));
    coordinator
        .handle_command(PlaybackCommand::SetQueue {
            items: ids.iter().map(|id| fake_item(id, RouteId::Local)).collect(),
            start_index: Some(0),
            autoplay: Some(true),
        })
        .await
        .unwrap();
    flush_microtasks().await;
    let qids = coordinator.queue().items.iter().map(|item| item.queue_id.clone()).collect();
    Playing { coordinator, local, qids, events, _dir: dir }
}

#[tokio::test(start_paused = true)]
async fn acts_once_on_a_repeated_ended_for_the_same_generation_and_item() {
    let rig = playing(&["a", "b"], true).await;
    assert!(rig.local.calls().contains(&format!("prefetch:{}", rig.qid(1))));
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: Some(rig.qid(0)), gapless: None, continues: None });
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: Some(rig.qid(0)), gapless: None, continues: None });
    flush_microtasks().await;
    assert_eq!(rig.ended_events().len(), 1);
    tokio::time::sleep(WINDOW).await;
    flush_microtasks().await;
    assert_eq!(rig.played(), vec![rig.qid(0), rig.qid(1)]);
}

#[tokio::test(start_paused = true)]
async fn counts_each_item_that_ends_under_one_promoted_generation() {
    let rig = playing(&["a", "b", "c"], true).await;
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: Some(rig.qid(0)), gapless: None, continues: None });
    rig.local.emit(AdapterEvent::Started { generation_id: 1, queue_id: Some(rig.qid(1)), duration_ms: None, promoted: Some(true) });
    tokio::time::sleep(Duration::from_millis(50)).await;
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: Some(rig.qid(1)), gapless: None, continues: None });
    flush_microtasks().await;
    assert_eq!(rig.ended_events(), vec![rig.qid(0), rig.qid(1)]);
}

#[tokio::test(start_paused = true)]
async fn drives_the_advance_itself_exactly_when_the_window_passes() {
    let rig = playing(&["a", "b"], true).await;
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: Some(rig.qid(0)), gapless: None, continues: None });
    tokio::time::sleep(WINDOW - Duration::from_millis(1)).await;
    flush_microtasks().await;
    assert_eq!(rig.played(), vec![rig.qid(0)]);
    tokio::time::sleep(Duration::from_millis(1)).await;
    flush_microtasks().await;
    assert_eq!(rig.played(), vec![rig.qid(0), rig.qid(1)]);
}

#[tokio::test(start_paused = true)]
async fn advances_at_once_when_nothing_was_prefetched() {
    let rig = playing(&["a", "b"], false).await;
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: Some(rig.qid(0)), gapless: None, continues: None });
    tokio::time::sleep(Duration::from_millis(50)).await;
    flush_microtasks().await;
    assert_eq!(rig.played(), vec![rig.qid(0), rig.qid(1)]);
}

#[tokio::test(start_paused = true)]
async fn stops_without_advancing_when_nothing_follows() {
    let rig = playing(&["a"], true).await;
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: Some(rig.qid(0)), gapless: None, continues: None });
    tokio::time::sleep(WINDOW * 2).await;
    flush_microtasks().await;
    assert_eq!(rig.ended_events().len(), 1);
    assert_eq!(rig.played(), vec![rig.qid(0)]);
    assert_eq!(rig.coordinator.snapshot().status, PlaybackStatus::Stopped);
}

#[tokio::test(start_paused = true)]
async fn a_second_end_inside_the_window_keeps_the_first_deadline() {
    let rig = playing(&["a", "b", "c"], true).await;
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: Some(rig.qid(0)), gapless: None, continues: None });
    tokio::time::sleep(Duration::from_millis(400)).await;
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: Some(rig.qid(1)), gapless: None, continues: None });
    tokio::time::sleep(WINDOW - Duration::from_millis(400)).await;
    flush_microtasks().await;
    assert_eq!(rig.played(), vec![rig.qid(0), rig.qid(1)]);
}

enum Closer {
    EnginePromotes,
    NewStart,
    Stop,
    ProviderStopped,
}

async fn window_closer_test(close: Closer) {
    let rig = playing(&["a", "b"], true).await;
    rig.local.emit(AdapterEvent::Ended { generation_id: 1, queue_id: Some(rig.qid(0)), gapless: None, continues: None });
    match close {
        Closer::EnginePromotes => {
            rig.local.emit(AdapterEvent::Started { generation_id: 1, queue_id: Some(rig.qid(1)), duration_ms: None, promoted: Some(true) })
        }
        Closer::NewStart => rig.coordinator.handle_command(PlaybackCommand::Next).await.unwrap(),
        Closer::Stop => rig.coordinator.handle_command(PlaybackCommand::Stop).await.unwrap(),
        Closer::ProviderStopped => rig.local.emit(AdapterEvent::Stopped { generation_id: 1 }),
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    flush_microtasks().await;
    let plays_after_close = rig.played().len();
    tokio::time::sleep(WINDOW * 2).await;
    flush_microtasks().await;
    assert_eq!(rig.played().len(), plays_after_close);
}

#[tokio::test(start_paused = true)]
async fn window_closes_when_the_engine_promotes_its_prefetch() {
    window_closer_test(Closer::EnginePromotes).await;
}

#[tokio::test(start_paused = true)]
async fn window_closes_when_a_new_start_begins() {
    window_closer_test(Closer::NewStart).await;
}

#[tokio::test(start_paused = true)]
async fn window_closes_when_playback_stops() {
    window_closer_test(Closer::Stop).await;
}

#[tokio::test(start_paused = true)]
async fn window_closes_when_the_provider_tears_playback_down() {
    window_closer_test(Closer::ProviderStopped).await;
}
