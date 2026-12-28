//! `Ui` driven the way a window drives it, against the mock backend.

use std::cell::Cell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cadence_mock::{MockBackend, MockOptions};
use cadence_protocol::{Backend, RouteId};
use cadence_ui::{LibraryTab, Listener, Location, PanelTab, Storage, Ui};
use rune::{AppSpec, Env, Runtime, el};

const SIZE: (f32, f32) = (400.0, 300.0);
const FRAME: f64 = 1.0 / 60.0;

fn window_on(backend: Arc<dyn Backend>, storage: Storage) -> Runtime<Ui> {
    let spec = AppSpec {
        setup: Some(Ui::setup),
        poll: Some(Ui::poll),
        on_key: Some(Ui::on_key),
        ..AppSpec::new("Cadence", SIZE, || unreachable!("the state is given below"), |_, _| el())
    };
    let mut rt = spec.with_state(Ui::new(backend, storage)).headless_runtime(SIZE, Env::new(true, 1.0));
    rt.frame(0.0);
    rt
}

fn window(options: MockOptions) -> Runtime<Ui> {
    window_on(MockBackend::new(options), Storage::in_memory())
}

/// Frames until `done`, with real time passing for the mock's clock thread.
fn until(rt: &mut Runtime<Ui>, what: &str, done: impl Fn(&Ui) -> bool) {
    let start = Instant::now();
    while !done(&rt.state) {
        assert!(start.elapsed() < Duration::from_secs(5), "never happened: {what}");
        std::thread::sleep(Duration::from_millis(5));
        rt.frame(FRAME);
    }
}

#[test]
fn a_paused_window_sleeps() {
    let mut rt = window(MockOptions::default());
    rt.frame(FRAME);
    assert_eq!(rt.wake_deadline(), None);
    assert!(!rt.frame(FRAME), "nothing asks for another frame");
}

#[test]
fn next_changes_the_track_once() {
    thread_local!(static CHANGES: Cell<u32> = const { Cell::new(0) });
    let mut rt = window(MockOptions::default());
    rt.update(|ui, _| ui.hooks.track_changed.push(|_, _| CHANGES.set(CHANGES.get() + 1)));
    let first = rt.state.player.track().map(|t| t.id.clone());
    rt.update(|ui, _| ui.next());
    until(&mut rt, "another track", |ui| ui.player.track().map(|t| t.id.clone()) != first);
    for _ in 0..5 {
        rt.frame(FRAME);
    }
    assert_eq!(CHANGES.get(), 1);
}

#[test]
fn a_seek_shows_at_once_and_stays() {
    let mut rt = window(MockOptions::default());
    rt.update(|ui, _| ui.seek(10_000.0));
    assert_eq!(rt.state.player.clock.now(), 10_000.0);
    for _ in 0..5 {
        rt.frame(FRAME);
    }
    assert_eq!(rt.state.player.clock.now(), 10_000.0);
}

#[test]
fn a_notice_leaves_by_itself_and_the_window_sleeps_until_then() {
    let mut rt = window(MockOptions::default());
    rt.update(|ui, tx| ui.toast(tx, RouteId::Local, "Could not read that file", true));
    rt.frame(FRAME);
    assert_eq!(rt.state.player.toasts.len(), 1);
    let due = rt.wake_deadline().expect("a timer is armed");
    assert!((6.0..7.0).contains(&due), "due in {due}");
    rt.frame(6.0);
    assert_eq!(rt.state.player.toasts.len(), 1, "still up before its time");
    rt.frame(1.0);
    assert!(rt.state.player.toasts.is_empty());
    rt.frame(FRAME);
    assert_eq!(rt.wake_deadline(), None);
}

#[test]
fn dismissing_a_notice_stops_its_timer() {
    let mut rt = window(MockOptions::default());
    rt.update(|ui, tx| ui.toast(tx, RouteId::Local, "One", true));
    let id = rt.state.player.toasts[0].id;
    rt.update(|ui, _| ui.dismiss_toast(id));
    rt.frame(7.0);
    rt.update(|ui, tx| ui.toast(tx, RouteId::Local, "Two", true));
    rt.frame(1.0);
    assert_eq!(rt.state.player.toasts.len(), 1, "the second keeps its own time");
}

#[test]
fn a_chain_of_finished_answers_settles_in_one_frame() {
    let mut rt = window(MockOptions::default());
    rt.update(|ui, _| {
        ui.run(Box::pin(async { Ok(1) }), |ui, _, first| {
            let first = first.unwrap();
            ui.run(Box::pin(async move { Ok(first + 1) }), |ui, tx, second| {
                ui.toast(tx, RouteId::Local, format!("{}", second.unwrap()), false);
            });
        });
    });
    rt.frame(FRAME);
    assert_eq!(rt.state.player.toasts[0].message, "2");
}

#[test]
fn navigation_tells_the_hooks_and_drops_the_page_light() {
    thread_local!(static VISITS: Cell<u32> = const { Cell::new(0) });
    let mut rt = window(MockOptions::default());
    rt.update(|ui, _| ui.hooks.navigated.push(|_, _| VISITS.set(VISITS.get() + 1)));
    rt.update(|ui, tx| {
        ui.set_page_light(Some([rune::Color::WHITE; 3]));
        ui.navigate(Location::library(LibraryTab::Songs), tx);
    });
    assert_eq!(VISITS.get(), 1);
    assert!(!rt.state.page_tint.active);
    assert_eq!(rt.state.page_light(), rt.state.room.light(), "the next page starts in the room's light");
    rt.update(|ui, tx| ui.navigate(Location::library(LibraryTab::Songs), tx));
    assert_eq!(VISITS.get(), 1, "the same page is not a visit");
    rt.update(|ui, tx| ui.go_back(tx));
    assert_eq!((VISITS.get(), rt.state.nav.location() == &Location::Home), (2, true));
}

#[test]
fn the_panel_shows_one_tab_and_survives_now_playing() {
    let mut rt = window(MockOptions::default());
    rt.update(|ui, _| {
        ui.toggle_lyrics();
        assert_eq!(ui.panel(), Some(PanelTab::Lyrics));
        ui.set_now_playing_open(true);
        ui.toggle_queue();
        assert_eq!(ui.panel(), Some(PanelTab::Queue));
        ui.toggle_queue();
        ui.set_now_playing_open(false);
        assert_eq!(ui.panel(), Some(PanelTab::Lyrics), "what was open under Now Playing is still there");
        ui.toggle_queue();
        ui.toggle_queue();
        assert_eq!(ui.panel(), None, "closing the queue does not uncover lyrics");
    });
}

#[test]
fn favourites_and_preferences_are_there_next_time() {
    let dir = tempfile::tempdir().unwrap();
    let mut rt = window_on(MockBackend::new(MockOptions::default()), Storage::in_dir(dir.path()));
    let track = rt.state.player.track().unwrap().clone();
    rt.update(|ui, _| {
        ui.toggle_favorite(&track);
        ui.toggle_sidebar();
        ui.change_prefs(|p| p.lyrics_in_now_playing = false);
    });
    rt.state.storage().flush();
    let rt = window_on(MockBackend::new(MockOptions::default()), Storage::in_dir(dir.path()));
    assert!(rt.state.collection.is_favorite(&track.id));
    assert!(!rt.state.shell.sidebar_open);
    assert!(!rt.state.prefs.lyrics_in_now_playing);
}

#[test]
fn spectrum_frames_flow_only_while_asked_for() {
    let mut rt = window(MockOptions { start_playing: true, ..MockOptions::default() });
    std::thread::sleep(Duration::from_millis(250));
    assert!(rt.state.next_frame(Listener::Words, |_| true).is_none());
    rt.state.listen(Listener::Words, true);
    rt.state.listen(Listener::Field, true);
    let hears = |rt: &mut Runtime<Ui>, listener| {
        let start = Instant::now();
        while rt.state.next_frame(listener, |_| true).is_none() {
            assert!(start.elapsed() < Duration::from_secs(5), "{listener:?} hears nothing");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    hears(&mut rt, Listener::Words);
    hears(&mut rt, Listener::Field);
    // One of them leaving does not make the other deaf.
    rt.state.listen(Listener::Words, false);
    rt.state.skip_frames(Listener::Field);
    hears(&mut rt, Listener::Field);
}

#[test]
fn a_shortcut_lands_without_motion_and_the_next_press_has_it_again() {
    let mut rt = window(MockOptions::default());
    rt.update(|ui, tx| ui.without_motion(tx, |ui, _| ui.toggle_queue()));
    rt.frame(FRAME);
    assert!(!rt.state.moves());
    rt.frame(0.1);
    assert!(rt.state.moves());
    assert_eq!(rt.state.panel(), Some(PanelTab::Queue));
}

#[test]
fn the_stage_gives_way_to_the_panels() {
    let mut rt = window(MockOptions::default());
    assert_eq!(rt.state.stage_w(1280.0), 1280.0 - 218.0 - 8.0);
    rt.update(|ui, _| {
        ui.toggle_sidebar();
        ui.toggle_queue();
    });
    assert_eq!(rt.state.stage_w(1280.0), 1280.0 - 8.0 - 268.0);
}
