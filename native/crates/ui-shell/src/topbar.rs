//! The top chrome over the stage: sidebar toggle and joined history on the left, the `search`
//! slot centred, settings on the right. `TopBar.tsx` and the top bar part of `shell.css` are the
//! specification. The bar doubles as the window's drag handle.

use cadence_glass::Glass;
use cadence_ui::{Location, SettingsSection, Ui, metrics, tokens};
use cadence_widgets::{Icon, icon, motion};
use rune::{Color, Cursor, Cx, El, el, oklcha, row};

use crate::Slots;

#[allow(clippy::too_many_arguments)]
fn chrome_button(
    key: &'static str,
    label: &'static str,
    help: impl Into<String>,
    which: Icon,
    size: f32,
    enabled: bool,
    on: bool,
    width: f32,
    press: impl Fn(&mut Ui, &mut rune::Tx) + 'static,
) -> El {
    let t = tokens();
    let color = if !enabled {
        Color::WHITE.alpha(0.3)
    } else if on || width == 36.0 {
        oklcha(0.95, 0.0, 0.0, 1.0)
    } else {
        t.t2
    };
    let mut button = el()
        .key(key)
        .role("button")
        .label(label)
        .help(help)
        .keyboard_focus_only()
        .cursor(if enabled { Cursor::Pointer } else { Cursor::Default })
        .size(width, 36.0)
        .center()
        .press_scale(0.96)
        .press_motion(motion::PRESS, motion::PRESS)
        .hover_motion(motion::CONTROL, motion::CONTROL)
        .focus_ring(2.0, 2.0, t.focus_ring)
        .child(icon(which, size, color));
    if enabled {
        button = button.focusable(true).hover_fill(t.glass_hover).on_press(press);
    } else {
        button = button.aria_disabled(true);
    }
    button
}

pub fn top_bar(ui: &Ui, cx: &mut Cx<Ui>, slots: Slots, ww: f32, moves: bool) -> El {
    let _ = moves;
    let settings_open = matches!(ui.nav.location(), Location::Settings(_));
    let narrow = ww <= metrics::ICON_RAIL_MAX_W;
    let _ = narrow;

    let sidebar_toggle = Glass::THIN.on(
        chrome_button(
            "topbar-sidebar",
            "Sidebar",
            if ui.shell.sidebar_open { "Hide sidebar" } else { "Show sidebar" },
            Icon::Sidebar,
            18.0,
            true,
            ui.shell.sidebar_open,
            36.0,
            |ui, _| ui.toggle_sidebar(),
        )
        .radius(18.0)
        .no_window_drag(),
        "topbar-sidebar",
    );

    // Back and forward share one capsule with a thin divider.
    let back = chrome_button("topbar-back", "Go back", "Back", Icon::ChevronLeft, 18.0, ui.nav.can_go_back(), false, 40.0, |ui, tx| {
        ui.go_back(tx)
    })
    .clip_corners([18.0, 0.0, 0.0, 18.0])
    .no_window_drag();
    let forward = chrome_button(
        "topbar-forward",
        "Go forward",
        "Forward",
        Icon::ChevronRight,
        18.0,
        ui.nav.can_go_forward(),
        false,
        40.0,
        |ui, tx| ui.go_forward(tx),
    )
    .clip_corners([0.0, 18.0, 18.0, 0.0])
    .no_window_drag();
    // The divider sits at the seam of the two 40px halves, centred in the capsule
    // (`.chrome-btn + .chrome-btn::before`): the capsule is 80px wide.
    let history = Glass::THIN
        .on(row().key("topbar-history").radius(18.0), "topbar-history")
        .role("group")
        .label("History")
        .h(36.0)
        .child(back)
        .child(forward)
        .child(el().key("divider").absolute(40.0, 10.0).size(1.0, 16.0).fill(Color::WHITE.alpha(0.14)).a11y_hidden())
        .no_window_drag();

    let settings = Glass::THIN.on(
        chrome_button(
            "topbar-settings",
            "Settings",
            if settings_open { "Close settings" } else { "Settings" },
            Icon::Gear,
            19.0,
            true,
            settings_open,
            36.0,
            move |ui, tx| {
                if !settings_open {
                    ui.navigate(Location::Settings(SettingsSection::Accounts), tx);
                } else if ui.nav.can_go_back() {
                    ui.go_back(tx);
                } else {
                    ui.navigate(Location::Home, tx);
                }
            },
        )
        .radius(18.0)
        .fill(if settings_open { tokens().glass_on } else { Color::TRANSPARENT })
        .no_window_drag(),
        "topbar-settings",
    );

    // The search slot owns its field and its width; the shell centres it in the bar.
    let search = el()
        .key("topbar-search")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .center_y()
        .child(el().key("search-slot").no_window_drag().child((slots.search)(ui, cx)));

    let title = el().key("topbar-title").pl(10.0).child((slots.title)(ui, cx));

    // A hidden sidebar leaves the traffic lights their room, on macOS and with embedded
    // macOS-style controls alike. Windows-style embedded controls reserve 114px on the right.
    let pad_left = if crate::controls::embedded_macos_style(ui) && !ui.shell.sidebar_open { 80.0 } else { ui.lights_pad(ww) };
    // Wide windows with the rail open give the top bar 16px on the right: the panel sits under
    // the window buttons, so the bar needs no room for them (shell.css).
    let rail_pad = ui.panel().is_some() && metrics::docks_panel(ww);
    let pad_right = if crate::controls::embedded_controls_at_top_right(ui) {
        10.0 + 114.0
    } else if rail_pad {
        16.0
    } else {
        10.0
    };

    row()
        .key("topbar")
        .pin(Some(0.0), Some(0.0), Some(0.0), None)
        .h(metrics::TOPBAR_H)
        .center_y()
        .gap(8.0)
        .pl(pad_left)
        .pr(pad_right)
        .window_drag()
        .child(row().key("topbar-group").center_y().gap(6.0).child(sidebar_toggle).child(history).child(title))
        .child(el().key("spring").grow(1.0))
        .child(settings)
        .child(search)
}
