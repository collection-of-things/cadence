//! What the Settings page knows beyond [`Ui`], and when it asks for it.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use cadence_protocol::{AudioDevice, LibraryCounts, RouteId, ScanPhase, now_ms};
use cadence_ui::{Location, SettingsSection, TimerKey, Ui};
use rune::{KeyEvent, Tx};

use crate::audio::Eq;
use crate::phone::QrCode;

const COUNTDOWN: TimerKey = ("settings-pairing", 0);

#[derive(Default)]
pub struct Settings {
    pub roots: Vec<PathBuf>,
    /// `None` until the first answer.
    pub counts: Option<LibraryCounts>,
    /// The scan the folders and counts above were read after.
    read_after: (bool, u32),
    pub devices: Vec<AudioDevice>,
    pub eq: Eq,
    /// A phone-sync change is on its way to the server.
    pub busy: bool,
    pub qr: Option<QrCode>,
    /// The expiry of the pairing code that is counting down on screen.
    counting_to: Option<f64>,
    /// The settings page's scroll offset, for arrow-key scrolling.
    pub scroll: Rc<RefCell<cadence_widgets::stage::ScrollMem>>,
}

fn section(ui: &Ui) -> Option<SettingsSection> {
    match *ui.nav.location() {
        Location::Settings(section) => Some(section),
        _ => None,
    }
}

pub fn navigated(ui: &mut Ui, _: &mut Tx) {
    match section(ui) {
        Some(SettingsSection::Library) => {
            read_library(ui);
            cadence_ui::CatalogCache::refresh_disk_usage(ui);
        }
        Some(SettingsSection::Audio) => {
            let bands = ui.player.eq_bands.clone();
            ui.feature_mut::<Settings>().eq.adopt(&bands);
            ui.run(ui.backend().list_devices(), |ui, _, result| match result {
                Ok(devices) => ui.feature_mut::<Settings>().devices = devices,
                Err(e) => log::warn!("could not list the output devices: {e}"),
            });
        }
        _ => {}
    }
}

/// Every frame and wake: two comparisons unless a scan ended or a pairing code came or went.
pub fn poll(ui: &mut Ui, _: f64, tx: &mut Tx) -> bool {
    let open = section(ui);
    if open == Some(SettingsSection::Library) && ui.feature::<Settings>().read_after != scan_mark(ui) {
        read_library(ui);
    }
    let shown = open == Some(SettingsSection::Phone) && !ui.now_playing_open();
    let counting_to = ui.player.remote.pairing.as_ref().filter(|_| shown).map(|p| p.expires_at_ms);
    if ui.feature::<Settings>().counting_to == counting_to {
        return false;
    }
    let qr = ui.player.remote.pairing.as_ref().and_then(|p| QrCode::parse(&p.qr_svg));
    let settings = ui.feature_mut::<Settings>();
    settings.counting_to = counting_to;
    settings.qr = qr;
    ui.cancel(COUNTDOWN);
    count_down(ui, tx);
    true
}

/// Redraw the countdown when its next second starts, until none are left.
fn count_down(ui: &mut Ui, tx: &mut Tx) {
    let Some(expires_at_ms) = ui.feature::<Settings>().counting_to else { return };
    let left_ms = expires_at_ms - now_ms();
    if left_ms > 0.0 {
        // Just past the boundary, so the second that ends has ended.
        let seconds = (left_ms % 1000.0) / 1000.0 + 0.005;
        ui.after(tx, COUNTDOWN, seconds, |ui, tx| {
            count_down(ui, tx);
            true
        });
    }
}

fn scan_mark(ui: &Ui) -> (bool, u32) {
    (ui.player.scan.phase == ScanPhase::Scanning, ui.player.scan_revision)
}

/// The folders and totals, again whenever a scan starts or ends.
pub fn read_library(ui: &mut Ui) {
    let (roots, mark) = (ui.backend().library_roots(), scan_mark(ui));
    let settings = ui.feature_mut::<Settings>();
    settings.roots = roots;
    settings.read_after = mark;
    ui.run(ui.backend().library_counts(), |ui, _, result| {
        if let Ok(counts) = result {
            ui.feature_mut::<Settings>().counts = Some(counts);
        }
    });
}

/// Say why something failed, in the service's words or else in `fallback`.
pub fn report(ui: &mut Ui, tx: &mut Tx, error: &cadence_protocol::CadenceError, fallback: &str) {
    let message = if error.message.trim().is_empty() { fallback } else { error.message.as_str() };
    ui.toast(tx, RouteId::Local, message.to_owned(), false);
}

/// Plain Up/Down scroll the settings page when one of its controls has focus.
pub fn arrow_key(ui: &mut Ui, event: &KeyEvent, tx: &mut Tx) -> bool {
    let path = tx.focused_path().map(str::to_owned);
    let mem = ui.feature::<Settings>().scroll.borrow();
    cadence_widgets::stage::arrow_scroll(&mem, path.as_deref(), event, tx)
}
