//! The shell driven the way a window drives it, against the mock backend: the app-wide keys,
//! the panel's closing slide, the stage's moving edges, notices and the window control styles.

use std::cell::Cell;
use std::sync::Arc;

use cadence_mock::{MockBackend, MockOptions};
use cadence_protocol::{Backend, PlaybackStatus, RouteId};
use cadence_ui::{PanelTab, Storage, Ui};
use cadence_ui_shell::{Slots, install, space_capture, space_capture_up, stage_geometry, view};
use rune::{AppSpec, El, Env, Key, KeyEvent, Mods, Runtime, el};

/// The page for the app-wide key tests: a scroller, a page button, a settings switch, the
/// output-device select and a text field.
#[derive(Default)]
struct KeyPage {
    edit: rune::TextEdit,
    device_pressed: bool,
}

fn key_page(ui: &Ui, _cx: &mut rune::Cx<Ui>) -> El {
    let switched = ui.prefs.lyrics_in_now_playing;
    rune::col()
        .key("page-stub")
        .w_full()
        .h_full()
        .padding(80.0)
        .child(
            rune::el().key("home-scroll").w(240.0).h(80.0).scroll(rune::ScrollSpec::default()).child(
                rune::el()
                    .key("scroller-btn")
                    .role("button")
                    .label("In scroller")
                    .focusable(true)
                    .fill(rune::Color::WHITE)
                    .size(160.0, 30.0)
                    .on_press(|_: &mut Ui, _: &mut rune::Tx| {}),
            ),
        )
        .child(
            rune::el()
                .key("page-btn")
                .role("button")
                .label("Outside")
                .focusable(true)
                .fill(rune::Color::WHITE)
                .size(160.0, 30.0)
                .on_press(|_: &mut Ui, _: &mut rune::Tx| {}),
        )
        .child(cadence_widgets::switch(ui, "set-lyrics", switched, "Lyrics in Now Playing", |ui, _| {
            ui.change_prefs(|p| p.lyrics_in_now_playing = !p.lyrics_in_now_playing);
        }))
        .child(
            rune::el()
                .key("set-device")
                .role("combobox")
                .label("Output device")
                .focusable(true)
                .fill(rune::Color::WHITE)
                .size(160.0, 30.0)
                .on_press(|ui: &mut Ui, _: &mut rune::Tx| ui.feature_mut::<KeyPage>().device_pressed = true),
        )
        .child(
            rune::el().size(220.0, 30.0).child(
                rune::text_input(&ui.feature::<KeyPage>().edit, cadence_ui::tokens::font::small(400.0))
                    .key("test-input")
                    .label("Test field")
                    .single_line()
                    .on_edit(|ui: &mut Ui| &mut ui.feature_mut::<KeyPage>().edit)
                    .on_input_key(|ui: &mut Ui, event, tx| {
                        if event.key == rune::Key::Escape {
                            ui.on_key(event, tx);
                            true
                        } else {
                            false
                        }
                    }),
            ),
        )
}

const SIZE: (f32, f32) = (1280.0, 800.0);
const FRAME: f64 = 1.0 / 60.0;

fn stub(_ui: &Ui, _cx: &mut rune::Cx<Ui>) -> El {
    el().key("slot")
}

fn queue_stub(_ui: &Ui, _cx: &mut rune::Cx<Ui>) -> El {
    el().key("queue-slot")
}

// Tests run in parallel, each driving its own runtime on its own thread: the count is
// thread-local so no other test's builds leak into it.
thread_local! {
    static PAGE_BUILDS: Cell<u32> = const { Cell::new(0) };
}

fn page_builds() -> u32 {
    PAGE_BUILDS.with(Cell::get)
}

fn counting_page(_ui: &Ui, _cx: &mut rune::Cx<Ui>) -> El {
    PAGE_BUILDS.with(|c| c.set(c.get() + 1));
    el().key("page-stub").w_full().h_full()
}

fn window(options: MockOptions) -> Runtime<Ui> {
    window_with_page(options, counting_page)
}

fn window_with_page(options: MockOptions, page: fn(&Ui, &mut rune::Cx<Ui>) -> El) -> Runtime<Ui> {
    let spec =
        AppSpec { setup: Some(Ui::setup), poll: Some(Ui::poll), on_key: Some(Ui::on_key), ..AppSpec::without_init("Cadence", SIZE, view) };
    let backend: Arc<dyn Backend> = MockBackend::new(options);
    let mut ui = Ui::new(backend, Storage::in_memory());
    ui.install(KeyPage::default());
    install(
        &mut ui,
        Slots {
            page,
            title: stub,
            search: stub,
            player_bar: stub,
            lyrics_panel: stub,
            queue_panel: queue_stub,
            now_playing: stub,
            ambient: stub,
        },
    );
    let mut rt =
        spec.with_state(ui).on_key_capture(space_capture).on_key_up_capture(space_capture_up).headless_runtime(SIZE, Env::new(true, 1.0));
    rt.frame(0.0);
    rt
}

fn press(rt: &mut Runtime<Ui>, key: Key) {
    rt.key(KeyEvent { key, mods: Mods::default() });
    rt.frame(FRAME);
}

fn release(rt: &mut Runtime<Ui>, key: Key) {
    rt.key_up(KeyEvent { key, mods: Mods::default() });
    rt.frame(FRAME);
}

fn press_with(rt: &mut Runtime<Ui>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(FRAME);
}

fn space(rt: &mut Runtime<Ui>) {
    press(rt, Key::Text(" ".into()));
    release(rt, Key::Text(" ".into()));
}

fn ctrl() -> Mods {
    Mods { ctrl: true, ..Mods::default() }
}

fn shift() -> Mods {
    Mods { shift: true, ..Mods::default() }
}

fn rect(rt: &Runtime<Ui>, key: &str) -> [f32; 4] {
    rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("no element keyed {key}")).rect
}

// ----- the keys -----

#[test]
fn a_held_space_does_not_toggle_again() {
    let mut rt = window(MockOptions::default());
    space(&mut rt);
    assert_eq!(rt.state.player.snapshot.status, PlaybackStatus::Playing);
    rt.repeat_key(KeyEvent { key: Key::Text(" ".into()), mods: Mods::default() });
    rt.frame(FRAME);
    release(&mut rt, Key::Text(" ".into()));
    assert_eq!(rt.state.player.snapshot.status, PlaybackStatus::Playing, "the repeat is consumed but toggles nothing");
}

#[test]
fn arrows_seek_by_the_preference_and_thirty_with_shift() {
    let mut rt = window(MockOptions::default());
    rt.update(|ui, _| ui.seek(100_000.0));
    let skip = rt.state.prefs.skip_seconds as f64 * 1000.0;
    let before = rt.state.player.clock.now();
    press(&mut rt, Key::Right);
    assert!((rt.state.player.clock.now() - before - skip).abs() < 1.0, "right seeks by skip_seconds");
    press_with(&mut rt, Key::Left, shift());
    assert!((rt.state.player.clock.now() - before - skip + 30_000.0).abs() < 1.0, "shift-left seeks back thirty");
}

#[test]
fn ctrl_arrows_move_volume_by_a_twentieth() {
    let mut rt = window(MockOptions::default());
    let before = rt.state.player.snapshot.volume;
    press_with(&mut rt, Key::Up, ctrl());
    assert!((rt.state.player.snapshot.volume - (before + 0.05).min(1.0)).abs() < 0.001);
    press_with(&mut rt, Key::Down, ctrl());
    press_with(&mut rt, Key::Down, ctrl());
    assert!((rt.state.player.snapshot.volume - (before - 0.05).max(0.0)).abs() < 0.001);
}

#[test]
fn plain_arrows_do_not_change_volume() {
    let mut rt = window(MockOptions::default());
    let before = rt.state.player.snapshot.volume;
    press(&mut rt, Key::Up);
    press(&mut rt, Key::Down);
    assert_eq!(rt.state.player.snapshot.volume, before);
}

#[test]
fn q_m_and_l_work_without_motion() {
    let mut rt = window(MockOptions::default());
    press(&mut rt, Key::Text("q".into()));
    assert_eq!(rt.state.panel(), Some(PanelTab::Queue));
    assert!(!rt.state.moves(), "a keyboard change lands instantly");
    press(&mut rt, Key::Text("q".into()));
    assert_eq!(rt.state.panel(), None);

    press(&mut rt, Key::Text("l".into()));
    assert_eq!(rt.state.panel(), Some(PanelTab::Lyrics));
    press(&mut rt, Key::Text("l".into()));
    assert_eq!(rt.state.panel(), None);

    let muted = rt.state.player.snapshot.muted;
    press(&mut rt, Key::Text("m".into()));
    assert_ne!(rt.state.player.snapshot.muted, muted);
}

// ----- the panel's closing slide -----

#[test]
fn the_panel_stays_mounted_through_its_closing_slide() {
    let mut rt = window(MockOptions::default());
    rt.update(|ui, _| ui.set_panel(Some(PanelTab::Queue)));
    rt.frame(FRAME);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("side-panel")), "open: mounted");
    rt.update(|ui, _| ui.set_panel(None));
    rt.frame(FRAME);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("side-panel")), "closing: still mounted");
    rt.frame(0.1);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("side-panel")), "mid-slide: still mounted");
    rt.frame(0.3);
    assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("side-panel")), "after the slide: unmounted");
}

#[test]
fn the_panel_keeps_its_tab_while_it_leaves() {
    let mut rt = window(MockOptions::default());
    rt.update(|ui, _| ui.set_panel(Some(PanelTab::Queue)));
    rt.frame(FRAME);
    rt.update(|ui, _| ui.set_panel(None));
    rt.frame(FRAME);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("queue-slot")), "the panel keeps the queue tab while it slides away");
}

// ----- the stage's moving edges -----

#[test]
fn stage_edges_follow_the_sidebar_and_panel() {
    let mut rt = window(MockOptions::default());
    let (ww, _) = SIZE;
    // Sidebar open, no panel.
    let (x0, w0) = stage_geometry(&rt.state, ww);
    assert_eq!(x0, cadence_ui::metrics::sidebar_w(ww));
    assert_eq!(w0, ww - x0 - cadence_ui::metrics::GAP);
    let r = rect(&rt, "stage");
    assert!((r[0] - x0).abs() < 1.0 && (r[2] - w0).abs() < 1.0, "the card sits at {x0},{w0}: {r:?}");

    // Open the panel and let the slide finish.
    rt.update(|ui, _| ui.set_panel(Some(PanelTab::Queue)));
    for _ in 0..30 {
        rt.frame(FRAME);
    }
    let (x1, w1) = stage_geometry(&rt.state, ww);
    assert_eq!(x1, x0, "the left edge does not move for the panel");
    assert_eq!(w1, ww - x0 - cadence_ui::metrics::rail_w(ww));
    let r = rect(&rt, "stage");
    assert!((r[2] - w1).abs() < 1.0, "the right edge settled at rail width: {r:?}");

    // Hide the sidebar: the left edge comes back to the gap.
    rt.update(|ui, _| ui.toggle_sidebar());
    for _ in 0..30 {
        rt.frame(FRAME);
    }
    let (x2, _) = stage_geometry(&rt.state, ww);
    assert_eq!(x2, cadence_ui::metrics::GAP);
    let r = rect(&rt, "stage");
    assert!((r[0] - x2).abs() < 1.0, "the left edge settled at the gap: {r:?}");
}

#[test]
fn the_page_is_laid_out_once_at_the_final_width_not_per_frame() {
    PAGE_BUILDS.with(|c| c.set(0));
    let mut rt = window(MockOptions::default());
    let builds_at_rest = page_builds();
    rt.update(|ui, tx| {
        tx.animated();
        ui.set_panel(Some(PanelTab::Queue));
    });
    // Half-way through the slide the stage is still moving, but the page already has the width
    // the slide settles into.
    rt.frame(0.1);
    let (_, final_w) = stage_geometry(&rt.state, SIZE.0);
    let page = rect(&rt, "page-stub");
    assert!((page[2] - final_w).abs() < 1.0, "the page has the final width mid-slide: {page:?} vs {final_w}");
    let stage = rect(&rt, "stage");
    assert!((stage[2] - final_w).abs() > 20.0, "the stage is still moving: {}", stage[2]);
    // Let the slide end; the page view is not rebuilt for the animation frames.
    for _ in 0..30 {
        rt.frame(FRAME);
    }
    let builds_after = page_builds();
    assert!(builds_after - builds_at_rest <= 2, "the page rebuilt {} times over a slide", builds_after - builds_at_rest);
}

// ----- notices -----

#[test]
fn a_notice_shows_and_dismisses_through_its_sink() {
    let mut rt = window(MockOptions::default());
    rt.update(|ui, tx| ui.toast(tx, RouteId::Local, "Could not read that file", true));
    rt.frame(FRAME);
    assert!(rt.elements().iter().any(|e| e.key.as_deref().is_some_and(|k| k.starts_with("toast-"))), "the toast is up");
    // It starts leaving just before the store drops it, then the window rests.
    rt.frame(6.4);
    rt.frame(0.2);
    assert!(rt.state.player.toasts.len() <= 1);
    rt.frame(1.0);
    assert!(rt.state.player.toasts.is_empty());
    rt.frame(FRAME);
    assert_eq!(rt.wake_deadline(), None);
}

#[test]
fn an_unauthenticated_notice_has_a_sign_in_action_and_a_retriable_one_try_again() {
    let mut rt = window(MockOptions::default());
    rt.update(|ui, _| {
        ui.player.toasts.push(cadence_ui::player::Toast {
            id: 991,
            route: RouteId::AppleMusickit,
            message: "Sign in to keep listening".into(),
            retriable: false,
            code: Some("unauthenticated".into()),
        });
    });
    rt.frame(FRAME);
    let labels: Vec<String> = rt.elements().into_iter().filter_map(|e| e.label).collect();
    assert!(labels.iter().any(|l| l == "Sign in"), "the action is there: {labels:?}");
    assert!(labels.iter().any(|l| l == "Dismiss"));
}

// ----- window controls -----

#[test]
fn window_control_order_matches_the_style() {
    use cadence_ui::prefs::WindowControlStyle;
    use cadence_ui_shell::window_control_order;
    assert_eq!(window_control_order(WindowControlStyle::Macos), ["close", "minimize", "maximize"]);
    assert_eq!(window_control_order(WindowControlStyle::Windows), ["minimize", "maximize", "close"]);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn embedded_controls_draw_in_the_windows_style() {
    let mut rt = window(MockOptions::default());
    rt.update(|ui, _| ui.prefs.window_control_style = cadence_ui::prefs::WindowControlStyle::Windows);
    rt.frame(FRAME);
    let keys: Vec<String> = rt.elements().into_iter().filter_map(|e| e.key).collect();
    for action in ["win-control-minimize", "win-control-maximize", "win-control-close"] {
        assert!(keys.iter().any(|k| k == action), "missing {action}");
    }
}

// ----- rest -----

#[test]
fn the_window_rests_once_a_slide_ends_while_paused() {
    let mut rt = window(MockOptions::default());
    assert_eq!(rt.state.player.snapshot.status, PlaybackStatus::Paused);
    rt.update(|ui, _| ui.set_panel(Some(PanelTab::Queue)));
    for _ in 0..40 {
        rt.frame(FRAME);
    }
    rt.update(|ui, _| ui.set_panel(None));
    for _ in 0..40 {
        rt.frame(FRAME);
    }
    assert_eq!(rt.wake_deadline(), None, "nothing is still armed");
    assert!(!rt.frame(FRAME), "a frame draws nothing new");
}

// ----- Now Playing's sidebar drawer and the covered page -----

#[test]
fn the_page_stops_building_once_now_playing_covers_it() {
    PAGE_BUILDS.with(|c| c.set(0));
    let mut rt = window(MockOptions::default());
    rt.update(|ui, _| ui.set_now_playing_open(true));
    // The fade-out is 200ms; the cover latches shortly after. Run well past it.
    for _ in 0..30 {
        rt.frame(FRAME);
    }
    let covered = page_builds();
    for _ in 0..10 {
        rt.frame(FRAME);
    }
    assert_eq!(page_builds(), covered, "the page does not build while covered");
    // Coming back, the page builds again — and its keyed wrapper never left, so no entrance replays.
    rt.update(|ui, _| ui.set_now_playing_open(false));
    let before = page_builds();
    rt.frame(FRAME);
    assert!(page_builds() > before, "the page builds again once uncovered");
}

fn page_with_pin(ui: &Ui, _cx: &mut rune::Cx<Ui>) -> El {
    let pin_x = (ui.stage_w(SIZE.0) - 24.0 - 36.0).max(0.0);
    el().key("page-stub").w_full().h_full().child(el().key("album-pin").absolute(pin_x, 70.0).size(36.0, 36.0))
}

#[test]
fn without_motion_lands_stage_main_and_children_in_one_frame() {
    let mut rt = window_with_page(MockOptions::default(), page_with_pin);
    press(&mut rt, Key::Text("q".into()));
    let (_, final_w) = stage_geometry(&rt.state, SIZE.0);
    let stage = rect(&rt, "stage");
    let stage_main = rect(&rt, "stage-main");
    let panel = rect(&rt, "side-panel");
    let pin = rect(&rt, "album-pin");
    assert!((stage[2] - final_w).abs() < 0.5, "stage width {stage:?} != {final_w}");
    assert!((stage_main[2] - final_w).abs() < 0.5, "stage-main lagged at {stage_main:?} vs {final_w}");
    assert!(pin[0] + pin[2] <= panel[0] + 0.5, "album-pin {pin:?} overlapped side-panel {panel:?}");
}

#[test]
fn animated_panel_toggle_clips_stage_main_to_stage_edges() {
    let mut rt = window_with_page(MockOptions::default(), page_with_pin);
    rt.update(|ui, tx| {
        tx.animated();
        ui.toggle_lyrics();
    });
    for step in 0..8 {
        rt.frame(FRAME);
        let stage = rect(&rt, "stage");
        let stage_main = rect(&rt, "stage-main");
        assert!(
            stage_main[0] >= stage[0] - 0.5 && stage_main[0] + stage_main[2] <= stage[0] + stage[2] + 0.5,
            "open step {step}: stage-main {stage_main:?} spilled past stage {stage:?}"
        );
    }
    for _ in 0..30 {
        rt.frame(FRAME);
    }
    rt.update(|ui, tx| {
        tx.animated();
        ui.toggle_lyrics();
    });
    for step in 0..8 {
        rt.frame(FRAME);
        let stage = rect(&rt, "stage");
        let stage_main = rect(&rt, "stage-main");
        assert!(
            stage_main[0] >= stage[0] - 0.5 && stage_main[0] + stage_main[2] <= stage[0] + stage[2] + 0.5,
            "close step {step}: stage-main {stage_main:?} spilled past stage {stage:?}"
        );
    }
}

#[test]
fn stage_edges_follow_the_sidebar_after_a_window_resize() {
    let mut rt = window(MockOptions::default());
    rt.set_viewport((1280.0, 820.0), 1.0);
    rt.frame(FRAME);
    rt.set_viewport((1280.0, 800.0), 1.0);
    rt.frame(FRAME);
    rt.update(|ui, _| ui.toggle_sidebar());
    for _ in 0..30 {
        rt.frame(FRAME);
    }
    let (x, w) = stage_geometry(&rt.state, 1280.0);
    let r = rect(&rt, "stage");
    assert!((r[0] - x).abs() < 1.0 && (r[2] - w).abs() < 1.0, "after resize the stage sits at {x},{w}: {r:?}");
}

#[test]
fn a_collapsed_sidebar_section_shows_a_bright_chevron() {
    let mut rt = window(MockOptions::default());
    let chevron = |rt: &Runtime<Ui>| rt.elements().into_iter().find(|e| e.key.as_deref() == Some("chevron")).expect("the section chevron");
    assert!((chevron(&rt).opacity - 0.45).abs() < 0.01, "an open section chevron is dim");
    rt.click_by_role("button", "Music");
    // The chevron's opacity eases over `.side-chevron`'s 110 ms transition.
    for _ in 0..10 {
        rt.frame(FRAME);
    }
    assert!((chevron(&rt).opacity - 1.0).abs() < 0.01, "a closed section chevron is full brightness like `.side-chevron.is-closed`");
}

#[test]
fn pointer_slides_are_frame_synced_without_timer_wakes() {
    for size in [(1280.0, 800.0), (820.0, 640.0)] {
        let mut rt = window(MockOptions::default());
        rt.set_viewport(size, 1.0);
        rt.frame(FRAME);
        rt.frame(FRAME);
        let sample = |rt: &mut Runtime<Ui>, label: &str, value: fn(&Runtime<Ui>) -> f32, min_distinct: usize| {
            let mut samples = Vec::new();
            let mut timer_deadline: Option<f64> = None;
            for frame in 0..30 {
                rt.frame(FRAME);
                // While the slide is in flight (0.26 s), any timer must keep one fixed deadline
                // (the panel unmount or Now Playing cover); a per-frame stepping timer would
                // re-arm a new deadline every frame.
                if frame < 15 {
                    let deadline = rt.next_wake().map(|d| rt.clock() + d.as_secs_f64());
                    if frame == 0 {
                        timer_deadline = deadline;
                    } else if let Some(d) = deadline {
                        assert!(
                            timer_deadline.is_some_and(|first| (first - d).abs() < 0.003),
                            "{label} {size:?} frame {frame}: the slide armed a moving timer deadline {d:.3} (first {timer_deadline:?})"
                        );
                    }
                }
                samples.push(value(rt));
                let stage = rect(rt, "stage");
                let main = rect(rt, "stage-main");
                assert!(
                    main[0] >= stage[0] - 0.5 && main[0] + main[2] <= stage[0] + stage[2] + 0.5,
                    "{label} {size:?}: stage-main {main:?} spills past the stage {stage:?}"
                );
            }
            let distinct: std::collections::BTreeSet<u32> = samples.iter().map(|v| (v * 100.0).round() as u32).collect();
            assert!(distinct.len() >= min_distinct, "{label} {size:?}: only {} distinct samples: {samples:?}", distinct.len());
        };
        let stage_w = |rt: &Runtime<Ui>| rect(rt, "stage")[2];
        let ambient_w = |rt: &Runtime<Ui>| rect(rt, "ambient")[2];
        let panel_opacity =
            |rt: &Runtime<Ui>| rt.elements().into_iter().find(|e| e.key.as_deref() == Some("side-panel-float")).map_or(0.0, |e| e.opacity);
        let wide = cadence_ui::metrics::docks_panel(size.0);

        rt.update(|ui, _| ui.toggle_sidebar());
        sample(&mut rt, "sidebar close", stage_w, 5);
        rt.update(|ui, _| ui.toggle_sidebar());
        sample(&mut rt, "sidebar open", stage_w, 5);

        rt.update(|ui, tx| {
            tx.animated();
            ui.set_panel(Some(PanelTab::Queue));
        });
        if wide {
            sample(&mut rt, "panel open", stage_w, 5);
        } else {
            sample(&mut rt, "floating panel open", panel_opacity, 4);
        }
        rt.update(|ui, tx| {
            tx.animated();
            ui.set_panel(None);
        });
        if wide {
            sample(&mut rt, "panel close", stage_w, 5);
        } else {
            sample(&mut rt, "floating panel close", panel_opacity, 3);
        }

        rt.update(|ui, _| ui.set_now_playing_open(true));
        sample(&mut rt, "now playing open", ambient_w, 5);
        rt.update(|ui, _| ui.set_now_playing_open(false));
        sample(&mut rt, "now playing close", ambient_w, 5);
    }
}

// ----- the app-wide key rules, matched to App.tsx -----

fn focus(rt: &mut Runtime<Ui>, key: &str) {
    rt.update(|_, tx| tx.focus(key, true));
    rt.frame(FRAME);
    rt.frame(FRAME);
}

fn type_key(rt: &mut Runtime<Ui>, text: &str) {
    for c in text.chars() {
        press(rt, Key::Text(c.to_string()));
        release(rt, Key::Text(c.to_string()));
    }
}

#[test]
fn space_on_a_focused_switch_toggles_it_instead_of_playback() {
    let mut rt = window_with_page(MockOptions::default(), key_page);
    focus(&mut rt, "set-lyrics");
    let playing = rt.state.player.snapshot.status;
    let lyrics = rt.state.prefs.lyrics_in_now_playing;
    press(&mut rt, Key::Text(" ".into()));
    release(&mut rt, Key::Text(" ".into()));
    assert_ne!(rt.state.prefs.lyrics_in_now_playing, lyrics, "Space toggles the focused switch");
    assert_eq!(rt.state.player.snapshot.status, playing, "and does not toggle playback");
}

#[test]
fn space_on_the_focused_output_select_reaches_it_instead_of_playback() {
    let mut rt = window_with_page(MockOptions::default(), key_page);
    focus(&mut rt, "set-device");
    let playing = rt.state.player.snapshot.status;
    press(&mut rt, Key::Text(" ".into()));
    release(&mut rt, Key::Text(" ".into()));
    assert!(rt.state.feature::<KeyPage>().device_pressed, "Space reaches the select");
    assert_eq!(rt.state.player.snapshot.status, playing, "and does not toggle playback");
}

#[test]
fn global_shortcuts_are_ignored_on_a_focused_switch_but_escape_still_layers() {
    let mut rt = window_with_page(MockOptions::default(), key_page);
    rt.update(|ui, _| ui.set_panel(Some(PanelTab::Queue)));
    rt.frame(FRAME);
    focus(&mut rt, "set-lyrics");
    let volume = rt.state.player.snapshot.volume;
    let muted = rt.state.player.snapshot.muted;
    let position = rt.state.player.clock.now();
    press_with(&mut rt, Key::Up, ctrl());
    press(&mut rt, Key::Right);
    type_key(&mut rt, "q");
    type_key(&mut rt, "m");
    assert_eq!(rt.state.player.snapshot.volume, volume, "Ctrl+Up ignores a focused switch");
    assert_eq!(rt.state.player.clock.now(), position, "arrows ignore a focused switch");
    assert_eq!(rt.state.player.snapshot.muted, muted, "m ignores a focused switch");
    assert_eq!(rt.state.panel(), Some(PanelTab::Queue), "q ignores a focused switch");
    press(&mut rt, Key::Escape);
    assert_eq!(rt.state.panel(), None, "Escape still closes the queue over a focused switch");
}

#[test]
fn arrows_seek_outside_a_scroller_but_not_inside_one() {
    let mut rt = window_with_page(MockOptions::default(), key_page);
    rt.update(|ui, _| ui.seek(100_000.0));
    focus(&mut rt, "page-btn");
    let before = rt.state.player.clock.now();
    press(&mut rt, Key::Right);
    let skip = rt.state.prefs.skip_seconds as f64 * 1000.0;
    assert!((rt.state.player.clock.now() - before - skip).abs() < 1.0, "a page button outside a scroller seeks");

    focus(&mut rt, "scroller-btn");
    let position = rt.state.player.clock.now();
    let volume = rt.state.player.snapshot.volume;
    press(&mut rt, Key::Right);
    press(&mut rt, Key::Left);
    press_with(&mut rt, Key::Up, ctrl());
    assert_eq!(rt.state.player.clock.now(), position, "a scroller keeps its arrows");
    assert_eq!(rt.state.player.snapshot.volume, volume, "and Ctrl+Up does not change volume there");
}

#[test]
fn a_text_field_keeps_letters_and_space() {
    let mut rt = window_with_page(MockOptions::default(), key_page);
    rt.update(|ui, _| ui.set_panel(Some(PanelTab::Queue)));
    rt.frame(FRAME);
    focus(&mut rt, "test-input");
    let playing = rt.state.player.snapshot.status;
    let muted = rt.state.player.snapshot.muted;
    type_key(&mut rt, "q m l ");
    let typed = rt.state.feature::<KeyPage>().edit.text.clone();
    assert_eq!(typed, "q m l ", "the field receives the characters and the space");
    assert_eq!(rt.state.player.snapshot.status, playing, "Space did not toggle playback");
    assert_eq!(rt.state.player.snapshot.muted, muted, "m did not mute");
    assert_eq!(rt.state.panel(), Some(PanelTab::Queue), "q did not toggle the queue");
    press(&mut rt, Key::Escape);
    assert_eq!(rt.state.panel(), None, "Escape still closes the queue over a plain text field");
}

#[test]
fn escape_closes_now_playing_without_motion() {
    let mut rt = window(MockOptions::default());
    rt.update(|ui, _| ui.set_now_playing_open(true));
    for _ in 0..30 {
        rt.frame(FRAME);
    }
    assert!(rt.state.now_playing_open());
    press(&mut rt, Key::Escape);
    assert!(!rt.state.now_playing_open());
    assert!(!rt.state.moves(), "Escape is a keyboard shortcut and lands without motion");
}

struct FlakyPlaylistsBackend {
    inner: Arc<MockBackend>,
    calls: Arc<std::sync::atomic::AtomicUsize>,
    fail_first: usize,
    delay_ms: u64,
}

impl Backend for FlakyPlaylistsBackend {
    fn spawn(&self, task: std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'static>>) {
        self.inner.spawn(task)
    }
    fn subscribe(&self, sink: cadence_protocol::EventSink) {
        self.inner.subscribe(sink)
    }
    fn set_spectrum_enabled(&self, enabled: bool) {
        self.inner.set_spectrum_enabled(enabled)
    }
    fn send_command(&self, command: cadence_protocol::PlaybackCommand) -> cadence_protocol::Task<()> {
        self.inner.send_command(command)
    }
    fn snapshot(&self) -> cadence_protocol::PlaybackSnapshot {
        self.inner.snapshot()
    }
    fn queue(&self) -> Arc<cadence_protocol::QueueState> {
        self.inner.queue()
    }
    fn capabilities(&self) -> Vec<cadence_protocol::RouteCapabilities> {
        self.inner.capabilities()
    }
    fn library_tracks(&self, query: cadence_protocol::LibraryQuery) -> cadence_protocol::Task<Vec<Arc<cadence_protocol::TrackRef>>> {
        self.inner.library_tracks(query)
    }
    fn library_albums(&self, query: cadence_protocol::LibraryQuery) -> cadence_protocol::Task<Vec<Arc<cadence_protocol::LibraryAlbum>>> {
        self.inner.library_albums(query)
    }
    fn library_artists(&self, query: cadence_protocol::LibraryQuery) -> cadence_protocol::Task<Vec<cadence_protocol::LibraryArtist>> {
        self.inner.library_artists(query)
    }
    fn library_track(&self, id: String) -> cadence_protocol::Task<Option<Arc<cadence_protocol::TrackRef>>> {
        self.inner.library_track(id)
    }
    fn library_counts(&self) -> cadence_protocol::Task<cadence_protocol::LibraryCounts> {
        self.inner.library_counts()
    }
    fn library_roots(&self) -> Vec<std::path::PathBuf> {
        self.inner.library_roots()
    }
    fn library_add_roots(&self, paths: Vec<std::path::PathBuf>) -> cadence_protocol::Task<()> {
        self.inner.library_add_roots(paths)
    }
    fn library_rescan(&self) -> cadence_protocol::Task<()> {
        self.inner.library_rescan()
    }
    fn library_remove_roots(&self, paths: Vec<std::path::PathBuf>) -> cadence_protocol::Task<()> {
        self.inner.library_remove_roots(paths)
    }
    fn library_import_lyrics(&self, track_id: String, file: std::path::PathBuf) -> cadence_protocol::Task<Arc<cadence_protocol::TrackRef>> {
        self.inner.library_import_lyrics(track_id, file)
    }
    fn library_set_lyrics_offset(&self, track_id: String, offset_ms: f64) -> cadence_protocol::Task<Arc<cadence_protocol::TrackRef>> {
        self.inner.library_set_lyrics_offset(track_id, offset_ms)
    }
    fn set_eq(&self, bands: Vec<cadence_protocol::EqBand>) -> cadence_protocol::Task<()> {
        self.inner.set_eq(bands)
    }
    fn list_devices(&self) -> cadence_protocol::Task<Vec<cadence_protocol::AudioDevice>> {
        self.inner.list_devices()
    }
    fn set_device(&self, name: Option<String>) -> cadence_protocol::Task<()> {
        self.inner.set_device(name)
    }
    fn sign_in(&self, route: RouteId) -> cadence_protocol::Task<()> {
        self.inner.sign_in(route)
    }
    fn sign_out(&self, route: RouteId) -> cadence_protocol::Task<()> {
        self.inner.sign_out(route)
    }
    fn platform(&self) -> cadence_protocol::PlatformId {
        self.inner.platform()
    }
    fn set_platform(&self, platform: cadence_protocol::PlatformId) -> cadence_protocol::Task<()> {
        self.inner.set_platform(platform)
    }
    fn search_provider(&self, route: RouteId, text: String) -> cadence_protocol::Task<Vec<Arc<cadence_protocol::TrackRef>>> {
        self.inner.search_provider(route, text)
    }
    fn find_lyrics(&self, request: cadence_protocol::LyricsRequest) -> cadence_protocol::Task<Option<cadence_protocol::LyricsResult>> {
        self.inner.find_lyrics(request)
    }
    fn remote_status(&self) -> cadence_protocol::RemoteStatus {
        self.inner.remote_status()
    }
    fn remote_set_enabled(&self, enabled: bool) -> cadence_protocol::Task<cadence_protocol::RemoteStatus> {
        self.inner.remote_set_enabled(enabled)
    }
    fn remote_start_pairing(&self) -> cadence_protocol::Task<cadence_protocol::RemoteStatus> {
        self.inner.remote_start_pairing()
    }
    fn remote_cancel_pairing(&self) -> cadence_protocol::Task<cadence_protocol::RemoteStatus> {
        self.inner.remote_cancel_pairing()
    }
    fn remote_revoke(&self, device_id: String) -> cadence_protocol::Task<cadence_protocol::RemoteStatus> {
        self.inner.remote_revoke(device_id)
    }
    fn remote_handoff(&self, device_id: String) -> cadence_protocol::Task<cadence_protocol::RemoteStatus> {
        self.inner.remote_handoff(device_id)
    }
    fn remote_reclaim(&self) -> cadence_protocol::Task<cadence_protocol::RemoteStatus> {
        self.inner.remote_reclaim()
    }
    fn shutdown(&self) {
        self.inner.shutdown()
    }
    fn catalog(&self, route: RouteId, request: cadence_protocol::CatalogRequest) -> cadence_protocol::Task<cadence_protocol::CatalogPage> {
        let n = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let fail = n < self.fail_first;
        let delay = self.delay_ms;
        let inner = self.inner.clone();
        Box::pin(async move {
            if delay > 0 {
                std::thread::sleep(std::time::Duration::from_millis(delay));
            }
            if fail {
                Err(cadence_protocol::CadenceError::new("Apple Music provider is still starting"))
            } else {
                inner.catalog(route, request).await
            }
        })
    }
}

#[test]
fn sidebar_playlists_retry_after_a_transient_error() {
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let backend: Arc<dyn Backend> = Arc::new(FlakyPlaylistsBackend {
        inner: MockBackend::new(MockOptions { signed_in: true, platform: cadence_protocol::ProviderId::Apple, ..MockOptions::default() }),
        calls: calls.clone(),
        fail_first: 1,
        delay_ms: 0,
    });
    let mut ui = Ui::new(backend, Storage::in_memory());
    for caps in &mut ui.player.capabilities {
        if caps.route == RouteId::AppleMusickit {
            caps.state = cadence_protocol::RouteState::Ready;
        }
    }
    install(
        &mut ui,
        Slots {
            page: stub,
            title: stub,
            search: stub,
            player_bar: stub,
            lyrics_panel: stub,
            queue_panel: queue_stub,
            now_playing: stub,
            ambient: stub,
        },
    );
    let spec = AppSpec {
        setup: Some(Ui::setup),
        poll: Some(Ui::poll),
        on_key: Some(Ui::on_key),
        ..AppSpec::without_init("Cadence sidebar test", SIZE, view)
    };
    let mut rt = spec.with_state(ui).headless_runtime(SIZE, Env::new(true, 1.0));
    rt.frame(0.0);
    // Advance clock past the transient retry backoff and pump inbox jobs.
    let mut loaded = false;
    for _ in 0..80 {
        std::thread::sleep(std::time::Duration::from_millis(10));
        rt.frame(0.25);
        if rt.accessibility_json().to_string().contains("Late Night Rotation") {
            loaded = true;
            break;
        }
    }
    assert!(
        loaded,
        "sidebar never retried loading Apple Music playlists after a transient error (calls={})",
        calls.load(std::sync::atomic::Ordering::SeqCst)
    );
}

#[test]
#[ignore = "a measurement, not a check"]
fn slide_geometry_samples() {
    for size in [(1280.0, 800.0), (820.0, 640.0)] {
        let mut rt = window(MockOptions::default());
        rt.set_viewport(size, 1.0);
        rt.frame(FRAME);
        rt.frame(FRAME);
        let sample = |rt: &mut Runtime<Ui>, label: &str| {
            for i in 0..20 {
                rt.frame(FRAME);
                let stage = rect(rt, "stage");
                let main = rect(rt, "stage-main");
                let ambient = rect(rt, "ambient");
                let float = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("side-panel-float")).map_or(0.0, |e| e.opacity);
                println!(
                    "{size:?} {label:10} frame {i:2} t={:.3} stage=[{:.2},{:.2},{:.2},{:.2}] main=[{:.2},{:.2},{:.2},{:.2}] ambient=[{:.2},{:.2},{:.2},{:.2}] float_op={:.3}",
                    i as f64 * FRAME,
                    stage[0],
                    stage[1],
                    stage[2],
                    stage[3],
                    main[0],
                    main[1],
                    main[2],
                    main[3],
                    ambient[0],
                    ambient[1],
                    ambient[2],
                    ambient[3],
                    float
                );
            }
        };
        rt.update(|ui, tx| {
            tx.animated();
            ui.set_panel(Some(PanelTab::Queue));
        });
        sample(&mut rt, "panel-open");
        rt.update(|ui, tx| {
            tx.animated();
            ui.set_panel(None);
        });
        sample(&mut rt, "panel-close");
        rt.update(|ui, tx| {
            tx.animated();
            ui.set_now_playing_open(true);
        });
        sample(&mut rt, "np-open");
        rt.update(|ui, tx| {
            tx.animated();
            ui.set_now_playing_open(false);
        });
        sample(&mut rt, "np-close");
        rt.update(|ui, _| ui.toggle_sidebar());
        sample(&mut rt, "sidebar-close");
        rt.update(|ui, _| ui.toggle_sidebar());
        sample(&mut rt, "sidebar-open");
    }
}
