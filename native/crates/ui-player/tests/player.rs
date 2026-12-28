//! Headless player tests against the deterministic mock backend.

use std::cell::Cell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cadence_mock::{MockBackend, MockOptions};
use cadence_protocol::{PlaybackStatus, QueueItem, QueueState, RemoteServerState, now_ms};
use cadence_ui::prefs::{NowPlayingStyle, PlayerStyle};
use cadence_ui::{Storage, Ui};
use rune::runtime::ElementInfo;
use rune::{AppSpec, Cx, El, Env, Key, KeyEvent, Mods, Runtime, col, el};

const FRAME: f64 = 1.0 / 60.0;
const SIZE: (f32, f32) = (1280.0, 800.0);

thread_local! {
    static BAR_BUILDS: Cell<u32> = const { Cell::new(0) };
}

fn with_overlays(ui: &Ui, cx: &mut Cx<Ui>, page: El) -> El {
    let overlays: Vec<El> = ui.hooks.overlays.iter().filter_map(|overlay| overlay(ui, cx)).collect();
    col().w_full().h_full().child(page).children(overlays)
}

fn bar_view(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    BAR_BUILDS.with(|count| count.set(count.get() + 1));
    // The shell pins the bar 10 pt inside the stage, so the bar fills that host.
    let host_w = (ui.stage_w(cx.window_width()) - 20.0).max(320.0);
    let page = col().w_full().h_full().child(
        el().key("player-bar-host").pin(Some(10.0), None, None, Some(10.0)).w(host_w).h(92.0).child(cadence_ui_player::player_bar(ui, cx)),
    );
    with_overlays(ui, cx, page)
}

fn queue_view(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let page = col().w_full().h_full().child(cadence_ui_player::queue_panel(ui, cx));
    with_overlays(ui, cx, page)
}

/// The player of the Now Playing style that is chosen, as wide as the window less a margin.
fn floating_view(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let width = cx.window_width() - 40.0;
    let player = match ui.prefs.now_playing_style {
        NowPlayingStyle::Gallery => cadence_ui_player::under(ui, width.min(460.0)),
        NowPlayingStyle::Verse => cadence_ui_player::pill(ui, width),
        NowPlayingStyle::Deck => cadence_ui_player::edge(ui, width),
        NowPlayingStyle::Shore => cadence_ui_player::card(ui, width.min(460.0)),
        NowPlayingStyle::Atrium => cadence_ui_player::sheet(ui, width.min(460.0)),
    };
    let page = col().w_full().h_full().child(el().key("place").absolute(20.0, 200.0).child(player));
    with_overlays(ui, cx, page)
}

fn runtime_with(view: fn(&Ui, &mut Cx<Ui>) -> El, options: MockOptions, cache: &tempfile::TempDir) -> Runtime<Ui> {
    let mut ui = Ui::new(MockBackend::new(options), Storage::in_memory());
    cadence_widgets::art::install(&mut ui, cache.path());
    cadence_ui_player::install(&mut ui);
    let spec = AppSpec {
        setup: Some(Ui::setup),
        poll: Some(Ui::poll),
        on_key: Some(Ui::on_key),
        ..AppSpec::without_init("Cadence player test", SIZE, view)
    };
    let mut rt = spec.with_state(ui).headless_runtime(SIZE, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(FRAME);
    rt
}

fn window(view: fn(&Ui, &mut Cx<Ui>) -> El, cache: &tempfile::TempDir) -> Runtime<Ui> {
    runtime_with(view, MockOptions::default(), cache)
}

fn until(rt: &mut Runtime<Ui>, what: &str, done: impl Fn(&Ui) -> bool) {
    let start = Instant::now();
    while !done(&rt.state) {
        assert!(start.elapsed() < Duration::from_secs(5), "never happened: {what}");
        std::thread::sleep(Duration::from_millis(5));
        rt.frame(FRAME);
    }
}

fn find(rt: &Runtime<Ui>, key: &str) -> ElementInfo {
    rt.elements().into_iter().find(|element| element.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("missing element {key}"))
}

fn centre(element: &ElementInfo) -> (f32, f32) {
    (element.rect[0] + element.rect[2] / 2.0, element.rect[1] + element.rect[3] / 2.0)
}

fn click(rt: &mut Runtime<Ui>, at: (f32, f32)) {
    rt.pointer_move(at.0, at.1);
    rt.pointer_down(at.0, at.1);
    rt.pointer_up(at.0, at.1);
    rt.frame(FRAME);
}

fn drag(rt: &mut Runtime<Ui>, from: (f32, f32), to: (f32, f32), release: bool) {
    rt.pointer_move(from.0, from.1);
    rt.pointer_down(from.0, from.1);
    rt.frame(FRAME);
    for step in 1..=6 {
        let f = step as f32 / 6.0;
        rt.pointer_move(from.0 + (to.0 - from.0) * f, from.1 + (to.1 - from.1) * f);
        rt.frame(FRAME);
    }
    if release {
        rt.pointer_up(to.0, to.1);
        rt.frame(FRAME);
    }
}

fn key(rt: &mut Runtime<Ui>, key: Key) {
    key_mods(rt, key, Mods::default());
}

fn key_mods(rt: &mut Runtime<Ui>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(FRAME);
}

fn a11y(rt: &Runtime<Ui>) -> String {
    rt.accessibility_json().to_string()
}

#[test]
fn transport_and_player_controls_have_their_react_names_in_order() {
    let cache = tempfile::tempdir().unwrap();
    let rt = window(bar_view, &cache);
    let tree = a11y(&rt);
    for label in [
        "Shuffle",
        "Previous track",
        "Play",
        "Next track",
        "Repeat: off",
        "Seek",
        "Open now playing",
        "Add to Favourite Songs",
        "Play on",
        "Volume",
        "Mute",
        "Lyrics",
        "Queue",
        "Full screen player",
    ] {
        assert!(tree.contains(label), "missing {label} in {tree}");
    }
    let play = tree.find("\"Play\"").unwrap();
    assert!(play < tree.find("Open now playing").unwrap(), "the transport leads play-named controls");
    assert!(!tree.contains("Now playing: Play"), "the queue landmark or close button must not steal the first Play name");
}

#[test]
fn seek_pointer_drag_previews_and_commits_only_on_release() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(bar_view, &cache);
    let start = rt.state.player.clock.now();
    let rect = find(&rt, "docked-seek").rect;
    let y = rect[1] + rect[3] / 2.0;
    let from = (rect[0] + rect[2] * 0.35, y);
    let to = (rect[0] + rect[2] * 0.85, y);
    drag(&mut rt, from, to, false);
    let during = rt.state.player.clock.now();
    assert!((during - start).abs() < 1.0, "seek committed during drag: {start} -> {during}");
    rt.pointer_up(to.0, to.1);
    rt.frame(FRAME);
    let duration = rt.state.player.snapshot.duration_ms;
    let after = rt.state.player.clock.now();
    let expected = duration * 0.85;
    assert!((after - expected).abs() < duration * 0.08, "release seeked to {after}, expected about {expected}");
}

#[test]
fn seek_keyboard_steps_match_react() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(bar_view, &cache);
    rt.update(|_ui, tx| tx.focus("docked-seek", false));
    let start = rt.state.player.clock.now();
    key(&mut rt, Key::Right);
    assert!((rt.state.player.clock.now() - (start + 5000.0)).abs() < 1.0);
    key(&mut rt, Key::PageDown);
    let duration = rt.state.player.snapshot.duration_ms;
    assert!((rt.state.player.clock.now() - (start + 5000.0 - duration / 10.0)).abs() < 1.0);
    key(&mut rt, Key::End);
    assert_eq!(rt.state.player.clock.now(), duration);
    key(&mut rt, Key::Home);
    assert_eq!(rt.state.player.clock.now(), 0.0);
}

#[test]
fn volume_drag_keyboard_and_mute_use_levels() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(bar_view, &cache);
    assert_eq!(rt.state.player.snapshot.volume, 0.8);
    rt.update(|_ui, tx| tx.focus("docked-volume", false));
    key(&mut rt, Key::Right);
    until(&mut rt, "volume step", |ui| (ui.player.snapshot.volume - 0.85).abs() < 0.03);
    key_mods(&mut rt, Key::Left, Mods { shift: true, ..Mods::default() });
    until(&mut rt, "shift volume step", |ui| (ui.player.snapshot.volume - 0.75).abs() < 0.03);
    key(&mut rt, Key::End);
    until(&mut rt, "full volume", |ui| ui.player.snapshot.volume > 0.97);
    key(&mut rt, Key::Home);
    until(&mut rt, "zero volume", |ui| ui.player.snapshot.volume < 0.03);

    let mute = find(&rt, "docked-mute");
    click(&mut rt, centre(&mute));
    until(&mut rt, "muted", |ui| ui.player.snapshot.muted);
    assert!(a11y(&rt).contains("Unmute"));
}

#[test]
fn a_five_thousand_row_queue_builds_only_visible_rows() {
    let cache = tempfile::tempdir().unwrap();
    let mut ui = Ui::new(MockBackend::new(MockOptions::default()), Storage::in_memory());
    let template = ui.player.queue.items.clone();
    let items: Vec<QueueItem> = (0..5000)
        .map(|index| {
            let base = &template[index % template.len()];
            QueueItem { queue_id: format!("bulk-{index}").into(), track: base.track.clone(), origin: base.origin.clone() }
        })
        .collect();
    ui.player.queue = Arc::new(QueueState {
        owner: cadence_protocol::QueueOwner::Coordinator,
        items,
        current_index: 0,
        shuffle: false,
        shuffle_order: None,
        repeat: cadence_protocol::RepeatMode::Off,
    });
    cadence_widgets::art::install(&mut ui, cache.path());
    cadence_ui_player::install(&mut ui);
    let spec = AppSpec {
        setup: Some(Ui::setup),
        poll: Some(Ui::poll),
        on_key: Some(Ui::on_key),
        ..AppSpec::without_init("Cadence queue test", SIZE, queue_view)
    };
    let mut rt = spec.with_state(ui).headless_runtime(SIZE, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(FRAME);
    let rows = rt.elements().into_iter().filter(|element| element.key.as_deref().is_some_and(|key| key.starts_with("q-row-bulk-"))).count();
    assert!(rows > 3, "no rows built");
    assert!(rows < 80, "built {rows} rows for a 5,000-row queue");
}

#[test]
fn device_picker_reports_a_server_failure_and_closes() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(bar_view, &cache);
    rt.update(|ui, _| {
        ui.player.remote.server = RemoteServerState::Error { message: "Phone sync failed".into() };
    });
    rt.frame(FRAME);
    let trigger = find(&rt, "docked-device-trigger");
    click(&mut rt, centre(&trigger));
    rt.frame(FRAME);
    let tree = a11y(&rt);
    assert!(tree.contains("Phone sync failed"), "failure missing from {tree}");
    assert!(tree.contains("This computer"), "computer row missing from {tree}");
    key(&mut rt, Key::Escape);
    rt.frame(FRAME);
    assert!(!a11y(&rt).contains("Phone sync failed"));
}

#[test]
fn one_second_of_playback_does_not_rebuild_the_view_and_paused_rest() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = runtime_with(bar_view, MockOptions { start_playing: true, ..MockOptions::default() }, &cache);
    until(&mut rt, "playing", |ui| ui.player.snapshot.status == PlaybackStatus::Playing);
    std::thread::sleep(Duration::from_millis(300));
    for _ in 0..10 {
        rt.frame(FRAME);
    }
    BAR_BUILDS.with(|count| count.set(0));
    for _ in 0..30 {
        rt.frame(1.0 / 30.0);
    }
    assert_eq!(BAR_BUILDS.with(Cell::get), 0, "playing rebuilt the player view");

    rt.update(|ui, tx| ui.toggle_play(tx, true));
    until(&mut rt, "paused", |ui| ui.player.snapshot.status == PlaybackStatus::Paused);
    rt.frame(0.7);
    rt.frame(FRAME);
    assert_eq!(rt.wake_deadline(), None);
    assert!(!rt.frame(FRAME), "a paused player asked for another frame");
}

#[test]
fn ten_seconds_of_playback_use_only_playhead_wakes_and_paused_draws_zero() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = runtime_with(bar_view, MockOptions { kind: cadence_mock::MockKind::Demo, ..MockOptions::default() }, &cache);
    let start_position = 47_000.0;
    rt.update(|ui, _| {
        ui.player.snapshot.status = PlaybackStatus::Playing;
        ui.player.snapshot.position_ms = start_position;
        ui.player.snapshot.position_at_ms = now_ms();
        ui.player.clock.position_ms = start_position;
        ui.player.clock.at_ms = now_ms();
        ui.player.clock.playing = true;
    });
    rt.frame(FRAME);
    rt.frame(FRAME);
    // Cover thumbnails decode off the UI thread. Let that startup work settle before counting
    // playback frames; it is not part of the playhead path.
    std::thread::sleep(Duration::from_millis(120));
    for _ in 0..4 {
        rt.frame(FRAME);
    }

    let view_commits = rt.present_view_commits();
    let start_clock = rt.clock();
    let mut drawn = 0;
    while rt.clock() - start_clock < 10.0 {
        let remaining = 10.0 - (rt.clock() - start_clock);
        let Some(wait) = rt.next_wake() else {
            panic!("playing seek line left no wake armed");
        };
        let step = wait.as_secs_f64().min(remaining);
        let elapsed = (rt.clock() + step - start_clock).min(10.0);
        rt.state.player.clock.position_ms = start_position + elapsed * 1000.0;
        rt.state.player.clock.at_ms = now_ms();
        rt.frame(step);
        drawn += 1;
    }
    // A wake for every half point the line travels, and one for every second on the clock.
    let travelled = f64::from(find(&rt, "docked-seek").rect[2]) * 10_000.0 / rt.state.player.snapshot.duration_ms;
    let most = (travelled * 2.0).ceil() as u32 + 11;
    assert!(drawn <= most, "10 seconds of playback drew {drawn} frames, and the line went {travelled} points");
    assert_eq!(rt.present_view_commits(), view_commits, "playback rebuilt the player view");

    rt.update(|ui, _| {
        ui.player.snapshot.status = PlaybackStatus::Paused;
        ui.player.snapshot.position_ms = ui.player.clock.now();
        ui.player.snapshot.position_at_ms = now_ms();
        ui.player.clock.position_ms = ui.player.snapshot.position_ms;
        ui.player.clock.at_ms = now_ms();
        ui.player.clock.playing = false;
    });
    rt.frame(FRAME);
    // The seek bar gives up the room's colour as it fades to grey.
    rt.frame(0.2);
    rt.frame(0.2);
    assert_eq!(rt.wake_deadline(), None);
    assert!(!rt.frame(FRAME), "a paused player asked for another frame");
}

#[test]
fn every_now_playing_player_has_all_controls_with_room_between_them() {
    let cache = tempfile::tempdir().unwrap();
    for style in NowPlayingStyle::ALL {
        let mut rt = window(floating_view, &cache);
        rt.update(|ui, _| ui.change_prefs(|prefs| prefs.now_playing_style = style));
        for width in [680.0, 760.0, 820.0, 1024.0, 1280.0, 1920.0] {
            rt.set_viewport((width, SIZE.1), 1.0);
            rt.frame(FRAME);
            rt.frame(0.3);
            let at = format!("{style:?} in a window {width} wide");
            let tree = a11y(&rt);
            for name in ["Play", "Next track", "Previous track", "Seek", "Exit full screen"] {
                assert!(tree.contains(&format!("\"{name}\"")), "{at} has no {name}: {tree}");
            }
            assert!(!tree.contains("Exit full screen player"));
            let bar = find(&rt, "floating-bar").rect;
            let controls: Vec<_> = rt
                .elements()
                .into_iter()
                .filter(|e| e.path.contains("floating-bar") && matches!(e.role, "button" | "slider") && e.rect[2] > 0.0)
                .map(|e| (e.key.unwrap_or_default(), e.rect))
                .collect();
            for (i, (name, a)) in controls.iter().enumerate() {
                // The outermost icons hang out by the space around their glyph.
                assert!(a[0] >= bar[0] - 8.0 && a[0] + a[2] <= bar[0] + bar[2] + 8.0, "{at}: {name} {a:?} leaves the player {bar:?}");
                for (other, b) in &controls[i + 1..] {
                    let across = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]);
                    let down = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]);
                    assert!(across <= 1.0 || down <= 6.0, "{at}: {name} {a:?} and {other} {b:?} overlap");
                }
            }
        }
    }
}

#[test]
fn library_button_adds_a_catalog_song_once() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = runtime_with(bar_view, MockOptions { kind: cadence_mock::MockKind::Demo, ..MockOptions::default() }, &cache);
    let queue_id = rt
        .state
        .player
        .queue
        .items
        .iter()
        .find(|item| item.track.title == "Blinding Lights")
        .map(|item| item.queue_id.clone())
        .expect("demo queue has Blinding Lights");
    rt.update(move |ui, _| ui.play_queue_id(queue_id));
    until(&mut rt, "the Apple song is current", |ui| {
        ui.player.snapshot.current.as_ref().is_some_and(|item| item.track.title == "Blinding Lights")
    });
    rt.update(|ui, _| {
        let item = ui.player.snapshot.current.as_mut().expect("the demo song is loaded");
        let mut track = (*item.track).clone();
        if let cadence_protocol::TrackSource::Provider { uri, .. } = &mut track.source {
            *uri = Some("am:song:blinding-lights".into());
        }
        item.track = Arc::new(track);
    });
    rt.frame(FRAME);
    assert!(a11y(&rt).contains("Add to Library"));
    let target = centre(&find(&rt, "docked-library"));
    click(&mut rt, target);
    let start = Instant::now();
    while !a11y(&rt).contains("In your library") {
        assert!(start.elapsed() < Duration::from_secs(5), "the song was never saved");
        std::thread::sleep(Duration::from_millis(5));
        rt.frame(FRAME);
    }
    let tree = a11y(&rt);
    assert!(tree.contains("In your library"));
    assert!(!tree.contains("Add to Library"));
}

#[test]
fn a_new_track_dissolves_into_the_bar() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(bar_view, &cache);
    let opened = |rt: &Runtime<Ui>| {
        rt.elements().into_iter().find(|e| !e.exiting && e.label.as_deref() == Some("Open now playing")).expect("the track in the bar")
    };
    let before = rt.state.player.track().expect("a track").id.clone();
    assert_eq!(opened(&rt).opacity, 1.0, "the first one is simply there");
    rt.update(|ui, _| ui.next());
    until(&mut rt, "the next track", |ui| ui.player.track().is_some_and(|track| track.id != before));
    let arriving = opened(&rt).opacity;
    assert!(arriving < 0.9, "it dissolves in, but began at {arriving}");
    for _ in 0..20 {
        rt.frame(FRAME);
    }
    assert_eq!(opened(&rt).opacity, 1.0);
}

#[test]
fn time_readout_updates_remaining_when_duration_arrives_and_ticks_during_playback() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(bar_view, &cache);
    // Start idle with zero duration (as on fresh launch), so last_whole_second latches Some(0).
    rt.update(|ui, _| {
        ui.player.snapshot.status = PlaybackStatus::Paused;
        ui.player.snapshot.duration_ms = 0.0;
        ui.player.snapshot.position_ms = 0.0;
        ui.player.clock.duration_ms = 0.0;
        ui.player.clock.position_ms = 0.0;
        ui.player.clock.playing = false;
    });
    rt.frame(FRAME);
    assert_eq!(find(&rt, "docked-elapsed").text.as_deref(), Some("0:00"));
    assert_eq!(find(&rt, "docked-remaining").text.as_deref(), Some("−0:00"));

    // Load a 14-second track at position 0 (paused first so remaining is exact -0:14 before clock starts):
    // remaining must update at once even when whole == 0.
    rt.update(|ui, _| {
        ui.player.snapshot.status = PlaybackStatus::Paused;
        ui.player.snapshot.duration_ms = 14_000.0;
        ui.player.snapshot.position_ms = 0.0;
        ui.player.snapshot.position_at_ms = now_ms();
        ui.player.clock.duration_ms = 14_000.0;
        ui.player.clock.position_ms = 0.0;
        ui.player.clock.at_ms = now_ms();
        ui.player.clock.playing = false;
    });
    rt.frame(FRAME);
    assert_eq!(find(&rt, "docked-remaining").text.as_deref(), Some("−0:14"));

    rt.update(|ui, _| {
        ui.player.snapshot.status = PlaybackStatus::Playing;
        ui.player.snapshot.position_at_ms = now_ms();
        ui.player.clock.at_ms = now_ms();
        ui.player.clock.playing = true;
    });
    rt.frame(FRAME);

    // Drive scheduled PLAYHEAD_WAKE steps for 2.2s and confirm both readout and seek fill advance.
    let seek_x0 = find(&rt, "docked-seek").rect[0];
    let fill_before = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("fill") && e.path.contains("playback-track-5"))
        .expect("playback fill")
        .rect;
    let deadline = Instant::now() + Duration::from_millis(2200);
    while Instant::now() < deadline {
        let Some(wait) = rt.next_wake() else {
            panic!("playing bar dropped PLAYHEAD_WAKE before 2.2s elapsed");
        };
        let sleep_dur = wait.min(Duration::from_millis(200));
        std::thread::sleep(sleep_dur);
        rt.frame(sleep_dur.as_secs_f64());
    }
    rt.frame(FRAME);
    assert_ne!(find(&rt, "docked-elapsed").text.as_deref(), Some("0:00"), "elapsed text stayed at 0:00");
    assert_ne!(find(&rt, "docked-remaining").text.as_deref(), Some("−0:14"), "remaining text did not advance");
    let fill_after = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("fill") && e.path.contains("playback-track-5"))
        .expect("playback fill")
        .rect;
    assert!(
        fill_after[0] > fill_before[0] + 10.0 && fill_after[0] + fill_after[2] > seek_x0 + 10.0,
        "playback seek fill did not advance: before={fill_before:?} after={fill_after:?} seek_x0={seek_x0}"
    );
}

#[test]
fn seek_pointer_click_does_not_show_focus_ring_while_keyboard_focus_does() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(bar_view, &cache);
    let seek = find(&rt, "docked-seek");
    let pos = centre(&seek);
    click(&mut rt, pos);
    rt.frame(FRAME);
    let seek_after = find(&rt, "docked-seek");
    assert!(!seek_after.focus_visible, "pointer click must not mark seek as keyboard focus_visible");
    if let Some(ring) = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("seek-focus-ring")) {
        assert_eq!(ring.opacity, 0.0, "hovering/clicking seek must not reveal focus ring: opacity={}", ring.opacity);
    }

    // Keyboard focus must enable focus_visible and paint a ring around seek.
    rt.pointer_move(0.0, 0.0);
    rt.frame(FRAME);
    let seek_r = find(&rt, "docked-seek").rect;
    let rings_before = rt
        .instances
        .iter()
        .filter(|i| {
            i.fill == [0.0; 4]
                && i.border[3] > 0.0
                && i.rect[0] <= seek_r[0] + 1.0
                && i.rect[0] + i.rect[2] >= seek_r[0] + seek_r[2] - 1.0
                && i.rect[1] <= seek_r[1] + 2.0
                && i.rect[1] + i.rect[3] >= seek_r[1] + seek_r[3] - 2.0
        })
        .count();
    rt.update(|_ui, tx| tx.focus("docked-seek", true));
    rt.frame(FRAME);
    assert!(find(&rt, "docked-seek").focus_visible);
    let rings_after = rt
        .instances
        .iter()
        .filter(|i| {
            i.fill == [0.0; 4]
                && i.border[3] > 0.0
                && i.rect[0] <= seek_r[0] + 1.0
                && i.rect[0] + i.rect[2] >= seek_r[0] + seek_r[2] - 1.0
                && i.rect[1] <= seek_r[1] + 2.0
                && i.rect[1] + i.rect[3] >= seek_r[1] + seek_r[3] - 2.0
        })
        .count();
    assert!(rings_after > rings_before, "keyboard focus must paint seek focus ring");
}

#[test]
fn shrinking_bar_past_volume_threshold_does_not_overlap_right_controls() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(bar_view, &cache);
    // Open the side panel with a normal pointer click on Queue: stage_w shrinks 1054 -> 794 (bar_w <= 860).
    let q_btn = centre(&find(&rt, "docked-queue"));
    click(&mut rt, q_btn);
    for step in 0..5 {
        rt.frame(FRAME);
        let lyrics = find(&rt, "docked-lyrics");
        for e in rt.elements() {
            if matches!(e.key.as_deref(), Some("docked-vol" | "docked-volume")) && e.opacity > 0.01 && e.rect[2] > 0.5 {
                assert!(
                    e.rect[0] + e.rect[2] <= lyrics.rect[0] + 0.5,
                    "step {step}: {} {:?} overlapped docked-lyrics {:?}",
                    e.key.as_deref().unwrap_or(""),
                    e.rect,
                    lyrics.rect
                );
            }
        }
    }
    // Opening queue via pointer keeps motion (rt.state.moves() == true), matching Electron PlayerBar.tsx.
    assert!(rt.state.moves(), "pointer click on docked-queue must preserve motion like Electron");
}

/// The controls of a player that can be pressed, by the last part of their keys.
fn controls_in(rt: &Runtime<Ui>, inside: &str) -> Vec<(String, [f32; 4])> {
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting && matches!(e.role, "button" | "slider") && e.path.contains(inside))
        .filter_map(|e| Some((e.key?.trim_start_matches("docked-").trim_start_matches("more-").to_owned(), e.rect)))
        .collect()
}

#[test]
fn every_style_reaches_every_control_at_every_width() {
    let cache = tempfile::tempdir().unwrap();
    let all = [
        "shuffle",
        "previous",
        "play",
        "next",
        "repeat",
        "seek",
        "favourite",
        "device-trigger",
        "mute",
        "volume",
        "lyrics",
        "queue",
        "fullscreen",
    ];
    for style in PlayerStyle::ALL {
        let mut rt = window(bar_view, &cache);
        rt.update(|ui, _| ui.prefs.player_style = style);
        for width in [720.0, 780.0, 840.0, 900.0, 960.0, 1040.0, 1120.0, 1280.0, 1440.0, 1600.0, 2000.0] {
            rt.set_viewport((width, 700.0), 1.0);
            for _ in 0..40 {
                rt.frame(FRAME);
            }
            let at = format!("{} at {width}", style.label());
            let [x, _, w, _] = find(&rt, "docked-playerbar").rect;
            let mut shown = controls_in(&rt, "docked-playerbar/");
            for (index, (name, rect)) in shown.iter().enumerate() {
                assert!(rect[0] >= x - 0.5 && rect[0] + rect[2] <= x + w + 0.5, "{at}: {name} leaves the bar: {rect:?} in {x}..{}", x + w);
                // The way to Now Playing is the cover and the words, with the seek line drawn over it.
                let over = |a: &str, b: &str| a.starts_with("open-") && b == "seek";
                for (other, beside) in shown[index + 1..].iter().filter(|(other, _)| !over(name, other)) {
                    let across = (rect[0] + rect[2]).min(beside[0] + beside[2]) - rect[0].max(beside[0]);
                    let down = (rect[1] + rect[3]).min(beside[1] + beside[3]) - rect[1].max(beside[1]);
                    assert!(across < 2.5 || down < 2.5, "{at}: {name} {rect:?} lies on {other} {beside:?}");
                }
            }
            assert!(shown.iter().any(|(name, _)| name.starts_with("open-")), "{at}: the song opens Now Playing");
            if shown.iter().any(|(name, _)| name == "more") {
                let more = centre(&find(&rt, "docked-more"));
                click(&mut rt, more);
                for _ in 0..30 {
                    rt.frame(FRAME);
                }
                shown.extend(controls_in(&rt, "docked-more-card/"));
                key(&mut rt, Key::Escape);
                for _ in 0..30 {
                    rt.frame(FRAME);
                }
                assert!(controls_in(&rt, "docked-more-card/").is_empty(), "{at}: Escape closes the card");
            }
            for name in all {
                assert!(shown.iter().any(|(shown, _)| shown == name), "{at}: no way to {name}. It has {shown:?}");
            }
        }
    }
}

#[test]
fn the_time_readout_and_seek_fill_keep_updating_after_window_resizes() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(bar_view, &cache);
    rt.update(|ui, _| {
        ui.player.snapshot.status = PlaybackStatus::Playing;
        ui.player.snapshot.duration_ms = 60_000.0;
        ui.player.snapshot.position_ms = 0.0;
        ui.player.snapshot.position_at_ms = now_ms();
        ui.player.clock.duration_ms = 60_000.0;
        ui.player.clock.position_ms = 0.0;
        ui.player.clock.at_ms = now_ms();
        ui.player.clock.playing = true;
    });
    rt.frame(FRAME);
    let advance = |rt: &mut Runtime<Ui>, ms: f64| {
        rt.update(|ui, _| {
            ui.player.clock.position_ms += ms;
            ui.player.clock.at_ms = now_ms();
            ui.player.snapshot.position_ms = ui.player.clock.position_ms;
            ui.player.snapshot.position_at_ms = ui.player.clock.at_ms;
        });
        rt.frame(FRAME);
    };
    advance(&mut rt, 1500.0);
    assert_eq!(find(&rt, "docked-elapsed").text.as_deref(), Some("0:01"));
    for size in [(820.0, 640.0), (1024.0, 720.0), (1280.0, 800.0)] {
        rt.set_viewport(size, 1.0);
        rt.frame(FRAME);
        rt.frame(FRAME);
    }
    advance(&mut rt, 1000.0);
    assert_eq!(find(&rt, "docked-elapsed").text.as_deref(), Some("0:02"), "elapsed readout kept updating after resize");
    let fill = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("fill") && e.path.contains("playback-track-5"))
        .expect("playback fill")
        .rect;
    assert!(fill[0] + fill[2] > 1.0, "seek fill advanced after resize: {fill:?}");
}

#[test]
fn the_player_bar_and_volume_tip_persist_across_window_resizes() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(bar_view, &cache);
    let path = |rt: &Runtime<Ui>| find(rt, "docked-playerbar").path.clone();
    let bar_path = |rt: &Runtime<Ui>| find(rt, "docked-bar").path.clone();
    let (before, before_bar) = (path(&rt), bar_path(&rt));
    for size in [(820.0, 640.0), (1024.0, 720.0), (1280.0, 800.0)] {
        rt.set_viewport(size, 1.0);
        rt.frame(FRAME);
        rt.frame(FRAME);
    }
    assert_eq!(path(&rt), before, "the player bar survives resizes instead of remounting");
    assert_eq!(bar_path(&rt), before_bar, "the docked bar element is not re-keyed by the window size");

    // The volume readout still appears while held and hides after release.
    let vol = find(&rt, "docked-volume");
    let (x, y) = centre(&vol);
    rt.pointer_move(x, y);
    rt.frame(FRAME);
    rt.pointer_down(x, y);
    for _ in 0..12 {
        rt.frame(FRAME);
    }
    let held = find(&rt, "tip").opacity;
    assert!(held > 0.9, "held: the readout is visible: {held}");
    rt.pointer_move(x + 8.0, y);
    rt.frame(FRAME);
    rt.pointer_up(x + 8.0, y);
    for _ in 0..24 {
        rt.frame(FRAME);
    }
    let released = find(&rt, "tip").opacity;
    assert!(released < 0.1, "released: the readout hides: {released}");
    assert_eq!(path(&rt), before, "no remount during the volume drag");
}

#[test]
fn queue_enter_plays_the_focused_row() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(queue_view, &cache);
    rt.frame(FRAME);
    let items = rt.state.player.queue.items.clone();
    let third = items[2].queue_id.clone();
    rt.update(|_, tx| tx.focus(format!("q-row-{third}"), true));
    rt.frame(FRAME);
    key(&mut rt, Key::Enter);
    until(&mut rt, "Enter played the focused queue row", |ui| ui.player.queue.current().is_some_and(|item| item.queue_id == third));
}

#[test]
fn queue_arrows_scroll_without_seeking() {
    let cache = tempfile::tempdir().unwrap();
    let mut ui = Ui::new(MockBackend::new(MockOptions::default()), Storage::in_memory());
    let template = ui.player.queue.items.clone();
    let items: Vec<QueueItem> = (0..100)
        .map(|index| {
            let base = &template[index % template.len()];
            QueueItem { queue_id: format!("bulk-{index}").into(), track: base.track.clone(), origin: base.origin.clone() }
        })
        .collect();
    ui.player.queue = Arc::new(QueueState {
        owner: cadence_protocol::QueueOwner::Coordinator,
        items,
        current_index: 0,
        shuffle: false,
        shuffle_order: None,
        repeat: cadence_protocol::RepeatMode::Off,
    });
    cadence_widgets::art::install(&mut ui, cache.path());
    cadence_ui_player::install(&mut ui);
    let spec = AppSpec {
        setup: Some(Ui::setup),
        poll: Some(Ui::poll),
        on_key: Some(Ui::on_key),
        ..AppSpec::without_init("Cadence queue test", SIZE, queue_view)
    };
    let mut rt = spec.with_state(ui).headless_runtime(SIZE, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(FRAME);
    let key2 = "q-row-bulk-2";
    rt.update(|_, tx| tx.focus(key2, true));
    rt.frame(FRAME);

    rt.update(|ui, _| ui.seek(50_000.0));
    let position = rt.state.player.clock.now();
    key(&mut rt, Key::Right);
    assert!((rt.state.player.clock.now() - position).abs() < 1.0, "Right inside the queue does not seek");

    let row_y = |rt: &Runtime<Ui>| find(rt, key2).rect[1];
    let focused = |rt: &Runtime<Ui>| rt.elements().into_iter().find(|e| e.focused).and_then(|e| e.key);
    let y0 = row_y(&rt);
    key(&mut rt, Key::Down);
    rt.frame(0.2);
    let y1 = row_y(&rt);
    assert!(y1 < y0 - 1.0, "Down scrolls the queue: {y0} -> {y1}");
    assert_eq!(focused(&rt).as_deref(), Some(key2), "and keeps focus on the row");
    key(&mut rt, Key::Up);
    rt.frame(0.2);
    assert!(row_y(&rt) > y1 + 1.0, "Up scrolls back");
}

#[test]
fn volume_states_match_the_react_spec_frame_by_frame() {
    let cache = tempfile::tempdir().unwrap();
    let mut rt = window(bar_view, &cache);
    rt.update(|ui, _| ui.prefs.player_style = PlayerStyle::Classic);
    rt.frame(FRAME);
    let vol = find(&rt, "docked-volume");
    let (cx, y) = centre(&vol);
    let left = vol.rect[0];
    let frames = |rt: &mut Runtime<Ui>, n: usize| {
        for _ in 0..n {
            rt.frame(FRAME);
        }
    };
    // At rest: 6 px bar, no readout.
    assert!((find(&rt, "vol-bar").rect[3] - 6.0).abs() < 0.05, "rest bar is 6 px: {:?}", find(&rt, "vol-bar").rect);
    assert!(find(&rt, "tip").opacity < 0.05, "rest readout is hidden");

    // Hover: 8 px bar, still no readout.
    rt.pointer_move(cx, y);
    frames(&mut rt, 12);
    assert!((find(&rt, "vol-bar").rect[3] - 8.0).abs() < 0.05, "hover bar is 8 px: {:?}", find(&rt, "vol-bar").rect);
    assert!(find(&rt, "tip").opacity < 0.05, "hover keeps the readout hidden");

    // Press at the centre: 12 px bar, readout shows 50 centred on the fill end.
    rt.pointer_down(cx, y);
    frames(&mut rt, 12);
    let bar = find(&rt, "vol-bar");
    assert!((bar.rect[3] - 12.0).abs() < 0.05, "held bar is 12 px: {:?}", bar.rect);
    let tip = find(&rt, "tip");
    assert!(tip.opacity > 0.95, "held readout is visible: {}", tip.opacity);
    assert_eq!(find(&rt, "tip-text").text.as_deref(), Some("50"));
    let fill = find(&rt, "vol-fill");
    let fill_end = fill.rect[0] + fill.rect[2];
    let tip_centre = tip.rect[0] + tip.rect[2] / 2.0;
    assert!((tip_centre - fill_end).abs() < 1.0, "readout centred on the fill end: {tip_centre} vs {fill_end}");
    assert!((fill_end - (left + 52.0)).abs() < 1.0, "fill at half the rail: {fill_end}");

    // A small 8 px drag: the value tracks the pointer 1:1.
    rt.pointer_move(cx + 8.0, y);
    frames(&mut rt, 2);
    assert_eq!(find(&rt, "tip-text").text.as_deref(), Some("58"));
    let fill_end = find(&rt, "vol-fill").rect[0] + find(&rt, "vol-fill").rect[2];
    assert!((fill_end - (left + 60.0)).abs() < 1.0, "fill follows the pointer: {fill_end}");

    // Past the far end: rubber-band stretch, rounded caps scale, full fill, readout rides it.
    rt.pointer_move(cx + 52.0 + 200.0, y);
    frames(&mut rt, 2);
    let stretched = find(&rt, "vol-bar");
    assert!(stretched.rect[2] > 104.0 + 5.0 && stretched.rect[2] < 114.1, "far stretch grows toward the 10 px cap: {:?}", stretched.rect);
    assert!(stretched.rect[3] < 12.0 && stretched.rect[3] > 9.0, "and compresses vertically: {:?}", stretched.rect);
    assert!((stretched.rect[0] - left).abs() < 0.1, "the far stretch is anchored at the left edge: {:?}", stretched.rect);
    let fill = find(&rt, "vol-fill");
    assert!(
        (fill.rect[0] - stretched.rect[0]).abs() < 0.2,
        "the stretched fill covers the far end: {:?} vs {:?}",
        fill.rect,
        stretched.rect
    );
    assert!(
        (fill.rect[0] + fill.rect[2] - (stretched.rect[0] + stretched.rect[2])).abs() < 0.2,
        "the fill ends at the stretched far end: {:?} vs {:?}",
        fill.rect,
        stretched.rect
    );
    assert_eq!(find(&rt, "tip-text").text.as_deref(), Some("100"));
    let tip = find(&rt, "tip");
    let tip_centre = tip.rect[0] + tip.rect[2] / 2.0;
    assert!(
        (tip_centre - (stretched.rect[0] + stretched.rect[2])).abs() < 1.0,
        "readout rides the stretched end: {tip_centre} vs {}",
        stretched.rect[0] + stretched.rect[2]
    );

    // Past the near end: anchored at the right edge, track only, readout shows 0.
    rt.pointer_move(cx - 52.0 - 200.0, y);
    frames(&mut rt, 2);
    let stretched = find(&rt, "vol-bar");
    assert!(
        stretched.rect[0] < left - 5.0 && stretched.rect[0] > left - 11.0,
        "near stretch grows leftward from the right edge: {:?}",
        stretched.rect
    );
    assert!(
        (stretched.rect[0] + stretched.rect[2] - (left + 104.0)).abs() < 0.2,
        "and stays anchored at the right edge: {:?}",
        stretched.rect
    );
    let fill = find(&rt, "vol-fill");
    assert!(
        (fill.rect[0] + fill.rect[2] - stretched.rect[0]).abs() < 0.2,
        "the quiet-end fill stays hidden past the near end: {:?} vs {:?}",
        fill.rect,
        stretched.rect
    );
    assert_eq!(find(&rt, "tip-text").text.as_deref(), Some("0"));
    let tip = find(&rt, "tip");
    let tip_centre = tip.rect[0] + tip.rect[2] / 2.0;
    assert!((tip_centre - stretched.rect[0]).abs() < 1.0, "readout rides the stretched near end: {tip_centre} vs {}", stretched.rect[0]);

    // Back inside and release: the bar settles home on the UI spring, the readout hides.
    rt.pointer_move(cx, y);
    frames(&mut rt, 2);
    rt.pointer_up(cx, y);
    frames(&mut rt, 40);
    let settled = find(&rt, "vol-bar");
    assert!(
        (settled.rect[0] - left).abs() < 0.6 && (settled.rect[2] - 104.0).abs() < 0.6 && (settled.rect[3] - 8.0).abs() < 0.6,
        "stretch settles home to the hover height: {:?}",
        settled.rect
    );
    assert!(find(&rt, "tip").opacity < 0.05, "release hides the readout: {}", find(&rt, "tip").opacity);
}
