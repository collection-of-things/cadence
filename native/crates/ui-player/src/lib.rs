//! The docked player bar, its controls, and Up Next.

mod bar;
mod controls;
mod device;
mod format;
mod more;
mod now_playing;
mod queue;
mod state;
mod styles;

use std::time::Duration;

use cadence_protocol::{PlaybackStatus, QueueItem};
use cadence_ui::Ui;
use rune::{Cx, El, Key, KeyEvent, WakeKey};

pub use crate::now_playing::rooms::{CARD_H, SHEET_H, card, sheet};
pub use crate::now_playing::{EDGE_H, PILL_ART, PILL_H, SNUG_H, edge, pill, snug, title, under, under_h};

use crate::format::{format_time, remaining_text};
use crate::state::{PlayerUi, feature_mut};

pub(crate) const PLAYHEAD_WAKE: WakeKey = WakeKey::new(0x706c_6179_6572_0001);

pub fn install(ui: &mut Ui) {
    ui.install(PlayerUi::new(ui.player.queue.clone()));
    ui.install(now_playing::rooms::Card::default());
    ui.hooks.poll.push(player_poll);
    ui.hooks.key.push(player_key);
    ui.hooks.overlays.push(more::overlay);
    ui.hooks.overlays.push(device::overlay);
}

fn sync_time_text(ui: &mut Ui, position_ms: f64) {
    let duration_ms = ui.player.snapshot.duration_ms;
    let dur_whole = (duration_ms.max(0.0) / 1000.0).floor() as u64;
    let state = feature_mut(ui);
    let whole = (position_ms.max(0.0) / 1000.0).floor() as u64;
    if state.last_whole_second == Some(whole) && state.last_duration_whole == Some(dur_whole) {
        return;
    }
    state.last_whole_second = Some(whole);
    state.last_duration_whole = Some(dur_whole);
    state.elapsed_text.set_instant(format_time(position_ms));
    state.remaining_text.set_instant(remaining_text(duration_ms, position_ms));
}

pub(crate) fn close_queue_with_focus(ui: &mut Ui, tx: &mut rune::Tx) {
    let opener = feature_mut(ui).queue_opener.take();
    let fallback = if ui.now_playing_open() { "floating-queue" } else { "docked-queue" };
    ui.without_motion(tx, |ui, _| ui.toggle_queue());
    tx.focus(opener.unwrap_or_else(|| fallback.to_owned()), true);
}

fn player_key(ui: &mut Ui, ev: &KeyEvent, tx: &mut rune::Tx) -> bool {
    // Plain Up/Down scroll the queue while one of its rows has focus.
    {
        let path = tx.focused_path().map(str::to_owned);
        let mem = crate::state::feature(ui).queue_scroll.borrow();
        if cadence_widgets::stage::arrow_scroll(&mem, path.as_deref(), ev, tx) {
            return true;
        }
    }
    if let Key::Text(text) = &ev.key
        && matches!(text.as_str(), "q" | "Q")
        && !ev.mods.cmd
        && !ev.mods.alt
        && ui.panel() != Some(cadence_ui::PanelTab::Queue)
    {
        feature_mut(ui).queue_opener = tx.focused().map(str::to_owned);
    }
    if ev.key == Key::Escape && ev.mods == Default::default() && ui.panel() == Some(cadence_ui::PanelTab::Queue) {
        close_queue_with_focus(ui, tx);
        return true;
    }
    false
}

/// Longer than the cover takes back from Now Playing.
const COVER_LANDS_S: f64 = 0.8;

fn follow_cover(ui: &mut Ui, tx: &mut rune::Tx) {
    let away = ui.now_playing_open();
    let state = feature_mut(ui);
    if std::mem::replace(&mut state.cover_away, away) == away {
        return;
    }
    state.cover_lands = true;
    if !away {
        ui.after(tx, ("player-cover-lands", 0), COVER_LANDS_S, |ui, _| {
            let state = feature_mut(ui);
            state.cover_lands = state.cover_away;
            !state.cover_lands
        });
    }
}

fn player_poll(ui: &mut Ui, _now: f64, tx: &mut rune::Tx) -> bool {
    follow_cover(ui, tx);
    let card_closed = more::follow(ui);
    let queue_changed = {
        let queue = ui.player.queue.clone();
        feature_mut(ui).sync_queue(&queue)
    };

    let volume = if ui.player.snapshot.muted { 0.0 } else { ui.player.snapshot.volume as f32 };
    {
        let state = feature_mut(ui);
        if state.volume_sent.is_none() {
            state.volume_position.snap(volume);
        }
    }

    let position = ui.player.clock.now();
    sync_time_text(ui, position);

    let visible = {
        let state = crate::state::feature(ui);
        (state.bar_visible && !ui.now_playing_open()) || state.controls_visible
    };
    let playing = ui.player.snapshot.status == PlaybackStatus::Playing && ui.player.clock.playing;
    let duration = ui.player.snapshot.duration_ms.max(0.0);
    if duration > 0.0 {
        let ratio = (position / duration).clamp(0.0, 1.0) as f32;
        let scale = tx.scale().max(1.0);
        // A quarter of a device pixel in points. At 2x this is 0.125 pt.
        let write_threshold = 0.25 / scale;
        let (width, current_ratio, scrubbing) = {
            let state = crate::state::feature(ui);
            (state.seek_width(), state.seek_position.get(), state.seek_scrubbing)
        };
        let target_x = ratio * width;
        let written_x = current_ratio * width;
        let moved = target_x - written_x;
        let write = !scrubbing
            && if playing {
                moved < 0.0 || moved.abs() >= write_threshold
            } else {
                // Pausing, seeking and track changes land exactly, however small the last piece of
                // travel was. Once written, a paused player has no further playhead work.
                (current_ratio - ratio).abs() > f32::EPSILON
            };
        if write {
            crate::state::feature(ui).place_seek(ratio);
        }
    }

    if visible && playing && duration > 0.0 {
        // While the moving ambient field already produces frames, this same poll runs on them and
        // the write threshold above keeps the line cheap. When nothing else is moving, one wake
        // lands at whichever comes first: the time text's next whole second, or the point where
        // the line has travelled half a point since its last written position. The 100 ms floor
        // keeps very short tracks from turning progress into a high-frequency timer.
        let (width, current_ratio, scrubbing) = {
            let state = crate::state::feature(ui);
            (state.seek_width(), state.seek_position.get(), state.seek_scrubbing)
        };
        let line_delay = if scrubbing || width <= 0.0 {
            f64::INFINITY
        } else {
            let width = f64::from(width);
            let speed = width / duration; // points per millisecond
            if speed > 0.0 {
                let current_x = (position / duration).clamp(0.0, 1.0) * width;
                let written_x = f64::from(current_ratio) * width;
                ((written_x + 0.5 - current_x) / speed).max(0.0)
            } else {
                f64::INFINITY
            }
        };
        let second_delay = 1000.0 - position.rem_euclid(1000.0) + 1.0;
        let delay = line_delay.min(second_delay).max(100.0);
        if delay.is_finite() {
            tx.wake_after_key(PLAYHEAD_WAKE, Duration::from_millis(delay.ceil() as u64));
        } else {
            tx.cancel_wake(PLAYHEAD_WAKE);
        }
    } else {
        tx.cancel_wake(PLAYHEAD_WAKE);
    }
    queue_changed || card_closed
}

/// The player docked at the bottom of the stage, in the style the listener chose.
pub fn player_bar(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    styles::docked(ui, cx.window_width())
}

/// Up Next, filling the side panel under its tabs.
pub fn queue_panel(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let large = ui.now_playing_open() && cx.window_width() > 760.0;
    queue::queue_panel(ui, large)
}

/// What a cover's element is matched by as it flies between the player bar and Now Playing.
pub fn cover_flight(queue_id: &str) -> String {
    format!("cover-{queue_id}")
}

/// The song that is on, and the ones up to `reach` places before and after it in the order they
/// play, each with its distance.
pub fn around_current(ui: &Ui, reach: usize) -> Vec<(i32, QueueItem)> {
    let Some(current) = &ui.player.snapshot.current else { return Vec::new() };
    let items = &ui.player.queue.items;
    let order = &state::feature(ui).queue_order;
    let at = order.iter().position(|index| items.get(*index).is_some_and(|item| item.queue_id == current.queue_id));
    let Some(at) = at else { return vec![(0, current.clone())] };
    (at.saturating_sub(reach)..=at + reach)
        .filter_map(|place| {
            let item = items.get(*order.get(place)?)?;
            Some((place as i32 - at as i32, item.clone()))
        })
        .collect()
}
