//! The parts every section is built from: titled cards, labelled rows and one-of-a-few choices.

use std::rc::Rc;

use cadence_ui::tokens::font;
use cadence_ui::{Ui, tokens};
use cadence_widgets::motion;
use rune::{Align, Color, Cursor, El, Tx, col, el, row, text};

/// One titled group of settings: its rows stand on the page, with a hairline between them.
pub fn group(title: &'static str, rows: impl IntoIterator<Item = El>) -> El {
    let t = tokens();
    let mut card = col().key("card").w_full();
    for (index, content) in rows.into_iter().enumerate() {
        if index > 0 {
            card = card.child(el().key(format!("hair-{index}")).w_full().h(1.0).fill(t.hair_soft).a11y_hidden());
        }
        card = card.child(content);
    }
    col()
        .key(format!("set-group-{title}"))
        .role("group")
        .label(title)
        .w_full()
        .child(text(title).key("title").role("heading").level(2).font(font::title_3(700.0)).color(t.t1).mb(6.0))
        .child(card)
}

/// The groups of one section. Nothing but space keeps them apart.
pub fn groups<const N: usize>(groups: [El; N]) -> El {
    col().w_full().gap(28.0).children(groups)
}

/// One row of a group.
pub fn block(key: impl Into<String>) -> El {
    col().key(key.into()).w_full().pt(14.0).pb(16.0)
}

/// What a row says under its label.
pub fn sub(line: impl Into<Rc<str>>) -> El {
    text(line.into()).key("sub").font(font::caption(400.0)).color(tokens().t3).wrap()
}

/// A label, what it says about itself, and its controls on the right.
pub fn line(label: impl Into<Rc<str>>, sub: Option<El>, controls: impl IntoIterator<Item = El>) -> El {
    line_toned(label, sub, controls, tokens().t1)
}

pub fn line_toned(label: impl Into<Rc<str>>, sub: Option<El>, controls: impl IntoIterator<Item = El>, tone: Color) -> El {
    let mut words =
        col().key("words").grow(1.0).min_w(0.0).gap(2.0).child(text(label.into()).key("label").font(font::small(650.0)).color(tone).wrap());
    if let Some(sub) = sub {
        words = words.child(sub);
    }
    row().key("line").w_full().center_y().gap(14.0).child(words).children(controls)
}

/// A whole block holding one [`line`].
pub fn setting(key: impl Into<String>, label: impl Into<Rc<str>>, sub: Option<El>, controls: impl IntoIterator<Item = El>) -> El {
    block(key).child(line(label, sub, controls))
}

/// A quiet value at the end of a row.
pub fn value(value: impl Into<Rc<str>>) -> El {
    text(value.into()).key("value").font(font::tabular(font::small(400.0))).color(tokens().t2).single_line()
}

/// One choice out of a few: a filled pill marks the chosen one.
pub fn choice<T: Copy + PartialEq + 'static>(
    key: &'static str,
    label: &'static str,
    options: &[(T, &'static str)],
    chosen: T,
    choose: fn(&mut Ui, T),
) -> El {
    let pills = options.iter().map(|&(value, name)| {
        let on = value == chosen;
        radio(format!("{key}-{name}"), name, on)
            .min_w(44.0)
            .px(10.0)
            .child(pill_text(name, on))
            .fill(pill_fill(on))
            .on_press(move |ui: &mut Ui, _: &mut Tx| choose(ui, value))
    });
    radio_group(key, label).gap(2.0).padding(3.0).radius(17.0).fill(tokens().well).children(pills)
}

/// Arrow keys move and choose, as in any radio group; Tab visits only the chosen one.
pub fn radio_group(key: &'static str, label: &'static str) -> El {
    row().key(key).role("radiogroup").label(label).focus_group().focus_follows().center_y()
}

/// The 28-high pill shape of a radio, without its content or colours.
pub fn radio(key: impl Into<String>, label: impl Into<String>, on: bool) -> El {
    el().key(key.into())
        .role("radio")
        .label(label)
        .checked(on)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .h(28.0)
        .radius(14.0)
        .center()
        .hover_group()
        .hover_motion(rune::Anim::INSTANT, rune::Anim::INSTANT)
        .press_motion(motion::PRESS, motion::PRESS)
        .focus_ring(2.0, 2.0, tokens().focus_ring)
}

pub fn pill_fill(on: bool) -> Color {
    if on { tokens().well_hi } else { Color::TRANSPARENT }
}

pub fn pill_text(label: &'static str, on: bool) -> El {
    let t = tokens();
    let words = text(label).key("label").font(font::tabular(font::small(650.0))).single_line().align_y(Align::Center);
    if on { words.color(t.t1) } else { words.color(t.t3).group_color(t.t1) }
}
