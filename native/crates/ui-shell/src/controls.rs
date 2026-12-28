//! Embedded window controls for Windows and Linux, in both styles of
//! `prefs.window_control_style`. `WindowControls.tsx` and `window-controls.css` are the
//! specification. macOS uses the real traffic lights placed in `main.rs`, so this draws nothing
//! there.

use cadence_ui::prefs::WindowControlStyle;
use cadence_ui::{Ui, tokens};
use cadence_widgets::motion;
use rune::{Color, Cursor, Cx, El, Tx, el, oklcha, row};

/// The order the three controls come in for a style, as `windowControlOrder`.
pub fn window_control_order(style: WindowControlStyle) -> [&'static str; 3] {
    match style {
        WindowControlStyle::Macos => ["close", "minimize", "maximize"],
        WindowControlStyle::Windows => ["minimize", "maximize", "close"],
    }
}

/// Whether the embedded strip sits at the window's top right, so the top bar makes room.
pub fn embedded_controls_at_top_right(ui: &Ui) -> bool {
    !cfg!(target_os = "macos") && matches!(ui.prefs.window_control_style, WindowControlStyle::Windows)
}

/// Embedded controls in the traffic-light style sit at the window's top left.
pub fn embedded_macos_style(ui: &Ui) -> bool {
    !cfg!(target_os = "macos") && matches!(ui.prefs.window_control_style, WindowControlStyle::Macos)
}

const CLOSE_GLYPH: &str =
    r#"<path d="m2.5 2.5 7 7m0-7-7 7" stroke="currentColor" stroke-width="1.15" stroke-linecap="round" fill="none"/>"#;
const MINIMIZE_GLYPH: &str = r#"<path d="M2 6h8" stroke="currentColor" stroke-width="1.15" stroke-linecap="round" fill="none"/>"#;
const MAXIMIZE_GLYPH: &str = r#"<rect x="2" y="2" width="8" height="8" rx="1" stroke="currentColor" stroke-width="1.15" fill="none"/>"#;
const RESTORE_GLYPH: &str = r#"<path d="M4 4V2h6v6h-2" stroke="currentColor" stroke-width="1.15" stroke-linecap="round" stroke-linejoin="round" fill="none"/><rect x="2" y="4" width="6" height="6" rx="1" stroke="currentColor" stroke-width="1.15" fill="none"/>"#;
const PLUS_GLYPH: &str = r#"<path d="M6 2v8M2 6h8" stroke="currentColor" stroke-width="1.15" stroke-linecap="round" fill="none"/>"#;

macro_rules! glyph_icon {
    ($name:ident, $body:expr) => {
        static $name: rune::Icon = rune::Icon { name: stringify!($name), view: 12.0, body: $body };
    };
}
glyph_icon!(CLOSE_ICON, CLOSE_GLYPH);
glyph_icon!(MINIMIZE_ICON, MINIMIZE_GLYPH);
glyph_icon!(MAXIMIZE_ICON, MAXIMIZE_GLYPH);
glyph_icon!(RESTORE_ICON, RESTORE_GLYPH);
glyph_icon!(PLUS_ICON, PLUS_GLYPH);

fn glyph(body: &'static str, color: Color) -> El {
    let icon: &'static rune::Icon = if body == CLOSE_GLYPH {
        &CLOSE_ICON
    } else if body == MINIMIZE_GLYPH {
        &MINIMIZE_ICON
    } else if body == MAXIMIZE_GLYPH {
        &MAXIMIZE_ICON
    } else if body == RESTORE_GLYPH {
        &RESTORE_ICON
    } else {
        &PLUS_ICON
    };
    rune::icon(icon, 12.0).color(color)
}

/// The embedded strip, or `None` on macOS where the traffic lights are native.
pub fn window_controls(ui: &Ui, cx: &mut Cx<Ui>, ww: f32) -> Option<El> {
    if cfg!(target_os = "macos") {
        return None;
    }
    let _ = ww;
    let style = ui.prefs.window_control_style;
    let maximized = cx.is_maximized();
    let t = tokens();
    let macos = matches!(style, WindowControlStyle::Macos);

    let button = |action: &'static str| {
        let (body, label) = match action {
            "minimize" => (MINIMIZE_GLYPH, "Minimize window"),
            "maximize" => {
                if macos {
                    (PLUS_GLYPH, if maximized { "Restore window" } else { "Maximize window" })
                } else if maximized {
                    (RESTORE_GLYPH, "Restore window")
                } else {
                    (MAXIMIZE_GLYPH, "Maximize window")
                }
            }
            _ => (CLOSE_GLYPH, "Close window"),
        };
        let hover = if action == "close" && !macos { Color::srgb_u8(0xe8, 0x11, 0x23) } else { t.well_hi };
        let glyph_color = if macos { oklcha(0.18, 0.02, 285.0, 0.72) } else { t.t2 };
        let mut b = el()
            .key(format!("win-control-{action}"))
            .role("button")
            .label(label)
            .help(label.replace(" window", ""))
            .focusable(true)
            .keyboard_focus_only()
            .cursor(Cursor::Pointer)
            .center()
            .no_window_drag()
            .press_scale(0.96)
            .press_motion(motion::PRESS, motion::PRESS)
            .focus_ring(2.0, 2.0, t.focus_ring)
            .child(glyph(body, glyph_color));
        if macos {
            let dot = match action {
                "close" => Color::srgb_u8(0xff, 0x5f, 0x57),
                "minimize" => Color::srgb_u8(0xfe, 0xbc, 0x2e),
                _ => Color::srgb_u8(0x28, 0xc8, 0x40),
            };
            b = b.size(24.0, 36.0).child(
                el().key("dot")
                    .absolute(6.0, 12.0)
                    .size(12.0, 12.0)
                    .radius(6.0)
                    .fill(dot)
                    .border(1.0, Color::BLACK.alpha(0.18))
                    .a11y_hidden(),
            );
        } else {
            b = b.size(32.0, 30.0).radius(15.0).hover_fill(hover);
        }
        b.on_press(move |ui: &mut Ui, tx: &mut Tx| {
            let _ = ui;
            match action {
                "minimize" => tx.minimize(),
                "maximize" => tx.toggle_maximized(),
                _ => tx.close_window(),
            }
        })
    };

    let mut strip = row().key("window-controls").center_y().label("Window controls");
    for action in window_control_order(style) {
        strip = strip.child(button(action));
    }
    if macos {
        // Exposed traffic-light circles in the window's left corner.
        Some(strip.absolute(8.0, metrics_gap() + 10.0).h(36.0))
    } else {
        // One quiet pill aligned with the top bar's controls.
        Some(
            strip
                .absolute(ww - metrics_gap() - 10.0 - strip_width(), metrics_gap() + 10.0)
                .h(36.0)
                .gap(2.0)
                .padding(3.0)
                .radius(18.0)
                .fill(oklcha(0.32, 0.006, 285.0, 0.42))
                .border(1.0, Color::WHITE.alpha(0.07)),
        )
    }
}

fn strip_width() -> f32 {
    3.0 * 32.0 + 2.0 * 2.0 + 6.0
}

fn metrics_gap() -> f32 {
    cadence_ui::metrics::GAP
}
