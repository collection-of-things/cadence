use std::sync::Arc;

use cadence_protocol::*;

use crate::player::{PlayIntent, Player, queue_item};

fn track(id: &str, route: RouteId) -> Arc<TrackRef> {
    Arc::new(TrackRef {
        id: id.into(),
        route,
        provider: route.provider(),
        title: id.to_uppercase(),
        artists: vec![ArtistRef { name: "Artist".into(), provider_id: None }],
        album: None,
        duration_ms: 200_000.0,
        track_number: None,
        disc_number: None,
        year: None,
        genre: None,
        artwork: None,
        source: TrackSource::File { path: format!("/{id}.flac"), format: None },
        replay_gain_db: None,
        lyrics: None,
        lyrics_offset_ms: None,
        availability: Availability::Available,
        availability_detail: None,
    })
}

fn queue(ids: &[&str]) -> Arc<QueueState> {
    let items = ids.iter().map(|id| QueueItem { queue_id: (*id).into(), track: track(id, RouteId::Local), origin: None }).collect();
    Arc::new(QueueState { items, current_index: 0, ..QueueState::default() })
}

fn playing(queue: &QueueState, index: usize, generation: i64, position_ms: f64) -> PlaybackSnapshot {
    let item = queue.items[index].clone();
    PlaybackSnapshot {
        status: PlaybackStatus::Playing,
        lease: Some(PlaybackLease { generation_id: generation, route: RouteId::Local, queue_id: item.queue_id.clone(), issued_at_ms: 0.0 }),
        duration_ms: item.track.duration_ms,
        current: Some(item),
        position_ms,
        position_at_ms: 1000.0,
        ..PlaybackSnapshot::default()
    }
}

fn player() -> Player {
    let queue = queue(&["a", "b"]);
    let mut p = Player::default();
    p.load(playing(&queue, 0, 3, 5000.0), queue, Vec::new());
    p
}

fn snapshot(p: &mut Player, snapshot: PlaybackSnapshot) -> bool {
    p.apply(CoordinatorEvent::Snapshot { snapshot })
}

fn phone(queue_id: &str, position_ms: f64) -> RemoteStatus {
    RemoteStatus {
        enabled: true,
        active_output: Some(RemoteActiveOutput {
            report: RemoteOutputReport { queue_id: queue_id.into(), playing: true, position_ms, duration_ms: 0.0, volume: 0.3 },
            device_id: "d".into(),
            device_name: "Phone".into(),
            reported_at_ms: 2000.0,
        }),
        ..RemoteStatus::default()
    }
}

fn locked(route: RouteId) -> RouteCapabilities {
    RouteCapabilities { state: RouteState::Unauthenticated, ..RouteCapabilities::unavailable(route, "Sign in") }
}

#[test]
fn events_from_an_older_lease_are_ignored() {
    let mut p = player();
    let q = p.queue.clone();
    assert!(!snapshot(&mut p, playing(&q, 1, 2, 0.0)));
    assert_eq!(&*p.snapshot.current.as_ref().unwrap().queue_id, "a");
    p.apply(CoordinatorEvent::Position { position_ms: 9000.0, at_ms: 1500.0, generation_id: 2 });
    assert_eq!(p.clock.position_ms, 5000.0);
    assert!(!p.apply(CoordinatorEvent::TrackEnded { queue_id: "a".into(), generation_id: 2 }));
    assert!(snapshot(&mut p, playing(&q, 1, 4, 0.0)));
    assert_eq!(&*p.snapshot.current.as_ref().unwrap().queue_id, "b");
}

#[test]
fn position_ticks_move_the_clock_without_a_redraw() {
    let mut p = player();
    assert!(!p.apply(CoordinatorEvent::Position { position_ms: 6000.0, at_ms: 1500.0, generation_id: 3 }));
    assert_eq!(p.clock.position_at(1600.0), 6100.0);
    assert_eq!(p.snapshot.position_ms, 5000.0);
    // The next rebuilt snapshot carries the newest tick.
    p.apply(CoordinatorEvent::Queue { queue: queue(&["a", "b", "c"]) });
    assert_eq!(p.snapshot.position_ms, 6000.0);
    assert_eq!(p.clock.position_at(1e12), 200_000.0, "never past the end");
}

#[test]
fn an_ended_track_shows_the_next_one_at_once() {
    let mut p = player();
    assert!(p.apply(CoordinatorEvent::TrackEnded { queue_id: "a".into(), generation_id: 3 }));
    assert_eq!(&*p.snapshot.current.as_ref().unwrap().queue_id, "b");
    assert_eq!((p.snapshot.status, p.snapshot.position_ms), (PlaybackStatus::Loading, 0.0));

    let q = Arc::new(QueueState { current_index: 1, ..(*p.queue).clone() });
    p.apply(CoordinatorEvent::Queue { queue: q });
    p.apply(CoordinatorEvent::TrackEnded { queue_id: "b".into(), generation_id: 3 });
    assert_eq!(p.snapshot.status, PlaybackStatus::Stopped);
}

#[test]
fn only_the_newest_seek_follows_the_one_in_flight() {
    let mut p = player();
    assert_eq!(p.begin_seek(10_000.0), Some(10_000.0));
    assert_eq!(p.begin_seek(20_000.0), None);
    assert_eq!(p.begin_seek(30_000.0), None);
    // Old positions must not pull the playhead back while a seek is pending.
    p.apply(CoordinatorEvent::Position { position_ms: 5100.0, at_ms: 1500.0, generation_id: 3 });
    let q = p.queue.clone();
    snapshot(&mut p, playing(&q, 0, 3, 5200.0));
    assert_eq!((p.clock.position_ms, p.snapshot.position_ms), (30_000.0, 30_000.0));
    assert_eq!(p.finish_seek(), Some(30_000.0));
    assert_eq!(p.finish_seek(), None);
    snapshot(&mut p, playing(&q, 0, 3, 30_050.0));
    assert_eq!(p.clock.position_ms, 30_050.0);
    assert_eq!(p.begin_seek(1e9), Some(200_000.0), "clamped to the track");
    assert_eq!(p.begin_seek(-5.0), None);
    assert_eq!(p.clock.position_ms, 0.0);
}

#[test]
fn a_new_track_drops_the_pending_seek() {
    let mut p = player();
    p.begin_seek(10_000.0);
    p.begin_seek(20_000.0);
    let q = p.queue.clone();
    snapshot(&mut p, playing(&q, 1, 4, 0.0));
    assert_eq!(p.clock.position_ms, 0.0);
    assert_eq!(p.finish_seek(), None);
}

#[test]
fn a_phone_that_owns_playback_is_what_shows() {
    let mut p = player();
    p.set_remote(phone("b", 7000.0));
    assert!(p.phone_owns_playback());
    assert_eq!(&*p.snapshot.current.as_ref().unwrap().queue_id, "b");
    assert_eq!((p.snapshot.position_ms, p.snapshot.duration_ms, p.snapshot.volume), (7000.0, 200_000.0, 0.3));
    p.apply(CoordinatorEvent::Position { position_ms: 5500.0, at_ms: 1500.0, generation_id: 3 });
    assert_eq!(p.clock.position_ms, 7000.0);
    p.set_volume(0.9);
    assert_eq!((p.snapshot.volume, p.local_snapshot.volume), (0.9, 0.8));
    p.set_remote(RemoteStatus::default());
    assert_eq!(&*p.snapshot.current.as_ref().unwrap().queue_id, "a");
    assert_eq!(p.snapshot.position_ms, 5500.0);
}

#[test]
fn a_repeated_notice_replaces_the_live_one() {
    let mut p = Player::default();
    p.push_toast(RouteId::Local, "one".into(), true, None);
    p.push_toast(RouteId::AppleMusickit, "sign in".into(), false, Some("unauthenticated".into()));
    let last = p.push_toast(RouteId::AppleMusickit, "other words".into(), false, Some("unauthenticated".into()));
    assert_eq!(p.toasts.iter().map(|t| t.message.as_str()).collect::<Vec<_>>(), ["one", "other words"]);
    for text in ["a", "b", "c", "d"] {
        p.push_toast(RouteId::Local, text.into(), true, None);
    }
    assert_eq!(p.toasts.len(), 4);
    assert!(!p.dismiss_toast(last) && p.dismiss_toast(p.toasts[0].id));
}

#[test]
fn play_resumes_starts_or_asks_for_sign_in() {
    let mut p = player();
    assert_eq!(p.toggle_play(), PlayIntent::Pause);
    p.snapshot.status = PlaybackStatus::Paused;
    assert_eq!(p.toggle_play(), PlayIntent::Resume);
    p.snapshot.status = PlaybackStatus::Stopped;
    assert_eq!(p.toggle_play(), PlayIntent::Play(Some("a".into())));
    p.snapshot.current = None;
    assert_eq!(p.toggle_play(), PlayIntent::Play(None));
    assert_eq!(Player::default().toggle_play(), PlayIntent::Nothing);

    p.snapshot.current = Some(queue_item(&track("x", RouteId::AppleMusickit), None));
    assert_eq!(p.toggle_play(), PlayIntent::Play(p.snapshot.current.as_ref().map(|c| c.queue_id.clone())));
    p.apply(CoordinatorEvent::Capabilities { route: RouteId::AppleMusickit, capabilities: locked(RouteId::AppleMusickit) });
    assert_eq!(p.toggle_play(), PlayIntent::NeedsSignIn(RouteId::AppleMusickit));
}

#[test]
fn youtube_shows_pause_through_an_ad() {
    let mut p = player();
    p.snapshot.status = PlaybackStatus::Buffering;
    assert!(!p.shows_pause());
    p.snapshot.lease.as_mut().unwrap().route = RouteId::YoutubeMusic;
    assert!(p.shows_pause());
}

#[test]
fn capabilities_that_arrived_before_loading_win() {
    let mut p = Player::default();
    p.apply(CoordinatorEvent::Capabilities { route: RouteId::AppleMusickit, capabilities: locked(RouteId::AppleMusickit) });
    let stale = RouteCapabilities::unavailable(RouteId::AppleMusickit, "starting");
    p.load(PlaybackSnapshot::default(), Arc::default(), vec![stale, RouteCapabilities::unavailable(RouteId::SpotifyWeb, "x")]);
    assert_eq!(p.route_state(RouteId::AppleMusickit), Some(RouteState::Unauthenticated));
    assert_eq!(p.capabilities.len(), 2);
}
