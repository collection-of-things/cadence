//! The sections that only read and write what [`Ui`] already holds.

use cadence_protocol::{RouteCapabilities, RouteId, RouteState};
use cadence_ui::prefs::{NowPlayingStyle, PulseTempo, SKIP_SECONDS, WindowControlStyle};
use cadence_ui::routes::{StateTone, route_label, route_state_label};
use cadence_ui::tokens::font;
use cadence_ui::zoom::Zoom;
use cadence_ui::{Ui, tokens};
use cadence_widgets::{ButtonKind, Icon, button, icon_button, switch};
use rune::{El, col, el, oklch, row, text};

use crate::layout::{choice, group, setting, sub, value};

/// Sign-in state, and sign in or out, for each streaming service that can run here.
pub fn accounts(ui: &Ui) -> El {
    let services = ui.player.capabilities.iter().filter(|c| c.route != RouteId::Local && c.state != RouteState::Unavailable);
    let mut rows: Vec<El> = services.map(account).collect();
    if rows.is_empty() {
        rows.push(setting("set-no-services", "No streaming services", Some(sub("None are available on this computer yet.")), []));
    }
    group("Accounts", rows)
}

fn account(cap: &RouteCapabilities) -> El {
    let t = tokens();
    let (label, tone) = route_state_label(cap.state);
    let dot = match tone {
        StateTone::Ok => oklch(0.78, 0.17, 150.0),
        StateTone::Warn => oklch(0.8, 0.15, 75.0),
        StateTone::Dim => t.t4,
    };
    let state = row()
        .key("state")
        .center_y()
        .gap(6.0)
        .child(el().key("dot").size(6.0, 6.0).radius(3.0).fill(dot).a11y_hidden())
        .child(text(label).key("name").font(font::caption(550.0)).color(if tone == StateTone::Ok { t.t2 } else { t.t3 }).single_line());
    let mut status = row().key("status").w_full().min_h(19.0).flex_wrap().center_y().child(state);
    if let Some(detail) = &cap.state_detail {
        status = status
            .child(text("·").key("sep").font(font::caption(400.0)).color(t.t4).mx(6.0).a11y_hidden())
            .child(sub(detail.as_str()).shrink());
    }
    let route = cap.route;
    let action = match cap.state {
        RouteState::Unauthenticated => {
            // While the sign-in window is open a press brings it forward.
            let label = if cap.signing_in { "Waiting for sign-in…" } else { "Sign in" };
            Some(button(ButtonKind::Secondary, format!("set-sign-in-{}", route.as_str()), label, false, move |ui, _| ui.sign_in(route)))
        }
        RouteState::Ready if cap.can_sign_out => {
            Some(button(ButtonKind::Secondary, format!("set-sign-out-{}", route.as_str()), "Sign out", false, move |ui, _| {
                ui.sign_out(route)
            }))
        }
        _ => None,
    };
    setting(format!("set-service-{}", route.as_str()), route_label(route), Some(status), action)
}

pub fn player(ui: &Ui) -> El {
    const LABELS: [&str; 4] = ["5s", "10s", "15s", "30s"];
    let options: Vec<(u32, &'static str)> = SKIP_SECONDS.into_iter().zip(LABELS).collect();
    let skip = choice("set-skip", "Arrow key skip", &options, ui.prefs.skip_seconds, |ui, seconds| {
        ui.change_prefs(|p| p.skip_seconds = seconds);
    });
    let styles = NowPlayingStyle::ALL.map(|style| (style, style.label()));
    let style = choice("set-now-playing-style", "Now Playing style", &styles, ui.prefs.now_playing_style, |ui, style| {
        ui.change_prefs(|p| p.now_playing_style = style);
    });
    let on = ui.prefs.lyrics_in_now_playing;
    let lyrics = switch(ui, "set-lyrics", on, "Lyrics in Now Playing", move |ui, _| {
        ui.change_prefs(|p| p.lyrics_in_now_playing = !on);
    });
    group(
        "Player",
        [
            setting(
                "set-row-skip",
                "Arrow key skip",
                Some(sub("How far the left and right arrow keys jump. Hold Shift for 30 seconds.")),
                [skip],
            ),
            setting(
                "set-row-now-playing-style",
                "Now Playing style",
                Some(sub("Where the cover, the player and the lyrics stand. Also in Now Playing itself.")),
                [style],
            ),
            setting("set-row-lyrics", "Lyrics in Now Playing", Some(sub("Open Now Playing with lyrics.")), [lyrics]),
        ],
    )
}

pub fn appearance(ui: &Ui) -> El {
    let moving = ui.prefs.moving_background;
    let background = switch(ui, "set-background", moving, "Moving background", move |ui, _| {
        ui.change_prefs(|p| p.moving_background = !moving);
    });
    let mut rows = vec![
        crate::layout::block("set-room")
            .gap(12.0)
            .child(
                col()
                    .gap(2.0)
                    .child(text("Room light").font(font::small(650.0)).color(tokens().t1))
                    .child(sub("Colours what is on and what is chosen, and lights the app until music plays. Then the cover does.")),
            )
            .child(cadence_widgets::record::choices(ui, 128.0)),
        crate::layout::block("set-player")
            .gap(12.0)
            .child(
                col()
                    .gap(2.0)
                    .child(text("Player").font(font::small(650.0)).color(tokens().t1))
                    .child(sub("How the player at the bottom of the window is laid out. Each has every control.")),
            )
            .child(cadence_widgets::player_choice::choices(ui)),
        crate::layout::block("set-sidebar")
            .gap(12.0)
            .child(
                col()
                    .gap(2.0)
                    .child(text("Sidebar").font(font::small(650.0)).color(tokens().t1))
                    .child(sub("How the list beside the page looks. Each reaches every page.")),
            )
            .child(cadence_widgets::sidebar_choice::choices(ui)),
        crate::layout::block("set-cards")
            .gap(12.0)
            .child(
                col()
                    .gap(2.0)
                    .child(text("Album covers").font(font::small(650.0)).color(tokens().t1))
                    .child(sub("How albums, playlists and stations look on shelves and in grids.")),
            )
            .child(cadence_widgets::card_choice::choices(ui)),
        zoom(ui),
    ];
    rows.push(setting(
        "welcome-row",
        "First listen",
        None,
        [button(ButtonKind::Secondary, "welcome-again", "Replay welcome", false, |ui, _| ui.show_welcome())],
    ));
    // macOS draws its own traffic lights.
    if cfg!(not(target_os = "macos")) {
        let options = [(WindowControlStyle::Windows, "Windows"), (WindowControlStyle::Macos, "macOS")];
        let style = choice("set-controls", "Window controls", &options, ui.prefs.window_control_style, |ui, style| {
            ui.change_prefs(|p| p.window_control_style = style);
        });
        let hint = "Windows keeps a monochrome pill on the right; macOS uses traffic lights on the left.";
        rows.push(setting("set-row-controls", "Window controls", Some(sub(hint)), [style]));
    }
    rows.push(setting(
        "set-row-background",
        "Moving background",
        Some(sub("The colours of Now Playing drift while music is on.")),
        [background],
    ));
    let tempos = [(PulseTempo::Online, "Look up online"), (PulseTempo::Listen, "Listen only")];
    let tempo = choice("set-pulse-tempo", "Pulse tempo", &tempos, ui.prefs.pulse_tempo, |ui, tempo| {
        ui.change_prefs(|p| p.pulse_tempo = tempo);
    });
    rows.push(setting(
        "set-row-pulse-tempo",
        "Pulse tempo",
        Some(sub(
            "Looked up by title and artist, Now Playing pulses sooner, often from the first sound. Listening alone takes a few seconds.",
        )),
        [tempo],
    ));
    group("Appearance", rows)
}

/// The size of the app, with the keys that change it from anywhere.
fn zoom(ui: &Ui) -> El {
    let step = |key: &str, which: Icon, label: &str, to: Zoom| {
        icon_button(ui, key, which, label, false, !ui.can_zoom(to), move |ui, tx| ui.zoom_to(to, tx))
    };
    let controls = row()
        .key("set-zoom")
        .role("group")
        .label("Zoom")
        .center_y()
        .gap(2.0)
        .child(step("set-zoom-out", Icon::Minus, "Zoom out", Zoom::Out))
        .child(value(format!("{}%", ui.zoom_percent())).w(48.0).center())
        .child(step("set-zoom-in", Icon::Plus, "Zoom in", Zoom::In));
    let hint = if cfg!(target_os = "macos") {
        "The size of everything in the app. ⌘+ and ⌘− change it anywhere; ⌘0 goes back to 100%."
    } else {
        "The size of everything in the app. Ctrl+ and Ctrl− change it anywhere; Ctrl+0 goes back to 100%."
    };
    setting("set-row-zoom", "Zoom", Some(sub(hint)), [controls])
}

pub fn about() -> El {
    // The shared Settings UI's three rows, with the fallbacks React shows when the host does
    // not report Electron or Chromium versions.
    col().child(group(
        "About",
        [
            setting("set-version", cadence_ui::NAME, None, [value(env!("CARGO_PKG_VERSION"))]),
            setting("set-electron", "Electron", None, [value("Not running in Electron")]),
            setting("set-chromium", "Chromium", None, [value("Unknown")]),
        ],
    ))
}
