//! The lyrics driven the way a window drives them, against the mock backend.

use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cadence_mock::{MockBackend, MockKind, MockOptions};
use cadence_protocol::{ArtistRef, Availability, PlaybackStatus, ProviderId, RouteId, TrackRef, TrackSource};
use cadence_ui::prefs::NowPlayingStyle;
use cadence_ui::{PanelTab, Storage, Ui};
use rune::runtime::ElementInfo;
use rune::{AppSpec, Cx, El, Env, Key, KeyEvent, Mods, Runtime, el};

use crate::stage::{Skin, Stage};
use crate::{Lyrics, load};

const FRAME: f64 = 1.0 / 60.0;
const SIZE: (f32, f32) = (1280.0, 800.0);
const PANEL: (f32, f32) = (324.0, 680.0);

/// Word by word, with a gap after the third line.
const WORDS: &str = "\
[00:02.00]<00:02.00>Golden <00:02.60>light <00:03.00>across <00:03.60>the <00:03.80>floor <00:05.00>
[00:05.00]<00:05.00>I <00:05.20>wrote <00:05.60>your <00:05.90>name <00:06.40>in <00:06.60>sand <00:08.00>
[00:08.00]<00:08.00>And <00:08.20>the <00:08.40>tide <00:08.90>took <00:09.30>it <00:09.50>home <00:11.00>
[00:60.00]<00:60.00>Stay <00:60.60>a <00:60.80>little <00:61.20>longer <00:62.50>
[01:10.00]<01:10.00>Every <01:10.40>window <01:11.00>open <01:12.00>
[01:20.00]<01:20.00>Every <01:20.40>song <01:21.00>a <01:21.20>door <01:22.00>
[01:30.00]<01:30.00>Quiet <01:30.40>now <01:31.00>";

fn track(id: &str, route: RouteId, lyrics: Option<&str>) -> Arc<TrackRef> {
    let source = if route == RouteId::Local {
        TrackSource::File { path: format!("/music/{id}.flac"), format: Some("flac".into()) }
    } else {
        TrackSource::Provider { provider_item_id: id.into(), uri: None, catalog_id: None }
    };
    Arc::new(TrackRef {
        id: id.into(),
        route,
        provider: if route == RouteId::Local { ProviderId::Local } else { ProviderId::Apple },
        title: format!("Song {id}"),
        artists: vec![ArtistRef { name: "Someone".into(), provider_id: None }],
        album: Some("Waves".into()),
        duration_ms: 200_000.0,
        track_number: None,
        disc_number: None,
        year: None,
        genre: None,
        artwork: None,
        source,
        replay_gain_db: None,
        lyrics: lyrics.map(Into::into),
        lyrics_offset_ms: None,
        availability: Availability::Available,
        availability_detail: None,
    })
}

fn view(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let root = el().size(SIZE.0, SIZE.1);
    if ui.now_playing_open() {
        let overlays: Vec<El> = ui.hooks.overlays.iter().filter_map(|overlay| overlay(ui, cx)).collect();
        root.child(crate::now_playing(ui, cx)).children(overlays)
    } else if ui.panel() == Some(PanelTab::Lyrics) {
        root.child(el().key("panel").absolute(900.0, 60.0).size(PANEL.0, PANEL.1).child(crate::lyrics_panel(ui, cx)))
    } else {
        root
    }
}

fn window_with(reduced: bool) -> Runtime<Ui> {
    let mut ui = Ui::new(MockBackend::new(MockOptions { kind: MockKind::Demo, ..MockOptions::default() }), Storage::in_memory());
    cadence_widgets::art::install(&mut ui, std::env::temp_dir().join("cadence-lyrics-test-artwork"));
    cadence_ambient::install(&mut ui);
    crate::install(&mut ui);
    cadence_ui_player::install(&mut ui);
    let spec = AppSpec {
        fonts: cadence_ui::tokens::FONTS,
        families: cadence_ui::tokens::FAMILIES,
        setup: Some(Ui::setup),
        poll: Some(Ui::poll),
        on_key: Some(Ui::on_key),
        ..AppSpec::without_init("Cadence lyrics test", SIZE, view)
    };
    let mut rt = spec.with_state(ui).headless_runtime(SIZE, Env::new(true, 1.0));
    rt.set_system_reduced_motion(reduced);
    rt.frame(0.0);
    rt
}

fn window() -> Runtime<Ui> {
    window_with(false)
}

/// Frames until `done`, with real time passing for the mock's threads and the playhead.
fn until(rt: &mut Runtime<Ui>, what: &str, done: impl Fn(&Runtime<Ui>) -> bool) {
    let start = Instant::now();
    while !done(rt) {
        assert!(start.elapsed() < Duration::from_secs(6), "never happened: {what}");
        std::thread::sleep(Duration::from_millis(4));
        rt.frame(FRAME);
    }
}

fn for_seconds(rt: &mut Runtime<Ui>, seconds: f64) {
    for _ in 0..(seconds / FRAME).ceil() as usize {
        std::thread::sleep(Duration::from_secs_f64(FRAME));
        rt.frame(FRAME);
    }
}

fn lyrics(rt: &Runtime<Ui>) -> &Lyrics {
    rt.state.feature::<Lyrics>()
}

fn on_stage<T>(rt: &Runtime<Ui>, skin: Skin, read: impl FnOnce(&Stage) -> T) -> Option<T> {
    lyrics(rt).place(skin).stage.borrow().as_ref().map(read)
}

fn active(rt: &Runtime<Ui>, skin: Skin) -> Option<isize> {
    on_stage(rt, skin, |stage| stage.active)
}

fn play(rt: &mut Runtime<Ui>, tracks: &[Arc<TrackRef>]) {
    let id = tracks[0].id.clone();
    rt.update(|ui, _| ui.play_tracks(tracks, 0, None));
    until(rt, "playing", |rt| {
        rt.state.player.snapshot.status == PlaybackStatus::Playing && rt.state.player.track().is_some_and(|t| t.id == id)
    });
}

fn pause(rt: &mut Runtime<Ui>) {
    rt.update(|ui, tx| ui.toggle_play(tx, true));
    until(rt, "paused", |rt| rt.state.player.snapshot.status == PlaybackStatus::Paused);
}

/// The word-timed song playing in the panel.
fn singing() -> Runtime<Ui> {
    let mut rt = window();
    play(&mut rt, &[track("words", RouteId::AppleMusickit, Some(WORDS))]);
    rt.update(|ui, _| ui.set_panel(Some(PanelTab::Lyrics)));
    // The test's custom viewport differs from the production side rail.
    until(&mut rt, "laid out", |rt| on_stage(rt, Skin::Panel, |s| s.key.width == PANEL.0 - 46.0 && s.active >= -1) == Some(true));
    rt
}

fn element(rt: &Runtime<Ui>, key: &str) -> Option<ElementInfo> {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

fn text_shown(rt: &Runtime<Ui>, words: &str) -> bool {
    rt.elements().iter().any(|e| e.text.as_deref() == Some(words) && e.opacity > 0.0)
}

fn click(rt: &mut Runtime<Ui>, label: &str) {
    let [x, y, w, h] = rt.find_by_role("button", label).unwrap_or_else(|_| panic!("no button {label}")).rect;
    rt.pointer_move(x + w / 2.0, y + h / 2.0);
    rt.pointer_down(x + w / 2.0, y + h / 2.0);
    rt.pointer_up(x + w / 2.0, y + h / 2.0);
    rt.frame(FRAME);
}

/// Nothing the view shows was changed by a handler that said it only moved live values.
fn assert_honest(rt: &Runtime<Ui>) {
    assert_eq!(rt.live_only_warnings(), &[] as &[String]);
}

/// Where a line's middle is, as a share of the panel's height.
fn height_of_line(rt: &Runtime<Ui>, label: &str) -> f32 {
    let [_, y, _, h] = rt.find_by_role("button", label).unwrap_or_else(|_| panic!("no line {label}")).rect;
    (y + h / 2.0 - 60.0) / PANEL.1
}

#[test]
fn the_sung_line_follows_playing_seeking_and_pausing() {
    let mut rt = singing();
    assert_eq!(active(&rt, Skin::Panel), Some(-1), "nothing is sung before the first line");
    rt.update(|ui, _| ui.seek(4_700.0));
    until(&mut rt, "the first line", |rt| active(rt, Skin::Panel) == Some(0));
    until(&mut rt, "the next line, by playing on", |rt| active(rt, Skin::Panel) == Some(1));
    pause(&mut rt);
    for_seconds(&mut rt, 1.2);
    assert_eq!(active(&rt, Skin::Panel), Some(1));
    rt.update(|ui, _| ui.seek(81_000.0));
    until(&mut rt, "a line sought while paused", |rt| active(rt, Skin::Panel) == Some(5));
    rt.update(|ui, _| ui.seek(3_000.0));
    until(&mut rt, "a line sought backwards", |rt| active(rt, Skin::Panel) == Some(0));
}

#[test]
fn the_light_moves_through_the_words() {
    let mut rt = singing();
    pause(&mut rt);
    let lit = |rt: &mut Runtime<Ui>, at: f64| -> Vec<f32> {
        rt.update(|ui, _| ui.seek(at));
        for _ in 0..3 {
            rt.frame(FRAME);
        }
        on_stage(rt, Skin::Panel, |stage| stage.sung_line(0).expect("the first line is sung").glyphs.iter().map(|g| g.lit).collect())
            .unwrap()
    };
    let early = lit(&mut rt, 2_300.0);
    let late = lit(&mut rt, 4_000.0);
    assert!(early[0] > 0.9 && *early.last().unwrap() == 0.0, "{early:?}");
    assert!(early.iter().zip(&late).all(|(a, b)| b >= a), "the light only moves forwards");
    assert!(early.iter().sum::<f32>() + 4.0 < late.iter().sum::<f32>());
}

#[test]
fn a_paused_song_leaves_the_window_at_rest() {
    let mut rt = singing();
    rt.update(|ui, _| ui.seek(6_000.0));
    until(&mut rt, "a sung line", |rt| active(rt, Skin::Panel) == Some(1));
    pause(&mut rt);
    for_seconds(&mut rt, 1.5);
    assert_eq!(rt.wake_deadline(), None);
    assert!(!rt.frame(FRAME), "nothing asks for another frame");
}

#[test]
fn a_hidden_panel_costs_nothing() {
    let mut rt = singing();
    rt.update(|ui, _| ui.set_panel(None));
    for_seconds(&mut rt, 0.1);
    let before = active(&rt, Skin::Panel);
    rt.update(|ui, _| ui.seek(81_000.0));
    for_seconds(&mut rt, 0.3);
    assert_eq!(active(&rt, Skin::Panel), before, "hidden lyrics stand still");
    rt.update(|ui, _| ui.set_panel(Some(PanelTab::Lyrics)));
    until(&mut rt, "the right line as it opens", |rt| active(rt, Skin::Panel) == Some(5));
}

#[test]
fn text_is_laid_out_once_and_only_sung_lines_are_drawn_by_letter() {
    let mut rt = singing();
    let shapes =
        |rt: &Runtime<Ui>| on_stage(rt, Skin::Panel, |s| s.layouts.iter().map(|l| Rc::as_ptr(&l.rows[0].text)).collect::<Vec<_>>());
    let before = shapes(&rt);
    rt.update(|ui, _| ui.seek(4_000.0));
    for _ in 0..90 {
        std::thread::sleep(Duration::from_secs_f64(FRAME));
        rt.frame(FRAME);
        let sung = on_stage(&rt, Skin::Panel, |stage| stage.sung.iter().map(|s| s.line).collect::<Vec<_>>()).unwrap();
        assert!(sung.len() <= 2, "only the sung line and the one ringing out behind it: {sung:?}");
    }
    assert_eq!(active(&rt, Skin::Panel), Some(1));
    assert_eq!(shapes(&rt), before, "playing on lays nothing out again");
}

#[test]
fn the_sung_line_stays_at_the_reading_position() {
    let mut rt = singing();
    rt.update(|ui, _| ui.seek(61_000.0));
    until(&mut rt, "the line", |rt| active(rt, Skin::Panel) == Some(3));
    for_seconds(&mut rt, 0.1);
    let at = height_of_line(&rt, "Stay a little longer");
    assert!((0.3..0.42).contains(&at), "a little above the middle, not at {at}");
}

#[test]
fn clicking_a_line_seeks_to_it() {
    let mut rt = singing();
    rt.update(|ui, _| ui.seek(3_000.0));
    until(&mut rt, "the first line", |rt| active(rt, Skin::Panel) == Some(0));
    for_seconds(&mut rt, 0.1);
    click(&mut rt, "And the tide took it home");
    until(&mut rt, "its line", |rt| active(rt, Skin::Panel) == Some(2));
    let now = rt.state.player.clock.now();
    assert!((8_000.0..8_900.0).contains(&now), "{now}");
    let remaining = lyrics(&rt).place(Skin::Panel).glide_offset();
    assert!(remaining > 1.0, "the seek acknowledgement must not cut the click glide");
    rt.frame(0.15);
    assert!((0.0..remaining).contains(&lyrics(&rt).place(Skin::Panel).glide_offset()));
}

#[test]
fn scrolling_by_hand_pauses_following_until_asked_or_a_while_later() {
    let mut rt = singing();
    pause(&mut rt);
    rt.update(|ui, _| ui.seek(61_000.0));
    until(&mut rt, "the line", |rt| active(rt, Skin::Panel) == Some(3));
    assert!(element(&rt, "lyrics-follow").is_none());
    rt.pointer_move(1_000.0, 300.0);
    rt.wheel_xy(1_000.0, 300.0, 0.0, -200.0);
    rt.frame(FRAME);
    rt.frame(FRAME);
    let follow = element(&rt, "lyrics-follow").expect("a way back appears");
    assert!(follow.opacity < 1.0, "Follow should fade in");
    for_seconds(&mut rt, 0.4);
    let away = rt.scroll_offset_f64("lyrics-scroll-panel").unwrap().1;
    // A new line leaves the reader where they are.
    rt.update(|ui, _| ui.seek(71_000.0));
    until(&mut rt, "another line", |rt| active(rt, Skin::Panel) == Some(4));
    for_seconds(&mut rt, 0.2);
    assert!((rt.scroll_offset_f64("lyrics-scroll-panel").unwrap().1 - away).abs() < 1.0);
    click(&mut rt, "Follow lyrics");
    for_seconds(&mut rt, 1.2);
    assert!(element(&rt, "lyrics-follow").is_none());
    assert!((0.3..0.42).contains(&height_of_line(&rt, "Every window open")));

    // Left alone it follows again by itself at the next line.
    rt.wheel_xy(1_000.0, 300.0, 0.0, -200.0);
    rt.frame(FRAME);
    rt.frame(FRAME);
    assert!(element(&rt, "lyrics-follow").is_some());
    rt.frame(5.0);
    rt.update(|ui, _| ui.seek(81_000.0));
    until(&mut rt, "the last line but one", |rt| active(rt, Skin::Panel) == Some(5));
    for_seconds(&mut rt, 0.1);
    assert!(element(&rt, "lyrics-follow").is_none());
    assert_honest(&rt);
}

#[test]
fn another_track_brings_its_own_lyrics_and_nothing_of_the_last() {
    let mut rt = singing();
    // Neither carries lyrics, so both are looked up; the first answer comes after its track left.
    let (first, second) = (track("first", RouteId::AppleMusickit, None), track("second", RouteId::Local, Some("[00:01.00]Only mine")));
    rt.update(|ui, _| ui.play_tracks(&[first], 0, None));
    rt.frame(FRAME);
    rt.update(|ui, _| ui.play_tracks(&[second], 0, None));
    until(&mut rt, "the second track's", |rt| lyrics(rt).track.track_id.as_deref() == Some("second") && lyrics(rt).track.lines.len() == 1);
    for_seconds(&mut rt, 0.3);
    assert_eq!(&*lyrics(&rt).track.lines[0].text, "Only mine");
    assert!(rt.find_by_role("button", "Only mine").is_ok());
    assert!(rt.find_by_role("button", "Golden light across the floor").is_err());
}

#[test]
fn looked_up_lyrics_arrive_word_by_word_with_their_source() {
    let mut rt = window();
    play(&mut rt, &[track("found", RouteId::AppleMusickit, None)]);
    rt.update(|ui, _| ui.set_panel(Some(PanelTab::Lyrics)));
    until(&mut rt, "an answer", |rt| lyrics(rt).track.lines.len() == 2);
    assert!(lyrics(&rt).track.word_timed);
    until(&mut rt, "the lines", |rt| rt.find_by_role("button", "Signal on the wire").is_ok());
    assert!(text_shown(&rt, "Lyrics from Apple Music"));
    assert!(element(&rt, "lyrics-tools").is_none(), "only local files take a lyrics file");
}

#[test]
fn every_state_without_lyrics_says_so() {
    let mut rt = window();
    play(&mut rt, &[track("none", RouteId::Local, None)]);
    rt.update(|ui, _| ui.set_panel(Some(PanelTab::Lyrics)));
    until(&mut rt, "an answer", |rt| !lyrics(rt).track.loading && lyrics(rt).track.track_id.is_some());
    rt.frame(FRAME);
    assert!(text_shown(&rt, "No lyrics available for this track."));
    assert!(rt.find_by_role("button", "Add lyrics file").is_ok());
    assert!(rt.find_by_role("button", "Show lyrics later").is_err(), "nothing to shift");

    rt.update(|ui, _| ui.feature_mut::<Lyrics>().track.instrumental = true);
    rt.frame(FRAME);
    assert!(text_shown(&rt, "This track is instrumental."));

    rt.update(|ui, tx| {
        let track = &mut ui.feature_mut::<Lyrics>().track;
        (track.instrumental, track.loading) = (false, true);
        tx.animated();
    });
    for_seconds(&mut rt, 0.2);
    assert!(element(&rt, "lyrics-loading").is_some_and(|e| e.opacity < 0.05), "a quick answer never flashes the label");
    for_seconds(&mut rt, 0.6);
    assert!(element(&rt, "lyrics-loading").is_some_and(|e| e.opacity > 0.95));
}

#[test]
fn plain_lyrics_are_one_text_to_read() {
    let mut rt = window();
    play(&mut rt, &[track("plain", RouteId::AppleMusickit, Some("First verse\nSecond verse"))]);
    rt.update(|ui, _| ui.set_panel(Some(PanelTab::Lyrics)));
    until(&mut rt, "the text", |rt| text_shown(rt, "First verse\nSecond verse"));
    assert!(element(&rt, "lyrics-synced").is_none());
    pause(&mut rt);
    for_seconds(&mut rt, 0.2);
    assert_eq!(rt.wake_deadline(), None);
}

#[test]
fn nudges_shift_every_line_at_once_and_reach_the_library() {
    let mut rt = window();
    rt.update(|ui, _| ui.set_panel(Some(PanelTab::Lyrics)));
    until(&mut rt, "the demo song's lyrics", |rt| active(rt, Skin::Panel).is_some_and(|line| line > 0));
    let id = lyrics(&rt).track.track_id.clone().unwrap();
    click(&mut rt, "Show lyrics later");
    click(&mut rt, "Show lyrics later");
    assert!(text_shown(&rt, "+0.50s"));
    assert_eq!(lyrics(&rt).track.offset_ms, 500.0);
    let saved = |rt: &Runtime<Ui>| {
        let track = rt.state.backend().library_track(id.clone());
        futures_lite(track).ok().flatten().and_then(|t| t.lyrics_offset_ms)
    };
    until(&mut rt, "saved", |rt| saved(rt) == Some(500.0));
    click(&mut rt, "Reset lyrics timing");
    assert!(text_shown(&rt, "Sync"));

    let before = active(&rt, Skin::Panel).unwrap();
    rt.update(|ui, tx| load::set_offset(ui, tx, 60_000.0));
    assert_eq!(lyrics(&rt).track.offset_ms, load::MAX_OFFSET_MS);
    for_seconds(&mut rt, 0.1);
    assert!(active(&rt, Skin::Panel).unwrap() < before, "half a minute later, an earlier line is sung");
}

/// Wait for a backend task, as the app's executor does.
fn futures_lite<T>(task: cadence_protocol::Task<T>) -> cadence_protocol::Result<T> {
    use std::task::{Context, Poll, Wake, Waker};
    struct Unpark(std::thread::Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut task = std::pin::pin!(task);
    loop {
        match task.as_mut().poll(&mut Context::from_waker(&waker)) {
            Poll::Ready(result) => return result,
            Poll::Pending => std::thread::park_timeout(Duration::from_millis(50)),
        }
    }
}

#[test]
fn reduced_motion_keeps_the_light_and_drops_the_travel() {
    let mut rt = window_with(true);
    play(&mut rt, &[track("words", RouteId::AppleMusickit, Some(WORDS))]);
    rt.update(|ui, _| ui.set_now_playing_open(true));
    rt.update(|ui, _| ui.seek(3_900.0));
    until(&mut rt, "the first line", |rt| active(rt, Skin::NowPlaying) == Some(0));
    for_seconds(&mut rt, 0.2);
    on_stage(&rt, Skin::NowPlaying, |stage| {
        let sung = stage.sung_line(0).expect("still lit word by word");
        assert!(sung.glyphs[0].lit > 0.9);
        assert!(sung.glyphs.iter().all(|g| g.offset.get() == [0.0, 0.0] && g.scale.get() == 1.0 && g.glow.get() == 0.0));
        assert!(stage.lives.iter().all(|line| line.scale.get() == 1.0 && line.blur.get() == 0.0));
    });
}

#[test]
fn now_playing_leaves_by_escape_queue_first_and_by_its_button() {
    let mut rt = singing();
    rt.update(|ui, _| ui.set_now_playing_open(true));
    rt.frame(FRAME);
    assert!(rt.find_by_role("dialog", "Now playing: Song words").is_ok());
    rt.update(|ui, _| ui.toggle_queue());
    rt.frame(FRAME);
    assert!(element(&rt, "npf-queue").is_some());
    let escape = || KeyEvent { key: Key::Escape, mods: Mods::default() };
    rt.key(escape());
    rt.frame(FRAME);
    assert!(rt.state.now_playing_open() && rt.state.panel() != Some(PanelTab::Queue), "the queue goes first");
    rt.key(escape());
    rt.frame(FRAME);
    assert!(!rt.state.now_playing_open());

    rt.update(|ui, _| ui.set_now_playing_open(true));
    rt.frame(FRAME);
    click(&mut rt, "Back");
    assert!(!rt.state.now_playing_open());
}

fn on_screen(rt: &Runtime<Ui>, prefix: &str) -> Vec<ElementInfo> {
    rt.elements().into_iter().filter(|e| e.opacity > 0.5 && e.key.as_deref().is_some_and(|key| key.starts_with(prefix))).collect()
}

/// Whether what is shown fits the window, and which columns are open.
fn columns(rt: &Runtime<Ui>) -> (bool, bool) {
    let window = |r: [f32; 4]| r[0] >= -0.5 && r[1] >= -0.5 && r[0] + r[2] <= SIZE.0 + 0.5 && r[1] + r[3] <= SIZE.1 + 0.5;
    let [lyrics, queue] = ["npf-lyrics", "npf-queue"].map(|key| {
        let column = element(rt, key);
        if let Some(column) = &column {
            assert!(window(column.rect), "{key} leaves the window: {:?}", column.rect);
        }
        column.is_some()
    });
    (lyrics, queue)
}

#[test]
fn every_style_holds_the_cover_the_player_and_what_is_open() {
    for style in NowPlayingStyle::ALL {
        let mut rt = window();
        rt.update(|ui, _| ui.change_prefs(|prefs| prefs.now_playing_style = style));
        rt.update(|ui, _| ui.set_now_playing_open(true));
        until(&mut rt, "lyrics", |rt| active(rt, Skin::NowPlaying).is_some_and(|line| line > 0));
        for_seconds(&mut rt, 0.6);
        assert_eq!(columns(&rt), (true, false), "{style:?} with lyrics");
        let cover = |rt: &Runtime<Ui>| {
            let covers = on_screen(rt, "cover-");
            covers.into_iter().find(|e| e.role == "img").expect("the song's cover")
        };
        assert!(cover(&rt).rect[2] >= 40.0, "{style:?}: {:?}", cover(&rt).rect);
        assert!(element(&rt, &format!("npf-player-{}", style.slug())).is_some(), "{style:?} has its own player");

        rt.update(|ui, _| ui.toggle_queue());
        for_seconds(&mut rt, 0.6);
        assert_eq!(columns(&rt), (false, true), "{style:?} with the queue");
        rt.update(|ui, _| ui.toggle_queue());
        rt.update(|ui, _| ui.toggle_now_playing_lyrics());
        for_seconds(&mut rt, 0.6);
        assert_eq!(columns(&rt), (false, false), "{style:?} alone");
        assert!(cover(&rt).rect[2] >= 40.0);
    }
}

#[test]
fn the_style_is_chosen_from_its_menu_or_with_a_key_and_the_song_goes_on() {
    let mut rt = singing();
    rt.update(|ui, _| ui.set_now_playing_open(true));
    for_seconds(&mut rt, 0.6);
    click(&mut rt, "Now Playing style");
    for_seconds(&mut rt, 0.4);
    rt.click("npf-style-deck");
    for_seconds(&mut rt, 0.6);
    assert_eq!(rt.state.prefs.now_playing_style, NowPlayingStyle::Deck);
    assert!(element(&rt, "npf-player-deck").is_some() && element(&rt, "npf-player-gallery").is_none());
    assert!(element(&rt, "npf-style-menu").is_some(), "the menu stays, to compare the styles");
    until(&mut rt, "the lyrics in the new style", |rt| active(rt, Skin::NowPlaying).is_some());

    let press = |rt: &mut Runtime<Ui>, key: Key, shift: bool| {
        rt.key(KeyEvent { key, mods: Mods { shift, ..Mods::default() } });
        rt.frame(FRAME);
    };
    press(&mut rt, Key::Escape, false);
    assert!(element(&rt, "npf-style-menu").is_none() && rt.state.now_playing_open(), "Escape closes only the menu");
    press(&mut rt, Key::Text("v".into()), false);
    assert_eq!(rt.state.prefs.now_playing_style, NowPlayingStyle::Shore);
    press(&mut rt, Key::Text("V".into()), true);
    assert_eq!(rt.state.prefs.now_playing_style, NowPlayingStyle::Deck);
    assert!(rt.state.player.shows_pause(), "none of it touched the song");
}

/// `cargo test -p cadence-ui-lyrics -- --ignored --nocapture cost`
#[test]
#[ignore = "a measurement, not a check"]
fn cost_of_a_sung_frame() {
    let mut rt = singing();
    rt.update(|ui, _| ui.set_now_playing_open(true));
    rt.update(|ui, _| ui.seek(5_100.0));
    until(&mut rt, "a sung line", |rt| active(rt, Skin::NowPlaying) == Some(1));
    for_seconds(&mut rt, 0.8);
    let mut times: Vec<f64> = (0..90)
        .map(|_| {
            std::thread::sleep(Duration::from_secs_f64(FRAME));
            let start = Instant::now();
            rt.frame(FRAME);
            start.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    times.sort_by(f64::total_cmp);
    println!("sung frame: median {:.3} ms, 95th percentile {:.3} ms", times[45], times[85]);
}

fn scrolled(rt: &Runtime<Ui>, key: &str) -> f64 {
    rt.scroll_offset_f64(key).expect("the lyrics scroll").1
}

#[test]
fn the_next_line_glides_into_place() {
    let mut rt = singing();
    rt.update(|ui, _| ui.seek(4_500.0));
    until(&mut rt, "the first line", |rt| active(rt, Skin::Panel) == Some(0));
    for_seconds(&mut rt, 0.2);
    let from = scrolled(&rt, "lyrics-scroll-panel");
    until(&mut rt, "the second line", |rt| active(rt, Skin::Panel) == Some(1));
    // Like centreOn: the scroll lands at once and the lines glide from where they were on screen.
    let landed = scrolled(&rt, "lyrics-scroll-panel");
    assert!(landed > from + 20.0, "the second line came up: {from} to {landed}");
    let start = lyrics(&rt).place(Skin::Panel).glide_offset();
    assert!((start - (landed - from) as f32).abs() < 2.0, "the glide starts at the scroll delta: {start} vs {}", landed - from);
    let offsets: Vec<f32> = (0..30)
        .map(|_| {
            rt.frame(FRAME);
            lyrics(&rt).place(Skin::Panel).glide_offset()
        })
        .collect();
    assert!(offsets.iter().all(|o| *o <= start + 0.01), "the glide only moves towards rest: {offsets:?}");
    assert!(offsets[10] > 0.0 && offsets[10] < start, "it is still on the way at 180 ms: {offsets:?}");
    for_seconds(&mut rt, 0.5);
    assert_eq!(lyrics(&rt).place(Skin::Panel).glide_offset(), 0.0, "the 810 ms glide settles at rest");
}

#[test]
fn now_playing_opens_on_the_line_being_sung() {
    let mut rt = window();
    play(&mut rt, &[track("words", RouteId::AppleMusickit, Some(WORDS))]);
    rt.update(|ui, _| ui.seek(61_000.0));
    rt.update(|ui, _| ui.set_now_playing_open(true));
    for _ in 0..6 {
        rt.frame(FRAME);
    }
    assert_eq!(active(&rt, Skin::NowPlaying), Some(3));
    assert!(scrolled(&rt, "lyrics-scroll-now") > 0.0, "the line is where it is read, not below the page");
    let bindings = on_stage(&rt, Skin::NowPlaying, |s| s.sung_line(3).unwrap().glyphs.as_ptr()).unwrap();
    for width in [1200.0, 1120.0, 1040.0, 1280.0] {
        rt.set_viewport((width, SIZE.1), 1.0);
        for _ in 0..3 {
            rt.frame(FRAME);
            on_stage(&rt, Skin::NowPlaying, |stage| {
                assert_eq!(stage.active, 3);
                assert!(stage.position().is_some());
                assert_eq!(stage.sung_line(3).unwrap().glyphs.as_ptr(), bindings);
                assert_eq!(stage.lives[3].scale.get(), 1.06);
            })
            .expect("resizing keeps the current stage mounted");
        }
        assert_eq!(on_stage(&rt, Skin::NowPlaying, |s| s.key.size), Some(crate::now_playing::setting(&rt.state, width, SIZE.1).size));
    }
}

use cadence_lyrics::timing::{parse_lyrics, spring};
use cadence_ui::player::Clock;
use rune::Color;

use crate::load::TrackLyrics;
use crate::stage::StageKey;

fn stage_of(lrc: &str, skin: Skin, width: f32, size: f32) -> Stage {
    let lines = parse_lyrics(lrc);
    let word_timed = !lines.is_empty() && lines.iter().all(|line| line.words.is_some());
    let track = TrackLyrics {
        track_id: Some("probe".into()),
        revision: 1,
        text: lrc.into(),
        lines,
        word_timed,
        offset_ms: 0.0,
        loading: false,
        source: None,
        instrumental: false,
        is_file: false,
    };
    Stage::new(&track, skin, StageKey { revision: 1, width, size, reduced: false, centred: false, lead: false, arc: 0.0 })
}

fn paused_at(position_ms: f64) -> Clock {
    Clock { position_ms, at_ms: 0.0, playing: false, duration_ms: 200_000.0, seek_revision: 0 }
}

const SEVEN_LINES: &str = "\
[00:01.00]<00:01.00>First <00:01.50>line <00:02.00>forever <00:03.50>
[00:04.00]<00:04.00>Second <00:04.40>line <00:04.80>shines <00:05.50>
[00:06.00]<00:06.00>Third <00:06.40>line <00:06.80>now <00:07.50>
[00:08.00]<00:08.00>Fourth <00:08.40>line <00:08.80>sings <00:09.50>
[00:10.00]<00:10.00>Fifth <00:10.40>line <00:10.80>stays <00:11.50>
[00:12.00]<00:12.00>Sixth <00:12.40>line <00:12.80>last <00:13.50>
[00:14.00]<00:14.00>Seventh <00:14.40>line <00:14.80>ends <00:15.50>";

#[test]
fn now_playing_lines_blur_and_dim_by_distance_and_focus_on_hover() {
    let mut stage = stage_of(SEVEN_LINES, Skin::NowPlaying, 500.0, 32.0);
    let clock = paused_at(1_000.0);
    stage.advance(0.0, 0.0, &clock, 0.0, 0.0, Color::WHITE);
    let clock = paused_at(8_500.0);
    stage.advance(1.0, 1_000.0, &clock, 0.0, 0.0, Color::WHITE);
    stage.advance(2.0, 2_000.0, &clock, 0.0, 0.0, Color::WHITE);
    assert_eq!(stage.active, 3);
    let blurs: Vec<f32> = stage.lives.iter().map(|line| line.blur.get()).collect();
    assert_eq!(blurs, vec![1.2, 1.2, 0.0, 0.0, 0.0, 0.45, 1.0], "past/d2/d3 blur, neighbours sharp");
    let alphas: Vec<f32> = stage.lives.iter().map(|line| line.ink.get().a).collect();
    let expected = [0.4, 0.4, 0.48, 0.69, 0.58, 0.51, 0.46];
    for (i, (got, want)) in alphas.iter().zip(expected).enumerate() {
        assert!((got - want).abs() < 0.005, "line {i} alpha {got} != {want}");
    }
    // Pointing at the lyrics brings every line into focus.
    stage.point_at(None, true, 3.0, Color::WHITE);
    stage.advance(4.0, 4_000.0, &clock, 0.0, 0.0, Color::WHITE);
    assert!(stage.lives.iter().all(|line| line.blur.get() == 0.0), "hover removes the depth-of-field blur");
    // The side panel never blurs.
    let mut panel = stage_of(SEVEN_LINES, Skin::Panel, 300.0, 20.0);
    panel.advance(0.0, 0.0, &paused_at(8_500.0), 0.0, 0.0, Color::WHITE);
    panel.advance(1.0, 1_000.0, &paused_at(8_500.0), 0.0, 0.0, Color::WHITE);
    assert!(panel.lives.iter().all(|line| line.blur.get() == 0.0));
}

#[test]
fn vocal_energy_lifts_and_brightens_only_the_active_word() {
    let lrc = "[00:00.00]<00:00.00>hold <00:01.50>on <00:02.00>";
    let clock = paused_at(500.0);
    let mut quiet = stage_of(lrc, Skin::NowPlaying, 400.0, 32.0);
    let mut loud = stage_of(lrc, Skin::NowPlaying, 400.0, 32.0);
    quiet.advance(0.0, 0.0, &clock, 0.0, 0.0, Color::WHITE);
    loud.advance(0.0, 0.0, &clock, 0.0, 0.5, Color::WHITE);
    assert!(loud.sung_line(0).unwrap().glyphs[..4].iter().all(|glyph| glyph.energy == 0.5), "the light answers the energy at once");
    assert_eq!(
        loud.sung_line(0).unwrap().glyphs[0].offset.get()[1],
        quiet.sung_line(0).unwrap().glyphs[0].offset.get()[1],
        "the accent eases in on the 400 ms spring"
    );
    loud.advance(0.2, 200.0, &clock, 0.0, 0.5, Color::WHITE);
    let midway = loud.sung_line(0).unwrap().glyphs[0].offset.get()[1] - quiet.sung_line(0).unwrap().glyphs[0].offset.get()[1];
    let full = -0.045 * 0.5 * 32.0;
    let expected_midway = full * spring(0.5) as f32;
    assert!((midway - expected_midway).abs() < 0.002, "halfway lift {midway} != {expected_midway}");
    loud.advance(0.4, 400.0, &clock, 0.0, 0.5, Color::WHITE);
    let energies: Vec<f32> = loud.sung_line(0).unwrap().glyphs.iter().map(|glyph| glyph.energy).collect();
    assert!(energies[..4].iter().all(|e| *e == 0.5), "the active word carries the quantised energy: {energies:?}");
    assert!(energies[4..].iter().all(|e| *e == 0.0), "the next word stays dark: {energies:?}");
    let lifted = loud.sung_line(0).unwrap().glyphs[0].offset.get()[1] - quiet.sung_line(0).unwrap().glyphs[0].offset.get()[1];
    assert!((lifted - full).abs() < 0.001, "settled accent lift {lifted} != {full}");
    // 1/32 quantisation, as Lyrics.tsx writes --lyric-energy.
    let mut faint = stage_of(lrc, Skin::NowPlaying, 400.0, 32.0);
    faint.advance(0.0, 0.0, &clock, 0.0, 0.01, Color::WHITE);
    assert_eq!(faint.sung_line(0).unwrap().glyphs[0].energy, 0.0);
    let mut small = stage_of(lrc, Skin::NowPlaying, 400.0, 32.0);
    small.advance(0.0, 0.0, &clock, 0.0, 0.03, Color::WHITE);
    assert_eq!(small.sung_line(0).unwrap().glyphs[0].energy, 1.0 / 32.0);
}

#[test]
fn a_sung_letter_rises_once_stays_up_and_glows_within_the_css_limits() {
    let lrc = "[00:00.00]<00:00.00>glow <00:00.52>";
    let mut stage = stage_of(lrc, Skin::Panel, 400.0, 20.0);
    let mut peak_glow: f32 = 0.0;
    let mut previous_y = [0.0f32; 4];
    for frame in 0..48 {
        let t = f64::from(frame) / 60.0;
        let clock = paused_at(t * 1000.0);
        stage.advance(t, t * 1000.0, &clock, 0.0, 0.0, Color::WHITE);
        for (i, glyph) in stage.sung_line(0).unwrap().glyphs.iter().enumerate() {
            let [_, y] = glyph.offset.get();
            let rest = -0.12 * 20.0;
            assert!(y <= 0.01 && y >= rest - 0.5, "a letter only rises, to REST: {y}");
            assert!(y <= previous_y[i] + 0.01, "nothing comes back down: {} -> {y}", previous_y[i]);
            previous_y[i] = y;
            assert_eq!(glyph.scale.get(), 1.0);
            peak_glow = peak_glow.max(glyph.glow.get());
        }
    }
    assert!(peak_glow > 0.2 && peak_glow <= 0.55, "glow stays subtle: {peak_glow}");
    assert!((previous_y[0] + 0.12 * 20.0).abs() < 0.5, "the letter rests lifted: {}", previous_y[0]);
}

#[test]
fn vocal_energy_is_dropped_on_pause_and_seek() {
    use cadence_protocol::FftFrame;
    let mut rt = singing();
    rt.update(|ui, _| ui.seek(2_200.0));
    until(&mut rt, "the first line", |rt| active(rt, Skin::Panel) == Some(0));
    let generation = rt.state.player.snapshot.lease.as_ref().map(|lease| lease.generation_id);
    let frame = FftFrame { bands: std::sync::Arc::from([-20.0f32; 48]), peak: 0.8, at_ms: 1.0, generation_id: generation.unwrap_or(0) };
    rt.state.ear().hear(frame);
    for _ in 0..3 {
        rt.frame(FRAME);
    }
    let energy = |rt: &Runtime<Ui>| {
        on_stage(rt, Skin::Panel, |stage| {
            stage.sung_line(0).map(|sung| sung.glyphs.iter().map(|glyph| glyph.energy).fold(0.0f32, f32::max))
        })
        .flatten()
        .unwrap_or(0.0)
    };
    assert!(energy(&rt) > 0.0, "a loud frame reaches the sung word");
    rt.update(|ui, tx| ui.toggle_play(tx, true));
    until(&mut rt, "paused", |rt| rt.state.player.snapshot.status == PlaybackStatus::Paused);
    rt.frame(FRAME);
    assert_eq!(energy(&rt), 0.0, "pausing drops the vocal energy");
}

#[test]
fn opening_and_rewrapping_keep_the_current_phrase_and_its_glide() {
    let track = TrackLyrics { lines: parse_lyrics(SEVEN_LINES), ..Default::default() };
    let key = StageKey { revision: 0, width: 500.0, size: 32.0, reduced: false, centred: false, lead: false, arc: 0.0 };
    let mut stage = Stage::new(&track, Skin::NowPlaying, key);
    let first = stage.advance(0.0, 0.0, &paused_at(7950.0), 0.0, 0.0, Color::WHITE);
    assert_eq!(first.scroll, Some(crate::stage::Scroll::Jump));
    assert_eq!(first.wake, None);
    assert_eq!(stage.lives[0].blur.get(), 1.2);
    assert_eq!(stage.lives[2].scale.get(), 1.04);
    assert_eq!(stage.lives[2].shadow.get().a, 0.4);
    assert_eq!(stage.lives[3].ink.get().a, 0.58);
    assert_eq!(stage.lives[4].blur.get(), 0.45);
    let step = stage.advance(0.05, 50.0, &paused_at(8000.0), 0.0, 0.0, Color::WHITE);
    assert_eq!(step.scroll, Some(crate::stage::Scroll::Glide));
    assert!(step.redraw);
    for frame in 1..=48 {
        let elapsed = f64::from(frame) * FRAME;
        let now = 0.05 + elapsed;
        let step = stage.advance(now, now * 1000.0, &paused_at(8000.0 + elapsed * 1000.0), 0.0, 0.0, Color::WHITE);
        assert!(!step.redraw && step.scroll.is_none(), "frame {frame}: {step:?}");
        let t = spring(elapsed / crate::stage::LINE_S) as f32;
        assert!((stage.lives[3].shadow.get().a - 0.4 * t).abs() < 1e-5);
        assert!((stage.lives[2].shadow.get().a - 0.4 * (1.0 - t)).abs() < 1e-5);
        if frame == 12 {
            let pos = stage.position();
            let glyph = &stage.sung_line(3).unwrap().glyphs[0];
            let (lit, y) = (glyph.lit, glyph.offset.get()[1]);
            stage.reflow(&track, StageKey { width: 140.0, size: 28.0, ..key });
            assert_eq!(stage.active, 3);
            assert_eq!(stage.position(), pos);
            assert!(stage.layouts[3].rows.len() > 1);
            let glyph = &stage.sung_line(3).unwrap().glyphs[0];
            assert_eq!(glyph.lit, lit);
            assert!((glyph.offset.get()[1] - y * 28.0 / 32.0).abs() < 1e-5);
        }
    }
}

#[test]
fn a_seek_crossfades_blur_and_readability_in_both_directions() {
    let mut stage = stage_of(SEVEN_LINES, Skin::NowPlaying, 500.0, 32.0);
    stage.advance(0.0, 0.0, &paused_at(1200.0), 0.0, 0.0, Color::WHITE);
    let clock = Clock { seek_revision: 1, ..paused_at(8300.0) };
    for i in 0..=48 {
        let t = f64::from(i) * FRAME;
        stage.advance(1.0 + t, 1000.0 + t * 1000.0, &clock, 0.0, 0.0, Color::WHITE);
        let p = spring(t / crate::stage::LINE_S) as f32;
        for (index, blur, alpha) in [(0, 1.2 * p, 0.4 * (1.0 - p)), (3, 1.0 - p, 0.4 * p)] {
            let line = &stage.lives[index];
            assert!((line.blur.get() - blur).abs() < 1e-5);
            assert!((line.shadow.get().a - alpha).abs() < 1e-5);
            assert!((line.halo.get() + alpha / 0.4 - 1.0).abs() < 1e-5);
        }
    }
}

#[test]
fn an_overlapping_line_releases_from_its_current_pose_and_settles_on_pause() {
    let mut stage =
        stage_of("[00:00.00]<00:00.00>One <00:02.20>more <00:03.00>\n[00:02.00]<00:02.00>Again <00:04.00>", Skin::NowPlaying, 500.0, 32.0);
    for ms in [1900.0, 2000.0, 2999.0, 3000.0] {
        stage.advance(ms / 1000.0, ms, &paused_at(ms), 0.0, 0.0, Color::WHITE);
        assert_eq!(stage.lives[0].scale.get(), 1.04);
        assert_eq!(stage.lives[0].shadow.get().a, 0.4);
        assert_eq!(stage.lives[0].ink.get().a, 0.69);
    }
    let mut last = 1.0;
    for i in 1..=48 {
        let dt = f64::from(i) * FRAME;
        let now = 3.0 + dt;
        let step = stage.advance(now, now * 1000.0, &paused_at(3000.0 + (dt * 1000.0).min(100.0)), 0.0, 0.0, Color::WHITE);
        assert!(!step.redraw);
        assert_eq!(step.wake, Some(0.0));
        let glyph = stage.sung_line(0).unwrap().glyphs.last().unwrap();
        let opacity = glyph.lit_opacity.get();
        assert!(opacity < last && last - opacity < 0.09);
        let fade = spring(dt / crate::stage::LINE_S) as f32;
        let combined = opacity + (1.0 - opacity) * stage.lives[0].ink.get().a;
        assert!((combined - (1.0 - 0.52 * fade * fade)).abs() < 1e-5);
        assert!((stage.lives[0].shadow.get().a - 0.4 * (1.0 - fade)).abs() < 1e-5);
        assert!((stage.lives[0].scale.get() - 1.0 - 0.04 * (1.0 - fade)).abs() < 1e-5);
        last = opacity;
        if i == 48 {
            assert!(opacity < 0.002);
            assert_eq!(glyph.glow.get(), 0.0);
            assert_eq!(glyph.scale.get(), 1.0);
            assert!((glyph.offset.get()[1] + 0.12 * 32.0).abs() < 1e-4);
        }
    }
    let done = stage.advance(3.82, 3820.0, &paused_at(3100.0), 0.0, 0.0, Color::WHITE);
    assert!(done.redraw && stage.sung_line(0).is_none());
    assert_eq!(done.wake, None);
}

#[test]
fn a_changing_spectrum_does_not_restart_the_lift_before_it_moves() {
    let mut stage = stage_of("[00:00.00]<00:00.00>hold <00:01.50>on <00:02.00>", Skin::Panel, 400.0, 20.0);
    let mut start = 0.0;
    for i in 0..=12 {
        let time = f64::from(i) * FRAME;
        stage.advance(time, 1000.0 * time, &paused_at(500.0), 0.0, 0.5 + f64::from(i) / 32.0, Color::WHITE);
        let y = stage.sung_line(0).unwrap().glyphs[0].offset.get()[1];
        if i == 0 {
            start = y;
        } else {
            assert!(y < start && start - y < 1.0);
        }
    }
}

#[test]
fn the_painted_letter_moves_in_subpixel_steps() {
    use rune::tooling::HeadlessStepperConfig;
    fn view(stage: &Stage, _: &mut Cx<Stage>) -> El {
        el().size(120.0, 80.0).fill(Color::BLACK).child(crate::view::line_body(stage, 0, &stage.layouts[0], Color::WHITE))
    }
    let spec = AppSpec {
        fonts: cadence_ui::tokens::FONTS,
        families: cadence_ui::tokens::FAMILIES,
        ..AppSpec::without_init("Lyric lift", (120.0, 80.0), view)
    };
    let mut stage = stage_of("[00:00.00]<00:00.00>H<00:02.00>", Skin::Panel, 80.0, 20.0);
    stage.advance(0.0, 0.0, &paused_at(0.0), 0.0, 0.0, Color::WHITE);
    let glyph = &stage.sung_line(0).unwrap().glyphs[0];
    let offset = glyph.offset.clone();
    let width = stage.layouts[0].glyphs[0].w;
    let mut stepper =
        spec.with_state(stage).headless_stepper(HeadlessStepperConfig::default().size(120.0, 80.0).scale(1.0).fps(60.0)).unwrap();
    for fill in [0.0, 1.0] {
        stepper.runtime_mut().state.sung[0].glyphs[0].fill(width, 20.0, false, fill);
        let mut positions = Vec::new();
        for frame in 0..=12 {
            offset.snap([0.0, -(frame as f32) * 0.2]);
            stepper.step_frame().unwrap();
            let image = stepper.read_rgba_buffer().unwrap();
            let mut sum = 0.0;
            let mut moment = 0.0;
            for (i, pixel) in image.bytes.as_chunks::<4>().0.iter().enumerate() {
                let weight = f32::from(pixel[0]);
                sum += weight;
                moment += weight * (i / image.width as usize) as f32;
            }
            positions.push(moment / sum);
        }
        assert!(positions.windows(2).all(|w| (-0.05..0.5).contains(&(w[0] - w[1]))), "{positions:?}");
        assert!((positions[0] - positions[12] - 2.4).abs() < 0.25, "{positions:?}");
    }

    for _ in 0..12 {
        stepper.step_frame().unwrap();
    }
    let mut brightness = Vec::new();
    for step in 0..=80 {
        stepper.runtime_mut().state.sung[0].glyphs[0].fill(width, 20.0, false, step as f32 / 80.0);
        stepper.step_frame().unwrap();
        let image = stepper.read_rgba_buffer().unwrap();
        brightness.push(image.bytes.as_chunks::<4>().0.iter().map(|p| i32::from(p[0])).sum::<i32>());
    }
    let span = brightness[80] - brightness[0];
    // The soft edge begins outside the glyph. Once it enters, no single
    // frame should cover a whole device pixel or make the ink dim again.
    assert!(span > 0 && brightness.windows(2).all(|w| (0..span / 20).contains(&(w[1] - w[0]))), "{brightness:?}");
}

const HELD: &str = "\
[00:01.00]<00:01.00>A <00:01.30>long <00:01.70>sustained <00:05.10>note <00:05.70>holds <00:06.50>
[00:06.50]<00:06.50>Niiiiight <00:09.70>falls <00:10.10>slowly <00:10.70>down <00:11.90>
[00:11.90]<00:11.90>Stay <00:12.30>here <00:12.70>forever <00:14.90>more <00:15.30>
[00:15.30]<00:15.30>My <00:15.70>cheerleader <00:19.10>is <00:19.50>here <00:20.10>";

fn lyric_crop(stage: &Stage, _: &mut Cx<Stage>) -> El {
    el().w_full().h_full().fill(Color::srgb_u8(44, 44, 44)).child(crate::view::line_body(stage, 0, &stage.layouts[0], Color::WHITE))
}

fn crop_stepper(stage: Stage, scale: f32) -> rune::tooling::HeadlessStepper<Stage> {
    let size = (stage.key.width + 100.0, 2.0 * stage.pad + stage.layouts[0].height + 16.0);
    let spec = AppSpec {
        fonts: cadence_ui::tokens::FONTS,
        families: cadence_ui::tokens::FAMILIES,
        ..AppSpec::without_init("Lyric row", size, lyric_crop)
    };
    spec.with_state(stage)
        .headless_stepper(rune::tooling::HeadlessStepperConfig::default().size(size.0, size.1).scale(scale).fps(60.0))
        .unwrap()
}

fn capture_crop(name: &str, frame: &rune::tooling::RgbaFrame) {
    if let Some(dir) = std::env::var_os("LYRIC_CROPS") {
        rune::render::write_png(&std::path::Path::new(&dir).join(format!("{name}.png")), frame.width, frame.height, &frame.bytes).unwrap();
    }
}

#[test]
fn painted_ink_is_continuous_between_rows_and_letters() {
    let _fonts = rune::text::with_fonts(cadence_ui::tokens::FONTS, cadence_ui::tokens::FAMILIES);
    for (skin, size) in [(Skin::NowPlaying, 40.0), (Skin::Panel, 20.0)] {
        for scale in [1.0, 2.0] {
            let mut crop = crop_stepper(stage_of(HELD, skin, 16.0 * size, size), scale);
            let mut render = |ms: f64, name: &str| {
                crop.update(|stage, tx| {
                    let step = stage.advance(ms / 1000.0, ms, &paused_at(ms), 0.0, 0.0, Color::WHITE);
                    if !(step.redraw || step.relight) {
                        tx.live_only();
                    }
                });
                crop.step_frame().unwrap();
                if name.is_empty() {
                    return Vec::new();
                }
                let frame = crop.read_rgba_buffer().unwrap();
                capture_crop(&format!("{skin:?}-{scale}x-{name}"), &frame);
                frame.bytes
            };
            let before = render(999.99, "waiting");
            let start = render(1000.0, "entry");
            render(6000.0, "sung");
            render(6500.0, "leaving");
            for i in 1..=48 {
                render(6500.0 + f64::from(i) * 1000.0 * FRAME, "");
            }
            let end = render(7309.99, "release");
            let idle = render(7310.01, "idle");
            // The first soft edge may brighten ink at the cue. A shifted
            // glyph also loses coverage on its trailing edge. Check every
            // pixel so a single moved letter cannot hide in a long row.
            for (entering, a, b) in [(true, &before, &start), (false, &end, &idle)] {
                assert_eq!(a.len(), b.len());
                let mut total = 0.0;
                let mut change = 0.0;
                let mut halo = 0.0;
                for (&a, &b) in a.iter().step_by(4).zip(b.iter().step_by(4)) {
                    let loss = if entering { a.saturating_sub(b) } else { a.abs_diff(b) };
                    assert!(loss <= 1, "{skin:?} {scale}x handoff changed a pixel from {a} to {b}");
                    total += f64::from(a.saturating_sub(44));
                    change += f64::from(a.abs_diff(b));
                    halo += f64::from(a.min(44).abs_diff(b.min(44)));
                }
                eprintln!("{skin:?} {scale}x delta {:.4} halo {:.4}", change / total, halo / total);
                assert!(total > 0.0 && change / total < 0.01 && halo / total < 0.001);
            }
        }
    }
}

#[test]
fn exiting_in_either_order_restores_focus_depth() {
    for parent_first in [false, true] {
        let mut stage = stage_of(SEVEN_LINES, Skin::NowPlaying, 500.0, 32.0);
        let clock = paused_at(1200.0);
        stage.advance(0.0, 0.0, &clock, 0.0, 0.0, Color::WHITE);
        stage.hover_row(1, true, 0.0, Color::WHITE);
        stage.hover_row(3, true, 0.1, Color::WHITE);
        stage.hover_row(1, false, 0.1, Color::WHITE);
        stage.advance(1.0, 1000.0, &clock, 0.0, 0.0, Color::WHITE);
        assert_eq!(stage.lives[3].ink.get().a, 0.72);
        assert_eq!(stage.lives[3].blur.get(), 0.0);
        for parent in [parent_first, !parent_first] {
            if parent {
                stage.point_at(None, false, 1.0, Color::WHITE);
            } else {
                stage.hover_row(3, false, 1.0, Color::WHITE);
            }
        }
        let step = stage.advance(2.0, 2000.0, &clock, 0.0, 0.0, Color::WHITE);
        assert_eq!(stage.lives[3].blur.get(), 1.0);
        assert_eq!(step.wake, None);
    }
}

#[test]
fn a_seek_retires_the_old_shadow_once() {
    let mut stage = stage_of(SEVEN_LINES, Skin::NowPlaying, 500.0, 32.0);
    stage.advance(0.0, 0.0, &paused_at(1200.0), 0.0, 0.0, Color::WHITE);
    let clock = Clock { seek_revision: 1, ..paused_at(8300.0) };
    let redraws: Vec<_> = (0..=60)
        .filter(|&i| {
            let now = 1.0 + f64::from(i) * FRAME;
            stage.advance(now, now * 1000.0, &clock, 0.0, 0.0, Color::WHITE).redraw
        })
        .collect();
    assert_eq!(redraws, [0, 49]);
    assert_eq!(stage.lives[0].shadow.get().a, 0.0);
    assert_eq!(stage.lives[0].halo.get(), 1.0);
}

#[test]
fn backing_and_lead_fade_against_their_own_ink_during_hover() {
    let mut lines = parse_lyrics("[00:00.00]<00:00.00>One <00:02.00>\n[00:02.00]<00:02.00>Two <00:04.00>");
    lines[0].bg = Some(vec![cadence_lyrics::timing::Word::new("oh", 500.0, 2000.0)]);
    let track = TrackLyrics { lines, ..Default::default() };
    let mut stage = Stage::new(
        &track,
        Skin::NowPlaying,
        StageKey { revision: 0, width: 500.0, size: 32.0, reduced: false, centred: false, lead: false, arc: 0.0 },
    );
    stage.advance(0.0, 0.0, &paused_at(1700.0), 0.0, 0.0, Color::WHITE);
    let mut prev = [1.0; 2];
    for i in 0..=49 {
        let elapsed = f64::from(i) * FRAME;
        let now = 0.3 + elapsed;
        if i == 12 || i == 23 {
            stage.hover_row(0, i == 12, now, Color::WHITE);
        }
        stage.advance(now, now * 1000.0, &paused_at(2000.0), 0.0, 0.0, Color::WHITE);
        let live = &stage.lives[0];
        for (row, base) in [live.ink.get().a, live.backing.get().a].into_iter().enumerate() {
            let lit = stage.sung_line(0).map_or(0.0, |s| {
                let g = if row == 0 { s.glyphs.first() } else { s.glyphs.last() };
                g.unwrap().lit_opacity.get()
            });
            let combined = lit + (1.0 - lit) * base;
            if i < 12 {
                let target = if row == 0 { 0.48 } else { 0.48 * 0.8 };
                let fade = spring(elapsed / crate::stage::LINE_S) as f32;
                assert!((combined - (1.0 - (1.0 - target) * fade * fade)).abs() < 1e-5);
            }
            assert!((prev[row] - combined).abs() < 0.06, "frame {i} row {row}");
            prev[row] = combined;
        }
    }
    assert!(stage.sung_line(0).is_none());
}

const FILLING: &str = "[00:01.00]<00:01.00>Keep <00:01.70>filling <00:05.10>now <00:06.00>";

#[test]
fn held_endings_preserve_neighbouring_spaces_and_the_prefix_seam() {
    let _fonts = rune::text::with_fonts(cadence_ui::tokens::FONTS, cadence_ui::tokens::FAMILIES);
    let mut lines = HELD.lines();
    let sustained = lines.next().unwrap();
    // A second line sets the language without changing the phrase or its metrics.
    let english = format!("{sustained}\n[00:07.00]<00:07.00>the <00:08.00>");
    let other = format!("{sustained}\n[00:07.00]<00:07.00>que <00:08.00>");
    let cases = [
        (english.as_str(), 2, 1700, 5100),
        (other.as_str(), 2, 1700, 5100),
        (lines.next().unwrap(), 0, 6500, 9700),
        (lines.next().unwrap(), 2, 12700, 14900),
        (lines.next().unwrap(), 1, 15700, 19100),
        (FILLING, 1, 1700, 5100),
    ];
    for (skin, size) in [(Skin::NowPlaying, 40.0), (Skin::Panel, 20.0)] {
        for (idx, (lrc, word, begin, end)) in cases.into_iter().enumerate() {
            let mut stage = stage_of(lrc, skin, 16.0 * size, size);
            let mut peak = 1.0_f32;
            let mut seam = 0.0_f32;
            let mut gap_left = 1.0_f32;
            let mut suffix = String::new();
            for ms in (begin..=end).step_by(10) {
                let t = f64::from(ms);
                stage.advance(t / 1000.0, t, &paused_at(t), 0.0, 0.0, Color::WHITE);
                let layout = &stage.layouts[0];
                let glyphs = &stage.sung_line(0).unwrap().glyphs;
                for (i, g) in glyphs.iter().enumerate() {
                    if layout.word_of_glyph(i) != word {
                        continue;
                    }
                    let b = &layout.glyphs[i];
                    let scale = g.scale.get();
                    let dx = g.offset.get()[0];
                    let extra = b.w * (scale - 1.0) * 0.5;
                    if scale > peak {
                        peak = scale;
                        suffix = layout
                            .glyphs
                            .iter()
                            .enumerate()
                            .filter(|(j, _)| layout.word_of_glyph(*j) == word && glyphs[*j].scale.get() > 1.0)
                            .map(|(_, g)| &*g.text)
                            .collect();
                    }
                    if i > 0 && layout.word_of_glyph(i - 1) == word && glyphs[i - 1].scale.get() == 1.0 {
                        assert!(dx - extra >= -0.001, "held suffix grew into its prefix at {ms}");
                        seam = seam.max(dx - extra);
                    }
                    if layout.word_of_glyph(i + 1) != word {
                        let gap = layout.glyphs[i + 1].x - b.x - b.w;
                        assert!(
                            gap > 0.0 && gap - extra - dx >= gap * 0.8 - 0.001,
                            "line {idx}, {ms}ms gap {gap}, expansion {}",
                            extra + dx
                        );
                        gap_left = gap_left.min((gap - extra - dx) / gap);
                    }
                }
            }
            eprintln!("{skin:?} {idx} word {suffix} peak {peak:.4} seam {seam:.3}pt remaining gap {gap_left:.3}");
            assert!(peak > 1.0);
            // Every held word swells cohesively as one centered unit without tearing vertically
            // mid-word, while keeping >= 80% of both neighbouring word gaps intact.
            assert_eq!(seam, 0.0, "held word {idx} ({suffix}) should swell as one cohesive unit without an internal seam");
            if idx == 0 || idx == 1 {
                assert_eq!(suffix, "sustained");
            }
        }
    }
}

#[test]
#[ignore = "render lyric detail crops with LYRIC_CROPS set"]
fn capture_lyric_details() {
    let _fonts = rune::text::with_fonts(cadence_ui::tokens::FONTS, cadence_ui::tokens::FAMILIES);
    let examples = [
        ("sustained", [1500.0, 2970.0, 5400.0]),
        ("night", [6500.0, 7530.0, 10000.0]),
        ("forever", [12500.0, 13970.0, 15200.0]),
        ("cheerleader", [15500.0, 17110.0, 19400.0]),
    ];
    for (skin, size) in [(Skin::NowPlaying, 40.0), (Skin::Panel, 20.0)] {
        for scale in [1.0, 2.0] {
            let save = |lrc: &str, name: &str, times: [f64; 3], hover: bool| {
                let mut stage = stage_of(lrc, skin, 16.0 * size, size);
                let start = times[0];
                stage.advance(start / 1000.0, start, &paused_at(start), 0.0, 0.0, Color::WHITE);
                if hover {
                    stage.hover_row(0, true, start / 1000.0 - 1.0, Color::WHITE);
                }
                let mut crop = crop_stepper(stage, scale);
                for (frame, ms) in times.into_iter().enumerate() {
                    let now = ms / 1000.0;
                    let clock = paused_at(ms);
                    crop.update(|s, _| {
                        if hover && frame == 1 {
                            s.point_at(None, false, times[0] / 1000.0, Color::WHITE);
                            s.hover_row(0, false, times[0] / 1000.0, Color::WHITE);
                        }
                        s.advance(now, ms, &clock, 0.0, 0.0, Color::WHITE);
                    });
                    for _ in 0..10 {
                        crop.step_frame().unwrap();
                    }
                    let phase = if hover { ["over", "leaving", "away"][frame] } else { ["before", "peak", "after"][frame] };
                    capture_crop(&format!("{skin:?}-{scale}x-{name}-{phase}"), &crop.read_rgba_buffer().unwrap());
                }
            };
            for ((name, times), line) in examples.into_iter().zip(HELD.lines()) {
                save(line, name, times, false);
            }
            save(
                "[00:00.50]<00:00.50>光 <00:00.80>の <00:01.10>中 <00:01.40>で <00:01.80>歌う <00:02.40>声 <00:03.30>",
                "cjk",
                [600.0, 1267.0, 2400.0],
                false,
            );
            let first = HELD.lines().next().unwrap();
            for (language, cue) in [("english", "the"), ("other", "que")] {
                save(
                    &format!("{first}\n[00:07.00]<00:07.00>{cue} <00:08.00>"),
                    &format!("sustained-{language}"),
                    [1500.0, 2970.0, 5400.0],
                    false,
                );
            }
            save(FILLING, "filling", [1500.0, 2970.0, 5400.0], false);
            save(HELD, "hover", [13100.0, 13260.0, 13920.0], true);
            let mut crop = crop_stepper(stage_of("[00:00.00]<00:00.00>Shine <00:01.00>on <00:02.00>", skin, 16.0 * size, size), scale);
            for (ms, phase) in
                [(500.0, ""), (999.99, "before"), (1000.0, "boundary"), (1016.67, "next"), (1100.0, "100ms"), (1250.0, "250ms")]
            {
                crop.update(|stage, tx| {
                    let step = stage.advance(ms / 1000.0, ms, &paused_at(ms), 0.0, 0.85, Color::WHITE);
                    if !(step.redraw || step.relight) {
                        tx.live_only();
                    }
                });
                crop.step_frame().unwrap();
                if !phase.is_empty() {
                    capture_crop(&format!("{skin:?}-{scale}x-glow-{phase}"), &crop.read_rgba_buffer().unwrap());
                }
            }
        }
    }
}

#[test]
fn lyrics_paint_at_the_playhead_on_the_first_commit() {
    let mut rt = window();
    play(&mut rt, &[track("opening", RouteId::AppleMusickit, Some(WORDS))]);
    pause(&mut rt);
    let show = |rt: &mut Runtime<Ui>, skin, label, line| {
        rt.frame(FRAME);
        assert_eq!(active(rt, skin), Some(line));
        let at = rt.find_by_role("button", label).expect("the active row is mounted immediately").rect;
        let key = lyrics(rt).place(skin).key();
        let area = element(rt, key).unwrap().rect;
        let centre = (at[1] + at[3] * 0.5 - area[1]) / area[3];
        eprintln!("{skin:?} first frame {at:?} in {area:?}, at {centre}");
        assert!((0.3..0.42).contains(&centre));
        assert!(element(rt, "waiting").is_some());
    };
    rt.update(|ui, _| {
        ui.seek(81_000.0);
        ui.set_panel(Some(PanelTab::Lyrics));
    });
    show(&mut rt, Skin::Panel, "Every song a door", 5);
    rt.update(|ui, _| ui.set_now_playing_open(true));
    show(&mut rt, Skin::NowPlaying, "Every song a door", 5);
    rt.update(|ui, _| ui.toggle_queue());
    rt.frame(FRAME);
    rt.update(|ui, _| {
        ui.seek(61_000.0);
        ui.toggle_queue();
    });
    show(&mut rt, Skin::NowPlaying, "Stay a little longer", 3);
    rt.update(|ui, _| {
        ui.player.snapshot.current.as_mut().unwrap().track = track("another", RouteId::AppleMusickit, Some(SEVEN_LINES));
        ui.player.clock = paused_at(12_200.0);
    });
    show(&mut rt, Skin::NowPlaying, "Sixth line last", 5);
    rt.update(|ui, _| {
        let track = &mut ui.feature_mut::<Lyrics>().track;
        track.revision += 1;
        track.lines = parse_lyrics(WORDS);
        ui.player.clock = paused_at(91_000.0);
    });
    show(&mut rt, Skin::NowPlaying, "Quiet now", 6);
}

#[test]
fn glow_follows_both_voices_and_decays_after_the_boundary() {
    let mut lines = parse_lyrics("[00:00.00]<00:00.00>Hold <00:01.00>on <00:02.00>");
    lines[0].bg = Some(vec![cadence_lyrics::timing::Word::new("oh", 500.0, 1200.0)]);
    let track = TrackLyrics { lines, ..Default::default() };
    let mut stage = Stage::new(
        &track,
        Skin::NowPlaying,
        StageKey { revision: 0, width: 500.0, size: 40.0, reduced: false, centred: false, lead: false, arc: 0.0 },
    );
    let mut sample = |ms: f64, energy: f64| {
        let step = stage.advance(ms * 0.001, ms, &paused_at(ms), 0.0, energy, Color::WHITE);
        let glyphs = &stage.sung_line(0).unwrap().glyphs;
        ([0, 4, 6].map(|i| glyphs[i].shadow[1].get()), step.wake)
    };
    sample(800.0, 0.85);
    let ([peak, dark, back], _) = sample(999.99, 0.85);
    assert!(peak > 0.63 && back == peak && dark == 0.36);
    assert_eq!(sample(1000.0, 0.85).0, [peak, dark, back]);
    let mut last = peak;
    for i in 1..=17 {
        let ([old, new, _], wake) = sample(1000.0 + 1000.0 * FRAME * f64::from(i), 0.85);
        assert!(old <= last && last - old < 0.065);
        assert!(new > dark && new <= peak);
        assert_eq!(wake, Some(0.0));
        last = old;
    }
    assert_eq!(last, dark);
    let ([_, still, _], _) = sample(1300.0, 0.0);
    assert_eq!(still, peak);
    assert_eq!(sample(1800.0, 0.0), ([dark; 3], None));
}

#[test]
fn rapid_lines_and_seeks_settle_without_stray_shadows() {
    let mut stage = stage_of(
        "[00:00.00]<00:00.00>One <00:00.70>\n[00:00.20]<00:00.20>Two <00:00.90>\n[00:00.40]<00:00.40>Three <00:01.10>\n[00:00.60]<00:00.60>Four <00:01.30>\n[00:00.80]<00:00.80>Five <00:02.00>",
        Skin::NowPlaying,
        500.0,
        40.0,
    );
    let mut max_sung = 0;
    let mut last = [1.0; 5];
    for ms in (0..=2800).step_by(10) {
        let (rev, pos) = match ms {
            0..1200 => (0, f64::from(ms)),
            1200..1270 => (1, 50.0),
            1270..1340 => (2, 870.0),
            1340..1410 => (3, 270.0),
            _ => (4, 650.0),
        };
        let clock = Clock { seek_revision: rev, ..paused_at(pos) };
        let step = stage.advance(f64::from(ms) * 0.001, f64::from(ms), &clock, 0.0, if rev == 0 { 0.9 } else { 0.0 }, Color::WHITE);
        max_sung = max_sung.max(stage.sung.len());
        for sung in &stage.sung {
            for v in sung.row_ink.iter().chain(&sung.letter_ink) {
                assert!((0.0..=1.0).contains(&v.get().a));
            }
            for g in &sung.glyphs {
                assert!((0.0..=1.0).contains(&g.lit_opacity.get()));
                assert!(g.offset.get().iter().all(|v| v.is_finite()));
                assert!(g.scale.get().is_finite());
            }
        }
        for (idx, line) in stage.lives.iter().enumerate() {
            let a = line.shadow.get().a;
            assert!((0.0..=0.4).contains(&a));
            if ms > 1410 && idx != 3 {
                assert!(a <= last[idx] + 1.0e-6);
            }
            last[idx] = a;
        }
        if ms == 2800 {
            assert_eq!(step.wake, None);
        }
    }
    assert!(max_sung >= 3);
    assert_eq!(stage.sung.len(), 1);
    assert_eq!(stage.sung[0].line, 3);
    assert_eq!(last, [0.0, 0.0, 0.0, 0.4, 0.0]);
}

#[test]
fn syllable_split_word_unifies_swell_and_vocal_energy() {
    let mut stage = stage_of("[00:00.00]<00:00.00>oh <00:00.35>Cheer<00:00.76>lea<00:01.16>der <00:04.44>", Skin::NowPlaying, 640.0, 40.0);
    // Advance smoothly at 60Hz with live vocal energy into the middle of the held "der" syllable.
    for frame in 0..=165 {
        let ms = f64::from(frame) * (1000.0 / 60.0);
        stage.advance(
            ms * 0.001,
            ms,
            &Clock { position_ms: ms, at_ms: ms, playing: true, duration_ms: 10_000.0, seek_revision: 0 },
            0.0,
            0.85,
            Color::WHITE,
        );
    }
    let glyphs = &stage.sung_line(0).unwrap().glyphs;
    // Glyphs 0..2 are "oh", glyphs 2..13 are "C-h-e-e-r-l-e-a-d-e-r".
    let y_c = glyphs[2].offset.get()[1];
    let y_a = glyphs[9].offset.get()[1];
    let y_d = glyphs[10].offset.get()[1];
    let s_c = glyphs[2].scale.get();
    let s_d = glyphs[10].scale.get();
    assert!((y_a - y_d).abs() < 0.15, "Cheerlea vs der tore vertically with vocal energy: y(a)={y_a:.2} y(d)={y_d:.2}");
    assert!((y_c - y_d).abs() < 0.15, "Cheer vs der tore vertically with vocal energy: y(C)={y_c:.2} y(d)={y_d:.2}");
    assert!((s_c - s_d).abs() < 0.002, "Cheer vs der scale mismatch: s(C)={s_c:.4} s(d)={s_d:.4}");
}

#[test]
#[ignore = "writes 2x PNG frames to CADENCE_LYRICS_CAPTURE_DIR for visual inspection"]
fn capture_cheerleader_progression() {
    let cases = [
        ("whole", "[00:00.00]<00:00.00>oh <00:00.35>Cheerleader <00:04.44>", [950.0, 1950.0, 2950.0, 3850.0]),
        ("syllable", "[00:00.00]<00:00.00>oh <00:00.35>Cheer<00:00.76>lea<00:01.16>der <00:04.44>", [600.0, 1000.0, 1750.0, 2800.0]),
    ];
    for (name, lrc, times) in cases {
        let mut crop = crop_stepper(stage_of(lrc, Skin::NowPlaying, 640.0, 40.0), 2.0);
        let mut prev_ms = 0.0;
        for &target_ms in &times {
            let mut ms = prev_ms;
            while ms + 16.67 < target_ms {
                ms += 16.67;
                crop.update(|stage, tx| {
                    let step = stage.advance(
                        ms / 1000.0,
                        ms,
                        &Clock { position_ms: ms, at_ms: ms, playing: true, duration_ms: 10_000.0, seek_revision: 0 },
                        0.0,
                        0.85,
                        Color::WHITE,
                    );
                    if !(step.redraw || step.relight) {
                        tx.live_only();
                    }
                });
                crop.step_frame().unwrap();
            }
            crop.update(|stage, tx| {
                let step = stage.advance(
                    target_ms / 1000.0,
                    target_ms,
                    &Clock { position_ms: target_ms, at_ms: target_ms, playing: true, duration_ms: 10_000.0, seek_revision: 0 },
                    0.0,
                    0.85,
                    Color::WHITE,
                );
                if !(step.redraw || step.relight) {
                    tx.live_only();
                }
            });
            crop.step_frame().unwrap();
            capture_crop(&format!("cheerleader-{name}-{target_ms:.0}ms"), &crop.read_rgba_buffer().unwrap());
            prev_ms = target_ms;
        }
    }
}
