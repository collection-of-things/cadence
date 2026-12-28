//! The album cards' styles to choose from, each as a small print of a shelf with the pointer on its first cover.

use cadence_ui::prefs::CardStyle;
use cadence_ui::{Ui, font, tokens};
use rune::{Color, Cursor, El, Tx, col, el, row, text};

const W: f32 = 112.0;
const H: f32 = 106.0;
/// Where the covers of the print stand, and how large they are.
const X: f32 = 13.0;
const Y: f32 = 23.0;
const SIDE: f32 = 52.0;

fn ink(alpha: f32) -> Color {
    Color::WHITE.alpha(alpha)
}

fn patch(x: f32, y: f32, w: f32, h: f32, radius: f32, color: Color) -> El {
    el().absolute(x, y).size(w, h).radius(radius).fill(color)
}

/// The print of one cover. `first` is the one with the pointer on it.
fn cover(ui: &Ui, style: CardStyle, x: f32, first: bool) -> Vec<El> {
    let [far, near, paper] = ui.room.light();
    let (top, foot) = if first { (paper, near) } else { (near, far) };
    let (corner, title, line) = match style {
        CardStyle::Clean => (4.0, [30.0, 3.0], [20.0, 2.5]),
        CardStyle::Vinyl => (0.75, [36.0, 4.5], [18.0, 2.0]),
        CardStyle::Soft => (11.0, [28.0, 3.0], [18.0, 2.0]),
        CardStyle::Tint => (5.0, [28.0, 3.0], [18.0, 2.0]),
        CardStyle::Plate => (3.0, [28.0, 2.5], [18.0, 2.0]),
    };
    let mut out = Vec::new();
    let art = el().absolute(x, Y).size(SIDE, SIDE).gradient(top, foot);
    let art = match style {
        CardStyle::Tint => {
            let color = crate::card_look::dark(if first { near } else { far }, 0.36);
            out.push(patch(x, Y, SIDE, SIDE + 18.0, corner, color));
            art.corners([corner, corner, 0.0, 0.0])
        }
        _ => art.radius(corner),
    };
    if style == CardStyle::Plate && first {
        out.push(patch(x - 5.0, Y - 5.0, SIDE + 10.0, SIDE + 26.0, 7.0, near.alpha(0.26)));
    }
    if style == CardStyle::Vinyl && first {
        let side = SIDE - 3.0;
        out.push(
            patch(x + 12.0, Y + 1.5, side, side, side / 2.0, Color::srgb_u8(44, 42, 50))
                .border(0.75, ink(0.5))
                .child(el().absolute(4.0, 4.0).size(side - 8.0, side - 8.0).radius(side / 2.0).border(0.75, ink(0.26))),
        );
    }
    out.push(art);
    let at = |w: f32| match style {
        CardStyle::Soft => x + (SIDE - w) / 2.0,
        CardStyle::Tint => x + 5.0,
        _ => x,
    };
    let y = Y + SIDE + if style == CardStyle::Tint { 4.5 } else { 6.0 };
    out.push(patch(at(title[0]), y, title[0], title[1], title[1] / 2.0, ink(0.92)));
    out.push(patch(at(line[0]), y + title[1] + 3.0, line[0], line[1], line[1] / 2.0, ink(0.5)));
    out
}

fn print(ui: &Ui, style: CardStyle) -> El {
    let light = ui.room.light();
    let gap = match style {
        CardStyle::Clean => 7.0,
        CardStyle::Vinyl => 15.0,
        CardStyle::Soft => 9.0,
        CardStyle::Tint => 5.0,
        CardStyle::Plate => 9.0,
    };
    el().key("print")
        .size(W, H)
        .radius(11.0)
        .clip_rounded(11.0)
        .fill(ui.room.frame())
        .linear_gradient(2.4, [(0.0, light[0].alpha(0.34)), (0.4, light[1].alpha(0.12)), (0.75, Color::TRANSPARENT)])
        .border(1.0, ink(0.1))
        .a11y_hidden()
        .child(patch(X, 10.0, 26.0, 4.0, 2.0, ink(0.85)))
        .children(cover(ui, style, X + SIDE + gap, false))
        .children(cover(ui, style, X, true))
}

/// All of them, in one row.
pub fn choices(ui: &Ui) -> El {
    let paper = ui.room.light()[2];
    let t = tokens();
    let one = |style: CardStyle| {
        let on = ui.prefs.card_style == style;
        col()
            .key(format!("card-style-{}", style.slug()))
            .role("button")
            .label(format!("{} album covers", style.label()))
            .checked(on)
            .focusable(true)
            .cursor(Cursor::Pointer)
            .center()
            .gap(6.0)
            .radius(14.0)
            .focus_ring(2.0, 3.0, t.focus_ring)
            .press_scale(0.97)
            .hover_group()
            .child(el().padding(3.0).radius(14.0).fill(if on { paper } else { Color::TRANSPARENT }).child(print(ui, style)))
            // The check stands beside the name, so that the name stays where it is.
            .child(
                row()
                    .center_y()
                    .child(crate::icon(crate::Icon::Check, 13.0, paper).absolute(-17.0, 2.0).opacity(if on { 1.0 } else { 0.0 }))
                    .child(
                        text(style.label())
                            .key("name")
                            .font(font::small(650.0))
                            .color(if on { paper } else { t.t2 })
                            .group_color(Color::WHITE),
                    ),
            )
            .on_press(move |ui: &mut Ui, _: &mut Tx| {
                if ui.prefs.card_style != style {
                    ui.change_prefs(|prefs| prefs.card_style = style);
                }
            })
    };
    row().key("card-styles").role("group").label("Album covers").wrap().gap(8.0).children(CardStyle::ALL.map(one))
}
