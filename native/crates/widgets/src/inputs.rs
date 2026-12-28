//! Text fields, switches, segmented controls and select-style buttons.
//!
//! Text inputs bind to a `rune::TextEdit` in `Ui` state. Pass both the initial edit and the lens
//! Rune uses when an input event arrives:
//!
//! ```rust,ignore
//! text_field(&ui.search_edit, "search", "Search", "Search", |ui| &mut ui.search_edit)
//! ```

use cadence_ui::{Ui, tokens, tokens::font, tokens::radius};
use rune::{Color, Cursor, El, Spring, TextEdit, Tx, el, row, text, text_input};

use crate::motion;

/// The shared single-line text field shell, 34 high with an 8 px radius.
pub fn text_field(
    edit: &TextEdit,
    key: impl Into<String>,
    label: impl Into<String>,
    placeholder: impl Into<String>,
    lens: impl for<'a> Fn(&'a mut Ui) -> &'a mut TextEdit + 'static,
) -> El {
    let t = tokens();
    text_input(edit, font::small(400.0))
        .key(key.into())
        .label(label)
        .placeholder(placeholder, t.t3)
        .color(t.t1)
        .caret_color(t.t1)
        .h(34.0)
        .px(10.0)
        .radius(radius::SM)
        .fill(t.well)
        .border(1.0, t.hair_soft)
        .focus_border(t.focus_ring)
        .on_edit(lens)
}

/// A macOS-style switch, 38×22. Matches the CSS checkbox: 16 px knob, white .14 off fill,
/// and no transition (`styles.css` `.switch`).
pub fn switch(ui: &Ui, key: impl Into<String>, on: bool, label: impl Into<String>, action: impl Fn(&mut Ui, &mut Tx) + 'static) -> El {
    let t = tokens();
    let fill = if on { ui.accent() } else { Color::WHITE.alpha(0.14) };
    el().key(key.into())
        .role("switch")
        .checked(on)
        .label(label)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .size(38.0, 22.0)
        .radius(11.0)
        .fill(fill)
        .motion(Spring::NONE)
        .focus_ring(2.0, 2.0, t.focus_ring)
        .child(
            el().key("knob")
                .size(16.0, 16.0)
                .absolute(if on { 18.0 } else { 2.0 }, 2.0)
                .radius(8.0)
                .fill(Color::WHITE)
                .shadow(1.0, 3.0, Color::BLACK.alpha(0.45))
                .a11y_hidden(),
        )
        .on_press(action)
}

/// One segment in [`segmented`].
pub struct Segment {
    /// Stable key suffix and visible label.
    pub key: &'static str,
    pub label: &'static str,
}

/// A compact segmented control. `selected` is the index into `segments`; selecting a segment calls
/// `action` with that index.
pub fn segmented(key: impl Into<String>, segments: &[Segment], selected: usize, action: impl Fn(&mut Ui, usize, &mut Tx) + 'static) -> El {
    let t = tokens();
    let key = key.into();
    let action = std::rc::Rc::new(action);
    let mut control = row().key(key.clone()).h(30.0).padding(2.0).radius(9.0).fill(t.well).border(1.0, t.hair_soft).role("tablist");
    for (index, segment) in segments.iter().enumerate() {
        let active = index == selected;
        control = control.child(
            el().key(format!("{key}-{}", segment.key))
                .role("tab")
                .a11y_selected(active)
                .label(segment.label)
                .focusable(true)
                .cursor(Cursor::Pointer)
                .h(26.0)
                .px(10.0)
                .radius(7.0)
                .center()
                .fill(if active { t.well_hi } else { Color::TRANSPARENT })
                .hover_fill(t.well_hi)
                .hover_motion(motion::CONTROL, motion::CONTROL)
                .press_scale(0.97)
                .focus_ring(2.0, 2.0, t.focus_ring)
                .child(
                    text(segment.label)
                        .font(font::small(if active { 650.0 } else { 500.0 }))
                        .color(if active { t.t1 } else { t.t3 })
                        .single_line(),
                )
                .on_press({
                    let action = action.clone();
                    move |ui: &mut Ui, tx: &mut Tx| action(ui, index, tx)
                }),
        );
    }
    control
}

/// Alias of [`crate::menu_button`], kept beside the other input controls because selects read as
/// inputs in forms. Pass a prepared [`crate::MenuSpec`].
pub fn select_button(key: impl Into<String>, label: impl Into<std::rc::Rc<str>>, menu: crate::MenuSpec) -> El {
    crate::menu_button(key, label, menu)
}
