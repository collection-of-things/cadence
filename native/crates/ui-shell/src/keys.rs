//! The app-wide keys of `App.tsx`. Space is captured before the focused control in `main.rs`
//! (see [`space_capture`]); everything else runs as an unfocused key hook, so focused fields,
//! sliders, lists and menus keep the keys `App.tsx` leaves to them.

use cadence_ui::Ui;
use rune::{Key, KeyEvent, Tx};

/// Focused controls that own Space and the app's other unmodified keys, as a web checkbox,
/// radio or select does in `App.tsx`: the settings switches and the output-device select.
const INPUT_OWNED: [&str; 7] = ["set-lyrics", "set-apple-lossless", "set-background", "set-fidelity", "set-replay-gain", "set-phone-sync", "set-device"];

fn input_owned(tx: &Tx) -> bool {
    tx.focused().is_some_and(|key| INPUT_OWNED.contains(&key))
}

/// Whether focus sits inside a scroll viewport: arrows, PageUp/Down and Home/End belong to the
/// viewport there, not to the transport.
fn in_scroller(tx: &Tx) -> bool {
    let Some(path) = tx.focused_path() else { return false };
    path.split('/').any(|segment| {
        segment.ends_with("-scroll")
            || segment.starts_with("side-scroll-")
            || segment.starts_with("lyrics-scroll-")
            || segment == "lyrics-plain"
            || segment.starts_with("album-scroll:")
            || segment.starts_with("artist-scroll:")
            || segment.starts_with("catalog-detail-scroll:")
            || segment.starts_with("catalog-artist-scroll:")
    })
}

/// Whether the event is an unmodified Space the app itself owns: not a text field and not one of
/// the controls that handles Space like a native checkbox or select.
fn captured_space(event: &KeyEvent, tx: &Tx) -> bool {
    let Key::Text(text) = &event.key else { return false };
    text == " " && !event.mods.cmd && !event.mods.ctrl && !event.mods.alt && !tx.text_focused() && !input_owned(tx)
}

/// Space is play/pause outside editors and pickers: never a click on the focused control, never
/// a scroll. Wired as `App::on_key_capture` in `main.rs`, so no element's own Space handling or
/// default action gets a turn. Repeats are consumed but toggle nothing.
pub fn space_capture(ui: &mut Ui, event: &KeyEvent, tx: &mut Tx) -> bool {
    if ui.welcome || !captured_space(event, tx) {
        return false;
    }
    if !tx.key_repeat() {
        ui.toggle_play(tx, false);
    }
    true
}

/// Space's release is consumed as well, so a focused control never receives the click a
/// complete Space press would give it, but the toggle happened on the press alone.
pub fn space_capture_up(ui: &mut Ui, event: &KeyEvent, tx: &mut Tx) -> bool {
    !ui.welcome && captured_space(event, tx)
}

/// The bubble-phase keys: seeking, volume, the panel toggles and Escape's layering. Registered
/// with the shell's other hooks; a focused control that uses a key keeps it.
pub fn shell_key(ui: &mut Ui, event: &KeyEvent, tx: &mut Tx) -> bool {
    // A focused switch or select owns its keys (Space, typing, arrows); only Escape still
    // reaches the layers, as `useEscapeLayer`'s document listener does in React.
    if input_owned(tx) && !matches!(event.key, Key::Escape) {
        return false;
    }
    // Seek arrows work with any modifiers, as `App.tsx` leaves them; in a scroller the viewport
    // keeps them.
    if matches!(event.key, Key::Left | Key::Right) {
        if in_scroller(tx) {
            return false;
        }
        let skip = if event.mods.shift { 30.0 } else { ui.prefs.skip_seconds as f64 } * 1000.0;
        let delta = if matches!(event.key, Key::Right) { skip } else { -skip };
        ui.seek(ui.player.clock.now() + delta);
        return true;
    }
    // Plain Up/Down scroll the sidebar when one of its rows has focus.
    if matches!(event.key, Key::Up | Key::Down) && event.mods == Default::default() {
        let path = tx.focused_path().map(str::to_owned);
        let mem = ui.feature::<crate::ShellState>().sidebar_scroll.borrow();
        if cadence_widgets::stage::arrow_scroll(&mem, path.as_deref(), event, tx) {
            return true;
        }
    }
    if event.mods.cmd && !event.mods.ctrl {
        // Command shortcuts (Cmd+K and friends) belong to their owners.
        if cfg!(target_os = "macos") {
            return false;
        }
    }
    match &event.key {
        // Volume lives behind Ctrl; plain arrows scroll. A scroll viewport keeps its arrows.
        Key::Up if event.mods.ctrl => {
            if in_scroller(tx) {
                return false;
            }
            ui.without_motion(tx, |ui, _| {
                let volume = ui.player.snapshot.volume + 0.05;
                ui.set_volume(volume);
            });
            true
        }
        Key::Down if event.mods.ctrl => {
            if in_scroller(tx) {
                return false;
            }
            ui.without_motion(tx, |ui, _| {
                let volume = ui.player.snapshot.volume - 0.05;
                ui.set_volume(volume);
            });
            true
        }
        Key::Text(text) if !event.mods.cmd && !event.mods.alt => match text.as_str() {
            "q" | "Q" => {
                ui.without_motion(tx, |ui, _| ui.toggle_queue());
                true
            }
            "m" | "M" => {
                ui.without_motion(tx, |ui, _| ui.toggle_mute());
                true
            }
            "l" | "L" => {
                if ui.player.track().is_some() {
                    ui.without_motion(tx, |ui, _| if ui.now_playing_open() { ui.toggle_now_playing_lyrics() } else { ui.toggle_lyrics() });
                }
                true
            }
            _ => false,
        },
        Key::Escape => {
            // One keypress closes one layer. Menus and focused fields take Escape first; here,
            // the queue (rank 2) wins over Now Playing (rank 1). Escape is a keyboard shortcut,
            // so both close without motion.
            if ui.panel() == Some(cadence_ui::PanelTab::Queue) {
                ui.without_motion(tx, |ui, _| ui.toggle_queue());
                true
            } else if ui.now_playing_open() {
                ui.without_motion(tx, |ui, _| ui.set_now_playing_open(false));
                true
            } else {
                false
            }
        }
        _ => false,
    }
}
