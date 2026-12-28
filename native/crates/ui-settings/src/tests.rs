//! The page driven the way a window drives it, against the mock backend.

use std::time::{Duration, Instant};

use cadence_mock::{MockBackend, MockKind, MockOptions};
use cadence_protocol::{CadenceError, RouteId, RouteState};
use cadence_ui::{Location, SettingsSection, Storage, Theme, Ui};
use rune::{AppSpec, Cx, El, Env, Key, KeyEvent, Runtime, el};

use crate::state::Settings;

const SIZE: (f32, f32) = (1280.0, 900.0);
const FRAME: f64 = 1.0 / 60.0;

fn view(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let overlays: Vec<El> = ui.hooks.overlays.iter().filter_map(|overlay| overlay(ui, cx)).collect();
    el().w_full().h_full().child(crate::settings(ui, cx)).children(overlays)
}

fn open(section: SettingsSection) -> Runtime<Ui> {
    let options = MockOptions { kind: MockKind::Demo, ..MockOptions::default() };
    let mut ui = Ui::new(MockBackend::new(options), Storage::in_memory());
    cadence_widgets::art::install(&mut ui, std::env::temp_dir().join(format!("cadence-settings-test-{}", std::process::id())));
    crate::install(&mut ui);
    let spec =
        AppSpec { setup: Some(Ui::setup), poll: Some(Ui::poll), on_key: Some(Ui::on_key), ..AppSpec::without_init("test", SIZE, view) };
    let mut rt = spec.with_state(ui).headless_runtime(SIZE, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.update(|ui, tx| ui.navigate(Location::Settings(section), tx));
    settle(&mut rt);
    rt
}

/// Frames until nothing has arrived or moved for a little while.
fn settle(rt: &mut Runtime<Ui>) {
    let mut quiet = 0;
    for _ in 0..400 {
        quiet = if rt.frame(FRAME) { 0 } else { quiet + 1 };
        if quiet > 8 {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("the page never came to rest");
}

fn until(rt: &mut Runtime<Ui>, what: &str, done: impl Fn(&Ui) -> bool) {
    let start = Instant::now();
    while !done(&rt.state) {
        assert!(start.elapsed() < Duration::from_secs(5), "never happened: {what}");
        std::thread::sleep(Duration::from_millis(2));
        rt.frame(FRAME);
    }
    settle(rt);
}

fn press(rt: &mut Runtime<Ui>, role: &str, name: &str) {
    rt.click_by_role(role, name);
    settle(rt);
}

fn key(rt: &mut Runtime<Ui>, key: Key) {
    rt.key(KeyEvent { key: key.clone(), mods: Default::default() });
    rt.frame(FRAME);
    rt.key_up(KeyEvent { key, mods: Default::default() });
    rt.frame(FRAME);
}

fn texts(rt: &Runtime<Ui>) -> Vec<String> {
    rt.elements().into_iter().filter_map(|e| e.text).collect()
}

fn says(rt: &Runtime<Ui>, line: &str) -> bool {
    texts(rt).iter().any(|t| t == line)
}

fn gains(ui: &Ui) -> Vec<f64> {
    ui.player.eq_bands.iter().map(|b| b.gain_db).collect()
}

#[test]
fn the_list_opens_every_section() {
    let mut rt = open(SettingsSection::Accounts);
    for name in ["Library", "Audio engine", "Player", "Appearance", "Phone", "About", "Accounts"] {
        press(&mut rt, "button", name);
        assert!(rt.find_by_role("heading", name).is_ok(), "{name} is titled");
    }
    assert!(says(&rt, "Settings"));
    assert_eq!(rt.overflow_warnings().len(), 0, "{:?}", rt.overflow_warnings());
}

#[test]
fn an_open_page_is_at_rest() {
    for section in [SettingsSection::Accounts, SettingsSection::Library, SettingsSection::Audio, SettingsSection::Phone] {
        let mut rt = open(section);
        assert_eq!(rt.wake_deadline(), None, "{section:?} asks for no wake");
        assert!(!rt.frame(FRAME), "{section:?} asks for no frame");
    }
}

#[test]
fn accounts_sign_in_and_out() {
    let mut rt = open(SettingsSection::Accounts);
    let state = |ui: &Ui| ui.player.route_state(RouteId::SpotifyWeb);
    assert_eq!(state(&rt.state), Some(RouteState::Unauthenticated));
    assert!(says(&rt, "Sign-in required"));
    press(&mut rt, "button", "Sign in");
    until(&mut rt, "signed in", |ui| state(ui) == Some(RouteState::Ready));
    assert!(rt.find_by_role("button", "Sign in").is_err());
}

#[test]
fn the_library_lists_its_folders() {
    let mut rt = open(SettingsSection::Library);
    until(&mut rt, "totals", |ui| ui.feature::<Settings>().counts.is_some());
    assert!(texts(&rt).iter().any(|t| t.contains(" songs in ") && t.ends_with(" albums")), "{:?}", texts(&rt));
    assert!(says(&rt, "/music") && says(&rt, "/music/flac"));
    assert!(rt.find_by_role("button", "Remove /music/flac").is_ok());
    let before = rt.state.player.scan_revision;
    press(&mut rt, "button", "Rescan");
    until(&mut rt, "a scan", |ui| ui.player.scan_revision > before);
    rt.update(|ui, _| ui.feature_mut::<Settings>().roots.clear());
    settle(&mut rt);
    assert!(says(&rt, "No folders yet"));
    assert!(rt.find_by_role("button", "Rescan").unwrap().disabled);
}

#[test]
fn switches_reach_the_engine() {
    let mut rt = open(SettingsSection::Audio);
    press(&mut rt, "switch", "Fidelity mode");
    until(&mut rt, "fidelity mode", |ui| ui.player.snapshot.fidelity_mode == Some(true));
    assert!(says(&rt, "Bypassed while fidelity mode is on."));
    assert!(rt.find_by_role("slider", "EQ 1k Hz").unwrap().disabled && rt.find_by_role("button", "Flat").unwrap().disabled);
    press(&mut rt, "switch", "Fidelity mode");
    until(&mut rt, "its end", |ui| ui.player.snapshot.fidelity_mode == Some(false));
    press(&mut rt, "switch", "ReplayGain");
    until(&mut rt, "ReplayGain", |ui| ui.player.snapshot.replay_gain == Some(true));
    assert!(says(&rt, "On. Applying per-track gain from file tags."));
    press(&mut rt, "switch", "ReplayGain");
    until(&mut rt, "ReplayGain off", |ui| ui.player.snapshot.replay_gain == Some(false));
}

#[test]
fn eq_follows_the_keyboard() {
    let mut rt = open(SettingsSection::Audio);
    rt.focus_by_role("slider", "EQ 1k Hz");
    for k in [Key::Up, Key::Right, Key::PageUp, Key::Down] {
        key(&mut rt, k);
    }
    assert!(gains(&rt.state).is_empty(), "a change is sent once it rests");
    until(&mut rt, "the bands", |ui| !gains(ui).is_empty());
    assert_eq!(gains(&rt.state), [0.0, 0.0, 0.0, 3.0, 0.0, 0.0, 0.0, 0.0]);
    key(&mut rt, Key::Home);
    until(&mut rt, "the minimum", |ui| gains(ui)[3] == -12.0);
    key(&mut rt, Key::End);
    key(&mut rt, Key::Up);
    until(&mut rt, "the maximum", |ui| gains(ui)[3] == 12.0);
}

#[test]
fn eq_follows_the_pointer_without_a_rebuild() {
    let mut rt = open(SettingsSection::Audio);
    // The accent of the track's cover. Arriving during the drag, it would rebuild the view.
    until(&mut rt, "the accent", |ui| ui.theme.acc != Theme::default().acc);
    let [x, y, w, h] = rt.find_by_role("slider", "EQ 60 Hz").unwrap().rect;
    let (x, middle) = (x + w / 2.0, y + h / 2.0);
    rt.check_live_only(false);
    rt.pointer_move(x, middle + 4.0);
    rt.pointer_down(x, middle + 4.0);
    rt.frame(FRAME);
    // Grabbed off its centre, the thumb stays where it is.
    assert_eq!(rt.state.feature::<Settings>().eq.gain(0), 0.0);
    let commits = rt.present_view_commits();
    for step in 1..=10 {
        rt.pointer_move(x, middle + 4.0 - step as f32 * 4.55);
        rt.frame(FRAME);
    }
    assert_eq!(rt.state.feature::<Settings>().eq.gain(0), 12.0);
    assert_eq!(rt.present_view_commits(), commits, "a drag leaves the view alone");
    rt.pointer_up(x, middle - 41.5);
    until(&mut rt, "the bands", |ui| gains(ui).first() == Some(&12.0));
    press(&mut rt, "button", "Flat");
    assert!(gains(&rt.state).is_empty());
    assert_eq!(rt.state.feature::<Settings>().eq.gain(0), 0.0);
    // A press on the bare rail brings the thumb to the pointer.
    rt.pointer_move(x, y + 1.0);
    rt.pointer_down(x, y + 1.0);
    rt.frame(FRAME);
    rt.pointer_up(x, y + 1.0);
    assert_eq!(rt.state.feature::<Settings>().eq.gain(0), 12.0);
}

#[test]
fn flat_drops_a_change_that_was_not_sent() {
    let mut rt = open(SettingsSection::Audio);
    rt.focus_by_role("slider", "EQ 400 Hz");
    key(&mut rt, Key::Up);
    rt.click_by_role("button", "Flat");
    settle(&mut rt);
    std::thread::sleep(Duration::from_millis(200));
    for _ in 0..30 {
        rt.frame(FRAME);
    }
    assert!(gains(&rt.state).is_empty());
    assert_eq!(rt.state.feature::<Settings>().eq.gain(2), 0.0);
}

#[test]
fn a_new_output_device_is_chosen_from_the_menu() {
    let mut rt = open(SettingsSection::Audio);
    until(&mut rt, "devices", |ui| ui.feature::<Settings>().devices.len() > 1);
    let name = rt.state.feature::<Settings>().devices[1].name.clone();
    press(&mut rt, "combobox", "Output device");
    press(&mut rt, "menuitem", &name);
    until(&mut rt, "the device", |ui| ui.player.snapshot.output.as_ref().is_some_and(|o| o.device_name == name));
}

#[test]
fn space_opens_the_output_device_menu_and_toggles_a_switch() {
    let mut rt = open(SettingsSection::Audio);
    until(&mut rt, "devices", |ui| ui.feature::<Settings>().devices.len() > 1);
    rt.focus_by_role("combobox", "Output device");
    key(&mut rt, Key::Text(" ".into()));
    rt.frame(FRAME);
    let tree = rt.accessibility_json().to_string();
    assert!(tree.contains("\"menu\"") || tree.contains("System default"), "Space opened the output device menu: {tree}");
    key(&mut rt, Key::Escape);
    rt.frame(FRAME);

    let mut rt = open(SettingsSection::Player);
    rt.focus_by_role("switch", "Lyrics in Now Playing");
    let before = rt.state.prefs.lyrics_in_now_playing;
    key(&mut rt, Key::Text(" ".into()));
    assert_ne!(rt.state.prefs.lyrics_in_now_playing, before, "Space toggles the focused switch");
}

#[test]
fn player_and_appearance_choices_are_kept() {
    let mut rt = open(SettingsSection::Player);
    press(&mut rt, "radio", "30s");
    assert_eq!(rt.state.prefs.skip_seconds, 30);
    press(&mut rt, "switch", "Lyrics in Now Playing");
    assert!(!rt.state.prefs.lyrics_in_now_playing);
    press(&mut rt, "button", "Appearance");
    let ember = rt.state.accent();
    press(&mut rt, "button", "Grove");
    assert!(rt.state.room == cadence_ui::Room::Grove);
    assert_ne!(rt.state.accent(), ember, "the room lights the app");
    rt.update(|_, tx| tx.scroll_into_view("set-row-background"));
    settle(&mut rt);
    press(&mut rt, "switch", "Moving background");
    assert!(!rt.state.prefs.moving_background);
    assert_eq!(rt.find_by_role("radiogroup", "Window controls").is_ok(), cfg!(not(target_os = "macos")));
}

#[test]
fn about_shows_the_three_react_rows() {
    let rt = open(SettingsSection::About);
    let shown = texts(&rt);
    for expected in [cadence_ui::NAME, env!("CARGO_PKG_VERSION"), "Electron", "Not running in Electron", "Chromium", "Unknown"] {
        assert!(shown.iter().any(|t| t == expected), "About is missing {expected:?}: {shown:?}");
    }
}

#[test]
fn space_keeps_the_phone_groups_apart() {
    let rt = open(SettingsSection::Phone);
    let group = |rt: &Runtime<Ui>, name: &str| {
        rt.elements()
            .into_iter()
            .find(|e| e.role == "group" && e.label.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("missing group {name}"))
    };
    let phone = group(&rt, "Phone");
    let paired = group(&rt, "Paired phones");
    assert!(
        paired.rect[1] - (phone.rect[1] + phone.rect[3]) >= 20.0,
        "the next title stands clear of the rows above it: phone={:?} paired={:?}",
        phone.rect,
        paired.rect
    );
}

#[test]
fn a_phone_pairs_and_goes() {
    let mut rt = open(SettingsSection::Phone);
    if !rt.state.player.remote.enabled {
        press(&mut rt, "switch", "Phone sync");
        until(&mut rt, "phone sync", |ui| ui.player.remote.enabled);
    }
    assert!(says(&rt, "Listening at 192.168.1.20:47820"));
    press(&mut rt, "button", "Pair a phone");
    until(&mut rt, "a code", |ui| ui.player.remote.pairing.is_some());
    assert!(says(&rt, "482 913"));
    assert!(rt.find_by_role("img", "Pairing QR code").is_ok());
    assert!(rt.state.feature::<Settings>().qr.is_some());
    let wake = rt.wake_deadline().expect("the countdown waits for its next second");
    assert!(wake - rt.clock() < 1.1);

    // Off the page nothing counts.
    rt.update(|ui, tx| ui.navigate(Location::Home, tx));
    settle(&mut rt);
    assert_eq!(rt.wake_deadline(), None);
    rt.update(|ui, tx| ui.go_back(tx));
    rt.frame(FRAME);
    assert!(rt.wake_deadline().is_some());

    press(&mut rt, "button", "Cancel");
    until(&mut rt, "no code", |ui| ui.player.remote.pairing.is_none());
    assert_eq!(rt.wake_deadline(), None);

    let name = rt.state.player.remote.devices[0].name.clone();
    press(&mut rt, "button", &format!("Remove {name}"));
    until(&mut rt, "one fewer phone", |ui| ui.player.remote.devices.iter().all(|d| d.name != name));
}

#[test]
fn a_phone_plays_and_gives_back() {
    let mut rt = open(SettingsSection::Phone);
    if !rt.state.player.remote.enabled {
        press(&mut rt, "switch", "Phone sync");
        until(&mut rt, "phone sync", |ui| ui.player.remote.enabled);
    }
    press(&mut rt, "button", "Play on phone");
    until(&mut rt, "the phone", |ui| ui.player.remote.active_output.is_some());
    assert!(says(&rt, "Playing on this phone now"));
    press(&mut rt, "button", "Play on computer");
    until(&mut rt, "the computer", |ui| ui.player.remote.active_output.is_none());
}

#[test]
fn a_failed_change_says_why_and_lets_go() {
    let mut rt = open(SettingsSection::Phone);
    rt.update(|ui, _| {
        let refused = Box::pin(async { Err(CadenceError::fatal("The port is taken.")) });
        crate::phone::change(ui, refused, "Could not change phone sync");
        let silent = Box::pin(async { Err(CadenceError::fatal("")) });
        crate::phone::change(ui, silent, "Could not start pairing");
    });
    let said = |ui: &Ui| ui.player.toasts.iter().map(|t| t.message.clone()).collect::<Vec<_>>();
    let start = Instant::now();
    while said(&rt.state).len() < 2 {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(2));
        rt.frame(FRAME);
    }
    let mut said = said(&rt.state);
    said.sort();
    assert_eq!(said, ["Could not start pairing", "The port is taken."]);
    assert!(!rt.state.feature::<Settings>().busy);
}

#[test]
fn a_narrow_stage_stacks_the_list_above_the_card() {
    let mut rt = open(SettingsSection::Audio);
    let beside = rt.find_by_role("navigation", "Settings sections").unwrap().rect;
    let card = rt.find_by_role("group", "Audio engine").unwrap().rect;
    assert!(card[0] >= beside[0] + beside[2] && card[1] == beside[1]);
    rt.set_viewport((860.0, 640.0), 1.0);
    settle(&mut rt);
    let above = rt.find_by_role("navigation", "Settings sections").unwrap().rect;
    let card = rt.find_by_role("group", "Audio engine").unwrap().rect;
    assert!(card[1] >= above[1] + above[3] && card[0] == above[0]);
    assert_eq!(above[3], 40.0, "a window under 900 px uses the compact 40 px side rows");
    // Electron's rule for its icon-only sidebar also strips the padding here, and the names touch.
    let accounts = rt.find_by_role("button", "Accounts").unwrap().rect;
    assert!(accounts[2] > 80.0, "the names keep their room when they stand in a row: {accounts:?}");
}
