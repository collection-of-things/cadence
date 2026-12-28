//! Buttons with the exact shapes of `controls.css`, `styles.css` and the shell's chrome buttons.
//!
//! A handler is `Fn(&mut Ui, &mut Tx)`: pass a plain closure capturing only ids or shared
//! handles. Every button takes a stable key; it is the accessibility node and the focus target.

use std::rc::Rc;

use cadence_ui::{Ui, tokens, tokens::font};
use rune::{Color, Cursor, El, Tx, el, oklch, row, text};

use crate::{Icon, icon, motion};

/// The text-button styles of `styles.css`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ButtonKind {
    /// Solid and pill shaped, for the one thing to do on an empty page. Give it [`Ui::paper`].
    Primary(Color),
    /// Filled `well-hi`, the default secondary action.
    Secondary,
    /// Transparent quiet action (`btn-ghost` in the React app).
    Quiet,
}

/// Red used by destructive menu rows.
pub(crate) fn destructive() -> Color {
    oklch(0.72, 0.19, 25.0)
}

/// The focus ring of a control that can be disabled.
///
/// Rune draws a child's ring for the nearest thing around it that takes focus. A disabled button
/// takes none, so on a page that holds the keyboard itself (Now Playing) it would light up as if it
/// were selected. It has a ring only while it can be focused.
pub trait ControlRing {
    fn control_ring(self, enabled: bool, width: f32, offset: f32, color: Color) -> Self;
}

impl ControlRing for El {
    fn control_ring(self, enabled: bool, width: f32, offset: f32, color: Color) -> Self {
        if enabled { self.focus_ring(width, offset, color) } else { self.no_focus_ring() }
    }
}

fn base_control(key: impl Into<String>, label: impl Into<Rc<str>>, disabled: bool) -> El {
    let label = label.into();
    el().key(key.into())
        .role("button")
        .label(label.to_string())
        .focusable(!disabled)
        .disabled(disabled)
        .cursor(if disabled { Cursor::Default } else { Cursor::Pointer })
        .press_motion(motion::PRESS, motion::PRESS)
        .hover_motion(motion::CONTROL, motion::CONTROL)
        .control_ring(!disabled, 2.0, 2.0, tokens().focus_ring)
}

/// The 32×32 plain icon button (`icon-btn`/`ctl-btn`). Use for transport-adjacent actions,
/// list actions and small chrome outside the glass capsules. `ui` supplies the dynamic accent
/// for `on`.
///
/// ```rust,ignore
/// icon_button(ui, "mute", Icon::Speaker2, "Mute", false, false, |ui, _| ui.toggle_mute())
/// ```
pub fn icon_button(
    ui: &Ui,
    key: impl Into<String>,
    which: Icon,
    label: impl Into<Rc<str>>,
    on: bool,
    disabled: bool,
    action: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    let t = tokens();
    let color = if on { ui.accent() } else { t.t3 };
    let hot = if on { ui.accent() } else { t.t1 };
    let label = label.into();
    base_control(key, label, disabled)
        .size(32.0, 32.0)
        .radius(9.0)
        .center()
        .opacity(if disabled { 0.32 } else { 1.0 })
        .hover_group()
        .hover_fill(t.well_hi)
        .press_scale(0.96)
        .child(icon(which, 18.0, color).group_color(hot))
        .on_press(action)
}

/// The slightly larger quiet shell button (`round-btn`, 34×34, radius 10).
///
/// ```rust,ignore
/// round_button(ui, "collapse", Icon::Collapse, "Collapse", false, false, |ui, _| { /* … */ })
/// ```
pub fn round_button(
    ui: &Ui,
    key: impl Into<String>,
    which: Icon,
    label: impl Into<Rc<str>>,
    on: bool,
    disabled: bool,
    action: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    let t = tokens();
    let color = if on { ui.accent() } else { t.t2 };
    let hot = if on { ui.accent() } else { t.t1 };
    base_control(key, label.into(), disabled)
        .size(34.0, 34.0)
        .radius(10.0)
        .center()
        .opacity(if disabled { 0.3 } else { 1.0 })
        .hover_group()
        .hover_fill(t.well_hi)
        .press_scale(0.96)
        .child(icon(which, 20.0, color).group_color(hot))
        .on_press(action)
}

/// A text button. `Primary` is solid paper and pill shaped; `Secondary` is the normal filled
/// button; `Quiet` is transparent until hovered.
///
/// ```rust,ignore
/// button(ButtonKind::Primary(ui.paper()), "empty-play", "Play", false, |ui, _| { /* … */ })
/// ```
pub fn button(
    kind: ButtonKind,
    key: impl Into<String>,
    label: impl Into<Rc<str>>,
    disabled: bool,
    action: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    let t = tokens();
    let label = label.into();
    let (fill, hover, color, radius, px) = match kind {
        ButtonKind::Primary(paper) => (paper, Color::WHITE, oklch(0.16, 0.006, 285.0), 17.0, 20.0),
        ButtonKind::Secondary => (t.well_hi, t.chrome_hover, t.t1, 10.0, 16.0),
        ButtonKind::Quiet => (Color::TRANSPARENT, t.well, t.t2, 10.0, 16.0),
    };
    let mut label_el = text(label.clone())
        .font(font::small(650.0))
        .color(if disabled { if kind == ButtonKind::Quiet { t.t4 } else { t.t3 } } else { color })
        .single_line();
    if kind == ButtonKind::Quiet && !disabled {
        label_el = label_el.group_color(t.t1);
    }
    let mut e = base_control(key, label.clone(), disabled)
        .h(34.0)
        .px(px)
        .radius(radius)
        .center()
        .fill(if disabled { Color::TRANSPARENT } else { fill })
        .hover_fill(hover)
        .hover_group()
        .press_scale(0.965)
        .child(label_el);
    if disabled && kind != ButtonKind::Quiet {
        e = e.border(1.0, t.well_hi);
    }
    e.on_press(action)
}

/// The round white play/pause button used in the transport. `playing` selects the pause glyph.
///
/// ```rust,ignore
/// play_button("transport-play", ui.player.playing(), false, |ui, _| ui.toggle_play())
/// ```
pub fn play_button(key: impl Into<String>, playing: bool, disabled: bool, action: impl Fn(&mut Ui, &mut Tx) + 'static) -> El {
    let t = tokens();
    let which = if playing { Icon::Pause } else { Icon::Play };
    base_control(key, if playing { "Pause" } else { "Play" }, disabled)
        .size(40.0, 40.0)
        .radius(20.0)
        .center()
        .fill(t.t1)
        .opacity(if disabled { 0.4 } else { 1.0 })
        .hover_fill(Color::WHITE)
        .hover_scale(1.04)
        .hover_motion(motion::PRESS, motion::PRESS)
        .press_scale(0.93)
        .shadow(3.0, 12.0, Color::BLACK.alpha(0.5))
        .child(icon(which, 18.0, oklch(0.16, 0.015, 285.0)))
        .on_press(action)
}

/// The one thing to press on a page: Play, on the paper of the record's label.
pub fn play_pill(ui: &Ui, key: &str, which: Icon, label: &str, enabled: bool, action: impl Fn(&mut Ui, &mut Tx) + 'static) -> El {
    let (fill, ink) = if enabled { (ui.paper(), ui.accent_ink()) } else { (tokens().well_hi, tokens().t3) };
    let mut pill = base_control(key, label, !enabled)
        .h(46.0)
        .min_w(138.0)
        .px(28.0)
        .radius(23.0)
        .center()
        .fill(fill)
        .hover_fill(if enabled { Color::WHITE } else { fill })
        .press_scale(0.965)
        .child(
            row()
                .key("content")
                .center_y()
                .gap(9.0)
                .child(icon(which, 17.0, ink))
                .child(text(label.to_owned()).font(font::lead(680.0)).color(ink).single_line()),
        );
    if enabled {
        pill = pill.on_press(action);
    }
    pill
}

/// A round 44 pt action beside [`play_pill`].
pub fn round_action(key: &str, which: El, label: &str, enabled: bool, action: impl Fn(&mut Ui, &mut Tx) + 'static) -> El {
    let mut button = base_control(key, label, !enabled)
        .size(44.0, 44.0)
        .radius(22.0)
        .center()
        .opacity(if enabled { 1.0 } else { 0.3 })
        .fill(Color::BLACK.alpha(0.26))
        .hover_fill(Color::BLACK.alpha(0.42))
        .press_scale(0.96)
        .child(which);
    if enabled {
        button = button.on_press(action);
    }
    button
}
