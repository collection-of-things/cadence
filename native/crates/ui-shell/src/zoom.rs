//! The zoom keys, and the percentage that shows for a moment after they are used.

use cadence_glass::Glass;
use cadence_ui::zoom::Zoom;
use cadence_ui::{Ui, font, tokens};
use rune::{Anim, Curve, Cx, Easing, El, Key, KeyEvent, Tx, el, text};

/// Command (or Control) with plus, minus and zero, wherever the keyboard has them: `=` is the
/// plus key without Shift on most layouts, and the number pad sends the same characters.
pub fn shortcut(ui: &mut Ui, event: &KeyEvent, tx: &mut Tx) -> bool {
    let command = if cfg!(target_os = "macos") { event.mods.cmd && !event.mods.ctrl } else { event.mods.ctrl };
    if !command || event.mods.alt {
        return false;
    }
    let character = match &event.key {
        Key::Command(character) => *character,
        Key::Text(text) if text.chars().count() == 1 => text.chars().next().unwrap_or_default(),
        _ => return false,
    };
    let to = match character {
        '+' | '=' => Zoom::In,
        '-' | '_' | '−' => Zoom::Out,
        '0' if !event.mods.shift => Zoom::Actual,
        _ => return false,
    };
    ui.zoom_to(to, tx);
    true
}

pub fn percentage(ui: &Ui, cx: &mut Cx<Ui>) -> Option<El> {
    if !ui.zoom_shown() {
        return None;
    }
    let percent = ui.zoom_percent();
    let pill = Glass::BAR
        .on(el().key("zoom-percentage"), "zoom")
        .role("status")
        .label(format!("Zoom {percent}%"))
        .h(36.0)
        .min_w(76.0)
        .px(16.0)
        .center()
        .radius(18.0)
        .child(text(format!("{percent}%")).font(font::tabular(font::small(650.0))).color(tokens().t1).single_line());
    Some(
        el().key("zoom-shown")
            .absolute(0.0, 72.0)
            .w(cx.window_size().0)
            .center()
            .inert()
            .transition(rune::Transition::opacity())
            .transition_opacity_motion(Anim::INSTANT, Anim::new(Curve::tween(0.18, Easing::EASE_OUT)))
            .child(pill),
    )
}
