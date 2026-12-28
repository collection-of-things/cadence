//! Headless interaction tests for the shared widgets.

use std::sync::Arc;

use cadence_protocol::Backend;
use cadence_protocol::{Availability, ProviderId, RouteId, TrackRef, TrackSource};
use cadence_ui::{Storage, Ui};
use cadence_widgets::state::WidgetsState;
use cadence_widgets::{
    self, CardActions, DragSlider, MenuItem, MenuSpec, SliderKind, SliderVisuals, Stretch, TrackRow, icon_button, menu_button, open_menu,
    square_card,
};
use rune::{AppSpec, Cx, El, Env, Key, KeyEvent, Live, Runtime, col, el};

const SIZE: (f32, f32) = (360.0, 240.0);
const FRAME: f64 = 1.0 / 60.0;

#[derive(Default)]
struct TestState {
    value: Option<Live<f32>>,
    changes: Vec<f32>,
    commits: Vec<f32>,
    menu_choice: Option<usize>,
    stretch: Stretch,
    visuals: SliderVisuals,
    opens: u32,
    plays: u32,
}

fn runtime(view: fn(&Ui, &mut Cx<Ui>) -> El) -> Runtime<Ui> {
    let backend: Arc<dyn Backend> = cadence_mock::MockBackend::new(cadence_mock::MockOptions::default());
    let mut ui = Ui::new(backend, Storage::in_memory());
    let cache = std::env::temp_dir().join(format!("cadence-widgets-test-{}", std::process::id()));
    cadence_widgets::art::install(&mut ui, cache);
    let value = Live::new(0.25);
    ui.install(TestState { value: Some(value), ..TestState::default() });
    let spec = AppSpec {
        setup: Some(Ui::setup),
        poll: Some(Ui::poll),
        on_key: Some(Ui::on_key),
        ..AppSpec::new("widget test", SIZE, || unreachable!("state is supplied"), view)
    };
    let mut rt = spec.with_state(ui).headless_runtime(SIZE, Env::new(true, 1.0));
    rt.frame(0.0);
    rt
}

fn key(key: Key) -> KeyEvent {
    KeyEvent { key, mods: Default::default() }
}

fn slider_view(ui: &Ui, _: &mut Cx<Ui>) -> El {
    let state = ui.feature::<TestState>();
    col().padding(20.0).child(
        DragSlider::new("test-slider", state.value.as_ref().unwrap())
            .kind(SliderKind::Seek)
            .width(100.0)
            .label("Seek")
            .on_change(|ui, value, _| ui.feature_mut::<TestState>().changes.push(value))
            .on_commit(|ui, value, _| ui.feature_mut::<TestState>().commits.push(value))
            .build(),
    )
}

#[test]
fn slider_drag_commits_the_released_value() {
    let mut rt = runtime(slider_view);
    rt.frame(FRAME);
    let (x, y) = rt.find("test-slider").unwrap();
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.frame(FRAME);
    assert_eq!(rt.state.feature::<TestState>().value.as_ref().unwrap().get(), 0.5);
    rt.pointer_move(x + 40.0, y);
    rt.frame(FRAME);
    rt.pointer_up(x + 40.0, y);
    rt.frame(FRAME);
    let state = rt.state.feature::<TestState>();
    assert_eq!(state.value.as_ref().unwrap().get(), 0.9);
    assert_eq!(state.commits, vec![0.9]);
    assert!(state.changes.contains(&0.5));
    rt.pointer_down(x, y);
    rt.frame(FRAME);
    rt.pointer_move(x - 60.0, y);
    rt.frame(FRAME);
    rt.pointer_up(x - 60.0, y);
    rt.frame(FRAME);
    assert_eq!(rt.state.feature::<TestState>().value.as_ref().unwrap().get(), 0.0);
}

fn volume_view(ui: &Ui, _: &mut Cx<Ui>) -> El {
    let state = ui.feature::<TestState>();
    let slider = DragSlider::new("test-slider", state.value.as_ref().unwrap()).kind(SliderKind::Volume).width(100.0);
    col().padding(20.0).child(slider.stretch(&state.stretch).visuals(&state.visuals).build())
}

#[test]
fn a_volume_bar_pulled_past_an_end_takes_the_speaker_along() {
    let mut rt = runtime(volume_view);
    rt.frame(FRAME);
    let (x, y) = rt.find("test-slider").unwrap();
    let speaker = |rt: &Runtime<Ui>| {
        let stretch = &rt.state.feature::<TestState>().stretch;
        (stretch.push.get()[0], stretch.swell.get())
    };
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_move(x + 150.0, y);
    rt.frame(FRAME);
    let (push, swell) = speaker(&rt);
    assert!(push == 0.0 && swell > 1.05 && swell < 1.12, "loud end: {push} {swell}");
    rt.pointer_move(x - 150.0, y);
    rt.frame(FRAME);
    let (push, swell) = speaker(&rt);
    assert!(push < -5.0 && push > -10.0 && swell == 1.0, "quiet end: {push} {swell}");
    rt.pointer_up(x - 150.0, y);
    rt.frame(FRAME);
    assert_eq!(speaker(&rt), (0.0, 1.0), "the speaker goes home with the bar");
}

fn menu_spec() -> MenuSpec {
    MenuSpec::new()
        .item(MenuItem::new("First").on_select(|ui, _| ui.feature_mut::<TestState>().menu_choice = Some(0)))
        .item(MenuItem::new("Second").on_select(|ui, _| ui.feature_mut::<TestState>().menu_choice = Some(1)))
        .separator()
        .item(MenuItem::new("Third").on_select(|ui, _| ui.feature_mut::<TestState>().menu_choice = Some(2)))
}

fn with_overlays(ui: &Ui, cx: &mut Cx<Ui>, page: El) -> El {
    let mut root = el().key("test-window").size(SIZE.0, SIZE.1).child(page);
    for overlay in &ui.hooks.overlays {
        if let Some(layer) = overlay(ui, cx) {
            root = root.child(layer);
        }
    }
    root
}

fn menu_view(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    with_overlays(ui, cx, col().padding(12.0).child(menu_button("trigger", "Actions", menu_spec())))
}

fn open_test_menu(rt: &mut Runtime<Ui>) {
    rt.update(|ui, tx| {
        open_menu(ui, "trigger", menu_spec());
        tx.focus_when_shown("menu-trigger-0", false);
    });
    rt.frame(FRAME);
    assert!(rt.state.feature::<WidgetsState>().is_open("trigger"));
}

#[test]
fn menu_arrows_enter_and_escape_match_menu_semantics() {
    let mut rt = runtime(menu_view);
    let focused = |rt: &Runtime<Ui>| rt.elements().into_iter().find(|e| e.focused).and_then(|e| e.label);
    open_test_menu(&mut rt);
    assert_eq!(focused(&rt).as_deref(), Some("First"));
    rt.key(key(Key::Down));
    rt.frame(FRAME);
    assert!(rt.state.feature::<WidgetsState>().is_open("trigger"), "ArrowDown moves without activating");
    assert_eq!(rt.state.feature::<TestState>().menu_choice, None);
    assert_eq!(focused(&rt).as_deref(), Some("Second"), "ArrowDown moves to the next item");
    rt.key(key(Key::End));
    rt.frame(FRAME);
    assert_eq!(focused(&rt).as_deref(), Some("Third"), "End goes to the last item");
    rt.key(key(Key::Home));
    rt.frame(FRAME);
    assert_eq!(focused(&rt).as_deref(), Some("First"), "Home goes to the first item");
    rt.key(key(Key::Up));
    rt.frame(FRAME);
    assert_eq!(focused(&rt).as_deref(), Some("Third"), "Up wraps to the last item");
    rt.key(key(Key::Down));
    rt.frame(FRAME);
    assert_eq!(focused(&rt).as_deref(), Some("First"), "Down wraps to the first item");
    rt.key(key(Key::Down));
    rt.key(key(Key::Enter));
    rt.frame(FRAME);
    assert_eq!(rt.state.feature::<TestState>().menu_choice, Some(1));
    assert!(!rt.state.feature::<WidgetsState>().is_open("trigger"), "activation closes the menu");

    open_test_menu(&mut rt);
    rt.key(key(Key::Escape));
    rt.frame(FRAME);
    assert!(!rt.state.feature::<WidgetsState>().is_open("trigger"), "Escape dismisses");
}

fn idle_view(ui: &Ui, _: &mut Cx<Ui>) -> El {
    col().padding(12.0).child(icon_button(ui, "idle-button", cadence_widgets::Icon::Play, "Play", false, false, |_, _| {}))
}

#[test]
fn an_idle_widget_tree_produces_no_frames() {
    let mut rt = runtime(idle_view);
    assert!(!rt.frame(FRAME), "the frame after the settled initial frame redraws nothing");
    assert_eq!(rt.wake_deadline(), None);
}

#[test]
fn outside_press_dismisses_a_menu_without_running_items() {
    let mut rt = runtime(menu_view);
    open_test_menu(&mut rt);
    rt.pointer_down(330.0, 220.0);
    rt.pointer_up(330.0, 220.0);
    rt.frame(FRAME);
    assert!(!rt.state.feature::<WidgetsState>().is_open("trigger"));
    assert_eq!(rt.state.feature::<TestState>().menu_choice, None);
}

fn card_view(ui: &Ui, _: &mut Cx<Ui>) -> El {
    col().padding(20.0).child(square_card(
        ui,
        168.0,
        "card",
        None,
        "Signal Atlas",
        "Cadence Test Ensemble",
        CardActions::open("Open Signal Atlas by Cadence Test Ensemble", |ui, _| ui.feature_mut::<TestState>().opens += 1)
            .play(|ui, _| ui.feature_mut::<TestState>().plays += 1),
    ))
}

#[test]
fn the_card_play_disc_takes_pointer_presses_above_the_open_card() {
    let mut rt = runtime(card_view);
    rt.frame(FRAME);
    let play = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("card-play-button")).expect("the play disc");
    let (x, y) = (play.rect[0] + play.rect[2] / 2.0, play.rect[1] + play.rect[3] / 2.0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.frame(FRAME);
    rt.pointer_up(x, y);
    rt.frame(FRAME);
    assert_eq!((rt.state.feature::<TestState>().plays, rt.state.feature::<TestState>().opens), (1, 0));
}

fn untagged_track() -> Arc<TrackRef> {
    Arc::new(TrackRef {
        id: "local:untagged".into(),
        route: RouteId::Local,
        provider: ProviderId::Local,
        title: "10 - Track 043".into(),
        artists: Vec::new(),
        album: None,
        duration_ms: 2_000.0,
        track_number: None,
        disc_number: None,
        year: None,
        genre: None,
        artwork: None,
        source: TrackSource::File { path: "/tmp/untagged.flac".into(), format: Some("flac".into()) },
        replay_gain_db: None,
        lyrics: None,
        lyrics_offset_ms: None,
        availability: Availability::Available,
        availability_detail: None,
    })
}

fn track_row_view(ui: &Ui, _: &mut Cx<Ui>) -> El {
    col().w_full().child(TrackRow::new(untagged_track(), 0).variant(cadence_widgets::TrackRowVariant::List).build(ui))
}

#[test]
fn an_untagged_track_row_says_unknown_artist() {
    let mut rt = runtime(track_row_view);
    rt.frame(FRAME);
    let texts: Vec<String> = rt.elements().into_iter().filter_map(|e| e.text).collect();
    assert!(texts.iter().any(|t| t == "Unknown Artist"), "the artist column falls back like artistsLine(): {texts:?}");
    let labels: Vec<String> = rt.elements().into_iter().filter_map(|e| e.label).collect();
    assert!(labels.iter().any(|l| l == "Play 10 - Track 043 by Unknown Artist"), "the play label: {labels:?}");
}

fn beacon_track() -> Arc<TrackRef> {
    let mut track = (*untagged_track()).clone();
    track.title = "Beacon".into();
    track.artists = vec![cadence_protocol::ArtistRef { name: "Cadence Test Ensemble".into(), provider_id: None }];
    Arc::new(track)
}

fn favourited_row_view(ui: &Ui, _: &mut Cx<Ui>) -> El {
    col().w_full().child(TrackRow::new(beacon_track(), 0).variant(cadence_widgets::TrackRowVariant::List).favorite(true).build(ui))
}

#[test]
fn a_favourite_star_stands_in_the_left_margin() {
    let mut rt = runtime(favourited_row_view);
    rt.set_viewport((1280.0, 800.0), 1.0);
    rt.frame(FRAME);
    let title = rt.elements().into_iter().find(|e| e.text.as_deref() == Some("Beacon")).expect("the title");
    let star = rt.elements().into_iter().find(|e| e.role == "icon" && (e.rect[2] - 15.0).abs() < 1.0).expect("the star");
    assert!(
        title.rect[2] < 100.0,
        "a short title hugs its text instead of filling the column: title={:?} star={:?}",
        title.rect,
        star.rect
    );
    assert!(
        star.rect[0] >= 0.0 && star.rect[0] + star.rect[2] <= 28.0 && star.rect[0] < title.rect[0],
        "the star fits in the left gutter: title={:?} star={:?}",
        title.rect,
        star.rect
    );
}

fn rose() -> rune::Color {
    rune::oklch(0.66, 0.21, 12.0)
}

fn rose_row_view(ui: &Ui, _: &mut Cx<Ui>) -> El {
    col().w_full().child(
        TrackRow::new(beacon_track(), 0)
            .variant(cadence_widgets::TrackRowVariant::List)
            .favorite(true)
            .current(true, false)
            .light([rose(); 3])
            .build(ui),
    )
}

#[test]
fn a_row_is_lit_by_its_page_instead_of_the_room() {
    let mut rt = runtime(rose_row_view);
    rt.set_viewport((1280.0, 800.0), 1.0);
    rt.frame(FRAME);
    let star = rt.elements().into_iter().find(|e| e.role == "icon" && (e.rect[2] - 15.0).abs() < 1.0).expect("the star");
    let star_color = star.text_color.or(star.effective_fill).unwrap_or(star.fill);
    assert_eq!(star_color, rose(), "the favourite star takes the page's light (Favourites rose, an album's cover)");
}
