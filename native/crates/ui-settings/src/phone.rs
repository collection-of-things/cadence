//! Phone sync: the server's switch, pairing, and the phones that may connect.

use cadence_protocol::{RemotePairedDevice, RemotePairing, RemoteServerState, RemoteStatus, Task, now_ms};
use cadence_ui::tokens::{font, radius};
use cadence_ui::{Ui, tokens};
use cadence_widgets::{ButtonKind, button, switch};
use rune::shape::{Area, FillRule, Path, Shape};
use rune::{Color, El, LiveRegion, TextStyle, col, el, row, text};

use crate::layout::{block, group, groups, setting, sub};
use crate::state::{Settings, report};

const QR_SIDE: f32 = 168.0;
const QR_MARGIN: f32 = 8.0;

/// The dark modules of a pairing code, ready to paint.
pub struct QrCode {
    modules: Area,
    side: [f32; 2],
}

impl QrCode {
    /// Reads the pairing SVG: a white ground, then one dark path in the view box's units.
    pub fn parse(svg: &str) -> Option<Self> {
        let attribute = |name: &str| {
            let start = svg.rfind(name)? + name.len();
            svg[start..].split('"').next()
        };
        let mut view = attribute(r#" viewBox=""#)?.split_ascii_whitespace().skip(2).map(str::parse::<f32>);
        let side = [view.next()?.ok()?, view.next()?.ok()?];
        let modules = Area::new(&Path::from_svg(attribute(r#" d=""#)?), FillRule::NonZero);
        Some(Self { modules, side })
    }
}

pub fn phone(ui: &Ui, window_w: f32) -> El {
    let status = &ui.player.remote;
    let state = ui.feature::<Settings>();
    let mut sync = vec![sync_row(ui, status, state.busy)];
    if matches!(status.server, RemoteServerState::On { .. }) {
        sync.push(pair_row(status.pairing.is_some(), state.busy));
        if let Some(pairing) = &status.pairing {
            sync.push(pairing_block(pairing, state.qr.as_ref(), window_w));
        }
    }
    let mut phones: Vec<El> = status.devices.iter().map(|d| device_row(ui, status, d, state.busy)).collect();
    if phones.is_empty() {
        phones.push(setting("set-no-phones", "No phones yet", Some(sub("A phone appears here once it pairs.")), []));
    }
    groups([group("Phone", sync), group("Paired phones", phones)])
}

/// One phone-sync change at a time; its controls wait for the answer.
pub fn change(ui: &mut Ui, task: Task<RemoteStatus>, fallback: &'static str) {
    ui.feature_mut::<Settings>().busy = true;
    ui.run(task, move |ui, tx, result| {
        ui.feature_mut::<Settings>().busy = false;
        match result {
            Ok(status) => ui.player.set_remote(status),
            Err(e) => report(ui, tx, &e, fallback),
        }
    });
}

fn sync_row(ui: &Ui, status: &RemoteStatus, busy: bool) -> El {
    let enabled = status.enabled;
    let control = switch(ui, "set-phone-sync", enabled, "Phone sync", move |ui, _| {
        if !busy {
            change(ui, ui.backend().remote_set_enabled(!enabled), "Could not change phone sync");
        }
    });
    let says = sub(server_line(&status.server)).role("status").live_region(LiveRegion::Polite);
    setting("set-row-sync", "Phone sync", Some(says), [control.disabled(busy)])
}

fn server_line(server: &RemoteServerState) -> String {
    match server {
        RemoteServerState::Off => "Phones on the same Wi-Fi can follow playback and stream your local files.".into(),
        RemoteServerState::Starting => "Starting…".into(),
        RemoteServerState::On { port, addresses } => match addresses.first() {
            Some(address) => format!("Listening at {address}:{port}"),
            None => format!("Listening on port {port}, but this computer has no network address right now."),
        },
        RemoteServerState::Error { message } => format!("Could not start: {message}"),
    }
}

fn pair_row(pairing: bool, busy: bool) -> El {
    let (says, control) = if pairing {
        let cancel = button(ButtonKind::Quiet, "set-pair-cancel", "Cancel", busy, |ui, _| {
            change(ui, ui.backend().remote_cancel_pairing(), "Could not cancel pairing");
        });
        ("Scan the code with the Cadence phone app, or type the six digits.", cancel)
    } else {
        let start = button(ButtonKind::Secondary, "set-pair", "Pair a phone", busy, |ui, _| {
            change(ui, ui.backend().remote_start_pairing(), "Could not start pairing");
        });
        ("Open the Cadence app on your phone and choose Pair.", start)
    };
    setting("set-row-pair", "Pair a phone", Some(sub(says)), [control])
}

fn pairing_block(pairing: &RemotePairing, qr: Option<&QrCode>, window_w: f32) -> El {
    let left = seconds_left(pairing.expires_at_ms, now_ms());
    let mut code = el().key("set-qr").role("img").label("Pairing QR code").size(QR_SIDE, QR_SIDE).padding(QR_MARGIN);
    code = code.radius(radius::MD).fill(Color::WHITE);
    if let Some(qr) = qr {
        let modules = Shape::new().view_box(qr.side[0], qr.side[1]).fill_area_crisp(&qr.modules, Color::BLACK);
        let side = QR_SIDE - 2.0 * QR_MARGIN;
        code = code.child(el().key("modules").size(side, side).shape(modules).a11y_hidden());
    }
    let digits = pairing.code.as_str();
    let spaced = digits.split_at_checked(3).map_or_else(|| digits.to_owned(), |(a, b)| format!("{a} {b}"));
    let spelled = digits.chars().map(String::from).collect::<Vec<_>>().join(" ");
    let large = font::title_1(window_w, 700.0);
    let large = font::tabular(TextStyle { tracking: large.size * 0.08, ..large });
    let words = col()
        .key("words")
        .min_w(0.0)
        .gap(6.0)
        .child(sub("Pairing code").key("title"))
        .child(text(spaced).key("set-pair-code").label(format!("Pairing code {spelled}")).font(large).color(tokens().t1).single_line())
        .child(
            text(format!("Expires in {}:{:02}", left / 60, left % 60))
                .key("left")
                .font(font::tabular(font::caption(400.0)))
                .color(tokens().t3),
        );
    block("set-pairing").child(row().w_full().center_y().gap(20.0).child(code).child(words))
}

fn seconds_left(expires_at_ms: f64, now: f64) -> u64 {
    ((expires_at_ms - now) / 1000.0).ceil().max(0.0) as u64
}

fn device_row(ui: &Ui, status: &RemoteStatus, device: &RemotePairedDevice, busy: bool) -> El {
    let id = device.id.as_str();
    let playing = status.active_output.as_ref().is_some_and(|o| o.device_id == id);
    let says = if playing { "Playing on this phone now".into() } else { last_seen(device, now_ms()) };
    let on = matches!(status.server, RemoteServerState::On { .. });
    let mut controls = Vec::new();
    if playing {
        controls.push(button(ButtonKind::Secondary, format!("set-play-here-{id}"), "Play on computer", busy, |ui, _| ui.play_here()));
    } else if device.online && on {
        let has_track = ui.player.local_snapshot.current.is_some() || status.active_output.is_some();
        let target = device.id.clone();
        let play = button(ButtonKind::Quiet, format!("set-play-there-{id}"), "Play on phone", busy || !has_track, move |ui, _| {
            ui.play_on_phone(target.clone());
        });
        controls.push(if has_track { play } else { play.help("Start something first") });
    }
    let target = device.id.clone();
    let remove = button(ButtonKind::Quiet, format!("set-unpair-{id}"), "Remove", busy, move |ui, _| {
        change(ui, ui.backend().remote_revoke(target.clone()), "Could not remove the phone");
    });
    controls.push(remove.label(format!("Remove {}", device.name)));
    setting(format!("set-phone-{id}"), device.name.as_str(), Some(sub(says)), controls)
}

fn last_seen(device: &RemotePairedDevice, now: f64) -> String {
    if device.online {
        return "Connected now".into();
    }
    let Some(at) = device.last_seen_at_ms else { return "Not connected yet".into() };
    let minutes = ((now - at) / 60_000.0).round();
    if minutes < 1.0 {
        return "Last seen just now".into();
    }
    if minutes < 60.0 {
        return format!("Last seen {minutes} min ago");
    }
    let hours = (minutes / 60.0).round();
    if hours < 24.0 {
        return format!("Last seen {hours} h ago");
    }
    let days = (hours / 24.0).round();
    format!("Last seen {days} {} ago", if days == 1.0 { "day" } else { "days" })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(online: bool, last_seen_at_ms: Option<f64>) -> String {
        let device = RemotePairedDevice { id: "p".into(), name: "P".into(), paired_at_ms: 0.0, last_seen_at_ms, online };
        last_seen(&device, 1e12)
    }

    #[test]
    fn last_seen_reads_naturally() {
        const MINUTE: f64 = 60_000.0;
        let ago = |minutes: f64| seen(false, Some(1e12 - minutes * MINUTE));
        assert_eq!(seen(true, None), "Connected now");
        assert_eq!(seen(false, None), "Not connected yet");
        assert_eq!(ago(0.2), "Last seen just now");
        assert_eq!(ago(59.0), "Last seen 59 min ago");
        assert_eq!(ago(90.0), "Last seen 2 h ago");
        assert_eq!(ago(24.0 * 60.0), "Last seen 1 day ago");
        assert_eq!(ago(72.0 * 60.0), "Last seen 3 days ago");
    }

    #[test]
    fn the_countdown_never_goes_below_zero() {
        assert_eq!(seconds_left(10_000.0, 8_999.0), 2);
        assert_eq!(seconds_left(10_000.0, 10_000.0), 0);
        assert_eq!(seconds_left(10_000.0, 99_000.0), 0);
    }

    #[test]
    fn the_code_is_the_last_path_in_its_view_box() {
        let svg = r##"<?xml version="1.0"?><svg version="1.1" width="3" height="3" viewBox="0 0 3 3"><path d="M0 0h3v3H0z" fill="#fff"/><path fill="#000" d="M0 0h1v1h-1zM2 1h1v1h-1z"/></svg>"##;
        let qr = QrCode::parse(svg).unwrap();
        assert_eq!(qr.side, [3.0, 3.0]);
        assert!(qr.modules.contains([0.5, 0.5]) && qr.modules.contains([2.5, 1.5]));
        assert!(!qr.modules.contains([1.5, 1.5]));
        assert!(QrCode::parse("<svg/>").is_none());
    }
}
