//! The players of Shore and Atrium. Shore's is a small card of glass over the cover, which shows
//! the song and its line and opens into the controls. Atrium's is the foot of the one sheet of glass
//! that the page has, so it has none of its own.

use rune::{Anim, AnimExt};

use super::*;
use crate::state::feature;

/// The card with its controls. The page keeps this much room for it.
pub const CARD_H: f32 = 142.0;
/// The card at rest: the song and its line.
const REST_H: f32 = 94.0;
const CARD_PAD: f32 = 18.0;
/// How long the card stays open after the pointer has left it.
const LINGERS_S: f64 = 0.7;

pub const SHEET_H: f32 = 206.0;
const SEEK_H: f32 = 16.0;
const TIME_H: f32 = 16.0;

/// What holds Shore's card open.
#[derive(Default)]
pub struct Card {
    pointed: bool,
    focused: bool,
}

/// A paused player offers its Play button, and one in use keeps what is used.
fn open(ui: &Ui) -> bool {
    let card = ui.feature::<Card>();
    card.pointed || card.focused || !ui.player.shows_pause() || feature(ui).device_open.is_some()
}

fn point(ui: &mut Ui, over: bool, tx: &mut Tx) {
    const LEAVES: (&str, u64) = ("shore-card-leaves", 0);
    if over {
        ui.cancel(LEAVES);
        if !std::mem::replace(&mut ui.feature_mut::<Card>().pointed, true) {
            tx.animated();
        }
    } else {
        ui.after(tx, LEAVES, LINGERS_S, |ui, tx| {
            tx.animated();
            std::mem::replace(&mut ui.feature_mut::<Card>().pointed, false)
        });
    }
}

/// The song and its line stay where they are when the card opens: it grows downwards, away from
/// what the pointer is on.
pub fn card(ui: &Ui, width: f32) -> El {
    let open = open(ui);
    let inner = width - 2.0 * CARD_PAD;
    let height = if open { CARD_H } else { REST_H };
    let glass = Glass::BAR
        .flowing(el().key("glass").absolute(0.0, 0.0).size(width, height).radius(26.0).continuous_corners(), "shore-card", u16::from(open))
        .inert()
        .a11y_hidden();
    let roomy = inner >= 380.0;
    let head = row()
        .key("head")
        .absolute(CARD_PAD, 12.0)
        .size(inner, 44.0)
        .center_y()
        .justify_between()
        .child(title(ui, inner - if roomy { 76.0 } else { 40.0 }, if inner >= 460.0 { 18.0 } else { 16.0 }, false))
        .child(keep(ui, roomy).mr(-7.0));
    let line = el().key("line").absolute(CARD_PAD, 62.0).child(line(ui, inner));
    let look = TransportLook { sides: true, previous: true, disc: None, plain: true, gap: 2.0 };
    let fade = if open { Curve::tween(0.2, Easing::EASE_OUT).delay(0.07) } else { Anim::new(Curve::tween(0.1, Easing::EASE_OUT)) };
    let controls = row()
        .key("controls")
        .absolute(CARD_PAD, 92.0)
        .size(inner, 40.0)
        .center_y()
        .justify_between()
        .opacity(if open { 1.0 } else { 0.0 })
        .opacity_motion(fade)
        .animated_changes()
        .child(el().ml(-10.0).child(transport(ui, PREFIX, look)))
        .child(
            row().key("card-end").center_y().gap(1.0).mr(-7.0).child(volume_control(ui, PREFIX, 32.0)).child(device(ui)).child(views(ui)),
        );
    // As high as it gets, so that the pointer has opened it before it can press what is hidden.
    let card = el()
        .key("card")
        .absolute(0.0, 0.0)
        .size(width, CARD_H)
        .on_hover_change(|ui: &mut Ui, over, tx: &mut Tx| point(ui, over, tx))
        .on_focus_within_change(|ui: &mut Ui, within, tx: &mut Tx| {
            // A click leaves its focus behind too, and must not hold the card open.
            ui.feature_mut::<Card>().focused = within && tx.focus_visible();
        })
        .child(glass)
        .child(head)
        .child(line)
        .child(controls);
    frame("floating-card", width, CARD_H, [card])
}

/// The song's line. Its times stand under the name's first letter and the star's edge.
fn line(ui: &Ui, width: f32) -> El {
    let time_w = time_w(ui);
    let time = |name: &str, elapsed: bool, align| time_text(ui, format!("{PREFIX}-{name}"), elapsed).align(align).color(QUIET).w(time_w);
    row()
        .key(format!("{PREFIX}-seek-row"))
        .w(width)
        .h(18.0)
        .center_y()
        .child(time("elapsed", true, Align::Start))
        .child(seek_slider(ui, PREFIX, (width - 2.0 * time_w).max(60.0)))
        .child(time("remaining", false, Align::End))
}

fn times(ui: &Ui, width: f32) -> El {
    let time = |name: &str, elapsed: bool| {
        time_text(ui, format!("{PREFIX}-{name}"), elapsed).align(if elapsed { Align::Start } else { Align::End }).color(QUIET)
    };
    row().key("times").w(width).h(TIME_H).center_y().justify_between().child(time("elapsed", true)).child(time("remaining", false))
}

/// Everything in one column at the foot of Atrium's sheet.
pub fn sheet(ui: &Ui, width: f32) -> El {
    const KEEP_W: f32 = 74.0;
    let look = TransportLook { sides: true, previous: true, disc: Some(54.0), plain: true, gap: if width < 340.0 { 6.0 } else { 12.0 } };
    let tools = row()
        .key("tools")
        .w(width)
        .h(36.0)
        .center_y()
        .justify_between()
        .child(volume_control(ui, PREFIX, (width - 214.0).clamp(70.0, 150.0)).ml(-7.0))
        .child(row().key("tools-end").center_y().gap(2.0).mr(-7.0).child(device(ui)).child(views(ui)));
    let parts = col()
        .key("parts")
        .size(width, SHEET_H)
        .child(
            row()
                .key("head")
                .w(width)
                .h(50.0)
                .center_y()
                .justify_between()
                .child(title(ui, width - KEEP_W, 20.0, false))
                .child(keep(ui, true).mr(-7.0)),
        )
        .child(el().key("seek-box").mt(10.0).size(width, SEEK_H).child(seek_slider(ui, PREFIX, width)))
        .child(times(ui, width).mt(2.0))
        .child(row().key("transport-box").mt(6.0).w(width).h(60.0).center().child(transport(ui, PREFIX, look)))
        .child(tools.mt(10.0));
    frame("floating-sheet", width, SHEET_H, [parts])
}
